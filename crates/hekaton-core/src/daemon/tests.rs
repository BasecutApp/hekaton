//! Routing, auth, the acknowledgement gate, batches, the legacy routes, idle exit and the pause flag,
//! over a fake desktop. Ported from `test_daemon_auth.py`, `test_daemon_batch_status.py`,
//! `test_shutdown_hygiene.py` (the idle half) and `test_daemon_warmup.py` (the route half).

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::backend::fake::FakeBackend;
use crate::backend::{Display, Image, Rect, WindowInfo};
use crate::clock::FakeClock;
use crate::config::Config;
use crate::env::MapEnv;
use crate::paths::Paths;
use crate::testutil::TempDir;

const TOKEN: &str = "test-token-12345";

struct Rig {
    fake: Arc<FakeBackend>,
    clock: Arc<FakeClock>,
    daemon: Daemon,
    paths: Paths,
    tmp: TempDir,
}

fn textured(w: u32, h: u32) -> Image {
    let mut bytes = Vec::new();
    for i in 0..(w * h) {
        let v = ((i / 2) * 7 % 256) as u8;
        bytes.extend_from_slice(&[v, v, v, 255]);
    }
    Image::new(w, h, bytes).expect("textured image")
}

fn rig_with(env: MapEnv) -> Rig {
    let tmp = TempDir::new("daemon");
    let paths = Paths::in_dir(tmp.path().join("data"));
    let fake = Arc::new(FakeBackend::new());
    fake.set_displays(vec![Display {
        id: 1,
        name: "kit".into(),
        rect: Rect::from_xywh(0, 0, 320, 180),
        scale: 1.0,
        primary: true,
    }]);
    fake.set_screen(textured(320, 180));
    let clock = Arc::new(FakeClock::new());
    let cfg = Arc::new(Config::new(paths.clone(), env));
    let computer = Arc::new(Computer::new(fake.clone(), clock.clone(), cfg));
    Rig {
        fake,
        clock,
        daemon: Daemon::new(computer, TOKEN, 47811),
        paths,
        tmp,
    }
}

/// A machine whose owner has acknowledged hekaton.
fn rig() -> Rig {
    rig_with(MapEnv::new().with("HEKATON_ACKNOWLEDGED", "1"))
}

/// A machine nobody has acknowledged yet.
fn fresh_rig() -> Rig {
    rig_with(MapEnv::new())
}

impl Rig {
    fn send(&self, method: &str, path: &str, token: Option<&str>, body: &Value) -> Response {
        let bytes = if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(body).unwrap()
        };
        self.daemon.handle(&Request {
            method,
            path,
            token,
            body: &bytes,
            peer: None,
        })
    }

    fn post(&self, path: &str, body: Value) -> Response {
        self.send("POST", path, Some(TOKEN), &body)
    }

    fn get(&self, path: &str, token: Option<&str>) -> Response {
        self.send("GET", path, token, &Value::Null)
    }

    fn window(&self, title: &str, app: &str) {
        let w = self.fake.add_window(WindowInfo::basic(
            title,
            app,
            4242,
            Rect::from_xywh(10, 10, 300, 160),
        ));
        self.fake.set_foreground(Some(w));
    }
}

fn body(r: &Response) -> Value {
    r.json_body().expect("a JSON body")
}

// ---------------------------------------------------------------------------------- auth

#[test]
fn health_with_the_wrong_token_is_401() {
    let r = rig();
    let res = r.get("/health", Some("wrong-token"));
    assert_eq!(res.status, 401);
    assert!(body(&res).get("error").is_some());
}

#[test]
fn health_with_the_right_token_is_200_and_has_the_python_fields() {
    let r = rig();
    let res = r.get("/health", Some(TOKEN));
    assert_eq!(res.status, 200);
    assert_eq!(res.content_type, "application/json");
    let data = body(&res);
    for key in [
        "elevated",
        "paused",
        "version",
        "hotkey",
        "idle_remaining_seconds",
        "idle_timeout_seconds",
        "remote_caller",
        "remote_bind",
        "caller_guard",
        "ocr",
    ] {
        assert!(data.get(key).is_some(), "{key} missing in {data}");
    }
    assert_eq!(data["paused"], false);
    assert_eq!(data["hotkey"], Value::Null);
    assert_eq!(data["caller_guard"], "caller-relative");
    assert_eq!(data["idle_timeout_seconds"], 3600);
    assert!(data["idle_remaining_seconds"].as_f64().unwrap() > 3599.0);
    assert_eq!(data["impl"], "hekaton-rs");
}

#[test]
fn the_hold_route_holds_ends_clamps_and_shows_in_health() {
    let r = rig();
    assert_eq!(body(&r.get("/health", Some(TOKEN)))["held"], false);
    let res = r.post("/hold", json!({"ms": 1500}));
    assert_eq!(res.status, 200);
    assert_eq!(body(&res), json!({"ok": true, "result": "held 1500 ms"}));
    assert_eq!(body(&r.get("/health", Some(TOKEN)))["held"], true);
    let res = r.post("/hold", json!({"end": true}));
    assert_eq!(body(&res), json!({"ok": true, "result": "released"}));
    assert_eq!(body(&r.get("/health", Some(TOKEN)))["held"], false);
    let res = r.post("/hold", json!({"ms": 90000}));
    assert_eq!(body(&res)["result"], "held 5000 ms");
    assert_eq!(r.post("/hold", json!({})).status, 400);
    r.fake.set_speaking(true);
    let res = r.post("/hold", json!({"ms": 500}));
    assert_eq!(
        body(&res),
        json!({"ok": true, "result": "ignored: Hekaton is speaking"})
    );
    assert_eq!(r.send("POST", "/hold", None, &json!({"ms": 1})).status, 401);
}

#[test]
fn health_with_no_token_is_401() {
    let r = rig();
    assert_eq!(r.get("/health", None).status, 401);
    assert_eq!(r.get("/health", Some("")).status, 401);
}

#[test]
fn health_says_when_the_caller_guard_is_off() {
    let r = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_REMOTE_CALLER", "1"),
    );
    let data = body(&r.get("/health", Some(TOKEN)));
    assert_eq!(data["remote_caller"], true);
    assert_eq!(data["caller_guard"], "protect_processes only");
}

#[test]
fn health_reports_the_registered_hotkey() {
    let r = rig();
    assert!(r.daemon.install_kill_hotkey().is_some());
    let data = body(&r.get("/health", Some(TOKEN)));
    assert_eq!(data["hotkey"], "ctrl+alt+shift+f12");
}

