//! The person's voice in a call: a call stops when they talk, the reply carries their words,
//! "stop" and "go on", and the `listen` and `say` steps.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::json;

use super::Computer;
use super::testkit::{H, Kit, W, textured};
use crate::backend::fake::FakeBackend;
use crate::backend::{Display, Rect};
use crate::caller::Caller;
use crate::clock::Clock;
use crate::config::Config;
use crate::env::MapEnv;
use crate::paths::Paths;
use crate::testutil::TempDir;
use crate::voice::{STOPPED, Voice};

fn said(kit: &Kit, text: &str) {
    let now = kit.clock.now();
    kit.computer.voice().heard("ready", "", false, now).unwrap();
    kit.computer
        .voice()
        .heard("done", text, false, now)
        .unwrap();
}

#[test]
fn a_call_after_the_person_spoke_is_not_run_and_carries_their_words() {
    let kit = Kit::new();
    kit.front("Flights", "msedge.exe", 5);
    said(&kit, "Make it Denver.");
    let out = kit.computer.execute(
        &json!({"action": "left_click", "coordinate": [5, 5]}),
        &kit.who,
    );
    assert!(!out.ok);
    let error = out.error.unwrap_or_default();
    assert!(error.starts_with("not run: the person spoke"), "{error}");
    assert!(
        error.contains("The person said aloud: \"Make it Denver.\""),
        "{error}"
    );
    assert!(kit.fake.events().is_empty(), "nothing was sent");
    // told once: the next call runs
    let out = kit.computer.execute(
        &json!({"action": "left_click", "coordinate": [5, 5]}),
        &kit.who,
    );
    assert!(out.ok, "{:?}", out.error);
    assert!(!kit.fake.events().is_empty());
    assert!(!out.result.unwrap_or_default().contains("The person said"));
}

#[test]
fn with_no_ear_nothing_changes() {
    let kit = Kit::new();
    kit.front("Flights", "msedge.exe", 5);
    let out = kit.computer.execute(
        &json!({"action": "left_click", "coordinate": [5, 5]}),
        &kit.who,
    );
    assert!(out.ok, "{:?}", out.error);
    assert!(!out.result.unwrap_or_default().contains("person"));
}

#[test]
fn listen_takes_what_was_said_and_waits_for_the_next() {
    let kit = Kit::new();
    let err = kit.step(json!({"action": "listen"})).unwrap_err();
    assert!(err.message().contains("no ear is listening"), "{err:?}");
    let now = kit.clock.now();
    kit.computer.voice().heard("ready", "", false, now).unwrap();
    let (note, img) = kit.step(json!({"action": "listen", "timeout": 2})).unwrap();
    assert_eq!(note, "nothing said in 2 s");
    assert!(img.is_none());
    // words said before the call: a call that starts with listen runs and takes them
    said(&kit, "Next page.");
    let out = kit.computer.execute(&json!({"action": "listen"}), &kit.who);
    assert!(out.ok, "{:?}", out.error);
    assert!(
        out.result
            .as_deref()
            .unwrap_or_default()
            .starts_with("The person said aloud: \"Next page.\" Their newest words win"),
        "{:?}",
        out.result
    );
    assert!(out.images.is_empty(), "no picture after listening");
    // a sentence not finished when the wait ends
    let now = kit.clock.now();
    kit.computer
        .voice()
        .heard("words", "and then", false, now)
        .unwrap();
    let (note, _) = kit.step(json!({"action": "listen", "timeout": 1})).unwrap();
    assert!(
        note.contains("still talking (so far: \"and then\")"),
        "{note}"
    );
}

#[test]
fn stop_pauses_and_go_on_resumes() {
    let kit = Kit::new();
    kit.front("Flights", "msedge.exe", 5);
    assert_eq!(kit.computer.hear("done", "Stop!").as_deref(), Ok("paused"));
    assert!(kit.computer.pause_flag().is_paused());
    let out = kit.computer.execute(
        &json!({"action": "left_click", "coordinate": [5, 5]}),
        &kit.who,
    );
    assert_eq!(out.error.as_deref(), Some("paused by user hotkey"));
    assert_eq!(
        kit.computer.hear("done", "Go on.").as_deref(),
        Ok("resumed")
    );
    assert!(!kit.computer.pause_flag().is_paused());
    assert!(!kit.computer.voice().pending(kit.clock.now()));
    assert!(kit.fake.events().is_empty());
}

