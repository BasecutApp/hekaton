//! `fill`: set a form's fields in one call, and the one reusable piece under it, [`Ctx::act_verified`].
//!
//! `params` maps a field's label to the value it should end up with, in order. Each field is found by
//! its accessible name in the window's element tree, set through the accessibility route when the
//! control has one (value, toggle, selection), read back, and set by real keys when the route is
//! missing or the read-back differs. A field that fails does not stop the others, and the call
//! fails only when nothing was set. `fill` never presses a submit button.
//!
//! 2026-12-06 (round 1, item 1): a 12-field form took a model 15 or more calls of find, click and
//! type, each with a picture.

use serde_json::Value;

use super::Ctx;
use super::args::{Args, get, text as text_arg};
use super::error::{StepError, StepResult};
use super::find::words_of;
use crate::backend::{
    Affordance, BackendResult, Element, ElementAction, ElementFilter, Point, Role, Toggle,
    TreeLimits, WakePolicy, WindowRef,
};
use std::time::Duration;

/// Did the thing we asked for take effect, as far as a fresh read can tell?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Read back and it matches.
    Yes,
    /// Read back and it does not match.
    No,
    /// The control does not say (a password field, a value the app does not expose).
    Unknown,
}

/// One way of making a change: the accessibility route, how to check it, and the real-input route
/// to use when the first is missing or did not stick.
pub(crate) struct Attempt<'a> {
    /// What is being set, for the reason line: "value", "state", "choice".
    pub noun: &'static str,
    /// Do it through the accessibility action. `Ok(false)` = the control has no such action.
    pub accessibility: &'a dyn Fn() -> BackendResult<bool>,
    /// Read the control again and compare.
    pub verify: &'a dyn Fn() -> Verdict,
    /// Do it with real keys or the mouse. Returns the route's word: "typed", "keys", "clicked".
    pub fallback: &'a dyn Fn() -> StepResult<&'static str>,
}

/// Which way the change got made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Acted {
    /// `accessibility`, or `typed, accessibility value did not stick`.
    pub route: String,
    /// The final read-back matched (false: the control does not say, the change is unconfirmed).
    pub verified: bool,
}

impl Ctx<'_> {
    /// Do a change through the accessibility route, check it took effect, and fall back to real
    /// input when it did not. Returns which route got it done, or an error when neither did. A
    /// refusal from the OS (`Denied`) stops here: it is not a reason to try another route.
    ///
    /// This is the reusable core of round 1's `fill`; other actions can adopt it later.
    pub(crate) fn act_verified(&self, a: &Attempt<'_>) -> StepResult<Acted> {
        self.check_cancelled()?;
        let why = match (a.accessibility)() {
            // round 1h (P): a checkbox on a web page redraws a moment after the press; read back
            // over a short settle, or the fallback undoes a change that was about to show
            Ok(true) => match self.settle_verdict(a.verify, 0.4) {
                Verdict::Yes => {
                    return Ok(Acted {
                        route: "accessibility".into(),
                        verified: true,
                    });
                }
                Verdict::Unknown => {
                    return Ok(Acted {
                        route: "accessibility".into(),
                        verified: false,
                    });
                }
                Verdict::No => format!("accessibility {} did not stick", a.noun),
            },
            Ok(false) => "no accessibility route".to_string(),
            Err(e @ crate::backend::BackendError::Denied(_)) => return Err(e.into()),
            Err(e) => format!("accessibility refused: {e}"),
        };
        self.check_cancelled()?;
        let how = (a.fallback)()?;
        match self.settle_verdict(a.verify, 0.4) {
            Verdict::No => Err(StepError::target(format!(
                "{how} did not take effect either ({why})"
            ))),
            v => Ok(Acted {
                route: format!("{how}, {why}"),
                verified: v == Verdict::Yes,
            }),
        }
    }
}

impl Ctx<'_> {
    /// Read back until the change shows or `max_s` passes: a `No` is only final at the end.
    pub(crate) fn settle_verdict(&self, verify: &dyn Fn() -> Verdict, max_s: f64) -> Verdict {
        let end = self.now() + max_s;
        loop {
            let v = verify();
            if v != Verdict::No || self.now() >= end {
                return v;
            }
            self.sleep(0.05);
        }
    }
}

// ------------------------------------------------------------------ finding fields

/// What a control is, for `fill`'s purposes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Select,
    Check,
    Radio,
    /// A slider: a number set by its own action, or steered there with the arrow keys.
    Range,
    Other,
}

