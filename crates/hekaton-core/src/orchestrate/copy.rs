//! `copy_text`: type what the page shows after some words into a box the model named, in the same
//! call as the click that brings it up. `{"action":"copy_text","text":"order number","into":"Order no"}`.
//!
//! 2026-12-17: on the race course nearly every task ended in a reply the model needed only to copy a
//! code it had just been shown into a box, 1.5 to 2 s each. The same happens with order numbers, bill
//! totals and codes moved between windows.
//!
//! With `name` the value is kept, and a later step uses it as `{name}`: read once, type it in three
//! boxes, look for it on another page, in this call or a later one.
//! `{"action":"copy_text","text":"order number","name":"order"}`, then
//! `{"action":"type","text":"{order}"}`. See [`Ctx::with_kept`] for where a kept value may go.
//!
//! The typed text comes from the screen, not from the model, so the step is narrow:
//! * it types into the one box the model named, never into a password field, never presses Enter;
//! * one line, at most [`VALUE_CHARS`] characters;
//! * nothing is typed when no value, or more than one different value, follows the words;
//! * a value the replies hide as a secret ([`crate::redact`]) is refused, as it is for `type`;
//! * text a person cannot see on the page does not count;
//! * the typing itself is a `type` step, so the allowlist and every rule for `type` apply.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::Ctx;
use super::args::{Args, float_or, get, text as text_arg};
use super::error::{StepError, StepResult};
use super::snapshot::{inline_groups, one_line};
use crate::backend::{Element, ElementAction, Rect, WindowRef};
use crate::textutil::py_repr;

/// The longest value that is typed.
const VALUE_CHARS: usize = 200;
/// How long the value may take to show when the call names no `timeout`. The page has already settled
/// after the step before, so this only covers text that comes late.
const WAIT_S: f64 = 0.6;
/// How long a value that was there before this call's click is held back, in case the click is about
/// to change it.
const OLD_VALUE_S: f64 = 0.3;

/// How long a value stays under its name.
const KEEP_S: f64 = 600.0;
/// How many names one session keeps; the oldest goes first.
const KEPT_MOST: usize = 8;

/// A name a value is kept under: a short word.
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9_]{0,23}$").expect("NAME"));
/// Where a step uses a kept value.
static PLACE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{([A-Za-z][A-Za-z0-9_]{0,23})\}").expect("PLACE"));

/// A value `copy_text` read from the page and kept under a name.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub name: String,
    pub value: String,
    /// When it was read, on the tool's clock.
    pub at: f64,
}

/// The arguments of a step that may take a kept value: text that is typed into a box, or text that is
/// looked for on the page. Never an address, a path, an app, a key or a clipboard: there the page
/// would be steering the tool without the model having read what it said.
fn kept_fields(action: &str) -> &'static [&'static str] {
    match action {
        "type" => &["text"],
        "fill" => &["params"],
        "click_text" => &["text", "near"],
        "wait_for_text" | "find_text" | "read_text" => &["text"],
        _ => &[],
    }
}

/// Every string in `v`.
fn strings<'v>(v: &'v Value, out: &mut Vec<&'v str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Array(items) => items.iter().for_each(|i| strings(i, out)),
        Value::Object(map) => map.values().for_each(|i| strings(i, out)),
        _ => {}
    }
}

/// The names of kept values `v` uses.
fn names_in<'k>(v: &Value, kept: &'k [Kept]) -> Vec<&'k Kept> {
    let mut all = Vec::new();
    strings(v, &mut all);
    let mut out: Vec<&Kept> = Vec::new();
    for s in all {
        for c in PLACE.captures_iter(s) {
            if let Some(k) = kept.iter().find(|k| k.name == c[1])
                && !out.iter().any(|o| o.name == k.name)
            {
                out.push(k);
            }
        }
    }
    out
}

/// `v` with each `{name}` of a kept value replaced by the value, in one pass: a value that itself
/// reads `{other}` stays as it is.
fn put_in(v: &Value, kept: &[Kept]) -> Value {
    match v {
        Value::String(s) => Value::String(
            PLACE
                .replace_all(s, |c: &regex::Captures<'_>| {
                    kept.iter()
                        .find(|k| k.name == c[1])
                        .map_or_else(|| c[0].to_string(), |k| k.value.clone())
                })
                .into_owned(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|i| put_in(i, kept)).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, i)| (k.clone(), put_in(i, kept)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Between the words and the value: "is", a colon, an equals sign or a dash.
static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(?:is|are)\b)?\s*[:=\-\u{2013}\u{2014}]?\s*").expect("LINK")
});

