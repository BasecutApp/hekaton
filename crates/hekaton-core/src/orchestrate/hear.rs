//! The person's voice in a call: the `listen` and `say` steps, and the words a reply carries.
//! The words come from an ear outside Hekaton through the daemon's `voice` route (see
//! [`crate::voice`]).

use std::time::Duration;

use serde_json::Value;

use super::args::{Args, float_or, text as text_arg};
use super::error::{StepError, StepResult};
use super::many::ToolOutcome;
use super::{Computer, Ctx};
use crate::audit::log_action;
use crate::voice::{Heard, said_line, talking_line};

/// How long a reply waits for the end of a sentence the person is still saying.
const SENTENCE_WAIT: Duration = Duration::from_secs(20);

/// How often a wait looks at the words again.
const POLL: Duration = Duration::from_millis(50);

/// The most a `say` line may hold, in characters.
const SAY_MAX: usize = 1000;

impl Computer {
    /// A short hold on the hands (the daemon's `hold` route): the running call waits before its
    /// next input for `ms` (at most 5000), then goes on. Said again, it renews the hold. While
    /// Hekaton itself speaks the hold is ignored, as words heard then are.
    pub fn hold(&self, ms: i64) -> String {
        if self.backend.speaking() {
            return "ignored: Hekaton is speaking".into();
        }
        let held = self
            .hold
            .set(self.clock.now(), u64::try_from(ms).unwrap_or(0));
        format!("held {held} ms")
    }

    /// Lift a hold (`{"end": true}` on the `hold` route).
    pub fn end_hold(&self) -> String {
        self.hold.end();
        "released".into()
    }

    /// Is a hold on right now? (The `held` field of `/health`.)
    pub fn is_held(&self) -> bool {
        self.hold.active(self.clock.now())
    }

    /// One event from an ear (the daemon's `voice` route). A lone "stop" pauses Hekaton as the
    /// stop key does, and "go on" resumes it, but only that spoken stop. Words heard while Hekaton itself speaks are dropped:
    /// that is its own voice.
    pub fn hear(&self, event: &str, text: &str) -> Result<String, String> {
        if matches!(event, "words" | "done")
            && self.backend.speaking()
            && !(event == "done" && crate::voice::is_stop(text))
        {
            return Ok("ignored: Hekaton is speaking".into());
        }
        let now = self.clock.now();
        match self.voice.heard(event, text, self.pause.is_paused(), now)? {
            Heard::Noted => Ok("heard".into()),
            Heard::Said => {
                log_action(
                    self.cfg.paths(),
                    "voice",
                    &serde_json::json!({"event": event, "text": text}),
                    "said",
                    true,
                );
                Ok("said".into())
            }
            Heard::Stop => {
                self.pause_and_release_by("a spoken \"stop\"")
                    .map_err(|e| format!("paused, but owned input release failed: {e}"))?;
                self.voice_stop
                    .store(self.pause.generation(), std::sync::atomic::Ordering::SeqCst);
                let _ = self.backend.say("");
                log_action(
                    self.cfg.paths(),
                    "voice",
                    &serde_json::json!({"event": event, "text": text}),
                    "paused",
                    true,
                );
                Ok("paused".into())
            }
            // only a pause a spoken "stop" made: a video or a call saying "go on" must not undo the
            // stop key, a hand-back or the owner's pause (hk-review 9)
            Heard::GoOn
                if self.pause.generation()
                    != self.voice_stop.load(std::sync::atomic::Ordering::SeqCst) =>
            {
                log_action(
                    self.cfg.paths(),
                    "voice",
                    &serde_json::json!({"event": event, "text": text}),
                    "kept paused",
                    true,
                );
                Ok("kept paused: only the stop key or hekaton resume lifts this stop".into())
            }
            Heard::GoOn => {
                self.pause.set(false);
                log_action(
                    self.cfg.paths(),
                    "voice",
                    &serde_json::json!({"event": event, "text": text}),
                    "resumed",
                    true,
                );
                Ok("resumed".into())
            }
        }
    }

    /// The person's words for a reply: their finished sentences, after waiting (up to
    /// [`SENTENCE_WAIT`], and never past `until`) for one they are still saying. `None` when they
    /// said nothing the model has not heard.
    fn words_for_reply(&self, until: Option<Duration>) -> Option<String> {
        if !self.voice.pending(self.clock.now()) {
            return None;
        }
        let start = self.clock.now();
        let until = until.map_or(start + SENTENCE_WAIT, |u| u.min(start + SENTENCE_WAIT));
        while self.voice.so_far(self.clock.now()).is_some()
            && self.clock.now() < until
            && !self.pause.is_paused()
        {
            self.clock.sleep(POLL);
        }
        let now = self.clock.now();
        let mut lines = Vec::new();
        if let Some(words) = self.voice.take(now) {
            lines.push(said_line(&words));
        }
        if let Some(so_far) = self.voice.so_far(now) {
            lines.push(talking_line(&so_far));
        }
        let text = lines.join("\n");
        if text.is_empty() {
            return None;
        }
        // the provider gets no secret the person read out, as with the screen's own text
        if self.cfg.local_model() {
            Some(text)
        } else {
            Some(crate::redact::redact(&text).into_owned())
        }
    }

