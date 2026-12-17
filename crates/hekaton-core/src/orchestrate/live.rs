//! The live view (2026-12-17): one short history of what the screen did.
//!
//! Everything that looks at the screen anyway writes its looks here: the wait for a calm screen after
//! a step, a rule that watches, a chase, a wait. While a call sleeps and between two calls, one thread
//! looks about 20 times a second, so the history has no hole while the model thinks. From it come
//! answers nobody had before: how long has nothing moved, what came to the front and when, which part
//! of the screen was busy and for how long.
//!
//! A look is a small picture compared with the one before it. What is kept is which of 1,296 cells
//! changed, never the picture, and the title of the window in front. No model is asked, nothing is
//! trained and nothing leaves this process.
//!
//! `wait` with `until` is the way a model uses it: it hands the watching over and is woken for one of
//! three things only, the finish it named, a surprise (another window, another page) or no progress.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::Ctx;
use super::actions::StepOut;
use super::args::{Args, float_or};
use super::cells::{self, COLS, Cells, ROWS};
use super::error::{StepError, StepResult};
use super::reflex::{Live, parse_cond};
use crate::backend::{Backend, Image, Rect, WindowRef};
use crate::textutil::{fmt_g, py_repr};

/// Seconds between two looks of the thread: 20 a second.
pub(crate) const LOOK_S: f64 = 0.05;
/// The thread may spend this share of its time looking. Where a look is dear (no fast capture, a
/// remote session) it looks less often instead of taking the processor.
pub(crate) const SHARE: f64 = 0.1;
/// How far back the history goes.
const KEEP_S: f64 = 120.0;
/// The thread stops looking this long after the last call: nobody is going to ask.
const IDLE_S: f64 = 20.0;
/// Two looks further apart than this leave a hole: what happened in it is not known.
const HOLE_S: f64 = 0.3;
/// The size of a look, the same for everyone who writes one.
pub(crate) const LOOK_SIZE: (u32, u32) = (320, 180);
/// A watching wait ends by itself when nothing has moved for this long.
const STALL_S: f64 = 5.0;
/// Seconds a watching wait takes when the step names none.
const WATCH_S: f64 = 30.0;
/// Between two readings of the page while watching.
const READ_S: f64 = 0.3;

struct Seen {
    t: f64,
    changed: Cells,
}

/// The window in front, from `t` on.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Front {
    pub t: f64,
    pub window: Option<WindowRef>,
    pub title: String,
}

#[derive(Default)]
struct State {
    region: Option<Rect>,
    last: Option<Image>,
    looks: VecDeque<Seen>,
    fronts: VecDeque<Front>,
    /// Calls that are running, and when the last one began or ended.
    running: u32,
    called: f64,
}

/// See the module.
#[derive(Default)]
pub(crate) struct Watcher {
    st: Mutex<State>,
    /// Looks the watcher took itself, and the real time they cost, in microseconds.
    own: AtomicU64,
    busy_us: AtomicU64,
}

fn secs(s: f64) -> String {
    format!("{} s", fmt_g((s.max(0.0) * 10.0).round() / 10.0))
}

/// Where on the screen a set of cells lies, in words.
fn place(cells: &Cells) -> String {
    let Some((c0, r0, c1, r1, n)) = cells.span() else {
        return "nothing".into();
    };
    if n * 2 >= COLS * ROWS {
        return "most of the screen".into();
    }
    let third = |lo: usize, hi: usize, of: usize| ((lo + hi + 1) * 3 / (2 * of)).min(2);
    let (col, row) = (third(c0, c1, COLS), third(r0, r1, ROWS));
    let across = ["left", "", "right"][col];
    let down = ["top", "", "bottom"][row];
    match (down, across) {
        ("", "") => "a part in the middle".into(),
        ("", side) => format!("a part on the {side}"),
        (end, "") => format!("a part at the {end}"),
        (end, side) => format!("a part at the {end} {side}"),
    }
}

impl Watcher {
    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A call begins: its part of the screen is the one to watch from now on.
    pub(crate) fn begin(&self, t: f64, region: Rect) {
        let mut s = self.st();
        if s.region != Some(region) {
            // cells of another area do not compare
            s.region = Some(region);
            s.last = None;
            s.looks.clear();
        }
        s.running += 1;
        s.called = t;
    }

    /// A call is over.
    pub(crate) fn end(&self, t: f64) {
        let mut s = self.st();
        s.running = s.running.saturating_sub(1);
        s.called = t;
    }

    /// Has the thread a reason to look? While a call runs, and for a while after one.
    pub(crate) fn wanted(&self, t: f64) -> bool {
        let s = self.st();
        s.region.is_some() && (s.running > 0 || t - s.called < IDLE_S)
    }

