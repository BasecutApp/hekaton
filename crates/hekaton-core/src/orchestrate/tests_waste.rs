//! The guard against useless repeats on the in-memory desktop: what it stops, and above all what it
//! leaves alone.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::testkit::{H, Kit, W, textured};
use crate::backend::fake::{FakeBackend, InputEvent};
use crate::backend::{Affordance, Element, Image, Rect, Role, WindowRef};
use crate::clock::{Clock, FakeClock};

type Tick = Box<dyn Fn(&FakeBackend, u128) + Send + Sync>;

/// The kit's clock on a screen that changes by itself: `tick` runs at each sleep with the time.
struct Alive {
    clock: Arc<FakeClock>,
    fake: Arc<FakeBackend>,
    tick: Tick,
}

impl Clock for Alive {
    fn now(&self) -> Duration {
        self.clock.now()
    }

    fn sleep(&self, d: Duration) {
        self.clock.sleep(d);
        (self.tick)(&self.fake, self.clock.now().as_millis());
    }
}

fn alive(kit: &mut Kit, tick: impl Fn(&FakeBackend, u128) + Send + Sync + 'static) {
    kit.computer.clock = Arc::new(Alive {
        clock: kit.clock.clone(),
        fake: kit.fake.clone(),
        tick: Box::new(tick),
    });
}

fn page(f: &FakeBackend, w: WindowRef, lines: &[String]) {
    let mut b = Element::new("go", Role::Button, "Go").at(Rect::new(40, 60, 140, 80));
    b.affordances.push(Affordance::Invoke);
    let mut root = Element::new("root", Role::Window, "Game").with_child(b);
    for (i, t) in lines.iter().enumerate() {
        let y = 20 + 20 * i as i32;
        let e = Element::new(&format!("t{i}"), Role::Text, t);
        root = root.with_child(e.at(Rect::new(150, y, 150 + 8 * t.len() as i32, y + 16)));
    }
    f.set_tree(w, root);
}

fn game(lines: &[&str]) -> (Kit, WindowRef) {
    let kit = Kit::new();
    let w = kit.front("Game", "game.exe", 11);
    page(
        &kit.fake,
        w,
        &lines.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    );
    (kit, w)
}

/// The kit's picture with a bright box in it.
fn boxed(x: u32, y: u32) -> Image {
    let base = textured(W as u32, H as u32);
    let mut px = base.rgba().to_vec();
    for r in y..(y + 24).min(H as u32) {
        for c in x..(x + 24).min(W as u32) {
            let i = ((r * W as u32 + c) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[255, 40, 40]);
        }
    }
    Image::new(W as u32, H as u32, px).unwrap()
}

fn presses(n: usize) -> Value {
    json!({"actions": vec![json!({"action": "left_click", "coordinate": [90, 70]}); n]})
}

fn sent(kit: &Kit) -> usize {
    let click = |e: &&InputEvent| matches!(e, InputEvent::Click { .. });
    kit.fake.events().iter().filter(click).count()
}

#[test]
fn three_presses_without_progress_cancel_the_rest_and_bring_a_picture() {
    let (kit, _) = game(&["Score 4"]);
    let r = kit.run(presses(42)).unwrap();
    assert_eq!((sent(&kit), r.completed_steps), (3, 3));
    let why = r.failure.unwrap().error.to_string();
    for part in ["pressed 3 times", "the other 39", "loop(repeat=42"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    assert_eq!(r.images.len(), 1, "a fresh picture");
}

#[test]
fn a_repeat_that_did_nothing_is_not_sent_again_until_the_page_changes() {
    let (kit, w) = game(&["Level 1", "0:41"]);
    kit.run(presses(8)).unwrap();
    page(&kit.fake, w, &["Level 1".into(), "0:44".into()]); // its clock went on
    let r = kit.run(presses(5)).unwrap();
    assert_eq!(sent(&kit), 3, "nothing more went out");
    let why = r.failure.unwrap().error.to_string();
    assert!(why.contains("not sent") && why.contains("3 times"), "{why}");
    // one press and a look is always allowed
    kit.run(presses(1)).unwrap();
    assert_eq!(sent(&kit), 4);
    // another page: a new chance
    page(&kit.fake, w, &["Bonus round".into()]);
    kit.run(presses(3)).unwrap();
    assert_eq!(sent(&kit), 7);
}

#[test]
fn a_button_that_wants_sixty_presses_gets_them_without_a_wait() {
    let (kit, w) = game(&["Presses 0"]);
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |f, _| {
        page(
            f,
            w,
            &[format!("Presses {}", n.fetch_add(1, Ordering::SeqCst) + 1)],
        );
    });
    let t0 = kit.clock.now();
    for _ in 0..2 {
        let r = kit.run(presses(30)).unwrap(); // a list holds 50 steps at most
        assert!(r.failure.is_none(), "{:?}", r.failure);
    }
    assert_eq!(sent(&kit), 60);
    let per_press = (kit.clock.now() - t0).as_secs_f64() / 60.0;
    assert!(
        per_press < 0.4,
        "no quiet look in it: {per_press} s a press"
    );
}

