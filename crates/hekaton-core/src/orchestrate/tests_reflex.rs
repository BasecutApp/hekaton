//! Reflex mode on the in-memory desktop: when a loop fires and when it must not, its caps, what its
//! one reply says, and that every safety check of a single step holds on every pass.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::testkit::{Kit, textured};
use crate::backend::fake::{FakeBackend, InputEvent};
use crate::backend::{
    Affordance, Element, Image, OcrLine, OcrResult, OcrWord, Point, Rect, Role, WindowRef,
};
use crate::clock::{Clock, FakeClock};

// ------------------------------------------------------------------------------- the desktop

type Act = Box<dyn FnOnce(&FakeBackend) + Send>;
type Event = (Duration, Act);

/// The kit's clock with things that happen on the screen at a set time, while the code waits.
struct Script {
    clock: Arc<FakeClock>,
    fake: Arc<FakeBackend>,
    todo: Mutex<Vec<Event>>,
}

impl Clock for Script {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
        let now = self.clock.now();
        let due: Vec<Event> = {
            let mut todo = self.todo.lock().unwrap();
            let (due, later) = todo.drain(..).partition(|(at, _)| *at <= now);
            *todo = later;
            due
        };
        for (_, act) in due {
            act(&self.fake);
        }
    }
}

/// Let `act` happen `ms` from now.
fn at(kit: &mut Kit, events: Vec<(u64, Act)>) {
    let now = kit.clock.now();
    kit.computer.clock = Arc::new(Script {
        clock: kit.clock.clone(),
        fake: kit.fake.clone(),
        todo: Mutex::new(
            events
                .into_iter()
                .map(|(ms, act)| (now + Duration::from_millis(ms), act))
                .collect(),
        ),
    });
}

fn text(id: &str, t: &str, x: i32, y: i32) -> Element {
    let w = 8 * t.chars().count() as i32;
    Element::new(id, Role::Text, t).at(Rect::new(x, y, x + w, y + 16))
}

fn button(id: &str, t: &str, y: i32) -> Element {
    let mut b = Element::new(id, Role::Button, t).at(Rect::new(40, y, 140, y + 20));
    b.affordances.push(Affordance::Invoke);
    b
}

/// The page with `extra` on it, and the same words as its document text.
fn page(f: &FakeBackend, w: WindowRef, extra: &[Element]) {
    let mut root =
        Element::new("root", Role::Window, "Board").with_child(text("head", "Signals", 20, 20));
    let mut doc = String::from("Signals");
    for e in extra {
        doc.push('\n');
        doc.push_str(&e.name);
        root = root.with_child(e.clone());
    }
    f.set_tree(w, root);
    f.set_document(w, &doc);
}

fn board() -> (Kit, WindowRef) {
    let kit = Kit::new();
    let w = kit.front("Board", "board.exe", 11);
    page(&kit.fake, w, &[]);
    (kit, w)
}

/// `total` cues, each `gap` page reads after the one before was clicked, then "All done".
fn cues(kit: &Kit, w: WindowRef, total: u32, gap: u32, name: fn(u32) -> String) {
    let shown = AtomicU32::new(1);
    kit.fake
        .set_tree_hook(gap, move |f| page(f, w, &[button("cue", &name(1), 60)]));
    kit.fake.set_click_hook(move |f, _| {
        let n = shown.fetch_add(1, Ordering::SeqCst) + 1;
        page(f, w, &[]);
        f.set_tree_hook(gap, move |f| {
            if n > total {
                page(f, w, &[text("end", "All done", 20, 60)]);
            } else {
                page(f, w, &[button("cue", &name(n), 60)]);
            }
        });
    });
}

fn cue(n: u32) -> String {
    format!("Cue {n}")
}

fn clicks(kit: &Kit) -> Vec<Point> {
    kit.fake
        .events()
        .iter()
        .filter_map(|e| match e {
            InputEvent::Click { at, .. } => Some(*at),
            _ => None,
        })
        .collect()
}

fn keys(kit: &Kit) -> Vec<String> {
    kit.fake
        .events()
        .iter()
        .filter_map(|e| match e {
            InputEvent::KeyDown(k) => Some(format!("{k:?}")),
            _ => None,
        })
        .collect()
}

fn click_cue() -> Value {
    json!({"action": "loop", "when": {"text": "Cue"},
           "steps": [{"action": "click_text", "text": "Cue"}],
           "until": {"text": "All done"}})
}

/// Click one fixed point on every pass.
fn click_point(extra: Value) -> Value {
    let mut v =
        json!({"action": "loop", "steps": [{"action": "left_click", "coordinate": [60, 70]}]});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

fn with(mut v: Value, key: &str, value: Value) -> Value {
    v[key] = value;
    v
}

fn batch(step: Value) -> Value {
    json!({"actions": [step], "shot": false})
}

// ------------------------------------------------------------------------------- firing

#[test]
fn a_loop_fires_once_for_each_cue_and_ends_on_until_with_one_reply() {
    let (kit, w) = board();
    cues(&kit, w, 5, 6, cue);
    let r = kit.run(batch(click_cue())).unwrap();
    assert_eq!(r.failure, None, "{}", r.text);
    assert_eq!(clicks(&kit).len(), 5, "{}", r.text);
    for want in [
        "loop: fired 5 times, reaction at most ms",
        "(middle ",
        "stopped: until met (text 'All done')",
        "last pass: clicked 'Cue 5'",
    ] {
        assert!(r.text.contains(want), "{want}: {}", r.text);
    }
    assert_eq!(r.completed_steps, 1);
    assert_eq!(r.text.matches("loop:").count(), 1);
}

#[test]
fn a_cue_that_stays_fires_once_and_the_reply_says_why() {
    let (kit, w) = board();
    page(&kit.fake, w, &[button("cue", "Cue 1", 60)]);
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    for want in [
        "stopped: nothing left to fire",
        "fires again only once it has been false",
        "leave out when",
    ] {
        assert!(r.text.contains(want), "{want}: {}", r.text);
    }
}

#[test]
fn a_cue_that_never_goes_away_does_not_cost_the_whole_timeout() {
    let (kit, w) = board();
    page(&kit.fake, w, &[button("cue", "Cue 1", 60)]);
    let t = kit.clock.now();
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(60))))
        .unwrap();
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!((3.0..6.0).contains(&took), "{took}: {}", r.text);
    assert_eq!(r.failure, None, "{}", r.text);
}

