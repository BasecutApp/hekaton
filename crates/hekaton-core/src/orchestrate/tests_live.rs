//! The live view on the in-memory desktop: looks written by hand, the way the thread writes them, and
//! a `wait` that watches a page that lives by the clock.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::live::{Front, LOOK_S, Watcher};
use super::testkit::{H, Kit, W, textured};
use crate::backend::fake::FakeBackend;
use crate::backend::{Element, Image, Rect, Role, WindowRef};
use crate::clock::{Clock, FakeClock};

type Tick = Box<dyn Fn(&FakeBackend, i64) + Send + Sync>;

/// A clock whose every sleep lets the page move on.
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
        (self.tick)(&self.fake, self.clock.now().as_millis() as i64);
    }
}

fn alive(kit: &mut Kit, tick: impl Fn(&FakeBackend, i64) + Send + Sync + 'static) {
    kit.computer.clock = Arc::new(Alive {
        clock: kit.clock.clone(),
        fake: kit.fake.clone(),
        tick: Box::new(tick),
    });
}

/// The kit's screen with a white box at (x, y).
fn boxed(x: i32, y: i32) -> Image {
    let base = textured(W as u32, H as u32);
    let mut px = base.rgba().to_vec();
    for r in y.max(0)..(y + 30).min(H) {
        for c in x.max(0)..(x + 40).min(W) {
            let i = ((r * W + c) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[255, 255, 255]);
        }
    }
    Image::new(W as u32, H as u32, px).unwrap()
}

fn page(f: &FakeBackend, w: WindowRef, lines: &[&str]) {
    let mut root = Element::new("root", Role::Window, "App");
    for (n, l) in lines.iter().enumerate() {
        let at = Rect::from_xywh(20, 20 + 16 * n as i32, 200, 14);
        root = root.with_child(Element::new(&format!("t{n}"), Role::Text, l).at(at));
    }
    f.set_tree(w, root);
}

fn names(f: &Front) -> String {
    format!("'{}'", f.title)
}

const AREA: Rect = Rect {
    left: 0,
    top: 0,
    right: W,
    bottom: H,
};

/// Looks every 50 ms from `from` to `to` seconds; the box is at `at(t)`.
fn looks(live: &Watcher, from: f64, to: f64, at: impl Fn(f64) -> (i32, i32)) {
    let mut t = from;
    while t < to - 1e-9 {
        let (x, y) = at(t);
        live.note(t, AREA, &boxed(x, y));
        t += LOOK_S;
    }
}

#[test]
fn it_knows_how_long_nothing_has_moved() {
    let live = Watcher::default();
    assert_eq!(live.still_for(1.0), None, "nobody has looked");
    live.begin(0.0, AREA);
    // it moves for a second, then stands
    looks(&live, 0.0, 1.0, |t| ((t * 200.0) as i32, 20));
    looks(&live, 1.0, 3.0, |_| (200, 20));
    let still = live.still_for(3.0).unwrap();
    assert!((1.9..=2.1).contains(&still), "{still}");
    // half a second without a look is a hole: nobody knows what happened in it
    assert_eq!(live.still_for(3.6), None);
    // a look of another part of the screen is not this history
    live.note(3.0, Rect::new(0, 0, 100, 100), &boxed(0, 0));
    assert!(live.still_for(3.0).is_some());
}

#[test]
fn the_story_says_what_moved_where_and_what_came_to_the_front() {
    let live = Watcher::default();
    live.begin(0.0, AREA);
    live.front(0.0, Some(WindowRef::from_raw(1)), "Report");
    looks(&live, 0.0, 1.0, |_| (250, 10));
    // the top right is busy for a second
    looks(&live, 1.0, 2.0, |t| {
        (250 + ((t * 20.0) as i32 % 2) * 12, 10)
    });
    looks(&live, 2.0, 4.0, |_| (250, 10));
    live.front(2.5, Some(WindowRef::from_raw(2)), "Save as");
    live.front(3.0, Some(WindowRef::from_raw(2)), "Save as: done");
    let story = live.story(0.5, 4.0, &names);
    assert_eq!(story.len(), 3, "{story:?}");
    assert!(
        story[0].starts_with("a part at the top right changed for 1 s, still since (2"),
        "{story:?}"
    );
    assert_eq!(story[1], "to the front came 'Save as' (1.5 s ago)");
    assert_eq!(story[2], "the title became 'Save as: done' (1 s ago)");
    // a quiet stretch says so, and before the first look there is nothing to tell
    let quiet = live.story(2.2, 2.4, &names);
    assert_eq!(quiet, ["nothing on the screen changed in 0.2 s"]);
    assert!(live.story(10.0, 11.0, &names).is_empty());
}

