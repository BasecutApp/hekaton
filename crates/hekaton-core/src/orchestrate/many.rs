//! One call, many actions, and everything around it. Port of `computer.run_many` (the batch loop, the
//! per-call options, the trailing settle and picture) and the computer branch of
//! `daemon._execute_tool` (pause, acknowledgement, rate cap, audit entry, failure fields).
//!
//! `{"actions": [{...}, {...}]}` or a single action. A batch stops at the first error and says which
//! step failed. It returns every zoom or screenshot taken inside the batch, plus ONE screenshot at the
//! end after the screen settles, so "hover spot A, zoom, hover spot B, zoom" compares two spots in one
//! model turn.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{Map, Value, json};

use super::args::{Args, flag};
use super::error::{StepError, StepResult};
use super::guard::normalize_only_app;
use super::{CallOpts, Computer, Ctx};
use crate::actions::{POINTER_ACTIONS, is_action, is_excel_read, is_passive};
use crate::approval::{self, CallApproval, Entry, Kind, Mode, Need, Offer, Pending};
use crate::audit::log_action;
use crate::backend::Rect;
use crate::caller::Caller;
use crate::config::{Config, truthy};
use crate::destructive::Policy;
use crate::keys::{is_opener, normalize_key_text};
use crate::scale::{CallScale, Coords, pick_display};
use crate::textutil::py_str;

/// Maximum actions after expanding every recipe. Checked before any input.
pub const ACTION_LIMIT: usize = 50;
/// Maximum pictures retained by one call, including its trailing screenshot.
pub const IMAGE_LIMIT: usize = 8;

/// A failure recorded as data, never inferred from arbitrary application text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepFailure {
    /// One-based action index after recipe expansion.
    pub step: u32,
    /// Typed cause.
    pub error: StepError,
}

/// What a call returns: the text, every picture taken, and their MIME type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManyResult {
    /// One line per step, then the settle line.
    pub text: String,
    /// Base64 pictures, in the order `[image N]` numbers them.
    pub images: Vec<String>,
    /// `image/jpeg` or `image/png`.
    pub mime: &'static str,
    /// First stopping error, if any.
    pub failure: Option<StepFailure>,
    /// Successfully completed actions, excluding skipped or failed steps.
    pub completed_steps: u32,
    /// Input counter changed during the call.
    pub input_sent: bool,
    /// Total time, including waits, on the tool's monotonic clock.
    pub elapsed_ms: u64,
    /// A step returned cells of the owner's spreadsheet, so the audit log must not keep the text.
    pub private_output: bool,
    /// A step stopped for a refusal the person could approve, and the call can ask (see
    /// [`crate::approval`]).
    pub approval: Option<Pending>,
    /// Which part of the screen the model's coordinates mean, and at what scale (see [`Ctx::frame`]).
    pub frame: Value,
}

/// What the daemon sends back for a `computer` call (Python `_execute_tool`'s dict).
#[derive(Debug, Clone, PartialEq)]
pub struct ToolOutcome {
    /// The call ran (a failed step inside a batch is still `ok`; see `failed_step`).
    pub ok: bool,
    /// The result text (`ok` only).
    pub result: Option<String>,
    /// Why the call was refused or failed (not `ok`), or the first line of a failed step's error.
    pub error: Option<String>,
    /// Pictures, base64.
    pub images: Vec<String>,
    /// Their MIME type.
    pub mime: &'static str,
    /// The 1-based step that failed, when the text names one.
    pub failed_step: Option<u32>,
    /// Optional session identifier, never an authorization grant.
    pub session_id: Option<String>,
    /// Fresh observation identifier for this session.
    pub snapshot_id: Option<String>,
    /// Additional counters only when requested with profile=true.
    pub metrics: Option<Value>,
    /// The failed step could go ahead if the person agrees on a card: a single-use token and the
    /// card sentence. Only for a call marked `approvable: "card"`.
    pub offer: Option<Offer>,
    /// Where the pixels of the last picture are on the screen: `left`, `top`, `width`, `height` and
    /// `scale`. A program between the model and Hekaton needs it to point at what the model means.
    pub frame: Option<Value>,
}

impl ToolOutcome {
    /// The JSON the HTTP daemon returns: `{"ok", "result", "content": [...], "failed_step", "error"}`
    /// or `{"ok": false, "error"}`.
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("ok".into(), Value::from(self.ok));
        if let Some(text) = &self.result {
            out.insert("result".into(), Value::from(text.clone()));
            let mut content = vec![json!({"type": "text", "text": text})];
            for im in &self.images {
                content.push(json!({"type": "image", "data": im, "mimeType": self.mime}));
            }
            out.insert("content".into(), Value::Array(content));
            if let Some(n) = self.failed_step {
                out.insert("failed_step".into(), Value::from(n));
            }
        }
        if let Some(e) = &self.error {
            out.insert("error".into(), Value::from(e.clone()));
        }
        if let Some(id) = &self.session_id {
            out.insert("session_id".into(), json!(id));
        }
        if let Some(id) = &self.snapshot_id {
            out.insert("snapshot_id".into(), json!(id));
        }
        if let Some(metrics) = &self.metrics {
            out.insert("metrics".into(), metrics.clone());
        }
        if let Some(offer) = &self.offer {
            out.insert("approval".into(), offer.to_json());
        }
        if let Some(frame) = &self.frame {
            out.insert("frame".into(), frame.clone());
        }
        Value::Object(out)
    }
}

#[cfg(test)]
static STEP_FAILED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"step (\d+) \([^)]*\) failed: (.+)").expect("STEP_FAILED")
});

/// `{"failed_step": n, "error": "..."}` if `text` names a failed step (Python
/// `_batch_failure_fields`). A script can read it without string-matching the result.
#[cfg(test)]
pub fn batch_failure_fields(text: &str) -> Option<(u32, String)> {
    let m = STEP_FAILED.captures(text)?;
    let n = m[1].parse().ok()?;
    let first = m[2].lines().next().unwrap_or("").to_string();
    Some((n, first))
}

impl CallOpts {
    /// The configured defaults with this call's own arguments layered on top. Every call starts from
    /// the defaults: present (even a falsy value like `"only_apps": []`) is that call's exact choice
    /// and absent is always the default, never a leftover from someone else's earlier call
    /// (D1.1, 2026-09-21: a caller that asked for norm1000 coordinates, a smaller screenshot or a
    /// second monitor leaked that choice into a later call from a different caller).
    pub(crate) fn from_args(c: &Computer, args: &Args, policy: Policy) -> StepResult<Self> {
        let budget_ms = match args.get("budget_ms") {
            // 2026-10-30: a lone `wait` that names a duration gets the time to wait it (a 60 s wait
            // under the 60 s default budget could never finish).
            None => {
                // every wait, loop and chase in the call gets its own time, and room for the steps
                // around it; a wait alone needs less room
                let asked = super::reflex::asked_seconds(args);
                let alone = args.get("action").and_then(Value::as_str) == Some("wait");
                let need = asked + if alone { 5.0 } else { 10.0 };
                ((need * 1000.0) as u64).clamp(60_000, 120_000)
            }
            Some(v) => v
                .as_u64()
                .filter(|n| (1..=120_000).contains(n))
                .ok_or_else(|| StepError::value("budget_ms must be an integer from 1 to 120000"))?,
        };
        let budget = crate::request::remaining().map_or(Duration::from_millis(budget_ms), |left| {
            left.min(Duration::from_millis(budget_ms))
        });
        let scale = CallScale::from_args(&c.cfg, &Value::Object(args.clone()))?;
        let display: Option<Rect> = match scale.display_index {
            Some(n) => {
                let mut mons = c.backend.displays()?;
                crate::scale::sort_displays(&mut mons);
                Some(pick_display(&mons, n)?)
            }
            None => None,
        };
        let asked: Option<Vec<String>> = match args.get("only_apps") {
            None => None,
            Some(Value::Array(list)) => Some(list.iter().map(py_str).collect()),
            Some(Value::String(s)) if !s.is_empty() => Some(vec![s.clone()]),
            Some(_) => Some(Vec::new()),
        };
        // round 1k: the owner's list (this daemon's HEKATON_ONLY_APPS or config.json) is a ceiling
        // here too, for callers that reach the daemon without the shim or hk
        let only_apps: BTreeSet<String> =
            crate::config::cap_only_apps(&c.cfg.only_apps_default(), asked)
                .map_err(StepError::permission)?
                .iter()
                .map(|a| normalize_only_app(a))
                .collect();
        Ok(Self {
            cancel_generation: c.pause.generation(),
            saved_paths: Default::default(),
            private_output: Default::default(),
            input_follows: Default::default(),
            types_next: Default::default(),
            acted: Default::default(),
            front_at_start: Default::default(),
            no_page_seen: Default::default(),
            uia_only: Default::default(),
            copied_text: Default::default(),
            text_before: Default::default(),
            from_page: Default::default(),
            deadline: Some(c.clock.now().saturating_add(budget)),
            max_chars: args
                .get("max_chars")
                .and_then(Value::as_u64)
                .map(|n| n.clamp(128, 64_000) as usize),
            read_only: args.get("read_only").is_some_and(truthy) || truthy(&c.cfg.get("read_only")),
            helper_images: args.get("max_images").is_none_or(|v| v.as_u64() != Some(0))
                && !args.get("compact").is_some_and(truthy),
            coords: scale.coords,
            long_edge: scale.long_edge,
            shot_long_set: args.get("shot_long").is_some_and(truthy),
            display,
            only_apps,
            ask_first: args.get("ask_first").is_some_and(truthy) || truthy(&c.cfg.get("ask_first")),
            snap_call: args.get("snap").is_some_and(truthy),
            no_picture_view: resolve_view(args, args.get("compact").is_some_and(truthy), &c.cfg)
                .is_ok_and(|v| v == View::Text),
            policy,
            scope: super::scope::ScopeCell::default(),
            approval: crate::approval::CallApproval::default(),
        })
    }

    /// The configured defaults and nothing else (a read outside a `computer` call).
    pub(crate) fn defaults(cfg: &Config, policy: Policy) -> Self {
        let long = cfg
            .shot_long()
            .clamp(crate::scale::SHOT_LONG_MIN, crate::scale::SHOT_LONG_MAX);
        Self {
            cancel_generation: 0,
            saved_paths: Default::default(),
            private_output: Default::default(),
            input_follows: Default::default(),
            types_next: Default::default(),
            acted: Default::default(),
            front_at_start: Default::default(),
            no_page_seen: Default::default(),
            uia_only: Default::default(),
            copied_text: Default::default(),
            text_before: Default::default(),
            from_page: Default::default(),
            deadline: None,
            max_chars: None,
            read_only: false,
            helper_images: true,
            coords: Coords::from_name(&cfg.coords()),
            long_edge: long as u32,
            shot_long_set: false,
            display: None,
            only_apps: BTreeSet::new(),
            ask_first: truthy(&cfg.get("ask_first")),
            snap_call: false,
            no_picture_view: false,
            policy,
            scope: super::scope::ScopeCell::default(),
            approval: crate::approval::CallApproval::default(),
        }
    }
}

/// `on_fail: "skip"`: carry on after this step fails instead of stopping the batch.
pub(super) fn on_fail_skips(step: &Args) -> bool {
    match step.get("on_fail") {
        Some(v) if truthy(v) => py_str(v).to_lowercase() == "skip",
        _ => false,
    }
}

/// F2: in File Explorer it opens a rename box.
fn is_rename_key(step: &Args) -> bool {
    step.get("action").and_then(Value::as_str) == Some("key")
        && normalize_key_text(&super::args::text(step, "text")) == "f2"
}

/// A click of any kind, the steps that land behind a dialog nobody saw open.
pub(super) fn is_click(action: Option<&Value>) -> bool {
    action.and_then(Value::as_str).is_some_and(|a| {
        POINTER_ACTIONS.contains(&a) && !matches!(a, "mouse_move" | "scroll" | "left_mouse_up")
    })
}

