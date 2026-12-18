//! Round 1b (2026-12-07), item 6: keys sent while another app (the AI client) is in front. Under an
//! allowlist that names one app with one window, the call acts on that window and says so; in every
//! other case the refusal names the allowed windows and says how to retry with `scope`.

use serde_json::json;

use super::StepError;
use super::testkit::Kit;
use crate::backend::{Backend, Rect, WindowRef};
use crate::caller::Caller;

const EDGE: &str = "about:blank - Edge";

/// A desktop with the AI client in front and the caller known, so keys into it are refused.
fn client_in_front() -> (Kit, WindowRef) {
    let mut kit = Kit::new();
    kit.who = Caller::new(vec![(100, "claude.exe".into())], false);
    let claude = kit.window("Claude", "claude.exe", 100, Rect::from_xywh(0, 0, 150, 180));
    kit.fake.set_foreground(Some(claude));
    (kit, claude)
}

fn edge(kit: &Kit, title: &str, pid: u32) -> WindowRef {
    kit.window(title, "msedge.exe", pid, Rect::from_xywh(150, 0, 170, 180))
}

fn front(kit: &Kit) -> Option<WindowRef> {
    kit.fake.foreground_window().ok().flatten()
}

#[test]
fn one_allowed_window_is_raised_and_the_type_acts_there() {
    let (kit, _claude) = client_in_front();
    let page = edge(&kit, EDGE, 7);
    let (note, _) = kit
        .step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect("the type acts on the only allowed window");
    let n = kit.computer.window_refs().ref_of(page).expect("listed");
    assert!(
        note.contains(&format!(
            "acted on w{n} \"{EDGE}\": the front window was another app"
        )),
        "{note}"
    );
    assert!(note.contains("typed 2 chars"), "{note}");
    assert_eq!(kit.fake.typed_text(), "hi");
    assert_eq!(front(&kit), Some(page));
}

#[test]
fn a_key_press_acts_on_the_one_allowed_window_too() {
    let (kit, _claude) = client_in_front();
    let page = edge(&kit, EDGE, 7);
    let (note, _) = kit
        .step_only(&["msedge.exe"], json!({"action": "key", "text": "ctrl+l"}))
        .expect("the key goes to the only allowed window");
    assert!(note.contains("acted on w"), "{note}");
    assert_eq!(front(&kit), Some(page));
}

#[test]
fn a_minimized_only_window_is_restored_and_used() {
    let (kit, _claude) = client_in_front();
    let page = edge(&kit, EDGE, 7);
    kit.fake.update_window(page, |i| i.minimized = true);
    let (note, _) = kit
        .step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect("restored first");
    assert!(note.contains("acted on w"), "{note}");
    assert_eq!(kit.fake.typed_text(), "hi");
    assert!(!kit.fake.window_info(page).unwrap().minimized);
}

#[test]
fn the_allowed_window_in_front_gets_no_extra_line() {
    let (kit, _claude) = client_in_front();
    let page = edge(&kit, EDGE, 7);
    kit.fake.set_foreground(Some(page));
    let (note, _) = kit
        .step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect("types");
    assert!(!note.contains("acted on"), "{note}");
}

#[test]
fn two_windows_of_the_app_refuse_and_the_refusal_names_both() {
    let (kit, claude) = client_in_front();
    let a = edge(&kit, EDGE, 7);
    let b = edge(&kit, "Shop - Edge", 8);
    let err = kit
        .step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect_err("two windows is the model's choice");
    assert!(matches!(err, StepError::Target(_)), "{err}");
    let msg = err.message();
    assert!(
        msg.starts_with("refused: that window belongs to claude.exe (pid 100)"),
        "{msg}"
    );
    let refs = kit.computer.window_refs();
    let (na, nb) = (refs.ref_of(a).expect("a"), refs.ref_of(b).expect("b"));
    assert!(msg.contains(&format!("w{na} \"{EDGE}\"")), "{msg}");
    assert!(msg.contains(&format!("w{nb} \"Shop - Edge\"")), "{msg}");
    assert!(msg.contains("retry with scope:\"w<N>\""), "{msg}");
    assert!(kit.fake.typed_text().is_empty());
    assert_eq!(front(&kit), Some(claude), "nothing was raised");
}

#[test]
fn two_allowed_apps_refuse_even_with_one_window_each() {
    let (kit, claude) = client_in_front();
    edge(&kit, EDGE, 7);
    kit.window(
        "Untitled",
        "notepad.exe",
        9,
        Rect::from_xywh(150, 0, 100, 100),
    );
    let err = kit
        .step_only(
            &["msedge.exe", "notepad.exe"],
            json!({"action": "type", "text": "hi"}),
        )
        .expect_err("which app is the model's choice");
    assert!(err.message().contains("retry with scope:"), "{err}");
    assert!(kit.fake.typed_text().is_empty());
    assert_eq!(front(&kit), Some(claude));
}