#[test]
fn a_part_that_keeps_moving_is_told_as_still_moving_and_most_of_the_screen_is_called_that() {
    let live = Watcher::default();
    live.begin(0.0, AREA);
    looks(&live, 0.0, 2.0, |t| {
        (20, 130 + ((t * 20.0) as i32 % 2) * 10)
    });
    let story = live.story(0.0, 2.0, &names);
    assert_eq!(story.len(), 1, "{story:?}");
    assert!(
        story[0].starts_with("a part at the bottom left has been changing for"),
        "{story:?}"
    );
    // a page turn
    let mut other = textured(W as u32, H as u32).rgba().to_vec();
    other.iter_mut().for_each(|v| *v = v.wrapping_add(90));
    live.note(2.05, AREA, &Image::new(W as u32, H as u32, other).unwrap());
    let story = live.story(2.0, 2.1, &names);
    assert!(story[0].starts_with("most of the screen"), "{story:?}");
}

#[test]
fn the_wait_for_a_calm_screen_writes_its_looks_into_the_history() {
    let kit = Kit::new();
    kit.front("App", "app.exe", 7);
    // a call that ends in the usual wait for a calm screen
    let r = kit.run(json!({"action": "wait", "duration": 0.5})).unwrap();
    assert!(r.text.contains("screen settled in"), "{}", r.text);
    let kept = kit.computer.live.kept();
    assert!(kept >= 2, "the looks of the settle are in it: {kept}");
    // and nothing of the watcher's own was needed for that
    assert_eq!(kit.computer.live.cost().0, 0);
    assert_eq!(kit.computer.status()["live_view"]["looks"], 0);
    // a look of the watcher's own goes on from there: both are pictures of one size
    let later = kit.clock.now().as_secs_f64() + 0.1;
    kit.computer.live.pump(&*kit.fake, later);
    assert_eq!(kit.computer.live.kept(), kept + 1);
    assert!(kit.computer.live.still_for(later).is_some());
}

// Gemini review, 2026-12-17: looks further apart than 0.3 s (a slow capture, a long read of the page)
// never added up to a standstill, so the wait ran its whole time.
#[test]
fn a_standstill_is_noticed_when_the_looks_come_slowly() {
    let live = Watcher::default();
    live.begin(0.0, AREA);
    for n in 0..=15 {
        live.note(f64::from(n) * 0.4, AREA, &boxed(50, 50));
    }
    let still = live.still_for(6.1).unwrap();
    assert!(still >= 6.0, "{still}");
    // a change is where it ends, and two seconds without a look are too many
    live.note(6.4, AREA, &boxed(90, 50));
    live.note(6.8, AREA, &boxed(90, 50));
    let still = live.still_for(6.9).unwrap();
    assert!((0.4..=0.6).contains(&still), "{still}");
    live.note(8.9, AREA, &boxed(90, 50));
    let still = live.still_for(9.0).unwrap();
    assert!(still < 0.2, "{still}");
}

// A look that began earlier may report what is in front later than a newer one.
#[test]
fn what_came_to_the_front_stays_in_order() {
    let live = Watcher::default();
    live.begin(0.0, AREA);
    live.front(1.0, Some(WindowRef::from_raw(1)), "Report");
    live.front(10.05, Some(WindowRef::from_raw(2)), "Save as");
    live.front(10.0, Some(WindowRef::from_raw(3)), "Done");
    let story = live.story(5.0, 11.0, &names);
    assert_eq!(story.len(), 2, "{story:?}");
    assert!(
        story[0].starts_with("to the front came 'Save as'"),
        "{story:?}"
    );
    assert!(
        story[1].starts_with("to the front came 'Done'"),
        "{story:?}"
    );
}

#[test]
fn the_thread_looks_only_while_a_call_runs_and_for_a_while_after_one() {
    let live = Watcher::default();
    assert!(!live.wanted(0.0), "nothing to watch yet");
    live.begin(5.0, AREA);
    assert!(live.wanted(500.0), "a call is running, however long");
    live.end(500.0);
    assert!(live.wanted(510.0));
    assert!(!live.wanted(530.0), "nobody has asked for 30 s");
}

