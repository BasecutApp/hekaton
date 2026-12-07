//! Defect 3 (2026-12-06): text from outside `only_apps` reached the model through find_text, zoom and
//! read_field (the taskbar included), a browser read listed other tabs and bookmarks, and the
//! taskbar was not painted out of masked pictures.

use serde_json::json;

use super::testkit::Kit;
use crate::backend::{
    Display, Element, Image, OcrResult, Point, Rect, Role, WindowInfo, WindowKind, WindowRef,
};
use crate::env::MapEnv;

fn kit() -> Kit {
    let kit = Kit::with_env(MapEnv::new().with("HEKATON_SHOT_LONG", "1280"));
    kit.fake.set_displays(vec![Display {
        id: 1,
        name: String::new(),
        rect: Rect::from_xywh(0, 0, 1280, 720),
        scale: 1.0,
        primary: true,
    }]);
    kit.fake.clear_screen();
    kit.fake.set_ocr(OcrResult {
        lines: vec![],
        engine: "fake".into(),
    });
    kit
}

/// Notepad (allowed) behind, and the owner's mail in front with names the task may not see.
fn mail_in_front(kit: &Kit) -> WindowRef {
    let notepad = kit.window(
        "Untitled - Notepad",
        "notepad.exe",
        1,
        Rect::from_xywh(0, 0, 600, 400),
    );
    kit.fake.set_tree(
        notepad,
        Element::new("n", Role::Window, "Notepad").with_child(
            Element::new("nb", Role::Button, "Save notes").at(Rect::new(10, 10, 90, 30)),
        ),
    );
    let mail = kit.window(
        "Inbox - Mail",
        "mail.exe",
        2,
        Rect::from_xywh(0, 0, 1280, 720),
    );
    kit.fake.set_tree(
        mail,
        Element::new("m", Role::Window, "Mail")
            .with_child(
                Element::new("m1", Role::Text, "Quarterly layoffs plan")
                    .at(Rect::new(100, 100, 400, 120)),
            )
            .with_child(
                Element::new("m2", Role::Button, "Reply to Dana").at(Rect::new(100, 200, 300, 230)),
            ),
    );
    kit.fake.set_foreground(Some(mail));
    mail
}

#[test]
fn find_text_under_only_apps_leaves_out_another_apps_window_and_counts_it() {
    let kit = kit();
    mail_in_front(&kit);
    let ctx = kit.ctx(json!({"only_apps": ["notepad.exe"]}));
    let (note, _) = ctx.find_text("layoffs").unwrap();
    assert!(!note.contains("Quarterly"), "{note}");
    assert!(note.contains("no text on screen matches"), "{note}");
    assert!(
        note.contains("(2 text items from windows of apps outside only_apps left out)"),
        "{note}"
    );
    // without the allowlist the same call finds it
    let (open, _) = kit.ctx(json!({})).find_text("layoffs").unwrap();
    assert!(open.contains("Quarterly layoffs plan"), "{open}");
}

#[test]
fn find_text_under_only_apps_leaves_out_the_taskbar_and_start() {
    let kit = kit();
    kit.window(
        "Untitled - Notepad",
        "notepad.exe",
        1,
        Rect::from_xywh(0, 0, 600, 400),
    );
    let start = kit.window(
        "Start",
        "shellexperiencehost.exe",
        9,
        Rect::from_xywh(0, 300, 400, 420),
    );
    kit.fake.set_tree(
        start,
        Element::new("s", Role::Window, "Start").with_child(
            Element::new("s1", Role::Button, "Brave Browser").at(Rect::new(10, 320, 100, 340)),
        ),
    );
    kit.fake.set_foreground(Some(start));
    let (note, _) = kit
        .ctx(json!({"only_apps": ["notepad.exe"]}))
        .find_text("brave")
        .unwrap();
    assert!(!note.contains("Brave Browser"), "{note}");
    assert!(
        note.contains("1 text items from windows of apps outside only_apps left out"),
        "{note}"
    );
    // naming the shell app in the allowlist brings it back
    let (note, _) = kit
        .ctx(json!({"only_apps": ["notepad.exe", "shellexperiencehost.exe"]}))
        .find_text("brave")
        .unwrap();
    assert!(note.contains("Brave Browser"), "{note}");
}

#[test]
fn find_text_document_hits_of_another_app_stay_out() {
    let kit = kit();
    let mail = mail_in_front(&kit);
    kit.fake
        .set_document(mail, "Dear team, the layoffs start Monday");
    let (note, _) = kit
        .ctx(json!({"only_apps": ["notepad.exe"]}))
        .find_text("layoffs")
        .unwrap();
    assert!(!note.contains("Dear team"), "{note}");
}

#[test]
fn zoom_text_under_only_apps_leaves_out_another_apps_window_and_counts_it() {
    let kit = kit();
    mail_in_front(&kit);
    let ctx = kit.ctx(json!({"only_apps": ["notepad.exe"]}));
    let out = ctx.zoom_text([0, 0, 1279, 719]).unwrap();
    assert!(!out.contains("Quarterly") && !out.contains("Dana"), "{out}");
    assert!(
        out.contains("2 text items from windows of apps outside only_apps left out"),
        "{out}"
    );
    let open = kit.ctx(json!({})).zoom_text([0, 0, 1279, 719]).unwrap();
    assert!(open.contains("Quarterly layoffs plan"), "{open}");
}

