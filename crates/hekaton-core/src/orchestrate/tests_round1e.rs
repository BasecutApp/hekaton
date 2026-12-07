//! Round 1e (2026-12-07): text view. A local model spent about 8 s reading each picture (shop-filter
//! run, a local model on one desktop GPU) and 0.6 to 1.5 s on a text reply, so with `view: "text"` (or the
//! owner's `HEKATON_VIEW=text`) an acting call lists the page as text instead of returning a picture.

use serde_json::json;

use super::many::{PAGE_LISTING_HEAD, View, cap_listing, resolve_view};
use super::testkit::Kit;
use crate::backend::{Affordance, Element, Rect, Role, WindowRef};
use crate::env::MapEnv;

fn invokable(mut e: Element) -> Element {
    e.affordances.push(Affordance::Invoke);
    e
}

fn shop(kit: &Kit) -> WindowRef {
    let w = kit.front("Shop", "brave.exe", 61);
    let text = |id: &str, t: &str, y: i32| {
        Element::new(id, Role::Text, t).at(Rect::new(10, y, 300, y + 18))
    };
    let mut cat = Element::new("cat", Role::ComboBox, "Category").at(Rect::new(10, 60, 300, 80));
    cat.value = Some("Shoes".into());
    let apply =
        invokable(Element::new("apply", Role::Button, "Apply").at(Rect::new(10, 100, 90, 120)));
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Shop")
            .with_child(text("h", "Filter products", 10))
            .with_child(cat)
            .with_child(apply)
            .with_child(text("st", "12 results", 130)),
    );
    w
}

fn number_of(listing: &str, label: &str) -> String {
    listing
        .lines()
        .find(|l| l.contains(label) && l.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .and_then(|l| l.split_whitespace().next())
        .unwrap_or_else(|| panic!("{label} not numbered in {listing}"))
        .to_string()
}

#[test]
fn text_view_lists_the_page_instead_of_a_picture() {
    let kit = Kit::new();
    shop(&kit);
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "view": "text"}))
        .unwrap();
    assert!(r.images.is_empty(), "{}", r.text);
    assert!(r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
    assert!(r.text.contains("Button \"Apply\""), "{}", r.text);
    assert!(r.text.contains("\"Category\""), "{}", r.text);
    assert!(r.text.contains("=\"Shoes\""), "{}", r.text);
    assert!(r.text.contains("Text \"12 results\""), "{}", r.text);
    // the numbers in the listing work with press
    let n = number_of(&r.text, "\"Apply\"");
    let p = kit
        .run(json!({"action": "press", "text": n, "view": "text"}))
        .unwrap();
    assert!(p.images.is_empty(), "{}", p.text);
    assert!(p.text.contains("Apply"), "{}", p.text);
    // the listing is screen text: the reply goes inside the untrusted markers
    assert!(super::many::quotes_screen(
        &json!({"action": "click_text"}),
        &r.text
    ));
}

#[test]
fn the_owner_setting_turns_text_view_on_and_a_call_can_still_ask_for_a_picture() {
    let kit = Kit::with_env(MapEnv::new().with("HEKATON_VIEW", "text"));
    shop(&kit);
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply"}))
        .unwrap();
    assert!(r.images.is_empty(), "{}", r.text);
    assert!(r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
    // shot=false is no reason to drop the listing in text view
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "shot": false}))
        .unwrap();
    assert!(r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
    // shot=true or view=picture: a picture as before, no listing
    for extra in [json!({"shot": true}), json!({"view": "picture"})] {
        let mut a = json!({"action": "click_text", "text": "Apply"});
        a.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let r = kit.run(a).unwrap();
        assert_eq!(r.images.len(), 1, "{}", r.text);
        assert!(!r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
    }
    // screenshot and zoom still return pictures
    let r = kit.run(json!({"action": "screenshot"})).unwrap();
    assert_eq!(r.images.len(), 1, "{}", r.text);
    let r = kit
        .run(json!({"action": "zoom", "region": [0, 0, 100, 100]}))
        .unwrap();
    assert_eq!(r.images.len(), 1, "{}", r.text);
}

#[test]
fn view_none_returns_neither_and_a_batch_lists_once_at_the_end() {
    let kit = Kit::new();
    shop(&kit);
    let r = kit
        .run(json!({"action": "click_text", "text": "Apply", "view": "none"}))
        .unwrap();
    assert!(r.images.is_empty());
    assert!(!r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
    let r = kit
        .run(json!({"actions": [
            {"action": "click_text", "text": "Apply"},
            {"action": "wait", "duration": 0.1}
        ], "view": "text"}))
        .unwrap();
    assert!(r.images.is_empty());
    assert_eq!(r.text.matches(PAGE_LISTING_HEAD).count(), 1, "{}", r.text);
    // a look (no acting step) gets no listing
    let r = kit
        .run(json!({"action": "find_text", "text": "results", "view": "text"}))
        .unwrap();
    assert!(!r.text.contains(PAGE_LISTING_HEAD), "{}", r.text);
}

#[test]
fn view_values_and_the_folder_display_mode() {
    let cfg = crate::config::Config::new(
        crate::paths::Paths::in_dir(std::env::temp_dir().join("hk-r1e-none")),
        MapEnv::new(),
    );
    let args = |v: serde_json::Value| super::testkit::Kit::args(v);
    let v = |a| resolve_view(&args(a), false, &cfg).unwrap();
    assert_eq!(v(json!({"action": "left_click"})), View::Picture);
    assert_eq!(
        v(json!({"action": "left_click", "shot": false})),
        View::None
    );
    assert_eq!(
        v(json!({"action": "left_click", "view": "TEXT"})),
        View::Text
    );
    assert_eq!(
        v(json!({"action": "folder", "view": "details"})),
        View::Picture
    );
    assert!(
        resolve_view(
            &args(json!({"action": "left_click", "view": "words"})),
            false,
            &cfg
        )
        .is_err()
    );
    let text = crate::config::Config::new(
        crate::paths::Paths::in_dir(std::env::temp_dir().join("hk-r1e-none")),
        MapEnv::new().with("HEKATON_VIEW", "text"),
    );
    assert_eq!(
        resolve_view(
            &args(json!({"action": "left_click", "compact": true})),
            true,
            &text
        )
        .unwrap(),
        View::Text
    );
}

#[test]
fn a_long_listing_keeps_the_controls_and_counts_what_was_cut() {
    let mut lines = vec!["window \"Big\"".to_string()];
    for i in 0..40 {
        lines.push(format!("Text \"{}\"", "paragraph text ".repeat(6)));
        lines.push(format!("{i} Button \"Action {i}\""));
    }
    let out = cap_listing(&lines);
    let total: usize = out.iter().map(|l| l.chars().count() + 1).sum();
    assert!(total <= 2500, "{total}");
    assert_eq!(out.iter().filter(|l| l.contains(" Button ")).count(), 40);
    assert!(out.last().unwrap().starts_with("(listing cut: "), "{out:?}");
    assert_eq!(out[0], "window \"Big\"");
    // a short one is untouched
    assert_eq!(cap_listing(&lines[..5]), lines[..5].to_vec());
}
