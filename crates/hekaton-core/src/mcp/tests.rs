//! Ported from `test_20261008_speed_fixes.py` (W7), `test_20261008b_cli_shim.py` (the shim half) and
//! `test_shim_results.py`, plus the byte comparison with the Python server's own `list_tools`.

use serde_json::{Value, json};

use super::*;
use crate::actions::ACTIONS_SORTED;

/// `list_tools` of the Python shim, dumped on 2026-10-08 (see `tests/parity/`).
const PYTHON_LIST_TOOLS: &str = include_str!("../../../../tests/parity/python_list_tools.json");

fn python_tool() -> Value {
    let all: Value = serde_json::from_str(PYTHON_LIST_TOOLS).expect("fixture parses");
    all.as_array().expect("an array")[0].clone()
}

fn defaults() -> ShimDefaults {
    ShimDefaults {
        coords: "pixels".into(),
        only_apps: Vec::new(),
        ask_first: false,
    }
}

fn payload(v: Value) -> Map<String, Value> {
    let args = v.as_object().cloned().expect("an object");
    match build_payload(&args, &defaults()).expect("builds") {
        Value::Object(m) => m,
        other => panic!("not an object: {other}"),
    }
}

// ---------------------------------------------------------------------------------- definition

#[test]
fn the_description_is_cross_platform_and_stays_whole_when_loaded_up_front() {
    let tool = python_tool();
    // 2026-12-17: it named "Windows/macOS" until chase needed the room. It names no system now,
    // which says the same thing.
    assert!(!TOOL_DESCRIPTION.contains("Windows") && !TOOL_DESCRIPTION.contains("macOS"));
    // 2026-12-07 round 1b: the description outgrew the legacy Python one (2,527) on purpose (batch
    // example, goto, frame rule; see tool_schema.rs). The bound now is Claude Code's 4,096-character
    // cut for a tool loaded up front, with room to spare.
    assert!(tool["description"].as_str().unwrap().chars().count() > 2000);
    // round 1j: the batch example gained its wait_for_text step back (+42; the waiting tasks went
    // from 1 call to 3 or 4 without it); the text view text is the one nearest 4,096
    // 2026-12-15: 3,820 with the line for loop and if
    // 2026-12-17: +~100 for copy_text
    assert!(TOOL_DESCRIPTION.chars().count() < 3930);
}

#[test]
fn the_schema_preserves_legacy_property_types_and_adds_bounded_options() {
    let tool = python_tool();
    let ours = Value::Object(input_schema());
    let old = tool["inputSchema"]["properties"].as_object().unwrap();
    for (key, property) in old {
        assert_eq!(ours["properties"][key]["type"], property["type"], "{key}");
        if let Some(items) = property.get("items") {
            assert_eq!(&ours["properties"][key]["items"], items);
        }
    }
    assert_eq!(ours["properties"]["actions"]["maxItems"], 50);
    assert_eq!(ours["properties"]["compact"]["type"], "boolean");
}

#[test]
fn the_python_dump_has_exactly_one_tool_with_the_expected_name() {
    let all: Value = serde_json::from_str(PYTHON_LIST_TOOLS).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 1);
    assert_eq!(all[0]["name"], TOOL_NAME);
}

#[test]
fn the_definition_stays_within_its_budget() {
    let size = TOOL_DESCRIPTION.chars().count()
        + serde_json::to_string(&Value::Object(input_schema()))
            .unwrap()
            .chars()
            .count();
    // 2026-10-29: +34 over the 4175 baseline for approval_code (chat-code approvals)
    // 2026-12-06: +27 for the `hidden` flag; round 1 raises it to 4800 on purpose (fill, the
    // untrusted-content markers line), see tool_schema.rs
    // 2026-12-07: round 1b raises it to 5500 (batch example, goto, frame rule), see tool_schema.rs
    // 2026-12-07: round 1d raises it to 5700 (new text, until, find_text whole page)
    // 2026-12-07: round 1e raises it to 5750 (a fill example with real labels), see tool_schema.rs
    // 2026-12-07: round 1f raises it to 5800 (a batch step waits for its target)
    // 2026-12-07: round 1h raises it to 5900 (near, literal), see tool_schema.rs
    // 2026-12-07: round 1i raises it to 5950 (the batch example shows until and near)
    // 2026-12-15: raised to 6130 (one line for loop and if), see tool_schema.rs
    // 2026-12-17: raised to 6245 (copy_text and into), see tool_schema.rs
    assert!((2732..=6245).contains(&size), "{size}");
}