fn kind_of(e: &Element) -> Kind {
    match &e.role {
        Role::Edit => Kind::Text,
        Role::ComboBox => Kind::Select,
        Role::CheckBox => Kind::Check,
        Role::RadioButton => Kind::Radio,
        Role::Slider => Kind::Range,
        Role::Other(_) if e.native_role.contains("Spinner") => Kind::Text,
        Role::Pane | Role::Other(_) if e.affordances.contains(&Affordance::Value) => Kind::Text,
        _ if e.affordances.contains(&Affordance::Toggle) && e.role != Role::Button => Kind::Check,
        _ => Kind::Other,
    }
}

fn is_field(e: &Element) -> bool {
    kind_of(e) != Kind::Other
}

/// The place `fill` looked: the window's elements in document order.
struct Page {
    items: Vec<Element>,
    truncated: bool,
}

/// Indexes of fields (any kind) whose label is exactly `key`, else whose label starts with or holds
/// its words when only one does. Same word rules as `click_text`: case, spacing and a trailing
/// colon do not count.
fn fields_named(items: &[Element], key: &str, only: &dyn Fn(Kind) -> bool) -> Vec<usize> {
    let q = words_of(key);
    if q.is_empty() {
        return Vec::new();
    }
    let ok = |e: &Element| is_field(e) && only(kind_of(e));
    let exact: Vec<usize> = (0..items.len())
        .filter(|&i| ok(&items[i]) && words_of(&items[i].name) == q)
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let loose: Vec<usize> = (0..items.len())
        .filter(|&i| {
            let n = words_of(&items[i].name);
            ok(&items[i]) && !n.is_empty() && (n.starts_with(&q) || n.contains(&q))
        })
        .collect();
    if loose.len() == 1 { loose } else { Vec::new() }
}

/// A label drawn as text or a group next to a nameless field: the first field of an accepted kind
/// within the next few elements.
fn field_after_label(items: &[Element], key: &str, only: &dyn Fn(Kind) -> bool) -> Option<usize> {
    let q = words_of(key);
    let at = (0..items.len()).find(|&i| !is_field(&items[i]) && words_of(&items[i].name) == q)?;
    (at + 1..items.len().min(at + 4)).find(|&i| is_field(&items[i]) && only(kind_of(&items[i])))
}

/// Up to five field labels, to say what is there when a label matches nothing.
fn field_names(items: &[Element]) -> String {
    let names: Vec<&str> = items
        .iter()
        .filter(|e| is_field(e) && !e.name.trim().is_empty())
        .map(|e| e.name.trim())
        .take(5)
        .collect();
    if names.is_empty() {
        "no fields found in this window".to_string()
    } else {
        format!("fields here: {}", names.join(", "))
    }
}

/// The options of a select at `at`: list items that follow it up to the next field.
fn options_of(items: &[Element], at: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, e) in items.iter().enumerate().skip(at + 1) {
        match e.role {
            Role::ListItem | Role::MenuItem => out.push(i),
            _ if is_field(e) || e.role == Role::Button => break,
            _ => {}
        }
    }
    out
}

/// The option of `names` that `want` means: the exact words, else the only one that starts with or
/// holds them.
fn pick_option(names: &[String], want: &str) -> Option<usize> {
    let q = words_of(want);
    let exact: Vec<usize> = (0..names.len())
        .filter(|&i| words_of(&names[i]) == q)
        .collect();
    if let Some(&i) = exact.first() {
        return Some(i);
    }
    let loose: Vec<usize> = (0..names.len())
        .filter(|&i| {
            let n = words_of(&names[i]);
            !q.is_empty() && (n.starts_with(&q) || n.contains(&q))
        })
        .collect();
    (loose.len() == 1).then(|| loose[0])
}

/// Up to three option names that look like `want`: the longest shared start first.
fn closest(names: &[String], want: &str) -> Vec<String> {
    let q: Vec<char> = words_of(want).chars().collect();
    let mut scored: Vec<(usize, &String)> = names
        .iter()
        .map(|n| {
            let c: Vec<char> = words_of(n).chars().collect();
            let common = c.iter().zip(&q).take_while(|(a, b)| a == b).count();
            (common, n)
        })
        .collect();
    scored.sort_by_key(|s| std::cmp::Reverse(s.0));
    scored.into_iter().take(3).map(|(_, n)| n.clone()).collect()
}

// ------------------------------------------------------------------ values

/// `2027-01-15`: year, month, day.
fn iso_date(v: &str) -> Option<(String, String, String)> {
    let parts: Vec<&str> = v.trim().split('-').collect();
    let [y, m, d] = parts[..] else {
        return None;
    };
    let digits = |s: &str, n: std::ops::RangeInclusive<usize>| {
        n.contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit())
    };
    if y.len() == 4 && digits(y, 4..=4) && digits(m, 1..=2) && digits(d, 1..=2) {
        Some((y.into(), format!("{m:0>2}"), format!("{d:0>2}")))
    } else {
        None
    }
}

