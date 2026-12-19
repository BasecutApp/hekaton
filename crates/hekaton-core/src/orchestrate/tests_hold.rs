//! A short hold on the hands (the `hold` route): the running call waits before its next input, then
//! goes on exactly where it was. A pause during the wait still fails the call as it always does.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::json;

use super::Computer;
use super::testkit::{H, Kit, W, textured};
use crate::backend::fake::{FakeBackend, InputEvent};
use crate::backend::{Display, Rect};
use crate::caller::Caller;
use crate::clock::Clock;
use crate::config::Config;
use crate::env::MapEnv;
use crate::paths::Paths;
use crate::state::{HoldFlag, PauseFlag};
use crate::testutil::TempDir;

type Hook = Box<dyn Fn(Duration, usize) + Send + Sync>;

/// A fake clock that watches the fake desktop. No time passes between an input and the next look
/// at the clock, so the moment it first sees the n-th input is the moment that input was sent.
struct Watcher {
    now: Mutex<Duration>,
    fake: Arc<FakeBackend>,
    /// What counts as one unit of progress: a click, or a typed character.
    counts: fn(&FakeBackend) -> usize,
    /// `seen[i]`: when the (i+1)-th unit was first seen.
    seen: Mutex<Vec<Duration>>,
    /// Called at every look at the clock with the time and the units so far; it plays the daemon's
    /// `hold` and `pause` routes arriving from another thread.
    hook: OnceLock<Hook>,
}

fn clicks(fake: &FakeBackend) -> usize {
    fake.events()
        .iter()
        .filter(|e| matches!(e, InputEvent::Click { .. }))
        .count()
}

fn typed(fake: &FakeBackend) -> usize {
    fake.typed_text().chars().count()
}

impl Watcher {
    fn look(&self, now: Duration) {
        let n = (self.counts)(&self.fake);
        {
            let mut seen = self.seen.lock().unwrap();
            while seen.len() < n {
                seen.push(now);
            }
        }
        if let Some(hook) = self.hook.get() {
            hook(now, n);
        }
    }

    fn seen(&self) -> Vec<Duration> {
        self.seen.lock().unwrap().clone()
    }
}

impl Clock for Watcher {
    fn now(&self) -> Duration {
        let now = *self.now.lock().unwrap();
        self.look(now);
        now
    }

    fn sleep(&self, d: Duration) {
        let now = {
            let mut n = self.now.lock().unwrap();
            *n += d;
            *n
        };
        self.look(now);
    }
}

struct Rig {
    fake: Arc<FakeBackend>,
    clock: Arc<Watcher>,
    computer: Computer,
    hold: Arc<HoldFlag>,
    pause: Arc<PauseFlag>,
    _tmp: TempDir,
}

fn rig(app: &str, counts: fn(&FakeBackend) -> usize) -> Rig {
    let tmp = TempDir::new("hold");
    let mut env = MapEnv::new();
    env.set("HEKATON_ACKNOWLEDGED", "1");
    env.set("TEMP", &tmp.path().to_string_lossy());
    let fake = Arc::new(FakeBackend::new());
    fake.set_displays(vec![Display {
        id: 1,
        name: "kit".into(),
        rect: Rect::from_xywh(0, 0, W, H),
        scale: 1.0,
        primary: true,
    }]);
    fake.set_screen(textured(W as u32, H as u32));
    let clock = Arc::new(Watcher {
        now: Mutex::new(Duration::ZERO),
        fake: fake.clone(),
        counts,
        seen: Mutex::new(Vec::new()),
        hook: OnceLock::new(),
    });
    let cfg = Arc::new(Config::new(Paths::in_dir(tmp.path().join("data")), env));
    let computer = Computer::new(fake.clone(), clock.clone(), cfg);
    let w = fake.add_window(crate::backend::WindowInfo::basic(
        "Flights",
        app,
        5,
        Rect::from_xywh(10, 10, W - 20, H - 20),
    ));
    fake.set_foreground(Some(w));
    Rig {
        fake,
        clock,
        hold: Arc::clone(&computer.hold),
        pause: Arc::clone(&computer.pause),
        computer,
        _tmp: tmp,
    }
}

fn three_clicks() -> serde_json::Value {
    json!({"actions": [
        {"action": "left_click", "coordinate": [20, 20]},
        {"action": "left_click", "coordinate": [60, 60]},
        {"action": "left_click", "coordinate": [100, 100]},
    ]})
}

/// What the call said, whether it worked or not.
fn said(out: &super::many::ToolOutcome) -> String {
    out.result.clone().or(out.error.clone()).unwrap_or_default()
}

#[test]
fn a_hold_before_the_second_click_makes_it_wait_and_all_three_run() {
    let r = rig("notepad.exe", clicks);
    let set_at = Arc::new(Mutex::new(None::<Duration>));
    {
        let (hold, set_at) = (Arc::clone(&r.hold), Arc::clone(&set_at));
        let hook: Hook = Box::new(move |now, n| {
            let mut at = set_at.lock().unwrap();
            if n >= 1 && at.is_none() {
                hold.set(now, 500);
                *at = Some(now);
            }
        });
        assert!(r.clock.hook.set(hook).is_ok());
    }
    let out = r.computer.execute(&three_clicks(), &Caller::unknown());
    assert!(out.ok, "{}", said(&out));
    let set_at = set_at.lock().unwrap().expect("the hold was set");
    let seen = r.clock.seen();
    assert_eq!(seen.len(), 3, "all three clicks ran: {}", said(&out));
    assert!(
        seen[1] >= set_at + Duration::from_millis(500),
        "the second click came at {:?}, the hold was set at {set_at:?}",
        seen[1]
    );
    assert!(seen[2] >= seen[1]);
}

