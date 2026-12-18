//! The `computer` tool's action vocabulary. Port of the constants at the top of
//! `computer.py` plus the route lists in `daemon.py`.

/// Actions that aim at a screen point (computer.py `POINTER_ACTIONS`).
pub const POINTER_ACTIONS: [&str; 12] = [
    "left_click",
    "right_click",
    "middle_click",
    "double_click",
    "triple_click",
    "left_click_drag",
    "mouse_move",
    "scroll",
    "left_mouse_down",
    "left_mouse_up",
    "click_text",
    "replace_word",
];

/// The rest of computer.py `ACTIONS` (everything that is not a pointer action).
pub const OTHER_ACTIONS: [&str; 37] = [
    "press",
    "shortcut",
    "chase",
    "follow",
    "screenshot",
    "zoom",
    "cursor_position",
    "type",
    "key",
    "hold_key",
    "wait",
    "open_app",
    "goto",
    "file_dialog",
    "fill",
    "copy_text",
    "find_text",
    "read_field",
    "clipboard_get",
    "clipboard_set",
    "wait_for_text",
    "wait_for_file",
    "list_windows",
    "read",
    "list_files",
    "read_text",
    "window",
    "folder",
    "recipe",
    "recipe_list",
    "recipe_save",
    "status",
    "excel",
    "loop",
    "if",
    "listen",
    "say",
];

/// Actions that only read state or touch the OS clipboard, never a window. They skip the
/// human-input wait and target restore (computer.py `_PASSIVE_ACTIONS`).
pub const PASSIVE_ACTIONS: [&str; 17] = [
    "screenshot",
    "zoom",
    "cursor_position",
    "wait",
    "find_text",
    "read_field",
    "clipboard_get",
    "clipboard_set",
    "wait_for_text",
    "wait_for_file",
    "list_windows",
    "read",
    "list_files",
    "recipe_list",
    "status",
    "listen",
    "say",
];

/// Actions a client may use BEFORE the owner has acknowledged hekaton: reads only. `clipboard_set`
/// is excluded because it changes state the user owns (computer.py `ACK_EXEMPT_ACTIONS`).
pub const ACK_EXEMPT_ACTIONS: [&str; 16] = [
    "screenshot",
    "zoom",
    "cursor_position",
    "wait",
    "find_text",
    "read_field",
    "clipboard_get",
    "wait_for_text",
    "wait_for_file",
    "list_windows",
    "read",
    "list_files",
    "recipe_list",
    "status",
    "listen",
    "say",
];

/// Text-only answers: a batch ending in one of these skips the trailing screenshot
/// (computer.py `_NO_TRAILING_SHOT`).
pub const NO_TRAILING_SHOT: [&str; 17] = [
    "screenshot",
    "zoom",
    "cursor_position",
    "find_text",
    "read_field",
    "clipboard_get",
    "list_windows",
    "read",
    "list_files",
    "read_text",
    "folder",
    "recipe_list",
    "recipe_save",
    "status",
    "excel",
    "listen",
    "say",
];

/// Routes the daemon answers before acknowledgement (daemon.py `READ_ONLY_ACTIONS` plus `files`).
pub const ACK_EXEMPT_ROUTES: [&str; 4] = ["windows", "snapshot", "screenshot", "files"];

/// Routes whose outcome is reported back with a delta (daemon.py `REPORTABLE_ACTIONS`).
pub const REPORTABLE_ACTIONS: [&str; 6] = ["click", "type", "key", "scroll", "drag", "hover"];

/// Every action name in the order Python's `sorted(ACTIONS)` lists them (the "unknown action"
/// message prints this).
pub const ACTIONS_SORTED: [&str; 49] = [
    "chase",
    "click_text",
    "clipboard_get",
    "clipboard_set",
    "copy_text",
    "cursor_position",
    "double_click",
    "excel",
    "file_dialog",
    "fill",
    "find_text",
    "folder",
    "follow",
    "goto",
    "hold_key",
    "if",
    "key",
    "left_click",
    "left_click_drag",
    "left_mouse_down",
    "left_mouse_up",
    "list_files",
    "list_windows",
    "listen",
    "loop",
    "middle_click",
    "mouse_move",
    "open_app",
    "press",
    "read",
    "read_field",
    "read_text",
    "recipe",
    "recipe_list",
    "recipe_save",
    "replace_word",
    "right_click",
    "say",
    "screenshot",
    "scroll",
    "shortcut",
    "status",
    "triple_click",
    "type",
    "wait",
    "wait_for_file",
    "wait_for_text",
    "window",
    "zoom",
];

/// Steps for the person's voice. The tool description does not name them: it is at Claude Code's
/// 4,096-character cut, and they matter only once an ear hears the person, so the reply that
/// carries the person's first words teaches them (see `crate::voice::said_line`).
pub const VOICE_ONLY: [&str; 2] = ["listen", "say"];

/// The full name behind a friendly alias (`click` is `left_click`, `hover` is `mouse_move`).
pub fn alias_of(action: &str) -> Option<&'static str> {
    match action.trim() {
        "click" => Some("left_click"),
        "hover" => Some("mouse_move"),
        _ => None,
    }
}

/// Round 1h (O): a call that carries both a non-empty `actions` list and its own `action` (other
/// than "batch"). Only the list used to run and the rest was dropped without a word (2026-12-07
/// bench: `{"actions":[left_click ...],"action":"fill","params":{...}}` ran the click, never the
/// fill). The refusal text, or `None` for a well-formed call.
pub fn mixed_call_error(args: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let has_list = args
        .get("actions")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|a| !a.is_empty());
    let action = args
        .get("action")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    (has_list && !action.is_empty() && action != "batch").then(|| {
        format!(
            "refused, nothing ran: this call has both actions=[...] and action={action:?}. Put \
             every step inside actions, or send one action without actions"
        )
    })
}