/// An ISO date written the way the field shows dates (`mm/dd/yyyy`, `dd.mm.yyyy`, `yyyy-mm-dd`), read
/// from what the field holds now. `None` when the field does not say.
fn date_in_shown_order(iso: &(String, String, String), shown: &str) -> Option<String> {
    let lower = shown.to_lowercase();
    let mut order: Vec<char> = Vec::new();
    let mut sep = None;
    let mut last = ' ';
    for c in lower.chars() {
        match c {
            'm' | 'd' | 'y' => {
                if c != last {
                    order.push(c);
                }
            }
            c if !c.is_alphanumeric() && !c.is_whitespace() => {
                sep.get_or_insert(c);
            }
            _ => {}
        }
        last = c;
    }
    if order.len() != 3
        || order
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != 3
    {
        return None;
    }
    let sep = sep.unwrap_or('/').to_string();
    Some(
        order
            .iter()
            .map(|c| match c {
                'm' => iso.1.clone(),
                'd' => iso.2.clone(),
                _ => iso.0.clone(),
            })
            .collect::<Vec<_>>()
            .join(&sep),
    )
}

/// The month, day and year boxes of the date field at `at`, in that order, when the page lists
/// them right after it (a browser's own date field does: three boxes that each take digits).
fn date_parts(items: &[Element], at: usize) -> Option<[usize; 3]> {
    let mut found = [None; 3];
    for (i, e) in items.iter().enumerate().skip(at + 1).take(8) {
        if !e.native_role.contains("Spinner") {
            // the next field of the form ends the search
            if is_field(e) {
                break;
            }
            continue;
        }
        let name = e.name.to_lowercase();
        let which = ["month", "day", "year"]
            .iter()
            .position(|w| name.split_whitespace().next() == Some(w));
        if let Some(k) = which {
            found[k].get_or_insert(i);
        }
    }
    Some([found[0]?, found[1]?, found[2]?])
}

fn digits_of(s: &str) -> Vec<char> {
    let mut d: Vec<char> = s.chars().filter(char::is_ascii_digit).collect();
    d.sort_unstable();
    d
}

/// Does the field's value say what we set? Text compares with line ends and outer blanks ignored; a
/// number by value; a date by its digits, whatever order the field shows them in.
fn same_value(want: &str, now: &str, date: bool) -> bool {
    let norm = |s: &str| s.replace("\r\n", "\n").trim().to_string();
    let (w, n) = (norm(want), norm(now));
    if w == n {
        return true;
    }
    if date {
        return digits_of(&w) == digits_of(&n);
    }
    matches!((w.parse::<f64>(), n.parse::<f64>()), (Ok(a), Ok(b)) if a == b)
}

fn parse_bool_word(s: &str) -> Option<bool> {
    match words_of(s).as_str() {
        "true" | "yes" | "on" | "checked" | "check" | "1" => Some(true),
        "false" | "no" | "off" | "unchecked" | "uncheck" | "0" => Some(false),
        _ => None,
    }
}

fn quoted(s: &str) -> String {
    format!("\"{s}\"")
}

// ------------------------------------------------------------------ the action

