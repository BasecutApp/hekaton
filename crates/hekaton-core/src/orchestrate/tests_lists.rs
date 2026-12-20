//! 2026-12-20 film take: `click_text` on an item of an open list that has it out of view. TurboCASH's
//! account list opened scrolled to its last item; the wheel over it and a drag of its bar did
//! nothing, and clicks at a spot from an older picture chose the wrong account twice (45 s).
//! A person types the first letters or pages with the list's keys; so does `click_text` now.

use serde_json::json;

use super::testkit::Kit;
use crate::backend::fake::{FakeBackend, InputEvent};
use crate::backend::{
    Caret, Element, MouseButton, OcrLine, OcrResult, OcrWord, Point, Rect, Role, WindowInfo,
    WindowRef,
};
use crate::keys::Key;

/// Where the open list is drawn.
const LIST: Rect = Rect::new(100, 100, 300, 220);

/// The books window in front (nothing named in its tree) and, unless `open` is false, its open
/// account list: an untitled window of the same app.
fn books(kit: &Kit, open: bool) -> WindowRef {
    let w = kit.front("Purchases", "accounting.exe", 11);
    kit.fake
        .set_tree(w, Element::new("root", Role::Window, "Purchases"));
    if open {
        open_list(kit);
    }
    w
}

/// The open account list: an untitled window of the same app, which closes when an item is
/// clicked, as most lists do.
fn open_list(kit: &Kit) -> WindowRef {
    let list = kit
        .fake
        .add_window(WindowInfo::basic("", "accounting.exe", 11, LIST));
    kit.fake.set_click_hook(move |f, _| f.close_window(list));
    list
}

/// OCR reads these lines, one per row of the list, from the top.
fn shows(f: &FakeBackend, rows: &[&str]) {
    f.set_ocr(OcrResult {
        lines: rows
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let top = LIST.top + 4 + 20 * i as i32;
                let rect = Rect::new(LIST.left + 4, top, LIST.left + 180, top + 16);
                OcrLine {
                    text: (*t).into(),
                    rect,
                    words: vec![OcrWord {
                        text: (*t).into(),
                        rect,
                        confidence: 1.0,
                    }],
                    confidence: 1.0,
                }
            })
            .collect(),
        engine: "fake".into(),
    });
}

fn clicks(kit: &Kit) -> Vec<Point> {
    kit.fake
        .events()
        .into_iter()
        .filter_map(|e| match e {
            InputEvent::Click {
                at,
                button: MouseButton::Left,
                ..
            } => Some(at),
            _ => None,
        })
        .collect()
}

fn keys(kit: &Kit) -> Vec<Key> {
    kit.fake
        .events()
        .into_iter()
        .filter_map(|e| match e {
            InputEvent::KeyDown(k) => Some(k),
            _ => None,
        })
        .collect()
}

fn typed(kit: &Kit) -> String {
    kit.fake
        .events()
        .into_iter()
        .filter_map(|e| match e {
            InputEvent::Type(c) => Some(c),
            _ => None,
        })
        .collect()
}

fn scrolled(kit: &Kit) -> bool {
    kit.fake
        .events()
        .iter()
        .any(|e| matches!(e, InputEvent::Scroll { .. }))
}

/// A text box has the focus: the list is paged, never typed into.
fn caret(kit: &Kit) {
    kit.fake.set_caret(Some(Caret {
        x: 120,
        y: 90,
        height: 14,
    }));
}

