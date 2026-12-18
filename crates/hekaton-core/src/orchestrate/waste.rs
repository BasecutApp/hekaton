//! The guard against useless repeats (2026-12-17). In three recorded races a model sent the same spot
//! 40 to 78 times in one list at a target that had moved on; the list ran to its end before anyone
//! looked. Here a list that presses one spot again and again is watched: three presses with no
//! progress and the rest of the list is cancelled, with the reason, the count and a fresh picture.
//!
//! Progress is a changed text, a counter, the pressed control's own state, or a change in a part of the
//! window that was still before. "Some pixels changed" is not progress: what moves or ticks without
//! being pressed is found by watching for a moment without pressing, and does not count.
//!
//! Left alone: up to three presses, presses that say what they wait for (`expect`, `until`, `when`,
//! `repeat`) and loops, which have a limit of their own.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;

use super::Ctx;
use super::cells::{self, Cells};
use super::error::{StepError, StepResult};
use crate::backend::{Image, Rect, WindowRef};
use crate::textutil::fmt_g;

/// This many presses of one spot in a row are watched.
const WATCHED: usize = 4;
/// After the first check, one more each time this many presses have gone out.
const EVERY: usize = 5;
/// Two coordinates this close are the same spot.
const NEAR: f64 = 5.0;
/// How long a press may take to show what it did, before it counts as having done nothing.
const LATE_S: f64 = 0.6;
/// Watching without pressing, to tell a clock or an animation from an answer.
const QUIET_S: f64 = 1.1;
/// How long a list that did nothing is remembered.
const REMEMBER: Duration = Duration::from_secs(180);

/// What a press is aimed at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Spot {
    At(String, f64, f64),
    Named(String),
}

impl Spot {
    fn same(&self, other: &Spot) -> bool {
        match (self, other) {
            (Spot::At(a, x, y), Spot::At(b, v, w)) => {
                a == b && (x - v).abs() <= NEAR && (y - w).abs() <= NEAR
            }
            (a, b) => a == b,
        }
    }

    /// The very same point, or the same name.
    fn exactly(&self, other: &Spot) -> bool {
        match (self, other) {
            (Spot::At(a, x, y), Spot::At(b, v, w)) => a == b && x == v && y == w,
            (a, b) => a == b,
        }
    }

    fn words(&self) -> String {
        match self {
            Spot::At(_, x, y) => format!("[{}, {}]", fmt_g(*x), fmt_g(*y)),
            Spot::Named(n) => n.clone(),
        }
    }
}

/// The spot a step presses. `None` for any other step and for a press that says what it waits for.
fn spot_of(step: &Value) -> Option<Spot> {
    if ["expect", "until", "when", "repeat"]
        .iter()
        .any(|k| step.get(k).is_some_and(crate::config::truthy))
    {
        return None;
    }
    let action = step.get("action").and_then(Value::as_str)?.trim();
    let text = || {
        let t = step.get("text")?;
        let t = t.as_str().map_or_else(|| t.to_string(), str::to_string);
        let near = step.get("near").and_then(Value::as_str).unwrap_or("");
        Some(
            format!("{} {near}", t.trim().to_lowercase())
                .trim()
                .to_string(),
        )
    };
    match action {
        "press" | "click_text" => Some(Spot::Named(format!("{action} {:?}", text()?))),
        "left_click" | "right_click" | "middle_click" | "double_click" | "triple_click" => {
            let pair = |key: &str, times: f64| {
                let l = step.get(key)?.as_array()?;
                let n = |i: usize| l.get(i).and_then(Value::as_f64);
                Some((n(0)? * times, n(1)? * times))
            };
            let (x, y) = pair("coordinate", 1.0).or_else(|| pair("at", 1000.0))?;
            Some(Spot::At(action.to_string(), x, y))
        }
        _ => None,
    }
}

/// A step that may stand between two presses without making them something else.
fn between(step: &Value) -> bool {
    matches!(
        step.get("action").and_then(Value::as_str).map(str::trim),
        Some("wait" | "screenshot" | "zoom" | "mouse_move" | "cursor_position")
    )
}

