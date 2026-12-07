//! 2026-12-07 (trace rank 11): a click or zoom coordinate is read in the frame of the LAST picture
//! sent, whatever `shot_long` the call itself carries, and an acting call answers in the size of the
//! last explicit screenshot unless it sets `shot_long` itself. Fake desktop: 320x180, so a
//! `shot_long` of 160 is a 160x90 picture at 0.5x and 256 is 256x144.

use serde_json::json;

use super::testkit::{Kit, png_size};
use crate::backend::fake::InputEvent;
use crate::backend::{Point, Rect};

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

fn shoot(kit: &Kit, long: i64) {
    kit.run(json!({"action": "screenshot", "shot_long": long}))
        .unwrap();
}

#[test]
fn shot_long_sent_with_a_click_does_not_change_how_the_click_is_read() {
    let kit = Kit::new();
    shoot(&kit, 160);
    kit.fake.clear_events();
    // read in the 160x90 picture: (80, 45) is the screen centre (160, 90); read in the 256 frame it
    // would be (100, 56)
    let out = kit
        .run(json!({"action": "left_click", "coordinate": [80, 45], "shot_long": 256}))
        .unwrap();
    assert_eq!(clicks(&kit), [Point::new(160, 90)]);
    // shot_long only changes the picture that comes back
    assert_eq!(png_size(&out.images[0]), (256, 144));
}

#[test]
fn the_picture_sent_last_sets_the_next_frame() {
    let kit = Kit::new();
    shoot(&kit, 160);
    // this click's own picture is 256 wide, so the next click is read in that frame
    kit.run(json!({"action": "left_click", "coordinate": [1, 1], "shot_long": 256}))
        .unwrap();
    kit.fake.clear_events();
    kit.run(json!({"action": "left_click", "coordinate": [128, 72]}))
        .unwrap();
    assert_eq!(clicks(&kit), [Point::new(160, 90)]);
}

#[test]
fn a_click_outside_the_last_picture_is_refused_with_its_size() {
    let kit = Kit::new();
    shoot(&kit, 160);
    kit.fake.clear_events();
    // 200 fits the 256 frame of this call but not the last picture (160x90)
    let err = kit
        .ctx(json!({"shot_long": 256}))
        .run(&Kit::args(
            json!({"action": "left_click", "coordinate": [200, 50]}),
        ))
        .unwrap_err();
    assert_eq!(
        err.message(),
        "point (200, 50) is outside the last picture (160x90)"
    );
    assert!(clicks(&kit).is_empty());
}

#[test]
fn an_acting_call_answers_in_the_size_of_the_last_explicit_screenshot() {
    let kit = Kit::new();
    shoot(&kit, 160);
    let out = kit
        .run(json!({"action": "left_click", "coordinate": [10, 10]}))
        .unwrap();
    assert_eq!(png_size(&out.images[0]), (160, 90));
    assert!(
        out.text
            .contains("picture 160x90; give click and zoom coordinates in this picture's pixels"),
        "{}",
        out.text
    );
    // its own shot_long wins for the picture
    let out = kit
        .run(json!({"action": "left_click", "coordinate": [10, 10], "shot_long": 256}))
        .unwrap();
    assert_eq!(png_size(&out.images[0]), (256, 144));
}

#[test]
fn without_any_screenshot_the_call_keeps_its_own_size() {
    let kit = Kit::new();
    let out = kit
        .run(json!({"action": "left_click", "coordinate": [10, 10], "shot_long": 160}))
        .unwrap();
    assert_eq!(png_size(&out.images[0]), (160, 90));
}

#[test]
fn a_zoom_box_is_read_in_the_last_picture_and_the_reply_names_its_size() {
    let kit = Kit::new();
    shoot(&kit, 160);
    let (note, img) = kit
        .ctx(json!({"shot_long": 256}))
        .run(&Kit::args(
            json!({"action": "zoom", "region": [0, 0, 80, 45]}),
        ))
        .unwrap();
    assert!(
        note.starts_with(
            "zoomed view, for looking only; coordinates stay in the last full picture (160x90)"
        ),
        "{note}"
    );
    assert!(img.is_some());
    // 80x45 of the 160x90 picture is the top-left quarter of the screen
    assert!(
        kit.fake
            .captured_rects()
            .contains(&Rect::new(0, 0, 160, 90))
    );
}

#[test]
fn a_zoom_does_not_change_the_frame_clicks_are_read_in() {
    let kit = Kit::new();
    shoot(&kit, 160);
    kit.ctx(json!({"shot_long": 256}))
        .run(&Kit::args(
            json!({"action": "zoom", "region": [0, 0, 80, 45]}),
        ))
        .unwrap();
    kit.fake.clear_events();
    kit.run(json!({"action": "left_click", "coordinate": [80, 45]}))
        .unwrap();
    assert_eq!(clicks(&kit), [Point::new(160, 90)]);
}

#[test]
fn no_reply_note_names_screen_points() {
    let kit = Kit::new();
    shoot(&kit, 160);
    let out = kit
        .run(json!({"action": "left_click", "coordinate": [10, 10]}))
        .unwrap();
    assert!(!out.text.contains("points"), "{}", out.text);
    let (note, _) = kit.step(json!({"action": "screenshot"})).unwrap();
    assert!(!note.contains("points"), "{note}");
}
