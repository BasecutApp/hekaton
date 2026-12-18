//! `chase`: press a thing that moves (2026-12-17). The model names it once, by a point on the last
//! picture or by its words, and answers no more until it is done. Here it is found again many times a
//! second, the press goes to where it will be, and every press is checked: did the thing jump or
//! vanish, or did the page say something new?
//!
//! * A control that takes the keyboard is pressed with it, the way a person with Tab and Space does:
//!   it cannot run away from that. The reply says which of the two it was, because in a game about
//!   aiming those are different things.
//! * Everything that holds for a click holds for each of these: the person at the mouse, the stop key,
//!   `only_apps`. A button that cannot be undone is never pressed this way, neither as the thing
//!   itself nor because the thing flies over it: such a button is pressed once, by a step of its own.
//! * It ends by itself: enough presses answered, `until`, the thing gone, another window in front, or
//!   the time is up.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};
use serde_json::Value;

use super::Ctx;
use super::actions::StepOut;
use super::args::{Args, to_float};
use super::ask_first::{pressable, risky};
use super::error::{StepError, StepResult};
use super::many::step_action_text;
use super::reflex::{CALL_KEYS, Live, Watch, parse_cond};
use super::track::{Mark, Path, Walls};
use crate::backend::{
    CaptureTarget, Element, ElementAction, Image, MouseButton, Point, Rect, Role, WindowRef,
};
use crate::keys::Key;
use crate::textutil::py_repr;

/// The most presses one chase may answer for.
const MOST: i64 = 100;
/// Seconds when the step names no `timeout`, and the most it may name.
pub(super) const TIME_DEFAULT_S: f64 = 15.0;
pub(super) const TIME_LIMIT_S: f64 = 60.0;
/// Between two looks. The screen shows something new every 4 to 17 ms.
pub(super) const LOOK_GAP_S: f64 = 0.004;
/// The same place again counts as a look of its own only after this long: between two pictures of the
/// screen nothing can have moved.
pub(super) const SAME_PLACE_S: f64 = 0.02;
/// From the picture on the glass to the press in the program: a page draws one or two pictures ahead
/// of the glass, and the press goes down 5 ms after the pointer arrives and up 15 ms later. After a
/// miss on a thing that moves, the next one is tried.
pub(super) const AHEAD_S: [f64; 4] = [0.035, 0.055, 0.018, 0.075];
/// How long a press may take to show what it did.
const ANSWER_S: f64 = 0.4;
/// A thing that is nowhere for this long is gone.
pub(super) const GONE_S: f64 = 1.5;
/// A check of what lies under the pointer is good for this long.
pub(super) const CHECKED_S: f64 = 0.25;
/// Presses without an answer before the keyboard is given up.
const KEY_TRIES: u32 = 2;

const KEYS: [&str; 7] = [
    "action",
    "coordinate",
    "text",
    "repeat",
    "timeout",
    "until",
    "region",
];
const STEP_KEYS: [&str; 3] = ["on_fail", "allow_irreversible", "expect"];

/// A line that goes on by itself: a clock, a time, what is left.
static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"\d:\d|\btime|\btimer|\bsec|\bleft\b|\bremaining|\d\s*(?:s|ms)\b|\d\.\d")
        .case_insensitive(true)
        .build()
        .expect("valid")
});

/// Is the step well formed? Checked before anything of the call is sent.
pub(super) fn check(step: &Args, lone: bool) -> Result<(), String> {
    for k in step.keys().map(String::as_str) {
        if !KEYS.contains(&k) && !STEP_KEYS.contains(&k) && !(lone && CALL_KEYS.contains(&k)) {
            return Err(format!(
                "chase has no {}; it takes {}",
                py_repr(k),
                KEYS[1..].join(", ")
            ));
        }
    }
    let named = step
        .get("text")
        .and_then(Value::as_str)
        .is_some_and(|t| !t.trim().is_empty());
    if step.get("coordinate").is_none_or(Value::is_null) && !named {
        return Err(
            "chase needs coordinate=[x,y], a point on the thing in the last picture, or text, the \
             words on it"
                .into(),
        );
    }
    times(step)?;
    seconds(step)?;
    if let Some(u) = until_of(step)
        && parse_cond(u, "chase until", true)?.has_region()
    {
        return Err(
            "chase until takes text, gone_text, title or number, not changed: the thing itself \
             changes the picture"
                .into(),
        );
    }
    Ok(())
}