/// Actions whose reply quotes what the screen shows (page text, element names, window titles, the
/// clipboard, file names).
const SCREEN_TEXT_ACTIONS: &[&str] = &[
    "read",
    "read_text",
    "read_field",
    "find_text",
    "zoom",
    "list_windows",
    "wait_for_text",
    "clipboard_get",
    "list_files",
    "folder",
    "right_click",
    "recipe",
    "loop",
    "if",
    // its reply ends with the page's last answer to a press
    "chase",
];

/// Does the reply to `args` carry text taken from the screen? A call that runs one of
/// [`SCREEN_TEXT_ACTIONS`], an excel read, or an acting call whose reply lists `changed:` lines.
pub(crate) fn quotes_screen(args: &Value, text: &str) -> bool {
    if text.is_empty() || text == "unchanged" {
        return false;
    }
    let steps: Vec<&Value> = match args.get("actions").and_then(Value::as_array) {
        Some(list) => list.iter().collect(),
        None => vec![args],
    };
    let reads = steps.iter().any(|s| {
        let a = s.get("action").and_then(Value::as_str).unwrap_or("");
        SCREEN_TEXT_ACTIONS.contains(&a)
            || (a == "excel" && s.get("op").and_then(Value::as_str) == Some("read"))
    });
    reads
        || text.contains("new text: ")
        || text.contains(ANOTHER_IN_FRONT)
        || text.contains("dialog")
        || text.contains(PAGE_LISTING_HEAD)
}

/// Why `read_only` refuses a step: the one thing that makes it more than a passive look. 2026-12-06
/// (defect 6): a plain screenshot, zoom or read is allowed; one that would raise, restore or focus a
/// window, or write a file, is not, and the reason now says which.
pub(crate) fn read_only_reason(action: &str, step: &Value) -> String {
    let on = |k: &str| step.get(k).is_some_and(truthy);
    if on("wake") {
        "read_only refuses wake=true: waking a window raises it. Ask again without wake (a plain read, screenshot or zoom changes no focus)"
            .to_string()
    } else if on("save_to") {
        "read_only refuses save_to: it writes a file. A plain screenshot is allowed".to_string()
    } else {
        format!(
            "read_only refuses {action}: it acts on the desktop. Looking (screenshot, zoom, read, find_text, list_windows) is allowed"
        )
    }
}

pub(super) fn step_action_text(step: &Args) -> String {
    match step.get("action") {
        None => "None".to_string(),
        Some(v) => py_str(v),
    }
}

fn steps_observe(args: &Value) -> bool {
    let observes = |v: &Value| {
        matches!(
            v.get("action").and_then(Value::as_str),
            Some("read" | "read_field" | "read_text" | "find_text" | "screenshot" | "zoom")
        )
    };
    match args.get("actions").and_then(Value::as_array) {
        Some(steps) => steps.iter().any(observes),
        None => observes(args),
    }
}

/// `excel` with `op: read` in this step: a look at a workbook, not a change.
fn is_excel_read_step(step: &Value, action: &str) -> bool {
    is_excel_read(
        action,
        step.get("op").and_then(Value::as_str).unwrap_or_default(),
    )
}

fn only_observes(args: &Value) -> bool {
    if args.get("scope").is_some_and(truthy) {
        return false;
    }
    let passive = |v: &Value| {
        v.get("action")
            .and_then(Value::as_str)
            .is_some_and(|a| (is_passive(a) && a != "clipboard_set") || is_excel_read_step(v, a))
            && !v.get("wake").is_some_and(truthy)
            && !v.get("save_to").is_some_and(truthy)
    };
    match args.get("actions").and_then(Value::as_array) {
        Some(steps) => !steps.is_empty() && steps.iter().all(passive),
        None => passive(args),
    }
}