    /// When the reply must be sent by: the call's deadline, less a moment to send it.
    fn reply_deadline(&self) -> Option<Duration> {
        crate::request::remaining().map(|left| {
            self.clock
                .now()
                .saturating_add(left.saturating_sub(Duration::from_millis(500)))
        })
    }

    /// Before a call runs: if the person spoke since the model last heard them, the call does not
    /// run, and the reply carries their words instead. A call that starts with `listen` runs: it
    /// is how the model takes them.
    pub(crate) fn voice_first(&self, args: &Value) -> Option<ToolOutcome> {
        if starts_with_listen(args) || !self.voice.pending(self.clock.now()) {
            return None;
        }
        let words = self.words_for_reply(self.reply_deadline())?;
        let error = format!(
            "not run: the person spoke since your last call, so nothing was sent.\n{words}"
        );
        log_action(self.cfg.paths(), "computer", args, &error, false);
        Some(ToolOutcome {
            ok: false,
            result: None,
            error: Some(error),
            images: Vec::new(),
            mime: "image/jpeg",
            failed_step: None,
            session_id: None,
            snapshot_id: None,
            metrics: None,
            offer: None,
            frame: None,
        })
    }

    /// After a call: what the person said while it ran goes on the end of its reply.
    pub(crate) fn voice_after(&self, outcome: &mut ToolOutcome) {
        let Some(words) = self.words_for_reply(self.reply_deadline()) else {
            return;
        };
        if outcome.result.is_none() && outcome.error.is_none() {
            outcome.result = Some(String::new());
        }
        let text = match outcome.result.as_mut() {
            Some(text) => text,
            None => outcome.error.as_mut().expect("one of the two is set"),
        };
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&words);
    }
}

/// Is the call one `listen` step, or a batch whose first step is one?
fn starts_with_listen(args: &Value) -> bool {
    let first = match args.get("actions").and_then(Value::as_array) {
        Some(steps) => steps.first(),
        None => Some(args),
    };
    first
        .and_then(|s| s.get("action"))
        .and_then(Value::as_str)
        .is_some_and(|a| a.trim() == "listen")
}

impl Ctx<'_> {
    /// `listen(timeout)`: the next thing the person says aloud, or what they said that the model
    /// has not heard yet. Waits up to `timeout` seconds (default 30) for a sentence to end.
    pub(super) fn run_listen(&self, step: &Args) -> StepResult<String> {
        let voice = &self.c.voice;
        let now = self.clock().now();
        if let Some(words) = voice.take(now) {
            return Ok(said_line(&words));
        }
        if !voice.ear(now) && !voice.pending(now) {
            return Err(StepError::runtime(
                "no ear is listening: nothing can hear the person. Start one (hekaton ear, or \
                 Hekaton Talk) and call listen again",
            ));
        }
        let asked = float_or(step, "timeout", 30.0)?.clamp(0.0, 115.0);
        let until = now + super::secs(self.fit_wait(asked));
        loop {
            self.check_stopped()?;
            let now = self.clock().now();
            if let Some(words) = voice.take(now) {
                return Ok(said_line(&words));
            }
            if now >= until {
                return Ok(match voice.so_far(now) {
                    Some(so_far) => talking_line(&so_far),
                    None => format!(
                        "nothing said in {} s",
                        crate::textutil::fmt_g(asked.min(self.fit_wait(asked)))
                    ),
                });
            }
            self.clock().sleep(POLL);
        }
    }

    /// `say(text)`: speak a short line aloud with the system's voice. Returns at once; a new line
    /// cuts off the one still playing, and an empty one stops it.
    pub(super) fn run_say(&self, step: &Args) -> StepResult<String> {
        let text = text_arg(step, "text");
        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.chars().count() > SAY_MAX {
            return Err(StepError::value(format!(
                "say text is {} characters; keep it under {SAY_MAX}: a short answer, not a reading",
                text.chars().count()
            )));
        }
        self.be().say(&text)?;
        Ok(if text.is_empty() {
            "stopped speaking".into()
        } else {
            format!("saying: \"{text}\"")
        })
    }
}
