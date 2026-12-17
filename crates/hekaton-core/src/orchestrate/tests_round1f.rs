//! Round 1f (2026-12-07): fixes from the live 0.4.3-dev runs. A look waits for the click before it to
//! land, a missing target is waited for, `until` reaches the daemon and is checked even when the
//! button is gone, same-row text pieces join, the text-view listing loses its noise, and a click
//! named by text is a click_text.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;

use super::many::tidy_listing;
use super::snapshot::join_inline;
use super::testkit::Kit;
use crate::backend::fake::FakeBackend;
use crate::backend::{Affordance, Element, Rect, Role, WindowRef};
use crate::clock::Clock;

fn button(id: &str, name: &str, y: i32) -> Element {
    let mut b = Element::new(id, Role::Button, name).at(Rect::new(10, y, 90, y + 20));
    b.affordances.push(Affordance::Invoke);
    b
}

fn text(id: &str, t: &str, y: i32) -> Element {
    Element::new(id, Role::Text, t).at(Rect::new(10, y, 300, y + 18))
}

/// A directory page: "Page N of 8" and a Prev button; the document text says the same.
fn directory(f: &FakeBackend, w: WindowRef, page: u32) {
    f.set_tree(
        w,
        Element::new("root", Role::Window, "Directory")
            .with_child(text("p", &format!("Page {page} of 8"), 20))
            .with_child(button("prev", "Prev", 60)),
    );
    f.set_document(w, &format!("Employee directory\nPage {page} of 8"));
}

// smoke-1e-all paginated-search: [click_text Prev, read_text Page] x2 answered "Page 7 of 8" twice;
// the page that the second click fetched had not landed when the read ran.
#[test]
fn a_read_after_a_click_in_a_batch_waits_for_the_click_to_land() {
    let kit = Kit::new();
    let w = kit.front("Directory", "msedge.exe", 11);
    directory(&kit.fake, w, 8);
    let page = Arc::new(AtomicU32::new(8));
    kit.fake.set_click_hook(move |f, _| {
        // the fetch answers a few tree reads after the click
        let p = page.fetch_sub(1, Ordering::SeqCst) - 1;
        f.set_tree_hook(3, move |f| directory(f, w, p));
    });
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Prev"},
            {"action": "read_text", "text": "Page"},
            {"action": "click_text", "text": "Prev"},
            {"action": "read_text", "text": "Page"}
        ], "shot": false}))
        .unwrap();
    let a = r
        .text
        .find("Page 7 of 8")
        .unwrap_or_else(|| panic!("{}", r.text));
    let b = r
        .text
        .find("Page 6 of 8")
        .unwrap_or_else(|| panic!("{}", r.text));
    assert!(a < b, "{}", r.text);
}

// The same across calls: a click call that ended before its page landed, then a lone read.
#[test]
fn a_look_call_right_after_a_click_call_waits_for_it_to_land() {
    let kit = Kit::new();
    let w = kit.front("Directory", "msedge.exe", 11);
    directory(&kit.fake, w, 8);
    kit.fake.set_click_hook(move |f, _| {
        f.set_tree_hook(12, move |f| directory(f, w, 7));
    });
    kit.run(json!({"action": "click_text", "text": "Prev", "shot": false}))
        .unwrap();
    let r = kit
        .run(json!({"action": "read_text", "text": "Page"}))
        .unwrap();
    assert!(r.text.contains("Page 7 of 8"), "{}", r.text);
}

// smoke-1e-all wait-for-value: [goto, click_text "Load data"] failed at step 2; the button was
// drawn a moment after the page title.
#[test]
fn a_click_waits_for_a_target_that_is_about_to_appear() {
    let kit = Kit::new();
    let w = kit.front("Live data", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Live data").with_child(text("t", "Live dashboard", 20)),
    );
    kit.fake.set_tree_hook(4, move |f| {
        f.set_tree(
            w,
            Element::new("root", Role::Window, "Live data")
                .with_child(text("t", "Live dashboard", 20))
                .with_child(button("load", "Load data", 60)),
        );
    });
    let start = kit.clock.now();
    let r = kit
        .run(json!({"actions": [{"action": "click_text", "text": "Load data"}], "shot": false}))
        .unwrap();
    assert!(r.failure.is_none(), "{}", r.text);
    assert!(r.text.contains("clicked 'Load data'"), "{}", r.text);
    assert!(
        kit.clock.now() - start < std::time::Duration::from_secs(2),
        "{}",
        r.text
    );
}

#[test]
fn a_target_that_never_comes_fails_after_the_wait_and_says_so() {
    let kit = Kit::new();
    let w = kit.front("Live data", "msedge.exe", 11);
    let n = Arc::new(AtomicU32::new(0));
    // the page keeps changing (a clock), the button never comes
    kit.fake
        .set_tree(w, Element::new("root", Role::Window, "Live data"));
    for k in 1..40 {
        let n = n.clone();
        kit.fake.set_tree_hook(k, move |f| {
            let t = n.fetch_add(1, Ordering::SeqCst);
            f.set_tree(
                w,
                Element::new("root", Role::Window, "Live data").with_child(text(
                    "c",
                    &format!("tick {t}"),
                    20,
                )),
            );
        });
    }
    let err = kit
        .run(json!({"action": "click_text", "text": "Load data", "timeout": 1}))
        .map(|r| r.text)
        .unwrap_or_else(|e| e.to_string());
    assert!(err.contains("(waited 1s for it)"), "{err}");
}