pub(super) fn until_of(step: &Args) -> Option<&Value> {
    step.get("until").filter(|v| !v.is_null())
}

fn times(step: &Args) -> Result<u32, String> {
    let Some(v) = step.get("repeat").filter(|v| !v.is_null()) else {
        return Ok(if until_of(step).is_some() {
            MOST as u32
        } else {
            1
        });
    };
    let n = to_float(v).map_err(|e| format!("chase repeat: {e}"))?;
    if !(1.0..=MOST as f64).contains(&n) {
        return Err(format!("chase repeat must be 1 to {MOST}"));
    }
    Ok(n as u32)
}

fn seconds(step: &Args) -> Result<f64, String> {
    seconds_of(step, "chase")
}

/// The seconds a chase or a follow may take, by the name of the action for the error.
pub(super) fn seconds_of(step: &Args, action: &str) -> Result<f64, String> {
    let Some(v) = step.get("timeout").filter(|v| !v.is_null()) else {
        return Ok(TIME_DEFAULT_S);
    };
    let s = to_float(v).map_err(|e| format!("{action} timeout: {e}"))?;
    if !(0.5..=TIME_LIMIT_S).contains(&s) {
        return Err(format!(
            "{action} timeout must be 0.5 to {TIME_LIMIT_S:.0} seconds"
        ));
    }
    Ok(s)
}

/// Seconds a chase step asks for, 0 when its timeout is not a number it would take.
pub(super) fn seconds_asked(step: &Args) -> f64 {
    seconds(step).unwrap_or(0.0)
}

/// How the presses went.
#[derive(Default)]
struct Tally {
    sent: u32,
    answered: u32,
    by_key: u32,
    /// Presses in a row that nothing answered.
    quiet: u32,
    /// The last thing the page said about one.
    said: String,
    fastest: f64,
    ahead: usize,
    /// What the look under the aimed point cost last time: the press goes out that much later.
    asked_s: f64,
    /// Escape closed a small window the program had open, which took the keys.
    closed_bar: bool,
}

/// Everything one chase keeps between two looks.
struct Hunt {
    window: WindowRef,
    area: Rect,
    /// Buttons of the window that cannot be undone, and their names.
    keep_off: Vec<(Rect, String)>,
    /// What the page said at the last reading, and the shapes of its lines that go on by themselves.
    lines: Vec<String>,
    clocks: HashSet<String>,
    want: u32,
    /// Presses it may send while nothing has answered yet.
    blind: u32,
    end: f64,
    until: Option<Live>,
    watch: Watch,
    until_at: f64,
}

/// The word that makes a button one a chase does not press.
fn must_not(name: &str) -> Option<&'static str> {
    super::guard::irreversible_word(name).or_else(|| risky(name).then_some("it cannot be undone"))
}

fn refusal(name: &str, word: &str) -> StepError {
    StepError::target(format!(
        "refused: chase does not press {} ({word}). A button that cannot be undone is pressed once, by \
         a press or left_click step of its own",
        py_repr(name)
    ))
}

