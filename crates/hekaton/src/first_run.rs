//! The MCP server's half of first-run setup ([`hekaton_core::setup`]) and of "ask before each step".
//!
//! On the first call of a computer that has not been set up, a client that can show a form gets the
//! four questions as one short form; any other client gets the questions as a note on the first reply
//! and answers with a `setup` step, which is kept here and never reaches the daemon. Neither holds up
//! the call: Cancel, Decline or no answer leaves every setting as it was.
//!
//! With `confirm_each` on, every call that acts is put to the person first: as an Allow/Deny card where
//! the client can show one, else as a question the model asks in chat before it sends the call again
//! with `"confirmed": true`. That second path trusts the model; it is the person's preference, not a
//! security boundary (`ask_first`, which the daemon enforces at each risky press, stays on with it).

use std::sync::atomic::{AtomicBool, Ordering};

use hekaton_core::actions::ACK_EXEMPT_ACTIONS;
use hekaton_core::config::Config;
use hekaton_core::mcp::Reply;
use hekaton_core::setup::{self, How};
use rmcp::model::{ElicitRequestParams, ElicitationAction};
use serde_json::{Map, Value, json};

/// How long the setup form waits for the person before the call goes on without it.
pub const FORM_WAIT: std::time::Duration = std::time::Duration::from_secs(180);

/// The key a model adds to a call the person said yes to in chat (no card in that app).
pub const CONFIRMED_KEY: &str = "confirmed";

/// What the model reads when the person must OK a call in chat first.
pub fn chat_confirm(summary: &str) -> String {
    format!(
        "Not done yet: the person asked Hekaton to check each step with them first. Ask them in chat, in one short line: \"May I {summary}?\" If they say yes, send the same call again with \"confirmed\": true. If they say no, do not do it."
    )
}

