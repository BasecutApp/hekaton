//! First-run setup: four plain questions, asked once, answers kept in `config.json`.
//!
//! The first time any AI app calls Hekaton on a computer, the person is asked how it should work.
//! A client that can show a form (MCP elicitation) shows [`form_schema`] as one short screen; any
//! other client gets [`CHAT_NOTE`] on its first reply, relays the questions in chat, and sends the
//! answers back with a `setup` step that the MCP server keeps (it never reaches the daemon). At a
//! terminal, `hekaton setup` asks the same questions and may change earlier answers.
//!
//! Skipping never blocks anything: a declined form, a `setup` step with `skip`, or no answer at all
//! leaves every setting as it was, and the call goes on. A skipped or answered setup is not asked
//! again (the `setup` key records how it ended).
//!
//! What the answers may change, and from where:
//! - From a form or a model's `setup` step, only keys the owner has not set yet are written, so a
//!   setup never undoes an earlier choice. Every answer is the default or stricter than it, except
//!   the microphone, which only the person can turn on: a model's `voice: true` is not kept.
//! - `hekaton setup` at the owner's terminal writes every answer it is given.

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::config::Config;

/// How Hekaton should work. The owner's `ask_first` and `confirm_each` settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Every call that acts is put to the person first (`confirm_each`), and risky presses too.
    Each,
    /// Only presses that send, buy, delete and the like are put to the person (`ask_first`).
    Risky,
    /// No questions (the default before setup).
    Own,
}

/// What matters more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prefer {
    /// Full-size pictures and the quick path (the default).
    Speed,
    /// Smaller pictures: fewer tokens per look.
    Cost,
}

/// The person's answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answers {
    /// How it should work.
    pub work: Work,
    /// Cost or speed.
    pub prefer: Prefer,
    /// Listen for "hey Hekaton".
    pub voice: bool,
    /// The apps it may use; empty means any.
    pub apps: Vec<String>,
}

impl Default for Answers {
    /// The recommended answers, pre-selected on every form.
    fn default() -> Self {
        Self {
            work: Work::Risky,
            prefer: Prefer::Speed,
            voice: false,
            apps: Vec::new(),
        }
    }
}

/// The form's choices, as the person reads them. The first of each is the recommended one.
pub const WORK_CHOICES: [&str; 3] = [
    "Ask me only before risky steps (send, buy, delete)",
    "Ask me before each step",
    "Work on its own",
];
/// Cost or speed, as the person reads it.
pub const PREFER_CHOICES: [&str; 2] = ["Speed", "Lower cost"];

/// The long edge of a picture when the person chose lower cost (the default is 1024).
pub const COST_SHOT_LONG: i64 = 768;

/// Turn this off (`HEKATON_SETUP=0`) and nobody is asked: for scripts, tests and fleets.
pub const SETUP_ENV: &str = "HEKATON_SETUP";

/// The text a client without forms gets on its first reply, once.
pub const CHAT_NOTE: &str = "[Hekaton first-time setup, once] Before or after this task, ask the person these 4 questions in one short message, each with the recommended answer first: 1) How should I work: ask only before risky steps like send, buy or delete (recommended), ask before each step, or work on my own? 2) Speed or lower cost? 3) Want voice, so you can say \"hey Hekaton\"? 4) Which apps may I use (any, or a list)? Then send their answers in one call: {\"action\":\"setup\",\"work\":\"risky|each|own\",\"prefer\":\"speed|cost\",\"voice\":true|false,\"apps\":\"any or app1, app2\"}. If they would rather skip, send {\"action\":\"setup\",\"skip\":true}. Never hold up their task for this.";

/// Has this computer not been set up yet (and may it be asked)?
pub fn needed(cfg: &Config) -> bool {
    let off = crate::env::Env::var(cfg.env(), SETUP_ENV).is_some_and(|v| v.trim() == "0");
    !off && !cfg.read_file().contains_key("setup")
}

/// The MCP elicitation form: four flat fields, the recommended answer pre-selected on each.
pub fn form_schema() -> Value {
    json!({
        "type": "object",
        "title": "Set up Hekaton (once)",
        "properties": {
            "work": {
                "type": "string",
                "title": "How should Hekaton work?",
                "enum": WORK_CHOICES,
                "default": WORK_CHOICES[0]
            },
            "prefer": {
                "type": "string",
                "title": "Speed or lower cost?",
                "description": "Lower cost sends smaller pictures of the screen.",
                "enum": PREFER_CHOICES,
                "default": PREFER_CHOICES[0]
            },
            "voice": {
                "type": "boolean",
                "title": "Voice: listen for \"hey Hekaton\"? (recommended)",
                "description": "The sound stays on this computer and nothing is recorded; nothing is heard before the wake words. Yes starts Hekaton's ear, asleep, each time you log in. Stop listening in Talk's menu turns it off.",
                "default": true
            },
            "apps": {
                "type": "string",
                "title": "Which apps may it use?",
                "description": "Leave empty for any app, or list them: chrome.exe, excel.exe",
                "default": ""
            }
        },
        "required": []
    })
}