#[test]
fn a_cue_that_stays_a_while_after_the_click_still_fires_when_it_comes_back() {
    let (kit, w) = board();
    page(&kit.fake, w, &[button("cue", "Cue 1", 60)]);
    // the click does not remove the cue: it stays for 50 more looks, goes, and comes back
    kit.fake.set_click_hook(move |f, _| {
        f.set_tree_hook(50, move |f| {
            page(f, w, &[]);
            f.set_tree_hook(5, move |f| page(f, w, &[button("cue", "Cue 1", 60)]));
        });
    });
    let rule = with(click_cue(), "repeat", json!(3));
    let r = kit.run(batch(rule)).unwrap();
    assert_eq!(clicks(&kit).len(), 3, "{}", r.text);
    assert!(r.text.contains("3 times reached"), "{}", r.text);
}

#[test]
fn a_page_between_two_loads_is_not_the_text_going_away() {
    let mut kit = Kit::new();
    let w = kit.front("Board - Brave", "brave.exe", 11);
    // a browser: the page is what sits in the document, the tab with the same word is not part of it
    let web = move |f: &FakeBackend, inner: Vec<Element>| {
        let mut doc = Element::new("doc", Role::Document, "").at(Rect::new(10, 30, 300, 170));
        let mut words = String::new();
        for e in inner {
            words.push_str(&e.name);
            doc = doc.with_child(e);
        }
        f.set_tree(
            w,
            Element::new("root", Role::Window, "Board - Brave")
                .with_child(button("tab", "Cue tab", 12))
                .with_child(doc),
        );
        f.set_document(w, &words);
    };
    web(&kit.fake, vec![button("cue", "Cue 1", 60)]);
    at(
        &mut kit,
        vec![
            (1500, Box::new(move |f| web(f, vec![]))),
            (
                1900,
                Box::new(move |f| web(f, vec![button("cue", "Cue 1", 60)])),
            ),
        ],
    );
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
}

#[test]
fn without_when_the_passes_follow_each_other_until_the_count() {
    let (kit, _) = board();
    let mut rule = click_point(json!({"repeat": 3}));
    rule["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action": "key", "text": "down"}));
    let r = kit.run(batch(rule)).unwrap();
    assert_eq!((clicks(&kit).len(), keys(&kit).len()), (3, 3), "{}", r.text);
    assert!(
        r.text.contains("fired 3 times, first step done after ms"),
        "{}",
        r.text
    );
    assert!(r.text.contains("stopped: 3 times reached"), "{}", r.text);
}

#[test]
fn the_wait_until_the_screen_is_calm_runs_after_every_click_of_every_pass() {
    let (kit, _) = board();
    let clock = kit.clock.clone();
    let times = Arc::new(Mutex::new(Vec::new()));
    let seen = times.clone();
    kit.fake
        .set_click_hook(move |_, _| seen.lock().unwrap().push(clock.now()));
    let mut rule = click_point(json!({"repeat": 4}));
    rule["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action": "left_click", "coordinate": [80, 90]}));
    kit.run(batch(rule)).unwrap();
    let times = times.lock().unwrap();
    assert_eq!(times.len(), 8);
    for (i, pair) in times.windows(2).enumerate() {
        let gap = pair[1] - pair[0];
        assert!(gap >= Duration::from_millis(60), "click {}: {gap:?}", i + 2);
    }
}

// ------------------------------------------------------------------------------- conditions

#[test]
fn gone_text_fires_when_the_text_goes_away() {
    let (mut kit, w) = board();
    page(&kit.fake, w, &[text("busy", "Working", 20, 60)]);
    at(&mut kit, vec![(900, Box::new(move |f| page(f, w, &[])))]);
    let t = kit.clock.now();
    let r = kit
        .run(batch(click_point(
            json!({"when": {"gone_text": "Working"}, "repeat": 1}),
        )))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    assert!(kit.clock.now() - t >= Duration::from_millis(900));
    assert!(r.text.contains("fired 1 time,"), "{}", r.text);
}

#[test]
fn a_number_fires_each_time_it_crosses_the_value() {
    let (mut kit, w) = board();
    // the label and its number are two elements on one row
    let show = move |f: &FakeBackend, v: &str| {
        page(f, w, &[text("l", "Price:", 20, 60), text("v", v, 90, 60)]);
    };
    show(&kit.fake, "$1,048.00");
    let steps = [
        (500, "$1,049.90"),
        (1000, "$1,051.25"),
        (1800, "$1,060.00"),
        (2600, "$1,049.00"),
        (3400, "$1,050.01"),
    ];
    at(
        &mut kit,
        steps
            .into_iter()
            .map(|(ms, v)| {
                let act: Act = Box::new(move |f| show(f, v));
                (ms, act)
            })
            .collect(),
    );
    let r = kit
        .run(batch(click_point(
            json!({"when": {"number": "Price", "above": 1050}, "timeout": 6}),
        )))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 2, "{}", r.text);
    assert!(r.text.contains("last 'Price' = 1050.01"), "{}", r.text);
}

#[test]
fn a_label_without_a_number_is_an_error_and_not_a_quiet_wait() {
    let (kit, _) = board();
    let r = kit
        .run(batch(click_point(
            json!({"when": {"number": "Price", "below": 5}}),
        )))
        .unwrap();
    assert!(r.text.contains("no number next to 'Price'"), "{}", r.text);
    assert!(r.failure.is_some());
    assert!(kit.clock.now() < Duration::from_secs(5));
    assert!(clicks(&kit).is_empty());
}

/// The kit's screen with a 10 x 10 black mark at `x`.
fn marked(x: usize) -> Image {
    let mut px = textured(320, 180).rgba().to_vec();
    for y in 100..110 {
        for dx in 0..10 {
            let i = (y * 320 + x + dx) * 4;
            px[i..i + 3].copy_from_slice(if (dx + y) % 2 == 0 {
                &[0, 0, 0]
            } else {
                &[255, 255, 255]
            });
        }
    }
    Image::new(320, 180, px).unwrap()
}