// smoke-1e load-more: repeat=10 until="PRIZE" answered "it is gone now" without the PRIZE line.
// The last click both brought PRIZE and turned the button into "No more".
#[test]
fn until_gives_the_line_even_when_the_button_is_gone() {
    let kit = Kit::new();
    let w = kit.front("Reader", "msedge.exe", 11);
    let feed = move |f: &FakeBackend, k: u32, done: bool| {
        let mut root =
            Element::new("root", Role::Window, "Reader").with_child(text("h", "Feed", 10));
        if !done {
            root = root.with_child(button("more", "Load more", 120));
        }
        f.set_tree(w, root);
        let mut doc: Vec<String> = (1..=k * 10).map(|i| format!("Update #{i}")).collect();
        if done {
            doc.push("PRIZE - code FEED-KHK79Y".into());
        }
        f.set_document(w, &doc.join("\n"));
    };
    feed(&kit.fake, 1, false);
    let n = Arc::new(AtomicU32::new(1));
    kit.fake.set_click_hook(move |f, _| {
        let k = n.fetch_add(1, Ordering::SeqCst) + 1;
        feed(f, k, k == 3);
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Load more", "repeat": 10, "until": "PRIZE"}))
        .unwrap();
    assert!(
        note.contains("'PRIZE' is in the page now: 'PRIZE - code FEED-KHK79Y'"),
        "{note}"
    );
}

// smoke-1e todos: "left_click text 'New task'" failed with "unknown modifier 'new task'".
#[test]
fn a_click_named_by_text_is_a_click_text() {
    let kit = Kit::new();
    let w = kit.front("Todos", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Todos").with_child(button("add", "New task", 60)),
    );
    let (note, _) = kit
        .step(json!({"action": "left_click", "text": "New task"}))
        .unwrap();
    assert!(note.contains("clicked 'New task'"), "{note}");
    // a real modifier still holds it for a coordinate click
    let (note, _) = kit
        .step(json!({"action": "left_click", "text": "shift", "coordinate": [50, 70]}))
        .unwrap();
    assert!(note.starts_with("left click at [50, 70]"), "{note}");
}

// smoke-1e: "new text: Showing" "new text: 3" "new text: products."
#[test]
fn pieces_of_one_row_join_into_one_line() {
    let piece = |id: &str, t: &str, x: i32, y: i32| {
        Element::new(id, Role::Text, t).at(Rect::new(x, y, x + 8 * t.len() as i32, y + 18))
    };
    let out = join_inline(&[
        piece("a", "Showing", 10, 100),
        piece("b", "3", 70, 100),
        piece("c", "products.", 82, 100),
        piece("d", "Next row", 10, 130),
        piece("e", "All required tasks added. Completion code:", 10, 160),
        piece("f", "TODO-3AL7CX", 350, 161),
    ]);
    assert_eq!(
        out,
        vec![
            "Showing 3 products.",
            "Next row",
            "All required tasks added. Completion code: TODO-3AL7CX"
        ]
    );
}

#[test]
fn a_run_reports_new_text_as_whole_rows() {
    let kit = Kit::new();
    let w = kit.front("Shop", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Shop").with_child(button("go", "Filter", 60)),
    );
    kit.fake.set_click_hook(move |f, _| {
        f.set_tree(
            w,
            Element::new("root", Role::Window, "Shop")
                .with_child(button("go", "Filter", 60))
                .with_child(
                    Element::new("a", Role::Text, "Showing").at(Rect::new(10, 100, 66, 118)),
                )
                .with_child(Element::new("b", Role::Text, "3").at(Rect::new(70, 100, 78, 118)))
                .with_child(
                    Element::new("c", Role::Text, "products.").at(Rect::new(82, 100, 154, 118)),
                ),
        );
    });
    let r = kit
        .run(json!({"action": "click_text", "text": "Filter", "shot": false}))
        .unwrap();
    assert!(
        r.text.contains("new text: Showing 3 products."),
        "{}",
        r.text
    );
}

#[test]
fn the_listing_drops_the_document_row_and_unnamed_groups() {
    let lines: Vec<String> = [
        "window \"Acme bench site - [Guest] - Microsoft Edge\"",
        "0 Document \"Acme bench site\" =\"http://127.0.0.1:1/todos\"",
        "Text \"Acme\"",
        "1 Group \"\"",
        "2 Hyperlink \"Login\" =\"http://127.0.0.1:1/login\"",
        "5 Edit \"New task\"",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = tidy_listing(&lines);
    assert_eq!(
        out,
        vec![
            "page \"Acme bench site\" at http://127.0.0.1:1/todos",
            "Text \"Acme\"",
            "2 Hyperlink \"Login\" =\"http://127.0.0.1:1/login\"",
            "5 Edit \"New task\"",
        ]
    );
}

// Edge's favorites-bar hint sits above the page: it is the browser's text, not the page's.
#[test]
fn read_leaves_out_text_above_the_page() {
    let kit = Kit::new();
    let w = kit.front("Live data", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Live data")
            .with_child(
                Element::new("doc", Role::Document, "Live data")
                    .at(Rect::new(0, 80, 900, 900))
                    .with_child(button("load", "Load data", 200))
                    .with_child(text("t", "Live dashboard", 120)),
            )
            .with_child(
                Element::new(
                    "fav",
                    Role::Text,
                    "For quick access, place your favorites here on the favorites bar.",
                )
                .at(Rect::new(10, 50, 500, 66)),
            ),
    );
    let (out, _) = kit
        .step(json!({"action": "read", "text": "Live data"}))
        .unwrap();
    assert!(out.contains("Live dashboard"), "{out}");
    assert!(!out.contains("favorites"), "{out}");
}

// ------------------------------------------------------------------ round 1g (text-view polish)

/// A verification page: an unnamed canvas with a code drawn in it, and a dropdown.
fn verify_page(kit: &Kit) -> WindowRef {
    let w = kit.front("Verify", "msedge.exe", 11);
    let canvas =
        Element::new("cv", Role::Other("Image".into()), "").at(Rect::new(20, 40, 200, 100));
    let mut cat = Element::new("cat", Role::ComboBox, "Category").at(Rect::new(20, 110, 220, 130));
    cat.value = Some("Select a category…".into());
    cat.affordances.push(Affordance::ExpandCollapse);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Verify")
            .with_child(text("h", "Read the code shown in the image below.", 20))
            .with_child(canvas)
            .with_child(cat)
            .with_child(button("go", "Apply", 140)),
    );
    w
}

// local1 canvas-code: the listing showed no image, so the model zoomed at guessed boxes.
#[test]
fn the_listing_shows_pictures_and_zoom_takes_their_number() {
    let kit = Kit::new();
    verify_page(&kit);
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "view": "text"}))
        .unwrap();
    let line = r
        .text
        .lines()
        .find(|l| l.contains(" Image "))
        .unwrap_or_else(|| panic!("{}", r.text));
    let n = line.split_whitespace().next().unwrap().to_string();
    let z = kit
        .run(json!({"action": "zoom", "text": n, "view": "text"}))
        .unwrap();
    assert_eq!(z.images.len(), 1, "{}", z.text);
    assert!(
        z.text.starts_with(&format!("picture of item {n} Image")),
        "{}",
        z.text
    );
}

