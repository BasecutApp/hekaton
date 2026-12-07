//! Round 1b (2026-12-07), item 12b: a wait right after a failed navigation returns at once.
//!
//! Evidence: two benchmark runs sent `wait_for_text` in the same reply as a refused `type` of the
//! URL, so the wait spent its whole timeout (15.4 s and 10.5 s) on a page that was never opened. The
//! tool did what it was told; the fix is to say so at once. The state is one note per session
//! ([`super::Memory`]): when the last call failed, what it was, and when.

use std::time::Duration;

use serde_json::Value;

use super::args::Args;
use super::error::{StepError, StepResult};
use super::{Ctx, ManyResult};

/// A wait is fail-fast only when the failure was this recent.
pub(crate) const FAIL_FAST_WINDOW: Duration = Duration::from_secs(2);
/// What the reply of a fail-fast wait starts with. Such a reply is never itself noted as a failure,
/// so a run of waits cannot keep the window open.
pub(crate) const FAIL_FAST_PREFIX: &str = "the previous call failed (";

/// The last failed call of a session.
#[derive(Debug, Clone)]
pub(crate) struct LastFailure {
    /// When it ended, on the tool's clock.
    pub at: Duration,
    /// It was an attempt to open a page.
    pub navigation: bool,
    /// Its error, cut short.
    pub reason: String,
}

/// Does this text look like the address of a page (what a model types after `ctrl+l`)?
fn looks_like_url(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return false;
    }
    let low = t.to_lowercase();
    if [
        "http://", "https://", "www.", "about:", "file:", "edge:", "chrome:",
    ]
    .iter()
    .any(|p| low.starts_with(p))
    {
        return true;
    }
    // `example.com` or `example.com/path?x=1`: a dotted host with a letters-only last label
    let host = low.split(['/', '?', '#']).next().unwrap_or("");
    let mut labels = host.rsplit('.');
    let last = labels.next().unwrap_or("");
    host.contains('.')
        && last.len() >= 2
        && last.chars().all(|c| c.is_ascii_alphabetic())
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
}

/// Is this one step an attempt to open a page: `open_app` with a url, or `type` of an address?
fn step_is_navigation(step: &Value) -> bool {
    match step.get("action").and_then(Value::as_str) {
        Some("open_app") => step
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| !u.trim().is_empty()),
        Some("type") => step
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(looks_like_url),
        _ => false,
    }
}

/// Does this call try to open a page anywhere in it?
fn call_is_navigation(args: &Args) -> bool {
    let whole = Value::Object(args.clone());
    match args.get("actions").and_then(Value::as_array) {
        Some(steps) => steps.iter().any(step_is_navigation),
        None => step_is_navigation(&whole),
    }
}

/// The first part of an error, one line, at most 80 characters.
fn short_reason(message: &str) -> String {
    let line = message.lines().next().unwrap_or("");
    let cut = line.split(';').next().unwrap_or(line).trim();
    if cut.chars().count() > 80 {
        let head: String = cut.chars().take(77).collect();
        format!("{head}...")
    } else {
        cut.to_string()
    }
}

impl Ctx<'_> {
    /// Remember how a call ended: a failure is noted for the next call, a success clears the note.
    pub(crate) fn note_call_outcome(&self, args: &Args, out: &StepResult<ManyResult>) {
        let error: Option<&StepError> = match out {
            Err(e) => Some(e),
            Ok(done) => done.failure.as_ref().map(|f| &f.error),
        };
        let mut mem = self.c.mem();
        match error {
            Some(e) if e.message().starts_with(FAIL_FAST_PREFIX) => {}
            Some(e) => {
                mem.last_failure = Some(LastFailure {
                    at: self.clock().now(),
                    navigation: call_is_navigation(args),
                    reason: short_reason(e.message()),
                });
            }
            None => mem.last_failure = None,
        }
    }

    /// Is the page this task works in still the blank one? Under an allowlist that is any window it
    /// permits; without one, the window in front.
    fn page_is_blank(&self) -> bool {
        let blank = |title: &str| title.to_lowercase().contains("about:blank");
        if self.o.only_apps.is_empty() {
            return self
                .fg_root()
                .and_then(|w| self.info(w))
                .is_some_and(|i| blank(&i.title));
        }
        self.allowed_windows().iter().any(|w| blank(&w.title))
    }

    /// Called by `wait` and `wait_for_text` before they wait. Errors when the call before this one
    /// failed within [`FAIL_FAST_WINDOW`] and either that call tried to open a page or the page is
    /// still `about:blank`: waiting would only spend the timeout on a page that is not there.
    pub(crate) fn refuse_wait_after_failure(&self) -> StepResult<()> {
        let Some(last) = self.c.mem().last_failure.clone() else {
            return Ok(());
        };
        if self.clock().now().saturating_sub(last.at) > FAIL_FAST_WINDOW {
            return Ok(());
        }
        if last.navigation || self.page_is_blank() {
            return Err(StepError::target(format!(
                "{FAIL_FAST_PREFIX}{}); not waiting",
                last.reason
            )));
        }
        Ok(())
    }
}