#[test]
fn a_dear_look_is_taken_less_often() {
    // 2 ms a look: 20 a second
    assert_eq!(Watcher::gap_after(0.002), LOOK_S);
    // 30 ms a look (no fast capture): 3 a second, a tenth of one processor
    assert!((Watcher::gap_after(0.03) - 0.3).abs() < 1e-9);
    assert_eq!(Watcher::gap_after(5.0), 1.0);
}

// A window the call may not read is not named, in front or on another page.
#[test]
fn a_window_the_call_may_not_read_is_not_named() {
    let (mut kit, w) = working(100_000, "");
    alive(&mut kit, move |f, ms| {
        if ms > 1000 {
            f.set_window_title(w, "Payroll 2026 - App");
        }
    });
    let r = kit.run(
        json!({"actions": [{"action": "wait", "until": "Export complete", "duration": 20}],
            "only_apps": ["other.exe"]}),
    );
    let text = match r {
        Ok(r) => format!(
            "{}{}",
            r.text,
            r.failure.map(|f| f.error.to_string()).unwrap_or_default()
        ),
        Err(e) => e.message().to_string(),
    };
    assert!(
        !text.contains("Payroll") && !text.contains("Export - App"),
        "{text}"
    );
    assert!(text.contains("not one this call may read"), "{text}");
}

// A wait only looks: no window is raised, no key or click goes out.
#[test]
fn a_watching_wait_sends_no_input_and_raises_nothing() {
    let (kit, w) = working(1000, "Export complete");
    let text = said(&kit, json!({"action": "wait", "until": "Export complete"}));
    assert!(text.contains("is there"), "{text}");
    assert!(kit.fake.events().is_empty(), "{:?}", kit.fake.events());
    assert_eq!(
        crate::backend::Backend::foreground_window(&*kit.fake).unwrap(),
        Some(w)
    );
    // no time named: 30 s, and it says so when nothing came (the page keeps moving)
    let (kit, _) = working(100_000, "");
    let t0 = kit.clock.now();
    let text = said(&kit, json!({"action": "wait", "until": "Export complete"}));
    assert!(text.contains("did not come in 30 s"), "{text}");
    assert!((kit.clock.now() - t0).as_secs_f64() < 32.0);
    // timeout says the same as duration
    let (kit, _) = working(100_000, "");
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "timeout": 4}),
    );
    assert!(text.contains("did not come in 4 s"), "{text}");
}

/// A screen that looks different all over.
fn other_page() -> Image {
    let mut px = textured(W as u32, H as u32).rgba().to_vec();
    px.iter_mut().for_each(|v| *v = v.wrapping_add(90));
    Image::new(W as u32, H as u32, px).unwrap()
}

// "45% - Export" in the title is progress, not another page: the wait goes on and the story tells it.
#[test]
fn a_title_that_only_counts_is_no_surprise() {
    let mut kit = Kit::new();
    let w = kit.front("0% - Export", "app.exe", 7);
    page(&kit.fake, w, &["Exporting"]);
    alive(&mut kit, move |f, ms| {
        f.set_screen(boxed((ms / 20 % 250) as i32, 100));
        f.set_window_title(w, &format!("{}% - Export", (ms / 1000).min(100)));
        if ms > 4000 {
            page(f, w, &["Export complete"]);
        }
    });
    let t0 = kit.clock.now();
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 60}),
    );
    assert!(
        text.contains("back because text 'Export complete' is there"),
        "{text}"
    );
    assert!((kit.clock.now() - t0).as_secs_f64() > 3.9, "{text}");
    assert!(text.contains("the title became"), "{text}");
}

// A loop that asks every millisecond gets a look every forty, whether the last one worked or not.
#[test]
fn a_loop_that_asks_all_the_time_gets_a_look_every_forty_milliseconds() {
    let kit = Kit::new();
    kit.front("App", "app.exe", 7);
    let live = &kit.computer.live;
    live.begin(0.0, AREA);
    for ms in 0..100 {
        live.pump(&*kit.fake, f64::from(ms) / 1000.0);
    }
    // 100 ms of asking every millisecond: 3 looks (at 0, 40 and 80 ms)
    assert_eq!(live.cost().0, 3);
}

