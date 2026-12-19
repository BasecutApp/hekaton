//! Reflex mode: the model writes a rule once and the tool runs it, with no model call per step.
//! "When X shows, do Y, up to N times or T seconds, stop if Z."
//!
//! * `{"action":"loop","when":{..},"steps":[..],"until":{..},"repeat":N,"timeout":s}` runs `steps` each
//!   time `when` turns true. Without `when` the passes follow each other.
//! * `{"action":"if","when":{..},"steps":[..],"else":[..]}` runs one of two lists, also inside a loop.
//!   After a step that acted, `when` gets a moment ([`IF_WAIT_S`], or `timeout`) to turn true before
//!   `else` runs.
//!
//! 2026-12-15: measured on the trading page, 77 to 86% of a run was waiting for the model, and a
//! faster hand changed nothing. So the aim is fewer replies, not faster clicks.
//!
//! Nothing here sends input itself. Every step of every pass goes through [`Ctx::run_scoped`], the
//! way a batch step does, so `only_apps`, the irreversible-button guard, the human-input pause, the
//! destructive rules and the stop key hold on every pass. The wait until the screen is calm between
//! steps is the batch's own ([`Ctx::between_steps`]), and one more ends each pass.

use std::cell::OnceCell;
use std::collections::HashMap;

use serde_json::Value;

use super::actions::StepOut;
use super::args::{Args, is_truthy, to_float};
use super::error::{StepError, StepResult};
use super::find::{OcrRead, PageElems, UiaElem, ocr_cands_in};
use super::many::{is_click, on_fail_skips, step_action_text};
use super::{CallOpts, Ctx, secs};
use crate::actions::is_passive;
use crate::approval::Mode;
use crate::backend::{Image, Point, Rect, WindowRef};
use crate::imaging::{CHANGE_THRESHOLD, resize};
use crate::scale::Scale;
use crate::textutil::{fmt_g, py_repr};

/// The most passes one loop may run, whatever `repeat` says.
pub(crate) const PASS_LIMIT: i64 = 100;
/// Passes when the call names no `repeat`.
const PASS_DEFAULT: i64 = 20;
/// The longest one loop may run. Below the 120 s a whole call gets, so the reply still goes out.
pub(crate) const TIME_LIMIT_S: f64 = 110.0;
/// Seconds when the call names no `timeout`.
pub(crate) const TIME_DEFAULT_S: f64 = 30.0;
/// Kept free at the end of the call for the last settle and the reply.
const REPLY_RESERVE_S: f64 = 2.5;
/// How far past the loop's end the step that is running may go before it is cut off.
const OVERRUN_S: f64 = 2.0;
/// Steps in one list.
const LIST_LIMIT: usize = 10;
/// Between two looks. A look itself costs about 30 ms in a browser window.
const LOOK_GAP_S: f64 = 0.02;
/// How long the `when` of an `if` may take to turn true after a step of the same call acted: a page
/// needs a moment to say "Saved" or "Sold out". 2026-12-17: it was asked about 60 ms after the click,
/// so a list planned ahead ran the wrong side on every page slower than that.
const IF_WAIT_S: f64 = 1.0;
/// The longest `timeout` of an `if`.
const IF_WAIT_MAX_S: f64 = 15.0;
/// How long a number may stay unreadable (a page still loading) before that is an error.
const NUMBER_WAIT_S: f64 = 2.0;
/// A cue that is still there this long after its pass ends the loop: it will not fire again soon.
const STILL_HELD_S: f64 = 3.0;
/// Pixels (of a region shown at most 480 x 270) that must differ for `changed`: about one digit.
const CHANGED_PIXELS: usize = 12;

const LOOP_KEYS: [&str; 5] = ["when", "steps", "until", "repeat", "timeout"];
const IF_KEYS: [&str; 4] = ["when", "steps", "else", "timeout"];
/// Keys any step may carry.
const STEP_KEYS: [&str; 3] = ["action", "on_fail", "allow_irreversible"];
/// Keys of the whole call. They may sit next to a lone loop or if, never on one inside `actions`,
/// where they would be ignored without a word.
pub(crate) const CALL_KEYS: [&str; 20] = [
    "allow_destructive",
    "approvable",
    "approval_code",
    "approval_token",
    "budget_ms",
    "compact",
    "coords",
    "display",
    "if_changed",
    "max_chars",
    "max_images",
    "only_apps",
    "profile",
    "read_only",
    "scope",
    "session_id",
    "shot",
    "shot_long",
    "snapshot_id",
    "view",
];
/// What a pass may do. Pictures and reads are left out (nobody would see them), and so are recipes,
/// the Excel channel and a held mouse button.
const BODY_ACTIONS: [&str; 26] = [
    "left_click",
    "right_click",
    "middle_click",
    "double_click",
    "triple_click",
    "left_click_drag",
    "mouse_move",
    "scroll",
    "click_text",
    "replace_word",
    "press",
    "type",
    "key",
    "shortcut",
    "hold_key",
    "wait",
    "wait_for_text",
    "wait_for_file",
    "goto",
    "open_app",
    "file_dialog",
    "fill",
    "clipboard_set",
    "window",
    "folder",
    "if",
];

/// A step of this module.
pub(crate) fn is_reflex(action: &str) -> bool {
    matches!(action.trim(), "loop" | "if")
}

// ------------------------------------------------------------------------------------ conditions

/// A number next to a label, against one or two limits. With both it must lie between them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NumRule {
    label: String,
    above: Option<f64>,
    below: Option<f64>,
}

impl NumRule {
    fn holds(&self, n: f64) -> bool {
        self.above.is_none_or(|a| n > a) && self.below.is_none_or(|b| n < b)
    }

    fn wanted(&self) -> String {
        [("above", self.above), ("below", self.below)]
            .iter()
            .filter_map(|(w, v)| v.map(|v| format!("{w} {}", fmt_g(v))))
            .collect::<Vec<_>>()
            .join(" and ")
    }
}

/// A condition: every part that is there must hold.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Cond {
    text: Option<String>,
    gone: Option<String>,
    title: Option<String>,
    number: Option<NumRule>,
    changed: Option<[f64; 4]>,
}

impl Cond {
    /// Does it compare pictures of a part of the screen?
    pub(super) fn has_region(&self) -> bool {
        self.changed.is_some()
    }

    /// Does it wait for the window to get another title?
    pub(super) fn has_title(&self) -> bool {
        self.title.is_some()
    }

    /// The condition in words, for the reply.
    fn words(&self) -> String {
        let mut out = Vec::new();
        if let Some(t) = &self.text {
            out.push(format!("text {}", py_repr(t)));
        }
        if let Some(t) = &self.gone {
            out.push(format!("no text {}", py_repr(t)));
        }
        if let Some(t) = &self.title {
            out.push(format!("title {}", py_repr(t)));
        }
        if let Some(n) = &self.number {
            out.push(format!("{} {}", py_repr(&n.label), n.wanted()));
        }
        if self.changed.is_some() {
            out.push("region changed".into());
        }
        out.join(" and ")
    }
}