#[test]
fn the_hotkey_falls_back_when_the_first_chord_is_taken_and_toggles_pause() {
    let r = rig();
    r.fake.block_hotkeys(&["ctrl+alt+shift+f12"]);
    assert_eq!(
        r.daemon.install_kill_hotkey().as_deref(),
        Some("ctrl+alt+shift+pause")
    );
    assert!(r.fake.fire_kill_hotkey());
    assert!(r.daemon.computer().pause_flag().is_paused());
    assert_eq!(body(&r.get("/health", Some(TOKEN)))["paused"], true);
    assert!(r.fake.fire_kill_hotkey());
    assert!(!r.daemon.computer().pause_flag().is_paused());
}

#[test]
fn no_hotkey_at_all_is_not_an_error() {
    let r = rig();
    r.fake.block_hotkeys(&[
        "ctrl+alt+shift+f12",
        "ctrl+alt+shift+pause",
        "ctrl+shift+win+k",
    ]);
    assert_eq!(r.daemon.install_kill_hotkey(), None);
    assert_eq!(body(&r.get("/health", Some(TOKEN)))["hotkey"], Value::Null);
}

/// Every text block of a `/computer` answer, one per entry.
fn texts(data: &Value) -> Vec<String> {
    data["content"]
        .as_array()
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|b| b["text"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn the_first_chord_in_force_has_no_warning() {
    let r = rig();
    assert!(r.daemon.install_kill_hotkey().is_some());
    assert_eq!(r.daemon.hotkey_warning(), None);
    assert_eq!(
        body(&r.get("/health", Some(TOKEN)))["hotkey_warning"],
        Value::Null
    );
    let reply = body(&r.post("/computer", json!({"action": "cursor_position"})));
    assert!(
        !texts(&reply).iter().any(|t| t.contains("note:")),
        "{reply}"
    );
}

#[test]
fn a_fallback_chord_is_said_loudly_until_the_first_one_is_free() {
    let r = rig();
    r.fake.block_hotkeys(&["ctrl+alt+shift+f12"]);
    assert_eq!(
        r.daemon.install_kill_hotkey().as_deref(),
        Some("ctrl+alt+shift+pause")
    );
    let warning = r.daemon.hotkey_warning().expect("a warning");
    assert_eq!(
        warning,
        "the stop and resume key ctrl+alt+shift+f12 is held by another program; using \
         ctrl+alt+shift+pause until it is free, trying again every 10 s"
    );
    let health = body(&r.get("/health", Some(TOKEN)));
    assert_eq!(health["hotkey"], "ctrl+alt+shift+pause");
    assert_eq!(health["hotkey_warning"], warning.as_str());

    // the first tool reply carries it to the model, the next ones do not
    let first = body(&r.post("/computer", json!({"action": "cursor_position"})));
    let note = format!("note: {warning}. Tell the person which key stops Hekaton now.");
    assert_eq!(texts(&first).last(), Some(&note), "{first}");
    let second = body(&r.post("/computer", json!({"action": "cursor_position"})));
    assert!(
        !texts(&second).iter().any(|t| t.contains("note:")),
        "{second}"
    );
    let route = body(&r.post("/windows", json!({})));
    assert!(!route["result"].as_str().unwrap().contains("note:"));

    // the other program lets go: the backend moves to the first chord and the warning clears
    r.fake.free_hotkeys(&["ctrl+alt+shift+f12"]);
    assert_eq!(r.daemon.hotkey().as_deref(), Some("ctrl+alt+shift+f12"));
    assert_eq!(r.daemon.hotkey_warning(), None);
    let health = body(&r.get("/health", Some(TOKEN)));
    assert_eq!(health["hotkey"], "ctrl+alt+shift+f12");
    assert_eq!(health["hotkey_warning"], Value::Null);
    assert!(r.fake.fire_kill_hotkey());
    assert!(r.daemon.computer().pause_flag().is_paused());
}

#[test]
fn the_note_waits_for_a_reply_that_can_carry_it() {
    let r = rig();
    r.fake.block_hotkeys(&["ctrl+alt+shift+f12"]);
    r.daemon.install_kill_hotkey();
    // a refusal has no text of its own to add to; the note goes on the next good reply
    let refused = body(&r.post("/nope", json!({})));
    assert!(!refused["error"].as_str().unwrap().contains("note:"));
    let route = body(&r.post("/windows", json!({})));
    assert!(
        route["result"]
            .as_str()
            .unwrap()
            .ends_with("Tell the person which key stops Hekaton now."),
        "{route}"
    );
}

#[test]
fn no_chord_at_all_is_a_warning_too() {
    let r = rig();
    r.fake.block_hotkeys(&[
        "ctrl+alt+shift+f12",
        "ctrl+alt+shift+pause",
        "ctrl+shift+win+k",
    ]);
    assert_eq!(r.daemon.install_kill_hotkey(), None);
    let warning = r.daemon.hotkey_warning().expect("a warning");
    assert!(warning.contains("no other key could be had"), "{warning}");
    assert!(warning.contains("trying again every 10 s"), "{warning}");
    r.fake.free_hotkeys(&["ctrl+alt+shift+f12"]);
    assert_eq!(r.daemon.hotkey().as_deref(), Some("ctrl+alt+shift+f12"));
    assert_eq!(r.daemon.hotkey_warning(), None);
}

#[test]
fn no_hotkey_asked_for_is_no_warning() {
    let r = rig();
    r.fake.block_hotkeys(&["ctrl+alt+shift+f12"]);
    assert_eq!(r.daemon.hotkey_warning(), None);
}

#[test]
fn the_warning_says_whether_the_backend_tries_again() {
    assert_eq!(
        hotkey_warning_text("a", Some("a"), true),
        None,
        "the known key is in force"
    );
    let stays = hotkey_warning_text("a", Some("b"), false).unwrap();
    assert!(stays.contains("using b until Hekaton restarts"), "{stays}");
    assert!(!stays.contains("10 s"));
    let none = hotkey_warning_text("a", None, false).unwrap();
    assert!(none.contains("hekaton pause and hekaton resume"), "{none}");
}

#[test]
fn a_note_goes_after_the_content_or_the_result() {
    let mut content =
        json!({"ok": true, "result": "r", "content": [{"type": "text", "text": "r"}]});
    assert!(add_note(&mut content, "note: n"));
    assert_eq!(
        content["content"][1],
        json!({"type": "text", "text": "note: n"})
    );
    assert_eq!(content["result"], "r");
    let mut result = json!({"ok": true, "result": "r"});
    assert!(add_note(&mut result, "note: n"));
    assert_eq!(result["result"], "r\nnote: n");
    let mut refusal = json!({"ok": false, "error": "e"});
    assert!(!add_note(&mut refusal, "note: n"));
    assert_eq!(refusal, json!({"ok": false, "error": "e"}));
}

#[test]
fn every_post_needs_the_token_even_unknown_routes() {
    let r = rig();
    for path in [
        "/computer",
        "/nope",
        "/shutdown",
        "/batch",
        "/pause",
        "/approve",
        "/deny",
    ] {
        let res = r.send("POST", path, Some("wrong"), &json!({}));
        assert_eq!(res.status, 401, "{path}");
        assert_eq!(body(&res), json!({"error": "unauthorized"}));
        assert!(!res.shutdown);
        assert_eq!(r.send("POST", path, None, &json!({})).status, 401);
    }
    assert!(!r.daemon.computer().pause_flag().is_paused());
}

#[test]
fn any_other_get_is_404_and_other_methods_are_refused() {
    let r = rig();
    let res = r.get("/computer", Some(TOKEN));
    assert_eq!(res.status, 404);
    assert_eq!(body(&res), json!({"error": "not found"}));
    assert_eq!(r.get("/health?x=1", Some(TOKEN)).status, 404);
    assert_eq!(
        r.send("DELETE", "/health", Some(TOKEN), &Value::Null)
            .status,
        501
    );
}

#[test]
fn a_body_that_is_not_json_is_400() {
    let r = rig();
    let res = r.daemon.handle(&Request {
        method: "POST",
        path: "/computer",
        token: Some(TOKEN),
        body: b"{not json",
        peer: None,
    });
    assert_eq!(res.status, 400);
    assert!(
        body(&res)["error"]
            .as_str()
            .unwrap()
            .starts_with("bad json: ")
    );
}

#[test]
fn an_empty_body_is_an_empty_object_and_a_non_object_is_refused() {
    let r = rig();
    // empty body: a computer call with no action, which the core answers (unknown action)
    let res = r.daemon.handle(&Request {
        method: "POST",
        path: "/computer",
        token: Some(TOKEN),
        body: b"",
        peer: None,
    });
    assert_eq!(res.status, 400, "{:?}", body(&res));
    let res = r.post("/computer", json!([1, 2]));
    assert_eq!(res.status, 400);
    assert_eq!(body(&res)["error"], "tool args must be an object");
}

// ---------------------------------------------------------------------------------- /computer

#[test]
fn a_screenshot_comes_back_with_text_and_an_image() {
    let r = rig();
    let res = r.post("/computer", json!({"action": "screenshot"}));
    assert_eq!(res.status, 200);
    let data = body(&res);
    assert_eq!(data["ok"], true);
    let content = data["content"].as_array().unwrap();
    assert_eq!(content[0]["type"], "text");
    assert_eq!(content[1]["type"], "image");
    assert!(
        content[1]["mimeType"]
            .as_str()
            .unwrap()
            .starts_with("image/")
    );
    assert_eq!(data["result"], content[0]["text"]);
}

#[test]
fn a_failed_step_returns_400_with_structured_failure_fields() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let res = r.post(
        "/computer",
        json!({"actions": [{"action": "key", "text": "definitely not a key name"}]}),
    );
    assert_eq!(
        res.status, 400,
        "a failed action must not masquerade as success"
    );
    let data = body(&res);
    assert_eq!(data["ok"], false);
    assert_eq!(data["failed_step"], 1);
    assert!(
        data["result"]
            .as_str()
            .unwrap()
            .contains("step 1 (key) failed:")
    );
    assert!(!data["error"].as_str().unwrap().is_empty());
}

#[test]
fn a_successful_call_has_no_failure_fields() {
    let r = rig();
    let data = body(&r.post("/computer", json!({"action": "list_windows"})));
    assert_eq!(data["ok"], true);
    assert!(data.get("failed_step").is_none() && data.get("error").is_none());
}

#[test]
fn until_the_owner_acknowledges_only_reads_run() {
    let r = fresh_rig();
    assert_eq!(
        r.post("/computer", json!({"action": "list_windows"}))
            .status,
        200
    );
    let res = r.post(
        "/computer",
        json!({"action": "left_click", "coordinate": [1, 2]}),
    );
    assert_eq!(res.status, 400);
    let data = body(&res);
    assert_eq!(data["ok"], false);
    let error = data["error"].as_str().unwrap();
    assert!(
        error.contains("hekaton acknowledge") && error.contains("left_click"),
        "{error}"
    );
    assert!(r.fake.events().is_empty(), "nothing was sent");
}

#[test]
fn the_voice_route_takes_an_ears_words_and_a_spoken_stop() {
    let r = rig();
    assert_eq!(
        body(&r.post("/voice", json!({"event": "ready"}))),
        json!({"ok": true, "result": "heard"})
    );
    assert_eq!(
        body(&r.post("/voice", json!({"event": "done", "text": "Stop."}))),
        json!({"ok": true, "result": "paused"})
    );
    let res = r.post("/computer", json!({"action": "list_windows"}));
    assert_eq!(body(&res)["error"], "paused by user hotkey");
    assert_eq!(
        body(&r.post("/voice", json!({"event": "done", "text": "go on"}))),
        json!({"ok": true, "result": "resumed"})
    );
    let res = r.post("/voice", json!({"event": "shout"}));
    assert_eq!(res.status, 400);
    assert!(r.fake.events().is_empty(), "nothing was sent");
}

#[test]
fn a_paused_daemon_refuses_the_computer_route() {
    let r = rig();
    assert_eq!(
        body(&r.post("/pause", json!({}))),
        json!({"ok": true, "result": "paused"})
    );
    let res = r.post("/computer", json!({"action": "list_windows"}));
    assert_eq!(res.status, 400);
    assert_eq!(body(&res)["error"], "paused by user hotkey");
    assert_eq!(
        body(&r.post("/resume", json!({}))),
        json!({"ok": true, "result": "resumed"})
    );
    assert_eq!(
        r.post("/computer", json!({"action": "list_windows"}))
            .status,
        200
    );
}

#[test]
fn the_audit_log_gets_an_entry_for_a_computer_call() {
    let r = rig();
    r.post("/computer", json!({"action": "list_windows"}));
    let log = std::fs::read_to_string(r.paths.audit_log()).unwrap();
    assert!(
        log.contains("\"action\": \"computer\"") && log.contains("list_windows"),
        "{log}"
    );
}

// The R1c actions (shortcuts and recipes) used to answer "unknown action" through the daemon while the
// core already knew them: they are routed like every other computer action.
#[test]
fn the_shortcut_and_recipe_actions_reach_the_core_through_the_computer_route() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let list = body(&r.post("/computer", json!({"action": "recipe_list"})));
    assert_eq!(list["ok"], true, "{list}");
    let text = list["result"].as_str().unwrap();
    for bundled in ["open_url", "save_as", "note"] {
        assert!(text.contains(bundled), "{bundled} missing from {text}");
    }
    let win = body(&r.post(
        "/computer",
        json!({"action": "window", "op": "minimize", "window": "notepad.exe", "shot": false}),
    ));
    assert_eq!(win["ok"], true, "{win}");
    assert!(!win.to_string().contains("unknown action"), "{win}");
    assert_eq!(r.fake.window_ops().len(), 1);
    // folder without a path is the core's own complaint, not "unknown action"
    let folder = body(&r.post("/computer", json!({"action": "folder"})));
    assert!(!folder.to_string().contains("unknown action"), "{folder}");
    // recipe_save writes into the owner's recipes folder and recipe_list then shows it
    let save = body(&r.post(
        "/computer",
        json!({"action": "recipe_save", "name": "demo_recipe", "text": "a demo",
               "steps": [{"action": "key", "text": "ctrl+s"}], "shot": false}),
    ));
    assert_eq!(save["ok"], true, "{save}");
    assert!(r.paths.recipes_dir().join("demo_recipe.json").exists());
    let list = body(&r.post("/computer", json!({"action": "recipe_list"})));
    assert!(list["result"].as_str().unwrap().contains("demo_recipe"));
}