#[test]
fn the_schema_has_no_titles_and_every_old_parameter_plus_the_new_ones() {
    let schema = Value::Object(input_schema());
    let props = schema["properties"].as_object().unwrap();
    // no JSON-schema `title` annotations; `title` itself is the excel chart's parameter
    assert!(props.values().all(|p| p.get("title").is_none()));
    assert!(schema.get("title").is_none());
    for name in [
        "action",
        "coordinate",
        "start_coordinate",
        "text",
        "scroll_direction",
        "scroll_amount",
        "duration",
        "repeat",
        "region",
        "actions",
        "display",
        "only_apps",
        "allow_irreversible",
        "button",
        "double",
        "nth",
        "old",
        "new",
        "timeout",
        "expect",
        "filter",
        "limit",
        "allow_destructive",
        "shot",
        "shot_long",
        "wake",
    ] {
        assert!(props.contains_key(name), "{name}");
    }
    assert_eq!(props["shot"], json!({"type": "boolean"}));
    assert_eq!(props["shot_long"], json!({"type": "integer"}));
}

#[test]
fn the_shortcut_and_recipe_parameters_have_the_right_types() {
    let schema = Value::Object(input_schema());
    let props = &schema["properties"];
    assert_eq!(props["window"], json!({"type": "string"}));
    assert_eq!(props["op"], json!({"type": "string"}));
    assert_eq!(
        props["rect"],
        json!({"items": {"type": "integer"}, "type": "array"})
    );
    assert_eq!(
        props["at"],
        json!({"items": {"type": "number"}, "type": "array"})
    );
    for name in ["path", "view", "sort", "name", "save_to"] {
        assert_eq!(props[name], json!({"type": "string"}), "{name}");
    }
    assert_eq!(props["list"], json!({"type": "integer"}));
    assert_eq!(props["overwrite"], json!({"type": "boolean"}));
    assert_eq!(props["params"], json!({"type": "object"}));
    assert_eq!(
        props["steps"],
        json!({"items": {"type": "object"}, "type": "array"})
    );
}

#[test]
fn the_description_names_every_action_and_the_advice() {
    for action in ACTIONS_SORTED
        .iter()
        .filter(|a| !crate::actions::VOICE_ONLY.contains(a))
    {
        assert!(TOOL_DESCRIPTION.contains(action), "{action}");
    }
    for action in ["window", "folder", "recipe_list", "recipe_save"] {
        assert!(TOOL_DESCRIPTION.contains(action), "{action}");
    }
    for needle in [
        "shot=false",
        "shot_long",
        "wake=true",
        "actions=[",
        "expect",
        "Prefer recipe/window/folder to clicking",
        "recipe_save it with params, not literals",
        "on_fail",
        "when {text|gone_text|title}",
        "at=[fx, fy]",
        "save_to",
        "list=n",
        "rect [x,y,w,h]",
    ] {
        assert!(TOOL_DESCRIPTION.contains(needle), "{needle}");
    }
    assert!(!TOOL_DESCRIPTION.contains("Always refused"));
}

#[test]
fn no_em_dashes_in_the_tool_definition() {
    assert!(!TOOL_DESCRIPTION.contains('\u{2014}'));
    assert!(!INPUT_SCHEMA_JSON.contains('\u{2014}'));
}

// ---------------------------------------------------------------------------------- the payload