/// Read a condition. `in_loop` also allows `changed`, which needs an earlier look to compare with,
/// and plain text as short for `{"text": ..}`.
pub(crate) fn parse_cond(v: &Value, where_: &str, in_loop: bool) -> Result<Cond, String> {
    let shape = || {
        format!(
            "{where_}: when must be an object with text, gone_text or title (non-empty text), or \
             number=\"label\" with above or below{}",
            if in_loop {
                ", or changed=[x0,y0,x1,y1]"
            } else {
                ""
            }
        )
    };
    let m = match v {
        Value::String(s) if in_loop && !s.trim().is_empty() => {
            return Ok(Cond {
                text: Some(s.clone()),
                ..Cond::default()
            });
        }
        Value::Object(m) if !m.is_empty() => m,
        _ => return Err(shape()),
    };
    let words = |k: &str| match m.get(k) {
        None => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
        Some(_) => Err(shape()),
    };
    let limit = |k: &str| match m.get(k) {
        None => Ok(None),
        Some(v @ (Value::Number(_) | Value::String(_))) => to_float(v)
            .ok()
            .filter(|f| f.is_finite())
            .map(Some)
            .ok_or_else(|| format!("{where_}: {k} must be a number")),
        Some(_) => Err(format!("{where_}: {k} must be a number")),
    };
    let (above, below) = (limit("above")?, limit("below")?);
    let number = match words("number")? {
        Some(_) if above.is_none() && below.is_none() => {
            return Err(format!("{where_}: number needs above or below"));
        }
        Some(label) => Some(NumRule {
            label,
            above,
            below,
        }),
        None if above.is_some() || below.is_some() => {
            return Err(format!(
                "{where_}: above and below need number=\"label\", the words the number stands next to"
            ));
        }
        None => None,
    };
    let changed = match m.get("changed") {
        None => None,
        Some(_) if !in_loop => {
            return Err(format!(
                "{where_}: changed works only as when or until of a loop"
            ));
        }
        Some(v) => Some(match super::args::four_numbers(v) {
            Some(Ok(r)) => r,
            _ => {
                return Err(format!(
                    "{where_}: changed must be [x0, y0, x1, y1], a box in the last full picture"
                ));
            }
        }),
    };
    if m.keys().any(|k| {
        !matches!(
            k.as_str(),
            "text" | "gone_text" | "title" | "number" | "above" | "below" | "changed"
        )
    }) {
        return Err(shape());
    }
    Ok(Cond {
        text: words("text")?,
        gone: words("gone_text")?,
        title: words("title")?,
        number,
        changed,
    })
}

// ------------------------------------------------------------------------------------ the shape

/// Is this loop or if well formed? Checked for the whole call before anything is sent, so a rule is
/// refused whole and never half run. `lone`: the step is the call itself, call options beside it.
pub(crate) fn check(step: &Args, lone: bool) -> Result<(), String> {
    check_in(step, lone, false)
}

fn check_in(step: &Args, lone: bool, inside: bool) -> Result<(), String> {
    let action = step_action_text(step).trim().to_string();
    let is_loop = action == "loop";
    if is_loop && inside {
        return Err("a loop cannot hold another loop; use one loop and an if in its steps".into());
    }
    let own: &[&str] = if is_loop { &LOOP_KEYS } else { &IF_KEYS };
    for k in step.keys().map(String::as_str) {
        if own.contains(&k) || STEP_KEYS.contains(&k) || (lone && CALL_KEYS.contains(&k)) {
            continue;
        }
        return Err(match k {
            "else" => "loop has no else; put an if with an else in its steps".into(),
            "until" | "repeat" => {
                format!("if runs once and has no {k}; put it in the steps of a loop")
            }
            k if CALL_KEYS.contains(&k) => {
                format!("{k} belongs to the whole call, beside actions, not on {action}")
            }
            k => format!(
                "{action} has no {}; it takes {}",
                py_repr(k),
                own.join(", ")
            ),
        });
    }
    let given = |k: &str| step.get(k).filter(|v| !v.is_null());
    if let Some(w) = given("when") {
        parse_cond(w, &format!("{action} when"), is_loop)?;
    } else if !is_loop {
        return Err("if needs when: the condition that picks steps or else".into());
    }
    if is_loop {
        if let Some(u) = given("until") {
            parse_cond(u, "loop until", true)?;
        }
        passes(step)?;
        seconds(step)?;
        if given("when").is_none() && given("until").is_none() && given("repeat").is_none() {
            return Err(
                "loop needs when, until or repeat, so that it knows when to act or stop".into(),
            );
        }
    }
    let looped = is_loop || inside;
    check_list(step.get("steps"), &format!("{action} steps"), true, looped)?;
    if !is_loop {
        check_list(step.get("else"), "if else", false, looped)?;
        patience(step)?;
    }
    Ok(())
}

/// `timeout` of an `if`: seconds its `when` may take to turn true, 0 to [`IF_WAIT_MAX_S`].
fn patience(step: &Args) -> Result<Option<f64>, String> {
    let Some(v) = step.get("timeout").filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let s = to_float(v).map_err(|e| format!("if timeout: {e}"))?;
    if !(0.0..=IF_WAIT_MAX_S).contains(&s) {
        return Err(format!(
            "if timeout must be 0 to {IF_WAIT_MAX_S:.0} seconds"
        ));
    }
    Ok(Some(s))
}

fn check_list(v: Option<&Value>, name: &str, needed: bool, looped: bool) -> Result<(), String> {
    let list = match v {
        None | Some(Value::Null) if !needed => return Ok(()),
        Some(Value::Array(l)) if !l.is_empty() || !needed => l,
        _ => return Err(format!("{name} must be a list of steps")),
    };
    if list.len() > LIST_LIMIT {
        return Err(format!("{name}: at most {LIST_LIMIT} steps"));
    }
    for (i, s) in list.iter().enumerate() {
        let at = format!("{name} {}", i + 1);
        let Value::Object(s) = s else {
            return Err(format!("{at} must be an object with an action"));
        };
        let action = step_action_text(s).trim().to_string();
        if action == "if" && name.starts_with("if ") {
            return Err(format!("{at}: an if cannot hold another if"));
        }
        if action == "loop" {
            return Err(format!(
                "{at}: a loop cannot sit inside {}",
                if name.starts_with("if ") {
                    "an if"
                } else {
                    "another loop"
                }
            ));
        }
        if action == "copy_text" {
            // the value of the pass before may still be on the page, and it would be typed again
            if looped {
                return Err(format!(
                    "{at}: copy_text cannot run inside a loop; it runs in a list or in an if"
                ));
            }
        } else if !BODY_ACTIONS.contains(&action.as_str()) {
            return Err(format!(
                "{at}: {} cannot run inside a loop or if; it takes {}",
                py_repr(&action),
                BODY_ACTIONS.join(", ")
            ));
        }
        if action == "if" {
            check_in(s, false, true).map_err(|e| format!("{at}: {e}"))?;
        } else if let Some(w) = s.get("when").filter(|w| !w.is_null()) {
            parse_cond(w, &at, false)?;
        }
        if let Some(k) = ["only_apps", "allow_destructive", "scope"]
            .iter()
            .find(|k| s.contains_key(**k))
        {
            return Err(format!(
                "{at}: {k} belongs to the whole call, not to a step"
            ));
        }
    }
    Ok(())
}

/// `repeat` of a loop: 1 to [`PASS_LIMIT`]. Out of range is refused, not clamped: the rule that runs
/// must be the rule that was written.
fn passes(step: &Args) -> Result<u32, String> {
    let n = match step.get("repeat").filter(|v| !v.is_null()) {
        None => PASS_DEFAULT,
        Some(v) => super::args::to_int(v).map_err(|e| format!("loop repeat: {e}"))?,
    };
    if !(1..=PASS_LIMIT).contains(&n) {
        return Err(format!("loop repeat must be 1 to {PASS_LIMIT}"));
    }
    Ok(n as u32)
}