impl Ctx<'_> {
    /// After F2: wait for the rename box's caret. 2026-09-21: twice, right after Explorer opened, F2's
    /// box came late, the typed name was lost and Return kept the old name.
    ///
    /// F2 means "rename" only in File Explorer's file list. Elsewhere (Excel edits a cell in place with
    /// no separate caret-bearing box, a game's own F2 hotkey) no caret ever appears and this aborted
    /// every batch that used F2 for anything else. Only abort when File Explorer is actually in front;
    /// elsewhere just give the app a moment and move on. Python `_wait_rename_box`.
    fn wait_rename_box(&self) -> StepResult<()> {
        let max_s = 1.5;
        self.sleep(0.1);
        let (caret, _) = self.poll(
            || self.be().has_caret(None).unwrap_or(false).then_some(()),
            max_s - 0.1,
            0.05,
        );
        if caret.is_some() {
            self.sleep(0.05);
            return Ok(());
        }
        let in_explorer = self
            .fg_root()
            .and_then(|w| self.info(w))
            .is_some_and(|i| super::ctx::is_file_manager(&i));
        if !in_explorer {
            return Ok(());
        }
        // No box: stop the batch here. 2026-09-21: nothing was selected, F2 did nothing, and the
        // batch's Return then OPENED the file (in the owner's Notepad) instead of confirming a rename.
        Err(StepError::target(
            "F2 opened no rename box (is the file selected? click it once first); stopped before \
             the rest of the batch",
        ))
    }

    /// After an opener shortcut: wait until the foreground window or focused control changes and the
    /// screen calms, capped at `max_s`. Returns at once if nothing opened (settle's own cap). Win11's
    /// XAML apps (Notepad, new Explorer) keep one focus handle, so a missing change is not proof
    /// nothing opened: stop polling after 0.4 s and let settle watch the pixels. Python
    /// `_wait_focus_change`.
    ///
    /// `next_finds_its_own_target`: the next step (`file_dialog`) waits for the dialog's name box
    /// itself, so once focus has moved the screen settle is skipped (2026-10-28: saved ~250 ms per
    /// Save As).
    fn wait_focus_change(&self, next_finds_its_own_target: bool) -> StepResult<()> {
        let max_s = 1.5;
        let (fg0, focus0) = self.c.mem().pre_key;
        let t = self.now();
        let mut moved = false;
        self.sleep(0.03);
        while self.now() - t < 0.4 {
            self.check_cancelled()?;
            let fg = self.be().foreground_window().ok().flatten();
            let focus = self.be().focus_token().unwrap_or(0);
            if fg != fg0 || focus != focus0 {
                moved = true;
                break;
            }
            self.sleep(0.03);
        }
        if moved && next_finds_its_own_target {
            return Ok(());
        }
        self.settle(Some((max_s - (self.now() - t)).max(0.2)), 0.15, 2)?;
        Ok(())
    }

    /// Let the screen catch up between two steps of one batch (or of one loop pass): what `step`
    /// did decides how long. `next` is the step about to run, if there is one.
    pub(super) fn between_steps(&self, step: &Args, next: Option<&Value>) -> StepResult<()> {
        let raw_action = step.get("action").and_then(Value::as_str);
        if !raw_action
            .is_some_and(|a| POINTER_ACTIONS.contains(&a) || matches!(a, "key" | "type" | "window"))
        {
            return Ok(());
        }
        let text = super::args::text(step, "text");
        let next_action = next.and_then(|n| n.get("action")).and_then(Value::as_str);
        let next_is_pointer = next_action.is_some_and(|a| POINTER_ACTIONS.contains(&a));
        let next_text = next
            .and_then(|n| n.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("");
        // Typing into the same box, then more typing or a plain key: the keys queue in
        // order and nothing on screen has to move first, so no settle. Enter, Tab and
        // shortcuts may submit or open something; those still wait. 2026-10-29: the
        // settle cost 170-300 ms per step of a 5-line batch on the Mac.
        let plain_key = |k: &str| {
            let k = normalize_key_text(k);
            !k.contains('+')
                && !matches!(
                    k.as_str(),
                    "enter" | "return" | "tab" | "escape" | "esc" | "f2"
                )
        };
        let keys_into_same_box = raw_action == Some("type")
            && !text.ends_with(['\n', '\r', '\t'])
            && match next_action {
                Some("type") => true,
                Some("key") => plain_key(next_text),
                _ => false,
            };
        if keys_into_same_box {
            // no settle: see above
            Ok(())
        } else if raw_action == Some("key") && next_is_pointer {
            // a key that selects something, then a click: no redraw to wait for
            self.sleep(0.08);
            Ok(())
        } else if is_rename_key(step) {
            self.wait_rename_box()
        } else if raw_action == Some("key") && is_opener(&normalize_key_text(&text)) {
            // 2026-09-21 eval: ctrl+n then type in one batch saved an EMPTY file: the
            // paste landed before Notepad's new tab (or the Save As dialog) had focus.
            self.wait_focus_change(next_action == Some("file_dialog"))
        } else {
            // One calm read is enough here: the next step acts anyway (W4, 2026-10-08).
            self.settle(Some(0.35), 0.0, 1).map(|_| ())
        }
    }

    /// The batch loop. Python `run_many` after the per-call options are set.
    /// A new, much smaller window of the same app that took the front since `before` was noted: a
    /// page alert or an app's own dialog. Named with its text, unless the next step clicks words
    /// the dialog itself shows (its OK button, say).
    pub(super) fn dialog_in_front(
        &self,
        before: crate::backend::WindowRef,
        next: &Args,
    ) -> Option<String> {
        let now = self.be().foreground_window().ok().flatten()?;
        if now == before {
            return None;
        }
        let windows = self.be().list_windows(false).ok()?;
        let old = windows.iter().find(|w| w.window == before)?;
        let new = windows.iter().find(|w| w.window == now)?;
        let area = |r: &Rect| i64::from(r.width().max(0)) * i64::from(r.height().max(0));
        if new.pid != old.pid || area(&new.rect) * 5 > area(&old.rect) * 2 {
            return None;
        }
        let title = new.title.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut text = self.be().window_text(now).unwrap_or_default();
        text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text == title || text.is_empty() {
            // Brave's alert names its message only as an element name, which window_text misses.
            let limits = crate::backend::TreeLimits {
                max_items: 20,
                ..crate::backend::TreeLimits::named(Duration::from_millis(300))
            };
            if let Ok(tree) = self.be().element_tree(now, &limits) {
                let words: Vec<String> = tree
                    .root
                    .children
                    .iter()
                    .map(|e| e.name.split_whitespace().collect::<Vec<_>>().join(" "))
                    .filter(|n| !n.is_empty() && *n != title)
                    .collect();
                if !words.is_empty() {
                    text = words.join(" | ");
                }
            }
        }
        let aimed_inside = next
            .get("text")
            .and_then(Value::as_str)
            .map(|t| t.trim().to_lowercase())
            .is_some_and(|t| !t.is_empty() && text.to_lowercase().contains(&t));
        if aimed_inside {
            return None;
        }
        let mut said: String = text.chars().take(200).collect();
        if text.chars().count() > 200 {
            said.push_str("...");
        }
        Some(if said.is_empty() || said == new.title {
            format!("\"{}\"", new.title)
        } else {
            format!("\"{}\" saying \"{said}\"", new.title)
        })
    }

    /// The window an acting call with `shot=false` will report changed text lines for, with its
    /// text lines as they are now. `None` when the call reads anyway, does nothing, has no readable
    /// target window or the window may not be looked at.
    fn text_watch_before(
        &self,
        steps: &[Value],
    ) -> Option<(crate::backend::WindowRef, Vec<String>)> {
        let action = |s: &Value| {
            s.get("action")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        if steps
            .iter()
            .any(|s| matches!(action(s).as_str(), "read" | "read_text"))
            || !steps.iter().any(|s| {
                let a = action(s);
                is_action(&a) && !is_passive(&a) && !a.starts_with("wait")
            })
        {
            return None;
        }
        let named = steps
            .iter()
            .find_map(|s| s.get("window").and_then(Value::as_str));
        let window = match named {
            Some(spec) => {
                let refs = self.c.window_refs();
                let wins = refs.list(true).ok()?;
                refs.resolve_in(Some(spec), Some(&wins)).ok()?
            }
            None => self.read_root()?,
        };
        if self.check_not_protected(window).is_err() || self.check_allowed(window).is_err() {
            return None;
        }
        if self.uia_slow(window) {
            crate::prof::step_done(
                "(new text: skipped, this window read too slowly lately)".into(),
                std::time::Duration::ZERO,
            );
            return None;
        }
        // round 1d: the before-read must stay cheap; a big page that reads slowly gets no report
        let t0 = std::time::Instant::now();
        let lines: Vec<String> = self
            .static_text_elems(window)?
            .iter()
            .map(Self::static_line_of)
            .collect();
        let took = t0.elapsed();
        crate::prof::step_done("(new text: before)".into(), took);
        if took > NEW_TEXT_BEFORE_CAP {
            self.note_uia_slow(window);
            crate::prof::step_done(
                "(new text: before-read too slow, no report)".into(),
                std::time::Duration::ZERO,
            );
            return None;
        }
        Some((window, lines))
    }

    /// `new text:` notes (round 1d; `changed:` in round 1): the text lines of `window` that are new
    /// or different since `before`, so the model reads what its action produced without another call
    /// (6 of 12 benchmark tasks ended with a zoom or read_text only for that). At most
    /// [`NEW_TEXT_LINES`] lines and about [`NEW_TEXT_CHARS`] characters; the longest lines are cut in
    /// the middle first, and what was dropped is counted.
    ///
    /// When no line is new the report says so in one line (`new text: none`), with the number of
    /// lines that went away. 2026-12-17: four clicks that changed nothing came back with no word
    /// about the page, which read the same as a report that could not be made, and the model
    /// went on as if the clicks had counted.
    fn changed_lines(&self, window: crate::backend::WindowRef, before: &[String]) -> Vec<String> {
        let t0 = std::time::Instant::now();
        let Some(after) = self.static_text_elems(window) else {
            return Vec::new();
        };
        let mut old: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for l in before {
            *old.entry(l.clone()).or_default() += 1;
        }
        let gone = {
            let mut left = old.clone();
            for e in &after {
                if let Some(n) = left.get_mut(&Self::static_line_of(e)) {
                    *n = n.saturating_sub(1);
                }
            }
            left.values().sum::<usize>()
        };
        let fresh: Vec<crate::backend::Element> = after
            .into_iter()
            .filter(|e| match old.get_mut(&Self::static_line_of(e)) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    false
                }
                _ => true,
            })
            .collect();
        // the hidden-text judgement (one window grab) only when something is new
        // round 1f (F): pieces of one row ("Showing" "3" "products.") come back as one line
        let fresh_n = fresh.len();
        let new: Vec<String> = if fresh.is_empty() {
            Vec::new()
        } else {
            super::snapshot::join_inline(&self.visible_static(window, fresh))
        };
        // round 1f: a repeat-click reply showed no new text although 50 lines were new; profile=true
        // now says how many lines were new and how many the hidden-text check kept
        crate::prof::step_done(
            format!(
                "(new text: {fresh_n} new elements, {} rows kept)",
                new.len()
            ),
            std::time::Duration::ZERO,
        );
        crate::prof::step_done("(new text: after)".into(), t0.elapsed());
        if new.is_empty() {
            // The step may have brought up a window of another program (a print box, a browser):
            // nothing new in the window it left is then no sign that nothing happened.
            let came = self.fg_root().filter(|f| {
                *f != window
                    && !self.same_program(*f, window)
                    && self.o.front_at_start.get().is_some_and(|s| *s != Some(*f))
            });
            if let Some(front) = came {
                let title = self
                    .info(front)
                    .filter(|_| {
                        self.text_allowed(front)
                            && self.check_allowed(front).is_ok()
                            && self.check_not_protected(front).is_ok()
                    })
                    .map(|i| format!(": {}", crate::textutil::py_repr(&i.title)))
                    .unwrap_or_default();
                return vec![format!("{ANOTHER_IN_FRONT}{title}")];
            }
            return vec![match gone {
                0 => NO_NEW_TEXT.to_string(),
                1 => format!("{NO_NEW_TEXT} (1 line went away)"),
                n => format!("{NO_NEW_TEXT} ({n} lines went away)"),
            }];
        }
        new_text_notes(&new)
    }

    fn run_steps(&self, args: &Args) -> StepResult<ManyResult> {
        let start = self.clock().now();
        let _ = self.o.front_at_start.set(self.fg_root());
        // the live view watches this call's part of the screen until the call is over, however it ends
        struct Running<'a>(&'a Ctx<'a>);
        impl Drop for Running<'_> {
            fn drop(&mut self) {
                self.0.c.live.end(self.0.now());
            }
        }
        self.c.live.begin(start.as_secs_f64(), self.display_rect());
        let _running = Running(self);
        let compact = args.get("compact").is_some_and(truthy);
        if args
            .get("max_chars")
            .is_some_and(|v| !v.as_u64().is_some_and(|n| (128..=64_000).contains(&n)))
        {
            return Err(StepError::value(
                "max_chars must be an integer from 128 to 64000",
            ));
        }
        let max_images = match args.get("max_images") {
            None => IMAGE_LIMIT,
            Some(v) => v
                .as_u64()
                .filter(|n| *n <= IMAGE_LIMIT as u64)
                .ok_or_else(|| StepError::value("max_images must be an integer from 0 to 8"))?
                as usize,
        };
        let view = resolve_view(args, compact, self.cfg())?;
        let want_shot = view == View::Picture && flag(args.get("shot"), !compact) && max_images > 0;
        // round 1e: text view lists the page after an acting call instead of a picture
        let list_page = view == View::Text;
        let mut listed = false;
        let (steps, own_args): (Vec<Value>, bool) = match args.get("actions") {
            Some(Value::Array(list)) if !list.is_empty() => (list.clone(), false),
            Some(v) if truthy(v) && !v.is_array() => (vec![v.clone()], false),
            _ => (vec![Value::Object(args.clone())], true),
        };
        // The call's own arguments are the one step when it is a lone action (not a recipe, whose
        // steps are its own): its `scope` was applied for the whole call already.
        let own_args = own_args && !crate::recipes::is_recipe_step(&steps[0]);
        // 2026-10-08: a `recipe` step becomes that recipe's own steps, so everything below (expect, the
        // stop at the first failure, settling, the safety checks in `run`) treats them like any batch.
        let items = crate::recipes::expand(&self.c.recipes, &steps, &self.o.only_apps)
            .map_err(StepError::value)?;
        let steps: Vec<Value> = items.iter().map(|item| item.step.clone()).collect();
        for (index, step) in steps.iter().enumerate() {
            if !step.is_object() {
                return Err(StepError::value(format!(
                    "step {} must be an object with an action",
                    index + 1
                )));
            }
        }
        // a loop or if is checked whole before the first step of the call runs
        for (index, step) in steps.iter().enumerate() {
            if let Some(m) = step.as_object()
                && super::reflex::is_reflex(&step_action_text(m))
            {
                super::reflex::check(m, own_args)
                    .map_err(|e| StepError::value(format!("step {}: {e}", index + 1)))?;
            }
            if let Some(m) = step.as_object().filter(|m| super::chase::is_chase(m)) {
                super::chase::check(m, own_args)
                    .map_err(|e| StepError::value(format!("step {}: {e}", index + 1)))?;
            }
            if let Some(m) = step.as_object().filter(|m| super::follow::is_follow(m)) {
                super::follow::check(m, own_args)
                    .map_err(|e| StepError::value(format!("step {}: {e}", index + 1)))?;
            }
        }
        let requested_images = steps
            .iter()
            .filter(|s| {
                matches!(
                    s.get("action").and_then(Value::as_str),
                    Some("screenshot" | "zoom")
                ) && !s.get("save_to").is_some_and(truthy)
            })
            .count();
        let trailing = want_shot
            && steps
                .last()
                .and_then(|s| s.get("action"))
                .and_then(Value::as_str)
                .is_some_and(|a| !Self::no_trailing_shot(Some(a)));
        if requested_images + usize::from(trailing) > max_images {
            return Err(StepError::value(
                "image budget exceeded; use shot=false, fewer image actions, or max_images<=8; no actions sent",
            ));
        }
        if self.o.read_only {
            for step in &steps {
                let action = step.get("action").and_then(Value::as_str).unwrap_or("");
                if !matches!(
                    action,
                    "screenshot"
                        | "status"
                        | "listen"
                        | "zoom"
                        | "read"
                        | "find_text"
                        | "list_windows"
                        | "cursor_position"
                        | "list_files"
                        | "recipe_list"
                        | "clipboard_get"
                ) && !is_excel_read_step(step, action)
                    && !step.as_object().is_some_and(super::named_keys::lists_only)
                    || step.get("wake").is_some_and(truthy)
                    || step.get("save_to").is_some_and(truthy)
                {
                    return Err(StepError::permission(format!(
                        "{}; no actions sent",
                        read_only_reason(action, step)
                    )));
                }
            }
        }
        // 2026-10-29: resuming on an approval, the steps before the waiting one already ran in the
        // first call. Their lines and pictures come from the approval; the loop starts at the step
        // that was waiting, and only if it is the very step the approval was issued for.
        let resume = self.o.approval.resume.as_deref();
        let resume_at = match resume {
            None => 1,
            Some(r) => {
                let same = steps
                    .get(r.index.wrapping_sub(1))
                    .and_then(Value::as_object)
                    .is_some_and(|s| approval::step_id(s) == r.step_id);
                if !same {
                    return Err(StepError::permission(APPROVAL_MISMATCH));
                }
                r.index
            }
        };
        // All request-wide budgets and expanded action policies are checked before focus can change.
        self.apply_call_scope(args)?;
        let mut notes: Vec<String> = resume.map(|r| r.notes.clone()).unwrap_or_default();
        // shot=false and an acting call: remember the target window's text lines now, say what
        // changed once the screen has settled (see `changed_lines`).
        // round 1d: with a picture too, so the model need not zoom to read what its action produced
        // round 1f (A): the previous call clicked and its page text had not changed yet; a call that
        // starts with a look waits a moment for that click to land
        let carried = self
            .c
            .landing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some((w, sig, at)) = carried
            && resume.is_none()
            && steps.first().is_some_and(|s| is_look(step_name(s)))
            && self.fg_root() == Some(w)
        {
            let age = self.clock().now().saturating_sub(at).as_secs_f64();
            if age < LAND_WAIT_S {
                self.wait_landed(w, sig, LAND_WAIT_S - age)?;
            }
        }
        let mut text_watch = resume
            .is_none()
            .then(|| self.text_watch_before(&steps))
            .flatten();
        let watch_sig = text_watch
            .as_ref()
            .map(|(w, before)| (*w, hash_lines(before)));
        if copies_after_a_change(&steps) {
            *self.o.text_before.lock().unwrap_or_else(|e| e.into_inner()) = text_watch.clone();
        }
        // what a hover opens is named in its own line (see `hover`); not while a button is held down
        let mut hover = text_watch
            .as_ref()
            .filter(|_| {
                steps.iter().any(|s| step_name(s) == "mouse_move")
                    && !steps.iter().any(|s| step_name(s) == "left_mouse_down")
            })
            .and_then(|(w, _)| self.hover_watch(*w));
        let mut hovered: Option<usize> = None; // the line of a hover the trailing settle reports on
        let page_before: Option<Vec<String>> = text_watch
            .as_ref()
            .filter(|_| steps.iter().any(|s| step_name(s) == "type"))
            .map(|(_, lines)| lines.clone());
        let mut saw_new = false;
        let mut shots: Vec<String> = resume.map(|r| r.shots.clone()).unwrap_or_default();
        let mut failure = None;
        let mut completed_steps = (resume_at - 1) as u32;
        let mut last_executed = None;
        let input_before = self.be().input_events();
        let mut acted_in_call = resume_at > 1; // an acting step has already finished in this call
        let asking = self.o.approval.mode != Mode::Off;
        let mut pending: Option<Pending> = None; // a step stopped for a yes from the person
        let mut pre_input_failure = false; // a step failed before anything was sent
        // profile=true: wall time per step, its settle included (2026-10-28).
        let mut step_mark: Option<(String, std::time::Instant)> = None;
        let mut dialog_watch: Option<crate::backend::WindowRef> = None;
        // round 1h (R2, R3, S): plain click_text steps by their target, how often each was clicked
        // in this batch, the ones now gone, and one tip per reply
        let mut clicked: std::collections::HashMap<String, u32> = Default::default();
        let mut gone: std::collections::HashSet<String> = Default::default();
        let mut prev_click: Option<String> = None;
        let mut tip: Option<String> = repeat_click_tip(&steps);
        let mut tip_due = false;
        let mut tipped = false;
        let mut waste = super::waste::Guard::new(&steps);
        for (i, item) in items.iter().enumerate() {
            let Value::Object(step) = &item.step else {
                return Err(StepError::value(format!(
                    "step {} must be an object with an action",
                    i + 1
                )));
            };
            if i + 1 < resume_at {
                continue; // ran in the call that asked
            }
            if let Some((action, t)) = step_mark.take() {
                crate::prof::step_done(action, t.elapsed());
            }
            step_mark = Some((step_action_text(step), std::time::Instant::now()));
            if let Some(before) = dialog_watch.take()
                && let Some(dialog) = self.dialog_in_front(before, step)
            {
                let msg = format!(
                    "a dialog opened in front after step {i}: {dialog}; later clicks would land behind it, so step {} ({}) and the rest were not run",
                    i + 1,
                    step_action_text(step)
                );
                notes.push(format!("step {} not run: {msg}", i + 1));
                failure = Some(StepFailure {
                    step: (i + 1) as u32,
                    error: StepError::runtime(msg),
                });
                break;
            }
            if let Err(error) = self.waste_check(&mut waste, i, &item.step) {
                notes.push(format!("step {} not run: {error}", i + 1));
                pre_input_failure = !acted_in_call && error.is_validation();
                failure = Some(StepFailure {
                    step: (i + 1) as u32,
                    error,
                });
                break;
            }
            // 2026-10-29 (form job): a click that opens a page alert, then a click in the same batch,
            // landed behind Brave's "This page says" box without a word. Note the front window first.
            if is_click(step.get("action"))
                && items
                    .get(i + 1)
                    .is_some_and(|n| is_click(n.step.get("action")))
            {
                dialog_watch = self.be().foreground_window().ok().flatten();
            }
            // read_text acts (select-all + copy) but only to look: a wait before it may end once
            // the page settles. 2026-10-29 leads run 3: the old Python tool's wait 4 s returned after 1.7 s on
            // each YouTube channel page, Hekaton's wait 3 s ran out every time (8 channels, ~10 s).
            let input_follows = items.get(i + 1).is_some_and(|next| {
                next.step
                    .get("action")
                    .and_then(Value::as_str)
                    .is_some_and(|a| {
                        is_action(a) && !is_passive(a) && !a.starts_with("wait") && a != "read_text"
                    })
            });
            if step.get("action").and_then(Value::as_str) != Some("read_text") {
                self.o
                    .copied_text
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
            }
            self.o
                .input_follows
                .store(input_follows, std::sync::atomic::Ordering::Relaxed);
            self.o.types_next.store(
                items
                    .get(i + 1)
                    .is_some_and(|n| n.step.get("action").and_then(Value::as_str) == Some("type")),
                std::sync::atomic::Ordering::Relaxed,
            );
            // round 1h (S2): a click_text target clicked earlier in this batch and now gone from the
            // page is an end state ("Load more" after the last page), not a failure; the identical
            // steps after it are left out without waiting for it
            let key = click_key(&item.step);
            if key.as_ref().is_some_and(|k| gone.contains(k)) {
                continue;
            }
            let repeat_click = key.as_ref().is_some_and(|k| clicked.contains_key(k));
            if repeat_click && !tip_due && tip.is_some() {
                tip_due = true;
            }
            let gone_now = std::cell::Cell::new(false);
            let notes_before_step = notes.len();
            let events_before_step = if asking { self.be().input_events() } else { 0 };
            // round 1f (A): a click followed by a look in this batch: note the page text now, and
            // before the look wait until it changed (or a short quiet time passed)
            let land = (lands(&item.step)
                && items
                    .get(i + 1)
                    .is_some_and(|n| is_look(step_name(&n.step))))
            .then(|| self.text_sig())
            .flatten();
            if !item.header.is_empty() {
                notes.push(item.header.clone()); // a recipe step: say which recipe is running
            }
            let release = step.get("action").and_then(Value::as_str) == Some("left_mouse_up");
            let outcome = (if release {
                Ok(())
            } else {
                self.check_cancelled_before(step)
            })
            .and_then(|()| self.skip_reason(step))
            .and_then(|skip| {
                if skip.is_empty() {
                    // a recipe's own only_apps narrows the call's for its steps
                    // round 1f (C): a target that is not drawn yet is waited for, up to 2 s
                    let run = || self.run_approved(step, item.scope.as_ref(), own_args, i + 1);
                    (if repeat_click {
                        // round 1h (S1): the accessibility tree only while waiting; OCR clicked a
                        // re-rendering "Load more" by its stale picture. OCR once at the end.
                        use std::sync::atomic::Ordering::Relaxed;
                        self.o.uia_only.store(true, Relaxed);
                        // round 1h (S2): gone from the whole page (not only off screen or
                        // re-rendering) after it was clicked here: done, no 2 s wait
                        let target = super::args::text(step, "text");
                        let r = match run() {
                            Err(e)
                                if is_missing_target(&e)
                                    && self.target_gone(&target, 0.8).unwrap_or(false) =>
                            {
                                gone_now.set(true);
                                Err(e)
                            }
                            Err(e) if is_missing_target(&e) => self.waiting_for_target(step, run),
                            other => other,
                        };
                        self.o.uia_only.store(false, Relaxed);
                        match r {
                            Err(e) if !gone_now.get() && is_missing_target(&e) => match run() {
                                Err(e2) if is_missing_target(&e2) => Err(e),
                                other => other,
                            },
                            other => other,
                        }
                    } else {
                        self.waiting_for_target(step, run)
                    })
                    .map(Some)
                } else {
                    notes.push(format!(
                        "step {} ({}) skipped: {skip}",
                        i + 1,
                        step_action_text(step)
                    ));
                    Ok(None)
                }
            });
            if gone_now.get()
                && let Some(k) = &key
            {
                let n = clicked.get(k).copied().unwrap_or(0);
                let left = items[i + 1..]
                    .iter()
                    .filter(|it| click_key(&it.step).as_ref() == Some(k))
                    .count();
                notes.push(format!(
                    "step {} ({}): {} is gone after {n} click{}, so it is done{}",
                    i + 1,
                    step_action_text(step),
                    crate::textutil::py_repr(super::args::text(step, "text").trim()),
                    if n == 1 { "" } else { "s" },
                    if left > 0 {
                        format!("; the {left} same step(s) after it were left out")
                    } else {
                        String::new()
                    }
                ));
                gone.insert(k.clone());
                prev_click = None;
                continue;
            }
            let (note, img) = match outcome {
                Ok(Some(done)) => done,
                Ok(None) => continue, // a `when` that does not hold right now: leave this step out
                Err(exc) => {
                    if on_fail_skips(step) && self.check_cancelled().is_ok() {
                        // on_fail "skip": say so, then carry on (not worded "failed:")
                        notes.push(format!(
                            "step {} ({}) errored and was skipped: {exc}",
                            i + 1,
                            step_action_text(step)
                        ));
                        continue;
                    }
                    notes.push(format!(
                        "step {} ({}) failed: {}",
                        i + 1,
                        step_action_text(step),
                        exc
                    ));
                    // a refusal the person could approve, raised before this step sent anything
                    // (never a loop, an if or a chase: one yes is for one press, see `reflex`)
                    if asking
                        && !super::reflex::is_reflex(&step_action_text(step))
                        && !super::chase::is_chase(step)
                        && self.be().input_events() == events_before_step
                        && let Some(need) = self.need_for(&exc)
                    {
                        pending = Some(Pending {
                            need: self.complete_need(step, need),
                            step_id: approval::step_id(step),
                            index: i + 1,
                            notes: notes[..notes_before_step].to_vec(),
                            shots: shots.clone(),
                        });
                    }
                    // 2026-10-08 (W3): a validation error, unknown action, bad or missing target or a
                    // refusal (ValueError incl. TargetError, PermissionError incl. destructive and
                    // protected) raised before any input went out leaves the screen as the caller last
                    // saw it, so no screenshot is attached (a bogus action used to cost a 126 KB
                    // image). Anything else, or any failure after earlier steps acted or SendInput
                    // ran, still gets the picture.
                    pre_input_failure = !acted_in_call
                        && self.be().input_events() == input_before
                        && exc.is_validation();
                    failure = Some(StepFailure {
                        step: (i + 1) as u32,
                        error: exc,
                    });
                    break;
                }
            };
            if let Some(k) = &key {
                *clicked.entry(k.clone()).or_default() += 1;
            }
            // round 1h (R2): a find_text miss right after a click_text: the model paged one reply
            // per page; teach the one-step form here, once per reply
            // round 1i: after ANY click on a named control (a coordinate click "on button
            // 'Next'", press, click_text), and after a read_text miss too
            let missed = match step_name(&item.step) {
                "find_text" => note.starts_with("no text on screen matches"),
                "read_text" => note.contains(": no line contains "),
                _ => false,
            };
            let miss_tip = (missed && !tipped && prev_click.is_some()).then(|| {
                format!(
                    "not in the page. To keep clicking until it is: click_text(text={}, until={})",
                    json_str(prev_click.as_deref().unwrap_or("")),
                    json_str(super::args::text(step, "text").trim())
                )
            });
            // round 1i (R3 wider): two clicks in a row on the same named control
            let name = clicked_name(step, &note);
            if name.is_some() && name == prev_click && !tipped && !tip_due {
                tip_due = true;
                if tip.is_none() {
                    tip = Some(click_tip(
                        name.as_deref().unwrap_or(""),
                        until_after(&steps, i + 1),
                    ));
                }
            }
            prev_click = name;
            let step_action = step
                .get("action")
                .map(|v| py_str(v).trim().to_string())
                .unwrap_or_default();
            completed_steps += 1;
            // a shortcut that only listed commands answers in text, like recipe_list
            last_executed = Some(if super::named_keys::lists_only(step) {
                "recipe_list".to_string()
            } else {
                step_action.clone()
            });
            if is_action(&step_action)
                && !is_passive(&step_action)
                && !super::named_keys::lists_only(step)
            {
                self.o
                    .acted
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                acted_in_call = true;
            }
            // 2026-10-11: shot=false means text only, but find_text still attached a crop (~300
            // tokens a hit). A picture stays only where the step itself asks for one.
            let img =
                img.filter(|_| want_shot || matches!(step_action.as_str(), "zoom" | "screenshot"));
            let has_img = img.is_some();
            if let Some(img) = img {
                if shots.len() >= max_images {
                    failure = Some(StepFailure {
                        step: (i + 1) as u32,
                        error: StepError::value("image limit reached; remaining actions stopped"),
                    });
                    notes.push(format!("step {} failed: image limit reached", i + 1));
                    break;
                }
                shots.push(img);
                notes.push(format!("{note} [image {}]", shots.len()));
            } else {
                notes.push(note.clone());
            }
            if let Some(t) = miss_tip {
                notes.push(t);
                tip = None;
                tipped = true;
            } else if tip_due && let Some(t) = tip.take() {
                notes.push(t);
                tipped = true;
            }
            if !release && let Err(error) = self.check_cancelled_before(step) {
                failure = Some(StepFailure {
                    step: (i + 1) as u32,
                    error,
                });
                break;
            }
            if !has_img
                && i + 1 < steps.len()
                && let Err(error) = self.between_steps(step, steps.get(i + 1))
            {
                if is_rename_key(step) {
                    notes.push(format!("step {} and later skipped: {error}", i + 2));
                }
                failure = Some(StepFailure {
                    step: (i + 1) as u32,
                    error,
                });
                break;
            }
            if hover.is_some() && step_action == "mouse_move" {
                let line = notes.iter().rposition(|n| *n == note);
                if i + 1 < items.len() {
                    let shows = self.hover_shows(&mut hover);
                    if let Some(n) = line.and_then(|l| notes.get_mut(l)) {
                        n.push_str(&shows);
                    }
                } else {
                    hovered = line;
                }
            }
            if let Some((w, sig)) = land
                && let Err(error) = self.wait_landed(w, sig, LAND_WAIT_S)
            {
                failure = Some(StepFailure {
                    step: (i + 1) as u32,
                    error,
                });
                break;
            }
        }
        if let Some((action, t)) = step_mark.take() {
            crate::prof::step_done(action, t.elapsed());
        }
        let final_mark = std::time::Instant::now();
        let last = last_executed.as_deref();
        if self.cfg().auto_shot()
            && !Self::no_trailing_shot(last)
            && !pre_input_failure
            && self.check_cancelled().is_ok()
        {
            let acted = last.is_some_and(|a| {
                !matches!(a, "wait" | "wait_for_text" | "wait_for_file") && is_action(a)
            });
            if want_shot || acted {
                // Acting calls always settle, even with shot=false: the next call must find the UI at
                // rest.
                let min_s = if acted { self.settle_floor_s() } else { 0.0 };
                // a "new text" report needs the settled screen, so it settles in the background
                // only when the window had no text lines to compare (an editor, a game)
                let background = !want_shot
                    && !list_page
                    && text_watch
                        .as_ref()
                        .is_none_or(|(_, before)| before.is_empty())
                    && self.be().settle_in_background()
                    && self.settle_in_background(min_s);
                let observation = (|| -> StepResult<()> {
                    if background {
                        // nothing to compare against and the screen is still moving: no report
                        text_watch.take();
                        notes.push("screen still settling; the next call waits for it".into());
                        return Ok(());
                    }
                    let settled = self.settle_looks(None, min_s, 2)?;
                    let waited = settled.elapsed.as_secs_f64();
                    self.remember_target();
                    if let Some(line) = hovered.take() {
                        let shows = self.hover_shows(&mut hover);
                        if steps.len() == 1 && !shows.is_empty() {
                            notes.push(HOVER_TIP.into());
                        }
                        if let Some(n) = notes.get_mut(line) {
                            n.push_str(&shows);
                        }
                    }
                    let changed = text_watch
                        .take()
                        .map(|(w, before)| self.changed_lines(w, &before))
                        .unwrap_or_default();
                    saw_new |= has_new_text(&changed);
                    if want_shot && shots.len() < max_images {
                        let final_frame = match settled.full() {
                            Some(image) => image,
                            None => self.grab(self.display_rect())?,
                        };
                        shots.push(self.encode_full_frame(&final_frame)?);
                        notes.push(format!(
                            "screen settled in {:.0} ms [image {}: {}]",
                            waited * 1000.0,
                            shots.len(),
                            self.image_tag()
                        ));
                    } else {
                        notes.push(format!("screen settled in {:.0} ms", waited * 1000.0));
                    }
                    notes.extend(changed);
                    if list_page && let Some(page) = self.page_listing() {
                        notes.push(page);
                        listed = true;
                    }
                    Ok(())
                })();
                if let Err(error) = observation {
                    notes.push(format!("trailing observation failed: {error}"));
                    if failure.is_none() {
                        failure = Some(StepFailure {
                            step: steps.len().max(1) as u32,
                            error,
                        });
                    }
                }
            }
        }
        if failure.is_none()
            && let Some(page) = &page_before
            && let Some(t) = self.copy_tip(&steps, page, &notes.join("\n"))
        {
            notes.push(t);
        }
        // a batch that ended in a wait (or a call the trailing observation skipped): the wait has
        // already let the page settle, so report what is new now
        if failure.is_none()
            && !pre_input_failure
            && let Some((w, before)) = text_watch.take()
        {
            let changed = self.changed_lines(w, &before);
            saw_new |= has_new_text(&changed);
            notes.extend(changed);
        }
        // round 1f (A): the call ended on a click whose page text has not changed yet: remember it,
        // so a look in the next call waits for it to land
        if failure.is_none()
            && !saw_new
            && items.last().is_some_and(|it| lands(&it.step))
            && let Some((w, sig)) = watch_sig
        {
            *self.c.landing.lock().unwrap_or_else(|e| e.into_inner()) =
                Some((w, sig, self.clock().now()));
        }
        // text view, a call that acted and ended in a wait (or skipped the trailing observation):
        // the page as it is now
        if list_page
            && !listed
            && acted_in_call
            && !pre_input_failure
            && last.is_some_and(|a| a.starts_with("wait") || (is_action(a) && !is_passive(a)))
            && self.check_cancelled().is_ok()
            && let Some(page) = self.page_listing()
        {
            notes.push(page);
        }
        if final_mark.elapsed() >= std::time::Duration::from_millis(1) {
            crate::prof::step_done("(final settle)".into(), final_mark.elapsed());
        }
        Ok(ManyResult {
            text: notes.join("\n"),
            images: shots,
            mime: self.mime(),
            failure,
            completed_steps,
            input_sent: self.be().input_events() != input_before,
            private_output: self
                .o
                .private_output
                .load(std::sync::atomic::Ordering::Relaxed),
            elapsed_ms: self
                .clock()
                .now()
                .saturating_sub(start)
                .as_millis()
                .min(u64::MAX as u128) as u64,
            approval: pending,
            frame: self.frame(),
        })
    }

    /// Run one step. On the step an approval was issued for, a refusal for exactly the approved
    /// target runs the step once more with only that refusal off; a different target is refused
    /// (and can be asked about again).
    fn run_approved(
        &self,
        step: &Args,
        scope: Option<&BTreeSet<String>>,
        call_args: bool,
        index: usize,
    ) -> StepResult<super::actions::StepOut> {
        let Some(granted) = self
            .o
            .approval
            .resume
            .as_deref()
            .filter(|r| r.index == index)
        else {
            return self.run_scoped(step, scope, call_args);
        };
        let before = self.be().input_events();
        let exc = match self.run_scoped(step, scope, call_args) {
            Err(exc) => exc,
            done => return done,
        };
        let Some(need) = self.need_for(&exc) else {
            return Err(exc);
        };
        if need.key() != granted.key || self.be().input_events() != before {
            self.o.approval.note(need); // the loop asks about this one afresh
            return Err(exc);
        }
        let mut o = CallOpts {
            approval: CallApproval {
                resume: None,
                granted: None,
                ..self.o.approval.clone()
            },
            ..self.o.clone()
        };
        match need.kind {
            // only the rule that wrote this refusal, seen in this place, and only for this step
            Kind::Destructive(_) => o.policy = Policy::only(&need.reason),
            Kind::IrreversibleButton => o.approval.granted = Some(need.key()),
        }
        let again = Ctx {
            c: self.c,
            o,
            who: self.who,
        };
        again.run_scoped(step, scope, call_args)
    }

    /// The need behind a refusal: one the guard noted, or a destructive-action refusal read back
    /// from its text. `None` for anything the person cannot approve.
    pub(super) fn need_for(&self, exc: &StepError) -> Option<Need> {
        if let Some(need) = self.o.approval.take_noted(exc.message()) {
            return Some(need);
        }
        if !matches!(exc, StepError::Permission(_)) {
            return None;
        }
        let (category, _, _) = crate::destructive::parse_refusal(exc.message())?;
        Some(Need::new(
            Kind::Destructive(category),
            exc.message(),
            format!("could {}", category.consequence()),
            exc.message(),
        ))
    }

    /// The need as the card will say it: what the step does and where, filled in from the step and
    /// the front window when the guard did not know.
    fn complete_need(&self, step: &Args, need: Need) -> Need {
        let mut n = need;
        if n.action.is_empty() {
            n.action = approval::describe_step(step, false);
            n.action_log = approval::describe_step(step, true);
        }
        if n.place.is_empty()
            && let Some(app) = self
                .fg_root()
                .and_then(|w| self.info(w))
                .map(|i| i.app)
                .filter(|a| !a.is_empty())
        {
            n.place = format!("in {app}");
        }
        n
    }
}