#[test]
fn a_bare_call_is_a_screenshot_with_the_fixed_fields_only() {
    let p = payload(json!({}));
    assert_eq!(
        Value::Object(p),
        json!({
            "action": "screenshot", "coordinate": null, "start_coordinate": null, "text": "",
            "scroll_direction": "down", "scroll_amount": 3, "duration": 1.0, "repeat": 1,
            "region": null, "allow_irreversible": false, "coords": "pixels", "only_apps": []
        })
    );
}

// 2026-10-30: a bare `wait` must not look like a named one, or the daemon sleeps the shim's 1.0 in
// full instead of returning when the screen settles.
#[test]
fn a_wait_sends_its_duration_only_when_the_caller_named_one() {
    let bare = payload(json!({"action": "wait"}));
    assert!(!bare.contains_key("duration"), "{bare:?}");
    let named = payload(json!({"action": "wait", "duration": 60}));
    assert_eq!(named["duration"], json!(60.0));
    let other = payload(json!({"action": "hold_key", "text": "a"}));
    assert_eq!(other["duration"], json!(1.0));
}

#[test]
fn unset_extras_are_not_sent_so_old_payloads_are_unchanged() {
    let p = payload(json!({"action": "left_click", "coordinate": [5, 6]}));
    for key in [
        "button",
        "double",
        "nth",
        "old",
        "new",
        "expect",
        "filter",
        "limit",
        "wake",
        "timeout",
        "window",
        "op",
        "rect",
        "at",
        "path",
        "view",
        "sort",
        "list",
        "name",
        "params",
        "steps",
        "save_to",
        "overwrite",
        "shot",
        "shot_long",
        "display",
        "scope",
        "allow_destructive",
        "approval_code",
    ] {
        assert!(!p.contains_key(key), "{key}");
    }
    assert_eq!(p["coordinate"], json!([5, 6]));
}

#[test]
fn set_extras_are_sent() {
    let p = payload(json!({
        "action": "read", "text": "Notepad", "filter": "save", "limit": 5, "button": "right",
        "double": true, "nth": 2, "old": "a", "new": "", "expect": {"text": "x"}, "wake": true,
        "display": 2, "shot": false, "shot_long": 800, "allow_destructive": true,
        "approval_code": "ab3d", "approvable": "card", "approval_token": "t"
    }));
    assert_eq!(p["filter"], "save");
    assert_eq!(p["limit"], 5);
    assert_eq!(p["text"], "Notepad");
    assert_eq!(p["button"], "right");
    assert_eq!(p["double"], true);
    assert_eq!(p["nth"], 2);
    assert_eq!(p["old"], "a");
    assert_eq!(
        p["new"], "",
        "new is sent whenever it was given, even empty"
    );
    assert_eq!(p["expect"], json!({"text": "x"}));
    assert_eq!(p["wake"], true);
    assert_eq!(p["display"], 2);
    assert_eq!(p["shot"], false);
    assert_eq!(p["shot_long"], 800);
    assert_eq!(p["allow_destructive"], true);
    assert_eq!(p["approval_code"], "ab3d");
    // only the server sets these; a model's copy is dropped
    assert!(!p.contains_key("approvable") && !p.contains_key("approval_token"));
}

#[test]
fn the_timeout_only_rides_with_the_two_wait_actions() {
    let p = payload(json!({"action": "wait_for_text", "text": "Done"}));
    assert_eq!(p["timeout"], json!(10.0));
    let p = payload(json!({"action": "wait_for_file", "text": "C:/a", "timeout": 3}));
    assert_eq!(p["timeout"], json!(3.0));
    // round 1f: a click, press, fill or read_field waits up to `timeout` for its target, so a given
    // timeout rides along; only the waits get the 10 s default
    let p = payload(json!({"action": "left_click", "timeout": 3}));
    assert_eq!(p["timeout"], json!(3.0));
    let p = payload(json!({"action": "click_text", "text": "Go"}));
    assert!(!p.contains_key("timeout"));
}