/// `timeout` of a loop in seconds: over 0 and up to [`TIME_LIMIT_S`].
fn seconds(step: &Args) -> Result<f64, String> {
    let s = match step.get("timeout").filter(|v| !v.is_null()) {
        None => TIME_DEFAULT_S,
        Some(v) => to_float(v).map_err(|e| format!("loop timeout: {e}"))?,
    };
    if !(s > 0.0 && s <= TIME_LIMIT_S) {
        return Err(format!(
            "loop timeout must be over 0 and at most {TIME_LIMIT_S:.0} seconds"
        ));
    }
    Ok(s)
}

/// Seconds the steps of a call asked to wait, loop or chase for, added up, so the call's own budget
/// leaves room for them. 2026-12-17: a wait_for_text of 75 s inside the 60 s default ended at 60 s as
/// "request deadline exceeded", twice, and each time the game was lost to it.
pub(crate) fn asked_seconds(args: &Args) -> f64 {
    let num = |m: &Args, k: &str| {
        m.get(k)
            .filter(|v| !v.is_null())
            .and_then(|v| to_float(v).ok())
            .filter(|f| f.is_finite() && *f > 0.0)
    };
    let of = |v: &Value| {
        let Some(m) = v.as_object() else { return 0.0 };
        match step_action_text(m).trim() {
            "loop" => seconds(m).unwrap_or(0.0),
            "chase" => super::chase::seconds_asked(m),
            "follow" => super::follow::seconds_asked(m),
            "wait" => num(m, "duration")
                .or_else(|| num(m, "timeout"))
                .map_or(0.0, |d| d.min(115.0)),
            "wait_for_text" | "wait_for_file" => num(m, "timeout").unwrap_or(10.0).min(120.0),
            "find_text" | "click_text" => num(m, "timeout").map_or(0.0, |t| t.min(120.0)),
            _ => 0.0,
        }
    };
    match args.get("actions").and_then(Value::as_array) {
        Some(list) => list.iter().map(of).sum(),
        None => of(&Value::Object(args.clone())),
    }
}

/// The steps of a list, each with the loop's own `allow_irreversible` if it has it: the opt-in a
/// recipe call hands to its steps in the same way.
fn list_of(step: &Args, key: &str) -> Vec<Args> {
    let opted = is_truthy(step, "allow_irreversible");
    step.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
        .map(|s| {
            let mut s = s.clone();
            if opted {
                s.insert("allow_irreversible".into(), Value::Bool(true));
            }
            s
        })
        .collect()
}

// ------------------------------------------------------------------------------------ numbers

/// The first number in `s`: where it starts, its value, and where it ends. Reads `1,234.5`,
/// `1.234,5`, `-$5`, `(5)` as 5, `12%` as 12, and a K, M or B glued to it.
fn number_at(s: &str) -> Option<(usize, f64, usize)> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let first = chars.iter().position(|(_, c)| c.is_ascii_digit())?;
    // ".5": the point belongs to the number when no digit or letter stands before it
    let start = if first > 0
        && chars[first - 1].1 == '.'
        && (first < 2 || !chars[first - 2].1.is_alphanumeric())
    {
        first - 1
    } else {
        first
    };
    let digit = |i: usize| chars.get(i).is_some_and(|(_, c)| c.is_ascii_digit());
    let group = |i: usize| digit(i + 1) && digit(i + 2) && digit(i + 3) && !digit(i + 4);
    let mut i = start;
    let mut raw = String::new();
    while let Some(&(_, c)) = chars.get(i) {
        match c {
            '0'..='9' => raw.push(c),
            '.' | ',' if digit(i + 1) => raw.push(c),
            // 1 234 567 with a narrow or a no-break space
            '\u{a0}' | '\u{202f}' | '\'' if group(i) && !raw.is_empty() => {}
            _ => break,
        }
        i += 1;
    }
    let (points, commas) = (raw.matches('.').count(), raw.matches(',').count());
    let thousands = |sep: char| {
        let mut parts = raw.split(sep);
        let head = parts.next().unwrap_or("");
        (1..=3).contains(&head.len()) && head != "0" && parts.all(|p| p.len() == 3)
    };
    let plain = if points > 0 && commas > 0 {
        // the one that comes last is the decimal sign
        if raw.rfind('.') > raw.rfind(',') {
            raw.replace(',', "")
        } else {
            raw.replace('.', "").replace(',', ".")
        }
    } else if commas > 0 {
        if thousands(',') {
            raw.replace(',', "")
        } else if commas == 1 {
            raw.replace(',', ".")
        } else {
            return None;
        }
    } else if points > 1 {
        if !thousands('.') {
            return None; // a version, an address, a date
        }
        raw.replace('.', "")
    } else {
        raw
    };
    let mut n: f64 = plain.parse().ok()?;
    let letter = |i: usize| chars.get(i).is_some_and(|(_, c)| c.is_alphanumeric());
    if !letter(i + 1)
        && let Some((_, c)) = chars.get(i)
    {
        // a small m is minutes or metres as often as millions
        let by = match c {
            'K' | 'k' => 1e3,
            'M' => 1e6,
            'B' => 1e9,
            _ => 1.0,
        };
        if by > 1.0 {
            n *= by;
            i += 1;
        }
    }
    // a minus belongs to the number when it touches it or its currency sign ("-5", "-$5", "-$ 5");
    // in "Orders - 5" it only separates
    let at = |i: usize| chars.get(i).map(|(_, c)| *c);
    let mut sign = start;
    while sign > 0 && at(sign - 1).is_some_and(char::is_whitespace) {
        sign -= 1;
    }
    if sign > 0 && at(sign - 1).is_some_and(is_currency) {
        sign -= 1;
    } else {
        sign = start;
    }
    let minus = sign > 0
        && matches!(at(sign - 1), Some('-' | '\u{2212}'))
        && !(sign > 1 && at(sign - 2).is_some_and(char::is_alphanumeric));
    if minus {
        n = -n;
    }
    let byte = |i: usize| chars.get(i).map_or(s.len(), |(b, _)| *b);
    Some((byte(start), n, byte(i)))
}

fn is_currency(c: char) -> bool {
    matches!(c, '$' | '\u{a3}' | '\u{a5}' | '\u{20a0}'..='\u{20cf}')
}

/// Only signs, blanks and at most one three-letter currency code: what may stand between a label and
/// its number.
fn is_gap(s: &str) -> bool {
    let words: Vec<&str> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    match words.as_slice() {
        [] => true,
        [one] => one.len() == 3 && one.chars().all(|c| c.is_ascii_uppercase()),
        _ => false,
    }
}

/// `s` as a number and nothing else (`$1,234.50`, `+2.1%`).
fn whole_number(s: &str) -> Option<f64> {
    let (start, n, end) = number_at(s)?;
    let rest = s[end..].trim_start_matches(|c: char| !c.is_alphanumeric());
    (is_gap(&s[..start]) && (rest.is_empty() || is_gap(rest))).then_some(n)
}

