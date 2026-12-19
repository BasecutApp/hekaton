//! Hand-back on the Mac: the person's first real mouse move, click or scroll while Hekaton acts (and
//! for [`HOLD`] after its last step) stops it, like the stop key. The Windows build does this with a
//! low-level mouse hook; here a thread asks the window server how long ago the last hardware mouse
//! event was (`CGEventSourceSecondsSinceLastEventType` on the HID system state) and compares it with
//! Hekaton's own last posted event, a few times a second, only while armed. Asleep, it waits on a
//! condition variable and costs nothing. No new permission: the same call answers `human_input_idle`.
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

/// Did the person use the mouse since Hekaton last did, and since it started listening?
/// `person`: time since the last hardware mouse event. `ours`: time since Hekaton posted its last
/// event. `armed`: time since listening began.
pub(crate) fn person_took_over(person: Duration, ours: Duration, armed: Duration) -> bool {
    person < FRESH && person + MARGIN < ours.min(armed)
}

/// Reads (time since the person's last mouse event, time since Hekaton's last posted event).
pub(crate) type Probe = Box<dyn Fn() -> Option<(Duration, Duration)> + Send + Sync>;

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
                if let Some((person, ours)) = (self.probe)()
                    && person_took_over(person, ours, armed.elapsed())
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

    #[test]
    fn only_a_fresh_person_event_after_ours_and_after_arming_counts() {
        assert!(
            person_took_over(MS(50), MS(800), MS(5000)),
            "moved after our last click"
        );
        assert!(
            !person_took_over(MS(50), MS(120), MS(5000)),
            "that was our own move"
        );
        assert!(
            !person_took_over(MS(900), MS(5000), MS(5000)),
            "an old move"
        );
        assert!(
            !person_took_over(MS(100), MS(5000), MS(200)),
            "a move from before it listened"
        );
    }

    #[test]
    fn a_move_while_armed_stops_once_and_nothing_runs_after_the_hold() {
        let stops = Arc::new(AtomicU64::new(0));
        let s = stops.clone();
        let person = Arc::new(AtomicU64::new(10_000));
        let p = person.clone();
        let hb = HandBack::start(
            Box::new(move || Some((MS(p.load(Ordering::Relaxed)), MS(10_000)))),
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