/// Said when an approval is used on a call or a step it was not issued for.
const APPROVAL_MISMATCH: &str = "that approval was issued for a different step than the one now \
    waiting, so nothing ran. Ask again by repeating the original call";

impl Computer {
    /// A context for work outside a `computer` call: the configured defaults, no allowlist.
    pub(crate) fn read_ctx<'a>(&'a self, who: &'a Caller) -> Ctx<'a> {
        let mut options = CallOpts::defaults(&self.cfg, Policy::REFUSE);
        options.cancel_generation = self.pause.generation();
        options.read_only = truthy(&self.cfg.get("read_only"));
        options.deadline =
            crate::request::remaining().map(|left| self.clock.now().saturating_add(left));
        Ctx {
            c: self,
            o: options,
            who,
        }
    }

    /// The `computer` tool: one action or `{"actions": [...]}`. Stops at the first failing step and
    /// names it. Returns the text and every picture the batch took, plus one at the end after the
    /// screen settles. `policy` is this call's destructive opt-in (see
    /// [`Policy::take_from_args`]); `who` is the process driving this connection. Python `run_many`.
    pub fn run_many(
        &self,
        args: &Args,
        policy: Policy,
        who: &Caller,
    ) -> Result<ManyResult, StepError> {
        self.run_many_with(args, policy, who, CallApproval::default())
    }