/// Where `label` ends in `s` from byte `from` on, as words of its own: "total" is not in "Subtotal".
/// Both in lowercase.
fn label_end(s: &str, label: &str, mut from: usize) -> Option<usize> {
    let word = |c: Option<char>| c.is_some_and(char::is_alphabetic);
    while let Some(at) = s[from..].find(label) {
        let (start, end) = (from + at, from + at + label.len());
        let cut = word(s[..start].chars().next_back()) && word(label.chars().next())
            || word(s[end..].chars().next()) && word(label.chars().next_back());
        if !cut {
            return Some(end);
        }
        from = end;
    }
    None
}

/// The number that stands right after `label` in `s`.
fn number_after(s: &str, label: &str) -> Option<f64> {
    let low = s.to_lowercase();
    // a lowercase form of another length would shift every byte: then look in the lowercase text
    let hay = if low.len() == s.len() { s } else { &low };
    let mut from = 0;
    while let Some(end) = label_end(&low, label, from) {
        if let Some(tail) = hay.get(end..)
            && let Some((start, n, _)) = number_at(tail)
            && is_gap(&tail[..start])
        {
            return Some(n);
        }
        from = end;
    }
    None
}

/// The number shown with `label`: in the same text after it, the value of the field it names, the
/// nearest text to its right on the same row, or the text right under it.
fn number_beside(elems: &[UiaElem], label: &str) -> Option<f64> {
    let q = label.trim().to_lowercase();
    let q = q.trim_end_matches([':', '=']).trim();
    if q.is_empty() {
        return None;
    }
    let shown = |e: &UiaElem| match &e.value {
        Some(v) if !v.trim().is_empty() => v.clone(),
        _ => e.name.clone(),
    };
    for e in elems {
        if label_end(&e.name.to_lowercase(), q, 0).is_none() {
            continue;
        }
        if let Some(n) = number_after(&e.name, q) {
            return Some(n);
        }
        if let Some(n) = e.value.as_deref().and_then(whole_number) {
            return Some(n);
        }
    }
    for e in elems {
        let name = e.name.to_lowercase();
        if name.trim().trim_end_matches([':', '=']).trim() != q {
            continue;
        }
        let (r, c) = (e.rect, e.rect.center());
        let right = elems
            .iter()
            .filter(|o| (o.rect.center().y - c.y).abs() < 8 && o.rect.left >= r.right - 4)
            .min_by_key(|o| o.rect.left);
        if let Some(n) = right.and_then(|o| whole_number(&shown(o))) {
            return Some(n);
        }
        let under = elems
            .iter()
            .filter(|o| {
                let gap = o.rect.top - r.bottom;
                (-4..=r.height().max(16)).contains(&gap)
                    && o.rect.left < r.right
                    && o.rect.right > r.left
            })
            .min_by_key(|o| (o.rect.top, o.rect.left));
        if let Some(n) = under.and_then(|o| whole_number(&shown(o))) {
            return Some(n);
        }
    }
    None
}

// ------------------------------------------------------------------------------------ looking

/// The longest wait between two reads of the picture for text the app does not name. A banner
/// ("Your Turn") shows for 1 to 2 s: a longer wait misses it and the loop runs to its time limit.
const OCR_GAP_MAX_S: f64 = 2.0;

/// How one text of a condition has been found so far.
#[derive(Default)]
struct Seen {
    /// The app named it once, so its absence there means it is gone.
    named: bool,
    /// Only the picture has it (drawn text): read the picture at every look.
    drawn: bool,
    /// The look that first missed it. One miss says nothing: a page that redraws a part of itself
    /// is without it for a moment, and a rule that then fired again would press a button twice.
    missed: Option<f64>,
    /// When the picture is read next, and how long the wait after that.
    next_ocr: Option<f64>,
    gap: f64,
}

/// A condition of a running loop, with the region it compares against.
pub(super) struct Live {
    cond: Cond,
    rect: Option<Rect>,
    base: Option<Image>,
}

impl Live {
    /// A condition that compares with no region.
    pub(super) fn of(cond: Cond) -> Self {
        Live {
            cond,
            rect: None,
            base: None,
        }
    }

    pub(super) fn words(&self) -> String {
        self.cond.words()
    }

    /// Does it wait for words to show?
    pub(super) fn has_text(&self) -> bool {
        self.cond.text.is_some()
    }
}

/// What a loop (or a lone if) knows about the window it watches.
pub(super) struct Watch {
    /// The process it watches. Another app in front is "cannot tell", not "the text is gone".
    pid: u32,
    seen: HashMap<String, Seen>,
    /// The last number read next to each label, for the reply.
    numbers: HashMap<String, f64>,
    /// Another app was in front at some look.
    away: bool,
}

/// One look at the window in front. The page is read once for all conditions, and only when one of
/// them needs it.
pub(super) struct Look {
    at: f64,
    window: WindowRef,
    page: OnceCell<Option<PageElems>>,
    doc: OnceCell<String>,
    /// The picture read once at this look, shared by every text that asks.
    ocr: OnceCell<Option<OcrRead>>,
}

/// One run of a step list.
struct Pass {
    /// Stop before a step once this time has come.
    end: f64,
    /// One line per step.
    notes: Vec<String>,
    /// When the first step was done.
    first_done: Option<f64>,
    /// The front window before the last click, to notice a dialog it opened.
    clicked_from: Option<WindowRef>,
}

impl Pass {
    fn new(end: f64, clicked_from: Option<WindowRef>) -> Self {
        Self {
            end,
            notes: Vec::new(),
            first_done: None,
            clicked_from,
        }
    }
}

/// A region in colour, at most 480 x 270. The settle's own thumbnails are grey, and in grey a red
/// price and a green one of the same brightness are equal.
pub(super) fn small_copy(img: &Image) -> StepResult<Image> {
    let (w, h) = (img.width().max(1), img.height().max(1));
    let s = (480.0 / f64::from(w)).min(270.0 / f64::from(h)).min(1.0);
    let size = |v: u32| ((f64::from(v) * s) as u32).max(1);
    resize(img, size(w), size(h)).map_err(|e| StepError::runtime(e.to_string()))
}

fn differs(a: &Image, b: &Image) -> bool {
    if (a.width(), a.height()) != (b.width(), b.height()) {
        return true;
    }
    let pairs = a
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba().as_chunks::<4>().0);
    let far = |(p, q): &(&[u8; 4], &[u8; 4])| {
        (0..3).any(|c| (i16::from(p[c]) - i16::from(q[c])).abs() > CHANGE_THRESHOLD)
    };
    pairs.filter(far).take(CHANGED_PIXELS).count() == CHANGED_PIXELS
}