/// The refusal for a kept value in a place where the page would be steering the tool.
fn not_here(name: &str, what: &str) -> StepError {
    StepError::permission(format!(
        "refused: {{{name}}} is text read from the page. It can be typed into a box (type, fill) or \
         looked for (click_text, wait_for_text, find_text, read_text), not used as {what}: read \
         the value and write that step yourself"
    ))
}

/// Did the step ask for its text to be typed exactly as written?
fn is_literal(step: &Args) -> bool {
    step.get("literal").is_some_and(crate::config::truthy)
}

/// One place where the words are followed by something.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    value: String,
    /// The text it was read from, for the secret check: a label and the value after it.
    source: String,
    /// Something of it was not on the page when the call began.
    new: bool,
}

/// `text` right after `words` (any case, any spacing, whole words), one entry per place.
fn after_words<'t>(text: &'t str, words: &Regex) -> Vec<&'t str> {
    words.find_iter(text).map(|m| &text[m.end()..]).collect()
}

/// The words as a pattern: case and spacing do not count, and they begin and end at a word.
fn words_pattern(words: &str) -> Option<Regex> {
    let parts: Vec<String> = words.split_whitespace().map(regex::escape).collect();
    if !words.chars().any(char::is_alphanumeric) {
        return None;
    }
    let edge = |c: Option<char>| {
        if c.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            r"\b"
        } else {
            ""
        }
    };
    let (first, last) = (words.trim().chars().next(), words.trim().chars().last());
    Regex::new(&format!(
        "(?i){}{}{}",
        edge(first),
        parts.join(r"\s+"),
        edge(last)
    ))
    .ok()
}

/// What follows the words on the same line, when it reads like a value: something links the two
/// ("is", ":", "="), or it starts like one (a digit, a currency sign, a quote, a #).
fn value_on_line(rest: &str, linked: bool) -> Option<String> {
    let link = LINK.find(rest).map_or("", |m| m.as_str());
    let after = rest[link.len()..].trim();
    let like_a_value = after
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || "$€£¥#\"'“‘`".contains(c));
    if !linked && link.trim().is_empty() && !like_a_value {
        return None;
    }
    tidy(after)
}

/// A value as it should be typed: without the quotes around it, the symbols after it, or the rest of
/// the sentence after a lone code ("4821. It expires in 10 minutes").
fn tidy(raw: &str) -> Option<String> {
    let line = one_line(raw);
    let mut words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
    while words.len() > 1
        && !words
            .last()
            .is_some_and(|w| w.chars().any(char::is_alphanumeric))
    {
        words.pop();
    }
    let first = *words.first()?;
    let bare = first.trim_end_matches(['.', ',', ';', '!', '?']);
    let v = if words.len() > 1 && bare.len() < first.len() && bare.chars().count() >= 4 {
        bare.to_string()
    } else if words.len() == 1 {
        first.trim_end_matches(['.', ',', ';']).to_string()
    } else {
        words.join(" ")
    };
    let v = [('"', '"'), ('\'', '\''), ('`', '`'), ('“', '”'), ('‘', '’')]
        .iter()
        .find_map(|(a, b)| v.strip_prefix(*a)?.strip_suffix(*b))
        .map_or(v.clone(), str::to_string);
    let ok = v.chars().any(char::is_alphanumeric) && !v.chars().any(char::is_control);
    ok.then_some(v)
}

/// Does `next` sit where a value belongs: beside the label on its line, or right under it?
fn sits_after(label: Option<Rect>, next: Option<Rect>) -> (bool, bool) {
    let (Some(a), Some(b)) = (label, next) else {
        return (false, true);
    };
    let h = a.height().max(b.height()).max(1);
    let overlap = a.bottom.min(b.bottom) - a.top.max(b.top);
    let beside = overlap * 2 >= a.height().min(b.height()).max(1) && b.left >= a.right - 2;
    let gap = b.top - a.bottom;
    let under = gap >= -h / 2 && gap <= 3 * h && b.right > a.left && b.left < a.right + 4 * h;
    (beside, under)
}