#[test]
fn an_item_above_the_view_of_an_open_list_is_paged_to_with_its_keys_then_clicked() {
    let kit = Kit::new();
    books(&kit, true);
    caret(&kit);
    shows(&kit.fake, &["Bad Debts Recovered", "Sales", "Empty"]);
    kit.fake.set_chord_hook(|f, k| {
        if k == [Key::PageUp] {
            shows(f, &["Purchases", "Cost of Sales", "Delivery Charges"]);
        }
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(
        note.starts_with("clicked 'Cost of Sales' (open list) at"),
        "{note}"
    );
    assert_eq!(keys(&kit), vec![Key::PageUp]);
    assert_eq!(typed(&kit), "", "a box with a text cursor gets no letters");
    assert!(!scrolled(&kit), "no wheel while a list is open");
    let c = clicks(&kit);
    assert_eq!(c.len(), 1);
    assert!(LIST.contains(c[0]), "{c:?}");
}

#[test]
fn an_item_below_is_reached_after_the_top_of_the_list_stops_moving() {
    let kit = Kit::new();
    books(&kit, true);
    caret(&kit);
    shows(&kit.fake, &["Cash", "Bank"]);
    kit.fake.set_chord_hook(|f, k| {
        if k == [Key::PageDown] {
            shows(f, &["Rent", "Cost of Sales"]);
        }
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "cost of sales"}))
        .unwrap();
    assert!(note.contains("(open list)"), "{note}");
    // one Page Up showed the same rows: the top; then down
    assert_eq!(keys(&kit), vec![Key::PageUp, Key::PageDown]);
}

#[test]
fn a_list_with_no_text_cursor_gets_the_first_letters_first() {
    let kit = Kit::new();
    books(&kit, true);
    shows(&kit.fake, &["Sales", "Empty"]);
    kit.fake.set_type_hook(|f, c| {
        if c == 't' {
            shows(f, &["Cost of Sales", "Delivery Charges"]);
        }
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(note.contains("(open list)"), "{note}");
    assert_eq!(typed(&kit), "Cost");
    assert!(keys(&kit).is_empty(), "{:?}", keys(&kit));
}

#[test]
fn an_item_the_list_does_not_hold_fails_after_both_ends_and_says_what_was_pressed() {
    let kit = Kit::new();
    books(&kit, true);
    caret(&kit);
    shows(&kit.fake, &["Sales", "Empty"]);
    let err = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .expect_err("not in the list");
    assert!(
        err.message()
            .starts_with("'Cost of Sales' is not in the open list: pressed 2 page keys"),
        "{}",
        err.message()
    );
    assert!(clicks(&kit).is_empty());
    assert_eq!(keys(&kit), vec![Key::PageUp, Key::PageDown]);
}

#[test]
fn with_no_list_open_a_missing_name_presses_nothing() {
    let kit = Kit::new();
    books(&kit, false);
    shows(&kit.fake, &["Sales", "Empty"]);
    let err = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .expect_err("nowhere");
    assert!(
        err.message()
            .starts_with("no text on screen matches 'Cost of Sales'"),
        "{}",
        err.message()
    );
    assert!(keys(&kit).is_empty());
    assert_eq!(typed(&kit), "");
}

#[test]
fn the_same_words_in_the_open_list_win_over_the_page_behind_it() {
    let kit = Kit::new();
    books(&kit, true);
    let mut lines: Vec<OcrLine> = Vec::new();
    for (t, top) in [("Cost of Sales", 40), ("Cost of Sales", 124)] {
        let rect = Rect::new(104, top, 280, top + 16);
        lines.push(OcrLine {
            text: t.into(),
            rect,
            words: vec![OcrWord {
                text: t.into(),
                rect,
                confidence: 1.0,
            }],
            confidence: 1.0,
        });
    }
    kit.fake.set_ocr(OcrResult {
        lines,
        engine: "fake".into(),
    });
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(note.starts_with("clicked 'Cost of Sales'"), "{note}");
    let c = clicks(&kit);
    assert!(LIST.contains(c[0]), "{c:?}");
}

/// Letters filter the list to the item, as TurboCASH's account list does.
fn filters_to_cost_of_sales(kit: &Kit) {
    shows(&kit.fake, &["Sales", "Empty"]);
    kit.fake.set_type_hook(|f, c| {
        if c == 't' {
            shows(f, &["Motor Costs Other", "Cost of Sales"]);
        }
    });
}

#[test]
fn a_list_that_closes_on_the_click_gets_no_enter() {
    let kit = Kit::new();
    books(&kit, true);
    filters_to_cost_of_sales(&kit);
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(
        note.contains("(open list)") && !note.contains("Enter"),
        "{note}"
    );
    assert!(keys(&kit).is_empty(), "{:?}", keys(&kit));
}

#[test]
fn a_list_still_open_with_the_item_after_the_click_gets_one_enter() {
    let kit = Kit::new();
    books(&kit, false);
    let list = open_list(&kit);
    kit.fake.set_click_hook(|_, _| {});
    kit.fake.set_chord_hook(move |f, k| {
        if k == [Key::Enter] {
            f.close_window(list);
        }
    });
    filters_to_cost_of_sales(&kit);
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(
        note.contains("so Enter took it and the list closed"),
        "{note}"
    );
    assert_eq!(keys(&kit), vec![Key::Enter]);
}

#[test]
fn a_list_still_open_after_the_enter_is_said_and_gets_no_second_key() {
    let kit = Kit::new();
    books(&kit, true);
    kit.fake.set_click_hook(|_, _| {});
    filters_to_cost_of_sales(&kit);
    let (note, _) = kit
        .step(json!({"action": "click_text", "text": "Cost of Sales"}))
        .unwrap();
    assert!(note.contains("still after one Enter"), "{note}");
    assert_eq!(keys(&kit), vec![Key::Enter]);
}