#[test]
fn a_region_fires_when_its_pixels_change_and_then_compares_with_the_screen_after_the_pass() {
    let (mut kit, _) = board();
    // outside the region, then inside it; the click itself draws something new there too
    at(
        &mut kit,
        vec![
            (500, Box::new(|f| f.set_screen(marked(10)))),
            (1500, Box::new(|f| f.set_screen(marked(100)))),
        ],
    );
    kit.fake
        .set_click_hook(move |f, _| f.set_screen(marked(140)));
    let r = kit
        .run(batch(click_point(
            json!({"when": {"changed": [90, 90, 160, 120]}, "timeout": 5}),
        )))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    assert!(r.text.contains("fired 1 time,"), "{}", r.text);
    assert!(
        kit.fake.ocr_calls() == 0,
        "a region needs no text: {}",
        r.text
    );
}

#[test]
fn a_region_that_turns_from_red_to_green_has_changed() {
    let filled = |c: [u8; 3]| {
        let px = [c[0], c[1], c[2], 255].repeat(320 * 180);
        Image::new(320, 180, px).unwrap()
    };
    // the same brightness: 78 of 255 in grey, both
    let (red, green) = (filled([207, 23, 23]), filled([23, 115, 29]));
    let grey = |i: &Image| crate::imaging::thumbnail(i).unwrap().pixels()[0];
    assert!(grey(&red).abs_diff(grey(&green)) < 5);
    let (mut kit, _) = board();
    kit.fake.set_screen(red);
    at(
        &mut kit,
        vec![(500, Box::new(move |f| f.set_screen(green)))],
    );
    let r = kit
        .run(batch(click_point(
            json!({"when": {"changed": [90, 90, 160, 120]}, "timeout": 3}),
        )))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
}

#[test]
fn until_a_region_changes_compares_with_the_start_of_the_loop() {
    let (kit, _) = board();
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |f, _| {
        if n.fetch_add(1, Ordering::SeqCst) == 2 {
            f.set_screen(marked(100));
        }
    });
    let r = kit
        .run(batch(click_point(
            json!({"until": {"changed": [90, 90, 160, 120]}}),
        )))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 3, "{}", r.text);
    assert!(r.text.contains("until met (region changed)"), "{}", r.text);
}

fn ocr(word: &str) -> OcrResult {
    let rect = Rect::new(60, 60, 90, 80);
    OcrResult {
        lines: vec![OcrLine {
            text: word.into(),
            rect,
            words: vec![OcrWord {
                text: word.into(),
                rect,
                confidence: 1.0,
            }],
            confidence: 1.0,
        }],
        engine: "fake".into(),
    }
}

#[test]
fn drawn_text_is_found_in_the_picture() {
    let (kit, w) = board();
    // a game: a window that names nothing
    kit.fake
        .set_tree(w, Element::new("root", Role::Window, "Board"));
    kit.fake.set_document(w, "");
    kit.fake.set_ocr(ocr("Cue"));
    kit.fake.set_click_hook(|f, _| f.set_ocr(ocr("nothing")));
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(3))))
        .unwrap();
    assert_eq!(clicks(&kit), vec![Point::new(75, 70)], "{}", r.text);
}

#[test]
fn text_drawn_by_another_app_decides_nothing() {
    // the picture is the whole display: a chat beside the page, or on top of a part of it, shows
    // the word and the page does not
    for chat in [
        Rect::from_xywh(200, 10, 110, 160),
        Rect::from_xywh(120, 50, 60, 60),
    ] {
        let kit = Kit::new();
        let over = kit.window("Chat", "chat.exe", 22, chat);
        let w = kit.window("Board", "board.exe", 11, Rect::from_xywh(10, 10, 180, 160));
        page(&kit.fake, w, &[]);
        kit.fake.set_foreground(Some(w));
        let word = Rect::new(chat.left + 10, 60, chat.left + 40, 80);
        let mut seen = ocr("Cue");
        seen.lines[0].rect = word;
        seen.lines[0].words[0].rect = word;
        kit.fake.set_ocr(seen);
        kit.fake.set_window_at_point(Some(over));
        let r = kit
            .run(batch(with(click_cue(), "timeout", json!(4))))
            .unwrap();
        assert!(r.text.contains("fired 0 times"), "{}", r.text);
        // and it does not keep "gone" from being true either
        let r = kit.run(batch(choose(json!({"gone_text": "Cue"})))).unwrap();
        assert!(r.text.contains("holds, ran steps"), "{}", r.text);
    }
}

#[test]
fn the_title_of_a_page_is_not_text_on_the_page() {
    let kit = Kit::new();
    let w = kit.front("Cue list - Brave", "brave.exe", 11);
    let doc = Element::new("doc", Role::Document, "Cue list")
        .at(Rect::new(10, 30, 300, 170))
        .with_child(text("t", "Nothing yet", 20, 60));
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Cue list - Brave").with_child(doc),
    );
    kit.fake.set_document(w, "Nothing yet");
    // the tab is drawn above the page
    let tab = Rect::new(20, 12, 60, 26);
    let mut seen = ocr("Cue");
    seen.lines[0].rect = tab;
    seen.lines[0].words[0].rect = tab;
    kit.fake.set_ocr(seen);
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert!(r.text.contains("fired 0 times"), "{}", r.text);
}

#[test]
fn one_look_without_the_text_is_not_enough_to_call_it_gone() {
    // the page redraws the part with the button, and one read falls into that moment
    let (kit, w) = board();
    page(&kit.fake, w, &[button("cue", "Cue 1", 60)]);
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |f, _| {
        if n.fetch_add(1, Ordering::SeqCst) == 0 {
            f.set_tree_hook(12, move |f| page(f, w, &[]));
            f.set_tree_hook(13, move |f| page(f, w, &[button("cue", "Cue 1", 60)]));
        }
    });
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    let r = kit
        .run(batch(click_point(
            json!({"when": {"gone_text": "Cue"}, "timeout": 2}),
        )))
        .unwrap();
    assert!(r.text.contains("fired 0 times"), "{}", r.text);
}

#[test]
fn a_number_nobody_can_see_is_not_read() {
    let (kit, w) = board();
    let mut old = text("old", "Price: 5", 20, 40);
    old.offscreen = true;
    page(&kit.fake, w, &[old, text("now", "Price: 99", 20, 60)]);
    let r = kit
        .run(batch(choose(json!({"number": "Price", "above": 50}))))
        .unwrap();
    assert!(r.text.contains("holds, ran steps"), "{}", r.text);
}

