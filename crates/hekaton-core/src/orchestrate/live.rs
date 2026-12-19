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
use crate::backend::{Backend, Image, Point, Rect, WindowRef};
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
/// Two looks this far apart that show the same still say nothing changed in between: a slow capture
/// or a long read of the page leaves such holes, and a standstill has to be noticed all the same.
const STILL_HOLE_S: f64 = 1.5;
/// The size of a look, the same for everyone who writes one.
pub(crate) const LOOK_SIZE: (u32, u32) = crate::settle::PREVIEW_SIZE;
/// A watching wait ends by itself when nothing has moved for this long.
const STALL_S: f64 = 5.0;
/// Seconds a watching wait takes when the step names none.
const WATCH_S: f64 = 30.0;
/// Between two readings of the page while watching.
const READ_S: f64 = 0.3;
/// A new title means another page when this share of the screen changes with it. A title that only
/// counts ("45% - Export") changes nothing else.
const TURN_SHARE: f64 = 0.2;
/// How long after a new title the page may take to change with it.
const TURN_S: f64 = 1.5;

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
    /// When the watcher last tried a look of its own, whether it got one or not.
    pumped: Option<f64>,
}

/// See the module.
#[derive(Default)]
pub(crate) struct Watcher {
    st: Mutex<State>,
    /// Looks the watcher took itself, and the real time they cost, in microseconds.
    own: AtomicU64,
    busy_us: AtomicU64,
    /// The thread that looks, parked while nothing is to be watched.
    sleeper: std::sync::OnceLock<std::thread::Thread>,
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
        // while another call runs, its part of the screen stays the one that is watched
        if s.region != Some(region) && s.running == 0 {
            // cells of another area do not compare
            s.region = Some(region);
            s.last = None;
            s.looks.clear();
        }
        s.running += 1;
        s.called = t;
        drop(s);
        // the thread sleeps until a call comes (it used to wake 4 times a second for nothing)
        if let Some(th) = self.sleeper.get() {
            th.unpark();
        }
    }

    /// The watching thread, so that a call can wake it.
    pub(crate) fn set_sleeper(&self, th: std::thread::Thread) {
        let _ = self.sleeper.set(th);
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
        // a look that began earlier may report later: the list stays in order
        let t = s.fronts.back().map_or(t, |f| t.max(f.t));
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
            let mut s = self.st();
            let due = |last: Option<f64>| last.is_none_or(|l| t - l >= LOOK_S * 0.8);
            match s.region {
                Some(r) if due(s.pumped) && due(s.looks.back().map(|l| l.t)) => {
                    s.pumped = Some(t);
                    r
                }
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
    #[cfg(test)]
    pub(crate) fn still_for(&self, now: f64) -> Option<f64> {
        self.still_but(now, &Cells::none())
    }

    /// For how long nothing has changed outside the cells of `ignore`: what a call's pictures
    /// leave out does not keep its wait going, and is not told either.
    pub(crate) fn still_but(&self, now: f64, ignore: &Cells) -> Option<f64> {
        let s = self.st();
        let mut next = now;
        let mut since = None;
        for l in s.looks.iter().rev() {
            // the newest look has to be fresh; further back a hole is fine while nothing changed
            // across it
            let hole = if since.is_none() {
                HOLE_S
            } else {
                STILL_HOLE_S
            };
            if next - l.t > hole {
                break;
            }
            if !l.changed.without(ignore).is_empty() {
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
    #[cfg(test)]
    pub(crate) fn story(
        &self,
        from: f64,
        now: f64,
        name: &dyn Fn(&Front) -> String,
    ) -> Vec<String> {
        self.story_but(from, now, &Cells::none(), name)
    }

    /// The story, without what changed in the cells of `ignore`.
    pub(crate) fn story_but(
        &self,
        from: f64,
        now: f64,
        ignore: &Cells,
        name: &dyn Fn(&Front) -> String,
    ) -> Vec<String> {
        // what is needed is taken out first: `name` asks the desktop about a window, and the
        // thread must not wait for that
        let mut runs: Vec<(f64, f64, Cells)> = Vec::new();
        let (mut first, mut looks) = (None, 0);
        let fronts: Vec<Front> = {
            let s = self.st();
            // movement: looks with changes that follow each other closely are one stretch
            for l in s.looks.iter().filter(|l| l.t > from && l.t <= now) {
                first.get_or_insert(l.t);
                looks += 1;
                let changed = l.changed.without(ignore);
                if changed.is_empty() {
                    continue;
                }
                match runs.last_mut() {
                    Some((_, end, cells)) if l.t - *end <= HOLE_S => {
                        *end = l.t;
                        cells.add(&changed);
                    }
                    _ => runs.push((l.t, l.t, changed)),
                }
            }
            s.fronts.iter().filter(|f| f.t <= now).cloned().collect()
        };
        let mut events: Vec<(f64, String)> = Vec::new();
        let mut before = fronts.iter().rev().find(|f| f.t <= from);
        for f in fronts.iter().filter(|f| f.t > from) {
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

    /// How many of the 1,296 cells changed in the looks after `t`, outside `ignore`.
    pub(crate) fn changed_since(&self, t: f64, ignore: &Cells) -> usize {
        let s = self.st();
        let mut all = Cells::none();
        for l in s.looks.iter().rev().take_while(|l| l.t > t) {
            all.add(&l.changed.without(ignore));
        }
        all.span().map_or(0, |(.., n)| n)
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

    /// The cells of the watched area that this call's pictures leave out: another app under an
    /// allow-list, a password manager always. What moves there is not this call's to tell, and does
    /// not keep its wait going.
    pub(crate) fn hidden_cells(&self) -> Cells {
        let area = self.display_rect();
        let scale = f64::from(LOOK_SIZE.0) / f64::from(area.width().max(1));
        let high = (f64::from(area.height()) * scale).round().max(1.0) as u32;
        let blank = Image::solid(LOOK_SIZE.0, high, [255, 255, 255, 255])
            .with_origin(Point::new(area.left, area.top))
            .with_scale(scale);
        let painted = self.hide_private(blank.clone());
        match (cells::small(&blank), cells::small(&painted)) {
            (Ok(a), Ok(b)) => cells::changed(&a, &b),
            // a picture that cannot be compared hides everything
            _ => Cells::all(),
        }
    }

    /// The line a long wait adds about what the screen did meanwhile, or nothing.
    pub(crate) fn meanwhile(&self, from: f64) -> String {
        let hidden = self.hidden_cells();
        let story = self
            .c
            .live
            .story_but(from, self.now(), &hidden, &|f| self.front_name(f));
        if story.is_empty() {
            String::new()
        } else {
            format!("; meanwhile: {}", story.join("; "))
        }
    }

    /// `wait` with `until`: watch here, and come back for one of three things only: what the step
    /// waits for is there, something unexpected came up (another window in front, or a new title
    /// with a page that changed with it), or nothing has moved for [`STALL_S`]. Otherwise after
    /// `duration`.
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
        let mut title_was = title(window);
        // when the title last changed, while it is not yet known whether the page turned with it
        let mut new_title_at: Option<f64> = None;
        let mut read_at = start;
        let mut hidden = Cells::none();
        let why = loop {
            self.check_cancelled()?;
            let now = self.now();
            self.c.live.pump(self.be(), now);
            if now >= read_at {
                read_at = now + READ_S;
                hidden = self.hidden_cells();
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
                if !page_turn_expected && now_title != title_was {
                    title_was = now_title.clone();
                    new_title_at = Some(now);
                }
                if let Some(at) = new_title_at {
                    let changed = self.c.live.changed_since(at - 1.0, &hidden) as f64;
                    if changed >= TURN_SHARE * (COLS * ROWS) as f64 {
                        // its title only for a call that may read this window
                        let name = match (window, now_title) {
                            (Some(w), Some(t)) if self.text_allowed(w) && !t.trim().is_empty() => {
                                format!(" ({})", py_repr(&t))
                            }
                            _ => String::new(),
                        };
                        break format!("the window is on another page{name}");
                    }
                    if now - at > TURN_S {
                        // only the title: the story tells it
                        new_title_at = None;
                    }
                }
            }
            if now - start >= d {
                break format!("{} did not come in {}", until.words(), secs(d));
            }
            if now - start >= STALL_S
                && self
                    .c
                    .live
                    .still_but(now, &hidden)
                    .is_some_and(|s| s >= STALL_S)
            {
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