#[test]
fn the_shortcut_parameters_reach_the_daemon() {
    let p = payload(
        json!({"action": "window", "op": "move", "window": "w4", "rect": [0, 0, 800, 600]}),
    );
    assert_eq!(
        (p["op"].as_str(), p["window"].as_str()),
        (Some("move"), Some("w4"))
    );
    assert_eq!(p["rect"], json!([0, 0, 800, 600]));
    let p = payload(json!({
        "action": "folder", "path": "C:\\x", "view": "details", "sort": "date_modified desc", "list": 3
    }));
    assert_eq!(p["path"], "C:\\x");
    assert_eq!(p["view"], "details");
    assert_eq!(p["sort"], "date_modified desc");
    assert_eq!(p["list"], 3);
    let p = payload(json!({"action": "left_click", "at": [0.5, 0.25], "window": "Game"}));
    assert_eq!(p["at"], json!([0.5, 0.25]));
    assert_eq!(p["window"], "Game");
    let p = payload(
        json!({"action": "screenshot", "save_to": "C:\\t\\a.png", "window": "front", "shot": false}),
    );
    assert_eq!(p["save_to"], "C:\\t\\a.png");
    assert_eq!(p["shot"], false);
}

#[test]
fn the_recipe_parameters_reach_the_daemon() {
    let p =
        payload(json!({"action": "recipe", "name": "save_as", "params": {"path": "C:\\a.txt"}}));
    assert_eq!(p["name"], "save_as");
    assert_eq!(p["params"], json!({"path": "C:\\a.txt"}));
    let p = payload(json!({
        "action": "recipe_save", "name": "x", "text": "d", "params": {"p": {"required": true}},
        "steps": [{"action": "type", "text": "{p}"}], "overwrite": true
    }));
    assert_eq!(p["steps"], json!([{"action": "type", "text": "{p}"}]));
    assert_eq!(p["overwrite"], true);
    assert_eq!(p["text"], "d");
    // an empty params object is still "set" (Python sends anything that is not None)
    let p = payload(json!({"action": "recipe_save", "params": {}}));
    assert_eq!(p["params"], json!({}));
}

#[test]
fn the_excel_parameters_reach_the_daemon() {
    let p = payload(json!({
        "action": "excel", "op": "write", "workbook": "x1", "sheet": "Data", "range": "B2",
        "values": [[1, "=A1", null, true]], "formulas": true, "path": "C:/t/a.xlsx",
        "overwrite": true, "name": "Extra"
    }));
    assert_eq!(p["op"], "write");
    assert_eq!(p["workbook"], "x1");
    assert_eq!(p["sheet"], "Data");
    assert_eq!(p["range"], "B2");
    assert_eq!(p["values"], json!([[1, "=A1", null, true]]));
    assert_eq!(p["formulas"], true);
    assert_eq!(p["overwrite"], true);
    let bare = payload(json!({"action": "excel", "op": "new"}));
    for key in ["workbook", "sheet", "range", "values", "formulas"] {
        assert!(!bare.contains_key(key), "{key}");
    }
    let bad = build_payload(
        json!({"action": "excel", "values": "x"})
            .as_object()
            .unwrap(),
        &defaults(),
    );
    assert!(bad.is_err());
}

#[test]
fn the_excel_format_chart_and_pivot_parameters_reach_the_daemon() {
    let p = payload(json!({
        "action": "excel", "op": "format_conditional", "workbook": "x1", "range": "D2:D9",
        "rule": "between", "value": 0, "value2": 2.5, "color": "#FFC7CE", "kind": "pie",
        "title": "T", "anchor": "H2", "rows": "Region", "columns": "Product",
        "sum_field": "Qty"
    }));
    assert_eq!(p["rule"], "between");
    assert_eq!(p["value"], json!(0.0), "a zero threshold is still sent");
    assert_eq!(p["value2"], json!(2.5));
    for (key, want) in [
        ("color", "#FFC7CE"),
        ("kind", "pie"),
        ("title", "T"),
        ("anchor", "H2"),
        ("rows", "Region"),
        ("columns", "Product"),
        ("sum_field", "Qty"),
    ] {
        assert_eq!(p[key], want, "{key}");
    }
    let bare = payload(json!({"action": "excel", "op": "new"}));
    for key in [
        "rule",
        "value",
        "value2",
        "color",
        "kind",
        "title",
        "anchor",
        "rows",
        "columns",
        "sum_field",
    ] {
        assert!(!bare.contains_key(key), "{key}");
    }
    let bad = build_payload(
        json!({"action": "excel", "value": "x"})
            .as_object()
            .unwrap(),
        &defaults(),
    );
    assert!(bad.is_err());
}