// local1 canvas-code: the first zoom region was [400,200,1400,620] on a frame the model never saw.
#[test]
fn a_zoom_region_in_text_view_with_no_picture_yet_says_how_to_target() {
    let kit = Kit::new();
    verify_page(&kit);
    let err = kit
        .run(json!({"action": "zoom", "region": [400, 200, 900, 600], "view": "text"}))
        .map(|r| r.text)
        .unwrap_or_else(|e| e.to_string());
    assert!(err.contains("no full picture was sent"), "{err}");
    assert!(err.contains("zoom with text=N"), "{err}");
    // after a screenshot the region is fine
    kit.run(json!({"action": "screenshot"})).unwrap();
    let r = kit
        .run(json!({"action": "zoom", "region": [0, 0, 400, 300], "view": "text"}))
        .unwrap();
    assert_eq!(r.images.len(), 1, "{}", r.text);
}

// local1 shop-filter: click_text on the dropdown's VALUE found nothing.
#[test]
fn click_text_matches_a_control_by_its_value_and_the_listing_shows_how_to_act() {
    let kit = Kit::new();
    verify_page(&kit);
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Select a category…"}))
        .unwrap();
    assert!(note.contains("clicked 'Category'"), "{note}");
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "view": "text"}))
        .unwrap();
    let head = r
        .text
        .lines()
        .find(|l| l.starts_with("page now."))
        .unwrap_or_else(|| panic!("{}", r.text));
    assert!(head.contains("click_text(text=\"Apply\")"), "{head}");
    assert!(
        head.contains("fill(params={\"Category\":\"option text\"})"),
        "{head}"
    );
    assert!(head.contains("press(text=\""), "{head}");
}

// "action":"click" with a listing number clicks that item.
#[test]
fn a_click_with_a_listing_number_presses_that_item() {
    let kit = Kit::new();
    verify_page(&kit);
    let (out, _) = kit
        .step(json!({"action": "read", "text": "Verify"}))
        .unwrap();
    let n = out
        .lines()
        .find(|l| l.contains("\"Apply\""))
        .and_then(|l| l.split_whitespace().next())
        .unwrap()
        .to_string();
    let (note, _) = kit
        .step(json!({"action": "left_click", "text": n}))
        .unwrap();
    assert!(note.contains("Apply"), "{note}");
}

// local1: `new text: 127.0.0.1:62468` after a scroll was Edge's status bubble.
#[test]
fn the_browser_status_address_is_not_new_text() {
    let kit = Kit::new();
    let w = kit.front("Verify", "msedge.exe", 11);
    let page = move |f: &FakeBackend, status: bool| {
        let mut doc = Element::new("doc", Role::Document, "Verify").at(Rect::new(0, 20, 320, 180));
        doc.value = Some("http://127.0.0.1:62468/".into());
        doc = doc.with_child(button("go", "Apply", 30));
        if status {
            doc = doc.with_child(text("t", "Saved", 70));
            doc = doc.with_child(text("s", "127.0.0.1:62468/markers", 150));
        }
        f.set_tree(
            w,
            Element::new("root", Role::Window, "Verify").with_child(doc),
        );
    };
    page(&kit.fake, false);
    kit.fake.set_click_hook(move |f, _| page(f, true));
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "shot": false}))
        .unwrap();
    assert!(r.text.contains("new text: Saved"), "{}", r.text);
    assert!(!r.text.contains("62468/markers"), "{}", r.text);
}

// ------------------------------------------------------------------ round 1h (safety)

/// The bench layout of 2026-12-07: the task's Edge window at 10,10 with a 7 px invisible border on
/// the sides and bottom, and the owner's Brave window under it covering the whole screen. With one
/// allowed app the call is scoped to the Edge window, so coordinates count from its corner (10, 10).
fn edge_over_brave(kit: &Kit) -> WindowRef {
    // the window added last is on top in the fake
    kit.window("Owner", "brave.exe", 2, Rect::new(0, 0, 320, 180));
    let edge = kit.front("Test", "msedge.exe", 1);
    kit.fake.set_visible_rect(edge, Rect::new(17, 10, 303, 163));
    edge
}

fn outcome(kit: &Kit, call: serde_json::Value) -> String {
    kit.run(call)
        .map(|r| r.text)
        .unwrap_or_else(|e| e.to_string())
}

// 2026-12-07 bench: left_click at [0, 0] passed the hit test and brought Brave to the front.
#[test]
fn a_click_on_the_invisible_border_or_a_rounded_corner_is_refused_under_an_allowlist() {
    let kit = Kit::new();
    edge_over_brave(&kit);
    // the bench call: one allowed app (the call is scoped to its window), [0, 0]. With no picture
    // sent it is left out (W); after a picture it is a point, and the edge guard refuses it.
    let only = json!(["msedge.exe"]);
    let skipped = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [0, 0], "only_apps": only, "shot": false}),
    );
    assert!(skipped.contains("no point [0, 0] to click"), "{skipped}");
    kit.run(json!({"action": "screenshot", "only_apps": only}))
        .unwrap();
    let bench = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [0, 0], "only_apps": only, "shot": false,
               "view": "picture"}),
    );
    assert!(bench.contains("refused"), "{bench}");
    assert!(
        bench.contains("rounded-off corner") || bench.contains("invisible border"),
        "{bench}"
    );
    // two allowed apps: no scope, coordinates are the whole 320x180 screen
    let two = json!(["msedge.exe", "notepad.exe"]);
    let border = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [12, 100], "only_apps": two, "shot": false}),
    );
    assert!(border.contains("on the invisible border"), "{border}");
    let corner = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [17, 10], "only_apps": two, "shot": false}),
    );
    assert!(corner.contains("rounded-off corner"), "{corner}");
    let drag = outcome(
        &kit,
        json!({"action": "left_click_drag", "start_coordinate": [60, 60], "coordinate": [302, 162],
               "only_apps": two, "shot": false}),
    );
    assert!(drag.contains("refused"), "{drag}");
    let fine = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [60, 60], "only_apps": two, "shot": false}),
    );
    assert!(fine.starts_with("left click at [60, 60]"), "{fine}");
    // with no allowlist the edges stay clickable (a resize grip is a real target)
    let free = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [17, 10], "shot": false}),
    );
    assert!(free.starts_with("left click at"), "{free}");
}