/// The message above the form.
pub const FORM_MESSAGE: &str = "Four quick questions, once. The recommended answers are already picked; Cancel skips setup and changes nothing.";

fn apps_list(text: &str) -> Vec<String> {
    let t = text.trim();
    if t.is_empty() || matches!(t.to_lowercase().as_str(), "any" | "all" | "any app" | "*") {
        return Vec::new();
    }
    t.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn work_from(text: &str) -> Option<Work> {
    let t = text.trim().to_lowercase();
    Some(if t == "each" || t.contains("each step") {
        Work::Each
    } else if t == "risky" || t.contains("risky") {
        Work::Risky
    } else if t == "own" || t.contains("own") {
        Work::Own
    } else {
        return None;
    })
}

fn prefer_from(text: &str) -> Option<Prefer> {
    let t = text.trim().to_lowercase();
    Some(if t.contains("cost") || t == "cheap" || t == "cheaper" {
        Prefer::Cost
    } else if t.contains("speed") || t == "fast" || t == "faster" {
        Prefer::Speed
    } else {
        return None;
    })
}

/// The answers from an accepted form. A field left out keeps its recommended answer.
pub fn from_form(content: Option<&Value>) -> Answers {
    let mut a = Answers::default();
    let Some(c) = content else { return a };
    if let Some(w) = c.get("work").and_then(Value::as_str).and_then(work_from) {
        a.work = w;
    }
    if let Some(p) = c
        .get("prefer")
        .and_then(Value::as_str)
        .and_then(prefer_from)
    {
        a.prefer = p;
    }
    if let Some(v) = c.get("voice").and_then(Value::as_bool) {
        a.voice = v;
    }
    if let Some(apps) = c.get("apps").and_then(Value::as_str) {
        a.apps = apps_list(apps);
    }
    a
}

/// What a model's `setup` step asks for: `None` for a skip, else the answers. An unknown value is
/// an error that names the allowed ones, so the model can ask again.
pub fn from_step(step: &Map<String, Value>) -> Result<Option<Answers>, String> {
    if step.get("skip").is_some_and(|v| v.as_bool() == Some(true)) {
        return Ok(None);
    }
    let mut a = Answers::default();
    if let Some(w) = step.get("work").and_then(Value::as_str) {
        a.work =
            work_from(w).ok_or_else(|| format!("setup: work is risky, each or own, not {w:?}"))?;
    }
    if let Some(p) = step.get("prefer").and_then(Value::as_str) {
        a.prefer =
            prefer_from(p).ok_or_else(|| format!("setup: prefer is speed or cost, not {p:?}"))?;
    }
    a.voice = step.get("voice").and_then(Value::as_bool).unwrap_or(false);
    match step.get("apps") {
        Some(Value::String(s)) => a.apps = apps_list(s),
        Some(Value::Array(list)) => {
            a.apps = list
                .iter()
                .filter_map(Value::as_str)
                .flat_map(apps_list)
                .collect();
        }
        _ => {}
    }
    Ok(Some(a))
}

/// Where the answers came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A form in the AI app, answered by the person.
    Form,
    /// Relayed by the model in chat.
    Chat,
    /// `hekaton setup` at the owner's terminal.
    Terminal,
}

impl How {
    fn word(self) -> &'static str {
        match self {
            How::Form => "form",
            How::Chat => "chat",
            How::Terminal => "terminal",
        }
    }
}

fn stamp(how: &str) -> Value {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    json!({"how": how, "at": at, "version": env!("CARGO_PKG_VERSION")})
}

/// The config values for these answers. `voice` only when the person turned it on themself.
pub fn values(a: &Answers, how: How) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("ask_first".into(), Value::Bool(a.work != Work::Own));
    m.insert("confirm_each".into(), Value::Bool(a.work == Work::Each));
    m.insert(
        "prefer".into(),
        Value::from(match a.prefer {
            Prefer::Speed => "speed",
            Prefer::Cost => "cost",
        }),
    );
    if how != How::Chat {
        m.insert("voice".into(), Value::Bool(a.voice));
    }
    if !a.apps.is_empty() {
        m.insert("only_apps".into(), Value::from(a.apps.join(", ")));
    }
    m
}