#[test]
fn a_hold_that_is_ended_early_lets_the_call_carry_on_at_once() {
    let r = rig("notepad.exe", clicks);
    let set_at = Arc::new(Mutex::new(None::<Duration>));
    {
        let (hold, set_at) = (Arc::clone(&r.hold), Arc::clone(&set_at));
        let hook: Hook = Box::new(move |now, n| {
            let mut at = set_at.lock().unwrap();
            match *at {
                None if n >= 1 => {
                    hold.set(now, 5000);
                    *at = Some(now);
                }
                Some(t) if now >= t + Duration::from_millis(100) => hold.end(),
                _ => {}
            }
        });
        assert!(r.clock.hook.set(hook).is_ok());
    }
    let out = r.computer.execute(&three_clicks(), &Caller::unknown());
    assert!(out.ok, "{}", said(&out));
    let set_at = set_at.lock().unwrap().expect("the hold was set");
    let seen = r.clock.seen();
    assert_eq!(seen.len(), 3, "{}", said(&out));
    assert!(seen[1] >= set_at + Duration::from_millis(100), "{seen:?}");
    assert!(
        seen[1] < set_at + Duration::from_millis(400),
        "carried on soon after the end, not after 5 s: {seen:?}"
    );
}

#[test]
fn a_pause_during_a_hold_fails_the_call_and_the_rest_never_run() {
    let r = rig("notepad.exe", clicks);
    let set_at = Arc::new(Mutex::new(None::<Duration>));
    {
        let (hold, pause, set_at) = (
            Arc::clone(&r.hold),
            Arc::clone(&r.pause),
            Arc::clone(&set_at),
        );
        let hook: Hook = Box::new(move |now, n| {
            let mut at = set_at.lock().unwrap();
            match *at {
                None if n >= 1 => {
                    hold.set(now, 5000);
                    *at = Some(now);
                }
                Some(t) if now >= t + Duration::from_millis(50) => pause.set(true),
                _ => {}
            }
        });
        assert!(r.clock.hook.set(hook).is_ok());
    }
    let out = r.computer.execute(&three_clicks(), &Caller::unknown());
    assert!(!out.ok, "{}", said(&out));
    assert!(
        said(&out).contains("paused by user hotkey"),
        "{}",
        said(&out)
    );
    assert_eq!(clicks(&r.fake), 1, "steps 2 and 3 never ran");
    assert_eq!(r.clock.seen().len(), 1);
}

#[test]
fn a_hold_during_typing_makes_the_rest_of_the_characters_wait() {
    let r = rig("notepad.exe", typed);
    let set_at = Arc::new(Mutex::new(None::<Duration>));
    {
        let (hold, set_at) = (Arc::clone(&r.hold), Arc::clone(&set_at));
        let hook: Hook = Box::new(move |now, n| {
            let mut at = set_at.lock().unwrap();
            if n >= 1 && at.is_none() {
                hold.set(now, 500);
                *at = Some(now);
            }
        });
        assert!(r.clock.hook.set(hook).is_ok());
    }
    let out = r.computer.execute(
        &json!({"actions": [{"action": "type", "text": "Denver"}]}),
        &Caller::unknown(),
    );
    assert!(out.ok, "{}", said(&out));
    assert_eq!(r.fake.typed_text(), "Denver", "every character went in");
    let set_at = set_at.lock().unwrap().expect("the hold was set");
    let seen = r.clock.seen();
    assert_eq!(seen.len(), 6);
    assert!(
        seen[1] >= set_at + Duration::from_millis(500),
        "the second character came at {:?}, the hold was set at {set_at:?}",
        seen[1]
    );
}

#[test]
fn a_hold_longer_than_five_seconds_is_cut_to_five() {
    let kit = Kit::new();
    assert_eq!(kit.computer.hold(99_999), "held 5000 ms");
    kit.clock.advance(Duration::from_millis(4999));
    assert!(kit.computer.is_held());
    kit.clock.advance(Duration::from_millis(1));
    assert!(!kit.computer.is_held(), "over at 5000 ms");
    assert_eq!(kit.computer.hold(-20), "held 0 ms");
    assert!(!kit.computer.is_held(), "a negative time is no hold");
}

#[test]
fn a_new_hold_replaces_the_old_one_and_end_lifts_it() {
    let kit = Kit::new();
    kit.computer.hold(100);
    kit.computer.hold(300);
    kit.clock.advance(Duration::from_millis(200));
    assert!(kit.computer.is_held(), "the second hold renewed the first");
    assert_eq!(kit.computer.end_hold(), "released");
    assert!(!kit.computer.is_held());
}

#[test]
fn a_hold_is_ignored_while_hekaton_speaks() {
    let kit = Kit::new();
    kit.fake.set_speaking(true);
    assert_eq!(kit.computer.hold(500), "ignored: Hekaton is speaking");
    assert!(!kit.computer.is_held());
    // ending a hold is always allowed
    kit.computer.hold.set(kit.clock.now(), 500);
    assert!(kit.computer.is_held());
    assert_eq!(kit.computer.end_hold(), "released");
    assert!(!kit.computer.is_held());
}

#[test]
fn a_pause_ends_a_hold_so_nothing_waits_after_resume() {
    let kit = Kit::new();
    let c = &kit.computer;
    c.hold(5000);
    assert!(c.is_held());
    c.pause_and_release().unwrap();
    c.pause_flag().set(false);
    assert!(!c.is_held(), "the stop ended the hold");
}
