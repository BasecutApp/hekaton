//! What the person says aloud, for any AI app that drives Hekaton.
//!
//! A speech reader outside Hekaton (an "ear": `hekaton ear`, Talk's bar, or any other program)
//! posts what it hears to the daemon's `voice` route. Hekaton keeps it here, so every app's calls
//! see the same words the same way:
//!
//! - While the person is talking, or has said something the model has not been told yet, a
//!   running call stops before its next input and the reply carries the words. A call that would
//!   act is not run until the model has heard them. The newest words win.
//! - A lone "stop" pauses Hekaton as the stop key does; "go on" resumes it.
//! - The `listen` step waits for the next thing said, so a model can keep a voice loop.
//!
//! The ear's protocol, one JSON object per POST to `/voice` with the daemon's token:
//! `{"event": "ready"}` when it starts listening (and now and then while it does),
//! `{"event": "words", "text": "so far"}` while a sentence is being said,
//! `{"event": "done", "text": "the whole sentence"}` when it ends,
//! `{"event": "cancel"}` when what started was not speech after all,
//! `{"event": "bye"}` when it stops listening.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

/// A sentence whose ear has sent nothing for this long is over: the ear died or lost the mic.
pub const QUIET: Duration = Duration::from_secs(5);

/// A finished sentence nobody was told within this is dropped: by then it is not about the
/// screen as it is.
pub const STALE: Duration = Duration::from_secs(300);

/// An ear that has sent nothing for this long is taken to be gone (`ready` comes every 30 s).
pub const EAR_GONE: Duration = Duration::from_secs(90);

/// The most of one sentence kept, in characters.
const MAX_CHARS: usize = 2000;

/// What a heard event asks Hekaton to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// Nothing for the hands to do (the ear said hello, or a sentence is still being said).
    Noted,
    /// A sentence ended and waits for the model.
    Said,
    /// The person said "stop": pause, as the stop key does.
    Stop,
    /// The person said "go on" while Hekaton was paused: resume.
    GoOn,
}

/// The words the model has not been told yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Words {
    /// The finished sentences, oldest first, joined with spaces.
    pub text: String,
    /// How long ago the first of them ended.
    pub age: Duration,
}

#[derive(Debug, Default)]
struct State {
    /// The sentence being said: its words so far and when the ear last sent any.
    talking: Option<(String, Duration)>,
    /// Finished sentences not told yet, with when each ended.
    said: VecDeque<(String, Duration)>,
    /// When the ear last sent anything; `None` before the first event or after `bye`.
    ear: Option<Duration>,
}

/// The person's words between the ear and the model. One per daemon, shared by every caller.
#[derive(Debug, Default)]
pub struct Voice {
    state: Mutex<State>,
}

impl Voice {
    /// Nothing heard yet.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// One event from the ear (see the module comment). `paused` says whether Hekaton is paused
    /// now, so that "go on" only resumes a pause and is ordinary words otherwise.
    pub fn heard(
        &self,
        event: &str,
        text: &str,
        paused: bool,
        now: Duration,
    ) -> Result<Heard, String> {
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text: String = text.chars().take(MAX_CHARS).collect();
        let mut s = self.lock();
        match event {
            "ready" => {
                s.ear = Some(now);
                Ok(Heard::Noted)
            }
            "bye" => {
                s.talking = None;
                s.ear = None;
                Ok(Heard::Noted)
            }
            "cancel" => {
                s.ear = Some(now);
                s.talking = None;
                Ok(Heard::Noted)
            }
            "words" => {
                s.ear = Some(now);
                if !text.is_empty() {
                    s.talking = Some((text, now));
                }
                Ok(Heard::Noted)
            }
            "done" => {
                s.ear = Some(now);
                s.talking = None;
                let plain = plain(&text);
                if plain.is_empty() {
                    return Ok(Heard::Noted);
                }
                if STOP_WORDS.contains(&plain.as_str()) {
                    return Ok(Heard::Stop);
                }
                if paused && GO_ON_WORDS.contains(&plain.as_str()) {
                    return Ok(Heard::GoOn);
                }
                s.said.push_back((text, now));
                Ok(Heard::Said)
            }
            other => Err(format!(
                "unknown voice event {other:?}; one of: ready, words, done, cancel, bye"
            )),
        }
    }