/// The words right before `value` on the page, when the page shows it the way `copy_text` finds it:
/// the last few words of its line, or of the line above it.
fn words_before(lines: &[String], value: &str) -> Option<String> {
    let label = |text: &str| -> Option<String> {
        let text =
            text.trim_end_matches(|c: char| c.is_whitespace() || ":=-\u{2013}\u{2014}".contains(c));
        let words: Vec<&str> = text.split_whitespace().collect();
        let tail = words[words.len().saturating_sub(3)..].join(" ");
        tail.chars().any(char::is_alphabetic).then_some(tail)
    };
    lines.iter().enumerate().find_map(|(i, line)| {
        let at = line.rfind(value)?;
        let before = &line[..at];
        if tidy(&line[at..]).as_deref() != Some(value) {
            return None;
        }
        if !before.trim().is_empty() {
            let words = label(before)?;
            // the words are a piece of this line as it stands: no lower case, which can move every
            // place after a letter that grows when it is made small
            let rest = &line[line.find(&words)? + words.len()..];
            return (value_on_line(rest, false).as_deref() == Some(value)).then_some(words);
        }
        let above = lines.get(i.checked_sub(1)?)?.trim_end();
        let coming = above.ends_with([':', '=']) || above.ends_with(" is");
        coming.then(|| label(above)).flatten()
    })
}

/// Every value that follows the words on this page. `fresh[i]`: element i is new since the call
/// began.
fn values_after(elems: &[Element], fresh: &[bool], words: &str) -> Vec<Found> {
    let Some(pattern) = words_pattern(words) else {
        return Vec::new();
    };
    let linked = words.trim_end().ends_with([':', '=']);
    let rows: Vec<(String, Option<Rect>, bool)> = inline_groups(elems)
        .into_iter()
        .map(|row| {
            let text = row
                .iter()
                .map(|&i| one_line(&elems[i].name))
                .collect::<Vec<_>>()
                .join(" ");
            let rect = row.iter().filter_map(|&i| elems[i].rect).reduce(|a, b| {
                Rect::new(
                    a.left.min(b.left),
                    a.top.min(b.top),
                    a.right.max(b.right),
                    a.bottom.max(b.bottom),
                )
            });
            (text, rect, row.iter().any(|&i| fresh[i]))
        })
        .collect();
    let mut out: Vec<Found> = Vec::new();
    for (i, (text, rect, new)) in rows.iter().enumerate() {
        for rest in after_words(text, &pattern) {
            let link = LINK.find(rest).map_or("", |m| m.as_str());
            let found = if !rest[link.len()..].trim().is_empty() {
                value_on_line(rest, linked).map(|value| Found {
                    value,
                    source: text.clone(),
                    new: *new,
                })
            } else {
                // the label ends its line: the value is beside it, or under it when a colon or an
                // "is" says one is coming
                rows.get(i + 1).and_then(|(next, at, next_new)| {
                    let (beside, under) = sits_after(*rect, *at);
                    let coming = linked || !link.trim().is_empty();
                    (beside || (under && coming)).then_some(())?;
                    Some(Found {
                        value: tidy(next)?,
                        source: format!("{text} {next}"),
                        new: *new || *next_new,
                    })
                })
            };
            if let Some(f) = found {
                match out.iter_mut().find(|o| o.value == f.value) {
                    Some(o) => o.new |= f.new,
                    None => out.push(f),
                }
            }
        }
    }
    out
}