/// `args` with the aliases of [`alias_of`] replaced by the real action names, in the call itself, in
/// every batch step and in the steps a loop or if holds. Anything else is left exactly as it came.
pub fn resolve_aliases(args: &serde_json::Value) -> serde_json::Value {
    fn fix(v: &mut serde_json::Value, depth: u32) {
        let name = v.get("action").and_then(serde_json::Value::as_str);
        if let Some(full) = name.and_then(alias_of) {
            v["action"] = serde_json::Value::from(full);
        }
        // a call, its actions, a loop's steps, an if's lists: nothing nests deeper
        if depth < 3 {
            for key in ["actions", "steps", "else"] {
                if let Some(list) = v.get_mut(key).and_then(serde_json::Value::as_array_mut) {
                    for step in list.iter_mut().filter(|s| s.is_object()) {
                        fix(step, depth + 1);
                    }
                }
            }
        }
    }
    let mut out = args.clone();
    fix(&mut out, 0);
    out
}

/// Is `action` one of the 43 actions the `computer` tool knows?
pub fn is_action(action: &str) -> bool {
    POINTER_ACTIONS.contains(&action) || OTHER_ACTIONS.contains(&action)
}

/// Is `action` a pointer action?
pub fn is_pointer(action: &str) -> bool {
    POINTER_ACTIONS.contains(&action)
}

/// Does `action` skip the human-input wait?
pub fn is_passive(action: &str) -> bool {
    PASSIVE_ACTIONS.contains(&action)
}

/// Is this `excel` with `op: read`, the one Excel call that changes nothing? It is observation like
/// `read`: it runs under `read_only` and while the gaming lock is on. Every other op is acting.
pub fn is_excel_read(action: &str, op: &str) -> bool {
    action == "excel" && op.trim().eq_ignore_ascii_case("read")
}

/// May `action` run before the owner has acknowledged?
pub fn is_ack_exempt(action: &str) -> bool {
    ACK_EXEMPT_ACTIONS.contains(&action)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from tests/test_20260924_decisions.py::test_every_exempt_action_is_a_read.
    #[test]
    fn every_exempt_action_is_a_read() {
        assert!(!ACK_EXEMPT_ACTIONS.contains(&"clipboard_set"));
        for a in ACK_EXEMPT_ACTIONS {
            assert!(is_action(a), "{a} is not an action");
            assert!(!is_pointer(a), "{a} is a pointer action");
        }
        for a in ["screenshot", "list_windows", "cursor_position", "read"] {
            assert!(ACK_EXEMPT_ACTIONS.contains(&a));
        }
    }

    #[test]
    fn the_action_set_has_the_documented_size() {
        assert_eq!(POINTER_ACTIONS.len() + OTHER_ACTIONS.len(), 49); // 2026-12-18: + shortcut; 2026-12-18: + listen, say; 2026-12-18: + follow; 2026-12-06: + fill; 2026-12-07: + goto; 2026-12-15: + loop, if; 2026-12-17: + copy_text, chase
        assert!(PASSIVE_ACTIONS.iter().all(|a| is_action(a)));
        assert!(NO_TRAILING_SHOT.iter().all(|a| is_action(a)));
        assert!(!is_action("nope"));
    }

    #[test]
    fn exempt_is_passive_minus_clipboard_set() {
        let derived: Vec<&str> = PASSIVE_ACTIONS
            .iter()
            .copied()
            .filter(|a| *a != "clipboard_set")
            .collect();
        assert_eq!(derived, ACK_EXEMPT_ACTIONS);
    }

    #[test]
    fn the_sorted_list_is_sorted_and_complete() {
        let mut expect: Vec<&str> = POINTER_ACTIONS
            .iter()
            .chain(OTHER_ACTIONS.iter())
            .copied()
            .collect();
        expect.sort_unstable();
        assert_eq!(ACTIONS_SORTED.to_vec(), expect);
    }

    #[test]
    fn only_an_excel_read_counts_as_a_look() {
        assert!(is_excel_read("excel", "read"));
        assert!(is_excel_read("excel", " READ "));
        assert!(!is_excel_read("excel", "write"));
        assert!(!is_excel_read("read", "read"));
        assert!(!is_passive("excel") && !is_ack_exempt("excel"));
    }

    #[test]
    fn click_and_hover_are_aliases_alone_and_in_batches() {
        let one = resolve_aliases(&serde_json::json!({"action": "click", "coordinate": [1, 2]}));
        assert_eq!(one["action"], "left_click");
        let many = resolve_aliases(&serde_json::json!({"actions": [
            {"action": "hover"}, {"action": "click"}, {"action": "key"}, {"action": "left_click"}
        ]}));
        let names: Vec<&str> = many["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["action"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["mouse_move", "left_click", "key", "left_click"]);
        assert!(!is_action("click") && is_action(alias_of("hover").unwrap()));
    }

    #[test]
    fn goto_is_an_acting_action_that_needs_the_acknowledgement() {
        assert!(is_action("goto") && !is_pointer("goto"));
        assert!(!is_passive("goto") && !is_ack_exempt("goto"));
        assert!(
            !NO_TRAILING_SHOT.contains(&"goto"),
            "it returns the picture"
        );
    }

    #[test]
    fn no_pointer_action_is_passive() {
        assert!(POINTER_ACTIONS.iter().all(|a| !is_passive(a)));
    }
}