// ---------------------------------------------------------------------------------- /batch

#[test]
fn batch_must_carry_a_list_and_at_most_fifty_members() {
    let r = rig();
    let res = r.post("/batch", json!({"actions": "x"}));
    assert_eq!(res.status, 400);
    assert_eq!(
        body(&res),
        json!({"ok": false, "error": "actions must be a list"})
    );
    assert_eq!(r.post("/batch", json!([])).status, 400);
    let many: Vec<Value> = (0..51).map(|_| json!({"tool": "windows"})).collect();
    let res = r.post("/batch", json!({"actions": many}));
    assert_eq!(res.status, 400);
    assert_eq!(
        body(&res)["error"],
        "batch limit is 50 actions; no actions sent"
    );
}

#[test]
fn batch_runs_members_and_numbers_the_lines() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let res = r.post(
        "/batch",
        json!({"actions": [
            {"tool": "windows"},
            {"tool": "computer", "args": {"action": "cursor_position"}},
        ]}),
    );
    assert_eq!(res.status, 200);
    let data = body(&res);
    assert_eq!(data["ok"], true);
    let lines = data["results"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].as_str().unwrap().starts_with("step 1 windows: "));
    assert!(lines[1].as_str().unwrap().starts_with("step 2 computer: "));
    let content = data["content"].as_array().unwrap();
    assert_eq!(content[0]["text"], lines[0]);
    assert!(data.get("error").is_none());
}

