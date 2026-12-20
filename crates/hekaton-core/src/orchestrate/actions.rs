//! One action. Port of `computer.run`: every branch of the `computer` tool's vocabulary, in the same
//! order, with the same checks before the same input and the same words in the result.
//!
//! The shape of a step: validate the action; for an acting action wait for a person to stop using the
//! mouse and bring the remembered target back; do the action; then (for an acting action) mark the
//! input as ours, prefix the note, and run the step's `expect` check if it has one.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::args::{Args, flag, float_or, get, int_or, is_truthy, text as text_arg, to_int};
use super::error::{StepError, StepResult};
use super::snapshot::WAKE_HINT;
use super::{Ctx, secs};
use crate::actions::{ACTIONS_SORTED, NO_TRAILING_SHOT, is_action, is_excel_read, is_passive};
use crate::backend::{
    ClipboardContent, Element, ElementAction, MouseButton, Point, Role, ScrollDirection,
};
use crate::keys::{
    Key, Platform, is_calc_like, key_from_name, normalize_key_text, parse_key_combo,
};
use crate::textutil::{fmt_g, py_repr, py_value_repr};

/// Shortcuts that put something on the clipboard (`_COPY_COMBOS`).
const COPY_COMBOS: [&str; 3] = ["ctrl+c", "ctrl+x", "ctrl+insert"];

/// A step's result: the note and, when the step produced one, a base64 picture.
pub(crate) type StepOut = (String, Option<String>);

/// Do two element labels read the same? Whitespace runs and the ends do not count.
fn same_label(a: &str, b: &str) -> bool {
    a.split_whitespace().eq(b.split_whitespace())
}

/// `_wait_timeout`: `max(0.1, min(float(timeout or 10), 120.0))`.
fn wait_timeout(args: &Args) -> StepResult<f64> {
    Ok(float_or(args, "timeout", 10.0)?.clamp(0.1, 120.0))
}

fn click_button(name: &str) -> StepResult<MouseButton> {
    match name {
        "left" => Ok(MouseButton::Left),
        "right" => Ok(MouseButton::Right),
        "middle" => Ok(MouseButton::Middle),
        // Python indexed a dict with it: the KeyError's text is the quoted key
        other => Err(StepError::runtime(py_repr(other))),
    }
}

/// Can this action put input events into the OS? Reads and waits cannot; `excel` and the recipe
/// calls reach other things (a workbook; the steps a recipe, loop or if holds, each run through `run`).
fn sends_input(action: &str) -> bool {
    is_action(action)
        && !is_passive(action)
        && !matches!(action, "excel" | "recipe" | "recipe_save" | "loop" | "if")
}

/// How long a `click_text` repeat waits for the page to change after a click (round 1c).
const REPEAT_CHANGE_WAIT_S: f64 = 4.0;

/// How many times a `click_text` looks for a match that is somewhere else at every look, and for
/// how long, before it says that the thing keeps moving.
/// What answers for a match's point (see `Ctx::match_at_point`).
struct AtPoint {
    found: bool,
    named: bool,
    centred: bool,
}

const MOVED_LOOKS: u32 = 12;
const MOVED_REST_S: f64 = 1.2;