/// Digits as `#`, so that "12 points" and "13 points" are the same line with another number.
/// One thing of a page as a line: its name, its value and its state. Never a password.
pub(super) fn line_of(e: &crate::backend::Element) -> String {
    let value = e.value.as_deref().filter(|_| !e.password).unwrap_or("");
    let words = format!("{} {value} {}", e.name, e.state.flags().join(" "));
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn mask(line: &str) -> String {
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").expect("valid"));
    DIGITS.replace_all(line, "#").into_owned()
}

fn numbers(line: &str) -> Vec<f64> {
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:\.\d+)?").expect("valid"));
    let found = NUMBER.find_iter(line);
    found.filter_map(|m| m.as_str().parse().ok()).collect()
}

/// What can be told about the window at one moment.
struct Evidence {
    window: WindowRef,
    area: Rect,
    lines: Vec<String>,
    control: Option<String>,
    view: Option<Image>,
}

/// What changed between two looks.
#[derive(Default)]
struct Change {
    /// Nothing but a press explains it.
    sure: bool,
    /// Lines (masked) with another number, which a clock does too.
    lines: HashSet<String>,
    cells: Option<Cells>,
}

impl Change {
    fn any(&self) -> bool {
        self.sure || !self.lines.is_empty() || self.cells.as_ref().is_some_and(|c| !c.is_empty())
    }
}

/// `presses`: how many went out between the two looks.
fn compare(a: &Evidence, b: &Evidence, presses: usize) -> Change {
    let mut out = Change {
        sure: a.window != b.window || a.control != b.control,
        ..Change::default()
    };
    let count = |l: &[String]| {
        let mut m: HashMap<String, i32> = HashMap::new();
        for s in l {
            *m.entry(s.clone()).or_default() += 1;
        }
        m
    };
    let (was, is) = (count(&a.lines), count(&b.lines));
    let only = |x: &HashMap<String, i32>, y: &HashMap<String, i32>| -> Vec<String> {
        let new = x.iter().filter(|(k, n)| y.get(*k).unwrap_or(&0) < *n);
        new.map(|(k, _)| k.clone()).collect()
    };
    let (gone, new) = (only(&was, &is), only(&is, &was));
    for line in &new {
        let shape = mask(line);
        let Some(old) = gone.iter().find(|g| mask(g) == shape) else {
            out.sure = true; // other words
            continue;
        };
        let steps = presses as f64;
        let counted = numbers(old).iter().zip(numbers(line)).any(|(x, y)| {
            let d = (y - x).abs();
            d > 0.0 && presses > 1 && d % steps == 0.0
        });
        // one more for each press: a counter; anything else may be a clock
        if counted && !line.contains(':') {
            out.sure = true;
        } else {
            out.lines.insert(shape);
        }
    }
    if new.is_empty() && !gone.is_empty() {
        out.sure = true;
    }
    if let (Some(p), Some(q)) = (&a.view, &b.view) {
        out.cells = Some(cells::changed(p, q));
    }
    out
}

/// The spot that did nothing, and how the window looked then.
#[derive(Debug, Clone)]
pub(crate) struct Wasted {
    spot: Spot,
    window: WindowRef,
    page: Vec<String>,
    presses: usize,
    at: Duration,
}

/// The guard over one list.
pub(super) struct Guard {
    /// For each step, its run and its place in it.
    place: HashMap<usize, (usize, usize)>,
    runs: Vec<(Spot, usize)>,
    base: Option<(usize, Evidence)>,
    /// This run's answer was told from the pixels once, so it is not doubted again.
    trusted: bool,
    page: Option<(WindowRef, String, Spot)>,
}

