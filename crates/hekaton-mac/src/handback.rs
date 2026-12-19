//! Hand-back on the Mac: the person's first real mouse move, click or scroll while Hekaton acts (and
//! for [`HOLD`] after its last step) stops it, like the stop key. The Windows build does this with a
//! low-level mouse hook; here a thread asks the window server how long ago the last hardware mouse
//! event was (`CGEventSourceSecondsSinceLastEventType` on the HID system state) and where the
//! pointer is, a few times a second, only while armed. Asleep, it waits on a condition variable and
//! costs nothing. No new permission: the same calls answer `human_input_idle` and `cursor_position`.
//!
//! A person's mouse event counts when it is newer than Hekaton's own last mouse event (Hekaton's
//! key presses do not count: 2026-12-18 hk-review finding 11, a hand-back never fired while Hekaton
//! typed, a key every 22 ms), or when the pointer is away from where Hekaton last put it (so a
//! person who grabs the mouse during a run of Hekaton's own moves is seen too, as on Windows).
//!
//! The decision is [`person_took_over`], kept apart from the probe so it is tested on every system.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// How long after Hekaton's last step a mouse move still hands control back.
pub(crate) const HOLD: Duration = Duration::from_secs(20);

/// How often the armed thread looks.
pub(crate) const TICK: Duration = Duration::from_millis(120);

/// A person's event must be at least this much newer than Hekaton's own: a posted event shows up in
/// the HID idle time too, a moment after it was posted.
pub(crate) const MARGIN: Duration = Duration::from_millis(150);

/// A person's event older than this was seen on an earlier look already.
const FRESH: Duration = Duration::from_millis(600);

/// The pointer must be more than this far (in points, either axis) from where Hekaton put it, the
/// same as Windows' `MOVE_PX`: a bump of the desk is not a takeover.
pub(crate) const MOVE_PX: i32 = 3;

/// A pointer away from Hekaton's spot counts only this long after Hekaton's own last mouse event:
/// the window server may not have moved the pointer to a just-posted spot yet.
pub(crate) const SETTLE: Duration = Duration::from_millis(60);

/// One look.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sample {
    /// Time since the last mouse event of any source (the person's or a posted one).
    pub(crate) person: Duration,
    /// Time since Hekaton posted its last mouse event (its keys do not count).
    pub(crate) ours: Duration,
    /// The pointer is more than [`MOVE_PX`] from where Hekaton last put it.
    pub(crate) moved: bool,
}

/// Is the pointer at `now` more than [`MOVE_PX`] from Hekaton's spot `placed`?
pub(crate) fn moved_away(
    placed: hekaton_core::backend::Point,
    now: hekaton_core::backend::Point,
) -> bool {
    (now.x - placed.x).abs() > MOVE_PX || (now.y - placed.y).abs() > MOVE_PX
}

/// Did the person use the mouse since listening began, and since Hekaton last did or away from
/// where Hekaton put the pointer? `armed`: time since listening began.
pub(crate) fn person_took_over(s: Sample, armed: Duration) -> bool {
    let fresh = s.person < FRESH && s.person + MARGIN < armed;
    fresh && (s.person + MARGIN < s.ours || (s.moved && s.ours > SETTLE))
}

/// Takes one [`Sample`].
pub(crate) type Probe = Box<dyn Fn() -> Option<Sample> + Send + Sync>;

struct Inner {
    epoch: Instant,
    last_step_ms: AtomicU64,
    awake: AtomicBool,
    bell: (Mutex<bool>, Condvar),
    probe: Probe,
    on_stop: Arc<dyn Fn() + Send + Sync>,
}

impl Inner {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn run(&self) {
        loop {
            {
                let (lock, cv) = &self.bell;
                let mut rung = lock.lock().unwrap_or_else(|e| e.into_inner());
                while !*rung {
                    rung = cv.wait(rung).unwrap_or_else(|e| e.into_inner());
                }
                *rung = false;
            }
            let armed = Instant::now();
            loop {
                std::thread::sleep(TICK);
                let since_step = self.now_ms() - self.last_step_ms.load(Ordering::Acquire);
                if since_step > HOLD.as_millis() as u64 {
                    break;
                }
                if let Some(sample) = (self.probe)()
                    && person_took_over(sample, armed.elapsed())
                {
                    (self.on_stop)();
                    break;
                }
            }
            self.awake.store(false, Ordering::Release);
        }
    }
}