impl Ctx<'_> {
    pub(super) fn run_chase(&self, step: &Args) -> StepResult<StepOut> {
        check(step, true).map_err(StepError::value)?;
        let want = times(step).map_err(StepError::value)?;
        let until = until_of(step)
            .map(|u| parse_cond(u, "chase until", true))
            .transpose()
            .map_err(StepError::value)?
            .map(Live::of);
        // the thing is learned from the picture it was named on, before anything moves a window
        let mut mark = step
            .get("coordinate")
            .filter(|v| !v.is_null())
            .map(|c| self.named_on_picture(c, "chase"))
            .transpose()?;
        let (watch, raised) = self.start_watch()?;
        let start = self.now();
        let window = self.window_to_watch("chase")?;
        // no longer than this call has left, so the chase ends with its own words
        let asked = seconds(step).map_err(StepError::value)?;
        let fitted = self.fit_wait(asked);
        let full = self
            .info(window)
            .and_then(|i| i.rect.intersect(&self.display_rect()))
            .ok_or_else(|| StepError::target("the window in front is not on this screen"))?;
        let area = match step.get("region").filter(|v| !v.is_null()) {
            Some(r) => match super::args::four_numbers(r) {
                Some(Ok(r)) => self.region_rect(r)?.intersect(&full).unwrap_or(full),
                _ => {
                    return Err(StepError::value(
                        "chase region must be [x0, y0, x1, y1], a box in the last full picture",
                    ));
                }
            },
            None => full,
        };
        let mut h = Hunt {
            window,
            area,
            keep_off: Vec::new(),
            lines: Vec::new(),
            clocks: HashSet::new(),
            want,
            // a number the step gave is a number of presses; without one, three show whether it works
            blind: match step.get("repeat").filter(|v| !v.is_null()) {
                Some(_) => want.max(3),
                None => 3,
            },
            end: start + fitted,
            until,
            watch,
            until_at: 0.0,
        };
        // one reading of the page: what must not be pressed, what it says, and the thing itself when
        // it was named by its words
        let words = step
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let mut named: Option<Element> = None;
        for e in self.named_raw(window).unwrap_or_default() {
            h.lines.push(super::waste::line_of(&e));
            let Some(r) = e.rect.filter(|r| !r.is_empty()) else {
                continue;
            };
            if pressable(&e.role) && must_not(&e.name).is_some() {
                h.keep_off.push((r, e.name.clone()));
            }
            // a control before its label, and of two the inner one
            // in the part of the window the step named, when it named one
            let fits = mark.is_none()
                && !e.offscreen
                && area.intersect(&r).is_some()
                && e.name.to_lowercase().contains(&words);
            if fits
                && named
                    .as_ref()
                    .is_none_or(|n| pressable(&e.role) || !pressable(&n.role))
            {
                named = Some(e);
            }
        }
        let mut tally = Tally::default();
        let mut why = None;
        let mut keys = true;
        if mark.is_none() {
            let e = named.ok_or_else(|| {
                StepError::target(format!(
                    "nothing called {} is on the page; name it by coordinate, a point on it in the last \
                     picture",
                    py_repr(&words)
                ))
            })?;
            if let Some(word) = must_not(&e.name) {
                return Err(refusal(&e.name, word));
            }
            // a real control is pressed with the keyboard, wherever it goes
            if pressable(&e.role) && e.enabled {
                self.wait_for_human()?;
                why = self.by_keyboard(&e, &mut h, &mut tally)?;
                keys = false;
            }
            if why.is_none() {
                // where it is now: the presses took a moment, and it moves
                let rect = self.fresh(&e).and_then(|n| n.rect).or(e.rect);
                let at = rect.map_or(area.center(), |r| r.center());
                // A pale button on a pale page has nothing that stands out but its label, and one
                // word of a label is no thing to follow: on the real screen (2026-12-18) its place
                // jumped about (1,917 pixels a second for a button that did 300), the press missed,
                // and the jump was taken for the page's answer. What is learned must be most of it.
                mark = Mark::learn(&self.raw(area)?, area, at).filter(|m| {
                    rect.is_none_or(|r| 4 * m.half.0 >= r.width() && 4 * m.half.1 >= r.height())
                });
            }
        }
        let why = match (why, mark) {
            (Some(why), _) => why,
            (None, Some(mark)) => self.hunt(step, mark, keys, &mut h, &mut tally)?,
            // the keyboard presses that went out are told, not hidden behind an error
            (None, None) if tally.sent > 0 => {
                "the keyboard got no answer, and nothing distinct is \
                                               drawn there to follow with the mouse"
                    .to_string()
            }
            (None, None) => {
                return Err(StepError::target(
                    "it does not take the keyboard and nothing distinct is drawn there: take a \
                     screenshot and name it by coordinate",
                ));
            }
        };
        let why = match why.as_str() {
            "time is up" => format!("{why}{}", Self::cut_short(asked, fitted)),
            _ => why,
        };
        let mut out = format!("{raised}chase: ");
        out.push_str(&match (tally.sent, tally.answered) {
            (0, _) => "no press was sent".to_string(),
            (s, 0) => format!("{s} sent, the page showed no answer to any of them"),
            (s, a) => format!("{a} of {s} answered"),
        });
        if tally.sent > 0 {
            out.push_str(match tally.by_key {
                0 => " (with the mouse",
                k if k == tally.sent => " (with the keyboard: it takes the focus",
                _ => " (keyboard first, then the mouse",
            });
            if tally.by_key < tally.sent && tally.fastest >= 20.0 {
                out.push_str(&format!(
                    ", aimed {:.0} ms ahead at up to {:.0} pixels a second",
                    AHEAD_S[tally.ahead] * 1000.0,
                    tally.fastest
                ));
            }
            out.push(')');
        }
        if !tally.said.is_empty() {
            out.push_str(&format!("; last answer: {}", tally.said));
        }
        if tally.closed_bar {
            out.push_str(
                "; before the keyboard, Escape closed a small window the program had open (such \
                 as a browser's bar over selected text), which takes the keys",
            );
        }
        out.push_str(&format!("; stopped: {why}"));
        if tally.sent == 0 {
            // 2026-12-18: until="password" matched the name of the box the password goes in
            if why.starts_with("until met") {
                out.push_str(": that was true before any press");
                if h.until.as_ref().is_some_and(|u| u.has_text()) {
                    out.push_str(
                        ". If those words were there from the start, name words that are not on \
                         screen yet",
                    );
                }
                // a line of the page inside an error: between its own marks
                let seen = self.seen_in(h.until.as_ref());
                if !seen.is_empty() {
                    out.push_str(&format!("\n{}", crate::redact::screen_quote(seen.trim())));
                }
            }
            return Err(StepError::target(out));
        }
        Ok((out, None))
    }

    /// The thing at a point of the last picture this session was sent.
    pub(super) fn named_on_picture(&self, c: &Value, action: &str) -> StepResult<Mark> {
        let (x, y) = self.read_scale().to_screen_value(c)?;
        let at = self.c.mem().last_frame.map(|f| f.at);
        let held = self.c.last_view.lock().unwrap_or_else(|e| e.into_inner());
        let Some(view) = held.as_ref().filter(|v| Some(v.at) == at) else {
            return Err(StepError::value(format!(
                "{action} reads coordinate on the last full picture of this session, and there is \
                 none now: take a screenshot first"
            )));
        };
        Mark::learn(&view.img, view.area, Point { x, y }).ok_or_else(|| {
            StepError::target(format!(
                "nothing distinct is at {} in the last picture (an even background, or something very \
                 large); aim at the middle of the thing",
                crate::textutil::py_value_repr(c)
            ))
        })
    }

    /// Pixels for the tracker alone: they never leave this process.
    pub(super) fn raw(&self, area: Rect) -> StepResult<Image> {
        Ok(self.be().capture(CaptureTarget::Region(area))?)
    }

    /// Why the chase is over, if it is.
    fn over(&self, h: &mut Hunt, tally: &Tally) -> StepResult<Option<String>> {
        let ended =
            self.watch_ended(h.window, h.end, &mut h.until, &mut h.watch, &mut h.until_at)?;
        Ok(ended.or_else(|| enough(tally, h)))
    }

    /// The window a chase or a follow works in: the one in front once [`Ctx::start_watch`] has
    /// brought up what it may. A call scoped to a window that is still behind another program's
    /// would look for its thing in the wrong window and report it gone.
    pub(super) fn window_to_watch(&self, action: &str) -> StepResult<WindowRef> {
        let window = self
            .fg_root()
            .ok_or_else(|| StepError::target("no window is in front"))?;
        if let Some(scoped) = self.scoped_window()
            && scoped != window
            && !self.same_program(window, scoped)
        {
            return Err(StepError::target(format!(
                "{action} works in the window in front, and the window this call is scoped to is \
                 behind another one; bring it to the front first (window op=focus)"
            )));
        }
        Ok(window)
    }

    /// What ends a chase or a follow whatever its presses did: the time, another window in front,
    /// its `until`.
    pub(super) fn watch_ended(
        &self,
        window: WindowRef,
        end: f64,
        until: &mut Option<Live>,
        watch: &mut Watch,
        until_at: &mut f64,
    ) -> StepResult<Option<String>> {
        let now = self.now();
        if now >= end {
            return Ok(Some("time is up".into()));
        }
        if let Some(front) = self.fg_root().filter(|f| *f != window) {
            let title = self
                .info(front)
                .filter(|_| self.text_allowed(front))
                .map_or("another app".into(), |i| py_repr(&i.title));
            return Ok(Some(format!("{title} came to the front")));
        }
        if let Some(u) = until.as_mut()
            && now >= *until_at
        {
            *until_at = now + 0.3;
            if let Some(look) = self.look(watch)
                && self.holds(watch, &look, u, false)? == Some(true)
            {
                return Ok(Some(format!("until met ({})", u.words())));
            }
        }
        Ok(None)
    }

    /// Look, aim, press, check, until something ends it. Returns what did.
    fn hunt(
        &self,
        step: &Args,
        mut mark: Mark,
        mut keys: bool,
        h: &mut Hunt,
        tally: &mut Tally,
    ) -> StepResult<String> {
        let mut path = Path::default();
        let mut walls = Walls::default();
        // how it went before it last left its line, until the new line is known
        let mut was: Option<(f64, f64)> = None;
        let mut first = Some(mark.seen_at);
        let mut lost_since: Option<f64> = None;
        let mut barred_since: Option<f64> = None;
        let mut checked: Option<f64> = None;
        let mut clocks_read = false;
        loop {
            self.be().driving();
            self.live_look();
            self.check_cancelled()?;
            if let Some(why) = self.over(h, tally)? {
                return Ok(why);
            }
            let now = self.now();
            let reach = 2 * mark.half.0.max(mark.half.1) + 40;
            let around = |x: f64, y: f64, r: i32| {
                let (x, y) = (x as i32, y as i32);
                Rect::new(x - r, y - r, x + r, y + r).intersect(&h.area)
            };
            // where it was named, then where it must be by now, then everywhere
            let near = match first.take() {
                Some(p) => around(f64::from(p.x), f64::from(p.y), reach),
                None => path
                    .last()
                    .filter(|_| lost_since.is_none())
                    .and_then(|(t, _)| {
                        let (x, y) = walls.fold(path.ahead(now)?);
                        around(x, y, reach + (path.speed() * (now - t)) as i32)
                    }),
            };
            let looked = self.now();
            let mut img = self.raw(near.unwrap_or(h.area))?;
            let mut found = mark.find(&img);
            if found.is_none() && near.is_some() {
                img = self.raw(h.area)?;
                found = mark.find(&img);
            }
            let Some(f) = found else {
                let since = *lost_since.get_or_insert(looked);
                path.clear();
                if looked - since >= GONE_S {
                    return Ok(if tally.sent == 0 {
                        "it is not on the screen any more; take a new screenshot".into()
                    } else {
                        "it is gone".into()
                    });
                }
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            };
            lost_since = None;
            if f.off > 0.12 {
                // it changes its looks little by little (it shrinks, it fades): learn it again
                let o = img.origin();
                let seen = Rect::from_xywh(o.x, o.y, img.width() as i32, img.height() as i32);
                if let Some(m) = Mark::learn(&img, seen, f.at)
                    && (mark.half.0 / 2..=mark.half.0 * 3 / 2 + 1).contains(&m.half.0)
                    && (mark.half.1 / 2..=mark.half.1 * 3 / 2 + 1).contains(&m.half.1)
                {
                    mark = m;
                }
            }
            let loose = f64::from(mark.half.0.max(mark.half.1)).mul_add(0.5, 4.0);
            if path
                .last()
                .is_none_or(|(t, p)| p != f.at || looked - t >= SAME_PLACE_S)
            {
                let before = path.steady().then(|| path.velocity());
                if path.add(looked, f.at, loose) {
                    (was, checked) = (before, None);
                }
            }
            walls.seen(f.at);
            // over a button that must not be pressed: wait until it has left it
            if let Some((_, name)) = h.keep_off.iter().find(|(r, _)| r.contains(f.at)) {
                if looked - *barred_since.get_or_insert(looked) >= GONE_S {
                    return Ok(format!(
                        "it stays on {}, which a chase does not press",
                        py_repr(name)
                    ));
                }
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            }
            barred_since = None;
            // what a click asks before it goes out, asked while the thing is still being followed
            if checked.is_none_or(|t| self.now() - t > CHECKED_S) {
                self.wait_for_human()?;
                let t = self.now();
                self.check_click(f.at, false, step)?;
                if !clocks_read {
                    // what changes on the page before anything was pressed goes on by itself
                    clocks_read = true;
                    let lines = self.page_lines(h.window);
                    for l in lines.iter().filter(|l| !h.lines.contains(l)) {
                        h.clocks.insert(super::waste::mask(l));
                    }
                    h.lines = lines;
                }
                if std::mem::take(&mut keys)
                    && let Some(control) = self.control_at(f.at)
                    && let Some(why) = self.by_keyboard(&control, h, tally)?
                {
                    return Ok(why);
                }
                // a slow program must not make every check old before it is used
                checked = Some(self.now() + (self.now() - t));
                continue;
            }
            if !path.steady() {
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            }
            if let Some(w) = was.take() {
                walls.turned(w, path.velocity());
            }
            let speed = path.speed();
            let lead = self.now() - looked + AHEAD_S[tally.ahead] + tally.asked_s;
            let aim = path
                .ahead(looked + lead)
                .map(|p| walls.fold(p))
                .map(|(x, y)| Point::new(x.round() as i32, y.round() as i32))
                .filter(|p| h.area.contains(*p))
                .filter(|p| !h.keep_off.iter().any(|(r, _)| r.contains(*p)));
            let Some(p) = aim else {
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            };
            // the press goes ahead of the thing, to a point nothing has looked at: a button that came
            // up since the page was read is stayed off like the others
            let asked = self.now();
            if let Some((name, rect, _)) = self.hard_at(p, 0.06) {
                let around = Rect::from_xywh(p.x - 8, p.y - 8, 16, 16);
                h.keep_off
                    .push((rect.filter(|r| !r.is_empty()).unwrap_or(around), name));
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            }
            tally.asked_s = (self.now() - asked).min(0.1);
            self.set_last_point(p);
            self.be()
                .mouse_click(p, MouseButton::Left, 1, &|| self.pointer_guard(p))
                .map_err(StepError::from)?;
            self.mark_ours();
            tally.sent += 1;
            tally.fastest = tally.fastest.max(speed);
            (checked, was, h.until_at) = (None, None, 0.0);
            if self.answer(&mark, &mut path, h, tally)? {
                tally.quiet = 0;
            } else {
                tally.quiet += 1;
                // too early or too late? Sure only when the page has answered before; else every third
                if speed > 60.0 && (tally.answered > 0 || tally.quiet.is_multiple_of(3)) {
                    tally.ahead = (tally.ahead + 1) % AHEAD_S.len();
                }
            }
        }
    }

    /// Did the press do anything? It did when the thing jumped or went away, or the page says
    /// something new that no clock explains.
    fn answer(
        &self,
        mark: &Mark,
        path: &mut Path,
        h: &mut Hunt,
        tally: &mut Tally,
    ) -> StepResult<bool> {
        let pressed = self.now();
        let mut missing = 0;
        let mut read_at = pressed + 0.03;
        while self.now() < pressed + ANSWER_S {
            self.sleep_checked(LOOK_GAP_S)?;
            let now = self.now();
            let jumped = match mark.find(&self.raw(h.area)?) {
                Some(f) => {
                    missing = 0;
                    let far = path.last().is_some_and(|(t, p)| {
                        let d = f64::from(p.x - f.at.x).hypot(f64::from(p.y - f.at.y));
                        let room = 2.0 * f64::from(mark.half.0.max(mark.half.1)) + 20.0;
                        d > room + path.speed() * (now - t) * 1.5
                    });
                    if far {
                        path.clear();
                    }
                    if path
                        .last()
                        .is_none_or(|(t, p)| p != f.at || now - t >= SAME_PLACE_S)
                    {
                        path.add(now, f.at, 1e9);
                    }
                    far.then_some("it jumped away")
                }
                None => {
                    missing += 1;
                    (missing >= 2).then_some("it vanished")
                }
            };
            let mut said = jumped.map(str::to_string);
            if said.is_some() || now >= read_at {
                read_at = self.now() + 0.08;
                said = self.news(h).or(said);
            }
            if let Some(s) = said {
                tally.answered += 1;
                tally.said = s;
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What the page says now that it did not say before, in one line.
    fn news(&self, h: &mut Hunt) -> Option<String> {
        let now = self.page_lines(h.window);
        let told = now
            .iter()
            .filter(|l| !h.lines.contains(l))
            .find(|l| !CLOCK.is_match(l) && !h.clocks.contains(&super::waste::mask(l)))
            .map(|l| {
                let shape = super::waste::mask(l);
                let was = h.lines.iter().find(|o| super::waste::mask(o) == shape);
                let short = |s: &str| py_repr(&s.chars().take(60).collect::<String>());
                was.map_or_else(|| short(l), |w| format!("{} -> {}", short(w), short(l)))
            });
        h.lines = now;
        told
    }

    /// The control at a point, when it is one that can be pressed.
    fn control_at(&self, at: Point) -> Option<Element> {
        let hit = self
            .be()
            .element_at(at, 3, super::secs(0.25))
            .ok()
            .flatten()?;
        std::iter::once(hit.element)
            .chain(hit.ancestors)
            .find(|e| e.enabled && pressable(&e.role))
    }

    /// 2026-12-18, on screen: Edge's bar over selected text, a small window without a title that
    /// the browser window owns, stays open until something closes it, and while it is open Space
    /// on a focused button presses nothing. 0 of 4 chases were answered with it open, 4 of 4 with
    /// Escape first. (A click into a field closes it by itself: typing after it was 8 of 8.) Before
    /// the keyboard presses a control, Escape closes such a window when one is open and the
    /// control is not inside it. True when it did.
    fn close_bar_taking_keys(&self, control: &Element) -> StepResult<bool> {
        let Ok(win) = self.be().element_window(&control.id) else {
            return Ok(false);
        };
        let root = self.root_of(win);
        let at = control.rect.map(|r| r.center());
        let open = || {
            self.be()
                .owned_windows(root)
                .unwrap_or_default()
                .into_iter()
                .any(|(w, r)| {
                    at.is_none_or(|p| !r.contains(p))
                        // a dialog has a title, and Escape would cancel it
                        && self
                            .be()
                            .window_info(w)
                            .is_ok_and(|i| i.title.trim().is_empty())
                })
        };
        if !open() {
            return Ok(false);
        }
        self.be()
            .key_chord(&[Key::Escape], 1, &|| self.keyboard_guard())
            .map_err(StepError::from)?;
        self.mark_ours();
        let end = self.now() + 0.3;
        while open() && self.now() < end {
            self.sleep_checked(0.02)?;
        }
        Ok(true)
    }

    /// Press a control with the keyboard for as long as the chase goes: it takes the focus, then
    /// Space (Enter for a link) presses it wherever it is. `None` when that is not how it works, and
    /// the mouse has to do it; else why the chase is over.
    fn by_keyboard(
        &self,
        control: &Element,
        h: &mut Hunt,
        tally: &mut Tally,
    ) -> StepResult<Option<String>> {
        if let Some(word) = must_not(&control.name) {
            return Err(refusal(&control.name, word));
        }
        tally.closed_bar |= self.close_bar_taking_keys(control)?;
        // the thing itself, not another one of the same name. Where a program gives it another id
        // each time it is asked, the place decides.
        let on = |e: &Element| {
            e.id == control.id
                || (e.role == control.role
                    && e.name == control.name
                    && matches!(
                        (e.rect, self.fresh(control).and_then(|c| c.rect).or(control.rect)),
                        (Some(a), Some(b)) if a.intersect(&b).is_some()
                    ))
        };
        let focused = || {
            let now = self.be().focused_element().ok().flatten();
            now.is_some_and(|e| on(&e))
        };
        let mut quiet = 0;
        loop {
            self.be().driving();
            self.live_look();
            self.check_cancelled()?;
            if let Some(why) = self.over(h, tally)? {
                return Ok(Some(why));
            }
            self.wait_for_human()?;
            if !focused() {
                if self
                    .be()
                    .perform(&control.id, ElementAction::Focus)
                    .is_err()
                {
                    return Ok(None);
                }
                // a program says where the focus is a moment after it moved
                let end = self.now() + 0.15;
                while !focused() {
                    if self.now() >= end {
                        return Ok(None);
                    }
                    self.sleep_checked(0.01)?;
                }
            }
            let key = if control.role == Role::Hyperlink {
                Key::Enter
            } else {
                Key::Space
            };
            self.be()
                .key_chord(&[key], 1, &|| self.keyboard_guard())
                .map_err(StepError::from)?;
            self.mark_ours();
            tally.sent += 1;
            tally.by_key += 1;
            h.until_at = 0.0;
            let end = self.now() + ANSWER_S;
            let told = loop {
                self.sleep_checked(0.02)?;
                if let Some(s) = self.news(h) {
                    break Some(s);
                }
                if self.now() >= end {
                    break None;
                }
            };
            match told {
                Some(s) => {
                    tally.answered += 1;
                    tally.said = s;
                    quiet = 0;
                }
                None => {
                    quiet += 1;
                    if quiet >= KEY_TRIES {
                        return Ok(None);
                    }
                }
            }
        }
    }
}

/// Are there enough presses? Misses are made up for while the page answers at all, up to a limit.
fn enough(t: &Tally, h: &Hunt) -> Option<String> {
    let want = h.want;
    if t.answered >= want {
        return Some(format!("{want} answered, as asked"));
    }
    if t.answered == 0 && t.sent >= h.blind {
        return Some(format!(
            "{} presses without an answer; look at the picture before sending more",
            t.sent
        ));
    }
    (t.sent >= want * 2 + 3).then(|| format!("{} presses for {} answers", t.sent, t.answered))
}

/// Is this step a chase?
pub(super) fn is_chase(step: &Args) -> bool {
    step_action_text(step).trim() == "chase"
}