#[test]
fn hekaton_does_not_hear_its_own_voice() {
    let kit = Kit::new();
    kit.fake.set_speaking(true);
    assert_eq!(
        kit.computer.hear("done", "Done, it is Denver.").as_deref(),
        Ok("ignored: Hekaton is speaking")
    );
    assert!(!kit.computer.voice().pending(kit.clock.now()));
    kit.fake.set_speaking(false);
    assert_eq!(kit.computer.hear("done", "Thanks.").as_deref(), Ok("said"));
}

#[test]
fn say_speaks_a_short_line_and_an_empty_one_stops_it() {
    let kit = Kit::new();
    let (note, img) = kit
        .step(json!({"action": "say", "text": "Done, it is   Denver."}))
        .unwrap();
    assert_eq!(note, "saying: \"Done, it is Denver.\"");
    assert!(img.is_none());
    assert_eq!(
        kit.step(json!({"action": "say"})).unwrap().0,
        "stopped speaking"
    );
    assert_eq!(
        kit.fake.said(),
        vec!["Done, it is Denver.".to_string(), String::new()]
    );
    let long = "word ".repeat(300);
    assert!(kit.step(json!({"action": "say", "text": long})).is_err());
}

/// A clock whose person starts talking at the first wait after the fake got some input, and
/// finishes the sentence half a second later.
struct Talker {
    now: Mutex<Duration>,
    fake: Arc<FakeBackend>,
    voice: OnceLock<Arc<Voice>>,
    /// 0: waiting for input; 1: talking since the time held; 2: done.
    phase: Mutex<(u8, Duration, usize)>,
}

impl Clock for Talker {
    fn now(&self) -> Duration {
        *self.now.lock().unwrap()
    }

    fn sleep(&self, d: Duration) {
        let now = {
            let mut n = self.now.lock().unwrap();
            *n += d;
            *n
        };
        let Some(voice) = self.voice.get() else {
            return;
        };
        let mut phase = self.phase.lock().unwrap();
        let sent = self.fake.events().len();
        if phase.0 == 0 && sent > 0 {
            voice.heard("ready", "", false, now).unwrap();
            voice.heard("words", "make it", false, now).unwrap();
            *phase = (1, now, sent);
        } else if phase.0 == 1 && now >= phase.1 + Duration::from_millis(500) {
            voice.heard("done", "Make it Denver.", false, now).unwrap();
            phase.0 = 2;
        }
    }
}

#[test]
fn a_running_batch_stops_when_the_person_starts_talking_and_hears_them_out() {
    let tmp = TempDir::new("voice");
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
    let clock = Arc::new(Talker {
        now: Mutex::new(Duration::ZERO),
        fake: fake.clone(),
        voice: OnceLock::new(),
        phase: Mutex::new((0, Duration::ZERO, 0)),
    });
    let cfg = Arc::new(Config::new(Paths::in_dir(tmp.path().join("data")), env));
    let computer = Computer::new(fake.clone(), clock.clone(), cfg);
    clock.voice.set(Arc::clone(&computer.voice)).unwrap();
    let w = fake.add_window(crate::backend::WindowInfo::basic(
        "Flights",
        "msedge.exe",
        5,
        Rect::from_xywh(10, 10, W - 20, H - 20),
    ));
    fake.set_foreground(Some(w));
    let out = computer.execute(
        &json!({"actions": [
            {"action": "left_click", "coordinate": [20, 20]},
            {"action": "wait", "duration": 3},
            {"action": "left_click", "coordinate": [30, 30]},
            {"action": "type", "text": "Chicago"},
        ]}),
        &Caller::unknown(),
    );
    let text = out.result.clone().or(out.error.clone()).unwrap_or_default();
    let phase = *clock.phase.lock().unwrap();
    assert_eq!(phase.0, 2, "the sentence ended while the reply waited");
    assert_eq!(
        fake.events().len(),
        phase.2,
        "no input after they started: {text}"
    );
    assert!(fake.typed_text().is_empty(), "{text}");
    assert!(text.contains(STOPPED), "{text}");
    assert!(
        text.contains(
            "\nThe person said aloud: \"Make it Denver.\" Their newest words win over the task so far."
        ),
        "{text}"
    );
    assert!(!computer.voice().pending(clock.now()), "told once");
}