/// State for one MCP server process.
pub struct FirstRun {
    cfg: Config,
    asked: AtomicBool,
    confirm_each: AtomicBool,
    /// The questions went out as the chat note: only then may a model send the answers (hk-review 14).
    chat_asked: AtomicBool,
    /// Calls put to the person in chat in this session, by their summary: a `confirmed` call counts
    /// only as the repeat of one of these, once (hk-review 14).
    asked_in_chat: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl FirstRun {
    /// Read `cfg` once for `confirm_each`; setup is looked up at the first call.
    pub fn new(cfg: Config) -> Self {
        let each = hekaton_core::mcp::truthy_value(&cfg.get("confirm_each"));
        Self {
            cfg,
            asked: AtomicBool::new(false),
            confirm_each: AtomicBool::new(each),
            chat_asked: AtomicBool::new(false),
            asked_in_chat: std::sync::Mutex::default(),
        }
    }

    /// The config this works on.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Should this call ask the setup questions? True once per process, and only while the computer
    /// has not been set up.
    pub fn take_turn(&self) -> bool {
        setup::needed(&self.cfg) && !self.asked.swap(true, Ordering::AcqRel)
    }

    /// The setup questions went to this app as the chat note.
    pub fn sent_chat_note(&self) {
        self.chat_asked.store(true, Ordering::Release);
    }

    /// A call put to the person in chat ([`chat_confirm`]): its repeat with `confirmed` may run.
    pub fn asked_in_chat(&self, summary: &str) {
        self.asked_in_chat
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(summary.to_string());
    }

    /// Is a `confirmed` call the repeat of one put to the person? Used up by the answer.
    pub fn was_asked(&self, summary: &str) -> bool {
        self.asked_in_chat
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(summary)
    }

    /// Does every acting call need the person's OK?
    pub fn confirm_each(&self) -> bool {
        self.confirm_each.load(Ordering::Acquire)
    }

    fn reload(&self) {
        let each = hekaton_core::mcp::truthy_value(&self.cfg.get("confirm_each"));
        self.confirm_each.store(each, Ordering::Release);
    }

    /// The person answered (or cancelled) the form: save, and say what changed in one sentence.
    pub fn form_answered(&self, action: &ElicitationAction, content: Option<&Value>) -> String {
        let said = match action {
            ElicitationAction::Accept => {
                setup::save(&self.cfg, &setup::from_form(content), How::Form)
            }
            _ => setup::skip(&self.cfg, How::Form).map(|()| {
                "Setup skipped; nothing changed. The person can run hekaton setup any time.".into()
            }),
        };
        self.reload();
        said.unwrap_or_else(|e| format!("Setup answers could not be saved: {e}"))
    }

    /// A model's `setup` step: keep the answers (or the skip) and reply in one line.
    pub fn setup_step(&self, args: &Map<String, Value>) -> Reply {
        if !self.chat_asked.load(Ordering::Acquire) {
            // an app with forms shows the questions to the person: a model must not answer them
            return Reply::error(
                "Not done: the setup questions are the person's to answer. In this app they come as a form; the person can also run hekaton setup in a terminal.",
            );
        }
        if !setup::needed(&self.cfg) {
            return Reply::text(
                "Hekaton is already set up; only the person can change it, with hekaton setup in a terminal.",
            );
        }
        let out = match setup::from_step(args) {
            Err(e) => return Reply::error(e),
            Ok(None) => setup::skip(&self.cfg, How::Chat)
                .map(|()| "Setup skipped; nothing changed.".to_string()),
            Ok(Some(a)) => setup::save(&self.cfg, &a, How::Chat),
        };
        self.reload();
        match out {
            Ok(s) => Reply::text(s),
            Err(e) => Reply::error(format!("Setup answers could not be saved: {e}")),
        }
    }
}

/// The `elicitation/create` params for the setup form.
pub fn form_params() -> Option<ElicitRequestParams> {
    serde_json::from_value(json!({
        "mode": "form",
        "message": setup::FORM_MESSAGE,
        "requestedSchema": setup::form_schema(),
    }))
    .ok()
}

fn steps_of(payload: &Value) -> Vec<&Map<String, Value>> {
    match payload.get("actions") {
        Some(Value::Array(list)) if !list.is_empty() => {
            list.iter().filter_map(Value::as_object).collect()
        }
        _ => payload.as_object().into_iter().collect(),
    }
}

/// Does any step of this call click, type, open or drag (anything but a read)?
pub fn acts(payload: &Value) -> bool {
    steps_of(payload).iter().any(|s| {
        !s.get("action")
            .and_then(Value::as_str)
            .is_some_and(|a| ACK_EXEMPT_ACTIONS.contains(&a))
    })
}

fn quoted(v: Option<&Value>, most: usize) -> Option<String> {
    let t = v?.as_str()?.trim();
    if t.is_empty() {
        return None;
    }
    let short: String = t.chars().take(most).collect();
    Some(if short.len() < t.len() {
        format!("\"{short}...\"")
    } else {
        format!("\"{short}\"")
    })
}

/// A plain sentence on what a call would do, for the card or the chat question.
pub fn summary(payload: &Value) -> String {
    let parts: Vec<String> = steps_of(payload)
        .iter()
        .filter(|s| {
            !s.get("action")
                .and_then(Value::as_str)
                .is_some_and(|a| ACK_EXEMPT_ACTIONS.contains(&a))
        })
        .map(|s| {
            let action = s.get("action").and_then(Value::as_str).unwrap_or("act");
            let text = quoted(s.get("text"), 40);
            match (action, text) {
                ("type", Some(t)) => format!("type {t}"),
                ("key" | "shortcut", Some(t)) => format!("press {}", t.trim_matches('"')),
                ("open_app", Some(t)) => format!("open {}", t.trim_matches('"')),
                ("goto", Some(t)) => format!("go to {}", t.trim_matches('"')),
                ("fill", _) => "fill in a form".to_string(),
                (a, Some(t)) if a.contains("click") => format!("click {t}"),
                (a, _) if a.contains("click") => "click on the screen".to_string(),
                ("scroll", _) => "scroll".to_string(),
                ("loop" | "if", _) => "run a short rule that clicks by itself".to_string(),
                (a, Some(t)) => format!("{} {t}", a.replace('_', " ")),
                (a, None) => a.replace('_', " "),
            }
        })
        .collect();
    let n = parts.len();
    let mut shown: Vec<String> = parts.into_iter().take(4).collect();
    if n > 4 {
        shown.push(format!("{} more steps", n - 4));
    }
    match shown.len() {
        0 => "act on the screen".into(),
        1 => shown.remove(0),
        _ => {
            let last = shown.pop().unwrap_or_default();
            format!("{}, then {last}", shown.join(", "))
        }
    }
}

/// Take the model's `confirmed` flag off a call; true when it was there and true.
pub fn take_confirmed(args: &mut Map<String, Value>) -> bool {
    args.remove(CONFIRMED_KEY)
        .is_some_and(|v| v.as_bool() == Some(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hekaton_core::env::MapEnv;
    use hekaton_core::paths::Paths;

    fn cfg(json: &str) -> (std::path::PathBuf, Config) {
        let dir = std::env::temp_dir().join(format!(
            "hekaton-first-run-{}-{}",
            std::process::id(),
            hekaton_core::token::generate_token().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::in_dir(&dir);
        std::fs::write(paths.config(), json).unwrap();
        (dir, Config::new(paths, MapEnv::new()))
    }

    #[test]
    fn the_form_parses_as_an_mcp_form() {
        assert!(form_params().is_some(), "rmcp accepts the four fields");
    }

    #[test]
    fn asked_once_and_a_cancel_records_a_skip_that_changes_nothing() {
        let (dir, c) = cfg("{}");
        let f = FirstRun::new(c);
        assert!(f.take_turn());
        assert!(!f.take_turn(), "once per process");
        let said = f.form_answered(&ElicitationAction::Cancel, None);
        assert!(said.contains("skipped"), "{said}");
        let file = f.config().read_file();
        assert_eq!(file.len(), 1);
        assert!(!setup::needed(f.config()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_accepted_form_turns_on_ask_each_at_once() {
        let (dir, c) = cfg("{}");
        let f = FirstRun::new(c);
        assert!(!f.confirm_each());
        let said = f.form_answered(
            &ElicitationAction::Accept,
            Some(&json!({"work": setup::WORK_CHOICES[1]})),
        );
        assert!(said.contains("asks before each step"), "{said}");
        assert!(
            f.confirm_each(),
            "this server reads the new answer without a restart"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_setup_step_is_kept_once_and_cannot_redo_the_owners_setup() {
        let (dir, c) = cfg("{}");
        let f = FirstRun::new(c);
        let step = |v: Value| f.setup_step(v.as_object().unwrap());
        let r = step(json!({"action": "setup", "work": "own"}));
        assert!(
            r.is_error,
            "no chat note yet: the person has not seen the questions"
        );
        f.sent_chat_note();
        let r = step(json!({"action": "setup", "work": "own", "prefer": "cost", "voice": true}));
        assert!(!r.is_error);
        assert!(r.text_contains("works on its own") && r.text_contains("microphone"));
        let r = step(json!({"action": "setup", "work": "each"}));
        assert!(r.text_contains("already set up"));
        assert!(!f.confirm_each());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn reads_do_not_count_as_acting_and_the_summary_is_plain() {
        assert!(!acts(&json!({"action": "screenshot"})));
        assert!(!acts(
            &json!({"actions": [{"action": "read"}, {"action": "find_text", "text": "x"}]})
        ));
        assert!(acts(
            &json!({"actions": [{"action": "screenshot"}, {"action": "click_text", "text": "Send"}]})
        ));
        assert_eq!(
            summary(
                &json!({"actions": [{"action": "click_text", "text": "Send"}, {"action": "type", "text": "hello"}, {"action": "key", "text": "ctrl+s"}]})
            ),
            "click \"Send\", type \"hello\", then press ctrl+s"
        );
        assert_eq!(
            summary(&json!({"action": "open_app", "text": "Notepad"})),
            "open Notepad"
        );
        let mut a = json!({"action": "left_click", "confirmed": true})
            .as_object()
            .unwrap()
            .clone();
        assert!(take_confirmed(&mut a) && !a.contains_key("confirmed"));
    }
}