impl Ctx<'_> {
    /// `fill`: the fields in `params`, one result line each.
    pub(crate) fn fill(&self, step: &Args) -> StepResult<String> {
        let Some(Value::Object(params)) = get(step, "params") else {
            return Err(StepError::value(
                "fill needs params: an object of label: value, e.g. {\"Full name\": \"Ada Lovelace\", \"Subscribe\": true}",
            ));
        };
        if params.is_empty() {
            return Err(StepError::value("fill needs at least one field in params"));
        }
        let wanted = text_arg(step, "window");
        let window = self.meant_window(&wanted)?;
        let root = self.root_of(window);
        // the same gates as `type` and `press`: owner-protected apps, the agent's own host, the
        // consent window, the allowlist, read-only and the cancel flag
        self.input_guard()?;
        self.check_not_protected(root)?;
        self.refuse_host(root)?;
        let app = self.info(root).map(|i| i.app).unwrap_or_default();
        self.o
            .policy
            .check_consent_window(&app, "the window to fill")?;
        self.check_allowed(root)?;
        let mut page = self.read_page(window)?;
        let mut lines = Vec::with_capacity(params.len() + 1);
        let mut set = 0usize;
        for (key, value) in params {
            self.check_cancelled()?;
            let mut outcome = self.fill_one(step, window, &page, key, value);
            if matches!(&outcome, Err(e) if e.message().contains("element is gone")) {
                // the page redrew under us: read it again once and retry this field
                page = self.read_page(window)?;
                outcome = self.fill_one(step, window, &page, key, value);
            }
            match outcome {
                Ok(line) => {
                    set += 1;
                    lines.push(format!("{key}: {line}"));
                }
                Err(e) => lines.push(format!("{key}: failed, {}", e.message())),
            }
        }
        if page.truncated {
            lines.push("(the page is large, fields far down may not have been seen)".into());
        }
        if set == 0 {
            return Err(StepError::target(lines.join("\n")));
        }
        Ok(lines.join("\n"))
    }

    /// The window's elements in document order, including those scrolled out of view (a form's
    /// last fields are usually below the fold). The browser's own tab strip and toolbar are left out.
    fn read_page(&self, window: WindowRef) -> StepResult<Page> {
        let limits = TreeLimits {
            max_items: 3000,
            max_depth: 30,
            deadline: Duration::from_millis(4000),
            filter: ElementFilter::All,
            flatten: true,
            wake: WakePolicy::Never,
        };
        let tree = self.be().element_tree(window, &limits)?;
        let mut items = tree.root.children;
        if let Some(n) = tree.web_items {
            items.truncate(n);
        }
        if items.is_empty() && tree.wake_hint {
            return Err(StepError::target(
                "the window's accessibility tree is empty; read it once with wake=true, then fill",
            ));
        }
        Ok(Page {
            items,
            truncated: tree.truncated,
        })
    }

    /// The one text box named `label` in `window`, for a step that types into it (`copy_text`): the
    /// same label rules as `fill`, but two boxes of that name are an error, not "the first".
    pub(super) fn text_field_named(&self, window: WindowRef, label: &str) -> StepResult<Element> {
        let page = self.read_page(window)?;
        let text_box = |k: Kind| k == Kind::Text;
        let named = fields_named(&page.items, label, &text_box);
        if named.len() > 1 {
            return Err(StepError::value(format!(
                "{} boxes are named {}; nothing was typed",
                named.len(),
                quoted(label)
            )));
        }
        named
            .first()
            .copied()
            .or_else(|| field_after_label(&page.items, label, &text_box))
            .map(|i| page.items[i].clone())
            .ok_or_else(|| {
                StepError::value(format!(
                    "no text box named {} ({})",
                    quoted(label),
                    field_names(&page.items)
                ))
            })
    }

    fn fill_one(
        &self,
        step: &Args,
        window: WindowRef,
        page: &Page,
        key: &str,
        value: &Value,
    ) -> StepResult<String> {
        let items = &page.items;
        match value {
            Value::Bool(want) => {
                let found = fields_named(items, key, &|k| matches!(k, Kind::Check | Kind::Radio));
                let at = found
                    .first()
                    .copied()
                    .or_else(|| {
                        field_after_label(items, key, &|k| matches!(k, Kind::Check | Kind::Radio))
                    })
                    .ok_or_else(|| {
                        StepError::target(format!(
                            "no checkbox or radio named {} ({})",
                            quoted(key),
                            field_names(items)
                        ))
                    })?;
                match kind_of(&items[at]) {
                    Kind::Radio if !*want => Err(StepError::value(
                        "a radio button cannot be cleared; choose another option of its group",
                    )),
                    Kind::Radio => self.choose(step, window, &items[at]),
                    _ => self.set_check(step, window, &items[at], *want),
                }
            }
            Value::String(_) | Value::Number(_) => {
                let text = match value {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                self.fill_text_value(step, window, page, key, &text)
            }
            _ => Err(StepError::value(
                "the value must be text, a number, true or false",
            )),
        }
    }

    fn fill_text_value(
        &self,
        step: &Args,
        window: WindowRef,
        page: &Page,
        key: &str,
        text: &str,
    ) -> StepResult<String> {
        let items = &page.items;
        // 1. a field with exactly this label
        let named = fields_named(items, key, &|_| true);
        if let Some(&at) = named.first() {
            let e = &items[at];
            return match kind_of(e) {
                Kind::Text => match iso_date(text).zip(date_parts(items, at)) {
                    Some((iso, parts)) => self.set_date(step, window, items, parts, &iso, text),
                    None => self.set_text(step, window, e, text),
                },
                Kind::Range => self.set_range(window, e, text),
                Kind::Select => self.set_select(step, window, items, at, text),
                Kind::Check => match parse_bool_word(text) {
                    Some(want) => self.set_check(step, window, e, want),
                    None => Err(StepError::value(format!(
                        "{} is a checkbox: use true or false",
                        quoted(key)
                    ))),
                },
                Kind::Radio => match parse_bool_word(text) {
                    Some(true) => self.choose(step, window, e),
                    _ => Err(StepError::value(format!(
                        "{} is one radio option: use true, or name its group",
                        quoted(key)
                    ))),
                },
                Kind::Other => unreachable!("fields_named keeps fields only"),
            };
        }
        // 2. a group label with an option of that name after it ("Plan": "Pro")
        if let Some(g) = (0..items.len()).find(|&i| {
            !is_field(&items[i]) && words_of(&items[i].name) == words_of(key) && !key.is_empty()
        }) {
            let opts: Vec<usize> = (g + 1..items.len())
                .filter(|&i| matches!(kind_of(&items[i]), Kind::Radio | Kind::Check))
                .collect();
            if !opts.is_empty() {
                // the options of this group: contiguous run of radios or checkboxes after it
                let run: Vec<usize> = opts
                    .iter()
                    .copied()
                    .scan(opts[0], |prev, i| {
                        let near = i - *prev <= 3;
                        *prev = i;
                        near.then_some(i)
                    })
                    .collect();
                let names: Vec<String> = run.iter().map(|&i| items[i].name.clone()).collect();
                return match pick_option(&names, text) {
                    Some(n) => {
                        let e = &items[run[n]];
                        if kind_of(e) == Kind::Check {
                            self.set_check(step, window, e, true)
                        } else {
                            self.choose(step, window, e)
                        }
                    }
                    None => Err(StepError::target(format!(
                        "no option {} (closest: {})",
                        quoted(text),
                        closest(&names, text).join(", ")
                    ))),
                };
            }
        }
        // 3. a label drawn as text above a nameless field
        if let Some(at) = field_after_label(items, key, &|k| matches!(k, Kind::Text | Kind::Select))
        {
            return if kind_of(&items[at]) == Kind::Select {
                self.set_select(step, window, items, at, text)
            } else {
                self.set_text(step, window, &items[at], text)
            };
        }
        Err(StepError::target(format!(
            "no field named {} ({})",
            quoted(key),
            field_names(items)
        )))
    }

    // -------------------------------------------------------------- one control at a time

    /// Fresh read of an element; `None` when it is gone.
    pub(super) fn fresh(&self, e: &Element) -> Option<Element> {
        self.be().element(&e.id).ok()
    }

    /// The gates that stop a change to this element: disabled, and the window it sits in.
    fn check_field(&self, e: &Element) -> StepResult<()> {
        if !e.enabled {
            return Err(StepError::target("the field is disabled"));
        }
        Ok(())
    }

    /// Put the field's window in front (real input only goes to the front window) and give the field
    /// the keyboard focus. A field that cannot take focus is clicked at its centre instead.
    pub(super) fn focus_field(&self, window: WindowRef, e: &Element) -> StepResult<()> {
        self.input_guard()?;
        let root = self.root_of(window);
        self.check_not_protected(root)?;
        self.refuse_host(root)?;
        self.check_allowed(root)?;
        if self
            .be()
            .foreground_window()
            .ok()
            .flatten()
            .map(|w| self.root_of(w))
            != Some(root)
        {
            self.be().bring_to_foreground(window)?;
            self.sleep(0.15);
        }
        match self.be().perform(&e.id, ElementAction::Focus) {
            Ok(true) => Ok(()),
            _ => {
                let p = e
                    .rect
                    .filter(|r| !r.is_empty())
                    .map(|r| r.center())
                    .ok_or_else(|| StepError::target("the field has no position to click"))?;
                let p = Point { x: p.x, y: p.y };
                self.check_irreversible(p, &Args::new())?;
                self.host_at(p)?;
                self.be()
                    .mouse_click(p, crate::backend::MouseButton::Left, 1, &|| {
                        self.pointer_guard(p)
                    })?;
                self.sleep(0.05);
                Ok(())
            }
        }
    }

    fn set_text(
        &self,
        step: &Args,
        window: WindowRef,
        e: &Element,
        text: &str,
    ) -> StepResult<String> {
        self.check_field(e)?;
        self.refuse_page_text_in_password(e.password, &e.name)?;
        // what a typed text may not be, the same as `type`
        self.check_outgoing(step, text)?;
        self.o
            .policy
            .check_text(text, "the text to set")
            .map_err(StepError::from)?;
        let secret = e.password;
        let iso = iso_date(text);
        let acted = self.act_verified(&Attempt {
            noun: "value",
            accessibility: &|| {
                if !e.affordances.contains(&Affordance::Value) {
                    return Ok(false);
                }
                self.be()
                    .perform(&e.id, ElementAction::SetValue(text.to_string()))
            },
            verify: &|| {
                if secret {
                    return Verdict::Unknown;
                }
                match self.fresh(e).and_then(|f| f.value) {
                    Some(v) => {
                        if same_value(text, &v, iso.is_some()) {
                            Verdict::Yes
                        } else {
                            Verdict::No
                        }
                    }
                    None => Verdict::Unknown,
                }
            },
            fallback: &|| {
                self.focus_field(window, e)?;
                // a date goes in the order the field shows it
                let typed = iso
                    .as_ref()
                    .and_then(|d| {
                        let shown = self.fresh(e).and_then(|f| f.value).unwrap_or_default();
                        date_in_shown_order(d, &shown)
                    })
                    .unwrap_or_else(|| text.to_string());
                // a value never ends in a press of Enter: in a chat box that would send it
                // (hk-review, 2026-12-18). One inside the text is put to the person first.
                let typed = typed.trim_end_matches(['\r', '\n']);
                if typed.contains('\n') {
                    self.ask_about_key("\n", None)?;
                }
                self.send_combo(self.select_all(), 1)?;
                if typed.is_empty() {
                    self.send_combo("delete", 1)?;
                } else {
                    self.type_text(typed)?;
                }
                Ok("typed")
            },
        })?;
        // round 1h (U): `set "x" (typed, accessibility value did not stick)` read like a failure
        // although the field held the value; when typing worked and reads back, say only that
        if !secret && acted.verified && acted.route.starts_with("typed") {
            return Ok(format!("typed {}", quoted(text)));
        }
        let shown = if secret {
            "set (value hidden)".to_string()
        } else {
            format!("set {}", quoted(text))
        };
        Ok(describe(&shown, &acted))
    }

    /// A date into a field that shows it as three boxes. 2026-12-18: the date typed as one text
    /// went into the boxes in their own order ("2027-09-20" became month 02, day 02, year 70920),
    /// and the field itself holds no value to read back, so even a right date read as a failure.
    /// Each box gets its own digits and is read back.
    fn set_date(
        &self,
        step: &Args,
        window: WindowRef,
        items: &[Element],
        parts: [usize; 3],
        iso: &(String, String, String),
        text: &str,
    ) -> StepResult<String> {
        let (year, month, day) = iso;
        let mut typed = true;
        for (at, (digits, part)) in
            parts
                .into_iter()
                .zip([(month, "month"), (day, "day"), (year, "year")])
        {
            let how = self
                .set_text(step, window, &items[at], digits)
                .map_err(|e| StepError::target(format!("the {part}: {}", e.message())))?;
            typed &= how.starts_with("typed");
        }
        Ok(match typed {
            true => format!("typed {}", quoted(text)),
            false => format!("set {} (accessibility)", quoted(text)),
        })
    }

    /// A slider put on a number: by its own action when it has one, else with the arrow keys, read
    /// back after every push until it says the number. 2026-12-18: a slider was no field at all
    /// for `fill` ("no option '11'").
    fn set_range(&self, window: WindowRef, e: &Element, text: &str) -> StepResult<String> {
        self.check_field(e)?;
        let Ok(want) = text.trim().parse::<f64>() else {
            return Err(StepError::value(format!(
                "{} is a slider: give it a number",
                quoted(&e.name)
            )));
        };
        let now = || {
            self.fresh(e)
                .and_then(|f| f.value)
                .and_then(|v| v.trim().parse::<f64>().ok())
        };
        let there = |v: f64| (v - want).abs() < 1e-9;
        let acted = self.act_verified(&Attempt {
            noun: "value",
            accessibility: &|| {
                if !e.affordances.contains(&Affordance::Value) {
                    return Ok(false);
                }
                self.be()
                    .perform(&e.id, ElementAction::SetValue(text.trim().to_string()))
            },
            verify: &|| match now() {
                Some(v) if there(v) => Verdict::Yes,
                Some(_) => Verdict::No,
                None => Verdict::Unknown,
            },
            fallback: &|| {
                self.focus_field(window, e)?;
                self.arrow_to(want, &now)?;
                Ok("keys")
            },
        });
        let acted = match (acted, now()) {
            // where it stands now says more than "did not take effect"
            (Err(_), Some(at)) if !there(at) => {
                return Err(StepError::target(format!(
                    "the slider stands at {at} and the arrow keys did not bring it to {}: it may \
                     move in steps that pass that number",
                    text.trim()
                )));
            }
            (acted, _) => acted?,
        };
        Ok(describe(&format!("set {}", quoted(text.trim())), &acted))
    }

    /// Steer a focused slider to `want` with the arrow keys: one push to learn how far a key moves
    /// it, then the rest at once, read back each time. Stops when it is there, when it no longer
    /// moves, or when the number lies between two places it can stand on.
    fn arrow_to(&self, want: f64, now: &dyn Fn() -> Option<f64>) -> StepResult<()> {
        const MOST_KEYS: u32 = 400;
        let mut per_key: Option<f64> = None;
        let mut sent = 0;
        for _ in 0..8 {
            let Some(at) = now() else {
                return Ok(());
            };
            let gap = (want - at).abs();
            if gap < 1e-9 || per_key.is_some_and(|k| gap < k * 0.5) {
                return Ok(());
            }
            let keys = per_key.map_or(1.0, |k| (gap / k).round().max(1.0));
            let keys = (keys as u32).min(MOST_KEYS - sent);
            if keys == 0 {
                return Ok(());
            }
            self.send_combo(if want > at { "right" } else { "left" }, keys)?;
            sent += keys;
            let end = self.now() + 0.4;
            let moved = loop {
                match now() {
                    Some(v) if (v - at).abs() > 1e-9 => break Some(v),
                    _ if self.now() >= end => break None,
                    _ => self.sleep(0.05),
                }
            };
            let Some(v) = moved else {
                return Ok(());
            };
            per_key = Some((v - at).abs() / f64::from(keys));
        }
        Ok(())
    }

    fn set_check(
        &self,
        step: &Args,
        window: WindowRef,
        e: &Element,
        want: bool,
    ) -> StepResult<String> {
        self.check_field(e)?;
        let word = if want { "checked" } else { "unchecked" };
        let state_of = |f: &Element| match f.state.toggle {
            Some(Toggle::On) => Some(true),
            Some(Toggle::Off) => Some(false),
            _ => None,
        };
        let now = self.fresh(e).unwrap_or_else(|| e.clone());
        if state_of(&now) == Some(want) {
            return Ok(format!("already {word}"));
        }
        self.ask_about_field(step, e)?;
        let at = e.rect.filter(|r| !r.is_empty()).map(|r| r.center());
        if let Some(c) = at {
            self.check_irreversible(Point { x: c.x, y: c.y }, step)?;
        }
        let verify = || match self.fresh(e).as_ref().and_then(state_of) {
            Some(s) if s == want => Verdict::Yes,
            Some(_) => Verdict::No,
            None => Verdict::Unknown,
        };
        let acted = self.act_verified(&Attempt {
            noun: "state",
            accessibility: &|| self.be().perform(&e.id, ElementAction::Press),
            verify: &verify,
            // round 1h (P): Space, then a real click, the way press reaches a control a page
            // ignores the accessibility action on; each read back before the next
            fallback: &|| {
                let how = self.focus_and_space(window, e)?;
                if self.settle_verdict(&verify, 0.3) != Verdict::No {
                    return Ok(how);
                }
                self.click_field(window, e)
            },
        })?;
        Ok(describe(word, &acted))
    }

    /// Ask-first for a checkbox or radio by its own name, as `press` does, also when it has no
    /// place on screen (hk-review 18).
    fn ask_about_field(&self, step: &Args, e: &Element) -> StepResult<()> {
        match e.rect.filter(|r| !r.is_empty()).map(|r| r.center()) {
            Some(c) => {
                self.ask_about_press(Point { x: c.x, y: c.y }, step, Some((&e.name, e.rect)))
            }
            None if super::ask_first::risky(&e.name) => {
                self.ask_about_press(Point::default(), step, Some((&e.name, None)))
            }
            None => Ok(()),
        }
    }

    /// A radio chosen.
    fn choose(&self, step: &Args, window: WindowRef, e: &Element) -> StepResult<String> {
        self.check_field(e)?;
        let chosen = |f: &Element| f.state.selected || f.state.toggle == Some(Toggle::On);
        if self.fresh(e).as_ref().is_some_and(chosen) {
            return Ok(format!("already chosen {}", quoted(&e.name)));
        }
        self.ask_about_field(step, e)?;
        if let Some(c) = e.rect.filter(|r| !r.is_empty()).map(|r| r.center()) {
            self.check_irreversible(Point { x: c.x, y: c.y }, step)?;
        }
        let acted = self.act_verified(&Attempt {
            noun: "choice",
            accessibility: &|| self.be().perform(&e.id, ElementAction::Press),
            verify: &|| match self.fresh(e) {
                Some(f) if chosen(&f) => Verdict::Yes,
                Some(_) => Verdict::No,
                None => Verdict::Unknown,
            },
            fallback: &|| self.focus_and_space(window, e),
        })?;
        Ok(describe(&format!("chose {}", quoted(&e.name)), &acted))
    }

    /// A real click at the centre of a field, with every click check. Round 1h (P).
    pub(super) fn click_field(&self, window: WindowRef, e: &Element) -> StepResult<&'static str> {
        self.input_guard()?;
        self.check_allowed(self.root_of(window))?;
        let c = self
            .fresh(e)
            .and_then(|f| f.rect)
            .or(e.rect)
            .filter(|r| !r.is_empty())
            .map(|r| r.center())
            .ok_or_else(|| StepError::target("the field has no position to click"))?;
        let p = Point { x: c.x, y: c.y };
        self.check_irreversible(p, &Args::new())?;
        self.host_at(p)?;
        self.be()
            .mouse_click(p, crate::backend::MouseButton::Left, 1, &|| {
                self.pointer_guard(p)
            })?;
        Ok("clicked")
    }

    /// Real-input route for a checkbox or radio: focus it and press Space (the mouse is used only
    /// when the control cannot take focus).
    fn focus_and_space(&self, window: WindowRef, e: &Element) -> StepResult<&'static str> {
        self.focus_field(window, e)?;
        self.send_combo("space", 1)?;
        Ok("keys")
    }

    fn set_select(
        &self,
        step: &Args,
        window: WindowRef,
        items: &[Element],
        at: usize,
        text: &str,
    ) -> StepResult<String> {
        let combo = &items[at];
        self.check_field(combo)?;
        self.check_outgoing(step, text)?;
        let opts = options_of(items, at);
        let names: Vec<String> = opts.iter().map(|&i| items[i].name.clone()).collect();
        let (label, option) = if names.is_empty() {
            (text.to_string(), None)
        } else {
            match pick_option(&names, text) {
                Some(n) => (names[n].clone(), Some(&items[opts[n]])),
                None => {
                    return Err(StepError::target(format!(
                        "no option {} (closest: {})",
                        quoted(text),
                        closest(&names, text).join(", ")
                    )));
                }
            }
        };
        let shows = |f: &Element| {
            f.value
                .as_deref()
                .is_some_and(|v| words_of(v) == words_of(&label))
        };
        let acted = self.act_verified(&Attempt {
            noun: "choice",
            accessibility: &|| match option {
                Some(o) => self.be().perform(&o.id, ElementAction::Press),
                None if combo.affordances.contains(&Affordance::Value) => self
                    .be()
                    .perform(&combo.id, ElementAction::SetValue(label.clone())),
                None => Ok(false),
            },
            verify: &|| match self.fresh(combo) {
                Some(f) if f.value.is_some() => {
                    if shows(&f) {
                        Verdict::Yes
                    } else {
                        Verdict::No
                    }
                }
                _ => match option.and_then(|o| self.fresh(o)) {
                    Some(o) if o.state.selected => Verdict::Yes,
                    _ => Verdict::Unknown,
                },
            },
            fallback: &|| {
                // keys pick the option by its first letters
                self.focus_field(window, combo)?;
                self.type_text(&label)?;
                Ok("typed")
            },
        })?;
        Ok(describe(&format!("chose {}", quoted(&label)), &acted))
    }
}