    fn drop_old(s: &mut State, now: Duration) {
        if s.talking
            .as_ref()
            .is_some_and(|(_, at)| now.saturating_sub(*at) >= QUIET)
        {
            s.talking = None;
        }
        while s
            .said
            .front()
            .is_some_and(|(_, at)| now.saturating_sub(*at) >= STALE)
        {
            s.said.pop_front();
        }
    }

    /// Is the person talking, or have they said something the model has not been told?
    pub fn pending(&self, now: Duration) -> bool {
        let mut s = self.lock();
        Self::drop_old(&mut s, now);
        s.talking.is_some() || !s.said.is_empty()
    }

    /// The words of the sentence still being said, if one is.
    pub fn so_far(&self, now: Duration) -> Option<String> {
        let mut s = self.lock();
        Self::drop_old(&mut s, now);
        s.talking.as_ref().map(|(t, _)| t.clone())
    }

    /// The finished sentences not told yet, taken (the next call does not get them again).
    pub fn take(&self, now: Duration) -> Option<Words> {
        let mut s = self.lock();
        Self::drop_old(&mut s, now);
        let first = s.said.front()?.1;
        let text = s
            .said
            .drain(..)
            .map(|(t, _)| t)
            .collect::<Vec<_>>()
            .join(" ");
        Some(Words {
            text,
            age: now.saturating_sub(first),
        })
    }

    /// Is an ear listening (it sent something in the last [`EAR_GONE`])?
    pub fn ear(&self, now: Duration) -> bool {
        self.lock()
            .ear
            .is_some_and(|at| now.saturating_sub(at) < EAR_GONE)
    }
}

