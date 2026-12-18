//! The `shortcut` action: press a program's own keyboard shortcut for a named command (2026-12-18,
//! Skydive parity). The tables live in [`crate::appkeys`]; this is the glue.
//!
//! `shortcut(text="new tab")` reads which program the step works in (the window it names, else the
//! one a read means), finds that program's chord and sends it as a `key` step, so the key goes
//! through every check a key does. With no text it lists the window's commands and sends nothing.
//! A command that sends, deletes or leaves something is put to the person first when ask-first is
//! on, unless the key step asks about that chord itself (Enter, Ctrl+Enter, Delete).

use serde_json::{Map, Value};

use super::Ctx;
use super::actions::StepOut;
use super::args::{Args, text as text_arg};
use super::error::{StepError, StepResult};
use crate::appkeys;
use crate::keys::Platform;

/// Is this step a `shortcut` that only lists commands?
pub(crate) fn lists_only(step: &Map<String, Value>) -> bool {
    step.get("action").and_then(Value::as_str) == Some("shortcut")
        && step
            .get("text")
            .and_then(Value::as_str)
            .is_none_or(|t| t.trim().is_empty())
}

impl Ctx<'_> {
    pub(crate) fn run_shortcut(&self, step: &Args) -> StepResult<StepOut> {
        let query = text_arg(step, "text");
        let named = text_arg(step, "window");
        let named = named.trim();
        let w = self.meant_window(named)?;
        let (app, title) = self.info(w).map(|i| (i.app, i.title)).unwrap_or_default();
        let platform = Platform::current();
        if query.trim().is_empty() {
            let filter = text_arg(step, "filter");
            return Ok((
                format!(
                    "shortcuts in {}:\n{}",
                    if app.is_empty() {
                        "this window"
                    } else {
                        app.as_str()
                    },
                    appkeys::list(platform, &app, &title, &filter)
                ),
                None,
            ));
        }
        let hit = appkeys::find(platform, &app, &title, &query).map_err(StepError::value)?;
        // a named window that is not in front comes to the front first, with the window action's
        // own checks
        if !named.is_empty() && self.fg_root() != Some(w) {
            let mut focus = Map::new();
            focus.insert("action".into(), "window".into());
            focus.insert("op".into(), "focus".into());
            focus.insert("window".into(), named.into());
            self.run(&focus)?;
        }
        if hit.ask && super::ask_first::asked_key(&hit.chord).is_none() {
            self.ask_about_shortcut(hit.name, &hit.chord, Some(w))?;
        }
        let mut key = step.clone();
        key.insert("action".into(), "key".into());
        key.insert("text".into(), Value::from(hit.chord.clone()));
        key.remove("window");
        key.remove("filter");
        let (note, picture) = self.run(&key)?;
        Ok((format!("{} ({}): {note}", hit.name, hit.table), picture))
    }
}