#[test]
fn a_refusal_with_no_usable_window_names_none() {
    let (kit, claude) = client_in_front();
    let page = edge(&kit, EDGE, 7);
    // the only allowed window is gone from the list (cloaked): nothing to name, plain refusal
    kit.fake.update_window(page, |i| i.hidden = true);
    let err = kit
        .step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect_err("refused");
    assert!(!err.message().contains("retry with scope"), "{err}");
    assert_eq!(front(&kit), Some(claude));
}

#[test]
fn read_only_still_refuses_and_raises_nothing() {
    let (kit, claude) = client_in_front();
    edge(&kit, EDGE, 7);
    let ctx = kit.ctx(json!({"only_apps": ["msedge.exe"], "read_only": true}));
    let err = ctx
        .run(&Kit::args(json!({"action": "type", "text": "hi"})))
        .expect_err("read_only refuses typing");
    assert!(matches!(err, StepError::Permission(_)), "{err}");
    assert!(kit.fake.typed_text().is_empty());
    assert_eq!(front(&kit), Some(claude));
}

#[test]
fn a_win_key_combo_is_still_refused_and_raises_nothing() {
    let (kit, claude) = client_in_front();
    edge(&kit, EDGE, 7);
    let err = kit
        .step_only(&["msedge.exe"], json!({"action": "key", "text": "win+r"}))
        .expect_err("refused under an allowlist");
    assert!(err.message().contains("Windows-key shortcuts"), "{err}");
    assert_eq!(front(&kit), Some(claude));
}

#[test]
fn retrying_with_the_named_scope_reaches_the_window() {
    let (kit, _claude) = client_in_front();
    let a = edge(&kit, EDGE, 7);
    edge(&kit, "Shop - Edge", 8);
    kit.step_only(&["msedge.exe"], json!({"action": "type", "text": "hi"}))
        .expect_err("refused first");
    let n = kit.computer.window_refs().ref_of(a).expect("listed");
    kit.run(json!({
        "action": "type", "text": "hi", "only_apps": ["msedge.exe"], "scope": format!("w{n}")
    }))
    .expect("the scoped retry works");
    assert_eq!(kit.fake.typed_text(), "hi");
    assert_eq!(front(&kit), Some(a));
}

// ---------------------------------------------------------------------------------------------
// Round 1b, item 12a: the one allowed window is the default scope of a call that gave none.
// ---------------------------------------------------------------------------------------------

use super::ManyResult;
use crate::backend::Point;
use crate::backend::fake::InputEvent;
use crate::env::MapEnv;

/// An Edge window at (40,20) of size 200x120 in front, the only window of the only allowed app.
fn lone_edge() -> (Kit, WindowRef) {
    let kit = Kit::with_env(
        MapEnv::new()
            .with("HEKATON_IMG", "png")
            .with("HEKATON_ZOOM_OCR", "0")
            .with("HEKATON_MARK", "0"),
    );
    let page = kit.window(EDGE, "msedge.exe", 7, Rect::from_xywh(40, 20, 200, 120));
    kit.fake.set_foreground(Some(page));
    (kit, page)
}

fn shot(kit: &Kit, extra: serde_json::Value) -> ManyResult {
    let mut call = json!({"action": "screenshot", "only_apps": ["msedge.exe"], "coords": "pixels", "shot_long": 200});
    for (k, v) in extra.as_object().expect("an object") {
        call[k] = v.clone();
    }
    kit.run(call).expect("the call runs")
}

fn clicks(kit: &Kit) -> Vec<Point> {
    kit.fake
        .events()
        .into_iter()
        .filter_map(|e| match e {
            InputEvent::Click { at, .. } => Some(at),
            _ => None,
        })
        .collect()
}

#[test]
fn a_call_without_scope_sees_the_one_allowed_window() {
    let (kit, _page) = lone_edge();
    let out = shot(&kit, json!({}));
    assert!(
        out.text.contains(&format!("window \"{EDGE}\"")),
        "{}",
        out.text
    );
    // the whole long edge goes to the window: 200x120 at shot_long 200 is 200x120 (128 is the floor)
    assert_eq!(super::testkit::png_size(&out.images[0]), (200, 120));
}

#[test]
fn the_default_window_is_also_the_click_frame() {
    let (kit, _page) = lone_edge();
    // 1x of a window whose corner is (40,20): picture point (50,30) is screen point (90,50)
    kit.run(
        json!({"action": "left_click", "coordinate": [50, 30], "only_apps": ["msedge.exe"],
                   "coords": "pixels", "shot_long": 200, "shot": false}),
    )
    .expect("the click runs");
    assert_eq!(clicks(&kit), [Point::new(90, 50)]);
}