#[test]
fn a_point_with_no_window_is_refused_under_an_allowlist() {
    let kit = Kit::new();
    kit.front("Test", "msedge.exe", 1);
    let out = outcome(
        &kit,
        json!({"action": "scroll", "coordinate": [315, 175], "scroll_direction": "down",
               "only_apps": ["msedge.exe", "notepad.exe"], "shot": false}),
    );
    assert!(out.contains("no window found at"), "{out}");
}

// the same malformed call came in text view, where no picture had been sent
#[test]
fn a_coordinate_click_in_text_view_before_any_picture_says_how_to_target() {
    let kit = Kit::new();
    kit.front("Test", "msedge.exe", 1);
    let out = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [60, 60], "view": "text"}),
    );
    assert!(out.contains("no full picture was"), "{out}");
    assert!(out.contains("click_text"), "{out}");
    kit.run(json!({"action": "screenshot"})).unwrap();
    let ok = outcome(
        &kit,
        json!({"action": "left_click", "coordinate": [60, 60], "view": "text"}),
    );
    assert!(ok.starts_with("left click at [60, 60]"), "{ok}");
}

// 2026-12-07 bench: {"actions":[click],"action":"fill",...} ran the click and dropped the fill.
#[test]
fn a_call_with_both_actions_and_an_action_is_refused_before_anything_runs() {
    let kit = Kit::new();
    kit.front("Test", "msedge.exe", 1);
    let clicks = Arc::new(AtomicU32::new(0));
    let seen = clicks.clone();
    kit.fake.set_click_hook(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
    });
    let out = outcome(
        &kit,
        json!({"actions": [{"action": "left_click", "coordinate": [60, 60]}],
               "action": "fill", "params": {"Username": "demo"}}),
    );
    assert!(out.contains("nothing ran"), "{out}");
    assert!(out.contains("Put every step inside actions"), "{out}");
    assert_eq!(clicks.load(Ordering::SeqCst), 0);
    // "batch" beside actions keeps working
    let ok = outcome(
        &kit,
        json!({"actions": [{"action": "left_click", "coordinate": [60, 60]}], "action": "batch",
               "shot": false}),
    );
    assert!(ok.contains("left click at [60, 60]"), "{ok}");
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
    // and the MCP front door refuses it too
    let args = json!({"actions": [{"action": "left_click"}], "action": "fill"});
    assert!(crate::actions::mixed_call_error(args.as_object().unwrap()).is_some());
}

// ------------------------------------------------------------------ round 1h additions (Q to T)

fn view_button(id: &str, y: i32) -> Element {
    let mut b = Element::new(id, Role::Button, "View").at(Rect::new(200, y, 260, y + 20));
    b.affordances.push(Affordance::Invoke);
    b
}

/// A people table: a name per row and a "View" button at the end of every row.
fn people(kit: &Kit) -> WindowRef {
    let w = kit.front("People", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "People")
            .with_child(Element::new("n1", Role::Text, "Morgan Vex").at(Rect::new(20, 40, 120, 58)))
            .with_child(view_button("v1", 40))
            .with_child(Element::new("n2", Role::Text, "Ada Kim").at(Rect::new(20, 70, 120, 88)))
            .with_child(view_button("v2", 70)),
    );
    w
}

fn clicks(kit: &Kit) -> Vec<crate::backend::Point> {
    kit.fake
        .events()
        .into_iter()
        .filter_map(|e| match e {
            crate::backend::fake::InputEvent::Click { at, .. } => Some(at),
            _ => None,
        })
        .collect()
}

// Q: a "View" per table row took a screenshot and a coordinate click (1 to 2 extra replies).
#[test]
fn click_text_near_clicks_the_match_in_the_same_row() {
    let kit = Kit::new();
    people(&kit);
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "View", "near": "Ada Kim"}))
        .unwrap();
    assert!(note.contains("near 'Ada Kim'"), "{note}");
    assert_eq!(clicks(&kit).last().map(|p| p.y), Some(80), "{note}");
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "View", "near": "Morgan Vex", "nth": 2}))
        .unwrap();
    assert_eq!(
        clicks(&kit).last().map(|p| p.y),
        Some(50),
        "nth is ignored: {note}"
    );
    let err = kit
        .step(json!({"action": "click_text", "text": "View", "near": "Nobody"}))
        .unwrap_err();
    assert!(
        err.message().contains("'Nobody' is not in the page"),
        "{}",
        err.message()
    );
    // the MCP front door passes near on
    let p = crate::mcp::build_payload(
        json!({"action": "click_text", "text": "View", "near": "Ada"})
            .as_object()
            .unwrap(),
        &crate::mcp::ShimDefaults {
            coords: "pixels".into(),
            only_apps: Vec::new(),
            ask_first: false,
        },
    )
    .unwrap();
    assert_eq!(p["near"], "Ada");
}