#[test]
fn a_declared_repeat_is_not_judged() {
    let (kit, _) = game(&["Nothing ever changes"]);
    let step = json!({"action": "left_click", "coordinate": [90, 70]});
    let r = kit
        .run(json!({"action": "loop", "repeat": 60, "steps": [step]}))
        .unwrap();
    assert!(r.failure.is_none(), "{:?}", r.failure);
    assert_eq!(sent(&kit), 60);
}

#[test]
fn towers_of_hanoi_on_a_page_that_says_nothing_runs_to_its_end() {
    let (kit, _) = game(&["Towers"]);
    fn moves(n: u32, a: i32, b: i32, c: i32, out: &mut Vec<Value>) {
        if n > 0 {
            moves(n - 1, a, c, b, out);
            for peg in [a, c] {
                out.push(json!({"action": "left_click", "coordinate": [peg, 100]}));
            }
            moves(n - 1, b, a, c, out);
        }
    }
    let mut list = Vec::new();
    moves(6, 60, 160, 260, &mut list);
    for part in list.chunks(50) {
        let r = kit.run(json!({ "actions": part })).unwrap();
        assert!(r.failure.is_none(), "{:?}", r.failure);
    }
    assert_eq!((list.len(), sent(&kit)), (126, 126));
}

#[test]
fn on_a_page_that_repaints_all_the_time_moving_pixels_and_a_clock_are_no_progress() {
    let (mut kit, w) = game(&["Score 0", "Time 0"]);
    alive(&mut kit, move |f, ms| {
        // a target that wanders past, and a clock with whole seconds
        f.set_screen(boxed((ms / 9 % 260) as u32, (ms / 31 % 150) as u32));
        page(f, w, &["Score 0".into(), format!("Time {}", ms / 1000)]);
    });
    let r = kit.run(presses(42)).unwrap();
    assert_eq!(sent(&kit), 3, "{:?}", r.failure);
}

#[test]
fn on_the_same_page_a_score_that_counts_is_progress() {
    let (mut kit, w) = game(&["Score 0", "Time 0"]);
    let score = Arc::new(Mutex::new(0));
    let (a, b) = (score.clone(), score.clone());
    kit.fake
        .set_click_hook(move |_, _| *a.lock().unwrap() += 10);
    alive(&mut kit, move |f, ms| {
        f.set_screen(boxed((ms / 9 % 260) as u32, (ms / 31 % 150) as u32));
        let s = *b.lock().unwrap();
        page(f, w, &[format!("Score {s}"), format!("Time {}", ms / 1000)]);
    });
    let r = kit.run(presses(20)).unwrap();
    assert!(r.failure.is_none(), "{:?}", r.failure);
    assert_eq!(sent(&kit), 20);
}