impl Ctx<'_> {
    /// Bring the window to watch to the front, the way an acting step does, and start watching it.
    pub(super) fn start_watch(&self) -> StepResult<(Watch, String)> {
        self.wait_for_human()?;
        self.check_cancelled()?;
        let mut note = self.restore_target(false);
        note.push_str(&self.raise_sole_allowed()?);
        let root = self.fg_root();
        let info = root.and_then(|w| self.info(w));
        let (Some(root), Some(info)) = (root, info) else {
            return Err(StepError::target(
                "no window is in front, so there is nothing to watch; bring one to the front first",
            ));
        };
        if self.is_host(root) || !self.text_allowed(root) {
            return Err(StepError::target(format!(
                "the window in front is {}, not one to watch; bring the app to the front first \
                 (window op=focus)",
                py_repr(&info.title)
            )));
        }
        let watch = Watch {
            pid: info.pid,
            seen: HashMap::new(),
            numbers: HashMap::new(),
            away: false,
        };
        Ok((watch, note))
    }

    /// Start watching the window in front as it is, for a step that only looks: nothing is raised
    /// and nobody at the mouse is waited for. Its title is not quoted when the call may not read it.
    pub(super) fn watch_front(&self) -> StepResult<Watch> {
        self.check_cancelled()?;
        let root = self.fg_root();
        let info = root.and_then(|w| self.info(w));
        let (Some(root), Some(info)) = (root, info) else {
            return Err(StepError::target(
                "no window is in front, so there is nothing to wait on; bring one to the front first",
            ));
        };
        if self.is_host(root) || !self.text_allowed(root) {
            return Err(StepError::target(
                "the window in front is not one this call may read; bring the app to the front \
                 first (window op=focus)",
            ));
        }
        Ok(Watch {
            pid: info.pid,
            seen: HashMap::new(),
            numbers: HashMap::new(),
            away: false,
        })
    }

    /// `None` while another app is in front or the window may not be read.
    pub(super) fn look(&self, watch: &mut Watch) -> Option<Look> {
        let window = self
            .fg_root()
            .filter(|w| self.info(*w).is_some_and(|i| i.pid == watch.pid) && self.text_allowed(*w));
        watch.away |= window.is_none();
        Some(Look {
            at: self.now(),
            window: window?,
            page: OnceCell::new(),
            doc: OnceCell::new(),
            ocr: OnceCell::new(),
        })
    }

    fn page<'l>(&self, look: &'l Look) -> Option<&'l PageElems> {
        look.page
            .get_or_init(|| {
                let page = self.page_elements(look.window)?;
                // a page with nothing in it is a page between two loads: it says nothing
                (page.web.is_none() || !page.elems.is_empty()).then_some(page)
            })
            .as_ref()
    }

    /// The elements a person can see now.
    fn in_sight(&self, page: &PageElems) -> Vec<UiaElem> {
        page.elems
            .iter()
            .filter(|e| !e.offscreen && self.visible_box(Some(e.rect)))
            .cloned()
            .collect()
    }

    /// Is `q` drawn in the picture of the watched page? The picture is the whole display: what other
    /// windows show on it, or the browser's tabs, must not decide anything.
    fn drawn(&self, watch: &Watch, look: &Look, page: &PageElems, q: &str) -> bool {
        let read = look.ocr.get_or_init(|| self.ocr_display());
        ocr_cands_in(read.as_ref(), q).iter().any(|c| {
            let p = Point::new(c.x, c.y);
            let spot = Rect::new(p.x, p.y, p.x + 1, p.y + 1);
            self.visible_box(Some(spot))
                && page.web.flatten().is_none_or(|r| r.contains(p))
                && self
                    .be()
                    .window_at_point(p)
                    .ok()
                    .flatten()
                    .and_then(|w| self.info(self.root_of(w)))
                    .is_some_and(|i| i.pid == watch.pid)
        })
    }

    fn doc<'l>(&self, look: &'l Look) -> &'l str {
        look.doc
            .get_or_init(|| self.doc_text_uia(look.window).to_lowercase())
    }

    /// Is `text` on screen in the watched page? `None` = cannot tell. The browser's own tabs and
    /// toolbar do not count. `sure`: a no decides something, so the picture is asked as well unless
    /// the app has named this text before.
    fn shows(&self, watch: &mut Watch, look: &Look, text: &str, sure: bool) -> Option<bool> {
        let q = text.trim().to_lowercase();
        let Some(page) = self.page(look) else {
            watch.seen.entry(q).or_default().missed = None;
            return None;
        };
        let in_view = |e: &&UiaElem| {
            !e.offscreen && e.name.to_lowercase().contains(&q) && self.visible_box(Some(e.rect))
        };
        // a greyed-out button (End Turn during the other side's turn) is there but not on offer
        let dimmed = |e: &&UiaElem| e.disabled && e.actionable;
        let named = page.elems.iter().filter(in_view).any(|e| !dimmed(&e))
            || (!self.popup_menus().is_empty()
                && self
                    .menu_items_once(0.3)
                    .iter()
                    .any(|m| m.name.to_lowercase().contains(&q)))
            // words split over several elements are whole only in the document's text
            || (self.doc(look).contains(&q)
                && self
                    .doc_text_hits(text.trim(), 6)
                    .iter()
                    .any(|h| self.visible_box(h.match_rect)));
        if named {
            let seen = watch.seen.entry(q).or_default();
            (seen.named, seen.missed) = (true, None);
            return Some(true);
        }
        if page.elems.iter().filter(in_view).any(|e| dimmed(&e)) {
            // the app names it, so the picture of its greyed text must not count either
            watch.seen.entry(q.clone()).or_default().named = true;
        }
        let wordless = self.doc(look).trim().is_empty();
        // a game names only its title bar: its text is read off the picture at every look
        let rich = !wordless
            || self
                .c
                .probe
                .exposes_uia(self.be(), self.clock(), look.window);
        let blind = page.partial && wordless;
        let now = self.now();
        let seen = watch.seen.entry(q.clone()).or_default();
        let next = *seen.next_ocr.get_or_insert(now + 1.0);
        // a picture already read at this look costs nothing more to search
        let free = look.ocr.get().is_some();
        if !seen.named && (sure || seen.drawn || !rich || free || now >= next) {
            let found = self.drawn(watch, look, page, &q);
            let seen = watch.seen.entry(q.clone()).or_default();
            seen.drawn |= found;
            seen.gap = (seen.gap * 2.0).clamp(1.0, OCR_GAP_MAX_S);
            seen.next_ocr = Some(self.now() + seen.gap);
            if found {
                seen.missed = None;
                return Some(true);
            }
        }
        if blind {
            return None;
        }
        let first = *watch
            .seen
            .entry(q)
            .or_default()
            .missed
            .get_or_insert(look.at);
        (look.at > first).then_some(false)
    }

    /// Does the condition hold at this look? `None` = cannot tell, which neither fires nor re-arms.
    pub(super) fn holds(
        &self,
        watch: &mut Watch,
        look: &Look,
        live: &mut Live,
        sure: bool,
    ) -> StepResult<Option<bool>> {
        let mut all = Some(true);
        let mut and = |v: Option<bool>| {
            all = match (all, v) {
                (Some(false), _) | (_, Some(false)) => Some(false),
                (Some(true), Some(true)) => Some(true),
                _ => None,
            };
            all != Some(false)
        };
        if let Some(t) = &live.cond.title
            && !and(Some(
                self.title_of(look.window)
                    .contains(&t.trim().to_lowercase()),
            ))
        {
            return Ok(Some(false));
        }
        if let Some(rect) = live.rect
            && !and(Some(self.region_changed(rect, &mut live.base)?))
        {
            return Ok(Some(false));
        }
        if let Some(rule) = &live.cond.number {
            let n = self
                .page(look)
                .and_then(|p| number_beside(&self.in_sight(p), &rule.label));
            if let Some(n) = n {
                watch.numbers.insert(rule.label.clone(), n);
            }
            if !and(n.map(|n| rule.holds(n))) {
                return Ok(Some(false));
            }
        }
        if let Some(t) = &live.cond.text
            && !and(self.shows(watch, look, t, sure))
        {
            return Ok(Some(false));
        }
        if let Some(t) = &live.cond.gone {
            and(self.shows(watch, look, t, true).map(|there| !there));
        }
        Ok(all)
    }

    /// Does the region differ from `base`? The first look only takes the base.
    fn region_changed(&self, rect: Rect, base: &mut Option<Image>) -> StepResult<bool> {
        let now = small_copy(&self.grab(rect)?)?;
        match base {
            Some(b) => Ok(differs(b, &now)),
            None => {
                *base = Some(now);
                Ok(false)
            }
        }
    }

    /// Wait until the region holds still between two looks, at most 0.35 s, so that a pass acts on
    /// the finished picture and not on the first frame of a fade.
    fn region_still(&self, rect: Rect) -> StepResult<()> {
        let end = self.now() + 0.35;
        let mut last = small_copy(&self.grab(rect)?)?;
        while self.now() < end {
            self.sleep_checked(0.03)?;
            let now = small_copy(&self.grab(rect)?)?;
            if !differs(&last, &now) {
                break;
            }
            last = now;
        }
        Ok(())
    }

    /// The number shown with `label` in the window in front, for `when` and `expect` of any step.
    /// `Ok(None)` = the rule holds, else why not.
    pub(crate) fn number_fails(&self, cond: &Value) -> Result<Option<String>, String> {
        let Some(rule) = parse_cond(cond, "condition", false)?.number else {
            return Ok(None);
        };
        let page = self.fg_root().and_then(|w| self.page_elements(w));
        let n = page.and_then(|p| number_beside(&self.in_sight(&p), &rule.label));
        Ok(match n {
            Some(n) if rule.holds(n) => None,
            Some(n) => Some(format!(
                "{} is {}, wanted {}",
                py_repr(&rule.label),
                fmt_g(n),
                rule.wanted()
            )),
            None => Some(format!("no number next to {}", py_repr(&rule.label))),
        })
    }

    // -------------------------------------------------------------------------------- acting

    /// Run a step list once, each step the way a batch runs it. `Ok(false)` = out of time.
    fn run_list(&self, steps: &[Args], watch: &mut Watch, pass: &mut Pass) -> StepResult<bool> {
        use std::sync::atomic::Ordering::Relaxed;
        for (i, step) in steps.iter().enumerate() {
            let action = step_action_text(step).trim().to_string();
            let next = steps.get(i + 1);
            let next_action = next.map(|n| step_action_text(n).trim().to_string());
            self.check_cancelled()?;
            if self.now() >= pass.end {
                return Ok(false);
            }
            let at = |e: &StepError| format!("step {} ({action}): {e}", i + 1);
            if let Some(before) = pass.clicked_from.take()
                && is_click(step.get("action"))
                && let Some(dialog) = self.dialog_in_front(before, step)
            {
                return Err(StepError::runtime(format!(
                    "step {} ({action}): a dialog opened in front: {dialog}; a click would land \
                     behind it, so it was not sent",
                    i + 1
                )));
            }
            if is_click(step.get("action")) {
                pass.clicked_from = self.be().foreground_window().ok().flatten();
            }
            self.o.input_follows.store(
                next_action.as_deref().is_some_and(|a| !is_passive(a)),
                Relaxed,
            );
            self.o
                .types_next
                .store(next_action.as_deref() == Some("type"), Relaxed);
            let ran = if action == "if" {
                // inside a loop a "no" is the common case and the next pass looks again
                let wait = patience(step).map_err(StepError::value)?.unwrap_or(0.0);
                self.run_branch(step, watch, pass, wait)
                    .map(|on| (on, None))
            } else {
                let skip = self.skip_reason(step)?;
                if !skip.is_empty() {
                    pass.notes.push(format!("{action} skipped: {skip}"));
                    continue;
                }
                self.waiting_for_target(step, || self.run_scoped(step, None, false))
                    .map(|(note, _)| (true, Some(note)))
            };
            match ran {
                Ok((false, _)) => return Ok(false),
                Ok((true, note)) => {
                    pass.notes.extend(note);
                    pass.first_done.get_or_insert_with(|| self.now());
                }
                Err(e) if on_fail_skips(step) && self.check_cancelled().is_ok() => {
                    pass.notes
                        .push(format!("{action} errored and was skipped: {e}"));
                    continue;
                }
                Err(e) => {
                    self.check_cancelled()?;
                    let mut why = at(&e);
                    // one yes covers one click, so a rule that repeats it never gets one
                    if self.o.approval.mode != Mode::Off && self.need_for(&e).is_some() {
                        why.push_str(
                            "; a loop or if cannot ask the person: send that step on its own",
                        );
                    }
                    return Err(e.with_message(why));
                }
            }
            self.check_cancelled()?;
            match next {
                Some(n) => self.between_steps(step, Some(&Value::Object(n.clone())))?,
                // the next look must see the screen this pass left behind
                None if action != "if" && !is_passive(&action) => {
                    self.settle(Some(0.35), 0.0, 1)?;
                }
                None => {}
            }
        }
        Ok(true)
    }

    /// An `if`: look, pick a list, run it. A look that cannot tell is tried again for a moment and is
    /// then an error, never a quiet "else". `wait`: seconds `when` may take to turn true.
    fn run_branch(
        &self,
        step: &Args,
        watch: &mut Watch,
        pass: &mut Pass,
        wait: f64,
    ) -> StepResult<bool> {
        let when = step.get("when").unwrap_or(&Value::Null);
        let mut live = Live {
            cond: parse_cond(when, "if when", false).map_err(StepError::value)?,
            rect: None,
            base: None,
        };
        let start = self.now();
        let give_up = start + NUMBER_WAIT_S.max(wait);
        let yes = loop {
            self.be().driving();
            self.live_look();
            self.check_cancelled()?;
            let verdict = match self.look(watch) {
                Some(look) => self.holds(watch, &look, &mut live, true)?,
                None => None,
            };
            if let Some(v) = verdict
                && (v || self.now() >= start + wait)
            {
                break v;
            }
            if verdict.is_none() && self.now() >= give_up {
                return Err(cannot_tell(&live.cond));
            }
            self.sleep_checked(LOOK_GAP_S)?;
        };
        let (key, says) = if yes {
            ("steps", "holds")
        } else {
            ("else", "does not hold")
        };
        let list = list_of(step, key);
        let words = live.cond.words();
        pass.notes.push(if list.is_empty() {
            format!("if: {words} {says}, nothing to do")
        } else {
            format!("if: {words} {says}, ran {key}")
        });
        self.run_list(&list, watch, pass)
    }

    /// The `if` action on its own.
    pub(super) fn run_if(&self, step: &Args) -> StepResult<StepOut> {
        check(step, true).map_err(StepError::value)?;
        let (mut watch, note) = self.start_watch()?;
        let mut pass = Pass::new(f64::INFINITY, None);
        let acted = self.o.acted.load(std::sync::atomic::Ordering::Relaxed);
        let wait = patience(step)
            .map_err(StepError::value)?
            .unwrap_or(if acted { IF_WAIT_S } else { 0.0 });
        self.run_branch(step, &mut watch, &mut pass, wait)?;
        Ok((format!("{note}{}", pass.notes.join("; ")), None))
    }

    /// The `loop` action.
    pub(super) fn run_loop(&self, step: &Args) -> StepResult<StepOut> {
        check(step, true).map_err(StepError::value)?;
        let cond = |key: &str| -> StepResult<Option<Live>> {
            let Some(v) = step.get(key).filter(|v| !v.is_null()) else {
                return Ok(None);
            };
            let cond = parse_cond(v, &format!("loop {key}"), true).map_err(StepError::value)?;
            let rect = cond.changed.map(|r| self.region_rect(r)).transpose()?;
            Ok(Some(Live {
                cond,
                rect,
                base: None,
            }))
        };
        let (mut when, mut until) = (cond("when")?, cond("until")?);
        let limit = passes(step).map_err(StepError::value)?;
        let steps = list_of(step, "steps");
        let (mut watch, raised) = self.start_watch()?;
        let start = self.now();
        let room = self
            .o
            .deadline
            .map_or(f64::INFINITY, |d| d.as_secs_f64() - REPLY_RESERVE_S);
        let wanted = seconds(step).map_err(StepError::value)?;
        let end = (start + wanted).min(room);
        let cap = format!("time cap, {} s", fmt_g((end - start).round().max(0.0)));
        // said when the call had less time left than the loop asked for (a loop in a recipe, say)
        let short = if end < start + wanted - 1.0 {
            " (all the call had left; pass budget_ms, up to 120000)"
        } else {
            ""
        };
        let cap = format!("{cap}{short}");
        // a step that is still running when the time is up is cut off a moment later
        let hard = secs((end + OVERRUN_S).max(0.0));
        let ctx = Ctx {
            c: self.c,
            o: CallOpts {
                deadline: Some(self.o.deadline.map_or(hard, |d| d.min(hard))),
                ..self.o.clone()
            },
            who: self.who,
        };
        let mut run = Run {
            repeats: when.is_some(),
            ..Run::default()
        };
        let why = ctx
            .passes_of(
                &steps, &mut when, &mut until, &mut watch, limit, end, &cap, &mut run,
            )
            .map_err(|e| e.with_message(format!("{e}; {}", run.fired_words())))?;
        let mut out = format!("{raised}loop: {}, stopped: {why}", run.fired_words());
        // 2026-12-17: until="password" matched the name of the box the password goes in, the loop
        // ran no pass, and the reply read like a loop that had finished its job
        if run.at_once {
            // a loop that waited for its cue and never got it before `until` came true is not this
            out.push_str(&format!(
                ": it was already true before the first pass{}, so no step ran",
                ctx.seen_in(until.as_ref())
            ));
            if until.as_ref().is_some_and(|u| u.cond.text.is_some()) {
                out.push_str(
                    ". To run until something new shows, name words that are not on screen yet",
                );
            }
        }
        if let Some(w) = &when
            && run.still_true
        {
            out.push_str(&format!(
                "; {} still held after the last pass and fires again only once it has been false (leave out when to run the steps every pass)",
                w.cond.words()
            ));
        }
        if watch.away {
            out.push_str("; another app was in front for a while, nothing was done then");
        }
        for rule in [&when, &until]
            .into_iter()
            .flatten()
            .filter_map(|l| l.cond.number.as_ref())
        {
            out.push_str(&match watch.numbers.get(&rule.label) {
                Some(n) => format!("; last {} = {}", py_repr(&rule.label), fmt_g(*n)),
                None => format!("; no number was ever seen next to {}", py_repr(&rule.label)),
            });
        }
        if !run.last.is_empty() {
            let last: String = run.last.join("; ").chars().take(300).collect();
            out.push_str(&format!("; last pass: {last}"));
        }
        Ok((out, None))
    }

    /// Where the words of a text condition stand on the page now, as " (seen in '...')", or "".
    /// Said when an `until` was true before anything was done, so the caller sees what it matched.
    /// It is read from the page's own text, the text the condition was judged on, and never from a
    /// reading of the picture.
    pub(super) fn seen_in(&self, until: Option<&Live>) -> String {
        until
            .and_then(|u| u.cond.text.as_deref())
            .and_then(|t| self.page_line_with(t))
            .map(|line| format!(" (seen in {line})"))
            .unwrap_or_default()
    }

    /// The loop itself: look, decide, act, until something stops it. Returns what did.
    #[allow(clippy::too_many_arguments)]
    fn passes_of(
        &self,
        steps: &[Args],
        when: &mut Option<Live>,
        until: &mut Option<Live>,
        watch: &mut Watch,
        limit: u32,
        end: f64,
        cap: &str,
        run: &mut Run,
    ) -> StepResult<String> {
        // fires when the condition turns true, so it must be seen false before it fires again
        let mut armed = true;
        let mut quiet_since = self.now();
        let mut unread_since: Option<f64> = None;
        let mut held_since: Option<f64> = None;
        let mut clicked_from = None;
        let moves = steps.iter().any(|s| {
            matches!(
                step_action_text(s).trim(),
                "open_app" | "goto" | "window" | "folder"
            )
        });
        let mut first_look = true;
        loop {
            // the sign stays up and the stop key stays live while the loop only watches
            self.be().driving();
            self.live_look();
            self.check_cancelled()?;
            if self.now() >= end {
                return Ok(cap.to_string());
            }
            let looked_at = self.now();
            let look = self.look(watch);
            if let (Some(u), Some(l)) = (until.as_mut(), &look)
                && self.holds(watch, l, u, false)? == Some(true)
            {
                run.at_once = first_look;
                return Ok(format!("until met ({})", u.cond.words()));
            }
            first_look &= look.is_none();
            if run.fired >= limit {
                return Ok(format!("{limit} times reached"));
            }
            let fire = match (when.as_mut(), &look) {
                (_, None) => false,
                (None, Some(_)) => true,
                (Some(w), Some(l)) => match self.holds(watch, l, w, false)? {
                    Some(true) => {
                        unread_since = None;
                        run.still_true = !armed;
                        // a cue that never goes away would cost the whole timeout in silence
                        if !armed
                            && looked_at - *held_since.get_or_insert(looked_at) >= STILL_HELD_S
                        {
                            return Ok("nothing left to fire".to_string());
                        }
                        armed
                    }
                    Some(false) => {
                        unread_since = None;
                        run.still_true = false;
                        held_since = None;
                        armed = true;
                        quiet_since = looked_at;
                        false
                    }
                    None => {
                        let since = *unread_since.get_or_insert(looked_at);
                        if w.cond.number.is_some() && looked_at - since >= NUMBER_WAIT_S {
                            return Err(cannot_tell(&w.cond));
                        }
                        false
                    }
                },
            };
            if !fire {
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            }
            if let Some(rect) = when.as_ref().and_then(|w| w.rect) {
                self.region_still(rect)?;
            }
            // a person at the mouse holds the pass back, and by then the cue may be gone
            let held = self.now();
            self.wait_for_human()?;
            if self.now() - held > 0.05
                && let Some(w) = when.as_mut()
            {
                let still = match self.look(watch) {
                    Some(l) => self.holds(watch, &l, w, false)?,
                    None => None,
                };
                if still != Some(true) {
                    continue;
                }
            }
            let began = if when.is_some() {
                quiet_since
            } else {
                self.now()
            };
            // with a `when` the dialog may be the very thing the rule waited for
            let mut pass = Pass::new(end, clicked_from.take().filter(|_| when.is_none()));
            run.fired += 1;
            let done = self.run_list(steps, watch, &mut pass);
            run.ms.extend(pass.first_done.map(|t| (t - began) * 1000.0));
            clicked_from = pass.clicked_from;
            run.last = pass.notes;
            let n = run.fired;
            match done {
                Ok(true) => {}
                Ok(false) => {
                    return Ok(format!("{cap}, in the middle of pass {n}"));
                }
                Err(e) if self.stopped_by_person() => return Err(e),
                // the cut-off set above, not the person and not the call
                Err(_) if self.now() >= end + OVERRUN_S => {
                    return Ok(format!(
                        "{cap}, pass {n} was cut off in the middle of a step"
                    ));
                }
                Err(e) => return Err(e.with_message(format!("pass {n}, {e}"))),
            }
            // the rule's own steps may have moved on to another app: watch that one from here
            if moves
                && let Some(root) = self.fg_root()
                && !self.is_host(root)
                && let Some(i) = self.info(root)
            {
                watch.pid = i.pid;
            }
            armed = false;
            held_since = None;
            if let Some(w) = when.as_mut() {
                w.base = None; // compare with the screen this pass left behind
            }
        }
    }

    /// The stop key or the tray stopped this call (also when newer work was resumed since).
    fn stopped_by_person(&self) -> bool {
        self.c.pause.is_paused() || self.c.pause.generation() != self.o.cancel_generation
    }

    /// A box of the last full picture as a place on the screen.
    pub(super) fn region_rect(&self, r: [f64; 4]) -> StepResult<Rect> {
        let frame: Scale = self.read_scale();
        Ok(frame.zoom_box_in(&frame, r)?.0)
    }
}