#[test]
fn batch_stops_at_the_first_failure_unless_told_not_to() {
    let r = rig();
    let members = json!([{"tool": "nope"}, {"tool": "windows"}]);
    let res = r.post("/batch", json!({"actions": members}));
    assert_eq!(res.status, 400);
    let data = body(&res);
    assert_eq!(data["ok"], false);
    assert_eq!(data["results"].as_array().unwrap().len(), 1);
    assert_eq!(
        data["results"][0],
        "step 1 nope: error: unknown action: nope"
    );
    assert_eq!(
        data["error"],
        "batch partially executed or failed; inspect step results before retrying"
    );
    let res = r.post(
        "/batch",
        json!({"actions": members, "stop_on_error": false}),
    );
    let data = body(&res);
    assert_eq!(data["results"].as_array().unwrap().len(), 2);
    assert_eq!(res.status, 400, "still a failed batch");
}

#[test]
fn batch_refuses_nesting_and_non_objects() {
    let r = rig();
    let res = r.post(
        "/batch",
        json!({"actions": [{"tool": "batch", "args": {}}]}),
    );
    assert_eq!(
        body(&res)["results"][0],
        "step 1 invalid: error: batch members must be tools; nested batch not allowed"
    );
    let res = r.post("/batch", json!({"actions": ["windows"]}));
    assert_eq!(res.status, 400);
    assert!(
        body(&res)["results"][0]
            .as_str()
            .unwrap()
            .starts_with("step 1 invalid:")
    );
}

#[test]
fn batch_keeps_the_images_of_earlier_steps() {
    let r = rig();
    let res = r.post(
        "/batch",
        json!({"actions": [
            {"tool": "computer", "args": {"action": "screenshot"}},
            {"tool": "nope"},
        ]}),
    );
    let data = body(&res);
    let kinds: Vec<&str> = data["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["text", "text", "image", "text"]);
}

// ---------------------------------------------------------------------------------- panics

fn click(r: &Rig) -> Response {
    r.post(
        "/computer",
        json!({"action": "left_click", "coordinate": [50, 50], "shot": false}),
    )
}

#[test]
fn a_panic_in_the_core_is_an_error_answer_and_the_daemon_keeps_serving() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    r.fake.set_click_hook(|_, _| panic!("the backend blew up"));
    let res = click(&r);
    assert_eq!(res.status, 500);
    let data = body(&res);
    assert_eq!(data["ok"], false);
    let error = data["error"].as_str().unwrap();
    assert!(
        error.starts_with("internal error: ") && error.contains("the backend blew up"),
        "{error}"
    );
    // the panic was logged like any failed call
    let log = std::fs::read_to_string(r.paths.audit_log()).unwrap();
    // the reply is a length and a hash, never the text
    assert!(
        log.contains("\"ok\": false") && !log.contains("the backend blew up"),
        "{log}"
    );
    // still serving: the same route, other routes, auth, and the tool lock the panic poisoned
    assert_eq!(r.get("/health", Some(TOKEN)).status, 200);
    assert_eq!(r.get("/health", Some("wrong")).status, 401);
    assert_eq!(
        r.post("/computer", json!({"action": "list_windows"}))
            .status,
        200
    );
    assert_eq!(click(&r).status, 500, "a second panic is caught too");
    r.fake.set_click_hook(|_, _| {});
    let res = click(&r);
    assert_eq!(res.status, 200, "{:?}", body(&res));
    assert_eq!(body(&res)["ok"], true);
}

