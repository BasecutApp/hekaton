//! `follow`: keep the pointer on a thing that moves, without pressing (2026-12-18). It is what a
//! person does when they steer: a bat under a ball, a pointer on a thing they are about to drop
//! something on. A model cannot do it reply by reply (each reply is a second late), and `chase`
//! presses. The thing is named once by a point on the last picture; here it is found again many times
//! a second and the pointer goes to where it will be.
//!
//! * `axis` "x" or "y" moves the pointer along that line only: it keeps the height (or the column)
//!   it has when the step starts. A bat that follows the mouse left and right is steered like that.
//! * No button is pressed. A button the caller holds (left_mouse_down) stays held, so a thing can be
//!   dragged along behind another.
//! * Everything that holds for a pointer move holds for each of these: the person at the mouse, the
//!   stop key, `only_apps`.
//! * It ends by itself: `until`, the thing gone, another window in front, or the time is up.

use serde_json::Value;

use super::Ctx;
use super::actions::StepOut;
use super::args::Args;
use super::chase::{AHEAD_S, GONE_S, LOOK_GAP_S, SAME_PLACE_S, seconds_of, until_of};
use super::error::{StepError, StepResult};
use super::many::step_action_text;
use super::reflex::{CALL_KEYS, Live, parse_cond};
use super::track::{Mark, Path, Walls};
use crate::backend::{Point, Rect};
use crate::textutil::py_repr;

const KEYS: [&str; 6] = ["action", "coordinate", "axis", "timeout", "until", "region"];
/// The pointer this far from where the last move put it was moved by somebody else.
const TAKEN_PX: i32 = 4;
const STEP_KEYS: [&str; 2] = ["on_fail", "expect"];

/// Is this step a follow?
pub(super) fn is_follow(step: &Args) -> bool {
    step_action_text(step).trim() == "follow"
}

/// The line the pointer keeps to, "" for none.
fn axis_of(step: &Args) -> Result<String, String> {
    let a = match step.get("axis").filter(|v| !v.is_null()) {
        None => return Ok(String::new()),
        Some(Value::String(s)) => s.trim().to_lowercase(),
        Some(other) => other.to_string(),
    };
    match a.as_str() {
        "x" | "y" => Ok(a),
        _ => Err(format!(
            "follow axis must be \"x\" (left and right only) or \"y\" (up and down only), not {}",
            py_repr(&a)
        )),
    }
}

/// Is the step well formed? Checked before anything of the call is sent.
pub(super) fn check(step: &Args, lone: bool) -> Result<(), String> {
    for k in step.keys().map(String::as_str) {
        if !KEYS.contains(&k) && !STEP_KEYS.contains(&k) && !(lone && CALL_KEYS.contains(&k)) {
            return Err(format!(
                "follow has no {}; it takes {}",
                py_repr(k),
                KEYS[1..].join(", ")
            ));
        }
    }
    if step.get("coordinate").is_none_or(Value::is_null) {
        return Err(
            "follow needs coordinate=[x,y], a point on the thing in the last picture".into(),
        );
    }
    axis_of(step)?;
    seconds_of(step, "follow")?;
    if let Some(u) = until_of(step)
        && parse_cond(u, "follow until", true)?.has_region()
    {
        return Err(
            "follow until takes text, gone_text, title or number, not changed: the thing itself \
             changes the picture"
                .into(),
        );
    }
    Ok(())
}

/// Seconds a follow step asks for, 0 when its timeout is not a number it would take.
pub(super) fn seconds_asked(step: &Args) -> f64 {
    seconds_of(step, "follow").unwrap_or(0.0)
}

/// How the following went.
#[derive(Default)]
struct Tally {
    moves: u32,
    /// Seconds from the first move to the last.
    first: Option<f64>,
    last: f64,
    fastest: f64,
}