/// `set "x" (accessibility)`, or `... (typed, accessibility value did not stick)`; an unconfirmed
/// change says so.
fn describe(what: &str, a: &Acted) -> String {
    if a.verified {
        // round 1h (U): the route that worked and read back; why the first one did not is noise
        let how = a.route.split(", ").next().unwrap_or(&a.route);
        format!("{what} ({how})")
    } else {
        format!("{what} ({}, not read back)", a.route)
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    fn iso(s: &str) -> (String, String, String) {
        iso_date(s).unwrap()
    }

    #[test]
    fn a_date_is_written_in_the_order_the_field_shows() {
        assert_eq!(
            date_in_shown_order(&iso("2027-01-15"), "mm/dd/yyyy").as_deref(),
            Some("01/15/2027")
        );
        assert_eq!(
            date_in_shown_order(&iso("2027-01-15"), "dd.mm.yyyy").as_deref(),
            Some("15.01.2027")
        );
        assert_eq!(
            date_in_shown_order(&iso("2027-1-5"), "YYYY-MM-DD").as_deref(),
            Some("2027-01-05")
        );
        assert_eq!(date_in_shown_order(&iso("2027-01-15"), ""), None);
        assert_eq!(date_in_shown_order(&iso("2027-01-15"), "01/15/2027"), None);
    }

    #[test]
    fn values_compare_the_way_a_person_would() {
        assert!(same_value("a\r\nb ", "a\nb", false));
        assert!(same_value("42", "42.0", false));
        assert!(!same_value("42", "43", false));
        assert!(same_value("2027-01-15", "01/15/2027", true));
        assert!(!same_value("2027-01-15", "01/16/2027", true));
    }

    #[test]
    fn options_match_by_words_then_by_a_unique_start() {
        let names: Vec<String> = ["Texas", "Tennessee", "New Jersey", "New Mexico"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick_option(&names, "texas"), Some(0));
        assert_eq!(pick_option(&names, "New J"), Some(2));
        assert_eq!(pick_option(&names, "New"), None, "two start with it");
        assert_eq!(pick_option(&names, "Narnia"), None);
        assert_eq!(closest(&names, "Tex")[0], "Texas");
    }
}