#[test]
fn the_picture_is_read_rarely_while_the_page_names_its_text() {
    let (kit, _) = board();
    kit.run(batch(with(click_cue(), "timeout", json!(30))))
        .unwrap();
    // 30 s of looks at two texts the page does not have: reading the picture costs a look 200 ms.
    // One read every 2 s at most, shared by both texts (a 1 s banner must not slip past).
    assert!(kit.fake.ocr_calls() <= 16, "{}", kit.fake.ocr_calls());
}

#[test]
fn a_number_also_works_in_when_and_expect_of_a_plain_step() {
    let (kit, w) = board();
    page(&kit.fake, w, &[text("l", "Left in stock: 12", 20, 60)]);
    let step = |key: &str, rule: Value| {
        batch(with(
            json!({"action": "left_click", "coordinate": [60, 70]}),
            key,
            rule,
        ))
    };
    let low = json!({"number": "Left in stock", "below": 10});
    let r = kit.run(step("when", low.clone())).unwrap();
    assert!(
        r.text.contains("'Left in stock' is 12, wanted below 10"),
        "{}",
        r.text
    );
    assert!(clicks(&kit).is_empty());
    kit.run(step(
        "when",
        json!({"number": "Left in stock", "above": 10}),
    ))
    .unwrap();
    assert_eq!(clicks(&kit).len(), 1);
    let r = kit.run(step("expect", low)).unwrap();
    assert!(r.text.contains("expect: FAIL"), "{}", r.text);
    let r = kit
        .run(step("when", json!({"changed": [0, 0, 9, 9]})))
        .unwrap();
    assert!(
        r.text
            .contains("changed works only as when or until of a loop"),
        "{}",
        r.text
    );
}

// ------------------------------------------------------------------------------- caps

#[test]
fn the_count_cap_holds() {
    let (kit, w) = board();
    cues(&kit, w, 50, 4, cue);
    let r = kit
        .run(batch(with(click_cue(), "repeat", json!(3))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 3, "{}", r.text);
    assert!(r.text.contains("stopped: 3 times reached"), "{}", r.text);
    // and without a repeat there still is one
    let (kit, w) = board();
    cues(&kit, w, 90, 4, cue);
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(100))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 20, "{}", r.text);
}

#[test]
fn the_time_cap_holds_while_it_watches_and_inside_a_pass() {
    let (kit, _) = board();
    let t = kit.clock.now();
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(5))))
        .unwrap();
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!((5.0..6.5).contains(&took), "{took}");
    assert!(
        r.text
            .contains("loop: fired 0 times, stopped: time cap, 5 s"),
        "{}",
        r.text
    );
    assert_eq!(r.failure, None);
    assert!(kit.fake.events().is_empty());
    // a step that would run past the end is cut off, and the ones after it do not run
    let t = kit.clock.now();
    let mut rule = click_point(json!({"repeat": 5, "timeout": 5}));
    rule["steps"].as_array_mut().unwrap().insert(
        0,
        json!({"action": "wait_for_text", "text": "Never", "timeout": 60}),
    );
    let r = kit.run(batch(rule)).unwrap();
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!(took < 9.0, "{took}");
    assert!(r.text.contains("time cap, 5 s"), "{}", r.text);
    assert_eq!(r.failure, None, "{}", r.text);
    assert!(clicks(&kit).is_empty());
}

#[test]
fn a_loop_gets_the_time_it_asks_for_and_never_more_than_the_call() {
    let (kit, _) = board();
    let long = || batch(with(click_cue(), "timeout", json!(100)));
    let t = kit.clock.now();
    let r = kit.run(long()).unwrap();
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!((100.0..104.0).contains(&took), "{took} {}", r.text);
    // a smaller budget for the whole call wins, with room left for the reply
    let t = kit.clock.now();
    let r = kit.run(with(long(), "budget_ms", json!(20_000))).unwrap();
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!(took < 20.0, "{took}");
    assert!(r.text.contains("all the call had left"), "{}", r.text);
    assert_eq!(r.failure, None, "{}", r.text);
}

#[test]
fn a_badly_formed_rule_is_refused_before_anything_is_sent() {
    let click = json!([{"action": "left_click", "coordinate": [60, 70]}]);
    let l = |extra: Value| click_point(extra);
    let inner = |step: Value| click_point(json!({"repeat": 2, "steps": [step]}));
    let cases = vec![
        (l(json!({"repeat": 101})), "loop repeat must be 1 to 100"),
        (l(json!({"repeat": 0})), "loop repeat must be 1 to 100"),
        (
            l(json!({"repeat": 2, "timeout": 111})),
            "at most 110 seconds",
        ),
        (l(json!({"repeat": 2, "timeout": 0})), "over 0"),
        (l(json!({})), "loop needs when, until or repeat"),
        (
            l(json!({"when": {"txt": "a"}})),
            "loop when: when must be an object",
        ),
        (l(json!({"when": {}})), "loop when: when must be an object"),
        (
            l(json!({"when": {"number": "Price"}})),
            "number needs above or below",
        ),
        (
            l(json!({"when": {"above": 3}})),
            "above and below need number",
        ),
        (
            l(json!({"when": {"number": "Price", "above": "x"}})),
            "above must be a number",
        ),
        (
            l(json!({"when": {"changed": [1, 2]}})),
            "changed must be [x0, y0, x1, y1]",
        ),
        (l(json!({"repeat": 2, "else": click})), "loop has no else"),
        (l(json!({"repeat": 2, "while": 1})), "loop has no 'while'"),
        (
            l(json!({"repeat": 2, "only_apps": ["a.exe"]})),
            "only_apps belongs to the whole call",
        ),
        (
            l(json!({"repeat": 2, "steps": []})),
            "loop steps must be a list of steps",
        ),
        (
            inner(json!({"action": "screenshot"})),
            "'screenshot' cannot run inside",
        ),
        (
            inner(json!({"action": "recipe", "name": "x"})),
            "'recipe' cannot run inside",
        ),
        (
            inner(json!({"action": "left_mouse_down"})),
            "cannot run inside",
        ),
        (
            inner(json!({"action": "loop", "repeat": 2, "steps": click})),
            "a loop cannot sit inside another loop",
        ),
        (
            inner(json!({"action": "wait", "allow_destructive": true})),
            "allow_destructive belongs to the whole call",
        ),
        (json!({"action": "if", "steps": click}), "if needs when"),
        (
            json!({"action": "if", "when": {"text": "a"}, "steps": click, "repeat": 3}),
            "if runs once and has no repeat",
        ),
        (
            json!({"action": "if", "when": {"changed": [1, 2, 3, 4]}, "steps": click}),
            "changed works only",
        ),
        (
            json!({"action": "if", "when": {"text": "a"},
                   "steps": [{"action": "if", "when": {"text": "b"}, "steps": click}]}),
            "an if cannot hold another if",
        ),
    ];
    for (rule, want) in cases {
        let (kit, _) = board();
        let first = json!({"action": "left_click", "coordinate": [60, 70]});
        let e = kit
            .run(json!({"actions": [first, rule], "shot": false}))
            .expect_err(want);
        assert!(e.message().contains(want), "{rule}: {}", e.message());
        assert!(e.message().starts_with("step 2: "), "{}", e.message());
        assert!(kit.fake.events().is_empty(), "{rule}");
    }
}