#[test]
fn a_batch_replaces_the_payload_and_keeps_the_top_level_options() {
    let p = payload(json!({
        "action": "batch", "text": "ignored too",
        "actions": [{"action": "open_app", "text": "notepad"}],
        "shot": false, "shot_long": 640, "display": 2, "only_apps": ["notepad.exe"],
        "allow_destructive": true
    }));
    assert_eq!(
        p["actions"],
        json!([{"action": "open_app", "text": "notepad"}])
    );
    assert!(!p.contains_key("action") && !p.contains_key("text"));
    assert_eq!(p["shot"], false);
    assert_eq!(p["shot_long"], 640);
    assert_eq!(p["display"], 2);
    assert_eq!(p["only_apps"], json!(["notepad.exe"]));
    assert_eq!(p["allow_destructive"], true);
    assert_eq!(p["coords"], "pixels");
}

// Ported from test_20261008d_scope_shim.py::test_scope_rides_at_the_top_level_so_it_covers_a_batch
// and test_scope_is_not_sent_when_not_set.
#[test]
fn scope_rides_at_the_top_level_so_it_covers_a_batch() {
    let game = "Slay the Spire 2";
    let p = payload(json!({"action": "screenshot", "scope": game}));
    assert_eq!(p["scope"], game);
    let p = payload(json!({"scope": game, "actions": [
        {"action": "left_click", "coordinate": [1, 2]}, {"action": "screenshot"}]}));
    assert_eq!(p["scope"], game);
    assert_eq!(p["actions"].as_array().map(Vec::len), Some(2));
    assert!(!p["actions"][0].as_object().unwrap().contains_key("scope"));
}

#[test]
fn scope_is_not_sent_when_not_set() {
    assert!(!payload(json!({"action": "screenshot"})).contains_key("scope"));
    assert!(!payload(json!({"action": "screenshot", "scope": ""})).contains_key("scope"));
}

#[test]
fn an_empty_actions_list_is_not_a_batch() {
    let p = payload(json!({"action": "list_windows", "actions": []}));
    assert_eq!(p["action"], "list_windows");
    assert!(!p.contains_key("actions"));
}