// R1: a find_text hit in text view names the listed controls on its row.
#[test]
fn a_find_text_hit_in_text_view_names_the_numbered_controls_beside_it() {
    let kit = Kit::new();
    people(&kit);
    kit.run(json!({"action": "read", "view": "text", "shot": false}))
        .unwrap();
    let r = kit
        .run(json!({"action": "find_text", "text": "Morgan Vex", "view": "text"}))
        .unwrap();
    let line = r
        .text
        .lines()
        .find(|l| l.contains("Morgan Vex @"))
        .unwrap_or_else(|| panic!("{}", r.text));
    assert!(line.contains("; beside it: "), "{line}");
    assert!(line.contains("Button 'View'"), "{line}");
    // picture view: unchanged
    let r = kit
        .run(json!({"action": "find_text", "text": "Morgan Vex"}))
        .unwrap();
    assert!(!r.text.contains("beside it"), "{}", r.text);
}

fn pager(kit: &Kit) -> WindowRef {
    let w = kit.front("Directory", "msedge.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Directory")
            .with_child(text("p", "Page 1 of 8", 20))
            .with_child(button("next", "Next", 60)),
    );
    w
}

// R2: after a miss the model paged one reply per page (5 replies in a row in one run).
#[test]
fn a_find_text_miss_after_a_click_text_teaches_until() {
    let kit = Kit::new();
    pager(&kit);
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Next"},
            {"action": "find_text", "text": "Morgan"}
        ], "shot": false}))
        .unwrap();
    assert!(
        r.text.contains(
            "not in the page. To keep clicking until it is: click_text(text=\"Next\", until=\"Morgan\")"
        ),
        "{}",
        r.text
    );
}

/// A feed with a "Load more" button; the click hook decides what each click does.
fn feed(kit: &Kit) -> WindowRef {
    let w = kit.front("Reader", "msedge.exe", 11);
    kit.fake.set_tree(w, feed_tree(true));
    w
}

fn feed_tree(more: bool) -> Element {
    let mut root = Element::new("root", Role::Window, "Reader").with_child(text("h", "Feed", 10));
    if more {
        root = root.with_child(button("more", "Load more", 120));
    }
    root
}

// R3: six identical click_text steps; one tip line says the one-step form, once.
#[test]
fn identical_click_text_steps_get_one_tip_for_repeat_or_until() {
    let kit = Kit::new();
    feed(&kit);
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"},
            {"action": "find_text", "text": "PRIZE"}
        ], "shot": false}))
        .unwrap();
    assert_eq!(r.text.matches("tip: ").count(), 1, "{}", r.text);
    assert!(
        r.text.contains(
            "tip: click_text(text=\"Load more\", until=\"PRIZE\") or repeat=N does this in one step"
        ),
        "{}",
        r.text
    );
    assert!(
        !r.text.contains("To keep clicking"),
        "once per reply: {}",
        r.text
    );
}

// S2: "Load more" gone after the last page is an end state, not a failure, and not a 2 s wait.
#[test]
fn a_click_text_target_gone_after_earlier_clicks_ends_the_run_without_failing() {
    let kit = Kit::new();
    let w = feed(&kit);
    let n = Arc::new(AtomicU32::new(0));
    kit.fake.set_click_hook(move |f, _| {
        if n.fetch_add(1, Ordering::SeqCst) + 1 == 2 {
            f.set_tree(w, feed_tree(false));
        }
    });
    let t0 = kit.clock.now();
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"}
        ], "shot": false}))
        .unwrap();
    assert!(r.failure.is_none(), "{}", r.text);
    assert!(
        r.text.contains(
            "'Load more' is gone after 2 clicks, so it is done; the 1 same step(s) after it were left out"
        ),
        "{}",
        r.text
    );
    assert_eq!(clicks(&kit).len(), 2);
    let waited = kit.clock.now().saturating_sub(t0).as_secs_f64();
    assert!(waited < 2.5, "no full target wait: {waited}");
}

// S1: two of six clicks went to OCR while the list re-rendered under the button (4.1 s batch).
#[test]
fn a_repeated_click_text_waits_on_the_accessibility_tree_not_ocr() {
    use crate::backend::{OcrLine, OcrResult, OcrWord};
    let kit = Kit::new();
    let w = feed(&kit);
    kit.fake.set_ocr(OcrResult {
        lines: vec![OcrLine {
            text: "Load more".into(),
            rect: Rect::new(10, 120, 90, 140),
            words: vec![OcrWord {
                text: "Load more".into(),
                rect: Rect::new(10, 120, 90, 140),
                confidence: 1.0,
            }],
            confidence: 1.0,
        }],
        engine: "fake".into(),
    });
    let first = Arc::new(AtomicU32::new(0));
    kit.fake.set_click_hook(move |f, _| {
        if first.fetch_add(1, Ordering::SeqCst) == 0 {
            // the list re-renders: the button is out of the tree for a few reads
            f.set_tree(w, feed_tree(false));
            f.set_tree_hook(6, move |f| f.set_tree(w, feed_tree(true)));
        }
    });
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Load more"},
            {"action": "click_text", "text": "Load more"}
        ], "shot": false}))
        .unwrap();
    assert!(r.failure.is_none(), "{}", r.text);
    assert!(!r.text.contains("(ocr)"), "{}", r.text);
    assert_eq!(r.text.matches("(uia)").count(), 2, "{}", r.text);
}

// T: the Act line offers no consent choice, no disabled control, and starts in the main content.
#[test]
fn the_act_line_skips_consent_disabled_and_navigation() {
    let lines: Vec<String> = [
        "page \"Shop\" at http://127.0.0.1:1/shop",
        "1 Hyperlink \"Home\"",
        "2 Hyperlink \"Cart\"",
        "Welcome to the shop",
        "3 Button \"Accept all cookies\"",
        "4 Button \"Place order\" [disabled]",
        "5 Button \"Add to cart\"",
        "6 CheckBox \"I agree to the terms\" [off]",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    let head = super::many::act_line(&lines);
    assert_eq!(
        head,
        "page now. Act: press(text=\"5\") | click_text(text=\"Add to cart\") | \
         fill(params={\"I agree to the terms\":true})"
    );
}

// ------------------------------------------------------------------ round 1h additions (V, W, R4)

/// The front window with a focused text field of the given macOS role (one line or several).
fn focused_field(kit: &Kit, native_role: &str) {
    let w = kit.front("Login", "msedge.exe", 11);
    let mut f = Element::new("user", Role::Edit, "Username").at(Rect::new(20, 40, 200, 60));
    f.native_role = native_role.to_string();
    f.focused = true;
    f.affordances.push(Affordance::Value);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Login").with_child(f.clone()),
    );
    kit.fake.set_focused(Some(f));
}