#[test]
fn scope_false_keeps_the_full_screen() {
    let (kit, _page) = lone_edge();
    let out = shot(&kit, json!({"scope": false}));
    assert!(!out.text.contains("window \""), "{}", out.text);
}

#[test]
fn a_covered_window_is_not_raised_for_the_picture_and_the_full_screen_stays() {
    let (kit, page) = lone_edge();
    // another app on top of the whole screen
    kit.window("Claude", "claude.exe", 100, Rect::from_xywh(0, 0, 320, 180));
    let out = shot(&kit, json!({}));
    assert!(!out.text.contains("window \""), "{}", out.text);
    assert_eq!(front(&kit), Some(page), "nothing was raised");
    assert!(kit.fake.window_ops().is_empty());
}

// 2026-12-18: the bar a browser shows over selected text is a small window the browser window
// owns. Where it lay on one of the points looked at, the next picture was the full screen.
#[test]
fn a_small_window_the_window_owns_does_not_turn_the_picture_to_the_full_screen() {
    let (kit, page) = lone_edge();
    let rect = kit.fake.window_info(page).unwrap().rect;
    let c = rect.center();
    let bar = kit.window(
        "",
        "msedge.exe",
        7,
        Rect::new(c.x - 20, c.y - 60, c.x + 20, c.y + 60),
    );
    kit.fake.update_window(bar, |i| i.owner = Some(page));
    let out = shot(&kit, json!({}));
    assert!(out.text.contains("window \""), "{}", out.text);
}

#[test]
fn a_minimized_window_is_not_restored_for_the_picture() {
    let (kit, page) = lone_edge();
    kit.fake.update_window(page, |i| i.minimized = true);
    let out = shot(&kit, json!({}));
    assert!(!out.text.contains("window \""), "{}", out.text);
    assert!(kit.fake.window_info(page).unwrap().minimized);
}

#[test]
fn two_windows_of_the_app_keep_the_full_screen() {
    let (kit, _page) = lone_edge();
    kit.window(
        "Shop - Edge",
        "msedge.exe",
        8,
        Rect::from_xywh(0, 0, 20, 20),
    );
    let out = shot(&kit, json!({}));
    assert!(!out.text.contains("window \""), "{}", out.text);
}

#[test]
fn read_only_gets_the_window_picture_without_touching_anything() {
    let (kit, page) = lone_edge();
    let out = shot(&kit, json!({"read_only": true}));
    assert!(
        out.text.contains(&format!("window \"{EDGE}\"")),
        "{}",
        out.text
    );
    assert_eq!(front(&kit), Some(page));
    assert!(kit.fake.window_ops().is_empty());
    assert!(kit.fake.events().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Round 1b, item 12b: a wait right after a failed navigation says so at once.
// ---------------------------------------------------------------------------------------------

/// The AI client in front, two Edge windows (so nothing is raised for the model), the caller known.
fn two_pages(first: &str, second: &str) -> Kit {
    let (kit, _claude) = client_in_front();
    edge(&kit, first, 7);
    edge(&kit, second, 8);
    kit
}

/// Everything a call said, whether it came back as text or as an error.
fn said(r: Result<ManyResult, StepError>) -> String {
    match r {
        Ok(done) => {
            let failure = done
                .failure
                .map(|f| f.error.message().to_string())
                .unwrap_or_default();
            format!("{}\n{failure}", done.text)
        }
        Err(e) => e.message().to_string(),
    }
}

fn open_page(kit: &Kit) -> String {
    said(
        kit.run(json!({"action": "type", "text": "https://example.com/\n",
                        "only_apps": ["msedge.exe"], "shot": false})),
    )
}

fn wait_for(kit: &Kit) -> (String, std::time::Duration) {
    let before = kit.clock.now();
    let text = said(kit.run(
        json!({"action": "wait_for_text", "text": "Load data", "timeout": 15,
                                   "only_apps": ["msedge.exe"], "shot": false}),
    ));
    (text, kit.clock.now().saturating_sub(before))
}

use crate::clock::Clock;

#[test]
fn a_wait_right_after_a_refused_navigation_returns_at_once() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    let opened = open_page(&kit);
    assert!(
        opened.contains("refused: that window belongs to claude.exe"),
        "{opened}"
    );
    let (text, took) = wait_for(&kit);
    assert!(
        text.contains("the previous call failed (refused: that window belongs to claude.exe")
            && text.contains("); not waiting"),
        "{text}"
    );
    assert!(took.as_secs_f64() < 1.0, "it did not wait: {took:?}");
}

#[test]
fn a_plain_wait_is_cut_short_the_same_way() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit);
    let before = kit.clock.now();
    let text = said(kit.run(json!({"action": "wait", "duration": 10,
                                   "only_apps": ["msedge.exe"], "shot": false})));
    assert!(text.contains("not waiting"), "{text}");
    assert!(kit.clock.now().saturating_sub(before).as_secs_f64() < 1.0);
}