// round 1k (audit): the owner's list was only a default, and a call's own list won, so a model
// could widen its own limit (it did once, to list a Notepad window). Now it is a ceiling.
#[test]
fn the_owner_allowlist_is_a_ceiling_a_call_may_only_narrow() {
    let d = ShimDefaults {
        coords: "norm1000".into(),
        only_apps: vec!["calc.exe".into(), "msedge.exe".into()],
        ask_first: false,
    };
    let build = |v: Value| {
        build_payload(v.as_object().unwrap(), &d).map(|p| match p {
            Value::Object(m) => m,
            _ => unreachable!(),
        })
    };
    let p = build(json!({"action": "screenshot"})).unwrap();
    assert_eq!(p["only_apps"], json!(["calc.exe", "msedge.exe"]));
    assert_eq!(p["coords"], "norm1000");
    let p = build(json!({"only_apps": null})).unwrap();
    assert_eq!(p["only_apps"], json!(["calc.exe", "msedge.exe"]));
    // narrow: a subset, or one window of an allowed app
    let p = build(json!({"only_apps": ["MSEdge.exe:Directory"]})).unwrap();
    assert_eq!(p["only_apps"], json!(["MSEdge.exe:Directory"]));
    // widen: refused, with the limit named
    let e = build(json!({"only_apps": ["calc.exe", "notepad.exe"]})).unwrap_err();
    assert!(
        e.0.starts_with("refused, nothing ran: only_apps names notepad.exe, outside the owner's app limit (allowed: calc.exe, msedge.exe)"),
        "{}",
        e.0
    );
    let e = build(json!({"only_apps": []})).unwrap_err();
    assert!(
        e.0.contains("only_apps=[] would lift the owner's app limit"),
        "{}",
        e.0
    );
    // the batch route carries the same top-level list
    let e = build(json!({"actions": [{"action": "screenshot"}], "only_apps": ["notepad.exe"]}))
        .unwrap_err();
    assert!(e.0.contains("outside the owner's app limit"), "{}", e.0);
    // no owner list: a call's list stands, even an empty one
    let open = ShimDefaults {
        coords: "pixels".into(),
        only_apps: Vec::new(),
        ask_first: false,
    };
    let p = build_payload(
        json!({"only_apps": ["notepad.exe"]}).as_object().unwrap(),
        &open,
    )
    .unwrap();
    assert_eq!(p["only_apps"], json!(["notepad.exe"]));
    let p = build_payload(json!({"only_apps": []}).as_object().unwrap(), &open).unwrap();
    assert_eq!(p["only_apps"], json!([]));
}

#[test]
fn null_for_an_optional_parameter_is_accepted() {
    let p = payload(
        json!({"action": "screenshot", "coordinate": null, "only_apps": null, "shot_long": null}),
    );
    assert_eq!(p["action"], "screenshot");
    assert!(!p.contains_key("shot_long"));
}

#[test]
fn the_wrong_type_is_a_clear_error() {
    let bad = |v: Value| {
        build_payload(v.as_object().unwrap(), &defaults())
            .unwrap_err()
            .0
    };
    assert!(bad(json!({"action": 5})).contains("action"));
    assert!(bad(json!({"coordinate": "1,2"})).contains("coordinate"));
    assert!(bad(json!({"coordinate": [1, "x"]})).contains("integers"));
    assert!(bad(json!({"actions": [1]})).contains("objects"));
    assert!(bad(json!({"shot": "maybe"})).contains("boolean"));
    assert!(bad(json!({"limit": 1.5})).contains("integer"));
    assert!(bad(json!({"expect": []})).contains("object"));
}

#[test]
fn numbers_and_flags_are_accepted_loosely_like_pydantic_does() {
    let p = payload(
        json!({"coordinate": [640.0, "360"], "limit": "7", "wake": "yes", "scroll_amount": 2.0}),
    );
    assert_eq!(p["coordinate"], json!([640, 360]));
    assert_eq!(p["limit"], 7);
    assert_eq!(p["wake"], true);
    assert_eq!(p["scroll_amount"], 2);
}

// ---------------------------------------------------------------------------------- the reply

fn reply(code: u16, data: Value) -> Reply {
    reply_from_daemon("computer", code, data.to_string().as_bytes())
}

const PNG: &str = "ZmFrZS1wbmctcHJlc2VydmVk";

#[test]
fn error_flags_follow_the_python_rules() {
    for (data, code) in [
        (json!({"ok": false, "error": "button missing"}), 200),
        (json!({"result": "error: button missing"}), 200),
        (json!({"error": "unauthorized"}), 401),
    ] {
        let r = reply(code, data);
        assert!(r.is_error);
        assert!(r.blocks.iter().any(|b| matches!(b, Block::Text(_))));
    }
}

#[test]
fn a_partial_failure_keeps_text_and_images_then_the_error() {
    let r = reply(
        200,
        json!({"ok": false, "error": "third action failed", "content": [
            {"type": "text", "text": "first action sent"},
            {"type": "image", "data": PNG, "mimeType": "image/png"}]}),
    );
    assert!(r.is_error);
    assert_eq!(r.blocks[0], Block::Text("first action sent".into()));
    assert_eq!(
        r.blocks[1],
        Block::Image {
            data: PNG.into(),
            mime: "image/png".into()
        }
    );
    assert_eq!(
        r.blocks[2],
        Block::Text("error: third action failed".into())
    );
}