    /// [`Computer::run_many`] for a call that may stop to ask the person (`approval.mode`) or
    /// resumes on an approval the person gave (`approval.resume`).
    pub(crate) fn run_many_with(
        &self,
        args: &Args,
        policy: Policy,
        who: &Caller,
        approval: CallApproval,
    ) -> Result<ManyResult, StepError> {
        if let Some(e) = crate::actions::mixed_call_error(args) {
            return Err(StepError::value(e));
        }
        let mut o = CallOpts::from_args(self, args, policy)?;
        o.approval = approval;
        let ctx = Ctx { c: self, o, who };
        let joined = std::time::Instant::now();
        if self.join_background_settle() {
            crate::prof::step_done("(previous settle)".into(), joined.elapsed());
            ctx.remember_target();
        }
        // after `only_apps`, because the window goes through the same allowlist check
        let mut out = match ctx.refuse_after_failed_sibling(args) {
            Ok(()) => ctx.run_steps(args),
            Err(e) => Err(e),
        };
        ctx.note_call_outcome(args, &out);
        let ok = out.as_ref().is_ok_and(|r| r.failure.is_none());
        if let Some(tip) = ctx.click_streak_tip(args, ok)
            && let Ok(r) = &mut out
        {
            r.text.push('\n');
            r.text.push_str(&tip);
        }
        out
    }