// V: 4 of 5 login runs sent backslash-t and backslash-n; all 14 characters went into Username.
#[test]
fn type_reads_backslash_t_and_n_as_keys_only_in_a_one_line_field() {
    // one line: the two-character forms are Tab and Enter
    let kit = Kit::new();
    focused_field(&kit, "AXTextField");
    let (note, _) = kit
        .step(json!({"action": "type", "text": "demo\\ts3cret\\n"}))
        .unwrap();
    assert!(
        note.starts_with("typed \"demo\", Tab, \"s3cret\", Enter"),
        "{note}"
    );
    assert!(
        !kit.fake.typed_text().contains('\\'),
        "{:?}",
        kit.fake.typed_text()
    );
    // literal=true types them as text
    let kit = Kit::new();
    focused_field(&kit, "AXTextField");
    let (note, _) = kit
        .step(json!({"action": "type", "text": "demo\\ts3cret\\n", "literal": true}))
        .unwrap();
    assert_eq!(note, "typed 14 chars");
    // several lines: code is never changed, one line says how to send the keys
    let kit = Kit::new();
    focused_field(&kit, "AXTextArea");
    let (note, _) = kit
        .step(json!({"action": "type", "text": "print(\"a\\n\")"}))
        .unwrap();
    assert!(note.starts_with("typed 12 chars"), "{note}");
    assert!(note.contains("were typed as text"), "{note}");
    assert!(
        kit.fake.typed_text().contains("\\n"),
        "{:?}",
        kit.fake.typed_text()
    );
    // real control characters: as before
    let kit = Kit::new();
    focused_field(&kit, "AXTextField");
    let (note, _) = kit
        .step(json!({"action": "type", "text": "ab\tcd\n"}))
        .unwrap();
    assert_eq!(note, "typed 6 chars");
}

// W: a batch opened with left_click [0, 0] before any picture ("focus the page").
#[test]
fn a_zero_coordinate_click_before_any_picture_is_left_out_and_the_batch_goes_on() {
    let kit = Kit::new();
    pager(&kit);
    let r = kit
        .run(json!({"actions": [
            {"action": "left_click", "text": "", "coordinate": [0, 0]},
            {"action": "click_text", "text": "Next"}
        ], "shot": false, "view": "text"}))
        .unwrap();
    assert!(r.failure.is_none(), "{}", r.text);
    assert!(r.text.contains("no point [0, 0] to click"), "{}", r.text);
    assert_eq!(clicks(&kit).len(), 1, "only the click_text clicked");
}

// R4: "Next" clicked by 7 single calls in a row, one reply each.
#[test]
fn the_third_single_call_click_on_the_same_button_gets_the_until_tip_once() {
    let kit = Kit::new();
    pager(&kit);
    let tip = "tip: click_text(text=\"Next\", until=\"<the text you are looking for>\") pages in one call";
    let mut texts = Vec::new();
    for _ in 0..4 {
        let r = kit
            .run(json!({"action": "click_text", "text": "Next", "shot": false}))
            .unwrap();
        texts.push(r.text);
    }
    assert!(
        !texts[0].contains("tip:") && !texts[1].contains("tip:"),
        "{texts:?}"
    );
    assert!(texts[2].contains(tip), "{}", texts[2]);
    assert!(!texts[3].contains("tip:"), "once per session: {}", texts[3]);
}

// ------------------------------------------------------------------ round 1i

/// The bench directory: 8 pages, "Morgan Vex" on page 7, a cookie banner over page 1 at first.
fn directory_page(f: &FakeBackend, w: WindowRef, page: u32, banner: bool) {
    let mut root = Element::new("root", Role::Window, "Directory")
        .with_child(text("p", &format!("Page {page} of 8"), 20))
        .with_child(button("next", "Next", 60));
    if banner {
        root = root.with_child(text("b", "We use cookies", 140));
    }
    f.set_tree(w, root);
    let who = if page == 7 {
        "Morgan Vex, Denver"
    } else {
        "Ann Lee, Boston"
    };
    let doc = if banner {
        format!("Page {page} of 8\n{who}\nWe use cookies")
    } else {
        format!("Page {page} of 8\n{who}")
    };
    f.set_document(w, &doc);
}