#[test]
fn native_content_passes_through() {
    let r = reply(
        200,
        json!({"ok": true, "content": [
            {"type": "text", "text": "screenshot"},
            {"type": "image", "data": PNG, "mimeType": "image/jpeg"}]}),
    );
    assert!(!r.is_error);
    assert_eq!(
        r.blocks[1],
        Block::Image {
            data: PNG.into(),
            mime: "image/jpeg".into()
        }
    );
}

#[test]
fn a_result_without_content_becomes_one_text_block() {
    let r = reply(200, json!({"ok": true, "result": "clicked"}));
    assert_eq!(r.blocks, vec![Block::Text("clicked".into())]);
    assert!(!r.is_error);
}

#[test]
fn a_failed_step_is_an_error_even_though_the_call_was_ok() {
    // the daemon answers ok:true with failed_step/error beside the text; the shim flags it
    let text = "step 2 (key) failed: no window";
    let r = reply(
        200,
        json!({"ok": true, "result": text, "failed_step": 2, "error": "no window",
               "content": [{"type": "text", "text": text}]}),
    );
    assert!(r.is_error);
    assert_eq!(
        r.blocks,
        vec![Block::Text(text.into())],
        "the error text is already there"
    );
}

#[test]
fn an_empty_answer_is_ok_or_an_http_error() {
    assert_eq!(
        reply_from_daemon("computer", 200, b""),
        Reply {
            blocks: vec![Block::Text("ok".into())],
            is_error: false,
            frame: None,
        }
    );
    let r = reply_from_daemon("computer", 500, b"{}");
    assert!(r.is_error);
    assert_eq!(r.blocks, vec![Block::Text("error: HTTP 500".into())]);
}

#[test]
fn a_malformed_block_is_reported_after_the_good_ones() {
    let r = reply(
        200,
        json!({"ok": true, "content": [{"type": "text", "text": "fine"}, {"type": "audio"}]}),
    );
    assert_eq!(r.blocks[0], Block::Text("fine".into()));
    assert_eq!(
        r.blocks[1],
        Block::Text("error: malformed daemon content".into())
    );
    assert!(r.is_error, "a block that starts with error: flags the call");
}

#[test]
fn invalid_json_is_an_error_with_the_status() {
    let r = reply_from_daemon("computer", 500, b"not-json");
    assert!(r.is_error);
    let Block::Text(t) = &r.blocks[0] else {
        panic!("text expected")
    };
    assert!(t.contains("HTTP 500") && t.contains("not-json"), "{t}");
    let r = reply_from_daemon("computer", 200, b"[1, 2]");
    assert!(r.is_error, "an array is not an object");
}

#[test]
fn the_timeout_message_says_the_outcome_is_unknown() {
    let m = timeout_message("computer");
    assert!(m.contains("Outcome unknown") && m.contains("computer timed out"));
}