    /// One look somebody took of `region` at `t`: a picture of [`LOOK_SIZE`].
    pub(crate) fn note(&self, t: f64, region: Rect, img: &Image) {
        let mut s = self.st();
        if s.region != Some(region) || s.looks.back().is_some_and(|l| t - l.t < 0.004) {
            return;
        }
        let Ok(small) = cells::small(img) else {
            return;
        };
        let changed = match &s.last {
            Some(prev) if (prev.width(), prev.height()) == (small.width(), small.height()) => {
                cells::changed(prev, &small)
            }
            // nothing to compare it with: the history starts again here
            _ => {
                s.looks.clear();
                Cells::none()
            }
        };
        s.looks.push_back(Seen { t, changed });
        s.last = Some(small);
        while s.looks.front().is_some_and(|l| t - l.t > KEEP_S) {
            s.looks.pop_front();
        }
    }

    /// The window in front at `t`.
    pub(crate) fn front(&self, t: f64, window: Option<WindowRef>, title: &str) {
        let mut s = self.st();
        if s.fronts
            .back()
            .is_some_and(|f| f.window == window && f.title == title)
        {
            return;
        }
        s.fronts.push_back(Front {
            t,
            window,
            title: title.to_string(),
        });
        // the one before the history began still says what was in front then
        while s.fronts.len() > 1 && s.fronts.get(1).is_some_and(|f| t - f.t > KEEP_S) {
            s.fronts.pop_front();
        }
    }

    /// How long the thread waits after a look that took `cost` seconds: [`LOOK_S`], or longer when
    /// the look was dear, so that looking never takes more than [`SHARE`] of one processor.
    pub(crate) fn gap_after(cost: f64) -> f64 {
        (cost / SHARE).clamp(LOOK_S, 1.0)
    }

    /// A look of the watcher's own, at most one in [`LOOK_S`] whoever asks: when somebody else has
    /// just looked, that look stands.
    pub(crate) fn pump(&self, be: &dyn Backend, t: f64) {
        let region = {
            let s = self.st();
            match s.region {
                Some(r) if s.looks.back().is_none_or(|l| t - l.t >= LOOK_S * 0.8) => r,
                _ => return,
            }
        };
        let began = std::time::Instant::now();
        if let Ok(img) = be.capture_preview(region, LOOK_SIZE.0, LOOK_SIZE.1) {
            self.note(t, region, &img);
        }
        let window = be.foreground_window().ok().flatten();
        let title = window
            .and_then(|w| be.window_info(w).ok())
            .map(|i| i.title)
            .unwrap_or_default();
        self.front(t, window, &title);
        self.own.fetch_add(1, Ordering::Relaxed);
        self.busy_us
            .fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    }

    /// For how long nothing has changed, as far back as the looks leave no hole. `None` when there
    /// is no fresh look: then nobody knows.
    pub(crate) fn still_for(&self, now: f64) -> Option<f64> {
        let s = self.st();
        let mut next = now;
        let mut since = None;
        for l in s.looks.iter().rev() {
            if next - l.t > HOLE_S {
                break;
            }
            if !l.changed.is_empty() {
                // it changed some time between this look and the one before
                since = Some(l.t);
                break;
            }
            (next, since) = (l.t, Some(l.t));
        }
        since.map(|t| now - t)
    }

    /// What the screen did between `from` and `now`, oldest first, in at most four short lines.
    /// `name` says how a window may be called in a reply.
    pub(crate) fn story(
        &self,
        from: f64,
        now: f64,
        name: &dyn Fn(&Front) -> String,
    ) -> Vec<String> {
        let s = self.st();
        let mut events: Vec<(f64, String)> = Vec::new();
        let mut before = s.fronts.iter().rev().find(|f| f.t <= from);
        for f in s.fronts.iter().filter(|f| f.t > from && f.t <= now) {
            // the first one ever seen is where things stood, not something that happened
            let what = match before {
                Some(b) if b.window == f.window => Some("the title became"),
                Some(_) => Some("to the front came"),
                None => None,
            };
            if let Some(what) = what {
                events.push((f.t, format!("{what} {} ({} ago)", name(f), secs(now - f.t))));
            }
            before = Some(f);
        }
        // movement: looks with changes that follow each other closely are one stretch
        let mut runs: Vec<(f64, f64, Cells)> = Vec::new();
        let (mut first, mut looks) = (None, 0);
        for l in s.looks.iter().filter(|l| l.t > from && l.t <= now) {
            first.get_or_insert(l.t);
            looks += 1;
            if l.changed.is_empty() {
                continue;
            }
            match runs.last_mut() {
                Some((_, end, cells)) if l.t - *end <= HOLE_S => {
                    *end = l.t;
                    cells.add(&l.changed);
                }
                _ => runs.push((l.t, l.t, l.changed.clone())),
            }
        }
        let moved = runs.len();
        for (a, b, cells) in runs.into_iter().skip(moved.saturating_sub(3)) {
            let line = if now - b < 2.0 * LOOK_S + 0.05 {
                format!("{} has been changing for {}", place(&cells), secs(now - a))
            } else {
                format!(
                    "{} changed for {}, still since ({} ago)",
                    place(&cells),
                    secs((b - a).max(LOOK_S)),
                    secs(now - b)
                )
            };
            events.push((a, line));
        }
        if moved == 0
            && looks >= 3
            && let Some(first) = first
        {
            events.push((
                now,
                format!("nothing on the screen changed in {}", secs(now - first)),
            ));
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let skip = events.len().saturating_sub(4);
        events.into_iter().skip(skip).map(|e| e.1).collect()
    }

    /// How many looks the history holds.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> usize {
        self.st().looks.len()
    }