/// A page that works for `busy_ms`, then shows `then`.
fn working(busy_ms: i64, then: &'static str) -> (Kit, WindowRef) {
    let mut kit = Kit::new();
    let w = kit.front("Export - App", "app.exe", 7);
    page(&kit.fake, w, &["Exporting"]);
    alive(&mut kit, move |f, ms| {
        if ms < busy_ms {
            // a bar that grows
            f.set_screen(boxed((ms / 20 % 250) as i32, 100));
        } else if !then.is_empty() {
            page(f, w, &[then]);
        }
    });
    (kit, w)
}

fn said(kit: &Kit, step: serde_json::Value) -> String {
    let r = kit.run(step).unwrap();
    let failed = r.failure.as_ref().map(|f| f.error.to_string());
    format!("{}{}", r.text, failed.unwrap_or_default())
}

#[test]
fn a_watching_wait_comes_back_when_the_thing_is_there() {
    let (kit, _) = working(3000, "Export complete");
    let t0 = kit.clock.now();
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 60}),
    );
    let took = (kit.clock.now() - t0).as_secs_f64();
    assert!(
        text.contains("back because text 'Export complete' is there"),
        "{text}"
    );
    assert!((3.0..4.5).contains(&took), "{took}: {text}");
    // and it says what the screen did meanwhile
    assert!(
        text.contains("meanwhile: a part on the left has been changing for"),
        "{text}"
    );
}

#[test]
fn a_watching_wait_comes_back_when_nothing_moves_any_more() {
    // the bar stops after two seconds and nothing comes
    let (kit, _) = working(2000, "");
    let t0 = kit.clock.now();
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 60}),
    );
    let took = (kit.clock.now() - t0).as_secs_f64();
    assert!(
        text.contains("nothing on the screen has changed for 5 s")
            && text.contains("'Export complete' is not there"),
        "{text}"
    );
    assert!(
        (6.9..8.5).contains(&took),
        "two of work, five of nothing: {took}"
    );
    // a page that keeps moving is waited for to the end
    let (kit, _) = working(100_000, "");
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 9}),
    );
    assert!(text.contains("did not come in 9 s"), "{text}");
}

#[test]
fn a_watching_wait_comes_back_for_a_surprise() {
    let (mut kit, w) = working(100_000, "");
    let other = kit.window("Error", "app.exe", 7, Rect::from_xywh(60, 40, 120, 80));
    alive(&mut kit, move |f, ms| {
        f.set_screen(boxed((ms / 20 % 250) as i32, 100));
        if ms > 1500 {
            f.set_foreground(Some(other));
        }
    });
    let t0 = kit.clock.now();
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 60}),
    );
    assert!(
        text.contains("something else came to the front ('Error')"),
        "{text}"
    );
    assert!((kit.clock.now() - t0).as_secs_f64() < 3.0, "{text}");
    // the window turns to another page: a new title, and the page changes with it
    let (mut kit, w2) = working(100_000, "");
    let _ = w;
    alive(&mut kit, move |f, ms| {
        if ms > 1000 {
            f.set_window_title(w2, "Sign in - App");
            f.set_screen(other_page());
        }
    });
    let text = said(
        &kit,
        json!({"action": "wait", "until": "Export complete", "duration": 60}),
    );
    assert!(
        text.contains("the window is on another page ('Sign in - App')"),
        "{text}"
    );
    // unless the title is what it waits for
    let (mut kit, w3) = working(100_000, "");
    alive(&mut kit, move |f, ms| {
        if ms > 1000 {
            f.set_window_title(w3, "Sign in - App");
            f.set_screen(other_page());
        }
    });
    let step =
        json!({"actions": [{"action": "wait", "until": {"title": "Sign in"}, "duration": 60}]});
    let text = said(&kit, step);
    assert!(
        text.contains("back because title 'Sign in' is there"),
        "{text}"
    );
}

#[test]
fn a_plain_wait_is_what_it_was_and_tells_the_story_only_when_somebody_watched() {
    let (kit, _) = working(100_000, "");
    let text = said(&kit, json!({"action": "wait", "duration": 3}));
    assert!(
        text.starts_with("waited 3.0s (asked 3s)\n") || text == "waited 3.0s (asked 3s)",
        "{text}"
    );
    // the thread looked while the call slept: here, by hand
    let (mut kit, _) = working(100_000, "");
    let live = kit.computer.live.clone();
    alive(&mut kit, move |f, ms| {
        f.set_screen(boxed((ms / 20 % 250) as i32, 100));
        live.pump(f, ms as f64 / 1000.0);
    });
    let text = said(&kit, json!({"action": "wait", "duration": 3}));
    assert!(
        text.contains("waited 3.0s (asked 3s); meanwhile: a part") && text.contains("changing for"),
        "{text}"
    );
    assert!(
        kit.computer.live.cost().0 > 20,
        "{:?}",
        kit.computer.live.cost()
    );
    // a region is for a loop, not for a wait
    let e = kit
        .run(json!({"actions": [{"action": "wait", "until": {"changed": [0, 0, 50, 50]}}]}))
        .unwrap();
    let why = e.failure.unwrap().error.to_string();
    assert!(why.contains("use loop with changed"), "{why}");
}