// Round 1f (live 0.4.3-dev): `until` was in the schema but build_payload never passed it, so
// `click_text until=...` silently ran without it. Every schema key set on a call must reach the
// daemon; a batch carries its call-level `view`.
#[test]
fn every_schema_key_set_on_a_call_reaches_the_daemon() {
    let schema = input_schema();
    let props = schema["properties"].as_object().unwrap();
    for (key, p) in props {
        let sample = match (p["type"].as_str(), p["items"]["type"].as_str()) {
            (Some("string"), _) => json!("x"),
            (Some("integer"), _) => json!(2),
            (Some("number"), _) => json!(1.5),
            (Some("boolean"), _) => json!(true),
            (Some("object"), _) => json!({"a": 1}),
            (Some("array"), Some("integer")) => json!([1, 2]),
            (Some("array"), Some("number")) => json!([0.5, 0.5]),
            (Some("array"), Some("string")) => json!(["x"]),
            (Some("array"), Some("object")) => json!([{"action": "wait"}]),
            (Some("array"), _) => json!([[1]]),
            other => panic!("{key}: {other:?}"),
        };
        let mut args = serde_json::Map::new();
        args.insert(key.clone(), sample);
        let payload = build_payload(&args, &defaults()).unwrap_or_else(|e| panic!("{key}: {e:?}"));
        assert!(payload.get(key).is_some(), "{key} was dropped: {payload}");
    }
    let mut args = serde_json::Map::new();
    args.insert("actions".into(), json!([{"action": "press", "text": "1"}]));
    args.insert("view".into(), json!("text"));
    let payload = build_payload(&args, &defaults()).unwrap();
    assert_eq!(payload["view"], "text", "{payload}");
}

// 2026-12-15: `when`, `else` and an object as `until` are no parameters of the tool. A lone loop used
// to lose them here, and its steps would have run with no condition at all.
#[test]
fn a_lone_loop_or_if_keeps_its_condition() {
    let rule = json!({"action": "loop", "when": {"text": "Cue"}, "until": {"text": "Done"},
        "repeat": 5, "steps": [{"action": "key", "text": "y"}], "only_apps": ["a.exe"],
        "shot": false, "display": null});
    let p = payload(rule);
    assert_eq!(
        p["actions"],
        json!([{"action": "loop", "when": {"text": "Cue"}, "until": {"text": "Done"},
                "repeat": 5, "steps": [{"action": "key", "text": "y"}]}])
    );
    assert!(!p.contains_key("action"));
    assert_eq!(p["only_apps"], json!(["a.exe"]));
    assert_eq!(p["shot"], json!(false));
    // a misspelt key goes along, so the daemon can refuse it
    let p = payload(json!({"action": "if", "wen": {"text": "Cue"}, "steps": [{"action": "wait"}]}));
    assert_eq!(p["actions"][0]["wen"], json!({"text": "Cue"}));
}

// 2026-12-18: a chase or a follow sent as the call itself was refused every time: the fixed fields
// every call carries stood next to its own, and it takes none of them.
#[test]
fn a_lone_chase_or_follow_carries_only_what_the_caller_sent() {
    let p = payload(
        json!({"action": "chase", "text": "Catch", "repeat": 3, "timeout": 8,
        "shot": false, "session_id": "s1", "region": null}),
    );
    assert_eq!(
        p["actions"],
        json!([{"action": "chase", "text": "Catch", "repeat": 3, "timeout": 8}])
    );
    assert!(!p.contains_key("action"));
    assert_eq!(p["shot"], json!(false));
    assert_eq!(p["session_id"], json!("s1"));
    let p = payload(json!({"action": "follow", "coordinate": [217, 117], "axis": "x"}));
    assert_eq!(
        p["actions"],
        json!([{"action": "follow", "coordinate": [217, 117], "axis": "x"}])
    );
    // a key neither takes goes along, so the daemon can refuse it by name
    let p = payload(json!({"action": "chase", "text": "Catch", "times": 3}));
    assert_eq!(p["actions"][0]["times"], json!(3));
}

#[test]
fn only_the_owners_setting_turns_ask_first_on() {
    let args = |v: serde_json::Value| v.as_object().unwrap().clone();
    let click = args(json!({"action": "left_click", "coordinate": [1, 2], "ask_first": true}));
    let plain = build_payload(&click, &defaults()).unwrap();
    assert_eq!(plain.get("ask_first"), None, "a call cannot ask for it");
    let on = ShimDefaults {
        ask_first: true,
        ..defaults()
    };
    let click = args(json!({"action": "left_click", "coordinate": [1, 2], "ask_first": false}));
    assert_eq!(
        build_payload(&click, &on).unwrap()["ask_first"],
        true,
        "nor turn it off"
    );
}