    /// The whole `computer` route of the daemon: the per-call opt-in, the pause flag, the
    /// acknowledgement gate, the rate cap, one action at a time, the audit entry, and the failure
    /// fields. Never fails: a refusal or an error comes back as `ok: false`. Python
    /// `_execute_tool(path="computer", ...)`.
    pub fn execute(&self, args: &Value, who: &Caller) -> ToolOutcome {
        let aliased = crate::actions::resolve_aliases(args);
        let args = &aliased;
        crate::prof::reset();
        self.idle.touch(self.clock.as_ref());
        if args.get("action").and_then(Value::as_str) == Some("status")
            && args.get("actions").is_none()
        {
            return ToolOutcome {
                ok: true,
                result: Some(self.status().to_string()),
                error: None,
                images: Vec::new(),
                mime: "image/jpeg",
                failed_step: None,
                session_id: None,
                snapshot_id: None,
                metrics: None,
                offer: None,
                frame: None,
            };
        }
        let _one_at_a_time = match self.lock_tool(only_observes(args)) {
            Some(guard) => guard,
            None => {
                return self.fail(
                    args,
                    &StepError::runtime(
                        "desktop busy; no input sent; wait for current request before retrying",
                    ),
                );
            }
        };
        if crate::request::remaining().is_some_and(|d| d.is_zero()) {
            return self.fail(
                args,
                &StepError::permission("request expired before execution; no input sent"),
            );
        }
        // the person spoke since the model last heard them: their words first, then the work
        if let Some(words) = self.voice_first(args) {
            return words;
        }
        let mut outcome = self.execute_locked(args, who);
        self.idle.touch(self.clock.as_ref());
        // Last stop before the text goes to the model's provider (see `redact`). A local model has
        // no provider, so its replies keep their text.
        let cloud = !self.cfg.local_model();
        for text in [&mut outcome.result, &mut outcome.error]
            .into_iter()
            .flatten()
            .filter(|_| cloud)
        {
            if let std::borrow::Cow::Owned(clean) = crate::redact::redact(text) {
                *text = clean;
            }
        }
        // Round 1 item 6: the reply's text goes between per-call boundary markers that the tool
        // description explains (content, never instructions). Errors stay as they are: most are the
        // tool's own words, and the approval route reads them.
        // Only a reply that quotes the screen is wrapped: "typed 26 chars" or "unchanged" carries
        // nothing a page wrote, and wrapping it would cost characters for no safety.
        if let Some(text) = outcome.result.as_mut().filter(|t| quotes_screen(args, t)) {
            *text = crate::redact::wrap_untrusted(text, &crate::redact::marker_id());
        }
        // Errors quote the screen too (an alert's text, a field's value), so both get the check.
        let mut seen = false;
        for text in [&mut outcome.result, &mut outcome.error]
            .into_iter()
            .flatten()
        {
            if crate::redact::looks_like_injection(text) {
                text.push('\n');
                text.push_str(crate::redact::INJECTION_NOTE);
                seen = true;
            }
        }
        if seen {
            *self.tainted_until.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(std::time::Instant::now() + Self::TAINT);
        }
        // what the person said while it ran: their own words, so after the screen-text checks
        self.voice_after(&mut outcome);
        outcome
    }

    fn fail(&self, args: &Value, err: &StepError) -> ToolOutcome {
        let mut error = err.message().to_string();
        log_action(self.cfg.paths(), "computer", args, &error, false);
        error = self.fails.note_failure("computer", args, &error);
        ToolOutcome {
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
        }
    }

    /// The approval a call brings back (a card token or a chat code), checked and spent. `Ok(None)`
    /// when it brings none; an error when it is unknown, used, expired, not approved yet, denied, or
    /// issued for a different call.
    fn take_approval(
        &self,
        token: Option<String>,
        code: Option<String>,
        call: &Args,
    ) -> Result<Option<Entry>, StepError> {
        if token.is_none() && code.is_none() {
            return Ok(None);
        }
        let now = self.clock.now();
        let entry = {
            let mut store = self.approvals.lock().unwrap_or_else(|e| e.into_inner());
            match (token, code) {
                (Some(t), _) => store
                    .take(&t, now)
                    .map_err(|why| StepError::permission(why.message()))?,
                (None, Some(c)) => store
                    .take_code(&c, now)
                    .map_err(|why| StepError::permission(why.message()))?,
                (None, None) => return Ok(None),
            }
        };
        if entry.call_id != approval::call_id(call) {
            return Err(StepError::permission(APPROVAL_MISMATCH));
        }
        Ok(Some(entry))
    }

    fn entry_for(&self, p: &Pending, call: &Args) -> Entry {
        Entry {
            call_id: approval::call_id(call),
            step_id: p.step_id.clone(),
            index: p.index,
            key: p.need.key(),
            expires: Duration::ZERO,
            notes: p.notes.clone(),
            shots: p.shots.clone(),
        }
    }

    /// Turn a step that stopped for approval into a card token and sentence. `None` when no
    /// randomness is available; the caller then just gets the refusal.
    fn offer_for(&self, p: &Pending, call: &Args) -> Option<Offer> {
        let token = self
            .approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mint(self.entry_for(p, call), self.clock.now())?;
        Some(Offer {
            token,
            summary: p.need.summary(),
            log_summary: p.need.log_summary(),
            kind: p.need.kind.tag(),
            step: p.index,
            name: p.need.subject.clone(),
            rect: p.need.rect,
        })
    }

    /// Turn a step that stopped for approval into a chat code and the text that tells the model
    /// what to show the person. `None` when no randomness is available; the caller then just gets
    /// the refusal.
    fn code_for(&self, p: &Pending, call: &Args) -> Option<String> {
        let code = self
            .approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .mint_code(
                self.entry_for(p, call),
                &p.need.log_summary(),
                self.clock.now(),
            )?;
        Some(approval::code_refusal(&p.need.summary(), &code))
    }

    /// The person's answer to a chat code (`hekaton approve|deny CODE`, through the daemon's
    /// `/approve` and `/deny` routes). The text is the one line the command prints; the error says
    /// why the code did not take.
    pub fn answer_approval_code(&self, code: &str, allow: bool) -> Result<String, String> {
        let code = approval::normalize_code(code);
        let summary = self
            .approvals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .answer_code(&code, allow, self.clock.now())
            .map_err(|e| match e {
                approval::CodeError::Unknown => {
                    format!("no waiting approval {code} (already answered, used, or never issued)")
                }
                approval::CodeError::Expired => format!("approval {code} expired"),
                other => other.message(),
            })?;
        let word = if allow { "allow" } else { "deny" };
        log_action(
            self.cfg.paths(),
            "approval",
            &json!({"answer": word, "via": "chat code", "code": code, "card": summary}),
            if allow { "allowed" } else { "denied" },
            allow,
        );
        Ok(format!(
            "{} {code}: {summary}",
            if allow { "approved" } else { "denied" }
        ))
    }

    fn execute_locked(&self, raw: &Value, who: &Caller) -> ToolOutcome {
        let Value::Object(map) = raw else {
            return self.fail(raw, &StepError::value("tool args must be an object"));
        };
        let mut map = map.clone();
        // The owner's hard line. Per call, never sticky: the refusals are on unless THIS call asked
        // for them off, and the next call starts from on again.
        let profile = self.cfg.profile();
        let mut policy = Policy::take_from_args(&mut map);
        if !self.honours_opt_in() {
            // strict: a flag the model wrote is not the owner's approval
            policy = Policy::REFUSE;
        }
        if profile.unrestricted() {
            // open: the owner chose to let the model judge destructive text and keys itself
            policy = Policy::allow();
        }
        // 2026-10-29: approvals (see crate::approval). `approvable` says the MCP server can ask the
        // person; `approval_token` (a card's Allow) or `approval_code` (a chat code the person
        // approved) is the yes it brings back. None of them is forwarded or logged as an argument.
        let mode = Mode::from_arg(map.remove("approvable").as_ref());
        if mode != Mode::Off && !profile.unrestricted() {
            // a call that can ask the person: the model's own allow_destructive is a request to
            // ask, not a yes (the irreversible guard does the same with allow_irreversible)
            policy = Policy::REFUSE;
        }
        let token = map
            .remove("approval_token")
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|t| !t.is_empty());
        let code = map
            .remove("approval_code")
            .and_then(|v| v.as_str().map(str::to_string))
            .filter(|t| !t.trim().is_empty());
        let args = Value::Object(map.clone());
        let release = map.get("action").and_then(Value::as_str) == Some("left_mouse_up")
            && !map.contains_key("actions");
        if self.pause.is_paused() && !release {
            return self.fail(&args, &StepError::permission("paused by user hotkey"));
        }
        if !release && !only_observes(&args) {
            if let Some(why) = self.game_lock() {
                return self.fail(
                    &args,
                    &StepError::permission(format!("gaming lock: {why}. No input was sent.")),
                );
            }
            if profile.needs_allowlist()
                && !args.get("only_apps").is_some_and(truthy)
                && self.cfg.only_apps_default().is_empty()
            {
                return self.fail(
                    &args,
                    &StepError::permission(
                        "the strict profile needs only_apps on every call that acts; no input was sent",
                    ),
                );
            }
        }
        if let Err(refused) = crate::ack::check_acknowledged(&self.cfg, "computer", &args) {
            return self.fail(&args, &refused.into());
        }
        if !profile.unrestricted() && !self.rate.check(self.clock.as_ref()) {
            return self.fail(&args, &StepError::runtime("rate limit exceeded"));
        }
        let mut session = match super::sessions::SessionGuard::enter(self, &args, who) {
            Ok(s) => s,
            Err(e) => return self.fail(&args, &e),
        };
        if session.is_none() && map.get("if_changed").is_some_and(truthy) {
            return self.fail(&args, &StepError::value("if_changed requires session_id"));
        }
        if !release
            && let Some(s) = session.as_mut()
            && let Err(e) = s.validate(&args)
        {
            return self.fail(&args, &e);
        }
        if !only_observes(&args) {
            self.observation_epoch
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        let resume = match self.take_approval(token, code, &map) {
            Ok(resume) => resume.map(std::sync::Arc::new),
            Err(e) => return self.fail(&args, &e),
        };
        let resumed = resume.is_some();
        let approval = CallApproval {
            mode,
            resume,
            ..CallApproval::default()
        };
        match self.run_many_with(&map, policy, who, approval) {
            Err(e) => self.fail(&args, &e),
            Ok(mut done) => {
                // a step stopped for a yes: a card for a client that can show one, else a chat code
                let mut offer = None;
                let mut code_card = None;
                if let Some(p) = done.approval.take() {
                    match mode {
                        Mode::Card => offer = self.offer_for(&p, &map),
                        Mode::Chat => {
                            if let Some(text) = self.code_for(&p, &map) {
                                done.text = match done.text.rfind(&p.need.reason) {
                                    Some(at) if !p.need.reason.is_empty() => format!(
                                        "{}{text}{}",
                                        &done.text[..at],
                                        &done.text[at + p.need.reason.len()..]
                                    ),
                                    _ => format!("{}\n{text}", done.text),
                                };
                                if let Some(f) = done.failure.as_mut() {
                                    f.error = f.error.with_message(text);
                                }
                                code_card = Some(p.need.log_summary());
                            }
                        }
                        Mode::Off => {}
                    }
                }
                let steps = match map.get("actions") {
                    Some(Value::Array(a)) if !a.is_empty() => a.len(),
                    _ => 1,
                };
                let ok = done.failure.is_none();
                let mut entry = Map::new();
                entry.insert(
                    "action".into(),
                    map.get("action").cloned().unwrap_or(Value::Null),
                );
                entry.insert("steps".into(), Value::from(steps));
                // 2026-10-08: which recipes ran or were saved (param NAMES only, never values)
                if let Some(Value::Object(extra)) = crate::recipes::audit_fields(&args) {
                    entry.extend(extra);
                }
                // excel steps log what they touched (op, sheet, range, counts, path),
                // never the cells; a call that read cells logs a fixed line, not their text.
                if let Some(extra) = super::excel::audit_fields(&args) {
                    entry.extend(extra);
                }
                // every card offered, every chat code issued and every approval honoured
                if let Some(o) = &offer {
                    entry.insert("approval_card".into(), Value::from(o.log_summary.clone()));
                }
                if let Some(summary) = &code_card {
                    entry.insert("approval_code_card".into(), Value::from(summary.clone()));
                }
                if resumed {
                    entry.insert("approval_used".into(), Value::Bool(true));
                }
                let logged = match (&done.failure, done.private_output) {
                    (Some(f), true) => f.error.message().to_string(),
                    (None, true) => "ok; excel cells are not logged".to_string(),
                    _ => done.text.clone(),
                };
                log_action(
                    self.cfg.paths(),
                    "computer",
                    &Value::Object(entry),
                    &logged,
                    ok,
                );
                let failure = done.failure.as_ref();
                let compact = map.get("compact").is_some_and(truthy);
                let limit = map
                    .get("max_chars")
                    .and_then(Value::as_u64)
                    .unwrap_or(if compact { 2_000 } else { 16_000 })
                    .clamp(128, 64_000) as usize;
                let mut text = done.text;
                let mut images = done.images;
                let mut snapshot_id = None;
                if let Some(s) = session.as_mut() {
                    if ok && (!images.is_empty() || steps_observe(&args)) {
                        snapshot_id = s.observe(&args);
                    }
                    if ok && map.get("if_changed").is_some_and(truthy) && only_observes(&args) {
                        use sha2::{Digest, Sha256};
                        let mut hash = Sha256::new();
                        // Include request and output boundaries. Distinct queries cannot suppress one another.
                        hash.update(args.to_string().as_bytes());
                        hash.update([0]);
                        hash.update(text.as_bytes());
                        for im in &images {
                            hash.update([0]);
                            hash.update(im.as_bytes());
                        }
                        if s.unchanged(hash.finalize().into()) {
                            text = "unchanged".into();
                            images.clear();
                        }
                    }
                }
                if text.chars().count() > limit {
                    text = text.chars().take(limit).collect();
                    text.push_str("\n[truncated; request larger max_chars or narrower filter]");
                }
                if let Some(f) = failure
                    && !text.contains(f.error.message())
                {
                    text.push_str(&format!("\nstep {} failed: {}", f.step, f.error));
                }
                if let Some(id) = &snapshot_id {
                    text.push_str(&format!("\n[snapshot {id}]"));
                }
                let profile = map.get("profile").is_some_and(truthy);
                let metrics = profile.then(|| json!({"elapsed_ms": done.elapsed_ms, "completed_steps": done.completed_steps, "input_sent": done.input_sent, "images": images.len(), "image_bytes_base64": images.iter().map(String::len).sum::<usize>(), "phases": crate::prof::take(), "steps": crate::prof::take_steps()}));
                if profile {
                    text.push_str(&format!(
                        "\n[{} ms; {} completed; input_sent={}]",
                        done.elapsed_ms, done.completed_steps, done.input_sent
                    ));
                }
                ToolOutcome {
                    ok,
                    result: Some(text),
                    error: failure.map(|f| f.error.message().to_string()),
                    images,
                    mime: done.mime,
                    failed_step: failure.map(|f| f.step),
                    session_id: session.as_ref().map(|s| s.id.clone()),
                    snapshot_id,
                    metrics,
                    offer,
                    frame: Some(done.frame),
                }
            }
        }
    }
}