/// How a loop went, for its one reply.
#[derive(Default)]
struct Run {
    /// Passes begun.
    fired: u32,
    /// `until` held at the very first look, before anything could have been done.
    at_once: bool,
    /// Milliseconds until the first step of each pass was done, from the last look without the cue,
    /// or from the start of the pass when there was no `when`.
    ms: Vec<f64>,
    /// There was a `when`, so the times are reactions.
    repeats: bool,
    /// The condition has not been false since the last pass.
    still_true: bool,
    /// The notes of the last pass.
    last: Vec<String>,
}

impl Run {
    fn fired_words(&self) -> String {
        let mut out = format!(
            "fired {} time{}",
            self.fired,
            if self.fired == 1 { "" } else { "s" }
        );
        let n = self.ms.len();
        if n == 0 {
            return out;
        }
        let list: Vec<String> = self.ms.iter().map(|m| format!("{m:.0}")).collect();
        let mut sorted = self.ms.clone();
        sorted.sort_by(f64::total_cmp);
        let middle = (sorted[(n - 1) / 2] + sorted[n / 2]) / 2.0;
        out.push_str(&format!(
            ", {} ms {} (middle {middle:.0})",
            if self.repeats {
                "reaction at most"
            } else {
                "first step done after"
            },
            // commas: 16 digits with blanks between them are hidden as a card number
            list.join(", ")
        ));
        out
    }
}