impl Ctx<'_> {
    pub(super) fn run_follow(&self, step: &Args) -> StepResult<StepOut> {
        check(step, true).map_err(StepError::value)?;
        let axis = axis_of(step).map_err(StepError::value)?;
        let mut until = until_of(step)
            .map(|u| parse_cond(u, "follow until", true))
            .transpose()
            .map_err(StepError::value)?
            .map(Live::of);
        // the thing is learned from the picture it was named on, before anything moves a window
        let c = step.get("coordinate").unwrap_or(&Value::Null);
        let mark = self.named_on_picture(c, "follow")?;
        let (mut watch, raised) = self.start_watch()?;
        // no longer than this call has left, so the follow ends with its own words
        let asked = seconds_of(step, "follow").map_err(StepError::value)?;
        let fitted = self.fit_wait(asked);
        let end = self.now() + fitted;
        let window = self.window_to_watch("follow")?;
        let full = self
            .info(window)
            .and_then(|i| i.rect.intersect(&self.display_rect()))
            .ok_or_else(|| StepError::target("the window in front is not on this screen"))?;
        let area = match step.get("region").filter(|v| !v.is_null()) {
            Some(r) => match super::args::four_numbers(r) {
                Some(Ok(r)) => self.region_rect(r)?.intersect(&full).unwrap_or(full),
                _ => {
                    return Err(StepError::value(
                        "follow region must be [x0, y0, x1, y1], a box in the last full picture",
                    ));
                }
            },
            None => full,
        };
        // the line the pointer keeps to is the one it is on now
        let own = self.be().cursor_position()?;
        if !axis.is_empty() && !full.contains(own) {
            return Err(StepError::target(format!(
                "follow axis={axis} keeps the pointer on the line it is on, and it is outside the \
                 window now: put it on that line first (mouse_move)"
            )));
        }
        let mut tally = Tally::default();
        let mut until_at = 0.0;
        let mut ended =
            |ctx: &Self| ctx.watch_ended(window, end, &mut until, &mut watch, &mut until_at);
        let mut why = self.steer(mark, &axis, own, (area, full), &mut tally, &mut ended)?;
        if why == "time is up" {
            why.push_str(&Self::cut_short(asked, fitted));
        }
        let mut out = format!("{raised}follow: ");
        if tally.moves == 0 {
            out.push_str(&format!("the pointer was not moved; stopped: {why}"));
            if why.starts_with("until met") {
                out.push_str(": that was true before the pointer could be moved");
            }
            return Err(StepError::target(out));
        }
        out.push_str(&format!(
            "kept the pointer on it for {:.1} s ({} moves; it went up to {:.0} pixels a second); \
             stopped: {why}",
            tally.last - tally.first.unwrap_or(tally.last),
            tally.moves,
            tally.fastest
        ));
        Ok((out, None))
    }

    /// Look, aim, move, until something ends it. Returns what did.
    fn steer(
        &self,
        mut mark: Mark,
        axis: &str,
        own: Point,
        (area, full): (Rect, Rect),
        tally: &mut Tally,
        ended: &mut dyn FnMut(&Self) -> StepResult<Option<String>>,
    ) -> StepResult<String> {
        let mut path = Path::default();
        let mut walls = Walls::default();
        // how it went before it last left its line, until the new line is known
        let mut was: Option<(f64, f64)> = None;
        let mut first = Some(mark.seen_at);
        let mut lost_since: Option<f64> = None;
        let mut put: Option<Point> = None;
        loop {
            self.be().driving();
            self.live_look();
            self.check_cancelled()?;
            if let Some(why) = ended(self)? {
                return Ok(why);
            }
            let now = self.now();
            let reach = 2 * mark.half.0.max(mark.half.1) + 40;
            let around = |x: f64, y: f64, r: i32| {
                let (x, y) = (x as i32, y as i32);
                Rect::new(x - r, y - r, x + r, y + r).intersect(&area)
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
            let mut img = self.raw(near.unwrap_or(area))?;
            let mut found = mark.find(&img);
            if found.is_none() && near.is_some() {
                img = self.raw(area)?;
                found = mark.find(&img);
            }
            let Some(f) = found else {
                let since = *lost_since.get_or_insert(looked);
                path.clear();
                if looked - since >= GONE_S {
                    return Ok(if tally.moves == 0 {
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
                    was = before;
                }
            }
            walls.seen(f.at);
            if path.steady()
                && let Some(w) = was.take()
            {
                walls.turned(w, path.velocity());
            }
            // where it will be when the pointer gets there; where it is while its way is not known
            let lead = self.now() - looked + AHEAD_S[0];
            let aim = path
                .steady()
                .then(|| path.ahead(looked + lead))
                .flatten()
                .map(|p| walls.fold(p))
                .map_or(f.at, |(x, y)| {
                    Point::new(x.round() as i32, y.round() as i32)
                });
            let aim = Point::new(
                aim.x.clamp(full.left, full.right - 1),
                aim.y.clamp(full.top, full.bottom - 1),
            );
            let p = match axis {
                "x" => Point::new(aim.x, own.y),
                "y" => Point::new(own.x, aim.y),
                _ => aim,
            };
            // A person at the mouse. The usual question (was the last input ours?) cannot see one
            // here: a move goes out every few milliseconds, so the last input is always ours. The
            // pointer itself tells: it is where the last move put it, or somebody else moved it.
            if let Some(was) = put.filter(|_| self.cfg().human_pause()) {
                let at = self.be().cursor_position()?;
                if (at.x - was.x).abs().max((at.y - was.y).abs()) > TAKEN_PX {
                    return Err(StepError::target(format!(
                        "follow stopped after {} moves: a person moved the mouse (the pointer was \
                         not where the last move had put it). Try again when they are done",
                        tally.moves
                    )));
                }
            }
            if put == Some(p) {
                self.sleep_checked(LOOK_GAP_S)?;
                continue;
            }
            // what a pointer move asks before it goes out, asked of every point it goes to
            if put.is_none() {
                self.wait_for_human()?;
            }
            self.pointer_guard(p)?;
            self.be().mouse_move(p)?;
            self.mark_ours();
            self.set_last_point(p);
            put = Some(p);
            let t = self.now();
            tally.moves += 1;
            tally.first.get_or_insert(t);
            tally.last = t;
            tally.fastest = tally.fastest.max(path.speed());
            self.sleep_checked(LOOK_GAP_S)?;
        }
    }
}