/// The armed hand-back. Dropping it leaves the thread asleep for good (it holds no input hooks).
pub(crate) struct HandBack(Arc<Inner>);

impl HandBack {
    /// Start the (sleeping) thread.
    pub(crate) fn start(
        probe: Probe,
        on_stop: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<Self> {
        let inner = Arc::new(Inner {
            epoch: Instant::now(),
            last_step_ms: AtomicU64::new(0),
            awake: AtomicBool::new(false),
            bell: (Mutex::new(false), Condvar::new()),
            probe,
            on_stop,
        });
        let me = inner.clone();
        std::thread::Builder::new()
            .name("hekaton-hand-back".into())
            .spawn(move || me.run())?;
        Ok(Self(inner))
    }

    /// An acting step is about to run: listen (on for [`HOLD`] after it). An atomic store, plus one
    /// notify when the thread was asleep.
    pub(crate) fn driving(&self) {
        let i = &self.0;
        i.last_step_ms.store(i.now_ms(), Ordering::Release);
        if !i.awake.swap(true, Ordering::AcqRel) {
            let (lock, cv) = &i.bell;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
            cv.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    fn look(person: u64, ours: u64, moved: bool) -> Sample {
        Sample {
            person: MS(person),
            ours: MS(ours),
            moved,
        }
    }

    #[test]
    fn only_a_fresh_person_event_after_ours_and_after_arming_counts() {
        let armed = MS(5000);
        assert!(
            person_took_over(look(50, 800, false), armed),
            "moved after our last click"
        );
        assert!(
            !person_took_over(look(50, 120, false), armed),
            "that was our own move"
        );
        assert!(
            !person_took_over(look(900, 5000, false), armed),
            "an old move"
        );
        assert!(
            !person_took_over(look(100, 5000, false), MS(200)),
            "a move from before it listened"
        );
    }

    #[test]
    fn hekatons_typing_does_not_hide_the_persons_mouse() {
        // Hekaton types a key every 22 ms and has not touched the mouse for 3 s: only mouse
        // events are "ours" now, so the person's move counts (hk-review finding 11).
        assert!(person_took_over(look(40, 3000, false), MS(5000)));
    }

    #[test]
    fn a_pointer_away_from_hekatons_spot_counts_during_hekatons_own_moves() {
        // Hekaton moves every 100 ms, so the newest mouse event may be its own; the pointer is
        // where the person put it, not where Hekaton did.
        assert!(person_took_over(look(30, 100, true), MS(5000)));
        assert!(
            !person_took_over(look(30, 100, false), MS(5000)),
            "still on our spot"
        );
        assert!(
            !person_took_over(look(5, 20, true), MS(5000)),
            "our own move a moment ago may not have landed yet"
        );
        assert!(
            !person_took_over(look(900, 100, true), MS(5000)),
            "an old move away was seen already"
        );
    }

    #[test]
    fn a_bump_of_a_few_points_is_not_moved_away() {
        use hekaton_core::backend::Point;
        let at = Point { x: 500, y: 500 };
        assert!(!moved_away(at, Point { x: 503, y: 497 }));
        assert!(moved_away(at, Point { x: 504, y: 500 }));
        assert!(moved_away(at, Point { x: 500, y: 490 }));
    }

    #[test]
    fn a_move_while_armed_stops_once_and_nothing_runs_after_the_hold() {
        let stops = Arc::new(AtomicU64::new(0));
        let s = stops.clone();
        let person = Arc::new(AtomicU64::new(10_000));
        let p = person.clone();
        let hb = HandBack::start(
            Box::new(move || Some(look(p.load(Ordering::Relaxed), 10_000, false))),
            Arc::new(move || {
                s.fetch_add(1, Ordering::Relaxed);
            }),
        )
        .unwrap();
        hb.driving();
        std::thread::sleep(MS(400));
        assert_eq!(stops.load(Ordering::Relaxed), 0, "nobody moved");
        person.store(30, Ordering::Relaxed);
        std::thread::sleep(MS(400));
        assert_eq!(stops.load(Ordering::Relaxed), 1, "one stop for one move");
    }
}