#[test]
fn a_panic_inside_a_batch_is_an_error_answer_for_that_request_only() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    r.fake
        .set_click_hook(|_, _| panic!("batch member exploded"));
    let res = r.post(
        "/batch",
        json!({"actions": [
            {"tool": "computer", "args": {"action": "list_windows"}},
            {"tool": "computer", "args": {"action": "left_click", "coordinate": [50, 50], "shot": false}},
        ]}),
    );
    assert_eq!(res.status, 500);
    assert!(
        body(&res)["error"]
            .as_str()
            .unwrap()
            .contains("batch member exploded")
    );
    assert_eq!(r.get("/health", Some(TOKEN)).status, 200);
}

// ---------------------------------------------------------------------------------- shutdown, unknown

#[test]
fn shutdown_answers_then_asks_the_server_to_stop() {
    let r = rig();
    let res = r.post("/shutdown", json!({}));
    assert_eq!(res.status, 200);
    assert_eq!(body(&res), json!({"ok": true, "result": "shutting down"}));
    assert!(res.shutdown);
    assert!(
        !r.post("/computer", json!({"action": "list_windows"}))
            .shutdown
    );
}

#[test]
fn an_unknown_route_is_a_400_that_names_it_and_is_logged() {
    let r = rig();
    let res = r.post("/frobnicate", json!({}));
    assert_eq!(res.status, 400);
    assert_eq!(
        body(&res),
        json!({"ok": false, "error": "unknown action: frobnicate"})
    );
    let log = std::fs::read_to_string(r.paths.audit_log()).unwrap();
    assert!(
        log.contains("frobnicate") && log.contains("\"ok\": false"),
        "{log}"
    );
}

#[test]
fn three_identical_failures_get_a_hint() {
    let r = rig();
    let mut last = Value::Null;
    for _ in 0..3 {
        last = body(&r.post("/frobnicate", json!({})));
    }
    let error = last["error"].as_str().unwrap();
    assert!(
        error.contains("failed 3 times with these arguments"),
        "{error}"
    );
}

// ---------------------------------------------------------------------------------- idle

#[test]
fn the_daemon_goes_idle_only_after_the_timeout_and_a_request_restarts_the_count() {
    let r = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_IDLE_MIN", "15"),
    );
    assert!(!r.daemon.idle_expired());
    r.clock.advance(Duration::from_secs(899));
    assert!(!r.daemon.idle_expired());
    r.clock.advance(Duration::from_secs(2));
    assert!(r.daemon.idle_expired());
    r.post("/computer", json!({"action": "list_windows"}));
    assert!(
        !r.daemon.idle_expired(),
        "a request arrived: the countdown starts over"
    );
}

#[test]
fn idle_minutes_zero_disables_the_exit() {
    let r = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_IDLE_MIN", "0"),
    );
    r.clock.advance(Duration::from_secs(1_000_000));
    assert!(!r.daemon.idle_expired());
    let data = body(&r.get("/health", Some(TOKEN)));
    assert_eq!(data["idle_remaining_seconds"], -1.0);
}

// ---------------------------------------------------------------------------------- warm-up gate

#[test]
fn an_ocr_call_waits_for_the_warmup_but_a_plain_call_does_not() {
    let tmp_gate = Arc::new(WarmGate::with_cap(Duration::from_millis(300)));
    let r = rig();
    let daemon =
        Daemon::new(r.daemon.computer().clone(), TOKEN, 1).with_warm_gate(tmp_gate.clone());
    tmp_gate.begin();
    let send = |v: Value| {
        let bytes = serde_json::to_vec(&v).unwrap();
        daemon.handle(&Request {
            method: "POST",
            path: "/computer",
            token: Some(TOKEN),
            body: &bytes,
            peer: None,
        })
    };
    let t = std::time::Instant::now();
    send(json!({"action": "list_windows"}));
    assert!(
        t.elapsed() < Duration::from_millis(250),
        "list_windows never waits"
    );
    let t = std::time::Instant::now();
    send(json!({"action": "find_text", "text": "x"}));
    assert!(
        t.elapsed() >= Duration::from_millis(250),
        "find_text waited for the cap"
    );
    tmp_gate.finish();
    let t = std::time::Instant::now();
    send(json!({"action": "find_text", "text": "x"}));
    assert!(t.elapsed() < Duration::from_millis(250));
}

// ---------------------------------------------------------------------------------- legacy routes

#[test]
fn the_windows_route_lists_windows_and_notes_an_unchanged_repeat() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let first = body(&r.post("/windows", json!({})));
    assert_eq!(first["ok"], true);
    assert!(first["result"].as_str().unwrap().contains("Notepad"));
    r.clock.advance(Duration::from_secs(4));
    let again = body(&r.post("/windows", json!({})));
    let text = again["result"].as_str().unwrap();
    assert!(
        text.contains("(same result as 4s ago, nothing has changed."),
        "{text}"
    );
}

#[test]
fn the_read_routes_work_before_acknowledgement_and_while_paused_except_files() {
    let r = fresh_rig();
    r.window("Notepad", "notepad.exe");
    assert_eq!(r.post("/windows", json!({})).status, 200);
    let res = r.post("/snapshot", json!({}));
    assert_eq!(res.status, 200, "{:?}", body(&res));
    let shot = r.post("/screenshot", json!({}));
    assert_eq!((shot.status, shot.content_type), (200, "image/png"));
    let dir = r.tmp.path().to_string_lossy().to_string();
    assert_eq!(r.post("/files", json!({"path": dir})).status, 200);
    r.post("/pause", json!({}));
    assert_eq!(r.post("/windows", json!({})).status, 200);
    assert_eq!(r.post("/screenshot", json!({})).status, 200);
    let res = r.post("/files", json!({"path": dir}));
    assert_eq!(
        res.status, 400,
        "files is not a read-only route for the pause flag"
    );
    assert_eq!(body(&res)["error"], "paused by user hotkey");
}

#[test]
fn the_screenshot_route_answers_with_png_bytes() {
    let r = rig();
    let res = r.post("/screenshot", json!({}));
    assert_eq!(res.status, 200);
    assert_eq!(res.content_type, "image/png");
    assert_eq!(&res.body[..8], b"\x89PNG\r\n\x1a\n");
}

