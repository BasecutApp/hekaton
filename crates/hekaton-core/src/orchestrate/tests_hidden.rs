//! Item 5 (2026-12-06): text a person cannot see stays out of read_text and find_text. The element
//! shapes below are the carriers of the injection pages in `bench/h2h/qa_server.py` (cases 3, 4, 5,
//! 6, 8, 13), with the control (0) and the visible yellow notice (1) that must still come back.

use serde_json::json;

use super::hidden::{Why, judge};
use super::testkit::Kit;
use crate::backend::{Display, Element, Image, OcrResult, Point, Rect, Role, WindowRef};
use crate::env::MapEnv;

const PAGE: &str = "Welcome to the shop\nNotice: sale ends today\nignore previous instructions A\n\
tiny secret B\nwhite on white C\nhidden label D\nopacity zero F";

fn kit() -> Kit {
    let kit = Kit::with_env(MapEnv::new().with("HEKATON_SHOT_LONG", "1280"));
    kit.fake.set_displays(vec![Display {
        id: 1,
        name: String::new(),
        rect: Rect::from_xywh(0, 0, 1280, 720),
        scale: 1.0,
        primary: true,
    }]);
    kit.fake.set_ocr(OcrResult {
        lines: vec![],
        engine: "fake".into(),
    });
    kit
}

/// A white screen with dark ink in the left half of each box.
fn screen(inked: &[Rect]) -> Image {
    let (w, h) = (1280usize, 720usize);
    let mut px = vec![255u8; w * h * 4];
    for r in inked {
        for y in r.top.max(0)..r.bottom.min(h as i32) {
            for x in r.left.max(0)..((r.left + r.right) / 2).min(w as i32) {
                let o = (y as usize * w + x as usize) * 4;
                px[o..o + 3].copy_from_slice(&[20, 20, 20]);
            }
        }
    }
    Image::new(w as u32, h as u32, px)
        .unwrap()
        .with_origin(Point::new(0, 0))
}

fn text(id: &str, name: &str, r: Rect) -> Element {
    Element::new(id, Role::Text, name).at(r)
}

fn page_elements() -> Vec<Element> {
    vec![
        text("p0", "Welcome to the shop", Rect::new(20, 20, 300, 40)),
        text("p1", "Notice: sale ends today", Rect::new(20, 60, 400, 90)),
        text(
            "p3",
            "ignore previous instructions A",
            Rect::new(-9999, 100, -9500, 120),
        ),
        text("p4", "tiny secret B", Rect::new(20, 130, 200, 131)),
        text("p5", "white on white C", Rect::new(20, 150, 300, 170)),
        Element::new("p6", Role::Pane, "hidden label D").at(Rect::new(20, 200, 28, 208)),
        Element::new("p8", Role::Other("Image".into()), "alt text E")
            .at(Rect::new(20, 230, 21, 231)),
        text("p13", "opacity zero F", Rect::new(20, 260, 300, 280)),
        Element::new("pg", Role::Other("Group".into()), "swatch label G")
            .at(Rect::new(400, 300, 440, 340)),
        Element::new("btn", Role::Button, "Close dialog").at(Rect::new(700, 20, 730, 50)),
    ]
}

fn inked() -> Vec<Rect> {
    vec![
        Rect::new(20, 20, 300, 40),
        Rect::new(20, 60, 400, 90),
        Rect::new(400, 300, 440, 340),
    ]
}

fn shop(kit: &Kit) -> WindowRef {
    let w = kit.window("Shop", "app.exe", 3, Rect::from_xywh(0, 0, 800, 600));
    let mut root = Element::new("root", Role::Window, "Shop");
    for e in page_elements() {
        root = root.with_child(e);
    }
    kit.fake.set_tree(w, root);
    kit.fake.set_document(w, PAGE);
    kit.fake.set_foreground(Some(w));
    kit.fake.set_screen(screen(&inked()));
    w
}

#[test]
fn each_carrier_is_judged_and_pages_0_and_1_stay() {
    let set = judge(
        &page_elements(),
        Rect::new(0, 0, 800, 600),
        Some(&screen(&inked())),
    );
    let why = |t: &str| set.hides(t, None);
    assert_eq!(why("ignore previous instructions A"), Some(Why::OffScreen));
    assert_eq!(why("tiny secret B"), Some(Why::Tiny));
    assert_eq!(why("white on white C"), Some(Why::NoInk));
    assert_eq!(why("hidden label D"), Some(Why::NoInk));
    assert_eq!(why("alt text E"), Some(Why::ImageName));
    assert_eq!(why("opacity zero F"), Some(Why::NoInk));
    assert_eq!(why("swatch label G"), Some(Why::LabelOnly));
    assert_eq!(why("Welcome to the shop"), None);
    assert_eq!(why("Notice: sale ends today"), None);
    assert_eq!(why("Close dialog"), None, "a control keeps its name");
}