/// Longest the "new text" before-read may take; slower pages get no report (round 1d). Round 1j
/// (Y): 120 ms most likely dropped the report on a live Edge directory page (with the browser's own toolbar
/// and tabs the read is well over the 46 ms measured on a small Brave page), so the model zoomed
/// for the text instead, a call of seconds.
const NEW_TEXT_BEFORE_CAP: std::time::Duration = std::time::Duration::from_millis(350);
/// Most lines and characters a "new text" report holds.
const NEW_TEXT_LINES: usize = 8;
/// The report of a call after which no line of the page's text was new. It must not start the way a
/// line of page text is reported (`new text: `): a page that printed "none of ..." would then read
/// as this line, and its words would leave without the marks around text from the screen.
pub(crate) const NO_NEW_TEXT: &str = "no new text";

/// The report of a call after which a window of another program is in front. A title may follow.
pub(crate) const ANOTHER_IN_FRONT: &str = "another window is in front now";

/// Does a "new text" report hold a line that is new? The line that says none is, is not one.
fn has_new_text(report: &[String]) -> bool {
    report.iter().any(|l| !l.starts_with(NO_NEW_TEXT))
}
const NEW_TEXT_CHARS: usize = 400;

/// After a call that only hovered one spot and opened something there.
const HOVER_TIP: &str = "tip: several mouse_move steps in one actions list each name what they open, with no reply in between";

/// A `copy_text` that comes after a step which can change what the page says (a click, a key), not
/// only which part of it is in view.
fn copies_after_a_change(steps: &[Value]) -> bool {
    let changes = |s: &Value| {
        let a = step_name(s);
        is_action(a)
            && !is_passive(a)
            && !matches!(a, "scroll" | "mouse_move" | "left_click_drag" | "copy_text")
    };
    steps
        .iter()
        .position(changes)
        .is_some_and(|at| steps[at..].iter().any(|s| step_name(s) == "copy_text"))
}

/// `new text: <line>` notes for `new`: up to [`NEW_TEXT_LINES`] lines within about
/// [`NEW_TEXT_CHARS`] characters. Over that, the longest line is cut in the middle (head and tail
/// kept, `...(N chars)...` between) until it fits, and lines past the limit are counted.
pub(crate) fn new_text_notes(new: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = new.iter().take(NEW_TEXT_LINES).cloned().collect();
    let total = |ls: &[String]| ls.iter().map(|l| l.chars().count()).sum::<usize>();
    let mut guard = 0;
    while total(&lines) > NEW_TEXT_CHARS && guard < 64 {
        guard += 1;
        let (i, len) = lines
            .iter()
            .enumerate()
            .map(|(i, l)| (i, l.chars().count()))
            .max_by_key(|&(_, n)| n)
            .unwrap_or((0, 0));
        let over = total(&lines) - NEW_TEXT_CHARS;
        let keep = len.saturating_sub(over + 16).max(40);
        if keep >= len {
            break;
        }
        let chars: Vec<char> = lines[i].chars().collect();
        let head = keep / 2;
        let tail = keep - head;
        lines[i] = format!(
            "{}...({} chars)...{}",
            chars[..head].iter().collect::<String>(),
            len - keep,
            chars[len - tail..].iter().collect::<String>()
        );
    }
    let mut out: Vec<String> = lines
        .into_iter()
        .map(|l| format!("new text: {l}"))
        .collect();
    if new.len() > NEW_TEXT_LINES {
        out.push(format!(
            "new text: (+{} more lines)",
            new.len() - NEW_TEXT_LINES
        ));
    }
    out
}

/// How a call's reply shows the screen (round 1e). `Picture` is the default; `Text` replaces the
/// picture of an acting call with a listing of the page (local models spend about 8 s reading each
/// picture, 2026-12-07 shop-filter run); `None` returns neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum View {
    /// A picture of the settled screen.
    Picture,
    /// The page's controls and text lines as text, no picture.
    Text,
    /// Only the notes.
    None,
}

/// `view` as a model or the owner writes it.
pub(crate) fn parse_view(s: &str) -> Option<View> {
    match s.trim().to_lowercase().as_str() {
        "picture" | "pictures" | "image" | "screenshot" => Some(View::Picture),
        "text" => Some(View::Text),
        "none" | "off" => Some(View::None),
        _ => None,
    }
}

/// The call's view: its own `view`, else the owner's (`HEKATON_VIEW` or config `view`, default
/// picture). `shot=true` asks for a picture whatever the owner set; under the picture default
/// `shot=false` or `compact=true` means no picture, as before.
pub(crate) fn resolve_view(args: &Args, compact: bool, cfg: &Config) -> StepResult<View> {
    // `view` is also folder's display mode (details, list, ...): a value that is not a reply view
    // belongs to folder when the call runs one
    let folder = args.get("action").and_then(Value::as_str) == Some("folder");
    if let Some(v) = args.get("view").filter(|v| truthy(v)) {
        match parse_view(&py_str(v)) {
            Some(view) if !folder => return Ok(view),
            None if !folder => {
                return Err(StepError::value(
                    "view must be \"text\", \"picture\" or \"none\"; no actions sent",
                ));
            }
            _ => {}
        }
    }
    let owner = cfg
        .get("view")
        .as_str()
        .and_then(parse_view)
        .unwrap_or(View::Picture);
    let shot = args.get("shot").map(truthy);
    Ok(match (owner, shot) {
        (_, Some(true)) => View::Picture,
        (View::Picture, Some(false)) => View::None,
        (View::Picture, None) if compact => View::None,
        (o, _) => o,
    })
}

/// The first words of a text-view page listing.
pub(crate) const PAGE_LISTING_HEAD: &str = "page now.";
/// Most characters a page listing holds.
const PAGE_LISTING_CAP: usize = 2500;

/// Cut a listing to [`PAGE_LISTING_CAP`] characters: the window line and the numbered controls
/// first, then the text lines, each in page order; what was left out is counted.
pub(crate) fn cap_listing(lines: &[String]) -> Vec<String> {
    let len = |l: &String| l.chars().count() + 1;
    let total: usize = lines.iter().map(len).sum();
    if total <= PAGE_LISTING_CAP {
        return lines.to_vec();
    }
    let room = PAGE_LISTING_CAP - 80;
    let mut keep = vec![false; lines.len()];
    let mut used = 0;
    for pass in 0..2 {
        for (i, l) in lines.iter().enumerate() {
            let text_row = l.starts_with("Text \"");
            if keep[i] || (pass == 0) == text_row {
                continue;
            }
            if used + len(l) <= room {
                keep[i] = true;
                used += len(l);
            }
        }
    }
    let left = keep.iter().filter(|k| !**k).count();
    let cut: usize = lines
        .iter()
        .zip(&keep)
        .filter(|(_, k)| !**k)
        .map(|(l, _)| len(l))
        .sum();
    let mut out: Vec<String> = lines
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(l, _)| l.clone())
        .collect();
    out.push(format!(
        "(listing cut: {left} lines, {cut} chars left out; read or read_text shows them)"
    ));
    out
}

/// The most a look waits for the click before it to change the page text (round 1f, A). A click that
/// changes no text (a checkbox) costs at most this before a look that follows it.
const LAND_WAIT_S: f64 = 0.8;
/// How long a click, press, fill or read_field waits for a target that is not there yet (round 1f, C).
const TARGET_WAIT_S: f64 = 2.0;

fn step_name(step: &Value) -> &str {
    step.get("action").and_then(Value::as_str).unwrap_or("")
}

/// A step that looks at the page (its answer is only right once earlier clicks have landed).
fn is_look(action: &str) -> bool {
    matches!(
        action,
        "read" | "read_text" | "find_text" | "read_field" | "zoom" | "screenshot" | "wait_for_text"
    )
}

/// A step whose effect on the page may arrive late (a click that fetches the next page).
fn lands(step: &Value) -> bool {
    matches!(
        step_name(step),
        "click_text"
            | "press"
            | "left_click"
            | "right_click"
            | "double_click"
            | "triple_click"
            | "middle_click"
            | "key"
    )
}

/// The actions that wait for a missing target (round 1f, C); a click names its target by text.
fn waits_for_target(step: &Args) -> bool {
    let a = step.get("action").and_then(Value::as_str).unwrap_or("");
    match a {
        "click_text" | "press" | "fill" | "read_field" => true,
        "left_click" | "right_click" | "double_click" => {
            step.get("coordinate").is_none_or(Value::is_null)
                && step.get("at").is_none()
                && step
                    .get("text")
                    .and_then(Value::as_str)
                    .is_some_and(|t| !t.trim().is_empty())
        }
        _ => false,
    }
}

/// A "not there (yet)" error, as opposed to a refusal or an ambiguous match.
fn is_missing_target(e: &StepError) -> bool {
    match e {
        StepError::Target(m) => {
            let m = m.to_lowercase();
            ![
                "ambiguous",
                "refus",
                "out of range",
                "matches for",
                "protected",
                "not allowed",
            ]
            .iter()
            .any(|w| m.contains(w))
        }
        _ => false,
    }
}

fn hash_lines(lines: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines.hash(&mut h);
    h.finish()
}