impl Guard {
    pub(super) fn new(steps: &[Value]) -> Self {
        let mut g = Guard {
            place: HashMap::new(),
            runs: Vec::new(),
            base: None,
            trusted: false,
            page: None,
        };
        // the spot a run began at, its steps, and every point of it
        let mut open: Option<(Spot, Vec<usize>, Vec<Spot>)> = None;
        let mut close = |open: &mut Option<(Spot, Vec<usize>, Vec<Spot>)>| {
            let Some((spot, at, points)) = open.take().filter(|(_, at, _)| at.len() > 1) else {
                return;
            };
            // Presses close together that never name one point twice are a search, not a repeat: a
            // list that tries 36 neighbouring points one after the other (2026-12-18: a hunt for a
            // single pixel was cut after three presses as "pressed 3 times", and the game took 48 s
            // where it had taken 7). One point named twice makes it a repeat again, so two points
            // pressed in turn are still watched.
            let search = points
                .iter()
                .enumerate()
                .all(|(n, p)| !points[..n].iter().any(|q| q.exactly(p)));
            if search {
                return;
            }
            for (n, i) in at.iter().enumerate() {
                g.place.insert(*i, (g.runs.len(), n + 1));
            }
            g.runs.push((spot, at.len()));
        };
        for (i, step) in steps.iter().enumerate() {
            match spot_of(step) {
                Some(s) => match &mut open {
                    Some((spot, at, points)) if spot.same(&s) => {
                        at.push(i);
                        points.push(s);
                    }
                    _ => {
                        close(&mut open);
                        open = Some((s.clone(), vec![i], vec![s]));
                    }
                },
                None if between(step) => {}
                None => close(&mut open),
            }
        }
        close(&mut open);
        g
    }
}