#[test]
fn the_files_route_lists_a_folder() {
    let r = rig();
    let dir = r.tmp.path().join("listing");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("alpha.txt"), "a").unwrap();
    let res = r.post(
        "/files",
        json!({"path": dir.to_string_lossy(), "sort": "name"}),
    );
    assert_eq!(res.status, 200, "{:?}", body(&res));
    assert!(body(&res)["result"].as_str().unwrap().contains("alpha.txt"));
    let res = r.post("/files", json!({}));
    assert_eq!(body(&res)["error"], "missing required argument 'path'");
}

#[test]
fn input_routes_are_refused_until_acknowledged_by_their_own_name() {
    let r = fresh_rig();
    for route in ["click", "type", "key", "scroll", "drag", "hover", "open"] {
        let res = r.post(&format!("/{route}"), json!({"target": "1,2"}));
        assert_eq!(res.status, 400, "{route}");
        let error = body(&res)["error"].as_str().unwrap().to_string();
        assert!(error.contains(&format!("the {route} action")), "{error}");
    }
    assert!(r.fake.events().is_empty());
}

#[test]
fn the_key_route_presses_the_combo() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let res = r.post("/key", json!({"combo": "ctrl+s"}));
    assert_eq!(res.status, 200, "{:?}", body(&res));
    let data = body(&res);
    assert_eq!(data["ok"], true);
    assert!(
        data["result"].as_str().unwrap().contains("pressed ctrl+s"),
        "{data}"
    );
    assert!(!r.fake.events().is_empty());
}

#[test]
fn the_type_route_types_and_can_press_enter() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let res = r.post("/type", json!({"text": "hi", "enter": true}));
    assert_eq!(res.status, 200, "{:?}", body(&res));
    assert!(
        body(&res)["result"]
            .as_str()
            .unwrap()
            .contains("typed 2 chars")
    );
    assert_eq!(r.fake.typed_text(), "hi");
}

#[test]
fn the_click_route_hits_the_screen_point_it_was_given() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    let res = r.post("/click", json!({"target": "100,50"}));
    assert_eq!(res.status, 200, "{:?}", body(&res));
    let clicked = r
        .fake
        .events()
        .iter()
        .any(|e| format!("{e:?}").contains("x: 100, y: 50"));
    assert!(clicked, "{:?}", r.fake.events());
}

#[test]
fn what_the_legacy_routes_cannot_do_is_refused_with_a_reason() {
    let r = rig();
    let res = r.post("/click", json!({"target": "12"}));
    assert_eq!(res.status, 400);
    assert!(
        body(&res)["error"]
            .as_str()
            .unwrap()
            .contains("computer tool")
    );
    let res = r.post("/key", json!({"combo": "a", "window": "w1"}));
    assert_eq!(res.status, 400);
    assert!(body(&res)["error"].as_str().unwrap().contains("window="));
}

#[test]
fn the_legacy_routes_share_the_rate_cap() {
    let r = rig();
    let mut refused = None;
    for i in 0..=crate::state::RATE_CAP {
        let res = r.post("/windows", json!({}));
        if res.status != 200 {
            refused = Some((i, body(&res)));
            break;
        }
    }
    let (i, data) = refused.expect("the 51st call in a second is refused");
    assert_eq!(i, crate::state::RATE_CAP);
    assert_eq!(data["error"], "rate limit exceeded");
}

#[test]
fn the_hotkey_candidates_are_the_python_chain() {
    let names: Vec<String> = hotkey_candidates().into_iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        [
            "ctrl+alt+shift+f12",
            "ctrl+alt+shift+pause",
            "ctrl+shift+win+k"
        ]
    );
    assert!(
        !names.iter().any(|n| n.ends_with("shift+k")),
        "the contested combo stays out"
    );
}

#[test]
fn approve_and_deny_answer_a_chat_code_and_refuse_one_that_is_not_waiting() {
    let r = rig();
    for path in ["/approve", "/deny"] {
        let res = r.post(path, json!({"code": "ZZ2Z"}));
        assert_eq!(res.status, 400, "{path}");
        assert_eq!(body(&res)["ok"], false);
        let why = body(&res)["error"].as_str().unwrap().to_string();
        assert!(why.contains("no waiting approval ZZ2Z"), "{why}");
        assert_eq!(r.post(path, json!({})).status, 400, "no code at all");
    }
}

// ------------------------------------------------------------------ 0.5.1 driving sign and stop

#[test]
fn the_sign_is_armed_from_owner_config_with_the_recommended_defaults() {
    use crate::backend::{DrivingSign, SignLook, StopKey};
    let r = rig();
    assert!(r.daemon.arm_driving_sign());
    assert_eq!(
        r.fake.armed_sign(),
        Some(DrivingSign {
            look: SignLook::Glow,
            cursor: true,
            stop: StopKey::ShiftEsc,
            capture_visible: false,
            hand_back: true,
            hand_back_keys: false,
        })
    );
    let picked = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_DRIVING_SIGN", "Off")
            .with("HEKATON_DRIVING_CURSOR", "0")
            .with("HEKATON_STOP_KEY", "pause")
            .with("HEKATON_HAND_BACK", "0"),
    );
    assert!(picked.daemon.arm_driving_sign());
    assert_eq!(
        picked.fake.armed_sign(),
        Some(DrivingSign {
            look: SignLook::Off,
            cursor: false,
            stop: StopKey::Pause,
            capture_visible: false,
            hand_back: false,
            hand_back_keys: false,
        })
    );
}

#[test]
fn an_unknown_value_keeps_the_default_and_everything_off_arms_nothing() {
    use crate::backend::{SignLook, StopKey};
    let typo = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_DRIVING_SIGN", "viewfinder")
            .with("HEKATON_STOP_KEY", "esc 3"),
    );
    assert!(typo.daemon.arm_driving_sign());
    let sign = typo.fake.armed_sign().unwrap();
    assert_eq!(sign.look, SignLook::Glow);
    assert_eq!(sign.stop, StopKey::ShiftEsc);
    assert!(
        !sign.stop.needs_hook() && !sign.hand_back_keys,
        "the default installs no keyboard hook"
    );
    assert!(sign.hand_back, "hand-back is on by default, mouse only");
    let off = rig_with(
        MapEnv::new()
            .with("HEKATON_ACKNOWLEDGED", "1")
            .with("HEKATON_DRIVING_SIGN", "off")
            .with("HEKATON_DRIVING_CURSOR", "0")
            .with("HEKATON_STOP_KEY", "off")
            .with("HEKATON_HAND_BACK", "off"),
    );
    assert!(!off.daemon.arm_driving_sign());
    assert_eq!(off.fake.armed_sign(), None);
}