fn cannot_tell(cond: &Cond) -> StepError {
    StepError::target(match &cond.number {
        Some(n) => format!(
            "no number next to {} in the window in front; use the exact words the number stands \
             next to",
            py_repr(&n.label)
        ),
        None => format!(
            "cannot tell whether {} holds: another app is in front or the page is still loading",
            cond.words()
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_the_way_pages_write_them() {
        for (s, want) in [
            ("101", 101.0),
            ("1,234.50", 1234.5),
            ("1.234,50", 1234.5),
            ("12,345,678", 12_345_678.0),
            ("1.234.567", 1_234_567.0),
            ("3,5", 3.5),
            ("0,125", 0.125),
            ("1\u{202f}234\u{a0}567", 1_234_567.0),
            ("$5", 5.0),
            ("-$5.25", -5.25),
            ("$-5", -5.0),
            ("\u{2212}12%", -12.0),
            ("+2.1%", 2.1),
            (".5", 0.5),
            ("4.", 4.0),
            ("12K", 12_000.0),
            ("1.5M", 1_500_000.0),
            ("2B", 2e9),
            ("5m", 5.0),
            ("10-12", 10.0),
            ("a-5", 5.0),
            ("- 5", 5.0),
            ("Orders - 5", 5.0),
            ("Orders -5", -5.0),
            ("-$ 5", -5.0),
            ("- $5", 5.0),
        ] {
            assert_eq!(number_at(s).map(|n| n.1), Some(want), "{s}");
        }
        for s in ["", "abc", "1.2.3", "10.0.0.1", "1,2,3"] {
            assert_eq!(number_at(s), None, "{s}");
        }
    }

    #[test]
    fn a_number_belongs_to_the_label_right_before_it() {
        for (s, label, want) in [
            ("Price: $1,048.20", "price", Some(1048.2)),
            ("Price USD 99", "price", Some(99.0)),
            ("Bid 10.5 Ask 10.7", "ask", Some(10.7)),
            ("Unread (12)", "unread", Some(12.0)),
            ("P/L -3.4%", "p/l", Some(-3.4)),
            // the first mention has none, the second has
            ("Price history. Price 7", "price", Some(7.0)),
            ("Price set by 3 people", "price", None),
            ("Subtotal: 50", "total", None),
            ("Subtotal: 50 Total: 99", "total", Some(99.0)),
            ("Prices 5", "price", None),
            ("Open orders - 5", "open orders", Some(5.0)),
            ("Qty3", "qty", Some(3.0)),
            ("Price", "price", None),
        ] {
            assert_eq!(number_after(s, label), want, "{s}");
        }
        assert_eq!(whole_number("$1,048.20"), Some(1048.2));
        assert_eq!(whole_number("+2.1 %"), Some(2.1));
        assert_eq!(whole_number("7 of 9 done"), None);
    }

    fn elem(name: &str, value: Option<&str>, x: i32, y: i32) -> UiaElem {
        UiaElem {
            name: name.into(),
            rect: Rect::new(x, y, x + 60, y + 16),
            value: value.map(str::to_string),
            has_value: value.is_some(),
            actionable: false,
            editable: false,
            chrome: false,
            offscreen: false,
            disabled: false,
        }
    }

    #[test]
    fn the_number_is_looked_for_in_the_text_the_field_the_row_and_underneath() {
        let on = |e: &[UiaElem], l: &str| number_beside(e, l);
        assert_eq!(on(&[elem("Total = 8", None, 0, 0)], "Total"), Some(8.0));
        assert_eq!(
            on(&[elem("Amount", Some("42.5"), 0, 0)], "Amount:"),
            Some(42.5)
        );
        let row = [
            elem("Qty", None, 0, 0),
            elem("x", None, 140, 0),
            elem("3", None, 70, 2),
        ];
        assert_eq!(on(&row, "qty"), Some(3.0));
        let card = [
            elem("Balance", None, 0, 0),
            elem("Other", None, 200, 0),
            elem("$5,000", None, 4, 20),
        ];
        assert_eq!(on(&card, "Balance"), Some(5000.0));
        // the nearest text to the right is no number: not the one after it
        let far = [
            elem("Status", None, 0, 0),
            elem("open", None, 70, 0),
            elem("12", None, 140, 0),
        ];
        assert_eq!(on(&far, "Status"), None);
        assert_eq!(on(&far, ""), None);
    }

    #[test]
    fn the_reaction_times_are_never_taken_for_a_card_number() {
        let mut hidden_with_blanks = 0;
        for n in 0..200 {
            let words = Run {
                fired: 6,
                ms: (0..6)
                    .map(|i| f64::from(210 + (n * 37 + i * 53) % 400))
                    .collect(),
                repeats: true,
                ..Run::default()
            }
            .fired_words();
            assert_eq!(crate::redact::redact(&words), words);
            let blanks = words.replace(", ", " ");
            hidden_with_blanks += usize::from(crate::redact::redact(&blanks) != blanks);
        }
        assert!(hidden_with_blanks > 0, "the case this is about");
    }
}