impl Ctx<'_> {
    /// Before step `i` runs. An error means it and the rest of the list are not sent.
    pub(super) fn waste_check(&self, g: &mut Guard, i: usize, step: &Value) -> StepResult<()> {
        self.page_check(g, step)?;
        let Some(&(run, n)) = g.place.get(&i) else {
            return Ok(());
        };
        let (spot, total) = g.runs[run].clone();
        if n == 1 {
            (g.base, g.trusted) = (None, false);
            return self.refuse_again(&spot, total);
        }
        if total < WATCHED {
            return Ok(());
        }
        if n == 2 {
            g.base = self.evidence().map(|e| (n, e));
            return Ok(());
        }
        if n < WATCHED || !(n - WATCHED).is_multiple_of(EVERY) {
            return Ok(());
        }
        let Some((since, base)) = g.base.take() else {
            return Ok(());
        };
        match self.progress(&base, n - since, &mut g.trusted)? {
            Some(now) => {
                g.base = Some((n, now));
                Ok(())
            }
            None => {
                self.c.mem().wasted = Some(Wasted {
                    spot: spot.clone(),
                    window: base.window,
                    page: base.lines.iter().map(|l| mask(l)).collect(),
                    presses: n - 1,
                    at: self.clock().now(),
                });
                Err(StepError::runtime(format!(
                    "{} was pressed {} times and the last {} changed nothing that counts (no text, no \
                     counter, not the control, no part of the window that was still), so the other {} \
                     and the rest of the list were not sent. Look at the new picture first: the target may \
                     have moved, or want the keyboard (Tab to it, then Space). If it really takes {total} \
                     presses that show nothing, say so: loop(repeat={total}, steps=[...])",
                    spot.words(),
                    n - 1,
                    n - since,
                    total + 1 - n,
                )))
            }
        }
    }

    /// The same repeat that did nothing a moment ago, on a page that still says the same.
    fn refuse_again(&self, spot: &Spot, total: usize) -> StepResult<()> {
        let (window, page, presses, age) = {
            let mem = self.c.mem();
            let Some(w) = mem.wasted.as_ref().filter(|w| w.spot.same(spot)) else {
                return Ok(());
            };
            let age = self.clock().now().saturating_sub(w.at);
            (w.window, w.page.clone(), w.presses, age)
        };
        if age > REMEMBER || self.fg_root() != Some(window) {
            return Ok(());
        }
        let now = self.evidence().map(|e| e.lines).unwrap_or_default();
        if now.iter().map(|l| mask(l)).ne(page) {
            self.c.mem().wasted = None;
            return Ok(());
        }
        Err(StepError::target(format!(
            "not sent: {} was pressed {presses} times {:.0} s ago and it did nothing, and the page still \
             says the same; {total} more will not help. Find another way, or press it once and look",
            spot.words(),
            age.as_secs_f64()
        )))
    }

    /// A click by coordinates right after a click that opened another page: the spot was chosen on a
    /// picture of the page before.
    fn page_check(&self, g: &mut Guard, step: &Value) -> StepResult<()> {
        let before = g.page.take();
        let spot = spot_of(step).filter(|s| matches!(s, Spot::At(..)));
        let Some(spot) = spot else {
            return Ok(());
        };
        let title = |w: WindowRef| {
            let t = self.info(w)?.title;
            let bare = mask(&t).replace("(#)", "");
            Some(
                bare.replace(['*', '\u{2022}', '\u{25cf}'], "")
                    .trim()
                    .to_string(),
            )
        };
        let Some(w) = self.fg_root().filter(|w| self.is_browser(*w)) else {
            return Ok(());
        };
        let Some(now) = title(w) else {
            return Ok(());
        };
        if let Some((old, was, at)) = &before
            && *old == w
            && *was != now
            && !at.same(&spot)
        {
            let shown = |t: &str| crate::textutil::py_repr(&t.chars().take(80).collect::<String>());
            return Err(StepError::runtime(format!(
                "the click before opened another page ({} is now {}), so {} and the rest were not \
                 sent: that spot was chosen on the old page. Look at the new picture, or use click_text, or \
                 put expect on the step if you know the page",
                shown(was),
                shown(&now),
                spot.words()
            )));
        }
        g.page = Some((w, now, spot));
        Ok(())
    }

    /// What the window says: one line for each thing that has a name, with its value and its state.
    pub(super) fn page_lines(&self, window: WindowRef) -> Vec<String> {
        let named = self.named_raw(window).unwrap_or_default();
        named.iter().map(line_of).collect()
    }

    fn evidence(&self) -> Option<Evidence> {
        let window = self.fg_root().filter(|w| self.text_allowed(*w))?;
        let info = self.info(window)?;
        let area = info.rect.intersect(&self.display_rect())?;
        let t0 = std::time::Instant::now();
        let lines = self.page_lines(window);
        let p = self.c.mem().last_point;
        let hit = p.and_then(|p| self.be().element_at(p, 0, super::secs(0.25)).ok().flatten());
        let control = hit.map(|h| {
            let e = &h.element;
            let value = e.value.as_deref().filter(|_| !e.password);
            format!(
                "{:?} {:?} {value:?} {} {:?}",
                e.role, e.name, e.enabled, e.state
            )
        });
        let view = self.grab(area).and_then(|i| cells::small(&i)).ok();
        crate::prof::step_done("(waste guard: look)".into(), t0.elapsed());
        Some(Evidence {
            window,
            area,
            lines,
            control,
            view,
        })
    }

    /// Did `presses` presses since `base` do anything? The window as it is now when they did.
    fn progress(
        &self,
        base: &Evidence,
        presses: usize,
        trusted: &mut bool,
    ) -> StepResult<Option<Evidence>> {
        let end = self.now() + LATE_S;
        let (now, mut change) = loop {
            let Some(now) = self.evidence() else {
                return Ok(self.evidence()); // nothing can be told here, so nothing is stopped
            };
            let change = compare(base, &now, presses);
            if change.sure || (*trusted && change.any()) {
                return Ok(Some(now));
            }
            if change.any() || self.now() >= end {
                break (now, change);
            }
            self.sleep_checked(0.05)?;
        };
        if !change.any() {
            return Ok(None);
        }
        // a number or some pixels: watch without pressing, and take away what changes by itself
        let mut moving = Cells::none();
        let end = self.now() + QUIET_S;
        while self.now() < end {
            self.sleep_checked(0.1)?;
            let Some(later) = self.evidence() else { break };
            let alone = compare(&now, &later, 0);
            if alone.sure && later.window == now.window {
                return Ok(Some(later)); // a late answer
            }
            change.lines.retain(|l| !alone.lines.contains(l));
            if let Some(c) = &alone.cells {
                moving.add(c);
            }
        }
        if let Some(c) = &mut change.cells {
            *c = c.without(&moving);
            // on a page that moves by itself, only the place that was pressed can say anything
            if !moving.is_empty() {
                let p = self.c.mem().last_point;
                *c = p.map_or_else(Cells::none, |p| c.within(&Cells::around(p, now.area)));
            }
        }
        *trusted = change.any();
        Ok(change.any().then_some(now))
    }
}