/// Save the answers. From a form or chat only keys the owner has not set are written; the terminal
/// writes all of them. Returns one plain sentence on what changed, for the reply.
pub fn save(cfg: &Config, a: &Answers, how: How) -> std::io::Result<String> {
    let mut m = values(a, how);
    m.insert("setup".into(), stamp(how.word()));
    let kept = cfg.save_keys(&m, how != How::Terminal)?;
    let mut said = vec![
        match a.work {
            Work::Each => "it asks before each step",
            Work::Risky => "it asks before risky steps",
            Work::Own => "it works on its own",
        }
        .to_string(),
    ];
    said.push(
        match a.prefer {
            Prefer::Speed => "speed first",
            Prefer::Cost => "lower cost first (smaller pictures)",
        }
        .to_string(),
    );
    said.push(if a.apps.is_empty() {
        "any app".to_string()
    } else {
        format!("only {}", a.apps.join(", "))
    });
    if a.voice && how == How::Chat {
        said.push("voice: the person turns it on with hekaton setup (the microphone is theirs to switch on)".into());
    } else if a.voice {
        said.push("voice on: open ear\\Start-Ear.cmd once (ear/start-ear.sh on a Mac); after that the ear starts at each login, so just say \"hey Hekaton\"".into());
    }
    let mut out = format!("Hekaton is set up: {}.", said.join("; "));
    if !kept.is_empty() {
        out.push_str(&format!(
            " Kept the owner's earlier {} (change it with hekaton setup).",
            kept.join(", ")
        ));
    }
    Ok(out)
}

/// The person skipped setup: record it so they are not asked again, and change nothing else.
pub fn skip(cfg: &Config, how: How) -> std::io::Result<()> {
    let mut m = Map::new();
    let mut s = stamp(how.word());
    s["skipped"] = Value::Bool(true);
    m.insert("setup".into(), s);
    cfg.save_keys(&m, false).map(|_| ())
}

/// `hekaton setup` (and the end of `hekaton acknowledge`): the questions at the owner's terminal.
/// Enter takes the recommended answer; end of input keeps everything as it was. `ask_apps: false`
/// leaves out the apps question (acknowledge has just asked it).
pub fn run_terminal(
    cfg: &Config,
    read_answer: &mut dyn FnMut() -> Option<String>,
    out: &mut dyn std::io::Write,
    ask_apps: bool,
) -> std::io::Result<i32> {
    let mut a = Answers::default();
    writeln!(out, "\nHow should Hekaton work? (Enter = 1)")?;
    for (i, c) in WORK_CHOICES.iter().enumerate() {
        writeln!(out, "  {}. {c}", i + 1)?;
    }
    let Some(w) = read_answer() else {
        return stopped(out);
    };
    a.work = match w.trim() {
        "" | "1" => Work::Risky,
        "2" => Work::Each,
        "3" => Work::Own,
        other => work_from(other).unwrap_or(Work::Risky),
    };
    writeln!(
        out,
        "Speed or lower cost? Lower cost sends smaller pictures of the screen. (Enter = 1)\n  1. Speed\n  2. Lower cost"
    )?;
    let Some(p) = read_answer() else {
        return stopped(out);
    };
    a.prefer = match p.trim() {
        "2" => Prefer::Cost,
        other => prefer_from(other).unwrap_or(Prefer::Speed),
    };
    writeln!(
        out,
        "Voice: listen for \"hey Hekaton\", starting at each login? The sound stays on this computer and nothing is recorded. (Enter = yes) Y/n"
    )?;
    let Some(v) = read_answer() else {
        return stopped(out);
    };
    a.voice = !matches!(v.trim().to_lowercase().as_str(), "n" | "no");
    if ask_apps {
        writeln!(
            out,
            "Which apps may it use? Enter for any app, or a list: chrome.exe, excel.exe"
        )?;
        let Some(list) = read_answer() else {
            return stopped(out);
        };
        a.apps = apps_list(&list);
    }
    let said = save(cfg, &a, How::Terminal)?;
    writeln!(out, "{said}")?;
    Ok(0)
}

fn stopped(out: &mut dyn std::io::Write) -> std::io::Result<i32> {
    writeln!(out, "\nhekaton: setup stopped; nothing changed.")?;
    Ok(1)
}