impl Ctx<'_> {
    /// Do one action. Returns the result text and, for `screenshot`, `zoom` and the find actions, a
    /// picture. Python `run(args)`.
    pub(crate) fn run(&self, step: &Args) -> StepResult<StepOut> {
        let result = self.run_one(step);
        // 2026-10-30: an unattended Mac run was refused with "a person is using the mouse" and nobody
        // there. The mark that tells the gate "that input was ours" used to run only on the success
        // path of a step, so a step that sent keys or clicks and then failed (and left_mouse_up, and
        // the window restores before a step) left its own input looking like a person's to the next
        // step. Mark on every way out of a step that can send input.
        let action = step
            .get("action")
            .map(|v| crate::textutil::py_str(v).trim().to_string())
            .unwrap_or_default();
        // A refusal or a bad argument (Value, Permission, Target) sent nothing, so it must not hide
        // a real person's input behind a fresh mark; a failed OS call or a missed postcondition did.
        let sent = match &result {
            Ok(_) => true,
            Err(e) => !e.is_validation(),
        };
        // a copy_text that only keeps the value types nothing
        let reads_only = action == "copy_text" && !is_truthy(step, "into");
        if sent && sends_input(&action) && !reads_only {
            self.mark_ours();
        }
        result
    }

    /// One step, with the values `copy_text` kept put in where the step names them.
    fn run_one(&self, step: &Args) -> StepResult<StepOut> {
        let action = match step.get("action") {
            None => String::new(),
            Some(v) => crate::textutil::py_str(v).trim().to_string(),
        };
        if !is_action(&action) {
            return Err(StepError::value(format!(
                "unknown action {}; one of: {}",
                py_repr(&action),
                ACTIONS_SORTED.join(", ")
            )));
        }
        // a named command becomes a key step of this program's own chord (named_keys.rs)
        if action == "shortcut" {
            return self.run_shortcut(step);
        }
        let Some(with) = self.with_kept(step, &action)? else {
            return self.run_step(step, action);
        };
        struct FromPage<'a>(&'a std::sync::atomic::AtomicBool, bool);
        impl Drop for FromPage<'_> {
            fn drop(&mut self) {
                self.0.store(self.1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        let flag = self.o.from_page.as_ref();
        let _reset = FromPage(flag, flag.swap(true, std::sync::atomic::Ordering::Relaxed));
        let opted = is_truthy(step, "allow_irreversible") || is_truthy(step, "allow_destructive");
        self.run_step(&with, action).map_err(|e| match e {
            // the opt-in was taken off this step: say so, the guard's own advice would mislead
            StepError::Permission(m) if opted => StepError::Permission(format!(
                "{m}\nallow_irreversible does not count for a step that uses a value read from the \
                 page: read it, then name the button yourself"
            )),
            other => other,
        })
    }

    fn run_step(&self, step: &Args, action: String) -> StepResult<StepOut> {
        // Releasing input is cleanup: never wait for a person or raise another window first.
        if action == "left_mouse_up" {
            let mut owned = self
                .c
                .owned_mouse
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            self.be().mouse_button(MouseButton::Left, false)?;
            *owned = false;
            return Ok(("left mouse up".into(), None));
        }
        if action != "mouse_move"
            && !is_passive(&action)
            && *self
                .c
                .owned_mouse
                .lock()
                .unwrap_or_else(|error| error.into_inner())
        {
            return Err(StepError::permission(
                "left mouse button is held by this tool; send left_mouse_up before another acting action",
            ));
        }
        if action == "listen" {
            // listening is how the model takes the person's words, so they do not stop it
            self.check_stopped()?;
        } else {
            self.check_cancelled()?;
        }
        if self.o.read_only
            && (!matches!(
                action.as_str(),
                "status"
                    | "listen"
                    | "screenshot"
                    | "zoom"
                    | "read"
                    | "find_text"
                    | "list_windows"
                    | "cursor_position"
                    | "list_files"
                    | "recipe_list"
                    | "clipboard_get"
            ) && !is_excel_read(&action, &text_arg(step, "op"))
                || is_truthy(step, "wake")
                || is_truthy(step, "save_to"))
        {
            return Err(StepError::permission(format!(
                "{}; no actions sent",
                super::many::read_only_reason(&action, &Value::Object(step.clone()))
            )));
        }
        // 2026-10-08: the shortcuts (window, folder) wait for a person themselves, and the recipe
        // actions that are not expanded by the batch loop need no input wait at all.
        match action.as_str() {
            "window" => return self.run_window(step).map(|note| (note, None)),
            "folder" => return self.run_folder(step).map(|note| (note, None)),
            "recipe_list" => return self.recipe_list(),
            "recipe_save" => return self.recipe_save(step),
            "recipe" => return self.recipe_direct(),
            // a rule: its steps run through here one by one, with all of the checks below
            "loop" => return self.run_loop(step),
            "if" => return self.run_if(step),
            // it follows its target and waits for the person itself, press by press
            "chase" => return self.run_chase(step),
            "follow" => return self.run_follow(step),
            // Excel is reached through its own interface, not the screen: no person to wait for,
            // no window to bring back, no picture afterwards.
            "excel" => return self.run_excel(step).map(|note| (note, None)),
            // the person's voice: heard through an ear outside Hekaton, answered with the system's
            "listen" => return self.run_listen(step).map(|note| (note, None)),
            "say" => return self.run_say(step).map(|note| (note, None)),
            _ => {}
        }
        let mut coord: Option<Value> = get(step, "coordinate").cloned();
        let mut text = text_arg(step, "text");
        let mut scroll_amount: Option<i64> = None;
        if action == "scroll" {
            // 2026-09-21 eval: Qwen sent scroll with start_coordinate for the spot and text "10" for
            // the amount; the spot was ignored and "10" failed as a modifier key. Read what it meant.
            if coord.is_none()
                && let Some(sc) = get(step, "start_coordinate")
            {
                coord = Some(sc.clone());
            }
            let t = text.trim();
            if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
                scroll_amount = Some(if is_truthy(step, "scroll_amount") {
                    int_or(step, "scroll_amount", 3)?
                } else {
                    t.parse::<i64>().unwrap_or(3)
                });
                text.clear();
            }
        }
        let acts = !is_passive(&action);
        let mut prefix = String::new();
        if acts {
            self.wait_for_human()?;
            self.check_cancelled()?;
            // press and fill act on the element itself, so their window may stay behind others
            if !matches!(action.as_str(), "press" | "fill" | "goto" | "copy_text") {
                prefix = self.restore_target(matches!(
                    action.as_str(),
                    "key" | "type" | "hold_key" | "read_text"
                ));
            }
            // round 1b item 6: keys while another app is in front (the AI client, say): when the
            // allowlist has one app with one window, act there and say so. A Windows-key combo is
            // refused under an allowlist anyway, so it never raises anything.
            if matches!(action.as_str(), "key" | "type" | "hold_key") {
                let win_combo = action != "type"
                    && matches!(
                        normalize_key_text(&text).split('+').next().unwrap_or(""),
                        "win" | "windows" | "meta"
                    );
                if !win_combo {
                    prefix.push_str(&self.raise_sole_allowed()?);
                }
            }
        }

        let note: String = match action.as_str() {
            "status" => return Ok((self.c.status().to_string(), None)),
            // round 1g (I): screenshot(text=N) / zoom(text=N): a tight picture of listed item N
            "screenshot" | "zoom"
                if !is_truthy(step, "region")
                    && !is_truthy(step, "save_to")
                    && text.trim().parse::<usize>().is_ok() =>
            {
                return self.picture_of_item(step, text.trim());
            }
            "screenshot" => {
                if is_truthy(step, "save_to") {
                    // 2026-10-08: write the picture to a file as well
                    return self.save_screenshot(step);
                }
                self.remember_target();
                let cover = self
                    .cover_note()
                    .map_or_else(String::new, |n| format!("\n{n}"));
                // the picture the model asked for sets the frame later acting calls answer in
                let img = self.screenshot_b64(None)?;
                self.picture_was_asked_for();
                if self.scoped() {
                    // say what the picture is, so the model knows its coordinate space is the window
                    return Ok((
                        format!(
                            "screenshot of {}; {}{cover}",
                            self.scope_name(),
                            self.frame_line()
                        ),
                        Some(img),
                    ));
                }
                return Ok((
                    format!("screenshot; {}{cover}", self.frame_line()),
                    Some(img),
                ));
            }
            "zoom" => {
                // 2026-09-21 h-clockdate: a model sent the box as "coordinate" and got a bare
                // "'NoneType' object is not subscriptable"; the four numbers say what it meant.
                let region_v = get(step, "region").cloned().or_else(|| {
                    coord
                        .as_ref()
                        .filter(|c| matches!(c, Value::Array(a) if a.len() == 4))
                        .cloned()
                });
                let boxed = region_v.as_ref().and_then(super::args::four_numbers);
                let Some(boxed) = boxed else {
                    return Err(StepError::value(
                        "zoom needs region: [x0, y0, x1, y1], the box to magnify, or text=N: a \
                         number from the page listing or read",
                    ));
                };
                // round 1g (J): a region is in the pixels of the last full picture; in text view
                // the model may never have had one, and then the box means nothing
                if self.o.no_picture_view && !self.has_seen_picture() {
                    return Err(StepError::value(
                        "zoom region is in the pixels of the last full picture, and no full picture \
                         was sent in this session. Use zoom with text=N (a number from the page \
                         listing or read) for a picture of that item, or take a screenshot first",
                    ));
                }
                // the box is read in the last picture's frame, whatever shot_long this call sent
                let frame = self.read_scale();
                let region = frame.min_zoom(boxed?);
                let region_f = [
                    f64::from(region[0]),
                    f64::from(region[1]),
                    f64::from(region[2]),
                    f64::from(region[3]),
                ];
                let img = self.zoom_b64(region_f, &frame)?;
                let (sw, sh) = frame.shot_size();
                let last = if self.o.coords == crate::scale::Coords::Norm1000 {
                    "0-1000 of the last full picture".to_string()
                } else {
                    format!("the last full picture ({sw}x{sh})")
                };
                return Ok((
                    format!(
                        "zoomed view, for looking only; coordinates stay in {last}{}",
                        self.zoom_text(region)?
                    ),
                    Some(img),
                ));
            }
            "find_text" => {
                if text.is_empty() {
                    return Err(StepError::value(
                        "find_text needs text: the words to look for, e.g. Developer",
                    ));
                }
                let hidden = flag(step.get("hidden"), false);
                // round 1j (AA): find_text with timeout waits for the text the way wait_for_text
                // does (a value that shows 2 s after a click got an instant miss), then answers as
                // find_text
                if !is_truthy(step, "timeout") {
                    let (note, img) = self.find_text_with(&text, hidden)?;
                    let note = if note.starts_with("no text on screen matches") {
                        format!("{note}. If it is still coming, add timeout=N to wait for it")
                    } else {
                        note
                    };
                    return Ok((note, img));
                }
                let asked = wait_timeout(step)?;
                let timeout = self.fit_wait(asked);
                let mut failure: Option<StepError> = None;
                let (_, took) = self.poll(
                    || match self.locate_text(&text) {
                        Ok(c) if !c.is_empty() => Some(()),
                        Ok(_) => None,
                        Err(e) => {
                            failure = Some(e);
                            Some(())
                        }
                    },
                    timeout,
                    0.3,
                );
                if let Some(e) = failure {
                    return Err(e);
                }
                let (note, img) = self.find_text_with(&text, hidden)?;
                let note = if note.starts_with("no text on screen matches") {
                    format!(
                        "{note} (waited {} s){}",
                        fmt_g(timeout),
                        Ctx::cut_short(asked, timeout)
                    )
                } else if took >= 0.3 {
                    format!("{note} (appeared after {took:.1} s)")
                } else {
                    note
                };
                return Ok((note, img));
            }
            "read_field" => {
                let label = if text.is_empty() {
                    text_arg(step, "label")
                } else {
                    text.clone()
                };
                if label.is_empty() {
                    return Err(StepError::value(
                        "read_field needs text: the field's label, e.g. Email",
                    ));
                }
                if let Some(val) = self.read_field_uia(&label) {
                    return Ok((format!("{label}: {} (uia)", py_repr(&val)), None));
                }
                let (row_note, img) = self.find_text(&label)?;
                return Ok((
                    format!(
                        "no labelled field found via UIA for {}; nearest OCR row:\n{row_note}",
                        py_repr(&label)
                    ),
                    img,
                ));
            }
            "cursor_position" => {
                let p = self.be().cursor_position()?;
                return Ok((format!("cursor at {}", self.pt(p.x, p.y)), None));
            }
            "list_windows" => {
                let mut wins = self.c.window_refs().list(is_truthy(step, "all"))?;
                // 2026-10-29 leads run: under only_apps the list still named every other app's
                // window, the owner's mail title included. Those windows cannot be used anyway, so
                // they are counted, not named.
                let before = wins.len();
                if !self.o.only_apps.is_empty() {
                    wins.retain(|w| self.check_allowed(w.window).is_ok());
                }
                let mut lines = super::refs::format_windows(&wins);
                if wins.len() < before {
                    lines.push(format!(
                        "({} windows of apps outside only_apps not shown)",
                        before - wins.len()
                    ));
                }
                return Ok((lines.join("\n"), None));
            }
            "read" => {
                // UIA first: the window's elements as `N Type "name" [state]`, no picture needed.
                let refs = self.c.window_refs();
                // 2026-10-28: a model wrote read(window="Safari") and silently got the front window.
                let target = if text.is_empty() {
                    text_arg(step, "window")
                } else {
                    text.clone()
                };
                // no window named: the one a read means (see `read_root`), not always the front one
                let meant = self.read_root().filter(|_| target.is_empty());
                let hwnd = match meant.map_or_else(
                    || refs.resolve((!target.is_empty()).then_some(target.as_str())),
                    Ok,
                ) {
                    Ok(h) => h,
                    // 2026-12-07 (round 1b, item 4): `read PRIZE` named no window; the model meant
                    // read_text. Only the plain "no title matches" miss falls back, and only for the
                    // text argument: a wN ref, a pid, an ambiguous title or a `window` that matched
                    // nothing stay errors. read_only keeps the error too (read_text is not a look).
                    Err(StepError::Value(m))
                        if !text.is_empty()
                            && !self.o.read_only
                            && m.starts_with("no window matching ") =>
                    {
                        return self.read_falls_back_to_read_text(step, &text);
                    }
                    Err(e) => return Err(e),
                };
                self.check_allowed(self.root_of(hwnd))?;
                // 2026-10-08 (W10): read is passive, so it no longer raises an occluded Chromium
                // window to wake its accessibility tree unless the caller asked (wake=true);
                // otherwise it says how.
                let wake = flag(step.get("wake"), false);
                let limit = int_or(step, "limit", 40)?;
                let filter = text_arg(step, "filter");
                // a browser's tab strip and toolbar are left out unless asked for (chrome=true)
                let chrome = flag(step.get("chrome"), false);
                let (mut out, hint) =
                    self.do_snapshot(Some(&hwnd.spec()), limit, &filter, false, wake, chrome)?;
                if hint {
                    out.push('\n');
                    out.push_str(WAKE_HINT);
                }
                return Ok((out, None));
            }
            "list_files" => {
                let path = if text.is_empty() {
                    text_arg(step, "path")
                } else {
                    text.clone()
                };
                if path.is_empty() {
                    return Err(StepError::value("list_files needs text: the folder path"));
                }
                let env = self.cfg().env();
                self.check_wait_path_allowed(
                    &super::files::expand_vars(env, &path),
                    "list_files may only list",
                )?;
                let limit = int_or(step, "limit", 20)?;
                let filter = text_arg(step, "filter");
                let out = super::files::do_files(
                    env,
                    &|secs| self.utc_offset(secs),
                    &path,
                    "modified",
                    true,
                    limit,
                    &filter,
                )?;
                return Ok((out, None));
            }
            // a wait that watches: back for the finish, a surprise or no progress (see `live`)
            "wait" if step.get("until").is_some_and(|v| !v.is_null()) => {
                return self.run_watch(step);
            }
            "wait" => {
                self.refuse_wait_after_failure()?;
                // 2026-10-30: wait(duration=60) returned after 12 s because the screen settled. A
                // duration the caller names is waited in full (up to 115 s, inside the 120 s call maximum); the early return on a
                // calm screen is for a wait with no duration, which is "give it a moment".
                let named = is_truthy(step, "duration");
                if named {
                    let d = float_or(step, "duration", 1.0)?.clamp(0.0, 115.0);
                    if let Some(deadline) = self.o.deadline {
                        let left = deadline.saturating_sub(self.clock().now()).as_secs_f64();
                        if d > left {
                            return Err(StepError::value(format!(
                                "wait of {}s is longer than the {left:.0}s left in this call; pass \
                                 budget_ms (up to 120000) to wait that long",
                                fmt_g(d)
                            )));
                        }
                    }
                    let began = self.now();
                    self.sleep_checked(d)?;
                    // after a long one, what the screen did meanwhile, when somebody watched
                    let story = if d >= 2.0 {
                        self.meanwhile(began)
                    } else {
                        String::new()
                    };
                    format!("waited {d:.1}s (asked {}s){story}", fmt_g(d))
                } else {
                    // `timeout` without a duration: until the screen settles, at most that long.
                    // 2026-12-19 (Slay the Spire, Talk): 173 waits the model wrote itself took 364 s,
                    // and most screens had been still for seconds when they ended.
                    let d = if is_truthy(step, "timeout") {
                        let left = self.o.deadline.map_or(115.0, |deadline| {
                            deadline.saturating_sub(self.clock().now()).as_secs_f64()
                        });
                        float_or(step, "timeout", 1.0)?.clamp(0.1, 115.0_f64.min(left.max(0.1)))
                    } else {
                        1.0
                    };
                    // Wait for the animation instead of the clock: return once the screen settles,
                    // after at least 40% of the time (of the first second). In a first Gemini run, 56% of all acting time
                    // was waits it added itself (66 of 117 s).
                    // ... unless the next step acts blind: then a calm screen may only mean the app
                    // has not started drawing what comes next, so the full time is waited.
                    let blind_next = self
                        .o
                        .input_follows
                        .load(std::sync::atomic::Ordering::Relaxed);
                    let took = if !blind_next {
                        self.settle(Some(d), 0.4 * d.min(1.0), 2)?
                    } else {
                        self.sleep(d);
                        d
                    };
                    format!("waited {took:.1}s (asked {}s, screen settled)", fmt_g(d))
                }
            }
            "read_text" => {
                // Sends select-all / copy only when the app exposes no text to UIA, so it is an
                // acting step.
                let limit = int_or(step, "limit", 30)?.clamp(1, 400) as usize;
                // 2026-10-30: `filter` is the same words as read's, so it is taken here when text is empty
                let query = if text.is_empty() {
                    text_arg(step, "filter")
                } else {
                    text.clone()
                };
                self.read_text_lines(
                    &query,
                    &text_arg(step, "window"),
                    limit,
                    flag(step.get("hidden"), false),
                )?
            }
            "file_dialog" => {
                if text.is_empty() {
                    return Err(StepError::value(
                        "file_dialog needs text: the full file path",
                    ));
                }
                self.file_dialog(&text)?
            }
            "open_app" => {
                if text.is_empty() {
                    return Err(StepError::value(
                        "open_app needs text: the app name, e.g. Notepad",
                    ));
                }
                let text = super::open::repair_escapes(&text, &|p| Path::new(p).is_file());
                let is_url = super::shortcuts::is_url(&text);
                let browser = text_arg(step, "browser");
                // a URL sent to a named browser is checked as that browser; otherwise as the URL
                self.check_launch_allowed(if is_url && !browser.trim().is_empty() {
                    &browser
                } else {
                    &text
                })?;
                // 0.5.0: the owner's block_local_files and block_dev_tools (both off by default)
                self.owner_address_rules(&text, is_url || !browser.trim().is_empty())?;
                let mut note = if is_url {
                    // 2026-10-08: a web address starts the default browser and waits for its window;
                    // the old route waited for a NEW window and failed when the browser just added a
                    // tab. 2026-10-30: `browser` names another one (the one holding the session).
                    self.open_url_in(&text, 8.0, Some(browser.as_str()))?
                } else {
                    // A plain name that matches an open window's title focuses that window
                    // (2026-09-21: Search Console open in a browser as "Overview - Brave" sat behind
                    // the terminal and open_app "Overview" tried to launch a program called
                    // Overview; the model had no way to reach it).
                    let is_program = !super::guard::real_launch_target(text.to_lowercase().trim())
                        .0
                        .is_empty();
                    let win = if is_program {
                        None
                    } else {
                        self.window_titled(&text)
                    };
                    if let Some(w) = win {
                        self.raise(w.window)?;
                        format!("focused existing window {}", py_repr(&w.title))
                    } else {
                        // `new_window: true` (or `reuse: false`) launches another instance instead of
                        // focusing a running one
                        let reuse =
                            flag(step.get("reuse"), true) && !flag(step.get("new_window"), false);
                        self.do_open(&text, 8.0, true, reuse)?
                    }
                };
                if flag(step.get("blank"), false) {
                    // the front document must end up blank, or the step fails before anything is typed
                    let verdict = self.ensure_blank_document()?;
                    note = format!("{note}; {verdict}");
                }
                self.remember_target();
                note
            }
            "clipboard_get" => {
                let val = self.be().clipboard_text()?;
                format!(
                    "clipboard ({} chars): {}",
                    val.chars().count(),
                    py_repr(&val)
                )
            }
            "clipboard_set" => {
                if text.is_empty() {
                    return Err(StepError::value("clipboard_set needs text"));
                }
                self.check_outgoing(step, &text)?;
                let n = text.chars().count();
                let cap = self.cfg().clip_max();
                if n as i64 > cap {
                    return Err(StepError::value(format!(
                        "clipboard_set text is {n} chars, over the {cap}-char cap"
                    )));
                }
                self.be().set_clipboard_text(&text)?;
                format!("clipboard set to {n} chars")
            }
            "wait_for_text" => {
                self.refuse_wait_after_failure()?;
                if text.is_empty() {
                    return Err(StepError::value(
                        "wait_for_text needs text: the words to wait for",
                    ));
                }
                let asked = wait_timeout(step)?;
                let timeout = self.fit_wait(asked);
                let wait_began = self.now();
                // new_only: what matches now was there before the wait began (the page's own
                // instructions); only a match that was not, or one in another window, counts
                let new_only = flag(step.get("new_only"), false);
                let (start_fg, before) = if new_only {
                    (self.read_root(), self.locate_text(&text)?)
                } else {
                    (None, Vec::new())
                };
                let mut failure: Option<StepError> = None;
                let (found, took) = self.poll(
                    || match self.locate_text(&text) {
                        Ok(c) if new_only => {
                            let c = if self.read_root() == start_fg {
                                super::find::new_since(&before, c)
                            } else {
                                c
                            };
                            (!c.is_empty()).then_some(c)
                        }
                        Ok(c) if !c.is_empty() => Some(c),
                        Ok(_) => None,
                        Err(e) => {
                            failure = Some(e);
                            Some(Vec::new())
                        }
                    },
                    timeout,
                    0.3,
                );
                if let Some(e) = failure {
                    return Err(e);
                }
                match found {
                    Some(c) => {
                        // 2026-12-07 (round 1b, item 10): say what was found, so the model needs no
                        // second call to read the value
                        let (lines, hidden) = self.matched_lines(&text, &c);
                        let quoted = match lines.as_slice() {
                            [] => String::new(),
                            [one] => format!(": {}", py_repr(one)),
                            many => {
                                let rows: Vec<String> =
                                    many.iter().map(|l| format!("  {}", py_repr(l))).collect();
                                format!(":\n{}", rows.join("\n"))
                            }
                        };
                        let hidden = if hidden > 0 {
                            format!(
                                " ({hidden} matching line{} hidden from view, not quoted)",
                                if hidden == 1 { "" } else { "s" }
                            )
                        } else {
                            String::new()
                        };
                        format!(
                            "wait_for_text: {} appeared after {took:.1}s ({}{}){quoted}{hidden}",
                            py_repr(&text),
                            c[0].source,
                            if new_only { ", new" } else { "" }
                        )
                    }
                    None if new_only => format!(
                        "wait_for_text: no new {} appeared within {}s{} ({} already on screen when the wait began)",
                        py_repr(&text),
                        fmt_g(timeout),
                        Ctx::cut_short(asked, timeout),
                        before.len()
                    ),
                    None => format!(
                        "wait_for_text: {} did not appear within {}s{}{}{}",
                        py_repr(&text),
                        fmt_g(timeout),
                        Ctx::cut_short(asked, timeout),
                        self.meanwhile(wait_began),
                        self.text_rows_now()
                    ),
                }
            }
            "wait_for_file" => {
                let path = if text.is_empty() {
                    text_arg(step, "path")
                } else {
                    text.clone()
                };
                if path.is_empty() {
                    return Err(StepError::value(
                        "wait_for_file needs text: the file path to watch for",
                    ));
                }
                self.check_wait_path_allowed(&path, "wait_for_file may only watch")?;
                let asked = wait_timeout(step)?;
                let timeout = self.fit_wait(asked);
                let (found, took) =
                    self.poll(|| Path::new(&path).exists().then_some(()), timeout, 0.05);
                if found.is_some() {
                    format!("wait_for_file: {path} appeared after {took:.1}s")
                } else {
                    format!(
                        "wait_for_file: {path} did not appear within {}s{}",
                        fmt_g(timeout),
                        Ctx::cut_short(asked, timeout)
                    )
                }
            }
            // round 1f (H): left_click text="New task" with no coordinate failed as an unknown
            // modifier; a click whose text is no modifier and that has no point is a click_text
            "left_click" | "right_click" | "double_click"
                if coord.is_none()
                    && get(step, "at").is_none()
                    && !text.trim().is_empty()
                    && (text.trim().parse::<usize>().is_ok()
                        || crate::keys::parse_modifiers(&text, Platform::current()).is_err()) =>
            {
                // round 1g (L): a listing number clicks that item
                if action == "left_click" && text.trim().parse::<usize>().is_ok() {
                    let note = self.press_ref(step, text.trim())?;
                    if acts {
                        self.mark_ours();
                    }
                    return Ok((format!("{prefix}{note}"), None));
                }
                let mut s = step.clone();
                if action == "right_click" {
                    s.insert("button".into(), Value::from("right"));
                }
                if action == "double_click" {
                    s.insert("double".into(), Value::Bool(true));
                }
                self.click_text(&s, text.trim())?
            }
            "click_text" => self.click_text(step, &text)?,
            "press" => self.press_ref(step, &text)?,
            "fill" => self.fill(step)?,
            "copy_text" => self.copy_text(step, &text)?,
            "replace_word" => self.replace_word(step, &text)?,
            "goto" => self.goto(step, &text)?,
            "type" | "key" | "hold_key" => self.keyboard(step, &action, &text)?,
            _ => self.pointer(
                step,
                &action,
                coord.as_ref(),
                &text,
                scroll_amount,
                &mut prefix,
            )?,
        };
        if acts {
            self.mark_ours();
        }
        let mut note = format!("{prefix}{note}");
        if let Some(expect) = step.get("expect").filter(|v| crate::config::truthy(v)) {
            self.settle(Some(0.6), 0.1, 2)?;
            if let Some(reason) = self.check_expect_result(expect)? {
                return Err(StepError::expectation(format!(
                    "{note}; expect: FAIL ({reason})"
                )));
            }
            note.push_str("; expect: PASS");
        }
        Ok((note, None))
    }

    /// `read` with text that is no window's title: what `read_text` with the same text does, in the
    /// window in front (and `only_apps` exactly as `read_text` honours it), under one line that says
    /// so. read_text may press select-all and copy, so it first waits for the person to stop using
    /// the mouse and brings the remembered window back, as the read_text action does.
    fn read_falls_back_to_read_text(&self, step: &Args, text: &str) -> StepResult<StepOut> {
        self.wait_for_human()?;
        self.check_cancelled()?;
        let prefix = self.restore_target(true);
        let limit = int_or(step, "limit", 30)?.clamp(1, 400) as usize;
        let body = self.read_text_lines(text, "", limit, flag(step.get("hidden"), false))?;
        self.mark_ours();
        Ok((
            format!(
                "{prefix}no window titled \"{}\"; searched the page text instead:\n{body}",
                text.trim()
            ),
            None,
        ))
    }

    /// The local zone's offset from UTC at a Unix time, for the `list_files` stamps. A backend that
    /// cannot say reads as UTC.
    pub(crate) fn utc_offset(&self, unix_secs: i64) -> i32 {
        self.be().local_utc_offset(unix_secs).unwrap_or(0)
    }

    // ------------------------------------------------------------------ text-targeted clicks

    /// `click_text`. With `repeat` N it clicks the match up to N times (clamped like `key`'s repeat,
    /// 1 to 100), finding it again, and scrolling it into view again, before each click. A "Load
    /// more" button that moves down the page as items appear is the case: `click_text "Load more"`
    /// with `repeat: 10`.
    ///
    /// Round 1c (live load-more run, 2026-12-07): between clicks it waits until the page has changed
    /// (a second click before the first fetch returns loads the same page twice), and stops, saying
    /// so, when a click changed nothing. It says the text is "gone" only when the window's whole
    /// element tree (off-screen part included) has no such element; otherwise it says it could not
    /// bring it on screen.
    fn click_text(&self, step: &Args, text: &str) -> StepResult<String> {
        if text.is_empty() {
            return Err(StepError::value(
                "click_text needs text: the words to click",
            ));
        }
        // round 1d: `until` = keep clicking until this text is anywhere in the page (not only on
        // screen), e.g. click_text "Next" until "Morgan Vex"; repeat then defaults to 20
        let until = text_arg(step, "until").trim().to_string();
        let default_reps = if until.is_empty() { 1 } else { 20 };
        let reps = int_or(step, "repeat", default_reps)?.clamp(1, 100) as u32;
        if !until.is_empty() {
            // round 1i (X): the MCP front door always sends repeat=1, so an until call clicked once
            // and stopped without a reason; one click "until" something is no until at all
            let reps = if reps <= 1 { 20 } else { reps };
            return self.click_until(step, text, &until, reps);
        }
        let mut done = 0u32;
        let mut first: Option<String> = None;
        let mut last = String::new();
        let mut end: Option<String> = None;
        let mut before = 0u64;
        let mut reached: Option<String> = None;
        for i in 0..reps {
            if i > 0 {
                // let what the click did (new items, a moved button) finish before looking again
                let t0 = std::time::Instant::now();
                self.settle(Some(0.6), 0.1, 2)?;
                crate::prof::step_done("(click_text repeat: settle)".into(), t0.elapsed());
                // round 1d order: the until text first, then whether the text is still in the page
                // at all ("Load more" turned "No more" = done, no wait), and only then wait for the
                // page to change while the text is still there
                if !until.is_empty()
                    && let Some(line) = self.page_line_with(&until)
                {
                    reached = Some(line);
                    break;
                }
                let t0 = std::time::Instant::now();
                let (all, _) = self.match_census(text);
                crate::prof::step_done("(click_text repeat: census)".into(), t0.elapsed());
                if all == 0 {
                    end = Some("it is gone now".to_string());
                    break;
                }
                let t0 = std::time::Instant::now();
                let changed = self.wait_page_change(before, REPEAT_CHANGE_WAIT_S)?;
                crate::prof::step_done("(click_text repeat: change)".into(), t0.elapsed());
                if !changed {
                    end = Some(format!(
                        "the page did not change within {REPEAT_CHANGE_WAIT_S:.0} s after click {done}, so it stopped"
                    ));
                    break;
                }
            } else if !until.is_empty()
                && let Some(line) = self.page_line_with(&until)
            {
                reached = Some(line);
                break;
            }
            let c = match self.click_text_target(step, text, i == 0)? {
                Ok(c) => c,
                Err(scrolled) => {
                    let (all, off) = self.match_census(text);
                    end = Some(if all == 0 {
                        "it is gone now".to_string()
                    } else {
                        format!(
                            "after that it was in the page ({all} match, {off} off screen) but not on \
                             screen after {scrolled} scroll steps; scroll to it or click it by coordinate"
                        )
                    });
                    break;
                }
            };
            self.let_a_browser_box_wake(&c)?;
            before = self.page_signature();
            let from_list = c.source == "open list" && done == 0;
            let c = self.press_where_it_is(step, text, c)?;
            done += 1;
            if first.is_none() {
                first = Some(c.label.clone());
            }
            last = format!(
                "clicked {} ({}) at {}",
                py_repr(&c.label),
                c.source,
                self.pt(c.x, c.y)
            );
            if from_list {
                last.push_str(&self.take_from_open_list(&c, text, &last)?);
            }
        }
        let label = py_repr(&first.clone().unwrap_or_else(|| text.to_string()));
        let times = if done == 1 { "time" } else { "times" };
        if !until.is_empty() {
            let u = py_repr(&until);
            return Ok(match reached {
                Some(line) => {
                    format!("clicked {label} {done} {times}; {u} is in the page now: {line}")
                }
                None => {
                    // the last click may have brought it: one more look after it settled, also
                    // when the button is gone now (round 1f: the last page holds the text)
                    self.settle(Some(0.6), 0.1, 2)?;
                    match (done > 0).then(|| self.page_line_with(&until)).flatten() {
                        Some(line) => {
                            format!(
                                "clicked {label} {done} {times}; {u} is in the page now: {line}"
                            )
                        }
                        None => format!(
                            "clicked {label} {done} {times}; {u} is not in the page{}",
                            end.map(|why| format!(" ({why})")).unwrap_or_default()
                        ),
                    }
                }
            });
        }
        if reps == 1 {
            return Ok(last);
        }
        Ok(match end {
            Some(why) => format!("clicked {label} {done} {times}; {why}"),
            None => format!(
                "clicked {label} {done} {times}; {}",
                last.replacen("clicked ", "last: ", 1)
            ),
        })
    }

    /// Round 1i (X): `click_text` with `until`. The live run clicked past page 7 (where the text
    /// was) to page 8: the change check after a click was met by a late change from the action
    /// before (a cookie banner going away), so the text was tested on the page from one click
    /// earlier. Now: a page still changing settles first; the text is looked for before every
    /// click; after a click the page must differ from a reading taken just before THAT click, then
    /// hold still a moment, before the text is tested. Any stop but "found" says why, and where
    /// the page ended.
    fn click_until(&self, step: &Args, text: &str, until: &str, reps: u32) -> StepResult<String> {
        let u = py_repr(until);
        let mut done = 0u32;
        let mut first: Option<String> = None;
        let found = |done: u32, first: &Option<String>, line: String| {
            let label = py_repr(first.as_deref().unwrap_or(text));
            let times = if done == 1 { "time" } else { "times" };
            format!("clicked {label} {done} {times}; {u} is in the page now: {line}")
        };
        // round 1j (Z): every wait polls fast and ends as soon as the page holds still; profile=true
        // shows each part of each click
        let prof = |what: &str, t: std::time::Instant| {
            crate::prof::step_done(format!("(until: {what})"), t.elapsed());
        };
        let t = std::time::Instant::now();
        let mut still = self.wait_still(self.page_signature(), 1.5)?;
        prof("page still before the first look", t);
        let why = loop {
            let t = std::time::Instant::now();
            let line = self.page_line_with(until);
            prof("look for the text", t);
            if let Some(line) = line {
                return Ok(found(done, &first, line));
            }
            if done >= reps {
                break format!("stopped at the limit of {reps} clicks; repeat=N raises it");
            }
            let t = std::time::Instant::now();
            let target = self.click_text_target(step, text, done == 0);
            prof("find the button", t);
            let c = match target? {
                Ok(c) => c,
                Err(scrolled) => {
                    let (all, off) = self.match_census(text);
                    break if all == 0 {
                        format!("{} is gone now", py_repr(text))
                    } else {
                        format!(
                            "{} is in the page ({all} match, {off} off screen) but not on screen \
                             after {scrolled} scroll steps",
                            py_repr(text)
                        )
                    };
                }
            };
            // the page may have landed while the button was looked up: look again only when it
            // differs from the page the text was just looked for in
            let before = self.page_signature();
            if done > 0
                && before != still
                && let Some(line) = self.page_line_with(until)
            {
                return Ok(found(done, &first, line));
            }
            let t = std::time::Instant::now();
            self.click_cand(step, &c)?;
            prof(&format!("click {}", done + 1), t);
            done += 1;
            first.get_or_insert_with(|| c.label.clone());
            let t = std::time::Instant::now();
            let changed = self.wait_page_change_sig(before, REPEAT_CHANGE_WAIT_S, 0.05)?;
            prof("page changed", t);
            if let Some(sig) = changed {
                let t = std::time::Instant::now();
                still = self.wait_still(sig, 2.0)?;
                prof("page still", t);
            }
            if changed.is_none() {
                if let Some(line) = self.page_line_with(until) {
                    return Ok(found(done, &first, line));
                }
                break format!(
                    "the page did not change within {REPEAT_CHANGE_WAIT_S:.0} s after click {done}"
                );
            }
        };
        let label = py_repr(first.as_deref().unwrap_or(text));
        let times = if done == 1 { "time" } else { "times" };
        let rows = self.text_rows_now();
        let rows = if rows.is_empty() {
            String::new()
        } else {
            rows.replacen(
                "; the window shows now:",
                "; it ended on a page showing:",
                1,
            )
        };
        Ok(format!(
            "clicked {label} {done} {times}; {u} is not in the page ({why}){rows}"
        ))
    }

    /// Round 1j (Z): wait until the front window's page holds still: a reading about 0.1 s after
    /// `last` (a reading just taken) that is the same, up to `max_s`. Returns the last reading.
    /// Round 1i read twice 0.2 s apart; a page that lands in 0.1 to 0.3 s spent 0.8 to 1 s a click.
    fn wait_still(&self, mut last: u64, max_s: f64) -> StepResult<u64> {
        let end = self.now() + max_s;
        loop {
            self.sleep_checked(0.1)?;
            let now = self.page_signature();
            if now == last || self.now() >= end {
                return Ok(now);
            }
            last = now;
        }
    }

    /// The first line of the front window's whole text (document text, else every element's name,
    /// off-screen part included) that holds `query`, cut around the match. Text a person cannot see
    /// does not count.
    pub(super) fn page_line_with(&self, query: &str) -> Option<String> {
        let q = query.trim().to_lowercase();
        // the questions every reply that quotes a window's text asks first
        let root = self.read_root().filter(|r| {
            self.text_allowed(*r)
                && self.check_allowed(*r).is_ok()
                && self.check_not_protected(*r).is_ok()
                && self.refuse_host(*r).is_ok()
        })?;
        let terms = vec![query.trim().to_string()];
        let set = self.hidden_set(root);
        let text = self.doc_text_uia(root);
        let from_doc = text
            .replace("\r\n", "\n")
            .split(['\n', '\r'])
            .map(str::trim)
            .find(|l| l.to_lowercase().contains(&q) && set.hides(l, None).is_none())
            .map(str::to_string);
        let line = from_doc.or_else(|| {
            self.uia_elements_all(Some(root))
                .into_iter()
                .filter(|e| !e.chrome)
                .map(|e| e.name)
                .find(|n| n.to_lowercase().contains(&q) && set.hides(n, None).is_none())
        })?;
        Some(py_repr(&crate::textutil::around_match(
            &line,
            &terms,
            super::find::QUOTE_CHARS,
        )))
    }

    /// Round 1d: after a `wait_for_text` timeout, the text rows the front window shows now (at most
    /// 8, about 400 characters, the hidden-text judgement applied), so the model sees the page's
    /// state without another call. Empty when the window cannot be read or shows no text.
    fn text_rows_now(&self) -> String {
        let Some(root) = self.read_root().filter(|r| self.text_allowed(*r)) else {
            return String::new();
        };
        if self.check_allowed(root).is_err() || self.check_not_protected(root).is_err() {
            return String::new();
        }
        let Some(elems) = self.static_text_elems(root) else {
            return String::new();
        };
        let lines = super::snapshot::join_inline(&self.visible_static(root, elems));
        if lines.is_empty() {
            return String::new();
        }
        let rows: Vec<String> = super::many::new_text_notes(&lines)
            .into_iter()
            .map(|l| l.replacen("new text: ", "  ", 1))
            .collect();
        format!("; the window shows now:\n{}", rows.join("\n"))
    }

    /// Round 1e, text view: the front window's page as `read` lists it (numbered controls with
    /// kind, label and value, then its text lines; the browser's own tabs and toolbar left out),
    /// cut to about 2,500 characters. The numbers work with press(text=N). `None` when the window
    /// may not be read or lists nothing.
    pub(crate) fn page_listing(&self) -> Option<String> {
        let t0 = std::time::Instant::now();
        let root = self.read_root().filter(|r| self.text_allowed(*r))?;
        if self.check_allowed(root).is_err() || self.check_not_protected(root).is_err() {
            return None;
        }
        let (text, _) = self
            .do_snapshot(Some(&root.spec()), 60, "", false, false, false)
            .ok()?;
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        crate::prof::step_done("(text view: page listing)".into(), t0.elapsed());
        if lines.len() < 2 {
            return None;
        }
        let lines = super::many::cap_listing(&super::many::tidy_listing(&lines));
        Some(format!(
            "{}\n{}",
            super::many::act_line(&lines),
            lines.join("\n")
        ))
    }

    /// Round 1g (I): a tight picture of item `n` of the last listing or read (an image, a canvas, a
    /// field), a few pixels of margin around its box as it is now. Small pictures are read fast by
    /// local models (about 4 s for 7 KB against 10 s for 28 KB).
    fn picture_of_item(&self, step: &Args, n: &str) -> StepResult<StepOut> {
        let n: usize = n
            .parse()
            .map_err(|_| StepError::value("text must be a number"))?;
        let window = text_arg(step, "window");
        let scoped = if window.is_empty() {
            None
        } else {
            Some(self.c.window_refs().resolve(Some(window.as_str()))?)
        };
        let Some(el) = self.c.element_refs().get(n, scoped) else {
            return Err(StepError::target(format!(
                "no item {n} in the last listing or read; read the window first"
            )));
        };
        let rect = self
            .be()
            .element(&el.id)
            .ok()
            .and_then(|e| e.rect)
            .or(el.rect)
            .filter(|r| r.width() > 0 && r.height() > 0)
            .ok_or_else(|| StepError::target(format!("item {n} has no box on screen")))?;
        let d = self.display_rect();
        let pad = 6;
        let a = self
            .scale()
            .from_screen((rect.left - pad).max(d.left), (rect.top - pad).max(d.top));
        let b = self.scale().from_screen(
            (rect.right + pad).min(d.left + d.width() - 1),
            (rect.bottom + pad).min(d.top + d.height() - 1),
        );
        if a[0] >= b[0] || a[1] >= b[1] {
            return Err(StepError::target(format!(
                "item {n} {} is not on screen now; scroll to it first",
                py_repr(&el.name)
            )));
        }
        let frame = self.scale();
        let region = frame.min_zoom([
            f64::from(a[0]),
            f64::from(a[1]),
            f64::from(b[0]),
            f64::from(b[1]),
        ]);
        let img = self.zoom_b64(
            [
                f64::from(region[0]),
                f64::from(region[1]),
                f64::from(region[2]),
                f64::from(region[3]),
            ],
            &frame,
        )?;
        Ok((
            format!(
                "picture of item {n} {} {}, for looking only (no click points in it)",
                el.native_role.trim_end_matches("Control"),
                py_repr(&el.name)
            ),
            Some(img),
        ))
    }

    /// The on-screen control of the front window whose current value holds `text` (an exact value
    /// first), as a click candidate. Round 1g (K).
    fn control_by_value(&self, text: &str) -> Option<super::find::Cand> {
        let q = text.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }
        let root = self.read_root().filter(|r| self.text_allowed(*r))?;
        let win = self.capture_rect(root)?;
        let mut limits = crate::backend::TreeLimits::snapshot(300);
        limits.wake = crate::backend::WakePolicy::Never;
        let tree = self.be().element_tree(root, &limits).ok()?;
        let n = tree.web_items.unwrap_or(tree.root.children.len());
        let page = &tree.root.children[..n.min(tree.root.children.len())];
        let value_of = |e: &crate::backend::Element| {
            e.value.as_deref().map(|v| {
                v.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase()
            })
        };
        let on_screen = |e: &&crate::backend::Element| {
            e.rect.is_some_and(|r| win.contains(r.center())) && e.is_interactive()
        };
        let e = page
            .iter()
            .filter(on_screen)
            .find(|e| value_of(e).is_some_and(|v| v == q))
            .or_else(|| {
                page.iter()
                    .filter(on_screen)
                    .find(|e| value_of(e).is_some_and(|v| v.contains(&q)))
            })?;
        let c = e.rect?.center();
        Some(super::find::Cand {
            x: c.x,
            y: c.y,
            source: "uia value",
            label: if e.name.trim().is_empty() {
                e.value.clone().unwrap_or_default()
            } else {
                e.name.clone()
            },
            actionable: true,
            editable: e.role == crate::backend::Role::Edit,
            chrome: false,
        })
    }

    /// Has a full picture (a screenshot or an acting call's picture) been sent in this session?
    fn has_seen_picture(&self) -> bool {
        self.c.mem().last_frame.is_some()
    }

    /// Poll every `poll_s` until the front window's page differs from `before`; the new reading, or
    /// `None` after `max_s`.
    fn wait_page_change_sig(
        &self,
        before: u64,
        max_s: f64,
        poll_s: f64,
    ) -> StepResult<Option<u64>> {
        let end = self.now() + max_s;
        loop {
            let now = self.page_signature();
            if now != before {
                return Ok(Some(now));
            }
            if self.now() >= end {
                return Ok(None);
            }
            self.sleep_checked(poll_s)?;
        }
    }

    /// Poll the front window until its on-screen elements differ from `before`, up to `max_s`.
    fn wait_page_change(&self, before: u64, max_s: f64) -> StepResult<bool> {
        let end = self.now() + max_s;
        loop {
            if self.page_signature() != before {
                return Ok(true);
            }
            if self.now() >= end {
                return Ok(false);
            }
            self.sleep_checked(0.15)?;
        }
    }

    /// The match `click_text` should press: scrolled into view first when the tree has it off
    /// screen. `Ok(Err(scroll_steps))` only on a repeat round (`first` false) when no match could be
    /// brought on screen; the first round errors instead, so a wrong word is never a quiet success.
    /// After a click on an item the open-list route found: a list that closed took the item. One
    /// that is still open, still showing it, only highlighted it, as TurboCASH's account list does
    /// once letters have filtered it (on screen 2026-12-20: the row kept "T Empty" until an Enter).
    /// A person presses Enter there; so does this, once, through the same checks as any key.
    fn take_from_open_list(
        &self,
        c: &super::find::Cand,
        query: &str,
        done: &str,
    ) -> StepResult<String> {
        let at = Point::new(c.x, c.y);
        let open = |me: &Self| me.open_lists().into_iter().any(|r| r.contains(at));
        self.settle(Some(0.4), 0.05, 2)?;
        if !open(self) {
            return Ok(String::new());
        }
        let q = query.trim().to_lowercase();
        let shown = super::find::ocr_cands_in(self.ocr_display().as_ref(), &q)
            .iter()
            .any(|h| {
                self.open_lists()
                    .iter()
                    .any(|r| r.contains(Point::new(h.x, h.y)))
            });
        if !shown {
            return Ok("; the list stayed open without it in view, so no Enter".into());
        }
        self.input_guard()?;
        self.check_cancelled()?;
        self.ask_about_key("enter", Some(done))?;
        self.send_combo("enter", 1)?;
        self.mark_ours();
        self.settle(Some(0.4), 0.05, 2)?;
        Ok(if open(self) {
            "; the list stayed open with it highlighted, and still after one Enter: check the field"
                .into()
        } else {
            "; the list stayed open with it highlighted, so Enter took it and the list closed"
                .into()
        })
    }

    fn click_text_target(
        &self,
        step: &Args,
        text: &str,
        first: bool,
    ) -> StepResult<Result<super::find::Cand, u32>> {
        let mut cands = self.locate_click_text(text)?;
        let mut scrolled = 0;
        // a list that is open with it out of view: the list's own keys, not the wheel (2026-12-20).
        // First, before the whole-tree reads below: on screen those took 7 s of a 7.3 s search.
        let mut paged = String::new();
        if cands.is_empty() && !self.open_lists().is_empty() {
            let (found, how) = self.seek_in_open_list(text)?;
            cands = found;
            paged = how;
        }
        // round 1g (K): a dropdown listed as `ComboBox "Category" ="Select a category..."` was
        // clicked by its value; no label matched. A control whose current value holds the text counts.
        if cands.is_empty()
            && let Some(c) = self.control_by_value(text)
        {
            cands.push(c);
        }
        if cands.is_empty()
            && let Some(dir) = self.offscreen_direction(text)
        {
            // its own container first: the wheel only turns what is under the window's middle
            if self.bring_into_view(text)? {
                cands = self.locate_click_text(text)?;
            }
            if cands.is_empty() && self.open_lists().is_empty() {
                let (found, steps) = self.scroll_to_text(text, dir)?;
                cands = found;
                scrolled = steps;
            }
        }
        if cands.is_empty() && paged.is_empty() {
            let (found, how) = self.seek_in_open_list(text)?;
            cands = found;
            paged = how;
        }
        if cands.is_empty() {
            if !first {
                return Ok(Err(scrolled));
            }
            if !paged.is_empty() {
                return Err(StepError::target(format!(
                    "{} is not in the open list: {paged}{}",
                    py_repr(text),
                    self.closest_names(text)
                )));
            }
            let (all, off) = self.match_census(text);
            let tried = if scrolled > 0 {
                format!(
                    "; it exists but stayed off screen after {scrolled} scroll steps, so scroll to it yourself"
                )
            } else {
                String::new()
            };
            // what the page's whole tree holds, so a live miss says why (round 1c)
            let census = if all > 0 {
                format!(
                    " (page tree: {all} matching elements, {off} off screen; {scrolled} scroll steps)"
                )
            } else {
                String::new()
            };
            return Err(StepError::target(format!(
                "no text on screen matches {} (tried UIA then OCR); zoom or find_text first to see \
                 what is actually there{tried}{census}{}",
                py_repr(text),
                self.closest_names(text)
            )));
        }
        // round 1h (Q): near = a text of the same row; the match closest to it wins, nth is ignored
        let near = text_arg(step, "near").trim().to_string();
        if !near.is_empty() {
            return self.pick_near(&cands, text, &near).map(Ok);
        }
        let nth_arg = get(step, "nth");
        // an open list in front holds the one meant, not the same words in the page behind it
        if nth_arg.is_none() && cands.len() > 1 {
            let lists = self.open_lists();
            let inside =
                |c: &super::find::Cand| lists.iter().any(|r| r.contains(Point::new(c.x, c.y)));
            if cands.iter().filter(|c| inside(c)).count() == 1 {
                cands.retain(|c| inside(c));
            }
        }
        // no nth: controls beat static text, and only several controls stay ambiguous
        let typing = self.o.types_next.load(std::sync::atomic::Ordering::Relaxed);
        let choices = super::find::click_choices(&cands, text, typing);
        if nth_arg.is_none() && choices.len() > 1 {
            let shown: Vec<usize> = choices.iter().take(8).copied().collect();
            // matches with one and the same label are told apart by what stands beside each
            let alike = shown
                .iter()
                .all(|&i| cands[i].label.eq_ignore_ascii_case(&cands[shown[0]].label));
            let rows = if alike {
                let spots: Vec<Point> = shown
                    .iter()
                    .map(|&i| Point {
                        x: cands[i].x,
                        y: cands[i].y,
                    })
                    .collect();
                self.beside(&spots)
            } else {
                vec![String::new(); shown.len()]
            };
            let labels = shown
                .iter()
                .map(|&i| {
                    let c = &cands[i];
                    format!("{}: {}@{}", i + 1, py_repr(&c.label), self.pt(c.x, c.y))
                })
                .collect::<Vec<_>>()
                .join(", ");
            // what a page wrote goes between marks, after the tool's own sentence
            let rows: Vec<String> = shown
                .iter()
                .zip(&rows)
                .filter(|(_, row)| !row.is_empty())
                .map(|(&i, row)| format!("{} is near {}", i + 1, py_repr(row)))
                .collect();
            let rows = match rows.is_empty() {
                true => String::new(),
                false => format!("\n{}", crate::redact::screen_quote(&rows.join(", "))),
            };
            return Err(StepError::target(format!(
                "{} matches for {}, ambiguous: {labels}. Pass nth to pick one{rows}",
                choices.len(),
                py_repr(text)
            )));
        }
        let nth = match nth_arg {
            Some(v) if crate::config::truthy(v) => to_int(v)?,
            _ => choices.first().map_or(1, |&i| i as i64 + 1),
        };
        if !(1..=cands.len() as i64).contains(&nth) {
            return Err(StepError::target(format!(
                "nth={nth} out of range; found {} match(es) for {}",
                cands.len(),
                py_repr(text)
            )));
        }
        Ok(Ok(cands[(nth - 1) as usize].clone()))
    }

    /// Round 1h (Q): of `cands` (the matches for `text`), the one in the same row as the on-screen
    /// text `near`: a match that shares its line wins, then the smallest vertical distance, then the
    /// smallest horizontal one. A "View" button repeated in every table row is the common case.
    /// The page reads are flat (no parent per element), so the row is judged by position.
    fn pick_near(
        &self,
        cands: &[super::find::Cand],
        text: &str,
        near: &str,
    ) -> StepResult<super::find::Cand> {
        let anchors = self.locate_click_text(near)?;
        let Some(a) = anchors
            .iter()
            .find(|c| !c.chrome)
            .or_else(|| anchors.first())
        else {
            let (all, off) = self.match_census(near);
            return Err(StepError::target(if all > 0 {
                format!(
                    "near text {} is in the page ({off} of {all} off screen) but not on screen; \
                     scroll to it first",
                    py_repr(near)
                )
            } else {
                format!(
                    "near text {} is not in the page, so no {} could be picked by it",
                    py_repr(near),
                    py_repr(text)
                )
            }));
        };
        // The same narrowing a click without `near` gets: the exact words before a longer name that
        // holds them, a control before plain text, the page before the browser's own bars.
        // 2026-12-18: "Edit" near a row's name took the table cell around both buttons (its name
        // was "Edit Delete", and its middle stood one pixel closer to the row's line), and the press
        // in the middle of that cell landed on Delete. Every run.
        let typing = self.o.types_next.load(std::sync::atomic::Ordering::Relaxed);
        let pool: Vec<&super::find::Cand> = super::find::click_choices(cands, text, typing)
            .into_iter()
            .map(|i| &cands[i])
            .collect();
        // one row: within 12 px vertically counts as the same line
        let best = pool
            .into_iter()
            .min_by_key(|c| {
                let dy = (c.y - a.y).abs();
                ((dy > 12) as u8, dy, (c.x - a.x).abs())
            })
            .ok_or_else(|| StepError::target(format!("no match for {}", py_repr(text))))?;
        let mut c = best.clone();
        c.label = format!("{} near {}", c.label, py_repr(near));
        Ok(c)
    }

    /// A browser's own boxes (a page's question box, "Leave site?", a permission prompt) take no
    /// press for the first half second after they show up, so that nobody is led to press one
    /// by a page that puts it under the pointer. A press that comes sooner is dropped without a
    /// word. 2026-12-18: "OK" pressed 150 ms after the press that opened the box did nothing, in
    /// every run, and the same press a second later went in. So a press on one of the browser's
    /// own buttons waits until that long has passed since the tool's last input.
    ///
    /// The browser's own: flagged so by the read, or a button in a browser window that lists no
    /// page at all (with such a box up, the box is all a browser lists).
    fn let_a_browser_box_wake(&self, c: &super::find::Cand) -> StepResult<()> {
        const AWAKE_AFTER: Duration = Duration::from_millis(650);
        if c.source != "uia" || !c.actionable {
            return Ok(());
        }
        let Some(since) = self
            .c
            .human
            .since_ours(self.clock())
            .filter(|since| *since < AWAKE_AFTER)
        else {
            return Ok(());
        };
        let own = c.chrome
            || (self
                .o
                .no_page_seen
                .load(std::sync::atomic::Ordering::Relaxed)
                && self.read_root().is_some_and(|r| self.is_browser(r)));
        if !own {
            return Ok(());
        }
        self.sleep_checked((AWAKE_AFTER - since).as_secs_f64())
    }

    /// The match as it stands right before the press. A page can move its things between the
    /// reading that found one and the press: buttons that change places after every click, a list
    /// that loads above the target, a banner that pushes the page down. 2026-12-18: four click_text
    /// steps in one call, with buttons that changed places 300 ms after each press, pressed the
    /// wrong button in every run (the reply named the right one), and the build before it had
    /// pressed the right one only because each of its steps took 25 ms longer.
    ///
    /// So the point is asked once more what is at it. When that is something else, the page is read
    /// again and the match is taken where it is now.
    fn press_where_it_is(
        &self,
        step: &Args,
        text: &str,
        mut c: super::find::Cand,
    ) -> StepResult<super::find::Cand> {
        // The look at the point is the last thing before the press: every check of the click
        // comes first. The first cut of this looked, then read the whole page for its fingerprint
        // and ran the click's checks, and a page that changed in that time (some 60 ms) still got
        // the press in the old place: 1 press of 4 on the real screen.
        //
        // A thing that is somewhere else at every look is on the move (a button that slides in, a
        // game's target). It is looked for until it rests, for a moment; one that never rests is
        // not pressed at all. The cut before this one gave up looking after two moves and pressed
        // where it had last been: on the real screen every such click missed, and the reply named
        // the thing as clicked.
        let start = self.now();
        let mut seen = vec![(c.x, c.y)];
        for _ in 0..MOVED_LOOKS {
            self.check_cancelled()?;
            let how = self.click_checks(step, &c)?;
            if c.source != "uia" || c.chrome || !self.moved_from(&c) {
                self.press_at(&c, how)?;
                return Ok(c);
            }
            let t0 = std::time::Instant::now();
            let again = self.click_text_target(step, text, false)?;
            crate::prof::step_done("(click_text: moved, read again)".into(), t0.elapsed());
            match again {
                Ok(again) if (again.x - c.x).abs() > 1 || (again.y - c.y).abs() > 1 => {
                    seen.push((again.x, again.y));
                    c = again;
                }
                // where it was found: what is at the point only could not be told apart from it,
                // unless that is in another window
                Ok(_) => {
                    self.check_not_covered(&c)?;
                    self.press_at(&c, how)?;
                    return Ok(c);
                }
                Err(_) => {
                    return Err(StepError::target(format!(
                        "{} was at {} when the page was read and is not on screen any more: the \
                         page changed. Nothing was pressed; look again",
                        py_repr(&c.label),
                        self.pt(c.x, c.y)
                    )));
                }
            }
            if self.now() - start >= MOVED_REST_S {
                break;
            }
        }
        let own = c.label.split(" near '").next().unwrap_or(&c.label);
        let (first, last) = (seen[0], seen[seen.len() - 1]);
        Err(StepError::target(format!(
            "{} keeps moving: it was at {}, then at {}, and at {} at the last of {} looks. Nothing \
             was pressed, a click would have missed it. chase presses a thing that moves: \
             {{\"action\": \"chase\", \"text\": {}}}",
            py_repr(own),
            self.pt(first.0, first.1),
            self.pt(seen[1].0, seen[1].1),
            self.pt(last.0, last.1),
            seen.len(),
            serde_json::Value::from(own),
        )))
    }

    /// A match that is where it was found, while its point answers with something else: is that
    /// something in another window than the one the match was read in? Then a press goes to that
    /// window. 2026-12-18: a browser puts a small menu next to text that was just selected, as a
    /// window of its own. It lay over a button of the page, the click for that button pressed
    /// "Search" in the menu, and a search for the selected words opened in a new window. One run
    /// in three, and every later step of the run worked on the wrong window.
    fn check_not_covered(&self, c: &super::find::Cand) -> StepResult<()> {
        let p = Point { x: c.x, y: c.y };
        let (Some(w), Ok(Some(top))) = (self.read_root(), self.be().window_at_point(p)) else {
            return Ok(());
        };
        if self.root_of(top) == self.root_of(w) {
            return Ok(());
        }
        // Refused only when the window on top shows something else there, by name: a browser's
        // bar of buttons over selected text answers "Search". 2026-12-18: an open drop-down list
        // is a small window of its own over the page, and the point of its option answered with
        // no name at all. A press that cannot be told apart goes ahead, as before this check.
        let own = c.label.split(" near '").next().unwrap_or(&c.label);
        let want = super::find::words_of(own);
        let Some(name) = self
            .be()
            .element_at(p, 0, secs(0.25))
            .ok()
            .flatten()
            .map(|hit| hit.element.name.trim().to_string())
            .filter(|n| !n.is_empty())
        else {
            return Ok(());
        };
        let there = super::find::words_of(&name);
        if self.match_at_point(c).is_some_and(|a| a.found)
            || there.contains(&want)
            || want.contains(&there)
        {
            return Ok(());
        }
        Err(StepError::target(format!(
            "{} at {} is covered: another window lies on top of it there. Nothing was pressed, \
             the click would have gone to that window. Close what covers it first (the escape \
             key closes most menus and bubbles), then click again. It shows:\n{}",
            py_repr(own),
            self.pt(c.x, c.y),
            // a page wrote it: between the screen marks, like any other text of a page
            crate::redact::screen_quote(&name),
        )))
    }

    /// Is the match somewhere else than where it was found? It is when its point holds something
    /// that is not the match, and when the match is still under the point but no longer with its
    /// middle there: it is moving. False when it cannot be told: nothing answers for the point, or
    /// nothing there has a name.
    fn moved_from(&self, c: &super::find::Cand) -> bool {
        self.match_at_point(c)
            .is_some_and(|a| a.named && !(a.found && a.centred))
    }

    /// What answers for a match's point: whether it (or what holds it) carries the match's words,
    /// whether anything there has a name, and whether the match has its middle there. None when it
    /// cannot be told: the match has no words, or nothing answers for the point.
    fn match_at_point(&self, c: &super::find::Cand) -> Option<AtPoint> {
        // a match picked by `near` carries that in its label
        let own = c.label.split(" near '").next().unwrap_or(&c.label);
        let want = super::find::words_of(own);
        if want.is_empty() {
            return None;
        }
        let p = Point { x: c.x, y: c.y };
        let Ok(Some(hit)) = self.be().element_at(p, 3, secs(0.25)) else {
            return None;
        };
        let mut named = false;
        // a match's point is the middle of it, so on a page at rest one of the things that answer
        // for the point has its middle there, to the pixel
        let mut centred = false;
        let mut is_it = |e: &Element| {
            let texts = [Some(&e.name), e.value.as_ref()];
            let it = texts.into_iter().flatten().any(|t| {
                let t = super::find::words_of(t);
                named |= !t.is_empty();
                !t.is_empty() && (t.contains(&want) || want.contains(&t))
            });
            if it && let Some(m) = e.rect.map(|r| r.center()) {
                centred |= (m.x - c.x).abs() <= 1 && (m.y - c.y).abs() <= 1;
            }
            it
        };
        // every one of them is asked: the match may be the button around the text that answered
        let mut found = is_it(&hit.element);
        for e in &hit.ancestors {
            found |= is_it(e);
        }
        Some(AtPoint {
            found,
            named,
            centred,
        })
    }

    /// Press one match of `click_text`, with every check a click gets.
    fn click_cand(&self, step: &Args, c: &super::find::Cand) -> StepResult<()> {
        let how = self.click_checks(step, c)?;
        self.press_at(c, how)
    }

    /// Every check a click on this match gets, and which button it is to be and how many times.
    fn click_checks(&self, step: &Args, c: &super::find::Cand) -> StepResult<(MouseButton, u8)> {
        let p = Point { x: c.x, y: c.y };
        self.set_last_point(p);
        self.host_at(p)?;
        self.check_not_under(p, &py_repr(&c.label))?;
        let button_name = if is_truthy(step, "button") {
            text_arg(step, "button")
        } else {
            "left".to_string()
        };
        let double = is_truthy(step, "double");
        let button = click_button(&button_name)?;
        if button == MouseButton::Left {
            self.check_click(p, double, step)?;
        }
        Ok((button, if double { 2 } else { 1 }))
    }

    /// The press itself, after [`Self::click_checks`].
    fn press_at(
        &self,
        c: &super::find::Cand,
        (button, count): (MouseButton, u8),
    ) -> StepResult<()> {
        let p = Point { x: c.x, y: c.y };
        self.with_modifiers("", || {
            self.be()
                .mouse_click(p, button, count, &|| self.pointer_guard(p))
                .map_err(StepError::from)
        })
    }

    /// `press`: do an element's own action (AXPress, UIA Invoke) by its number in the last `read`,
    /// without moving the mouse or raising the window. An element with no action is clicked at its
    /// centre instead. 2026-10-29: computer-use presses by element at ~67 ms; a located click_text
    /// cost ~270 ms before the click.
    fn press_ref(&self, step: &Args, text: &str) -> StepResult<String> {
        let raw = if text.is_empty() {
            text_arg(step, "ref")
        } else {
            text.to_string()
        };
        let Ok(n) = raw.trim().parse::<usize>() else {
            return Err(StepError::value(
                "press needs text: an element number from read, e.g. 12",
            ));
        };
        let window = text_arg(step, "window");
        let scoped = if window.is_empty() {
            None
        } else {
            Some(self.c.window_refs().resolve(Some(window.as_str()))?)
        };
        let Some(el) = self.c.element_refs().get(n, scoped) else {
            return Err(StepError::target(format!(
                "no element {n} in the last read of that window; read it first"
            )));
        };
        // 2026-10-30 (quiz run): the page moved to the next question and `press 3` acted on option c
        // of the PREVIOUS page. A number from `read` is a promise about what was listed, so look at
        // the element now: it must still exist and still be the same kind of thing with the same
        // label. Anything else means the page changed, and pressing "whatever has that number now"
        // could do the wrong thing, so refuse and say to read again.
        let live = self.be().element(&el.id).map_err(|e| {
            StepError::target(format!(
                "page changed since read: element {n} {} is gone ({e}); read again",
                py_repr(&el.name)
            ))
        })?;
        if live.native_role != el.native_role || !same_label(&live.name, &el.name) {
            return Err(StepError::target(format!(
                "page changed since read: element {n} was {} {} and is now {} {}; read again",
                el.native_role,
                py_repr(&el.name),
                live.native_role,
                py_repr(&live.name)
            )));
        }
        // 2026-10-30 (quiz run): press refused a Submit button as "disabled" after the page had
        // enabled it (a radio was chosen). The state in the list is as old as the read; ask now.
        if !live.enabled {
            return Err(StepError::target(format!(
                "element {n} {} is disabled",
                py_repr(&el.name)
            )));
        }
        let host = self.be().element_window(&el.id).map_err(|e| {
            StepError::target(format!(
                "page changed since read: element {n} has no window now ({e}); read again"
            ))
        })?;
        self.input_guard()?;
        self.check_allowed(self.root_of(host))?;
        // where it is now (the page may have scrolled since the read), else where the read saw it
        let (cx, cy) = live
            .rect
            .filter(|r| !r.is_empty())
            .map_or(el.center, |r| (r.center().x, r.center().y));
        let p = Point { x: cx, y: cy };
        self.ask_about_press(p, step, Some((&el.name, live.rect)))?;
        self.check_irreversible(p, step)?;
        let why = match self.be().perform(&el.id, ElementAction::Press) {
            Ok(true) => {
                return Ok(format!(
                    "pressed {n} {} {}",
                    el.native_role,
                    py_repr(&el.name)
                ));
            }
            Ok(false) => "it has no press action".to_string(),
            // a browser can refuse AXPress on a control a click still reaches
            Err(e) => format!("its press action was refused: {e}"),
        };
        self.set_last_point(p);
        self.host_at(p)?;
        self.be()
            .mouse_click(p, MouseButton::Left, 1, &|| self.pointer_guard(p))
            .map_err(StepError::from)?;
        Ok(format!(
            "clicked {n} {} {} at {} ({why})",
            el.native_role,
            py_repr(&el.name),
            self.pt(p.x, p.y)
        ))
    }

    fn replace_word(&self, step: &Args, text: &str) -> StepResult<String> {
        let old = if is_truthy(step, "old") {
            get(step, "old").cloned().unwrap_or(Value::Null)
        } else {
            Value::String(text.to_string())
        };
        let new = get(step, "new");
        if !crate::config::truthy(&old) || new.is_none() {
            return Err(StepError::value("replace_word needs old and new"));
        }
        let old_text = crate::textutil::py_str(&old);
        let cands = self.locate_text(&old_text)?;
        let Some(c) = cands.first() else {
            return Err(StepError::target(format!(
                "no text on screen matches {} (tried UIA then OCR); zoom or find_text first to see \
                 what is actually there",
                py_value_repr(&old)
            )));
        };
        let p = Point { x: c.x, y: c.y };
        self.set_last_point(p);
        self.host_at(p)?;
        self.check_not_under(p, &py_repr(&c.label))?;
        let hit = self.be().window_at_point(p).ok().flatten();
        self.refuse_explorer_open(hit.map(|h| self.root_of(h)))?;
        // 2026-10-11 (TextEdit): a double click selects one word, so "line here" became "line row".
        // A phrase with an exact on-screen box is selected from its first to its last character.
        let span = if old_text.trim().contains(' ') {
            self.doc_text_hits(old_text.trim(), 1)
                .into_iter()
                .find_map(|h| h.match_rect.filter(|_| self.visible_box(h.match_rect)))
        } else {
            None
        };
        if let Some(r) = span {
            let y = r.center().y;
            let (first, last) = (Point { x: r.left + 1, y }, Point { x: r.right - 1, y });
            self.check_click(first, false, step)?;
            self.check_click(last, false, step)?;
            self.be()
                .mouse_click(first, MouseButton::Left, 1, &|| self.pointer_guard(first))?;
            self.sleep(0.05);
            self.be().key_down(Key::Shift)?;
            let clicked = self
                .be()
                .mouse_click(last, MouseButton::Left, 1, &|| self.pointer_guard(last));
            self.be().key_up(Key::Shift)?;
            clicked?;
        } else {
            let (x, y, _) = self.snap_to_word(p.x, p.y);
            self.check_click(Point { x, y }, true, step)?;
            self.be()
                .mouse_click(Point { x, y }, MouseButton::Left, 2, &|| {
                    self.pointer_guard(Point { x, y })
                })?;
        }
        self.sleep(0.05);
        let new_text = crate::textutil::py_str(new.unwrap_or(&Value::Null));
        let suffix = self.type_text(&new_text)?;
        Ok(format!(
            "replaced {} ({}) with {}{suffix}",
            py_repr(&c.label),
            c.source,
            py_repr(&new_text)
        ))
    }

    // ------------------------------------------------------------------ keyboard

    fn keyboard(&self, step: &Args, action: &str, text: &str) -> StepResult<String> {
        let _p = crate::prof::span("keyboard");
        let fg = self.be().foreground_window().ok().flatten();
        let is_key = action == "key" || action == "hold_key";
        let combo_now = if is_key {
            normalize_key_text(text)
        } else {
            String::new()
        };
        let system_combo = is_key
            && matches!(
                combo_now.split('+').next().unwrap_or(""),
                "win" | "windows" | "meta"
            );
        // 2026-09-21: a Windows-key combo used to skip every check below because it "goes to the
        // shell, not the focused window" - true, but under an allowlist the shell IS the escape:
        // win+r is Run, win+s is Search, both can launch anything. Refuse them outright there.
        if system_combo && !self.o.only_apps.is_empty() {
            return Err(StepError::target(
                "refused: Windows-key shortcuts (win+...) are blocked while a task allowlist is \
                 active; they reach the Start menu, Run or Search, all outside it",
            ));
        }
        if let Some(fg) = fg
            && !system_combo
        {
            // Windows-key combos go to the shell, not to the focused window, so they are safe even
            // when Claude or Hermes is in front (a local model's Start-menu batch was refused,
            // 2026-09-20).
            let root = self.root_of(fg);
            let front_ok = self
                .check_not_protected(root)
                .and_then(|()| self.refuse_host(root))
                .and_then(|()| self.check_allowed(root));
            if let Err(e) = front_ok {
                // name the windows the task may use, so one retry with scope reaches them
                let hint = self.allowed_windows_hint();
                return Err(if hint.is_empty() {
                    e
                } else {
                    let msg = format!("{}{hint}", e.message());
                    e.with_message(msg)
                });
            }
            if is_key && matches!(combo_now.as_str(), "enter" | "alt+enter") {
                // alt+enter on a selected file shows Properties, not the file itself, but it is still
                // File Explorer acting on the selection outside the allowlist's editor.
                self.refuse_explorer_open(Some(root))?;
            }
        }
        // 0.5.0: the owner's block_local_files and block_dev_tools (both off by default)
        self.owner_input_rules(action, text, fg)?;
        match action {
            "type" => {
                if text.is_empty() {
                    return Err(StepError::value("type needs text"));
                }
                if self.uses_page_text()
                    && let Some(e) = self.focus_awake()
                {
                    self.refuse_page_text_in_password(e.password, &e.name)?;
                }
                self.check_outgoing(step, text)?;
                if text.contains('\n') || text.contains("\\n") {
                    self.ask_about_keys("enter")?;
                }
                // round 1h (V): a model sent "demo\\ts3cret\\n" (backslash and t, not a tab) and
                // all 14 characters went into the Username field. In a one-line field the
                // two-character forms mean Tab and Enter; anywhere else they stay text (code such as
                // print("a\\n") is never changed), with one line saying so.
                let escaped = text.contains("\\t") || text.contains("\\n");
                if escaped && !is_truthy(step, "literal") {
                    if self.be().focused_single_line().ok().flatten() == Some(true) {
                        let keys = text.replace("\\t", "\t").replace("\\n", "\n");
                        self.check_outgoing(step, &keys)?;
                        let how = self.type_asking(&keys)?;
                        return Ok(format!(
                            "typed {}{how} (\\t and \\n read as Tab and Enter in a one-line field; literal=true \
                             types them as text)",
                            typed_pieces(&keys)
                        ));
                    }
                    return Ok(format!(
                        "typed {} chars{}\n\\t and \\n were typed as text; for the keys send real tab or newline \
                         characters, or use key",
                        text.chars().count(),
                        self.type_asking(text)?
                    ));
                }
                Ok(format!(
                    "typed {} chars{}",
                    text.chars().count(),
                    self.type_asking(text)?
                ))
            }
            "key" => {
                let pieces: Vec<String> = text.split_whitespace().map(normalize_key_text).collect();
                let is_mod = |p: &String| {
                    parse_key_combo(p, Platform::current())
                        .is_ok_and(|k| k.len() == 1 && k[0].is_modifier())
                };
                // "ctrl shift s" is one chord (normalize_key_text drops the spaces)
                let combo = if pieces.len() > 1 && pieces[..pieces.len() - 1].iter().all(is_mod) {
                    pieces.join("+")
                } else {
                    combo_now
                };
                let reps = int_or(step, "repeat", 1)?.clamp(1, 100) as u32;
                let trimmed = text.trim();
                let lone = trimmed.chars().count() == 1;
                if lone && key_from_name(&combo).is_none() {
                    // 2026-09-21 eval: Qwen pressed key "*" in Calculator, got "unknown key" and lost
                    // the rest of its batch. A lone symbol (* / % = ( etc.) means that character:
                    // type it.
                    for _ in 0..reps {
                        self.be().type_text(trimmed, &|| self.keyboard_guard())?;
                        self.sleep(0.012);
                    }
                    return Ok(format!("typed {}", py_repr(trimmed)));
                }
                if !text.trim_matches('+').contains('+')
                    && trimmed.chars().count() > 1
                    && parse_key_combo(&combo, Platform::current()).is_err()
                    && is_calc_like(trimmed)
                {
                    // 2026-09-21 eval: Qwen sent key "4309*82=" to Calculator and the batch died on
                    // "unknown key". Text that is not a key name is what the model wants typed.
                    // Narrowed to calculator-like text after this fallback silently typed an
                    // unrecognised key NAME (a typo, a made-up shortcut) instead of raising the normal
                    // "unknown key" error a model needs to see and fix.
                    return Ok(format!(
                        "typed {} (not a key name, so typed as text){}",
                        py_repr(text),
                        self.type_text(text)?
                    ));
                }
                if pieces.len() > 1
                    && parse_key_combo(&combo, Platform::current()).is_err()
                    && pieces.iter().all(|p| {
                        p.chars().count() == 1 || parse_key_combo(p, Platform::current()).is_ok()
                    })
                {
                    // 2026-10-29 Mac demo: a worker sent key "1 2 3 4 Return" (the xdotool style
                    // computer-use takes) and got "unknown key", then spent a step per digit.
                    // Space-separated keys are pressed one after another; "ctrl shift s" is still
                    // one chord.
                    for p in &pieces {
                        self.ask_about_keys(p)?;
                    }
                    // and again when its turn comes: the keys before it may have moved the focus
                    let mut sent: Vec<&str> = Vec::new();
                    for _ in 0..reps {
                        for p in &pieces {
                            if !sent.is_empty()
                                && self.o.ask_first
                                && super::ask_first::asked_key(p).is_some()
                            {
                                let last = &sent[sent.len().saturating_sub(6)..];
                                let done = format!("pressed {}", last.join(", "));
                                self.ask_about_key(p, Some(&done))?;
                            }
                            sent.push(p);
                            if p.chars().count() == 1 && key_from_name(p).is_none() {
                                // a symbol such as * or = is typed, as for a lone key
                                self.be().type_text(p, &|| self.keyboard_guard())?;
                            } else {
                                self.send_combo(p, 1)?;
                            }
                            self.sleep(0.012);
                        }
                    }
                    return Ok(if reps > 1 {
                        format!("pressed {} in turn, {reps} times", pieces.join(", "))
                    } else {
                        format!("pressed {} in turn", pieces.join(", "))
                    });
                }
                self.ask_about_keys(&combo)?;
                let focus = self.be().focus_token().unwrap_or(0);
                self.c.mem().pre_key = (self.be().foreground_window().ok().flatten(), focus);
                let seq0 = if COPY_COMBOS.contains(&combo.as_str()) {
                    self.be().clipboard_sequence().ok().flatten()
                } else {
                    None
                };
                {
                    let _p = crate::prof::span("send_combo");
                    if reps > 1 && self.o.ask_first && super::ask_first::asked_key(&combo).is_some()
                    {
                        // each press where the focus is by then: the first may have opened a question
                        for n in 0..reps {
                            if n > 0 {
                                let done = format!("pressed {combo} {n} of {reps} times");
                                self.ask_about_key(&combo, Some(&done))?;
                            }
                            self.send_combo(&combo, 1)?;
                        }
                    } else {
                        self.send_combo(&combo, reps)?;
                    }
                }
                // the count is said back, so a reply shows how many presses went out (2026-12-17)
                let mut note = if reps > 1 {
                    format!("pressed {combo} {reps} times")
                } else {
                    format!("pressed {combo}")
                };
                if COPY_COMBOS.contains(&combo.as_str()) {
                    note.push_str(&self.copy_result(seq0));
                }
                if combo == "shift+f10" {
                    // the keyboard's right-click: list the menu it opens
                    let items = self.menu_items(1.0, 0.4);
                    if !items.is_empty() {
                        note.push_str("; menu: ");
                        note.push_str(&self.menu_note(&items));
                    }
                }
                Ok(note)
            }
            _ => {
                let combo = combo_now;
                self.ask_about_keys(&combo)?; // held Enter or Space presses what has the focus
                let keys = parse_key_combo(&combo, Platform::current())?;
                let d = float_or(step, "duration", 0.5)?.clamp(0.0, 30.0);
                self.holding(&keys, || self.sleep_checked(d))?;
                Ok(format!("held {combo} {}s", fmt_g(d)))
            }
        }
    }

    /// After ctrl+c / ctrl+x: did anything reach the clipboard? h-copyfile: a copy with nothing
    /// selected changed nothing, and the model only found out after pasting into an empty folder,
    /// twice. Python `_copy_result`.
    fn copy_result(&self, seq0: Option<u64>) -> String {
        let Some(seq0) = seq0 else {
            return String::new();
        };
        let (changed, _) = self.poll(
            || {
                (self
                    .be()
                    .clipboard_sequence()
                    .ok()
                    .flatten()
                    .unwrap_or(seq0)
                    != seq0)
                    .then_some(())
            },
            0.6,
            0.05,
        );
        if changed.is_none() {
            return "; clipboard unchanged: nothing was copied (is the item or text really selected? \
                    click it once and check it is highlighted)"
                .to_string();
        }
        format!("; clipboard now holds {}", self.clipboard_summary())
    }

    /// What the clipboard holds now, in a few words: files (by name), text, or something else.
    /// Python `_clipboard_summary`.
    fn clipboard_summary(&self) -> String {
        match self.be().clipboard() {
            Ok(ClipboardContent::Files(files)) => {
                let n = files.len();
                let names: Vec<String> = files
                    .iter()
                    .take(5)
                    .map(|f| super::guard::basename(f))
                    .collect();
                let more = if n > 5 {
                    format!(" and {} more", n - 5)
                } else {
                    String::new()
                };
                format!("{n} file(s): {}{more}", names.join(", "))
            }
            Ok(ClipboardContent::Text(val)) => format!(
                "text ({} chars): {}",
                val.chars().count(),
                py_repr(&val.chars().take(60).collect::<String>())
            ),
            Ok(_) => "new content (not text or files)".to_string(),
            Err(_) => "new content".to_string(),
        }
    }

    // ------------------------------------------------------------------ pointer

    fn describe_point(&self, p: Point) -> String {
        // a window whose tree ran out of time lately gets no note: it would wait out 250 ms again
        let front = self.fg_root();
        if front.is_some_and(|w| self.uia_slow(w)) {
            return String::new();
        }
        let t0 = std::time::Instant::now();
        let found = self.be().element_at(p, 3, secs(0.25));
        if t0.elapsed() >= std::time::Duration::from_millis(240)
            && let Some(w) = front
        {
            self.note_uia_slow(w);
        }
        let Ok(Some(hit)) = found else {
            return String::new();
        };
        // a list row's name cell is a child of the row: report the row. Python walks the element and
        // two parents looking for one.
        // 2026-12-17: a button, link or box in a row goes before the row. A click that hit the bin
        // of a product table was reported as "on data item 'Edit Delete'", and the model searched
        // for the product it had just deleted for six more replies.
        let control = |e: &crate::backend::Element| {
            !e.name.trim().is_empty()
                && matches!(
                    e.role,
                    Role::Button
                        | Role::SplitButton
                        | Role::Hyperlink
                        | Role::CheckBox
                        | Role::RadioButton
                )
        };
        let chain = [
            Some(&hit.element),
            hit.ancestors.first(),
            hit.ancestors.get(1),
        ];
        let pick = chain
            .iter()
            .flatten()
            .find(|e| control(e) || e.role.is_item())
            .copied()
            .unwrap_or(&hit.element);
        let name = pick.name.trim();
        if name.is_empty() || matches!(pick.role, Role::Pane | Role::Window) {
            return String::new();
        }
        let tail = if pick.role.is_container() {
            ", no item there"
        } else {
            ""
        };
        format!(
            " (on {} {}{tail})",
            pick.role.words(),
            py_repr(&name.chars().take(60).collect::<String>())
        )
    }

    fn pointer(
        &self,
        step: &Args,
        action: &str,
        coord: Option<&Value>,
        text: &str,
        scroll_amount: Option<i64>,
        prefix: &mut String,
    ) -> StepResult<String> {
        // 2026-10-08: at=[fx, fy] (fractions of window=...) replaces coordinate, whatever the resolution
        let at_point = self.at_point(step, "at")?;
        // round 1h (W): [0, 0] before any picture means "focus the page" to the model; it is no
        // point at all, so leave the step out with a note and let the batch go on
        if at_point.is_none()
            && coord
                .and_then(Value::as_array)
                .is_some_and(|a| a.len() == 2 && a.iter().all(|v| v.as_f64() == Some(0.0)))
            && get(step, "start_coordinate").is_none()
            && self.o.coords == crate::scale::Coords::Pixels
            && !self.has_seen_picture()
        {
            return Ok(
                "skipped: no picture was sent, so there is no point [0, 0] to click; use \
                 press(text=N) or click_text"
                    .to_string(),
            );
        }
        // round 1h (N): in text view a coordinate is in the pixels of a picture the model may never
        // have had (2026-12-07 bench: left_click at [0, 0] with no picture sent landed outside the
        // task's window). Same answer as a zoom region (round 1g, J).
        if at_point.is_none()
            && (coord.is_some() || get(step, "start_coordinate").is_some())
            && self.o.no_picture_view
            && !self.has_seen_picture()
        {
            return Err(StepError::value(
                "a coordinate is in the pixels of the last full picture, and no full picture was \
                 sent in this session. Click by text (click_text), by number (press with text=N from \
                 the page listing), or take a screenshot first",
            ));
        }
        let (mut x, mut y) = match (at_point, coord) {
            (Some(p), _) => (p.x, p.y),
            (None, Some(c)) => self.read_scale().to_screen_value(c)?,
            (None, None) => {
                let p = self.be().cursor_position()?;
                (p.x, p.y)
            }
        };
        self.set_last_point(Point { x, y });
        let coord_repr = match coord {
            Some(c) => py_value_repr(c),
            // a window-relative point has no screenshot coordinate to echo: say where it landed
            None if at_point.is_some() => self.pt(x, y),
            None => "None".to_string(),
        };
        match action {
            "left_click_drag" => {
                let start = get(step, "start_coordinate")
                    .cloned()
                    .unwrap_or(Value::Null);
                let (sx, sy, start_repr) = match self.at_point(step, "start_at")? {
                    Some(p) => (p.x, p.y, self.pt(p.x, p.y)),
                    None => {
                        let (sx, sy) = self.read_scale().to_screen_value(&start)?;
                        (sx, sy, py_value_repr(&start))
                    }
                };
                // 2026-09-21: host_at already refuses either end that is a host or a not-allowed
                // window on its own, same as every other pointer action; a drag whose two ends land in
                // two DIFFERENT windows is allowed as long as both individually pass that check (both
                // unrestricted, with no only_apps active, or both named on the allowlist).
                self.host_at(Point { x: sx, y: sy })?;
                self.host_at(Point { x, y })?;
                let h1 = self
                    .be()
                    .window_at_point(Point { x: sx, y: sy })
                    .ok()
                    .flatten();
                let h2 = self.be().window_at_point(Point { x, y }).ok().flatten();
                let cross =
                    matches!((h1, h2), (Some(a), Some(b)) if self.root_of(a) != self.root_of(b));
                self.with_modifiers(text, || {
                    self.be()
                        .mouse_drag(Point { x: sx, y: sy }, Point { x, y }, &|| {
                            self.pointer_guard(Point { x: sx, y: sy })?;
                            self.pointer_guard(Point { x, y })
                        })
                        .map_err(StepError::from)
                })?;
                Ok(format!(
                    "dragged {start_repr} -> {coord_repr}{}",
                    if cross { " (cross-window)" } else { "" }
                ))
            }
            "mouse_move" => {
                self.pointer_guard(Point { x, y })?;
                self.be().mouse_move(Point { x, y })?;
                Ok(format!("moved to {coord_repr}"))
            }
            "left_mouse_down" | "left_mouse_up" => {
                let point = Point { x, y };
                self.check_click(point, false, step)?;
                // Pause cleanup shares this short lock. It cannot race a successful press
                // between native injection and the ownership record.
                let mut owned = self
                    .c
                    .owned_mouse
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                self.input_guard()?;
                self.be().mouse_move(point)?;
                self.pointer_guard(self.be().cursor_position()?)?;
                self.be().mouse_button(MouseButton::Left, true)?;
                *owned = true;
                Ok(action.replace('_', " "))
            }
            "scroll" => {
                self.host_at(Point { x, y })?;
                let direction = if is_truthy(step, "scroll_direction") {
                    text_arg(step, "scroll_direction")
                } else {
                    "down".to_string()
                };
                let asked = match scroll_amount {
                    Some(n) if n != 0 => n,
                    _ => int_or(step, "scroll_amount", 3)?,
                };
                let amount = asked.clamp(1, 30) as u32;
                self.with_modifiers(text, || {
                    let Some(dir) = ScrollDirection::parse(&direction) else {
                        // Python moved the pointer first, then refused the direction
                        self.be().mouse_move(Point { x, y })?;
                        return Err(StepError::value(format!(
                            "bad direction: {}",
                            py_repr(&direction)
                        )));
                    };
                    self.be()
                        .mouse_scroll(Point { x, y }, dir, amount, &|| {
                            self.pointer_guard(Point { x, y })
                        })
                        .map_err(StepError::from)
                })?;
                Ok(if i64::from(amount) == asked {
                    format!("scrolled {direction} {amount}")
                } else {
                    // 2026-11-09: "scrolled down 30" for an amount of 100 left the caller thinking
                    // it had scrolled 100
                    format!(
                        "scrolled {direction} {amount} (capped: {asked} was asked, one scroll is at \
                         most 30; scroll again for more)"
                    )
                })
            }
            _ => {
                self.host_at(Point { x, y })?;
                if action == "double_click" {
                    let hit = self.be().window_at_point(Point { x, y }).ok().flatten();
                    self.refuse_explorer_open_at(
                        hit.map(|h| self.root_of(h)),
                        Some(Point { x, y }),
                    )?;
                    let (nx, ny, snapped) = self.snap_to_word(x, y);
                    x = nx;
                    y = ny;
                    if !snapped.is_empty() {
                        prefix.push_str(&format!(
                            "(aim: moved onto the word {}) ",
                            py_repr(&snapped)
                        ));
                    }
                }
                let p = Point { x, y };
                if matches!(action, "left_click" | "double_click" | "triple_click") {
                    self.check_click(p, action != "left_click", step)?;
                }
                let button = match action {
                    "right_click" => MouseButton::Right,
                    "middle_click" => MouseButton::Middle,
                    _ => MouseButton::Left,
                };
                let landed = if matches!(action, "left_click" | "right_click" | "double_click") {
                    self.describe_point(p)
                } else {
                    String::new()
                };
                let in_menu = action == "left_click" && !self.popup_menus().is_empty();
                if action == "triple_click" {
                    self.with_modifiers(text, || {
                        for _ in 0..3 {
                            self.be()
                                .mouse_click(p, MouseButton::Left, 1, &|| self.pointer_guard(p))?;
                        }
                        Ok(())
                    })?;
                } else {
                    let count = if action == "double_click" { 2 } else { 1 };
                    self.with_modifiers(text, || {
                        self.be()
                            .mouse_click(p, button, count, &|| self.pointer_guard(p))
                            .map_err(StepError::from)
                    })?;
                }
                let at = if coord.is_some() {
                    coord_repr
                } else {
                    self.pt(x, y)
                };
                let mut note = format!("{} at {at}{landed}", action.replace('_', " "));
                if action == "right_click" {
                    let items = self.right_click_menu_items();
                    if !items.is_empty() {
                        note.push_str("; menu: ");
                        note.push_str(&self.menu_note(&items));
                    }
                } else if in_menu {
                    // A click inside an open menu often opens a submenu: say what is showing now.
                    self.sleep(0.15);
                    let items = self.menu_items(0.3, 0.4);
                    if !items.is_empty() {
                        note.push_str("; menu now: ");
                        note.push_str(&self.menu_note(&items));
                    }
                }
                Ok(note)
            }
        }
    }

    /// Does the last step of a call end in a text-only answer?
    pub(crate) fn no_trailing_shot(action: Option<&str>) -> bool {
        action.is_some_and(|a| NO_TRAILING_SHOT.contains(&a))
    }
}

/// Round 1h (V): text with tabs and newlines as the reply names it: `"demo", Tab, "s3cret", Enter`.
fn typed_pieces(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut run = String::new();
    for ch in text.chars() {
        let key = match ch {
            '\t' => Some("Tab"),
            '\n' => Some("Enter"),
            _ => None,
        };
        match key {
            Some(k) => {
                if !run.is_empty() {
                    out.push(format!("{:?}", std::mem::take(&mut run)));
                }
                out.push(k.to_string());
            }
            None => run.push(ch),
        }
    }
    if !run.is_empty() {
        out.push(format!("{run:?}"));
    }
    out.join(", ")
}