#[test]
fn read_field_under_only_apps_does_not_read_another_apps_field() {
    let kit = kit();
    let mail = mail_in_front(&kit);
    kit.fake.set_tree(
        mail,
        Element::new("m", Role::Window, "Mail").with_child(
            Element::new("to", Role::Edit, "Recipient")
                .at(Rect::new(100, 100, 400, 120))
                .valued("secret@owner.example"),
        ),
    );
    assert_eq!(
        kit.ctx(json!({})).read_field_uia("Recipient").as_deref(),
        Some("secret@owner.example")
    );
    assert_eq!(
        kit.ctx(json!({"only_apps": ["notepad.exe"]}))
            .read_field_uia("Recipient"),
        None
    );
    let (out, _) = kit
        .step_only(
            &["notepad.exe"],
            json!({"action": "read_field", "text": "Recipient"}),
        )
        .unwrap();
    assert!(!out.contains("secret@owner.example"), "{out}");
}

/// A browser as Windows UI Automation shows it: tab strip, toolbar and bookmarks, then the page.
fn browser_with_bookmarks(kit: &Kit) -> WindowRef {
    let w = kit.window(
        "Quiz - Brave",
        "brave.exe",
        5,
        Rect::from_xywh(0, 0, 800, 600),
    );
    let at = |y: i32| Rect::new(10, y, 200, y + 20);
    let tree = Element::new("root", Role::Window, "Quiz - Brave")
        .with_child(Element::new("tab1", Role::TabItem, "Bank statement - Chase").at(at(5)))
        .with_child(Element::new("tab2", Role::TabItem, "Quiz - Brave").at(at(30)))
        .with_child(Element::new("bm1", Role::Button, "Tax returns 2025").at(at(55)))
        .with_child(Element::new("bm2", Role::Button, "Medical portal").at(at(80)))
        .with_child(
            Element::new("page", Role::Document, "Quiz")
                .at(Rect::new(0, 100, 800, 600))
                .with_child(Element::new("a", Role::RadioButton, "Paris").at(at(120))),
        );
    kit.fake.set_tree(w, tree);
    kit.fake.set_foreground(Some(w));
    w
}

#[test]
fn a_browser_read_leaves_out_tab_titles_and_bookmark_names_unless_chrome_is_true() {
    let kit = kit();
    browser_with_bookmarks(&kit);
    let (out, _) = kit.step(json!({"action": "read"})).unwrap();
    for secret in ["Bank statement", "Tax returns", "Medical portal"] {
        assert!(!out.contains(secret), "{secret} leaked: {out}");
    }
    assert!(out.contains("Paris"), "{out}");
    assert!(
        out.contains("4 tab strip and toolbar items left out"),
        "{out}"
    );
    let (all, _) = kit.step(json!({"action": "read", "chrome": true})).unwrap();
    assert!(
        all.contains("Tax returns 2025") && all.contains("Bank statement"),
        "{all}"
    );
}

fn at(img: &Image, x: i32, y: i32) -> [u8; 4] {
    let o = (y as usize * img.width() as usize + x as usize) * 4;
    img.rgba()[o..o + 4].try_into().unwrap()
}

#[test]
fn a_masked_picture_paints_out_the_taskbar_unless_explorer_is_allowed() {
    let kit = kit();
    kit.fake
        .set_screen(Image::solid(1280, 720, [200, 200, 200, 255]).with_origin(Point::new(0, 0)));
    kit.window(
        "Untitled - Notepad",
        "notepad.exe",
        1,
        Rect::from_xywh(0, 0, 600, 400),
    );
    // the taskbar has no title, so a listing of titled windows never shows it
    let bar = kit.fake.add_window(WindowInfo {
        kind: WindowKind::Taskbar,
        class: "Shell_TrayWnd".into(),
        ..WindowInfo::basic("", "explorer.exe", 4, Rect::from_xywh(0, 680, 1280, 40))
    });
    let _ = bar;
    let area = Rect::from_xywh(0, 0, 1280, 720);
    let masked = kit
        .ctx(json!({"only_apps": ["notepad.exe"]}))
        .grab(area)
        .unwrap();
    assert_eq!(
        at(&masked, 640, 700),
        [48, 48, 48, 255],
        "taskbar painted over"
    );
    assert_eq!(
        at(&masked, 300, 200),
        [200, 200, 200, 255],
        "allowed app stays"
    );
    let allowed = kit
        .ctx(json!({"only_apps": ["notepad.exe", "explorer.exe"]}))
        .grab(area)
        .unwrap();
    assert_eq!(
        at(&allowed, 640, 700),
        [200, 200, 200, 255],
        "named, so shown"
    );
    let open = kit.ctx(json!({})).grab(area).unwrap();
    assert_eq!(
        at(&open, 640, 700),
        [200, 200, 200, 255],
        "no allowlist, nothing hidden"
    );
}