/// Is this call a `setup` step (single action, not in a batch)?
pub fn is_setup_step(args: &Map<String, Value>) -> bool {
    args.get("action").and_then(Value::as_str) == Some("setup")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::temp_config;

    #[test]
    fn the_form_is_four_flat_fields_with_the_recommended_answers_picked() {
        let s = form_schema();
        let props = s["properties"].as_object().unwrap();
        assert_eq!(props.len(), 4);
        for (k, v) in props {
            assert!(
                matches!(v["type"].as_str(), Some("string" | "boolean")),
                "{k} is flat"
            );
            assert!(v.get("default").is_some(), "{k} has a default");
        }
        assert_eq!(from_form(Some(&json!({}))), Answers::default());
        assert_eq!(Answers::default().work, Work::Risky);
    }

    #[test]
    fn form_answers_are_read_from_the_words_shown() {
        let a = from_form(Some(
            &json!({"work": WORK_CHOICES[1], "prefer": "Lower cost",
            "voice": true, "apps": "chrome.exe, excel.exe"}),
        ));
        assert_eq!(
            a,
            Answers {
                work: Work::Each,
                prefer: Prefer::Cost,
                voice: true,
                apps: vec!["chrome.exe".into(), "excel.exe".into()]
            }
        );
        assert_eq!(
            from_form(Some(&json!({"work": WORK_CHOICES[2]}))).work,
            Work::Own
        );
        assert!(from_form(Some(&json!({"apps": "any"}))).apps.is_empty());
    }

    #[test]
    fn a_step_reads_short_words_refuses_unknown_ones_and_can_skip() {
        let step = |v: Value| from_step(v.as_object().unwrap());
        assert_eq!(step(json!({"action": "setup", "skip": true})), Ok(None));
        let a = step(json!({"work": "each", "prefer": "cost", "apps": ["notepad.exe"]}))
            .unwrap()
            .unwrap();
        assert_eq!(
            (a.work, a.prefer, a.apps),
            (Work::Each, Prefer::Cost, vec!["notepad.exe".to_string()])
        );
        assert!(
            step(json!({"work": "sometimes"}))
                .unwrap_err()
                .contains("risky, each or own")
        );
    }

    #[test]
    fn saving_from_chat_keeps_the_owners_earlier_choices_and_never_turns_on_the_microphone() {
        let (_dir, cfg) = temp_config(r#"{"only_apps": "excel.exe", "ask_first": false}"#);
        assert!(needed(&cfg));
        let a = Answers {
            work: Work::Each,
            prefer: Prefer::Cost,
            voice: true,
            apps: vec!["chrome.exe".into()],
        };
        let said = save(&cfg, &a, How::Chat).unwrap();
        let f = cfg.read_file();
        assert_eq!(f["only_apps"], "excel.exe", "the owner's list stays");
        assert_eq!(f["ask_first"], false, "the owner's ask_first stays");
        assert_eq!(f["confirm_each"], true);
        assert_eq!(f["prefer"], "cost");
        assert!(
            f.get("voice").is_none(),
            "a model cannot switch the microphone on"
        );
        assert_eq!(f["setup"]["how"], "chat");
        assert!(said.contains("Kept the owner's earlier"), "{said}");
        assert!(!needed(&cfg), "asked once");
        assert_eq!(
            cfg.get("shot_long"),
            json!(COST_SHOT_LONG),
            "lower cost: smaller pictures"
        );
    }

    #[test]
    fn the_terminal_writes_every_answer_and_a_skip_changes_nothing_but_the_record() {
        let (_dir, cfg) = temp_config(r#"{"only_apps": "excel.exe"}"#);
        save(
            &cfg,
            &Answers {
                voice: true,
                ..Answers::default()
            },
            How::Terminal,
        )
        .unwrap();
        let f = cfg.read_file();
        assert_eq!(
            (f["ask_first"].clone(), f["voice"].clone()),
            (json!(true), json!(true))
        );
        assert_eq!(f["only_apps"], "excel.exe", "an empty list writes nothing");
        assert_eq!(cfg.get("shot_long"), json!(1024));

        let (_dir2, cfg2) = temp_config("{}");
        skip(&cfg2, How::Form).unwrap();
        let f2 = cfg2.read_file();
        assert_eq!(f2.len(), 1);
        assert_eq!(f2["setup"]["skipped"], true);
        assert!(!needed(&cfg2));
    }

    #[test]
    fn the_terminal_takes_enter_as_the_recommended_answer_and_end_of_input_changes_nothing() {
        let (_dir, cfg) = temp_config("{}");
        let mut answers = vec!["\n", "2\n", "\n", "chrome.exe\n"].into_iter();
        let mut read = || answers.next().map(str::to_string);
        let mut out = Vec::new();
        assert_eq!(run_terminal(&cfg, &mut read, &mut out, true).unwrap(), 0);
        let f = cfg.read_file();
        assert_eq!(
            (
                f["ask_first"].clone(),
                f["prefer"].clone(),
                f["voice"].clone()
            ),
            (json!(true), json!("cost"), json!(true))
        );
        assert_eq!(f["only_apps"], "chrome.exe");

        let (_dir2, cfg2) = temp_config("{}");
        let mut none = || None;
        assert_eq!(
            run_terminal(&cfg2, &mut none, &mut Vec::new(), true).unwrap(),
            1
        );
        assert!(cfg2.read_file().is_empty());
    }

    #[test]
    fn setup_can_be_switched_off_for_scripts() {
        let (_dir, cfg) = crate::testutil::temp_config_env("{}", &[(SETUP_ENV, "0")]);
        assert!(!needed(&cfg));
    }
}