#[test]
fn a_blank_page_after_any_failure_also_cuts_the_wait() {
    let kit = two_pages("about:blank - Edge", "Cart - Edge");
    // not a navigation: the text is no address
    let failed = said(kit.run(json!({"action": "type", "text": "hello",
                                     "only_apps": ["msedge.exe"], "shot": false})));
    assert!(failed.contains("refused:"), "{failed}");
    let (text, took) = wait_for(&kit);
    assert!(text.contains("the previous call failed"), "{text}");
    assert!(took.as_secs_f64() < 1.0);
}

#[test]
fn a_failure_that_is_not_navigation_on_a_loaded_page_does_not_cut_the_wait() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    said(kit.run(json!({"action": "type", "text": "hello",
                        "only_apps": ["msedge.exe"], "shot": false})));
    let (text, took) = wait_for(&kit);
    assert!(text.contains("did not appear within 15s"), "{text}");
    assert!(took.as_secs_f64() >= 15.0, "{took:?}");
}

#[test]
fn an_old_failure_does_not_cut_a_wait() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit);
    kit.clock.advance(std::time::Duration::from_secs(3));
    let (text, took) = wait_for(&kit);
    assert!(!text.contains("not waiting"), "{text}");
    assert!(took.as_secs_f64() >= 15.0, "{took:?}");
}

#[test]
fn a_call_that_worked_since_clears_the_note() {
    let kit = two_pages("about:blank - Edge", "Cart - Edge");
    open_page(&kit);
    kit.run(json!({"action": "list_windows"})).expect("works");
    let (text, _) = wait_for(&kit);
    assert!(!text.contains("not waiting"), "{text}");
}

#[test]
fn a_fail_fast_reply_does_not_keep_the_window_open() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit);
    kit.clock.advance(std::time::Duration::from_millis(1500));
    let (first, _) = wait_for(&kit);
    assert!(first.contains("not waiting"), "{first}");
    kit.clock.advance(std::time::Duration::from_millis(1000));
    // 2.5 s after the real failure: the refused wait did not renew the note
    let (second, took) = wait_for(&kit);
    assert!(!second.contains("not waiting"), "{second}");
    assert!(took.as_secs_f64() >= 15.0);
}

/// One call of a named session that types into the page, the way a reply with several calls sends it.
fn sibling(kit: &Kit, text: &str) -> String {
    said(kit.run(
        json!({"action": "type", "text": text, "only_apps": ["msedge.exe"],
                        "shot": false, "session_id": "a"}),
    ))
}

#[test]
fn the_rest_of_a_reply_does_not_run_after_a_failed_call() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit); // fails: two windows, so the call must name one
    let sent = kit.fake.events().len();
    for text in ["one", "two", "three", "four"] {
        // each comes 100 ms after the last reply: the fourth is 400 ms after the failure itself
        kit.clock.advance(std::time::Duration::from_millis(100));
        let out = sibling(&kit, text);
        assert!(out.contains("not run: the call before it failed"), "{out}");
    }
    assert_eq!(kit.fake.events().len(), sent, "nothing reached the desktop");
}

#[test]
fn a_new_reply_runs_after_a_failed_call() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit);
    kit.clock.advance(std::time::Duration::from_millis(400));
    let out = sibling(&kit, "one");
    assert!(!out.contains("not run"), "{out}");
}

#[test]
fn looking_and_scripts_go_on_after_a_failed_call() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    open_page(&kit);
    let look = said(kit.run(json!({"action": "list_windows", "session_id": "a"})));
    assert!(!look.contains("not run"), "{look}");
    open_page(&kit);
    // no session named: a shell script that chose to go on
    let script = open_page(&kit);
    assert!(!script.contains("not run"), "{script}");
}

#[test]
fn the_note_is_per_session() {
    let kit = two_pages("Shop - Edge", "Cart - Edge");
    let ask = |v: serde_json::Value| {
        let out = kit.computer.execute(&v, &kit.who);
        format!(
            "{}
{}",
            out.result.unwrap_or_default(),
            out.error.unwrap_or_default()
        )
    };
    ask(json!({"action": "type", "text": "https://example.com/
",
               "only_apps": ["msedge.exe"], "shot": false, "session_id": "a"}));
    let same = ask(
        json!({"action": "wait_for_text", "text": "Load data", "timeout": 2,
                          "only_apps": ["msedge.exe"], "shot": false, "session_id": "a"}),
    );
    assert!(same.contains("not waiting"), "{same}");
    let other = ask(
        json!({"action": "wait_for_text", "text": "Load data", "timeout": 2,
                           "only_apps": ["msedge.exe"], "shot": false, "session_id": "b"}),
    );
    assert!(!other.contains("not waiting"), "{other}");
}