    /// Looks the watcher took itself, and the share of one processor they cost while it watched.
    pub(crate) fn cost(&self) -> (u64, f64) {
        let looks = self.own.load(Ordering::Relaxed);
        let busy = self.busy_us.load(Ordering::Relaxed) as f64 / 1e6;
        (
            looks,
            if looks == 0 {
                0.0
            } else {
                busy / (looks as f64 * LOOK_S)
            },
        )
    }
}

impl Ctx<'_> {
    /// One look for the history, from a loop that is watching anyway.
    pub(crate) fn live_look(&self) {
        self.c.live.pump(self.be(), self.now());
    }

    /// How a window may be called in a reply: by its title, when this call may read it.
    fn front_name(&self, f: &Front) -> String {
        match f.window {
            Some(w) if self.text_allowed(w) && !f.title.trim().is_empty() => py_repr(&f.title),
            Some(_) => "another app".into(),
            None => "no window".into(),
        }
    }

    /// The line a long wait adds about what the screen did meanwhile, or nothing.
    pub(crate) fn meanwhile(&self, from: f64) -> String {
        let story = self.c.live.story(from, self.now(), &|f| self.front_name(f));
        if story.is_empty() {
            String::new()
        } else {
            format!("; meanwhile: {}", story.join("; "))
        }
    }

    /// `wait` with `until`: watch here, and come back for one of three things only: what the step
    /// waits for is there, something unexpected came up (another window, another page), or nothing
    /// has moved for [`STALL_S`]. Otherwise after `duration`.
    pub(super) fn run_watch(&self, step: &Args) -> StepResult<StepOut> {
        self.refuse_wait_after_failure()?;
        let until = step.get("until").unwrap_or(&Value::Null);
        let cond = parse_cond(until, "wait until", true).map_err(StepError::value)?;
        if cond.has_region() {
            return Err(StepError::value(
                "wait until takes text, gone_text, title or number; to wait for a part of the \
                 screen to change use loop with changed=[x0,y0,x1,y1]",
            ));
        }
        let page_turn_expected = cond.has_title();
        let mut until = Live::of(cond);
        // `timeout` says the same as `duration` here, as it does for wait_for_text
        let named = ["duration", "timeout"]
            .into_iter()
            .find(|k| step.get(*k).is_some_and(|v| !v.is_null()));
        let mut d = float_or(step, named.unwrap_or("duration"), WATCH_S)?.clamp(0.5, 115.0);
        if let Some(deadline) = self.o.deadline {
            let left = deadline.saturating_sub(self.clock().now()).as_secs_f64();
            if named.is_none() {
                // no time was asked for: what the call has left, less a moment for the picture
                d = d.min((left - 2.0).max(0.5));
            } else if d > left {
                return Err(StepError::value(format!(
                    "wait of {}s is longer than the {left:.0}s left in this call; pass budget_ms (up \
                     to 120000) to wait that long",
                    fmt_g(d)
                )));
            }
        }
        // a wait only looks: it raises no window and does not wait for the person at the mouse
        let mut watch = self.watch_front()?;
        let start = self.now();
        let window = self.fg_root();
        let title = |w: Option<WindowRef>| w.and_then(|w| self.info(w)).map(|i| i.title);
        let title_at_start = title(window);
        let mut read_at = start;
        let why = loop {
            self.check_cancelled()?;
            let now = self.now();
            self.c.live.pump(self.be(), now);
            if now >= read_at {
                read_at = now + READ_S;
                if let Some(look) = self.look(&mut watch)
                    && self.holds(&mut watch, &look, &mut until, false)? == Some(true)
                {
                    break format!("{} is there", until.words());
                }
                let front = self.fg_root();
                if front != window {
                    let name = front.map_or("no window".to_string(), |w| {
                        self.front_name(&Front {
                            t: now,
                            window: Some(w),
                            title: title(Some(w)).unwrap_or_default(),
                        })
                    });
                    break format!("something else came to the front ({name})");
                }
                let now_title = title(window);
                if !page_turn_expected && now_title != title_at_start {
                    // its title only for a call that may read this window
                    let name = match (window, now_title) {
                        (Some(w), Some(t)) if self.text_allowed(w) && !t.trim().is_empty() => {
                            format!(" ({})", py_repr(&t))
                        }
                        _ => String::new(),
                    };
                    break format!("the window is on another page{name}");
                }
            }
            if now - start >= d {
                break format!("{} did not come in {}", until.words(), secs(d));
            }
            if now - start >= STALL_S && self.c.live.still_for(now).is_some_and(|s| s >= STALL_S) {
                break format!(
                    "nothing on the screen has changed for {}, and {} is not there",
                    secs(STALL_S),
                    until.words()
                );
            }
            self.sleep_checked(LOOK_S)?;
        };
        let took = self.now() - start;
        Ok((
            format!(
                "waited {took:.1}s, back because {why}{}",
                self.meanwhile(start)
            ),
            None,
        ))
    }
}
