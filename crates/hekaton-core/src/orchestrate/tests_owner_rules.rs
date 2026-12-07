//! 0.5.0: the owner rules `block_local_files` and `block_dev_tools`. Off by default (the default
//! path stays what the benchmarks measured), owner-set only, never per call.

use serde_json::json;

use super::owner_rules::{DEV_TOOLS_OFF, LOCAL_FILES_OFF};
use super::testkit::Kit;
use crate::env::MapEnv;

fn kit_with(key: &str) -> Kit {
    Kit::with_env(MapEnv::new().with(key, "1"))
}

#[test]
fn with_block_local_files_a_file_address_is_refused_in_goto_type_and_open_app() {
    let kit = kit_with("HEKATON_BLOCK_LOCAL_FILES");
    kit.front("New Tab - Brave", "brave.exe", 100);
    let e = kit
        .step(json!({"action": "goto", "text": "file:///C:/Users/a/Downloads/x.pdf"}))
        .unwrap_err();
    assert_eq!(e.message(), LOCAL_FILES_OFF);
    let e = kit
        .step(json!({"action": "type", "text": "C:\\Users\\a\\Downloads\\x.csv"}))
        .unwrap_err();
    assert_eq!(e.message(), LOCAL_FILES_OFF);
    let e = kit
        .step(json!({"action": "open_app", "text": "brave file:///C:/x.html"}))
        .unwrap_err();
    assert_eq!(e.message(), LOCAL_FILES_OFF);
    assert_eq!(kit.fake.typed_text(), "", "nothing was typed");
    assert!(kit.fake.launches().is_empty(), "nothing was started");
}

#[test]
fn block_local_files_leaves_other_apps_and_web_addresses_alone() {
    let kit = kit_with("HEKATON_BLOCK_LOCAL_FILES");
    kit.front("Untitled - Notepad", "notepad.exe", 200);
    // longer than paste_over (6), so it goes in by paste: the step succeeding is the check
    let (note, _) = kit
        .step(json!({"action": "type", "text": "C:\\notes\\a.txt"}))
        .unwrap();
    assert!(note.starts_with("typed 14 chars"), "{note}");
    let kit = kit_with("HEKATON_BLOCK_LOCAL_FILES");
    kit.front("New Tab - Brave", "brave.exe", 100);
    kit.step(json!({"action": "type", "text": "hello"}))
        .unwrap();
    assert_eq!(kit.fake.typed_text(), "hello");
}

#[test]
fn with_block_dev_tools_the_console_keys_and_addresses_are_refused_in_a_browser_only() {
    let kit = kit_with("HEKATON_BLOCK_DEV_TOOLS");
    kit.front("Shop - Brave", "brave.exe", 100);
    for keys in ["F12", "ctrl+shift+i", "ctrl shift j", "ctrl+u"] {
        let e = kit
            .step(json!({"action": "key", "text": keys}))
            .unwrap_err();
        assert_eq!(e.message(), DEV_TOOLS_OFF, "{keys}");
    }
    let e = kit
        .step(json!({"action": "goto", "text": "view-source:https://example.com"}))
        .unwrap_err();
    assert_eq!(e.message(), DEV_TOOLS_OFF);
    let e = kit
        .step(json!({"action": "type", "text": "view-source:https://example.com"}))
        .unwrap_err();
    assert_eq!(e.message(), DEV_TOOLS_OFF);
    assert!(kit.fake.events().is_empty(), "no key went out");
    // the same key in another app is ordinary input
    let kit = kit_with("HEKATON_BLOCK_DEV_TOOLS");
    kit.front("Untitled - Notepad", "notepad.exe", 200);
    kit.step(json!({"action": "key", "text": "F12"})).unwrap();
    assert!(!kit.fake.events().is_empty());
}

#[test]
fn both_rules_are_off_by_default_and_a_call_cannot_change_them() {
    let kit = Kit::new();
    kit.front("Shop - Brave", "brave.exe", 100);
    kit.step(json!({"action": "key", "text": "F12"})).unwrap();
    assert!(
        !kit.fake.events().is_empty(),
        "default: the key goes out as before"
    );
    let r = kit.step(json!({"action": "goto", "text": "file:///C:/x.pdf"}));
    assert!(
        !format!("{r:?}").contains("block_local_files"),
        "default: no owner refusal: {r:?}"
    );
    // a call's own argument is not the owner's setting
    let kit = kit_with("HEKATON_BLOCK_DEV_TOOLS");
    kit.front("Shop - Brave", "brave.exe", 100);
    let e = kit
        .step(json!({"action": "key", "text": "F12", "block_dev_tools": false}))
        .unwrap_err();
    assert_eq!(e.message(), DEV_TOOLS_OFF);
}