#[test]
fn the_sign_settings_come_from_config_json_too() {
    use crate::backend::{SignLook, StopKey};
    let r = rig();
    std::fs::create_dir_all(r.paths.config().parent().unwrap()).unwrap();
    std::fs::write(
        r.paths.config(),
        r#"{"driving_sign": "off", "stop_key": "esc_hold", "driving_cursor": false}"#,
    )
    .unwrap();
    let sign = r.daemon.computer().config().driving_sign();
    assert_eq!(sign.look, SignLook::Off);
    assert_eq!(sign.stop, StopKey::EscHold);
    assert!(!sign.cursor);
}

#[test]
fn a_call_cannot_switch_the_sign_or_the_stop_off() {
    let r = rig();
    assert!(r.daemon.arm_driving_sign());
    let before = r.fake.armed_sign();
    let res = r.post(
        "/computer",
        json!({"action": "screenshot", "driving_sign": "off", "stop_key": "off", "driving_cursor": false,
               "driving_sign_capture": "visible"}),
    );
    let _ = res;
    assert!(r.daemon.arm_driving_sign());
    assert_eq!(r.fake.armed_sign(), before);
    assert_eq!(r.daemon.computer().config().driving_sign(), before.unwrap());
}

#[test]
fn the_sign_stays_out_of_captures_unless_the_owner_says_visible() {
    let r = rig();
    assert!(r.daemon.arm_driving_sign());
    assert!(
        !r.fake.armed_sign().unwrap().capture_visible,
        "default hidden"
    );
    for (value, visible) in [
        ("visible", true),
        (" Visible ", true),
        ("hidden", false),
        ("on", false),
        ("1", false),
    ] {
        let x = rig_with(
            MapEnv::new()
                .with("HEKATON_ACKNOWLEDGED", "1")
                .with("HEKATON_DRIVING_SIGN_CAPTURE", value),
        );
        assert!(x.daemon.arm_driving_sign());
        assert_eq!(
            x.fake.armed_sign().unwrap().capture_visible,
            visible,
            "{value:?}"
        );
    }
    let j = rig();
    std::fs::create_dir_all(j.paths.config().parent().unwrap()).unwrap();
    std::fs::write(j.paths.config(), r#"{"driving_sign_capture": "visible"}"#).unwrap();
    assert!(j.daemon.arm_driving_sign());
    assert!(j.fake.armed_sign().unwrap().capture_visible, "config.json");
    let res = r.post(
        "/computer",
        json!({"action": "screenshot", "driving_sign_capture": "visible"}),
    );
    let _ = res;
    assert!(r.daemon.arm_driving_sign());
    assert!(
        !r.fake.armed_sign().unwrap().capture_visible,
        "a call cannot make it visible"
    );
}

#[test]
fn the_simple_stop_pauses_and_never_resumes() {
    let r = rig();
    assert!(r.daemon.arm_driving_sign());
    assert!(r.fake.fire_simple_stop());
    assert!(r.daemon.computer().pause_flag().is_paused());
    assert!(r.fake.fire_simple_stop(), "a second stop keeps it stopped");
    assert!(r.daemon.computer().pause_flag().is_paused());
    let res = r.post(
        "/computer",
        json!({"action": "left_click", "coordinate": [5, 5]}),
    );
    assert_eq!(res.status, 400);
    // The old chord still works alongside, and still toggles.
    assert!(r.daemon.install_kill_hotkey().is_some());
    assert!(r.fake.fire_kill_hotkey());
    assert!(!r.daemon.computer().pause_flag().is_paused());
}

#[test]
fn shift_esc_pauses_and_the_chord_resumes() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    assert!(r.daemon.arm_driving_sign());
    assert_eq!(
        r.fake.armed_sign().unwrap().stop,
        crate::backend::StopKey::ShiftEsc
    );
    assert_eq!(
        r.daemon.install_kill_hotkey().as_deref(),
        Some("ctrl+alt+shift+f12")
    );
    let click = || {
        r.post(
            "/computer",
            json!({"action": "left_click", "coordinate": [5, 5]}),
        )
    };
    assert_eq!(click().status, 200, "acts before the stop");
    // A person presses Shift+Esc while Hekaton acts.
    assert!(r.fake.fire_simple_stop());
    assert!(r.daemon.computer().pause_flag().is_paused());
    let res = click();
    assert_eq!(res.status, 400);
    assert_eq!(body(&res)["error"], "paused by user hotkey");
    // Then Ctrl+Alt+Shift+F12: resumed, and the next step acts.
    assert!(r.fake.fire_kill_hotkey());
    assert!(!r.daemon.computer().pause_flag().is_paused());
    assert_eq!(click().status, 200, "acts again after the chord");
}

#[test]
fn acting_steps_tell_the_backend_and_looks_do_not() {
    let r = rig();
    r.window("Notepad", "notepad.exe");
    assert!(r.daemon.arm_driving_sign());
    let before = r.fake.driving_calls();
    let _ = r.post("/computer", json!({"action": "screenshot"}));
    assert_eq!(r.fake.driving_calls(), before, "a look is not driving");
    let res = r.post(
        "/computer",
        json!({"action": "left_click", "coordinate": [50, 50]}),
    );
    assert_eq!(res.status, 200, "{:?}", body(&res));
    assert!(r.fake.driving_calls() > before, "a click is driving");
}

/// What the AI receives is the same with the sign armed and driving as with it off: full-screen,
/// window-scoped and zoom pictures, byte for byte, and their text. (The fake has no real screen;
/// on Windows the sign is kept out of captures by the OS, checked live by the ignored test
/// `sign_never_reaches_a_capture` in hekaton-win.)
#[test]
fn replies_are_byte_identical_with_the_sign_on_and_off() {
    let calls = [
        json!({"action": "screenshot"}),
        json!({"action": "screenshot", "scope": "Notepad"}),
        json!({"action": "zoom", "region": [20, 20, 120, 90]}),
        json!({"action": "left_click", "coordinate": [50, 50]}),
        json!({"action": "screenshot"}),
    ];
    let run = |sign_on: bool| -> Vec<Value> {
        let r = if sign_on {
            rig()
        } else {
            rig_with(
                MapEnv::new()
                    .with("HEKATON_ACKNOWLEDGED", "1")
                    .with("HEKATON_DRIVING_SIGN", "off")
                    .with("HEKATON_DRIVING_CURSOR", "0")
                    .with("HEKATON_STOP_KEY", "off")
                    .with("HEKATON_HAND_BACK", "off"),
            )
        };
        r.window("Notepad", "notepad.exe");
        assert_eq!(r.daemon.arm_driving_sign(), sign_on);
        calls
            .iter()
            .map(|c| {
                r.clock.advance(Duration::from_millis(400));
                let mut v = body(&r.post("/computer", c.clone()));
                strip_timings(&mut v);
                v
            })
            .collect()
    };
    let on = run(true);
    let off = run(false);
    assert_eq!(on.len(), off.len());
    for (i, (a, b)) in on.iter().zip(&off).enumerate() {
        assert_eq!(a, b, "call {i}: {}", calls[i]);
    }
    // And the pictures really are there to compare.
    let images = on
        .iter()
        .flat_map(|v| v["content"].as_array().cloned().unwrap_or_default())
        .filter(|c| c["type"] == "image")
        .count();
    assert!(images >= 3, "{images} images");
}