impl Ctx<'_> {
    /// `copy_text`: see the module comment.
    pub(crate) fn copy_text(&self, step: &Args, words: &str) -> StepResult<String> {
        let into = text_arg(step, "into");
        let name = text_arg(step, "name").trim().to_string();
        if words_pattern(words).is_none() || (into.trim().is_empty() && name.is_empty()) {
            return Err(StepError::value(
                "copy_text needs text (the words right before the value on the page) and into (the \
                 label of the box to type it in), e.g. text=\"order number\", into=\"Order no\"; or \
                 name=\"order\" to keep the value for later steps, which use it as {order}",
            ));
        }
        if !name.is_empty() && !NAME.is_match(&name) {
            return Err(StepError::value(format!(
                "copy_text name {} must be one short word of letters, digits and _ that starts with \
                 a letter, e.g. name=\"order\"",
                py_repr(&name)
            )));
        }
        if into.trim().is_empty() {
            return self.keep_only(step, words, &name);
        }
        let source = text_arg(step, "window");
        let source = self
            .c
            .window_refs()
            .resolve((!source.is_empty()).then_some(source.as_str()))?;
        self.input_guard()?;
        for root in [Some(self.root_of(source)), self.fg_root()]
            .into_iter()
            .flatten()
        {
            self.check_not_protected(root)?;
            self.refuse_host(root)?;
            self.check_allowed(root)?;
        }
        let target = self
            .fg_root()
            .ok_or_else(|| StepError::target("no window is in front to type into"))?;
        // the box first: a wrong name should say so before any waiting
        let field = self.box_named(target, &into)?;
        let found = self.value_shown(step, source, words)?;
        if crate::redact::has_secret(&found.source) || crate::redact::has_secret(&found.value) {
            return Err(StepError::permission(format!(
                "refused: what follows {} looks like a secret (a password, key, token or card \
                 number); copy_text never moves those",
                py_repr(words.trim())
            )));
        }
        self.focus_box(target, &field, &into)?;
        if field.value.as_deref().is_some_and(|v| !v.is_empty()) {
            self.send_combo(self.select_all(), 1)?;
        }
        let typed = json!({"action": "type", "text": found.value, "literal": true});
        let Value::Object(typed) = typed else {
            unreachable!("an object literal")
        };
        self.mark_ours();
        // text from the page: the type step looks at the box again at the moment it types
        let flag = self.o.from_page.as_ref();
        let was = flag.swap(true, std::sync::atomic::Ordering::Relaxed);
        let typed = self.run(&typed);
        flag.store(was, std::sync::atomic::Ordering::Relaxed);
        let (note, _) = typed?;
        let how = note.split_once(" chars").map_or("", |(_, h)| h);
        let kept = if name.is_empty() {
            String::new()
        } else {
            self.keep(&name, &found.value);
            format!("; kept as {{{name}}}")
        };
        Ok(format!(
            "copied {}, shown after {}, into {}{how}{kept}",
            py_repr(&found.value),
            py_repr(words.trim()),
            py_repr(into.trim()),
        ))
    }

    /// `copy_text` with a name and no box: read the value and keep it. Nothing is typed.
    fn keep_only(&self, step: &Args, words: &str, name: &str) -> StepResult<String> {
        let source = text_arg(step, "window");
        let source = self
            .c
            .window_refs()
            .resolve((!source.is_empty()).then_some(source.as_str()))?;
        let root = self.root_of(source);
        self.check_not_protected(root)?;
        self.refuse_host(root)?;
        self.check_allowed(root)?;
        let found = self.value_shown(step, source, words).map_err(|e| match e {
            StepError::Value(m) => {
                StepError::Value(m.replace("nothing was typed", "nothing was kept"))
            }
            other => other,
        })?;
        if crate::redact::has_secret(&found.source) || crate::redact::has_secret(&found.value) {
            return Err(StepError::permission(format!(
                "refused: what follows {} looks like a secret (a password, key, token or card \
                 number); copy_text never moves those",
                py_repr(words.trim())
            )));
        }
        self.keep(name, &found.value);
        Ok(format!(
            "kept {}, shown after {}, as {{{name}}}: type, fill, click_text and wait_for_text take \
             {{{name}}} for the next {} minutes",
            py_repr(&found.value),
            py_repr(words.trim()),
            (KEEP_S / 60.0) as u32
        ))
    }

    fn keep(&self, name: &str, value: &str) {
        let now = self.now();
        let mut mem = self.c.mem();
        mem.kept.retain(|k| k.name != name);
        mem.kept.push(Kept {
            name: name.to_string(),
            value: value.to_string(),
            at: now,
        });
        let over = mem.kept.len().saturating_sub(KEPT_MOST);
        mem.kept.drain(..over);
    }

    /// The step with every `{name}` of a kept value put in, when it uses one. `None`: it uses none,
    /// and runs as it is.
    ///
    /// A kept value is text from the page that the model may not have read. So it goes only where
    /// text is typed into a box or looked for on the page (see [`kept_fields`]); the step loses its
    /// `allow_irreversible`, and it never types into a password field (see [`Ctx::uses_page_text`]).
    pub(super) fn with_kept(&self, step: &Args, action: &str) -> StepResult<Option<Args>> {
        if matches!(action, "recipe" | "recipe_save" | "copy_text") {
            return Ok(None);
        }
        let kept: Vec<Kept> = {
            let mem = self.c.mem();
            if mem.kept.is_empty() {
                return Ok(None);
            }
            mem.kept.clone()
        };
        let now = self.now();
        // the steps inside a rule take a value when they run; what the rule itself waits for is the
        // model's own text, never compared with a value from the page
        if matches!(action, "loop" | "if") {
            let mut own = step.clone();
            own.remove("steps");
            own.remove("else");
            return match names_in(&Value::Object(own), &kept).first() {
                Some(k) => Err(not_here(&k.name, &format!("what the {action} waits for"))),
                None => Ok(None),
            };
        }
        let all = Value::Object(step.clone());
        let used = names_in(&all, &kept);
        if used.is_empty() {
            // a lone {word} nobody kept would be typed as it stands
            let text = text_arg(step, "text");
            let names: Vec<String> = kept
                .iter()
                .filter(|k| now - k.at <= KEEP_S)
                .map(|k| format!("{{{}}}", k.name))
                .collect();
            if action == "type"
                && !names.is_empty()
                && !is_literal(step)
                && let Some(c) = PLACE.captures(text.trim())
                && c[0].len() == text.trim().len()
            {
                return Err(StepError::value(format!(
                    "no value is kept as {}; kept now: {}. Pass literal=true to type the braces \
                     themselves",
                    &c[0],
                    names.join(", ")
                )));
            }
            return Ok(None);
        }
        if action == "type" && is_literal(step) {
            return Ok(None);
        }
        if let Some(old) = used.iter().find(|k| now - k.at > KEEP_S) {
            return Err(StepError::value(format!(
                "{{{}}} was read more than {} minutes ago; read it again with copy_text",
                old.name,
                (KEEP_S / 60.0) as u32
            )));
        }
        let fields = kept_fields(action);
        for (key, v) in step {
            if key != "action"
                && !fields.contains(&key.as_str())
                && let Some(k) = names_in(v, &kept).first()
            {
                return Err(not_here(&k.name, &format!("{key} of {action}")));
            }
        }
        let mut out = step.clone();
        for f in fields {
            if let Some(v) = out.get_mut(*f) {
                *v = put_in(v, &kept);
            }
        }
        out.remove("allow_irreversible");
        out.remove("allow_destructive");
        if action == "type" {
            // a value that holds \t or \n as text would be read as Tab and Enter in a one-line box
            let keys = |s: &str| s.contains("\\t") || s.contains("\\n");
            if let Some(k) = used.iter().find(|k| keys(&k.value)) {
                if keys(&text_arg(step, "text")) {
                    return Err(StepError::value(format!(
                        "{{{}}} holds \\t or \\n as text, and this step asks for those keys too: type \
                         the value in a step of its own, then send the keys",
                        k.name
                    )));
                }
                out.insert("literal".into(), Value::Bool(true));
            }
        }
        Ok(Some(out))
    }

    /// Is the running step using text read from the page that the model did not write itself?
    pub(crate) fn uses_page_text(&self) -> bool {
        self.o.from_page.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Refuse to put text read from the page into a password field.
    pub(crate) fn refuse_page_text_in_password(
        &self,
        password: bool,
        name: &str,
    ) -> StepResult<()> {
        if self.uses_page_text() && password {
            return Err(StepError::permission(format!(
                "refused: {} is a password field; a value read from the page is never typed there",
                py_repr(name.trim())
            )));
        }
        Ok(())
    }

    /// After a call that typed text the page was already showing: the same thing in one call, with
    /// the click that brought it up. Told twice a session at most.
    pub(super) fn copy_tip(&self, steps: &[Value], page: &[String], notes: &str) -> Option<String> {
        static BOX: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\(on edit '([^']+)'\)").expect("BOX"));
        if self.c.mem().copy_tips >= 2 {
            return None;
        }
        let words = steps.iter().find_map(|s| {
            let value = s.get("text").and_then(Value::as_str)?.trim();
            let typed = s.get("action").and_then(Value::as_str) == Some("type");
            let fits = (3..=VALUE_CHARS).contains(&value.chars().count());
            if !typed || !fits || value.contains('\n') || crate::redact::has_secret(value) {
                return None;
            }
            words_before(page, value)
        })?;
        let into = BOX
            .captures_iter(notes)
            .last()
            .map_or_else(|| "box label".to_string(), |c| c[1].to_string());
        self.c.mem().copy_tips += 1;
        Some(format!(
            "tip: the page showed this text; type it in the same call as the click that shows it: \
             {{\"action\":\"copy_text\",\"text\":{},\"into\":{}}}",
            json!(words),
            json!(into)
        ))
    }

    /// The one text box `into` names in the window in front.
    fn box_named(&self, window: WindowRef, into: &str) -> StepResult<Element> {
        let field = self.text_field_named(window, into)?;
        if field.password {
            return Err(StepError::permission(format!(
                "refused: {} is a password field; copy_text never fills those",
                py_repr(into.trim())
            )));
        }
        if !field.enabled {
            return Err(StepError::value(format!(
                "the box {} is disabled",
                py_repr(into.trim())
            )));
        }
        Ok(field)
    }

    /// Wait for the value after `words`. What came up during this call goes before what was there
    /// when it began.
    fn value_shown(&self, step: &Args, window: WindowRef, words: &str) -> StepResult<Found> {
        let wait = match get(step, "timeout") {
            None => WAIT_S,
            Some(_) => float_or(step, "timeout", WAIT_S)?.clamp(0.0, 15.0),
        };
        let before = self
            .o
            .text_before
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|(w, _)| *w == window);
        let start = self.now();
        loop {
            self.check_cancelled()?;
            let found = self.values_in_sight(window, before.as_ref().map(|(_, b)| &b[..]), words);
            let waited = self.now() - start;
            let over = waited >= wait;
            let fresh: Vec<&Found> = found.iter().filter(|f| f.new).collect();
            let pick: &[&Found] = &match (fresh.is_empty(), before.is_some()) {
                (false, _) => fresh,
                // nothing new: the old text will do once the click had its chance to change it
                (true, true) if !over && waited < OLD_VALUE_S => Vec::new(),
                (true, _) => found.iter().collect(),
            };
            match pick {
                [one] if one.value.chars().count() > VALUE_CHARS => {
                    return Err(StepError::value(format!(
                        "what follows {} is longer than {VALUE_CHARS} characters; nothing was typed",
                        py_repr(words.trim())
                    )));
                }
                [one] => return Ok((*one).clone()),
                // none yet, or two that can be one page still changing: look until the time is up
                _ if !over => {}
                [] => {
                    return Err(StepError::value(format!(
                        "the page shows no value after {}; nothing was typed",
                        py_repr(words.trim())
                    )));
                }
                many => {
                    return Err(StepError::value(format!(
                        "{} different values follow {}; nothing was typed. Give more of the words \
                         before the right one",
                        many.len(),
                        py_repr(words.trim())
                    )));
                }
            }
            self.sleep(0.05);
        }
    }

    /// The values after `words` a person can see in `window` now.
    fn values_in_sight(
        &self,
        window: WindowRef,
        before: Option<&[String]>,
        words: &str,
    ) -> Vec<Found> {
        let Some(elems) = self.static_text_elems(window) else {
            return Vec::new();
        };
        let fresh_in = |elems: &[Element]| -> Vec<bool> {
            let Some(before) = before else {
                return vec![true; elems.len()];
            };
            let mut old: std::collections::HashMap<&str, usize> = Default::default();
            for l in before {
                *old.entry(l.as_str()).or_default() += 1;
            }
            elems
                .iter()
                .map(|e| match old.get_mut(Self::static_line_of(e).as_str()) {
                    Some(n) if *n > 0 => {
                        *n -= 1;
                        false
                    }
                    _ => true,
                })
                .collect()
        };
        // the check for hidden text takes a picture of the window, so only when something matches
        if values_after(&elems, &fresh_in(&elems), words).is_empty() {
            return Vec::new();
        }
        let seen = self.visible_static(window, elems);
        values_after(&seen, &fresh_in(&seen), words)
    }

    /// Give the box the keyboard focus, and make sure it has it before anything is typed.
    fn focus_box(&self, window: WindowRef, field: &Element, into: &str) -> StepResult<()> {
        let has_focus = || {
            let front = self.be().focused_element().ok().flatten();
            let on_it = match front {
                Some(e) => e.id == field.id,
                None => self.fresh(field).is_some_and(|e| e.focused),
            };
            on_it && !field.password
        };
        self.focus_field(window, field)?;
        if self
            .poll(|| has_focus().then_some(()), 0.3, 0.03)
            .0
            .is_some()
        {
            return Ok(());
        }
        if self.be().perform(&field.id, ElementAction::Focus).is_ok() {
            self.click_field(window, field)?;
        }
        match self.poll(|| has_focus().then_some(()), 0.3, 0.03).0 {
            Some(()) => Ok(()),
            None => Err(StepError::runtime(format!(
                "the box {} did not take the keyboard focus; nothing was typed",
                py_repr(into.trim())
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Role;

    // GPT review, 2026-12-17: a capital I with a dot grows by one byte in lower case, and the place
    // found in the lower-case line was used in the line as it stood: a slice past the end.
    #[test]
    fn a_letter_that_grows_in_lower_case_does_not_break_the_tip() {
        let lines = vec!["\u{130}\u{130}\u{130}\u{130}\u{130}\u{130} a b c: 123".to_string()];
        assert_eq!(words_before(&lines, "123").as_deref(), Some("a b c"));
        // a value with a control character in it (a backspace, an escape) is no value
        assert_eq!(tidy("ab\u{8}c"), None);
    }

    fn page(lines: &[(&str, Rect)]) -> Vec<Element> {
        lines
            .iter()
            .enumerate()
            .map(|(i, (t, r))| Element::new(&format!("e{i}"), Role::Text, t).at(*r))
            .collect()
    }

    /// The values after `words` when every line stands under the one before it.
    fn after(lines: &[&str], words: &str) -> Vec<String> {
        let placed: Vec<(&str, Rect)> = lines
            .iter()
            .enumerate()
            .map(|(i, t)| (*t, Rect::from_xywh(10, 10 + 30 * i as i32, 200, 20)))
            .collect();
        let elems = page(&placed);
        values_after(&elems, &vec![true; elems.len()], words)
            .into_iter()
            .map(|f| f.value)
            .collect()
    }

    #[test]
    fn the_value_is_what_follows_the_words() {
        for (line, words, want) in [
            ("Order number: 114-29384", "order number", "114-29384"),
            ("Order number: 114-29384", "Order  Number:", "114-29384"),
            ("Your code is 4821.", "code", "4821"),
            (
                "Your code is 4821. It expires in 10 minutes",
                "your code is",
                "4821",
            ),
            ("Total $1,204.50", "total", "$1,204.50"),
            ("Contact: Ada Lovelace", "contact", "Ada Lovelace"),
            ("Ship to: 12 Main St", "ship to", "12 Main St"),
            ("The door code is: “OAK-77” 🎉", "door code", "OAK-77"),
            ("Ref = ab!c!", "ref", "ab!c!"),
        ] {
            assert_eq!(after(&[line], words), [want], "{line}");
        }
    }

    #[test]
    fn words_that_are_not_a_label_give_nothing() {
        for (line, words) in [
            ("Type the code here", "code"),
            ("Enter your order number below", "order number"),
            ("Barcode: 99", "code"),
            ("Order number:", "order number"),
            ("Order number: 🎉", "order number"),
        ] {
            assert_eq!(after(&[line], words), [""; 0], "{line}");
        }
    }

    #[test]
    fn a_value_under_its_label_counts_when_the_label_says_one_is_coming() {
        assert_eq!(after(&["The code is:", "OAK-77"], "code"), ["OAK-77"]);
        assert_eq!(
            after(&["Order number", "How to find it"], "order number"),
            [""; 0]
        );
        // a table cell beside the label needs no colon
        let row = page(&[
            ("Order number", Rect::from_xywh(10, 10, 100, 20)),
            ("114-29384", Rect::from_xywh(400, 10, 100, 20)),
        ]);
        let got = values_after(&row, &[true, true], "order number");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].value, "114-29384");
        // far below is something else
        let far = page(&[
            ("The code is:", Rect::from_xywh(10, 10, 100, 20)),
            ("Footer", Rect::from_xywh(10, 600, 100, 20)),
        ]);
        assert!(values_after(&far, &[true, true], "code").is_empty());
    }

    #[test]
    fn the_same_value_twice_is_one_value_and_two_are_two() {
        assert_eq!(after(&["Code: A-1", "Code: A-1"], "code"), ["A-1"]);
        assert_eq!(after(&["Code: A-1", "Code: B-2"], "code"), ["A-1", "B-2"]);
    }

    #[test]
    fn pieces_of_one_line_are_read_together() {
        let elems = page(&[
            ("The code is:", Rect::from_xywh(10, 10, 100, 20)),
            ("OAK-77", Rect::from_xywh(114, 10, 60, 20)),
        ]);
        let got = values_after(&elems, &[false, true], "code");
        assert_eq!(got[0].value, "OAK-77");
        assert!(got[0].new);
    }
}