#[test]
fn a_drawn_answer_on_a_still_page_counts_and_is_doubted_only_once() {
    let (kit, _) = game(&[]);
    let n = AtomicU32::new(0);
    kit.fake.set_click_hook(move |f, _| {
        let n = n.fetch_add(1, Ordering::SeqCst);
        f.set_screen(boxed(200, 20 + n * 5 % 120));
    });
    let t0 = kit.clock.now();
    let r = kit.run(presses(20)).unwrap();
    assert!(r.failure.is_none(), "{:?}", r.failure);
    assert_eq!(sent(&kit), 20);
    let took = (kit.clock.now() - t0).as_secs_f64();
    assert!(
        took < 20.0 * 0.4 + 1.5,
        "one quiet look, not four: {took} s"
    );
}

#[test]
fn three_presses_or_presses_with_an_expectation_are_left_alone() {
    let (kit, _) = game(&["Same"]);
    assert!(kit.run(presses(3)).unwrap().failure.is_none());
    let step = json!({"action": "left_click", "coordinate": [90, 70], "expect": {"text": "Same"}});
    let r = kit.run(json!({"actions": vec![step; 6]})).unwrap();
    assert!(r.failure.is_none(), "{:?}", r.failure);
    assert_eq!(sent(&kit), 9);
}

#[test]
fn a_click_chosen_on_the_old_page_does_not_land_on_the_new_one() {
    let two = |x: i32, more: Value| {
        let mut second = json!({"action": "left_click", "coordinate": [x, 120]});
        second
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        json!({"actions": [{"action": "left_click", "coordinate": [90, 70]}, second]})
    };
    let browser = |title: &'static str| {
        let kit = Kit::new();
        let w = kit.front("Courses - Browser", "chrome.exe", 11);
        page(&kit.fake, w, &[]);
        kit.fake
            .set_click_hook(move |f, _| f.set_window_title(w, title));
        kit
    };
    let kit = browser("Pay now - Browser");
    let r = kit.run(two(200, json!({}))).unwrap();
    let why = r.failure.unwrap().error.to_string();
    assert!(
        why.contains("opened another page") && why.contains("Pay now"),
        "{why}"
    );
    assert_eq!((sent(&kit), r.images.len()), (1, 1));
    // the model said it knows the page
    let kit = browser("Pay now - Browser");
    let r = kit
        .run(two(200, json!({"expect": {"title": "Pay now"}})))
        .unwrap();
    assert!(r.failure.is_none(), "{:?}", r.failure);
    // only a number in the title changed
    let kit = browser("(3) Courses - Browser");
    assert!(kit.run(two(200, json!({}))).unwrap().failure.is_none());
}

// 2026-12-18: a hunt for a single pixel. 36 clicks, each on another point one pixel on, were cut
// after three as "pressed 3 times", and the model went round the guard with four loops.
#[test]
fn a_list_that_tries_one_point_after_another_is_a_search_and_runs_to_its_end() {
    let (kit, _) = game(&["Find the pixel"]);
    let points: Vec<Value> = (0..36)
        .map(|i| json!({"action": "left_click", "coordinate": [84 + i % 6, 66 + i / 6]}))
        .collect();
    let r = kit.run(json!({"actions": points})).unwrap();
    assert_eq!(r.failure, None, "{}", r.text);
    assert_eq!(sent(&kit), 36);
}

#[test]
fn the_same_point_among_other_points_is_still_a_repeat() {
    let (kit, _) = game(&["Score 4"]);
    let mut steps = vec![json!({"action": "left_click", "coordinate": [60, 66]})];
    steps.extend(vec![
        json!({"action": "left_click", "coordinate": [90, 70]});
        20
    ]);
    let r = kit.run(json!({"actions": steps})).unwrap();
    assert_eq!(sent(&kit), 4, "{}", r.text);
    assert!(r.failure.is_some());
}

// Two points a pixel apart, pressed in turn: no search, the old hammering with a wobble.
#[test]
fn two_points_a_pixel_apart_pressed_in_turn_are_still_a_repeat() {
    let (kit, _) = game(&["Score 4"]);
    let steps: Vec<Value> = (0..40)
        .map(|i| json!({"action": "left_click", "coordinate": [90 + i % 2, 70]}))
        .collect();
    let r = kit.run(json!({"actions": steps})).unwrap();
    assert!(r.failure.is_some(), "{}", r.text);
    assert!(sent(&kit) <= 4, "{} went out", sent(&kit));
}