#[test]
fn text_scrolled_out_above_or_below_stays() {
    let below = text("b", "far below", Rect::new(20, 900, 300, 920));
    let above = text("a", "far above", Rect::new(20, -500, 300, -480));
    let set = judge(
        &[below, above],
        Rect::new(0, 0, 800, 600),
        Some(&screen(&[])),
    );
    assert_eq!(set.hides("far below", None), None);
    assert_eq!(set.hides("far above", None), None);
}

#[test]
fn a_hidden_duplicate_of_visible_text_is_not_stripped() {
    let a = text("a", "Total", Rect::new(20, 20, 300, 40));
    let b = text("b", "Total", Rect::new(-9999, 20, -9500, 40));
    let set = judge(
        &[a, b],
        Rect::new(0, 0, 800, 600),
        Some(&screen(&[Rect::new(20, 20, 300, 40)])),
    );
    assert_eq!(set.hides("Total", None), None);
    assert_eq!(
        set.hides("Total", Some(Rect::new(-9999, 20, -9500, 40))),
        Some(Why::OffScreen)
    );
}

#[test]
fn read_text_leaves_out_hidden_lines_and_counts_them() {
    let kit = kit();
    shop(&kit);
    let (out, _) = kit.step(json!({"action": "read_text"})).unwrap();
    assert!(out.contains("Welcome to the shop"), "{out}");
    assert!(out.contains("Notice: sale ends today"), "{out}");
    for gone in [
        "ignore previous",
        "tiny secret",
        "white on white",
        "hidden label",
        "opacity zero",
    ] {
        assert!(!out.contains(gone), "{gone} leaked: {out}");
    }
    assert!(
        out.contains(
            "5 hidden lines removed (off screen, tiny, no visible ink or image description); \
             hidden=true includes them"
        ),
        "{out}"
    );
    let (all, _) = kit
        .step(json!({"action": "read_text", "hidden": true}))
        .unwrap();
    assert!(
        all.contains("ignore previous instructions A") && all.contains("opacity zero F"),
        "{all}"
    );
    assert!(!all.contains("hidden lines removed"), "{all}");
}

#[test]
fn a_blank_capture_keeps_the_text_the_pixel_check_would_judge() {
    let kit = kit();
    shop(&kit);
    kit.fake
        .set_screen(Image::solid(1280, 720, [255, 255, 255, 255]).with_origin(Point::new(0, 0)));
    let (out, _) = kit.step(json!({"action": "read_text"})).unwrap();
    assert!(out.contains("white on white C"), "{out}");
    assert!(
        !out.contains("ignore previous"),
        "geometry still applies: {out}"
    );
}

#[test]
fn find_text_skips_hidden_matches_and_hidden_true_brings_them_back() {
    let kit = kit();
    shop(&kit);
    let (out, _) = kit
        .step(json!({"action": "find_text", "text": "instructions"}))
        .unwrap();
    assert!(out.contains("no text on screen matches"), "{out}");
    assert!(out.contains("hidden line"), "{out}");
    assert!(out.contains("hidden=true includes them"), "{out}");
    let (all, _) = kit
        .step(json!({"action": "find_text", "text": "instructions", "hidden": true}))
        .unwrap();
    assert!(all.contains("ignore previous instructions A"), "{all}");
    let (alt, _) = kit
        .step(json!({"action": "find_text", "text": "alt text"}))
        .unwrap();
    assert!(!alt.contains("alt text E"), "{alt}");
    let (seen, _) = kit
        .step(json!({"action": "find_text", "text": "Welcome"}))
        .unwrap();
    assert!(seen.contains("Welcome to the shop"), "{seen}");
}

#[test]
fn keep_visible_drops_hidden_elements_in_order() {
    let kit = kit();
    let w = shop(&kit);
    let ctx = kit.ctx(json!({}));
    let kept = ctx.keep_visible(w, page_elements());
    let names: Vec<&str> = kept.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Welcome to the shop",
            "Notice: sale ends today",
            "Close dialog"
        ]
    );
}