/// What the watching costs without a screen: the work on each look (make it small, compare 1,296
/// cells) at 20 looks a second, and one search of the tracker over a whole 2560x1440 picture. The
/// capture itself is not in it; `status` counts that on a real screen.
/// `cargo test --release -p hekaton-core --lib -- --ignored --nocapture cost_of`
#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn cost_of_a_look_and_of_a_search() {
    let live = Watcher::default();
    live.begin(0.0, AREA);
    let frames: Vec<Image> = (0..8).map(|n| boxed(n * 30, 40)).collect();
    let n = 4000;
    let began = std::time::Instant::now();
    for i in 0..n {
        live.note(i as f64 * LOOK_S, AREA, &frames[i % 8]);
    }
    let per = began.elapsed().as_secs_f64() / n as f64;
    println!(
        "COST a look kept in {:.1} microseconds: {:.3}% of one processor at 20 looks a second",
        per * 1e6,
        per / LOOK_S * 100.0
    );
    let story = std::time::Instant::now();
    let lines = live.story(0.0, n as f64 * LOOK_S, &names);
    println!(
        "COST the story of two minutes in {:.1} microseconds, {} lines",
        story.elapsed().as_secs_f64() * 1e6,
        lines.len()
    );
    let (w, h) = (2560, 1440);
    let mut px = textured(w, h).rgba().to_vec();
    for r in 700..724 {
        for c in 1200..1224 {
            let i = ((r * w + c) * 4) as usize;
            px[i..i + 3].copy_from_slice(&[230, 30, 30]);
        }
    }
    let big = Image::new(w, h, px).unwrap();
    let area = Rect::new(0, 0, w as i32, h as i32);
    let at = crate::backend::Point { x: 1212, y: 712 };
    let Some(mark) = super::track::Mark::learn(&big, area, at) else {
        println!("COST no mark learned");
        return;
    };
    let began = std::time::Instant::now();
    let mut hits = 0;
    for _ in 0..20 {
        hits += usize::from(mark.find(&big).is_some());
    }
    println!(
        "COST one search of a 2560x1440 picture in {:.2} ms ({hits} of 20 found it)",
        began.elapsed().as_secs_f64() * 1000.0 / 20.0
    );
}

// GPT review, 2026-12-17: what the pictures paint over (a password manager always, any other app
// under an allow-list) was still told: where it moved, and when.
#[test]
fn what_the_pictures_hide_is_not_told_in_the_story_either() {
    let kit = Kit::new();
    kit.front("App", "app.exe", 7);
    kit.window(
        "Vault",
        "1password.exe",
        11,
        Rect::from_xywh(0, 120, 70, 60),
    );
    let live = &kit.computer.live;
    live.begin(0.0, AREA);
    // something blinks inside the vault for two seconds
    looks(live, 0.0, 2.0, |t| (4 + ((t * 20.0) as i32 % 2) * 12, 128));
    kit.clock.advance(Duration::from_secs(2));
    let ctx = kit.ctx(json!({}));
    let told = ctx.meanwhile(0.0);
    assert!(!told.contains("a part"), "{told}");
    assert!(live.story(0.0, 2.0, &names)[0].starts_with("a part at the bottom left"));
    // and the rest of the screen stands still, whatever the vault does
    let still = live.still_but(1.99, &ctx.hidden_cells());
    assert!(still.is_some_and(|s| s > 1.5), "{still:?}");
    assert!(live.still_for(1.99).is_some_and(|s| s < 0.2));
    // the same blinking where the call may look is told
    looks(live, 2.0, 4.0, |t| (200 + ((t * 20.0) as i32 % 2) * 12, 20));
    kit.clock.advance(Duration::from_secs(2));
    let told = kit.ctx(json!({})).meanwhile(2.0);
    assert!(told.contains("a part at the top right"), "{told}");
}
