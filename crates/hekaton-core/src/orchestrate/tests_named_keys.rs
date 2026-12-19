//! The `shortcut` action and the ask-first Delete keys over a fake desktop (2026-12-18).
// Most of these use the Windows tables; on a Mac the helpers they share go unused.
#![cfg_attr(target_os = "macos", allow(dead_code, unused_imports))]

use serde_json::{Value, json};

use super::ToolOutcome;
use super::testkit::Kit;
use crate::backend::fake::InputEvent;
use crate::backend::{Backend, Element, Rect, Role};
use crate::env::MapEnv;
use crate::keys::Key;

fn kit() -> Kit {
    Kit::with_env(MapEnv::new().with("HEKATON_SAFETY_PROFILE", "open"))
}

fn call(kit: &Kit, mut v: Value) -> ToolOutcome {
    v["scope"] = json!(false);
    v["shot"] = json!(false);
    kit.computer.execute(&v, &kit.who)
}

fn asking(kit: &Kit, mut v: Value) -> ToolOutcome {
    v["ask_first"] = json!(true);
    v["approvable"] = json!("card");
    call(kit, v)
}

/// The keys pressed down, in order.
fn downs(kit: &Kit) -> Vec<Key> {
    kit.fake
        .events()
        .iter()
        .filter_map(|e| match e {
            InputEvent::KeyDown(k) => Some(*k),
            _ => None,
        })
        .collect()
}

fn text(out: &ToolOutcome) -> String {
    out.result
        .clone()
        .or_else(|| out.error.clone())
        .unwrap_or_default()
}