/// Lower case, letters, digits and single spaces only: "Stop!" and " stop. " are both "stop".
fn plain(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Is this sentence only a stop word? It is heard even while Hekaton itself speaks.
pub fn is_stop(text: &str) -> bool {
    STOP_WORDS.contains(&plain(text).as_str())
}

/// A sentence that is only one of these pauses Hekaton.
const STOP_WORDS: [&str; 8] = [
    "stop",
    "stop stop",
    "stop now",
    "stop it",
    "stop that",
    "hekaton stop",
    "stop hekaton",
    "pause",
];

/// A sentence that is only one of these resumes a pause.
const GO_ON_WORDS: [&str; 6] = [
    "go on",
    "resume",
    "continue",
    "keep going",
    "carry on",
    "go ahead",
];

/// The reply line that hands the model the person's words.
pub fn said_line(words: &Words) -> String {
    let when = if words.age >= Duration::from_secs(30) {
        format!(" {} s ago", words.age.as_secs())
    } else {
        String::new()
    };
    format!(
        "The person said aloud{when}: \"{}\" Their newest words win over the task so far. \
         ({{\"action\":\"listen\"}} waits for what they say next; {{\"action\":\"say\",\"text\":...}} \
         answers aloud.)",
        words.text
    )
}

/// The reply line for a person still talking when the call had to end.
pub fn talking_line(so_far: &str) -> String {
    format!(
        "The person is still talking (so far: \"{so_far}\"). Call listen for the rest before \
         you act."
    )
}

/// Why a step stopped: the person started talking.
pub const STOPPED: &str = "stopped: the person started talking. No more input was sent";

#[cfg(test)]
mod tests {
    use super::*;

    fn s(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_sentence_is_pending_from_its_first_words_until_it_is_taken() {
        let v = Voice::new();
        assert!(!v.pending(s(0)));
        assert_eq!(v.heard("words", "make it", false, s(1)), Ok(Heard::Noted));
        assert!(v.pending(s(1)));
        assert_eq!(v.so_far(s(1)).as_deref(), Some("make it"));
        assert_eq!(v.take(s(1)), None, "nothing finished yet");
        assert_eq!(
            v.heard("done", "  make it   Denver ", false, s(2)),
            Ok(Heard::Said)
        );
        assert_eq!(v.so_far(s(2)), None);
        assert!(v.pending(s(2)));
        let w = v.take(s(3)).unwrap();
        assert_eq!(w.text, "make it Denver");
        assert_eq!(w.age, s(1));
        assert!(!v.pending(s(3)));
        assert_eq!(v.take(s(3)), None, "taken once");
    }

    #[test]
    fn several_sentences_come_together_oldest_first() {
        let v = Voice::new();
        v.heard("done", "Book the flight.", false, s(1)).unwrap();
        v.heard("done", "Make it Denver.", false, s(4)).unwrap();
        let w = v.take(s(5)).unwrap();
        assert_eq!(w.text, "Book the flight. Make it Denver.");
        assert_eq!(w.age, s(4));
    }

    #[test]
    fn stop_and_go_on_are_not_words_for_the_model() {
        let v = Voice::new();
        assert_eq!(v.heard("done", "Stop!", false, s(1)), Ok(Heard::Stop));
        assert_eq!(
            v.heard("done", "hekaton, stop.", false, s(1)),
            Ok(Heard::Stop)
        );
        assert_eq!(v.heard("done", "Go on.", true, s(2)), Ok(Heard::GoOn));
        assert!(!v.pending(s(2)));
        // not paused: "go on" is an answer like any other
        assert_eq!(v.heard("done", "Go on.", false, s(3)), Ok(Heard::Said));
        // "stop" inside a sentence is a sentence
        assert_eq!(
            v.heard("done", "stop at the second one", false, s(4)),
            Ok(Heard::Said)
        );
        assert_eq!(v.take(s(5)).unwrap().text, "Go on. stop at the second one");
    }

    #[test]
    fn a_dead_ear_or_an_old_sentence_does_not_hold_the_hands_forever() {
        let v = Voice::new();
        v.heard("words", "and then", false, s(10)).unwrap();
        assert!(v.pending(s(14)));
        assert!(!v.pending(s(15)), "no news for QUIET: the sentence is over");
        v.heard("done", "use the second one", false, s(20)).unwrap();
        assert!(v.pending(s(319)));
        assert!(!v.pending(s(320)), "nobody took it within STALE");
    }

    #[test]
    fn noise_cancel_and_bye_clear_the_sentence_but_keep_finished_ones() {
        let v = Voice::new();
        v.heard("words", "uh", false, s(1)).unwrap();
        v.heard("cancel", "", false, s(1)).unwrap();
        assert!(!v.pending(s(1)));
        v.heard("done", "...", false, s(2)).unwrap();
        assert!(!v.pending(s(2)), "punctuation alone is not speech");
        v.heard("done", "next page", false, s(3)).unwrap();
        v.heard("words", "and", false, s(4)).unwrap();
        v.heard("bye", "", false, s(4)).unwrap();
        assert_eq!(v.so_far(s(4)), None);
        assert!(!v.ear(s(4)));
        assert_eq!(v.take(s(4)).unwrap().text, "next page");
    }

    #[test]
    fn the_ear_counts_as_listening_for_a_while_after_it_last_spoke() {
        let v = Voice::new();
        assert!(!v.ear(s(0)));
        v.heard("ready", "", false, s(0)).unwrap();
        assert!(v.ear(s(89)));
        assert!(!v.ear(s(90)));
        assert!(v.heard("shout", "", false, s(1)).is_err());
    }

    #[test]
    fn the_reply_lines_say_who_spoke_and_when() {
        let w = Words {
            text: "make it Denver".into(),
            age: s(2),
        };
        assert!(
            said_line(&w).starts_with(
                "The person said aloud: \"make it Denver\" Their newest words win over the task so far."
            ),
            "{}",
            said_line(&w)
        );
        assert!(said_line(&w).contains("{\"action\":\"listen\"}"));
        let old = Words { age: s(45), ..w };
        assert!(said_line(&old).starts_with("The person said aloud 45 s ago:"));
        assert!(talking_line("make it").contains("Call listen"));
    }
}