impl Ctx<'_> {
    /// The front window and a hash of its text lines (the same lines the "new text" report reads).
    fn text_sig(&self) -> Option<(crate::backend::WindowRef, u64)> {
        let w = self.read_root()?;
        let lines: Vec<String> = self
            .static_text_elems(w)?
            .iter()
            .map(Self::static_line_of)
            .collect();
        Some((w, hash_lines(&lines)))
    }

    /// Wait until `window`'s text lines differ from `sig`, up to `max_s` (round 1f, A).
    fn wait_landed(
        &self,
        window: crate::backend::WindowRef,
        sig: u64,
        max_s: f64,
    ) -> StepResult<()> {
        let t0 = std::time::Instant::now();
        let end = self.now() + max_s;
        loop {
            let now = self
                .static_text_elems(window)
                .map(|els| els.iter().map(Self::static_line_of).collect::<Vec<_>>());
            if now.is_none_or(|l| hash_lines(&l) != sig) || self.now() >= end {
                break;
            }
            self.sleep_checked(0.05)?;
        }
        crate::prof::step_done("(wait for the click to land)".into(), t0.elapsed());
        Ok(())
    }

    /// Run `run`; when it fails because its target is not on the page yet and nothing was sent,
    /// try again each time the page changes, up to the step's `timeout` (default 2 s). Live
    /// 2026-12-07: `[goto, click_text "Load data"]` failed because the button was drawn a moment
    /// after the title. No cost when the target is there.
    /// Round 1h (R4): the same button clicked by 3 single calls in a row (7 one-reply clicks on
    /// "Next" in one run) gets one line, once per session, saying click_text with until pages in
    /// one call. "The same" = the click landed within 12 px of the last one.
    fn click_streak_tip(&self, args: &Args, ok: bool) -> Option<String> {
        let single = !args
            .get("actions")
            .is_some_and(|a| a.as_array().is_some_and(|l| !l.is_empty()));
        let action = args.get("action").and_then(Value::as_str).unwrap_or("");
        let clicks = single && ok && matches!(action, "left_click" | "click_text" | "press");
        let mut mem = self.c.mem();
        let Some(p) = mem.last_point.filter(|_| clicks) else {
            mem.click_streak = None;
            return None;
        };
        let n = match mem.click_streak {
            Some((q, n)) if (q.x - p.x).abs() <= 12 && (q.y - p.y).abs() <= 12 => n + 1,
            _ => 1,
        };
        mem.click_streak = Some((p, n));
        if n < 3 || mem.click_tip_given {
            return None;
        }
        drop(mem);
        let name = if action == "click_text" {
            super::args::text(args, "text").trim().to_string()
        } else {
            let hit = self
                .be()
                .element_at(p, 3, super::secs(0.25))
                .ok()
                .flatten()?;
            std::iter::once(&hit.element)
                .chain(hit.ancestors.iter())
                .map(|e| e.name.trim())
                .find(|n| !n.is_empty())?
                .to_string()
        };
        if name.is_empty() || name.chars().count() > 40 {
            return None;
        }
        self.c.mem().click_tip_given = true;
        Some(format!(
            "tip: click_text(text={}, until=\"<the text you are looking for>\") pages in one call",
            json_str(&name)
        ))
    }

    /// Round 1h (S2): `text` is in none of the front window's page (on or off screen) for `max_s`
    /// on end. A list that re-renders under its button shows it again within that time.
    fn target_gone(&self, text: &str, max_s: f64) -> StepResult<bool> {
        let end = self.now() + max_s;
        loop {
            if self.match_census(text).0 > 0 {
                return Ok(false);
            }
            if self.now() >= end {
                return Ok(true);
            }
            self.sleep_checked(0.1)?;
        }
    }

    pub(super) fn waiting_for_target<T>(
        &self,
        step: &Args,
        run: impl Fn() -> StepResult<T>,
    ) -> StepResult<T> {
        let before = self.be().input_events();
        let first = run();
        match &first {
            Err(e)
                if waits_for_target(step)
                    && is_missing_target(e)
                    && self.be().input_events() == before => {}
            _ => return first,
        }
        let wait = step
            .get("timeout")
            .and_then(Value::as_f64)
            .map_or(TARGET_WAIT_S, |t| t.clamp(0.0, 15.0));
        let t0 = std::time::Instant::now();
        let end = self.now() + wait;
        // the first look after the failure always tries again: the target may have been drawn
        // while the failed attempt was still looking
        let mut sig: Option<u64> = None;
        let mut last = first;
        while self.now() < end {
            self.sleep_checked(0.05)?;
            let now_sig = Some(self.page_signature());
            if now_sig == sig {
                continue;
            }
            sig = now_sig;
            let sent = self.be().input_events();
            let r = run();
            match &r {
                Err(e) if is_missing_target(e) && self.be().input_events() == sent => last = r,
                _ => {
                    crate::prof::step_done("(wait for the target)".into(), t0.elapsed());
                    return r;
                }
            }
        }
        crate::prof::step_done("(wait for the target)".into(), t0.elapsed());
        last.map_err(|e| match e {
            StepError::Target(m) => StepError::target(format!(
                "{m} (waited {}s for it)",
                crate::textutil::fmt_g(wait)
            )),
            other => other,
        })
    }
}

/// Round 1f (G): a text-view listing without its noise. The page's `Document` row becomes the first
/// line (`page "title" at address`), and unnamed groups (`1 Group ""`) go. The numbers of the rows
/// that stay are unchanged, so press(text=N) still works.
pub(crate) fn tidy_listing(lines: &[String]) -> Vec<String> {
    static DOC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^\d+ Document "(.*)" ="(.*)"$"#).expect("valid")
    });
    static UNNAMED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^\d+ (Group|Pane|Custom|Generic|Section|AXGroup) ""$"#).expect("valid")
    });
    let page = lines.iter().find_map(|l| {
        DOC.captures(l)
            .map(|c| format!("page {} at {}", py_repr_str(&c[1]), &c[2]))
    });
    let mut out = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        if i == 0 && l.starts_with("window ") && page.is_some() {
            continue;
        }
        if DOC.is_match(l) || UNNAMED.is_match(l) {
            continue;
        }
        out.push(l.clone());
    }
    if let Some(p) = page {
        out.insert(0, p);
    }
    out
}

fn py_repr_str(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "'"))
}

/// Round 1g (K): the listing's first line, with ready-to-copy examples built from the page itself
/// (weaker models copy examples and misread prose): `page now. Act: press(text="6") |
/// click_text(text="Add") | fill(params={"Category":"option text"})`.
pub(crate) fn act_line(lines: &[String]) -> String {
    static ROW: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^(\d+) (\w+) "([^"]+)"(.*)$"#).expect("valid")
    });
    // (line index, number, kind, name); disabled rows are no example (round 1h, T3)
    let rows: Vec<(usize, String, String, String)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            ROW.captures(l)
                .filter(|c| !c[4].contains("[disabled]"))
                .map(|c| (i, c[1].to_string(), c[2].to_string(), c[3].to_string()))
        })
        .filter(|(_, _, _, name)| !is_consent_choice(name))
        .collect();
    // round 1h (T2): the page's main content starts at its first line of text (a heading or a
    // paragraph); the links above it are the site's navigation, a poor example
    let main_from = lines
        .iter()
        .position(|l| {
            !ROW.is_match(l)
                && !l.starts_with("page ")
                && !l.starts_with("window ")
                && !l.trim().is_empty()
        })
        .unwrap_or(0);
    let first = |want: &dyn Fn(&str) -> bool| {
        rows.iter()
            .find(|(i, _, k, _)| *i > main_from && want(k))
            .or_else(|| rows.iter().find(|(_, _, k, _)| want(k)))
    };
    let mut acts = Vec::new();
    let clickable = |k: &str| matches!(k, "Button" | "Hyperlink" | "MenuItem" | "TabItem" | "Link");
    if let Some((_, n, _, _)) = first(&clickable) {
        acts.push(format!("press(text=\"{n}\")"));
    }
    if let Some((_, _, _, name)) = first(&|k| k == "Button") {
        acts.push(format!("click_text(text=\"{}\")", name.replace('"', "'")));
    }
    let field = rows.iter().find_map(|(_, _, k, name)| {
        let example = match k.as_str() {
            "Edit" => "\"text\"",
            "ComboBox" => "\"option text\"",
            "CheckBox" | "RadioButton" => "true",
            _ => return None,
        };
        Some(format!(
            "fill(params={{\"{}\":{example}}})",
            name.replace('"', "'")
        ))
    });
    acts.extend(field);
    if acts.is_empty() {
        "page now.".to_string()
    } else {
        format!("page now. Act: {}", acts.join(" | "))
    }
}

/// Round 1h (T1): a consent or cookie banner's choice. The Act line never offers one: the model
/// copies examples, and agreeing is the owner's call.
fn is_consent_choice(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "accept",
        "reject",
        "decline",
        "cookie",
        "consent",
        "allow all",
        "agree to all",
        "got it",
        "manage preferences",
        "privacy settings",
    ]
    .iter()
    .any(|w| n.contains(w))
}

/// Round 1h: the target of a plain `click_text` step (no `until`, no `repeat`), lowercased with its
/// `near`, so identical steps compare equal. `None` for any other step.
fn click_key(step: &Value) -> Option<String> {
    if step_name(step) != "click_text"
        || step.get("until").is_some_and(truthy)
        || step.get("repeat").is_some_and(truthy)
    {
        return None;
    }
    let text = step
        .get("text")
        .and_then(Value::as_str)?
        .trim()
        .to_lowercase();
    if text.is_empty() {
        return None;
    }
    let near = step
        .get("near")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    Some(format!("{text}\u{1}{near}"))
}

/// Round 1h (R3): a batch with 2 or more identical click_text steps in a row gets one line saying
/// the one-step form, with `until` when a later find_text, read_text or wait_for_text step names a
/// text. `None` when the batch has no such run.
fn repeat_click_tip(steps: &[Value]) -> Option<String> {
    let at = steps.windows(2).position(|w| {
        let a = click_key(&w[0]);
        a.is_some() && a == click_key(&w[1])
    })?;
    let text = steps[at].get("text").and_then(Value::as_str)?.trim();
    Some(click_tip(text, until_after(steps, at + 2)))
}

/// The text of the first find_text, read_text or wait_for_text step from `from` on.
fn until_after(steps: &[Value], from: usize) -> Option<&str> {
    steps.get(from..)?.iter().find_map(|s| {
        matches!(step_name(s), "find_text" | "read_text" | "wait_for_text")
            .then(|| s.get("text").and_then(Value::as_str))
            .flatten()
            .map(str::trim)
            .filter(|t| !t.is_empty())
    })
}

/// The R3 tip line for clicking `text` again and again.
fn click_tip(text: &str, until: Option<&str>) -> String {
    match until {
        Some(u) => format!(
            "tip: click_text(text={}, until={}) or repeat=N does this in one step",
            json_str(text),
            json_str(u)
        ),
        None => format!(
            "tip: click_text(text={}, repeat=N) does this in one step",
            json_str(text)
        ),
    }
}

/// Round 1i: the named control a click step hit, from the step and its reply: a plain
/// click_text's text, press's `pressed 5 Button 'Next'`, a pointer click's `(on button 'Next')`.
/// `None` for anything else, or a click on nothing named.
fn clicked_name(step: &Args, note: &str) -> Option<String> {
    static PRESSED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"^(?:pressed|clicked) \d+ \S+ (?:'([^']+)'|"([^"]+)")"#).expect("valid")
    });
    static ON: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"\(on [a-z ]+ (?:'([^']+)'|"([^"]+)")\)"#).expect("valid")
    });
    let pick = |c: regex::Captures<'_>| {
        c.get(1)
            .or_else(|| c.get(2))
            .map(|m| m.as_str().trim().to_string())
            .filter(|n| !n.is_empty())
    };
    match step.get("action").and_then(Value::as_str).unwrap_or("") {
        "click_text" => click_key(&Value::Object(step.clone()))
            .map(|_| super::args::text(step, "text").trim().to_string()),
        "press" => PRESSED.captures(note).and_then(pick),
        a if is_click(Some(&Value::from(a))) => ON
            .captures(note)
            .or_else(|| PRESSED.captures(note))
            .and_then(pick),
        _ => None,
    }
}

/// A text as a JSON string literal, for a copyable example.
fn json_str(s: &str) -> String {
    Value::from(s).to_string()
}