// ------------------------------------------------------------------------------- safety

#[test]
fn the_stop_key_ends_a_loop_that_only_watches() {
    let (mut kit, _) = board();
    let pause = kit.computer.pause.clone();
    at(&mut kit, vec![(700, Box::new(move |_| pause.set(true)))]);
    let t = kit.clock.now();
    let r = kit.run(batch(click_cue())).unwrap();
    assert!(r.text.contains("paused by user hotkey"), "{}", r.text);
    assert!(kit.clock.now() - t < Duration::from_millis(800));
    assert!(kit.fake.events().is_empty());
}

#[test]
fn the_stop_key_ends_a_pass_at_once_even_if_work_was_resumed() {
    let (kit, _) = board();
    let pause = kit.computer.pause.clone();
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |_, _| {
        if n.fetch_add(1, Ordering::SeqCst) == 2 {
            pause.set(true);
            pause.set(false);
        }
    });
    let mut rule = click_point(json!({"repeat": 50}));
    rule["steps"][0]["on_fail"] = json!("skip"); // not a way around the stop
    rule["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action": "key", "text": "down"}));
    let r = kit.run(batch(rule)).unwrap();
    assert_eq!((clicks(&kit).len(), keys(&kit).len()), (3, 2), "{}", r.text);
    assert!(r.text.contains("paused by user hotkey"), "{}", r.text);
    assert!(r.text.contains("fired 3 times"), "{}", r.text);
}

#[test]
fn the_sign_and_its_stop_key_stay_on_while_a_loop_only_watches() {
    let (kit, _) = board();
    kit.run(batch(with(click_cue(), "timeout", json!(5))))
        .unwrap();
    // the sign hides itself, and stops listening, 1.5 s after the last call
    assert!(
        kit.fake.driving_calls() > 50,
        "{}",
        kit.fake.driving_calls()
    );
}

#[test]
fn only_apps_holds_on_every_pass() {
    let (kit, w) = board();
    let other = kit.window("Mail", "mail.exe", 22, Rect::from_xywh(10, 10, 300, 160));
    kit.fake.set_foreground(Some(w));
    kit.fake.set_window_at_point(Some(w));
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |f, _| {
        if n.fetch_add(1, Ordering::SeqCst) == 1 {
            // another app covers the page after the second click
            f.set_foreground(Some(other));
            f.set_window_at_point(Some(other));
        }
    });
    let mut call = batch(click_point(json!({"repeat": 10, "timeout": 5})));
    call["only_apps"] = json!(["board.exe"]);
    let r = kit.run(call).unwrap();
    assert_eq!(clicks(&kit).len(), 2, "{}", r.text);

    // the same cover in the middle of a pass, between two of its steps
    let (kit, w) = board();
    let other = kit.window("Mail", "mail.exe", 22, Rect::from_xywh(10, 10, 300, 160));
    kit.fake.set_foreground(Some(w));
    kit.fake.set_window_at_point(Some(w));
    kit.fake
        .set_click_hook(move |f, _| f.set_window_at_point(Some(other)));
    let mut rule = click_point(json!({"repeat": 10, "timeout": 5}));
    rule["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"action": "left_click", "coordinate": [80, 90]}));
    let mut call = batch(rule);
    call["only_apps"] = json!(["board.exe"]);
    let r = kit.run(call).unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    assert!(r.text.contains("pass 1, step 2"), "{}", r.text);
    assert!(r.failure.is_some());
}

#[test]
fn a_cue_in_another_app_does_not_fire_the_rule() {
    let (mut kit, w) = board();
    let other = kit.window("Chat", "chat.exe", 22, Rect::from_xywh(10, 10, 300, 160));
    page(&kit.fake, other, &[button("cue", "Cue 1", 60)]);
    kit.fake.set_foreground(Some(w));
    at(
        &mut kit,
        vec![(500, Box::new(move |f| f.set_foreground(Some(other))))],
    );
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert!(clicks(&kit).is_empty(), "{}", r.text);
    assert!(
        r.text.contains("another app was in front for a while"),
        "{}",
        r.text
    );
}

#[test]
fn the_irreversible_button_guard_holds_on_every_pass() {
    fn label(n: u32) -> String {
        if n == 3 {
            "Cue: Buy now".into()
        } else {
            format!("Cue {n}")
        }
    }
    for by_point in [false, true] {
        let (kit, w) = board();
        cues(&kit, w, 5, 4, label);
        let mut rule = click_cue();
        if by_point {
            rule["steps"] = json!([{"action": "left_click", "coordinate": [60, 70]}]);
        }
        let mut call = batch(rule);
        call["only_apps"] = json!(["board.exe"]);
        call["scope"] = json!(false);
        let r = kit.run(call).unwrap();
        assert_eq!(clicks(&kit).len(), 2, "{}", r.text);
        for want in [
            "pass 3, step 1",
            "looks like an irreversible action",
            "fired 3 times",
        ] {
            assert!(r.text.contains(want), "{want}: {}", r.text);
        }
        assert!(r.failure.is_some());
    }
    // the opt-in of the loop reaches its steps, as a recipe's does
    let (kit, w) = board();
    cues(&kit, w, 5, 4, label);
    let mut call = batch(with(click_cue(), "allow_irreversible", json!(true)));
    call["only_apps"] = json!(["board.exe"]);
    let r = kit.run(call).unwrap();
    assert_eq!(clicks(&kit).len(), 5, "{}", r.text);
}