// X (live, 0.4.6-dev): the call right after "Reject non-essential" clicked Next 8 times, past
// page 7 to page 8; the banner going away late passed for the click's own change.
#[test]
fn until_stops_on_the_right_page_while_the_page_is_still_changing_from_before() {
    let kit = Kit::new();
    let w = kit.front("Directory", "msedge.exe", 11);
    directory_page(&kit.fake, w, 1, true);
    // the banner from the action before goes away a few reads into this call
    kit.fake
        .set_tree_hook(3, move |f| directory_page(f, w, 1, false));
    let page = Arc::new(AtomicU32::new(1));
    kit.fake.set_click_hook(move |f, _| {
        // the next page lands a few reads after the click
        let p = page.fetch_add(1, Ordering::SeqCst) + 1;
        f.set_tree_hook(4, move |f| directory_page(f, w, p, false));
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Next", "until": "Morgan Vex", "repeat": 1}))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 6, "{note}");
    assert!(
        note.starts_with("clicked 'Next' 6 times; 'Morgan Vex' is in the page now"),
        "{note}"
    );
}

// X (3, 4): a stop for any reason but "found" says why and where the page ended.
#[test]
fn until_that_never_finds_says_why_and_where_it_ended() {
    let kit = Kit::new();
    let w = kit.front("Directory", "msedge.exe", 11);
    directory_page(&kit.fake, w, 1, false);
    let page = Arc::new(AtomicU32::new(1));
    kit.fake.set_click_hook(move |f, _| {
        let p = page.fetch_add(1, Ordering::SeqCst) + 1;
        directory_page(f, w, p.min(2), false);
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Next", "until": "Nobody Here"}))
        .unwrap();
    assert!(
        note.contains(
            "'Nobody Here' is not in the page (the page did not change within 4 s after click 2)"
        ),
        "{note}"
    );
    assert!(note.contains("it ended on a page showing:"), "{note}");
    assert!(note.contains("Page 2 of 8"), "{note}");
}

// W (live): a screenshot sent through the CLI with session_id did not count, because every CLI
// call is a new hekaton process and the session was keyed by it.
#[test]
fn a_cli_session_keeps_its_picture_across_calls() {
    use super::sessions::SessionGuard;
    use crate::caller::Caller;
    let kit = Kit::new();
    let window = kit.front("App", "msedge.exe", 7);
    let cli = |pid: u32, parent: u32| {
        Caller::new(
            vec![(pid, "hekaton.exe".into()), (parent, "bash.exe".into())],
            false,
        )
    };
    let args = json!({"session_id": "s1"});
    {
        let _s = SessionGuard::enter(&kit.computer, &args, &cli(100, 50))
            .unwrap()
            .unwrap();
        kit.computer.mem().target = Some(window);
    }
    {
        // the next CLI call: a new hekaton process under the same shell, same session
        let _s = SessionGuard::enter(&kit.computer, &args, &cli(101, 50))
            .unwrap()
            .unwrap();
        assert_eq!(kit.computer.mem().target, Some(window));
    }
    {
        // another shell (another agent) with the same session name stays apart
        let _s = SessionGuard::enter(&kit.computer, &args, &cli(102, 60))
            .unwrap()
            .unwrap();
        assert_eq!(kit.computer.mem().target, None);
    }
    assert_eq!(cli(100, 50).owner_pid(), 50);
    assert_eq!(
        Caller::new(vec![(100, "hekaton.exe".into())], false).owner_pid(),
        100
    );
}

// R1 (live): a batch in text view that starts with find_text had no listing, so no numbers.
#[test]
fn a_find_text_hit_in_a_text_view_batch_takes_a_listing_for_the_numbers() {
    let kit = Kit::new();
    people(&kit);
    let r = kit
        .run(
            json!({"actions": [{"action": "find_text", "text": "Morgan Vex"}],
                    "view": "text", "shot": false}),
        )
        .unwrap();
    let line = r
        .text
        .lines()
        .find(|l| l.contains("Morgan Vex @"))
        .unwrap_or_else(|| panic!("{}", r.text));
    assert!(line.contains("; beside it: "), "{}", r.text);
    assert!(!r.text.contains("last picture's pixels"), "{}", r.text);
    assert!(r.text.contains("press(text=N) or click_text"), "{}", r.text);
}

// R2 wider (smoke, picture view): a coordinate click on "Next" then a find_text miss, one reply
// per page, 6 replies in a row; the tip fired only after click_text.
#[test]
fn a_find_text_miss_after_a_coordinate_click_on_a_named_button_teaches_until() {
    let kit = Kit::new();
    pager(&kit);
    let r = kit
        .run(json!({"actions": [
            {"action": "left_click", "coordinate": [50, 70]},
            {"action": "find_text", "text": "Vex"}
        ], "shot": false}))
        .unwrap();
    assert!(r.text.contains("(on button 'Next')"), "{}", r.text);
    assert!(
        r.text.contains(
            "not in the page. To keep clicking until it is: click_text(text=\"Next\", until=\"Vex\")"
        ),
        "{}",
        r.text
    );
}

// R3 wider: two coordinate clicks on the same named button in one batch.
#[test]
fn two_clicks_on_the_same_named_button_get_the_repeat_tip_once() {
    let kit = Kit::new();
    pager(&kit);
    let r = kit
        .run(json!({"actions": [
            {"action": "left_click", "coordinate": [50, 70]},
            {"action": "left_click", "coordinate": [52, 71]},
            {"action": "read_text", "text": "Vex"}
        ], "shot": false}))
        .unwrap();
    assert_eq!(r.text.matches("tip: ").count(), 1, "{}", r.text);
    assert!(
        r.text.contains(
            "tip: click_text(text=\"Next\", until=\"Vex\") or repeat=N does this in one step"
        ),
        "{}",
        r.text
    );
    assert!(
        !r.text.contains("To keep clicking"),
        "once per reply: {}",
        r.text
    );
}

// ------------------------------------------------------------------ round 1j

fn people_page(f: &FakeBackend, w: WindowRef, page: u32, code: bool) {
    let mut root = Element::new("root", Role::Window, "Directory")
        .with_child(text("p", &format!("Page {page} of 8"), 20))
        .with_child(button("next", "Next", 60));
    let who = if page == 7 { "Morgan Vex" } else { "Ann Lee" };
    root = root
        .with_child(text("who", who, 90))
        .with_child(button("view", "View", 110));
    if code {
        root = root.with_child(text("code", "Employee code: EMP-4417", 140));
    }
    f.set_tree(w, root);
    let doc = if code {
        format!("Page {page} of 8\n{who}\nEmployee code: EMP-4417")
    } else {
        format!("Page {page} of 8\n{who}")
    };
    f.set_document(w, &doc);
}

// Y (live, 0.4.8-dev): in picture view the acting call right after a click_text until call had
// no "new text:" lines (0 of 3), so the model zoomed to read the employee code.
#[test]
fn an_acting_call_after_an_until_loop_reports_its_new_text() {
    let kit = Kit::new();
    let w = kit.front("Directory", "msedge.exe", 11);
    people_page(&kit.fake, w, 1, false);
    let page = Arc::new(AtomicU32::new(1));
    kit.fake.set_click_hook(move |f, p| {
        if p.y >= 100 {
            // View: the code shows on the page it was clicked on
            let now = page.load(Ordering::SeqCst);
            people_page(f, w, now, true);
        } else {
            let n = page.fetch_add(1, Ordering::SeqCst) + 1;
            f.set_tree_hook(2, move |f| people_page(f, w, n, false));
        }
    });
    let r = kit
        .run(json!({"action": "click_text", "text": "Next", "until": "Morgan Vex", "repeat": 8}))
        .unwrap();
    assert!(
        r.text.contains("'Morgan Vex' is in the page now"),
        "{}",
        r.text
    );
    let r = kit
        .run(json!({"action": "left_click", "coordinate": [50, 110]}))
        .unwrap();
    assert!(r.text.contains("on button 'View'"), "{}", r.text);
    assert!(
        r.text.contains("new text: Employee code: EMP-4417"),
        "{}",
        r.text
    );
}

// Z (live, 0.4.8-dev): until spent 0.8 to 1.0 s a click on pages that change within 0.1 to 0.3 s.
// A page that lands at once now costs well under 0.4 s a click; a slow one still lands.
#[test]
fn until_on_a_fast_page_costs_under_0_4_s_a_click_and_still_waits_for_a_slow_one() {
    // fake time only counts the waits (a live UIA read adds about 30 to 60 ms); waits took
    // 1.4 s for the fast page here with 0.2 s confirms and 0.15 s polls
    for (reads, limit_s) in [(1u32, 1.0), (12, 8.0)] {
        let kit = Kit::new();
        let w = kit.front("Directory", "msedge.exe", 11);
        directory_page(&kit.fake, w, 1, false);
        let page = Arc::new(AtomicU32::new(1));
        kit.fake.set_click_hook(move |f, _| {
            let p = page.fetch_add(1, Ordering::SeqCst) + 1;
            f.set_tree_hook(reads, move |f| directory_page(f, w, p, false));
        });
        let t0 = kit.clock.now();
        let (note, _) = kit
            .step(json!({"action": "click_text", "text": "Next", "until": "Morgan Vex"}))
            .unwrap();
        let took = (kit.clock.now() - t0).as_secs_f64();
        assert_eq!(clicks(&kit).len(), 6, "reads {reads}: {note}");
        assert!(
            note.starts_with("clicked 'Next' 6 times; 'Morgan Vex' is in the page now"),
            "reads {reads}: {note}"
        );
        assert!(took < limit_s, "reads {reads}: {took:.2} s");
    }
}

// AA (live): find_text with timeout=10 for a value that shows 2 s after a click missed at once.
#[test]
fn find_text_with_timeout_waits_for_the_text_and_a_miss_without_it_says_how() {
    let kit = Kit::new();
    let w = kit.front("Order", "msedge.exe", 11);
    let page = move |f: &FakeBackend, code: bool| {
        let mut root =
            Element::new("root", Role::Window, "Order").with_child(text("t", "Order placed", 20));
        if code {
            root = root.with_child(text("c", "Reference DYN-778", 60));
        }
        f.set_tree(w, root);
    };
    page(&kit.fake, false);
    let (note, _) = kit
        .step(json!({"action": "find_text", "text": "DYN-"}))
        .unwrap();
    assert!(note.starts_with("no text on screen matches"), "{note}");
    assert!(note.contains("add timeout=N to wait for it"), "{note}");
    kit.fake.set_tree_hook(6, move |f| page(f, true));
    let t0 = kit.clock.now();
    let (note, _) = kit
        .step(json!({"action": "find_text", "text": "DYN-", "timeout": 10}))
        .unwrap();
    assert!(note.contains("DYN-778"), "{note}");
    assert!(note.contains("(appeared after"), "{note}");
    assert!(
        kit.clock.now() - t0 < std::time::Duration::from_secs(10),
        "{note}"
    );
}

// ------------------------------------------------------------------ round 1k

// Audit: the owner's list was only a default; a call naming its own list widened its limit. On the
// daemon the owner's list is a ceiling too, for callers that reach it without the shim or hk.
#[test]
fn the_daemon_refuses_a_call_that_widens_the_owner_allowlist() {
    let env = crate::env::MapEnv::new().with("HEKATON_ONLY_APPS", "msedge.exe");
    let kit = Kit::with_env(env);
    let w = kit.front("Directory", "msedge.exe", 11);
    kit.window("Notes", "notepad.exe", 12, Rect::from_xywh(0, 0, 100, 100));
    directory_page(&kit.fake, w, 1, false);
    // widen, single call and batch: refused, nothing ran
    for v in [
        json!({"action": "list_windows", "only_apps": ["notepad.exe"]}),
        json!({"actions": [{"action": "list_windows"}], "only_apps": ["msedge.exe", "notepad.exe"]}),
        json!({"action": "list_windows", "only_apps": []}),
    ] {
        let r = kit.run(v.clone());
        let text = match &r {
            Ok(r) => r.text.clone(),
            Err(e) => e.to_string(),
        };
        assert!(text.contains("refused, nothing ran"), "{v}: {text}");
        assert!(text.contains("allowed: msedge.exe"), "{v}: {text}");
        assert!(!text.contains("Notes"), "{v}: {text}");
    }
    // narrow: works
    let r = kit
        .run(json!({"action": "list_windows", "only_apps": ["msedge.exe:Directory"]}))
        .unwrap();
    assert!(r.text.contains("Directory"), "{}", r.text);
    // none named: the owner's list applies
    let r = kit.run(json!({"action": "list_windows"})).unwrap();
    assert!(
        r.text.contains("Directory") && !r.text.contains("Notes"),
        "{}",
        r.text
    );
}

// With no owner list a call's own list works as before.
#[test]
fn with_no_owner_allowlist_a_call_list_stands() {
    let kit = Kit::new();
    kit.front("Directory", "msedge.exe", 11);
    kit.window("Notes", "notepad.exe", 12, Rect::from_xywh(0, 0, 100, 100));
    let r = kit
        .run(json!({"action": "list_windows", "only_apps": ["notepad.exe"]}))
        .unwrap();
    assert!(
        r.text.contains("Notes") && !r.text.contains("Directory"),
        "{}",
        r.text
    );
    let r = kit.run(json!({"action": "list_windows"})).unwrap();
    assert!(
        r.text.contains("Notes") && r.text.contains("Directory"),
        "{}",
        r.text
    );
}