fn focus(kit: &Kit, role: Role, name: &str) {
    kit.fake.set_focused(Some(
        Element::new("f", role, name).at(Rect::new(20, 20, 60, 40)),
    ));
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_named_command_presses_the_programs_own_chord() {
    let kit = kit();
    kit.front("Inbox - me@x.com - Gmail - Google Chrome", "chrome.exe", 7);
    let out = call(&kit, json!({"action": "shortcut", "text": "new tab"}));
    assert!(out.ok, "{out:?}");
    assert!(
        text(&out).starts_with("new tab (browser): pressed ctrl+t"),
        "{}",
        text(&out)
    );
    assert_eq!(downs(&kit), vec![Key::Ctrl, Key::Char('t')]);
    // the web app in the tab answers first
    let out = call(&kit, json!({"action": "shortcut", "text": "reply all"}));
    assert!(
        text(&out).starts_with("reply all (Gmail)"),
        "{}",
        text(&out)
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn with_no_text_it_lists_the_commands_and_presses_nothing() {
    let kit = kit();
    kit.front("Downloads", "explorer.exe", 7);
    let out = call(&kit, json!({"action": "shortcut"}));
    assert!(out.ok, "{out:?}");
    let t = text(&out);
    assert!(
        t.contains("shortcuts in explorer.exe:\nFile Explorer: new folder ctrl+shift+n"),
        "{t}"
    );
    assert!(t.contains("\ngeneral: copy ctrl+c"), "{t}");
    assert!(downs(&kit).is_empty());
    // a filter keeps the matching names; read_only may list
    let out = call(
        &kit,
        json!({"action": "shortcut", "filter": "delete", "read_only": true}),
    );
    assert!(out.ok, "{out:?}");
    assert!(
        text(&out).contains("delete permanently shift+delete (asks)"),
        "{}",
        text(&out)
    );
    assert!(!text(&out).contains("new folder"));
    // pressing under read_only is refused like any key
    let out = call(
        &kit,
        json!({"action": "shortcut", "text": "new folder", "read_only": true}),
    );
    assert!(!out.ok || text(&out).contains("no actions sent"), "{out:?}");
    assert!(downs(&kit).is_empty());
}

#[test]
fn an_unknown_name_sends_nothing_and_says_what_is_close() {
    let kit = kit();
    kit.front("Inbox - Google Chrome", "chrome.exe", 7);
    let out = call(&kit, json!({"action": "shortcut", "text": "teleport"}));
    assert!(
        text(&out).contains("no shortcut named 'teleport'"),
        "{out:?}"
    );
    let out = call(&kit, json!({"action": "shortcut", "text": "tab"}));
    assert!(text(&out).contains("could mean"), "{out:?}");
    assert!(downs(&kit).is_empty());
}

#[cfg(not(target_os = "macos"))]
#[test]
fn it_works_in_the_window_it_names_and_brings_that_one_forward() {
    let kit = kit();
    let files = kit.window(
        "Downloads",
        "explorer.exe",
        3,
        Rect::from_xywh(10, 10, 300, 200),
    );
    kit.front("Inbox - Google Chrome", "chrome.exe", 7);
    let out = call(
        &kit,
        json!({"action": "shortcut", "text": "new folder", "window": "Downloads"}),
    );
    assert!(out.ok, "{out:?}");
    assert!(
        text(&out).contains("new folder (File Explorer)"),
        "{}",
        text(&out)
    );
    assert_eq!(kit.fake.foreground_window().ok().flatten(), Some(files));
    assert_eq!(downs(&kit), vec![Key::Ctrl, Key::Shift, Key::Char('n')]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_send_shortcut_the_key_step_would_not_catch_is_asked_about() {
    let kit = kit();
    kit.front("Inbox - Outlook", "outlook.exe", 7);
    focus(&kit, Role::Edit, "Message body");
    let out = asking(&kit, json!({"action": "shortcut", "text": "send"}));
    let offer = out.offer.clone().expect("a question");
    assert!(
        offer.summary.contains("Press alt+s to \"send\""),
        "{}",
        offer.summary
    );
    assert!(downs(&kit).is_empty());
    // without ask-first it goes out as the key
    let out = call(&kit, json!({"action": "shortcut", "text": "send"}));
    assert!(out.ok, "{out:?}");
    assert_eq!(downs(&kit), vec![Key::Alt, Key::Char('s')]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn delete_on_a_selected_file_asks_but_delete_in_text_does_not() {
    let kit = kit();
    kit.front("Downloads", "explorer.exe", 7);
    focus(&kit, Role::ListItem, "report.docx");
    for v in [
        json!({"action": "key", "text": "Delete"}),
        json!({"action": "key", "text": "shift+delete"}),
        json!({"action": "shortcut", "text": "delete permanently"}),
    ] {
        let out = asking(&kit, v.clone());
        let offer = out.offer.expect("a question");
        assert!(
            offer.summary.contains("report.docx"),
            "{v}: {}",
            offer.summary
        );
    }
    assert!(downs(&kit).is_empty());
    focus(&kit, Role::Edit, "Search Downloads");
    let out = asking(&kit, json!({"action": "key", "text": "Delete"}));
    assert!(out.offer.is_none() && out.ok, "{out:?}");
    let out = asking(&kit, json!({"action": "key", "text": "shift+delete"}));
    assert!(out.offer.is_none() && out.ok, "{out:?}");
    assert_eq!(downs(&kit), vec![Key::Delete, Key::Shift, Key::Delete]);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_shortcut_runs_inside_a_batch_and_an_if() {
    let kit = kit();
    kit.front("Inbox - Google Chrome", "chrome.exe", 7);
    let out = call(
        &kit,
        json!({"actions": [
            {"action": "shortcut", "text": "address bar"},
            {"action": "if", "when": {"title": "Chrome"}, "steps": [{"action": "shortcut", "text": "reload"}]},
        ]}),
    );
    assert!(out.ok, "{out:?}");
    assert_eq!(downs(&kit), vec![Key::Ctrl, Key::Char('l'), Key::F(5)]);
}

// ---------------------------------------------------------------------------- open_app by name

fn launched_window(kit: &Kit, title: &'static str, app: &'static str) {
    kit.fake.set_launch_hook(move |fake, _spec| {
        fake.add_window(crate::backend::WindowInfo::basic(
            title,
            app,
            900,
            Rect::from_xywh(0, 0, 80, 80),
        ));
    });
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_settings_page_opens_by_its_name() {
    let kit = kit();
    launched_window(&kit, "Settings", "ApplicationFrameHost.exe");
    let out = call(
        &kit,
        json!({"action": "open_app", "text": "Bluetooth settings"}),
    );
    assert!(
        text(&out).contains("ok opened ms-settings:bluetooth"),
        "{out:?}"
    );
    let l = kit.fake.launches();
    assert!(
        matches!(&l[0].target, crate::backend::AppTarget::Other(u) if u == "ms-settings:bluetooth"),
        "{l:?}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_settings_page_opens_by_its_name() {
    let kit = kit();
    launched_window(&kit, "Bluetooth", "com.apple.systempreferences");
    let out = call(
        &kit,
        json!({"action": "open_app", "text": "Bluetooth settings"}),
    );
    let want = "x-apple.systempreferences:com.apple.BluetoothSettings";
    assert!(text(&out).contains(&format!("ok opened {want}")), "{out:?}");
    let l = kit.fake.launches();
    assert!(
        matches!(&l[0].target, crate::backend::AppTarget::Other(u) if u == want),
        "{l:?}"
    );
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_known_folder_opens_through_the_shells_name_for_it() {
    let kit = kit();
    launched_window(&kit, "Downloads", "explorer.exe");
    let out = call(&kit, json!({"action": "open_app", "text": "Downloads"}));
    assert!(out.ok, "{out:?}");
    let l = kit.fake.launches();
    assert!(l[0].args.contains("shell:Downloads"), "{l:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_file_name_is_found_in_the_persons_folders_and_opened() {
    let tmp = crate::testutil::TempDir::new("open-by-name");
    let docs = tmp.path().join("Documents").join("work");
    std::fs::create_dir_all(&docs).unwrap();
    std::fs::write(docs.join("Budget 2026.xlsx"), "x").unwrap();
    let kit = Kit::with_env(
        MapEnv::new()
            .with("HEKATON_SAFETY_PROFILE", "open")
            .with("USERPROFILE", tmp.path().to_str().unwrap()),
    );
    launched_window(&kit, "Budget 2026.xlsx - Excel", "EXCEL.EXE");
    let out = call(
        &kit,
        json!({"action": "open_app", "text": "budget 2026.xlsx"}),
    );
    assert!(out.ok, "{out:?}");
    assert!(text(&out).contains("(found "), "{}", text(&out));
    let l = kit.fake.launches();
    let want = docs.join("Budget 2026.xlsx").to_string_lossy().to_string();
    assert!(
        matches!(&l[0].target, crate::backend::AppTarget::Other(p) if *p == want),
        "{l:?}"
    );
    // a name that is nowhere opens nothing and says where it looked
    let out = call(&kit, json!({"action": "open_app", "text": "nowhere.docx"}));
    assert!(
        text(&out).contains("no file named 'nowhere.docx'"),
        "{out:?}"
    );
    assert_eq!(kit.fake.launches().len(), 1);
}