#[test]
fn one_yes_from_the_person_never_covers_a_whole_loop() {
    for mode in ["chat", "card"] {
        let (kit, w) = board();
        page(&kit.fake, w, &[button("send", "Send", 60)]);
        let mut call = batch(click_point(json!({"repeat": 5})));
        call["only_apps"] = json!(["board.exe"]);
        call["scope"] = json!(false);
        call["approvable"] = json!(mode);
        let out = kit.computer.execute(&call, &kit.who);
        let text = out.result.clone().unwrap_or_default();
        assert!(out.offer.is_none(), "{text}");
        assert!(!text.contains("approval_code"), "{text}");
        assert!(text.contains("send that step on its own"), "{text}");
        assert!(clicks(&kit).is_empty());
    }
}

#[test]
fn a_destructive_command_in_a_rule_is_refused_and_cannot_be_approved_there() {
    for rule in [
        json!({"action": "loop", "repeat": 3, "steps": [{"action": "type", "text": "format c: /q"}]}),
        json!({"action": "if", "when": {"gone_text": "Cue"},
               "steps": [{"action": "type", "text": "format c: /q"}]}),
    ] {
        let kit = Kit::new();
        let w = kit.front("Terminal", "Terminal", 30);
        page(&kit.fake, w, &[]);
        let mut call = batch(rule);
        call["approvable"] = json!("card");
        let out = kit.computer.execute(&call, &kit.who);
        let text = out.result.clone().unwrap_or_default();
        assert!(text.contains("refused: a format command"), "{text}");
        assert!(text.contains("send that step on its own"), "{text}");
        assert!(out.offer.is_none());
        assert!(kit.fake.events().is_empty());
    }
}

#[test]
fn a_person_at_the_mouse_holds_a_pass_back_and_a_cue_that_went_is_left_alone() {
    let show = |f: &FakeBackend, w: WindowRef| {
        page(f, w, &[button("cue", "Cue 1", 60)]);
        f.set_human_idle(Duration::ZERO); // the person starts as the cue shows
    };
    let (mut kit, w) = board();
    kit.fake.set_human_idle(Duration::from_secs(60));
    at(
        &mut kit,
        vec![
            (500, Box::new(move |f| show(f, w))),
            // and stops when the cue is gone again
            (
                2000,
                Box::new(move |f| {
                    page(f, w, &[]);
                    f.set_human_idle(Duration::from_secs(60));
                }),
            ),
        ],
    );
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(5))))
        .unwrap();
    assert!(clicks(&kit).is_empty(), "{}", r.text);
    assert!(r.text.contains("fired 0 times"), "{}", r.text);

    // the cue is still there when they stop: then it is clicked
    let (mut kit, w) = board();
    kit.fake.set_human_idle(Duration::from_secs(60));
    at(
        &mut kit,
        vec![
            (500, Box::new(move |f| show(f, w))),
            (
                2000,
                Box::new(|f| f.set_human_idle(Duration::from_secs(60))),
            ),
        ],
    );
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(5))))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);

    // a person who never stops ends the loop, as they end a single click
    let (mut kit, w) = board();
    kit.fake.set_human_idle(Duration::from_secs(60));
    at(&mut kit, vec![(500, Box::new(move |f| show(f, w)))]);
    let r = kit.run(batch(click_cue())).unwrap();
    assert!(r.failure.is_some(), "{}", r.text);
    assert!(clicks(&kit).is_empty());
}

#[test]
fn read_only_refuses_a_loop_and_the_strict_profile_wants_an_allowlist() {
    let (kit, _) = board();
    let e = kit
        .run(with(batch(click_cue()), "read_only", json!(true)))
        .unwrap_err();
    assert!(
        e.message().contains("read_only refuses loop"),
        "{}",
        e.message()
    );
    let kit = Kit::with_env(crate::env::MapEnv::new().with("HEKATON_SAFETY_PROFILE", "strict"));
    kit.front("Board", "board.exe", 11);
    let out = kit.computer.execute(&batch(click_cue()), &kit.who);
    assert!(out.error.unwrap_or_default().contains("needs only_apps"));
}

#[test]
fn a_dialog_one_pass_opened_stops_the_next_blind_click() {
    let (kit, w) = board();
    let dialog = kit.window("Really?", "board.exe", 11, Rect::from_xywh(60, 60, 80, 40));
    kit.fake.set_foreground(Some(w));
    kit.fake
        .set_click_hook(move |f, _| f.set_foreground(Some(dialog)));
    let r = kit.run(batch(click_point(json!({"repeat": 5})))).unwrap();
    assert_eq!(clicks(&kit).len(), 1, "{}", r.text);
    assert!(r.text.contains("a dialog opened in front"), "{}", r.text);
}

// ------------------------------------------------------------------------------- if and else

fn choose(when: Value) -> Value {
    json!({"action": "if", "when": when,
           "steps": [{"action": "key", "text": "y"}],
           "else": [{"action": "key", "text": "n"}]})
}

#[test]
fn if_runs_one_list_and_asks_the_picture_before_it_says_no() {
    let (kit, w) = board();
    page(&kit.fake, w, &[text("s", "Market open", 20, 60)]);
    let r = kit
        .run(batch(choose(json!({"text": "market OPEN"}))))
        .unwrap();
    assert!(
        r.text.contains("if: text 'market OPEN' holds, ran steps"),
        "{}",
        r.text
    );
    assert_eq!(keys(&kit).len(), 1);
    let before = kit.fake.ocr_calls();
    let closed = choose(json!({"text": "Closed"}));
    let r = kit.run(batch(closed.clone())).unwrap();
    assert!(
        r.text.contains("if: text 'Closed' does not hold, ran else"),
        "{}",
        r.text
    );
    assert!(kit.fake.ocr_calls() > before);
    assert_eq!(keys(&kit).len(), 2);
    assert_ne!(keys(&kit)[0], keys(&kit)[1]);
    // no else: nothing happens, and that is said
    let mut rule = closed;
    rule.as_object_mut().unwrap().remove("else");
    let r = kit.run(batch(rule)).unwrap();
    assert!(r.text.contains("nothing to do"), "{}", r.text);
    assert_eq!(keys(&kit).len(), 2);
}