/// Wall-clock fields and the random fence id round each reply (`<<screen 1a2b3c>>`) differ
/// between any two runs; everything else must match.
fn strip_timings(v: &mut Value) {
    match v {
        Value::String(s) => {
            let mut out = String::with_capacity(s.len());
            let mut rest = s.as_str();
            while let Some(i) = rest.find("<<") {
                out.push_str(&rest[..i]);
                let tail = &rest[i..];
                let end = tail.find(">>").map_or(tail.len(), |e| e + 2);
                let fence = &tail[..end];
                match fence.rsplit_once(' ') {
                    Some((head, id))
                        if id
                            .trim_end_matches(">>")
                            .chars()
                            .all(|c| c.is_ascii_hexdigit()) =>
                    {
                        out.push_str(head);
                        out.push_str(" ID>>");
                    }
                    _ => out.push_str(fence),
                }
                rest = &tail[end..];
            }
            out.push_str(rest);
            *s = out;
        }
        Value::Object(m) => {
            for key in ["ms", "elapsed_ms", "took_ms", "duration_ms"] {
                m.remove(key);
            }
            for x in m.values_mut() {
                strip_timings(x);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(strip_timings),
        _ => {}
    }
}

#[test]
fn a_job_keeps_the_sign_up_until_it_ends_and_a_stop_ends_it_too() {
    let r = rig();
    let minute = Some(std::time::Duration::from_secs(60));
    assert_eq!(r.post("/job", json!({})).status, 200);
    assert_eq!(
        r.post("/job", json!({})).status,
        200,
        "the heartbeat is the same word"
    );
    r.post("/job", json!({"end": true}));
    let end = Some(std::time::Duration::ZERO);
    assert_eq!(r.fake.jobs(), [minute, minute, end], "an end is not a stop");
    r.post("/pause", json!({}));
    assert_eq!(r.fake.jobs().last(), Some(&None), "a stop takes it down");
    let said = r.fake.jobs().len();
    r.post("/job", json!({}));
    assert_eq!(
        r.fake.jobs().len(),
        said,
        "nothing comes up while it is stopped"
    );
}

#[test]
fn status_says_who_paused_it_until_the_resume() {
    let r = rig();
    let health = |r: &Rig| body(&r.get("/health", Some(TOKEN)));
    assert_eq!(health(&r)["paused_by"], Value::Null);
    assert_eq!(health(&r)["paused_at"], Value::Null);
    r.post("/pause", json!({"by": "Talk, on your stop"}));
    let h = health(&r);
    assert_eq!(h["paused"], true);
    assert_eq!(h["paused_by"], "Talk, on your stop");
    assert!(h["paused_at"].as_u64().unwrap() > 1_700_000_000, "{h}");
    // a program that pauses again on finding it paused does not take the stop over
    r.post("/pause", json!({"by": "another program"}));
    assert_eq!(health(&r)["paused_by"], "Talk, on your stop");
    r.post("/resume", json!({}));
    assert_eq!(health(&r)["paused"], false);
    assert_eq!(health(&r)["paused_by"], Value::Null);
    // a pause that names no one, a long name, a name with a line break
    r.post("/pause", json!({}));
    assert_eq!(health(&r)["paused_by"], "hekaton pause from a program");
    r.post("/resume", json!({}));
    r.post("/pause", json!({"by": format!("x\n{}", "y".repeat(200))}));
    let by = health(&r)["paused_by"].as_str().unwrap().to_string();
    assert_eq!(by.chars().count(), 80);
    assert!(!by.contains('\n'));
    r.post("/resume", json!({}));
    // a spoken stop
    r.post("/voice", json!({"event": "ready"}));
    r.post("/voice", json!({"event": "done", "text": "Stop."}));
    assert_eq!(health(&r)["paused_by"], "a spoken \"stop\"");
}

#[test]
fn the_stop_key_and_a_hand_back_say_which_they_were() {
    let flag = crate::state::PauseFlag::new();
    assert_eq!(flag.why(), None);
    flag.set(true);
    assert_eq!(flag.why().unwrap().0, "unknown");
    flag.note("the stop key Shift+Esc"); // nobody named it yet: the first name given counts
    assert_eq!(flag.why().unwrap().0, "the stop key Shift+Esc");
    flag.note("Talk, finding it stopped");
    assert_eq!(
        flag.why().unwrap().0,
        "the stop key Shift+Esc",
        "the first one keeps it"
    );
    assert!(!flag.toggle());
    assert_eq!(flag.why(), None);
    assert!(flag.toggle());
    flag.note("the stop and resume key");
    assert_eq!(flag.why().unwrap().0, "the stop and resume key");
    crate::state::stop_cause("a hand-back");
    assert_eq!(crate::state::take_stop_cause(), Some("a hand-back"));
    assert_eq!(crate::state::take_stop_cause(), None);
}

#[test]
fn a_hand_back_pause_tells_the_next_caller_what_happened_and_what_lets_it_go() {
    let flag = crate::state::PauseFlag::new();
    flag.set(true);
    assert_eq!(
        flag.refusal(),
        "paused by user hotkey",
        "no cause: as before"
    );
    flag.set(false);
    flag.set(true);
    flag.note("the stop key Shift+Esc");
    assert_eq!(
        flag.refusal(),
        "paused by user hotkey",
        "the stop key: as before"
    );
    flag.set(false);
    flag.set(true);
    flag.note("taking back the mouse or keyboard while it acted");
    let said = flag.refusal();
    let mut lines = said.lines();
    assert_eq!(
        lines.next(),
        Some("paused by user hotkey"),
        "Talk reads the first line"
    );
    let why = lines.next().unwrap_or_default();
    assert!(
        why.contains("took back the mouse") && why.contains("hekaton resume"),
        "{why}"
    );
}
