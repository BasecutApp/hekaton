//! What a hover opened, on the fake desktop (see `hover`).

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::testkit::Kit;
use crate::backend::fake::FakeBackend;
use crate::backend::{Backend, Element, Point, Rect, Role, WindowRef};

const MENUS: [(&str, i32, &[&str]); 3] = [
    ("File", 20, &["New", "Open"]),
    ("View", 120, &["Security", "Layout"]),
    ("Empty", 220, &[]),
];

fn button(id: &str, name: &str, x: i32, y: i32) -> Element {
    Element::new(id, Role::Button, name)
        .at(Rect::from_xywh(x, y, 80, 20))
        .with_child(
            Element::new(&format!("{id}-t"), Role::Text, name).at(Rect::from_xywh(
                x + 4,
                y + 2,
                40,
                16,
            )),
        )
}

/// A menu bar with the menu under `at` open, and a clock that ticks with every read.
fn bar(at: Option<Point>, tick: usize) -> Element {
    let mut root = Element::new("root", Role::Window, "App").with_child(
        Element::new("clock", Role::Text, &format!("{tick}.4")).at(Rect::from_xywh(400, 5, 40, 16)),
    );
    for (name, x, items) in MENUS {
        root = root.with_child(button(name, name, x, 30));
        if at.is_some_and(|p| Rect::from_xywh(x, 30, 80, 20).contains(p)) {
            for (i, item) in items.iter().enumerate() {
                root = root.with_child(button(item, item, x, 60 + 30 * i as i32));
            }
        }
    }
    root
}

/// Draw the menu under the pointer at the next read, and at every one after it.
fn follow(f: &FakeBackend, w: WindowRef, reads: Arc<AtomicUsize>) {
    f.set_tree_hook(1, move |f| {
        let tick = reads.fetch_add(1, Ordering::SeqCst);
        f.set_tree(w, bar(f.cursor_position().ok(), tick));
        follow(f, w, reads.clone());
    });
}

/// A window whose menus open under the pointer, and how often it was read.
fn app() -> (Kit, Arc<AtomicUsize>) {
    let kit = Kit::new();
    let w = kit.front("App", "app.exe", 11);
    kit.fake.set_tree(w, bar(None, 0));
    let reads = Arc::new(AtomicUsize::new(0));
    follow(&kit.fake, w, reads.clone());
    (kit, reads)
}

fn hover(points: &[[i32; 2]]) -> Value {
    let steps: Vec<Value> = points
        .iter()
        .map(|p| json!({"action": "mouse_move", "coordinate": p}))
        .collect();
    json!({"actions": steps, "shot": false})
}

#[test]
fn one_call_hovers_every_menu_and_names_what_each_opened() {
    let (kit, _) = app();
    let r = kit.run(hover(&[[40, 40], [140, 40]])).unwrap();
    assert!(
        r.text
            .contains("moved to [40, 40]; now shows 'New' [60, 70], 'Open' [60, 100]\n"),
        "{}",
        r.text
    );
    assert!(
        r.text
            .contains("moved to [140, 40]; now shows 'Security' [160, 70], 'Layout' [160, 100]\n"),
        "{}",
        r.text
    );
    assert!(!r.text.contains("tip:"), "{}", r.text);
}

#[test]
fn a_single_hover_names_it_too_and_says_that_several_fit_one_call() {
    let (kit, _) = app();
    let r = kit.run(hover(&[[40, 40]])).unwrap();
    assert!(r.text.contains("; now shows 'New' [60, 70]"), "{}", r.text);
    assert!(
        r.text
            .contains("tip: several mouse_move steps in one actions list"),
        "{}",
        r.text
    );
}

#[test]
fn a_hover_that_opens_nothing_adds_nothing_and_a_clock_is_not_news() {
    let (kit, _) = app();
    let r = kit.run(hover(&[[240, 40]])).unwrap();
    assert!(!r.text.contains("now shows"), "{}", r.text);
    assert!(!r.text.contains("tip:"), "{}", r.text);
}

// A game that steers with the pointer: after two moves that opened nothing, no more reads.
#[test]
fn a_call_that_only_steers_stops_being_watched() {
    let (kit, reads) = app();
    let reads = |n: i32| {
        let points: Vec<[i32; 2]> = (0..n).map(|i| [300, 200 + 5 * i]).collect();
        let before = reads.load(Ordering::SeqCst);
        kit.run(hover(&points)).unwrap();
        reads.load(Ordering::SeqCst) - before
    };
    assert_eq!(reads(4), reads(12));
}