#[test]
fn an_if_that_cannot_read_its_number_is_an_error_and_not_an_else() {
    let (kit, _) = board();
    let r = kit
        .run(batch(choose(json!({"number": "Price", "above": 1}))))
        .unwrap();
    assert!(r.failure.is_some(), "{}", r.text);
    assert!(keys(&kit).is_empty());
}

// 2026-12-17: a list planned to the end asks "Saved or not?" right after the click, and the page answers
// a few hundred ms later. Asked once, every such list went down the wrong side.
#[test]
fn an_if_after_a_click_gives_the_page_a_moment_to_answer() {
    let go = |extra: Value, after: Option<u32>| {
        let (kit, w) = board();
        kit.fake.set_click_hook(move |f, _| {
            if let Some(looks) = after {
                f.set_tree_hook(looks, move |f| page(f, w, &[text("s", "Saved", 20, 60)]));
            }
        });
        let mut rule = choose(json!({"text": "Saved"}));
        for (k, v) in extra.as_object().unwrap() {
            rule[k] = v.clone();
        }
        let t = kit.clock.now();
        let r = kit
            .run(json!({"actions": [{"action": "left_click", "coordinate": [60, 70]}, rule]}))
            .unwrap();
        (r.text, (kit.clock.now() - t).as_secs_f64())
    };
    // it shows up some looks later: the right side runs, and no longer than needed
    let (said, quick) = go(json!({}), Some(8));
    assert!(said.contains("'Saved' holds, ran steps"), "{said}");
    // it never shows up: the other side, after about a second
    let (said, slow) = go(json!({}), None);
    assert!(said.contains("'Saved' does not hold, ran else"), "{said}");
    assert!(slow > quick && (1.0..2.5).contains(&slow), "{quick} {slow}");
    // timeout sets the wait, and 0 asks once
    let (said, at_once) = go(json!({"timeout": 0}), Some(8));
    assert!(said.contains("ran else"), "{said}");
    assert!(at_once < slow - 0.8, "{at_once} {slow}");
    let (_, long) = go(json!({"timeout": 4}), None);
    assert!(long > slow + 2.5, "{long} {slow}");
}

// The worked example every model reads must itself be a list this tool runs.
#[test]
fn the_example_in_the_server_instructions_runs() {
    let text = crate::tool_schema::SERVER_INSTRUCTIONS;
    assert!(text.chars().count() <= 2048, "Claude Code cuts it there");
    let at = text.rfind("actions=").unwrap() + "actions=".len();
    let steps: Vec<Value> = serde_json::from_str(&text[at..]).unwrap();
    for s in &steps {
        let s = s.as_object().unwrap();
        let action = s["action"].as_str().unwrap();
        assert!(crate::actions::is_action(action), "{action}");
        if action == "if" {
            super::reflex::check(s, false).unwrap();
        }
    }
    assert_eq!(steps.len(), 6);
}

#[test]
fn an_if_that_comes_first_asks_once() {
    let (kit, _) = board();
    let t = kit.clock.now();
    let r = kit.run(batch(choose(json!({"text": "Saved"})))).unwrap();
    assert!(r.text.contains("ran else"), "{}", r.text);
    let took = (kit.clock.now() - t).as_secs_f64();
    assert!(took < 0.9, "{took}");
}

#[test]
fn an_if_may_copy_a_value_and_a_loop_may_not() {
    let copy = json!({"action": "copy_text", "text": "code", "into": "Code"});
    let pick = json!({"action": "if", "when": {"text": "Signals"}, "steps": [copy]});
    let (kit, _) = board();
    let r = kit.run(batch(pick.clone())).unwrap();
    // it ran, and says itself what it did not find
    assert!(r.text.contains("ran steps") || r.text.contains("copy_text"));
    assert!(!r.text.contains("cannot run inside"), "{}", r.text);
    for rule in [
        json!({"action": "loop", "repeat": 2, "steps": [copy]}),
        json!({"action": "loop", "repeat": 2, "steps": [pick]}),
    ] {
        let e = kit
            .run(batch(rule))
            .map(|r| r.text)
            .unwrap_or_else(|e| e.to_string());
        assert!(e.contains("copy_text cannot run inside a loop"), "{e}");
    }
}

#[test]
fn an_if_inside_a_loop_picks_a_side_on_every_pass() {
    let (kit, w) = board();
    let shown = AtomicU32::new(1);
    let show = move |f: &FakeBackend, n: u32| {
        let side = if n.is_multiple_of(2) {
            "Trend: 7"
        } else {
            "Trend: -7"
        };
        page(f, w, &[text("t", side, 20, 40), button("cue", &cue(n), 60)]);
    };
    kit.fake.set_tree_hook(3, move |f| show(f, 1));
    kit.fake.set_click_hook(move |f, _| {
        let n = shown.fetch_add(1, Ordering::SeqCst) + 1;
        page(f, w, &[]);
        f.set_tree_hook(4, move |f| {
            if n > 4 {
                page(f, w, &[text("end", "All done", 20, 60)]);
            } else {
                show(f, n);
            }
        });
    });
    // plain words stand for {"text": ..} here
    let r = kit
        .run(batch(
            json!({"action": "loop", "when": "Cue", "until": "All done", "steps": [{
                "action": "if", "when": {"number": "Trend", "above": 0},
                "steps": [{"action": "left_click", "coordinate": [130, 70]}],
                "else": [{"action": "left_click", "coordinate": [50, 70]}]}]}),
        ))
        .unwrap();
    let xs: Vec<i32> = clicks(&kit).iter().map(|p| p.x).collect();
    assert_eq!(xs, vec![50, 130, 50, 130], "{}", r.text);
    assert!(r.text.contains("fired 4 times"), "{}", r.text);
}

#[test]
fn a_failed_step_ends_the_loop_unless_it_may_be_skipped() {
    let rule = |skip: bool| {
        let mut miss = json!({"action": "click_text", "text": "Nowhere", "timeout": 0.1});
        if skip {
            miss["on_fail"] = json!("skip");
        }
        let mut v = click_point(json!({"repeat": 3}));
        v["steps"].as_array_mut().unwrap().insert(0, miss);
        batch(v)
    };
    let (kit, _) = board();
    let r = kit.run(rule(false)).unwrap();
    assert!(
        r.text
            .contains("step 1 (loop) failed: pass 1, step 1 (click_text)"),
        "{}",
        r.text
    );
    assert!(clicks(&kit).is_empty());
    let r = kit.run(rule(true)).unwrap();
    assert_eq!(clicks(&kit).len(), 3, "{}", r.text);
    assert!(r.text.contains("errored and was skipped"), "{}", r.text);
}

// ------------------------------------------------------------------------------- around it

#[test]
fn aliases_and_the_audit_log_reach_the_steps_inside() {
    let rule = json!({"actions": [{"action": "loop", "repeat": 2, "steps": [
        {"action": "if", "when": {"text": "a"},
         "steps": [{"action": "click", "coordinate": [1, 2]}],
         "else": [{"action": "type", "text": "hunter2"}]}]}]});
    let full = crate::actions::resolve_aliases(&rule);
    assert_eq!(
        full["actions"][0]["steps"][0]["steps"][0]["action"],
        "left_click"
    );
    let logged = crate::audit::redact_args(&rule).to_string();
    assert!(!logged.contains("hunter2"), "{logged}");
    // a condition names screen text: masked like `until`, limits readable
    let logged = crate::audit::redact_args(&json!({"actions": [{"action": "loop",
        "when": "Account 4417", "until": {"text": "Ada", "gone_text": "Grace"},
        "steps": [{"action": "if", "when": {"number": "Salary", "above": 50, "title": "Bank"},
                   "steps": [{"action": "wait"}]}]}]}))
    .to_string();
    for word in ["Account", "Ada", "Grace", "Salary", "Bank"] {
        assert!(!logged.contains(word), "{word}: {logged}");
    }
    assert!(logged.contains("\"above\":50"), "{logged}");
}

#[test]
fn a_recipe_can_hold_a_loop_but_never_its_permissions() {
    let save = |steps: Value| {
        crate::recipes::validate(&json!({"name": "react", "description": "d",
            "params": {"limit": {"required": true}}, "steps": steps}))
        .map(|_| ())
    };
    let rule = |extra: Value| {
        let mut v = json!({"action": "loop", "repeat": 2, "steps": [{"action": "wait"}]});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        json!([v])
    };
    let ok = save(rule(
        json!({"when": {"number": "Price", "above": "{limit}"}}),
    ));
    assert_eq!(ok, Ok(()));
    for (extra, want) in [
        (
            json!({"steps": [{"action": "left_click", "allow_irreversible": true}]}),
            "allow_irreversible cannot be stored in a recipe",
        ),
        (json!({"allow_irreversible": true}), "cannot be stored"),
        (json!({"repeat": 900}), "1 to 100"),
        (
            json!({"steps": [{"action": "type", "text": "{who}"}]}),
            "{who} has no matching param",
        ),
    ] {
        let e = save(rule(extra)).unwrap_err();
        assert!(e.contains(want), "{want}: {e}");
    }
}

#[test]
fn a_reply_that_quotes_the_page_is_marked_as_the_pages_words() {
    let (kit, w) = board();
    cues(&kit, w, 1, 3, cue);
    let out = kit.computer.execute(&batch(click_cue()), &kit.who);
    let text = out.result.unwrap();
    assert!(text.starts_with("<<screen "), "{text}");
}

#[test]
fn a_lone_loop_is_a_call_of_its_own() {
    let (kit, w) = board();
    cues(&kit, w, 2, 4, cue);
    let mut call = click_cue();
    call["only_apps"] = json!(["board.exe"]);
    call["shot"] = json!(false);
    let r = kit.run(call).unwrap();
    assert!(r.text.contains("fired 2 times"), "{}", r.text);
}

// 2026-12-17: until="password" matched the name of the box the password is typed into. The loop
// ran no pass and the reply read like a finished loop.
#[test]
fn a_loop_whose_until_was_already_true_says_no_step_ran_and_where_it_saw_it() {
    let (kit, w) = board();
    page(
        &kit.fake,
        w,
        &[text("box", "Type the password here", 20, 60)],
    );
    let r = kit
        .run(batch(click_point(
            json!({"until": "password", "repeat": 5}),
        )))
        .unwrap();
    assert!(clicks(&kit).is_empty(), "{}", r.text);
    for want in [
        "fired 0 times",
        "it was already true before the first pass (seen in 'Type the password here'), so no step ran",
        "name words that are not on screen yet",
    ] {
        assert!(r.text.contains(want), "{want}: {}", r.text);
    }
}

#[test]
fn a_loop_that_ran_before_its_until_came_true_says_nothing_about_the_first_pass() {
    let (kit, w) = board();
    cues(&kit, w, 2, 3, cue);
    let r = kit.run(batch(click_cue())).unwrap();
    assert!(r.text.contains("until met (text 'All done')"), "{}", r.text);
    assert!(!r.text.contains("already true"), "{}", r.text);
}

#[test]
fn a_short_banner_drawn_in_a_named_window_is_still_seen_late_in_a_loop() {
    // a game that names some of its text: the banner is only drawn, for 1.5 s, 20 s in. Reading
    // the picture less and less often would miss it and run the loop to its time limit.
    let (mut kit, _) = board();
    kit.fake.set_ocr(ocr("nothing"));
    at(
        &mut kit,
        vec![
            (20_000, Box::new(|f: &FakeBackend| f.set_ocr(ocr("Cue")))),
            (
                21_500,
                Box::new(|f: &FakeBackend| f.set_ocr(ocr("nothing"))),
            ),
        ],
    );
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(30))))
        .unwrap();
    assert_eq!(clicks(&kit), vec![Point::new(75, 70)], "{}", r.text);
}

#[test]
fn a_disabled_button_does_not_show_its_text() {
    // End Turn stays on screen, greyed, during the enemy's turn: pressing it then is a wrong move
    let (kit, w) = board();
    let mut end = button("end", "Cue", 60);
    end.enabled = false;
    page(&kit.fake, w, &[end]);
    kit.fake.set_ocr(ocr("Cue"));
    let r = kit
        .run(batch(with(click_cue(), "timeout", json!(4))))
        .unwrap();
    assert!(r.text.contains("fired 0 times"), "{}", r.text);
    assert!(clicks(&kit).is_empty(), "{}", r.text);
}
