//! `chase` on the in-memory desktop: a box that moves by the clock, a screen that shows it a little
//! late, and a game that counts a press only where the box really is.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::testkit::{H, Kit, W, textured};
use crate::backend::fake::{FakeBackend, InputEvent};
use crate::backend::{Affordance, Element, Image, Point, Rect, Role, WindowRef};
use crate::clock::{Clock, FakeClock};
use crate::keys::Key;

const SIZE: i32 = 24;
/// The glass shows the game this much late, and a press reaches it this much after it was sent.
const GLASS_MS: i64 = 30;
const PRESS_MS: i64 = 5;

type Tick = Box<dyn Fn(&FakeBackend, i64) + Send + Sync>;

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

/// How a game stands.
#[derive(Default)]
struct Game {
    hits: u32,
    misses: u32,
    /// Where the box was put after the last hit, and when.
    home: (i32, i32),
    since: i64,
    /// Pixels a second, each way.
    speed: (i32, i32),
    /// It answers a press: it jumps, and the page counts.
    jumps: bool,
    counts: bool,
    /// It is a real button that takes the keyboard.
    button: bool,
    focused: bool,
    gone: bool,
    /// It is taken away after this many hits.
    lives: u32,
    /// After this many hits a window opens over it.
    dialog: Option<(u32, WindowRef)>,
    /// Space does nothing to it.
    deaf: bool,
    /// Where the glass showed it last.
    drawn: (i32, i32),
    /// A button that cannot be undone comes up at this time, in its way.
    erase_at: Option<i64>,
    erase: bool,
    /// Presses that landed on it.
    erased: u32,
    /// Another button of the same name stands elsewhere, and has the focus first.
    twin: bool,
    twin_presses: u32,
}

const ERASE: Rect = Rect {
    left: 120,
    top: 20,
    right: 180,
    bottom: 60,
};
const TWIN: Rect = Rect {
    left: 200,
    top: 120,
    right: 260,
    bottom: 150,
};

impl Game {
    /// Top left corner of the box at `ms`. It turns round at the walls.
    fn at(&self, ms: i64) -> (i32, i32) {
        let fold = |from: i32, v: i32, room: i32| {
            let d = i64::from(from) + i64::from(v) * (ms - self.since) / 1000;
            let d = d.rem_euclid(2 * i64::from(room));
            (if d > i64::from(room) {
                2 * i64::from(room) - d
            } else {
                d
            }) as i32
        };
        (
            12 + fold(self.home.0 - 12, self.speed.0, W - SIZE - 24),
            12 + fold(self.home.1 - 12, self.speed.1, H - SIZE - 24),
        )
    }
}

fn picture(at: Option<(i32, i32)>) -> Image {
    let base = textured(W as u32, H as u32);
    let mut px = base.rgba().to_vec();
    if let Some((x, y)) = at {
        for r in y.max(0)..(y + SIZE).min(H) {
            for c in x.max(0)..(x + SIZE).min(W) {
                let i = ((r * W + c) * 4) as usize;
                px[i..i + 3].copy_from_slice(&[255, 40, 40]);
            }
        }
    }
    Image::new(W as u32, H as u32, px).unwrap()
}

fn tree(g: &Game, shown: (i32, i32)) -> Element {
    let mut root =
        Element::new("root", Role::Window, "Game").at(Rect::from_xywh(10, 10, W - 20, H - 20));
    let mut del =
        Element::new("del", Role::Button, "Delete account").at(Rect::new(250, 20, 310, 60));
    del.affordances.push(Affordance::Invoke);
    root = root.with_child(del);
    if g.counts {
        let t = format!("Hits: {}", g.hits);
        root =
            root.with_child(Element::new("hits", Role::Text, &t).at(Rect::new(20, 150, 90, 166)));
    }
    if g.erase {
        let mut e = Element::new("erase", Role::Button, "Erase everything").at(ERASE);
        e.affordances.push(Affordance::Invoke);
        root = root.with_child(e);
    }
    if g.twin {
        let mut t = Element::new("twin", Role::Button, "Catch me").at(TWIN);
        t.affordances.push(Affordance::Invoke);
        t.focused = !g.focused;
        root = root.with_child(t);
    }
    if g.button && !g.gone {
        let r = Rect::from_xywh(shown.0, shown.1, SIZE, SIZE);
        let mut b = Element::new("catch", Role::Button, "Catch me").at(r);
        b.affordances.push(Affordance::Invoke);
        b.focused = g.focused;
        root = root.with_child(b);
    }
    root
}

fn show(f: &FakeBackend, w: WindowRef, g: &mut Game, ms: i64) {
    let shown = g.at(ms - GLASS_MS);
    g.drawn = shown;
    g.erase = g.erase_at.is_some_and(|t| ms >= t);
    f.set_screen(picture((!g.gone).then_some(shown)));
    f.set_tree(w, tree(g, shown));
    let part = |id: &str| tree(g, shown).children.into_iter().find(|e| e.id.0 == id);
    let twin = part("twin").filter(|_| !g.focused);
    f.set_focused(part("catch").filter(|_| g.focused).or(twin));
    if let Some((_, other)) = g.dialog.filter(|(n, _)| g.hits >= *n) {
        f.set_foreground(Some(other));
    }
}

/// A game in a window, and the picture the model aims on.
fn start(game: Game) -> (Kit, Arc<Mutex<Game>>, WindowRef) {
    let mut kit = Kit::new();
    let w = kit.front("Game", "game.exe", 11);
    let g = Arc::new(Mutex::new(game));
    show(&kit.fake, w, &mut g.lock().unwrap(), 0);
    let (a, b, c) = (g.clone(), g.clone(), g.clone());
    let clock = kit.clock.clone();
    let hit = move |g: &mut Game, ms: i64| {
        g.hits += 1;
        g.gone = g.lives > 0 && g.hits >= g.lives;
        if g.jumps {
            // somewhere else, by the count
            g.home = (
                20 + (g.hits as i32 * 97) % 200,
                20 + (g.hits as i32 * 53) % 100,
            );
            g.since = ms;
        }
    };
    let on_hit = hit;
    kit.fake.set_click_hook(move |_, p| {
        let ms = clock.now().as_millis() as i64 + PRESS_MS;
        let mut g = a.lock().unwrap();
        if g.erase && ERASE.contains(p) {
            g.erased += 1;
        }
        let (x, y) = g.at(ms);
        if !g.gone && Rect::from_xywh(x, y, SIZE, SIZE).contains(p) {
            on_hit(&mut g, ms);
        } else {
            g.misses += 1;
        }
    });
    let clock = kit.clock.clone();
    kit.fake.set_chord_hook(move |_, keys| {
        let mut g = c.lock().unwrap();
        if keys == [Key::Space] && g.twin && !g.focused {
            g.twin_presses += 1;
        }
        if keys == [Key::Space] && g.button && g.focused && !g.deaf {
            hit(&mut g, clock.now().as_millis() as i64);
        }
    });
    let fake = kit.fake.clone();
    kit.computer.clock = Arc::new(Alive {
        clock: kit.clock.clone(),
        fake: kit.fake.clone(),
        tick: Box::new(move |f, ms| {
            let mut g = b.lock().unwrap();
            let focus = |e: &(crate::backend::ElementId, crate::backend::ElementAction)| {
                e.0.0 == "catch" && e.1 == crate::backend::ElementAction::Focus
            };
            g.focused |= g.button && fake.performed().iter().any(focus);
            show(f, w, &mut g, ms);
        }),
    });
    kit.run(json!({"action": "screenshot"})).unwrap();
    (kit, g, w)
}

fn clicks(kit: &Kit) -> Vec<Point> {
    let at = |e: &InputEvent| match e {
        InputEvent::Click { at, .. } => Some(*at),
        _ => None,
    };
    kit.fake.events().iter().filter_map(at).collect()
}

/// A chase of the box, named where the last picture showed it.
fn chase(g: &Mutex<Game>, more: Value) -> Value {
    let (x, y) = g.lock().unwrap().drawn;
    let mut step = json!({"action": "chase", "coordinate": [x + SIZE / 2, y + SIZE / 2]});
    step.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    step
}

fn moving(speed: (i32, i32)) -> Game {
    Game {
        home: (40, 40),
        speed,
        jumps: true,
        counts: true,
        ..Game::default()
    }
}

fn note(r: &super::ManyResult) -> String {
    let failed = r.failure.as_ref().map(|f| f.error.to_string());
    format!("{} {}", r.text, failed.unwrap_or_default())
}

#[test]
fn a_box_that_stands_still_and_jumps_when_hit_is_hit_five_times() {
    let (kit, g, _) = start(moving((0, 0)));
    let r = kit.run(chase(&g, json!({"repeat": 5}))).unwrap();
    assert!(r.failure.is_none(), "{}", note(&r));
    let g = g.lock().unwrap();
    assert_eq!((g.hits, g.misses), (5, 0), "{}", note(&r));
    let said = note(&r);
    assert!(said.contains("5 of 5 answered (with the mouse)"), "{said}");
    assert!(
        said.contains("Hits: 4") && said.contains("Hits: 5"),
        "{said}"
    );
    assert_eq!(r.images.len(), 1);
}

#[test]
fn a_box_that_flies_is_hit_where_it_will_be() {
    for speed in [(120, 0), (300, 140), (-420, 260), (600, -90)] {
        let (kit, g, _) = start(moving(speed));
        let r = kit
            .run(chase(&g, json!({"repeat": 8, "timeout": 20})))
            .unwrap();
        assert!(r.failure.is_none(), "{speed:?}: {}", note(&r));
        let g = g.lock().unwrap();
        assert_eq!(g.hits, 8, "{speed:?}: {}", note(&r));
        assert!(
            g.misses <= 2,
            "{speed:?}: {} misses, {}",
            g.misses,
            note(&r)
        );
        assert!(note(&r).contains("pixels a second"), "{}", note(&r));
    }
}

#[test]
fn where_it_was_is_not_where_it_is() {
    // the same box, pressed where the picture showed it: what a list of clicks does
    let (kit, g, _) = start(moving((300, 140)));
    let (x, y) = g.lock().unwrap().drawn;
    let click = json!({"action": "left_click", "coordinate": [x + 12, y + 12]});
    kit.run(json!({"actions": vec![click; 3]})).unwrap();
    assert!(
        g.lock().unwrap().hits <= 1,
        "only the first, before it got away"
    );
}

#[test]
fn a_page_that_does_not_answer_gets_three_presses_and_no_more() {
    let (kit, g, _) = start(Game {
        home: (40, 40),
        speed: (200, 0),
        ..Game::default()
    });
    let r = kit
        .run(chase(&g, json!({"repeat": 40, "timeout": 40})))
        .unwrap();
    // they landed, the game just does not show it (the first turn at a wall may cost one)
    assert_eq!(clicks(&kit).len(), 40, "{}", note(&r));
    assert!(g.lock().unwrap().misses <= 2, "{}", note(&r));
    assert!(note(&r).contains("showed no answer"), "{}", note(&r));
    // and without a number of its own it stops after three
    let (kit, g, _) = start(Game {
        home: (40, 40),
        ..Game::default()
    });
    let r = kit
        .run(chase(&g, json!({"until": {"text": "You win"}})))
        .unwrap();
    assert_eq!(clicks(&kit).len(), 3, "{}", note(&r));
    assert!(
        note(&r).contains("3 presses without an answer"),
        "{}",
        note(&r)
    );
}

#[test]
fn a_button_that_takes_the_keyboard_is_pressed_with_it_and_the_reply_says_so() {
    let (kit, g, _) = start(Game {
        button: true,
        ..moving((500, 300))
    });
    let r = kit.run(chase(&g, json!({"repeat": 6}))).unwrap();
    assert!(r.failure.is_none(), "{}", note(&r));
    let done = (g.lock().unwrap().hits, clicks(&kit).len());
    assert_eq!(done, (6, 0), "{}", note(&r));
    assert!(note(&r).contains("with the keyboard"), "{}", note(&r));
}

#[test]
fn a_button_that_does_not_hear_the_keyboard_gets_the_mouse_after_two_tries() {
    let (kit, g, _) = start(Game {
        button: true,
        deaf: true,
        ..moving((200, 90))
    });
    let r = kit.run(chase(&g, json!({"repeat": 4}))).unwrap();
    assert!(r.failure.is_none(), "{}", note(&r));
    assert_eq!(g.lock().unwrap().hits, 4, "{}", note(&r));
    let said = note(&r);
    assert!(said.contains("keyboard first, then the mouse"), "{said}");
}

#[test]
fn a_thing_named_by_its_words_is_found_too() {
    let (kit, g, _) = start(Game {
        button: true,
        ..moving((0, 0))
    });
    let r = kit
        .run(json!({"action": "chase", "text": "catch me", "repeat": 2}))
        .unwrap();
    assert_eq!(g.lock().unwrap().hits, 2, "{}", note(&r));
}

#[test]
fn a_button_that_cannot_be_undone_is_never_chased() {
    let (kit, _, _) = start(moving((0, 0)));
    kit.fake.clear_events();
    let r = kit
        .run(json!({"action": "chase", "text": "delete account", "repeat": 3}))
        .unwrap();
    let why = r.failure.unwrap().error.to_string();
    assert!(
        why.contains("chase does not press 'Delete account'"),
        "{why}"
    );
    assert!(
        r.approval.is_none(),
        "a chase is not something to say yes to"
    );
    assert!(kit.fake.events().is_empty(), "{:?}", kit.fake.events());
}

#[test]
fn it_never_presses_another_button_that_cannot_be_undone() {
    // the box flies right through "Delete account"
    let (kit, g, _) = start(Game {
        home: (40, 28),
        ..moving((260, 0))
    });
    let r = kit
        .run(chase(&g, json!({"repeat": 12, "timeout": 30})))
        .unwrap();
    assert_eq!(g.lock().unwrap().hits, 12, "{}", note(&r));
    let danger = Rect::new(250, 20, 310, 60);
    let on_it: Vec<Point> = clicks(&kit)
        .into_iter()
        .filter(|p| danger.contains(*p))
        .collect();
    assert!(on_it.is_empty(), "{on_it:?}");
}

#[test]
fn it_stops_when_the_thing_is_gone_or_until_is_met_or_time_is_up() {
    let (kit, g, _) = start(Game {
        lives: 3,
        ..moving((150, 0))
    });
    let r = kit.run(chase(&g, json!({"repeat": 10}))).unwrap();
    assert_eq!(g.lock().unwrap().hits, 3, "{}", note(&r));
    assert!(note(&r).contains("stopped: it is gone"), "{}", note(&r));

    let (kit, g, _) = start(moving((150, 60)));
    let r = kit
        .run(chase(&g, json!({"until": {"text": "Hits: 4"}})))
        .unwrap();
    assert_eq!(g.lock().unwrap().hits, 4, "{}", note(&r));
    assert!(note(&r).contains("until met"), "{}", note(&r));

    let (kit, g, _) = start(Game {
        jumps: false,
        ..moving((150, 60))
    });
    let t0 = kit.clock.now();
    let r = kit
        .run(chase(&g, json!({"repeat": 100, "timeout": 2})))
        .unwrap();
    let took = (kit.clock.now() - t0).as_secs_f64();
    assert!(
        note(&r).contains("time is up") && took < 4.0,
        "{took}: {}",
        note(&r)
    );
    assert!(g.lock().unwrap().hits >= 3, "{}", note(&r));
}

#[test]
fn nothing_is_sent_when_there_is_nothing_to_chase() {
    let (kit, g, _) = start(moving((0, 0)));
    kit.fake.clear_events();
    let r = kit
        .run(json!({"action": "chase", "coordinate": [200, 120]}))
        .unwrap();
    let why = r.failure.unwrap().error.to_string();
    assert!(why.contains("nothing distinct"), "{why}");
    assert!(kit.fake.events().is_empty());
    // no picture to read the point on
    let kit = Kit::new();
    kit.front("Game", "game.exe", 11);
    let r = kit.run(chase(&g, json!({}))).unwrap();
    let why = r.failure.unwrap().error.to_string();
    assert!(why.contains("take a screenshot first"), "{why}");
    for (bad, part) in [
        (json!({"action": "chase"}), "needs coordinate"),
        (chase(&g, json!({"repeat": 0})), "repeat must be 1 to 100"),
        (chase(&g, json!({"steps": []})), "chase has no 'steps'"),
        (chase(&g, json!({"timeout": 600})), "timeout must be"),
    ] {
        let e = kit.run(bad).unwrap_err().to_string();
        assert!(e.contains(part), "{part}: {e}");
    }
}

#[test]
fn another_window_in_front_ends_it() {
    let (kit, g, _) = start(moving((100, 0)));
    let other = kit.window("Save as", "game.exe", 11, Rect::from_xywh(60, 40, 120, 80));
    g.lock().unwrap().dialog = Some((2, other));
    let r = kit.run(chase(&g, json!({"repeat": 10}))).unwrap();
    assert_eq!(g.lock().unwrap().hits, 2, "{}", note(&r));
    let said = note(&r);
    assert!(said.contains("'Save as' came to the front"), "{said}");
}

// Both outside reviews, 2026-12-17: the press goes ahead of the box, to a point nothing had looked
// at, and the buttons to stay off were read once, when the chase began.
#[test]
fn a_button_that_cannot_be_undone_and_came_up_later_is_stayed_off_too() {
    // a box that goes on flying through the button's place after each hit
    let (kit, g, _) = start(Game {
        home: (40, 28),
        speed: (260, 0),
        counts: true,
        ..Game::default()
    });
    g.lock().unwrap().erase_at = Some(kit.clock.now().as_millis() as i64 + 60);
    let r = kit
        .run(chase(&g, json!({"repeat": 12, "timeout": 30})))
        .unwrap();
    let g = g.lock().unwrap();
    assert!(g.erase, "it came up while the chase ran");
    assert_eq!(g.erased, 0, "{}", note(&r));
    assert!(g.hits >= 6, "{}", note(&r));
}

// GPT review, 2026-12-17: two buttons of one name; the key went to the one that had the focus.
#[test]
fn the_keyboard_goes_to_the_thing_itself_not_to_a_namesake_that_has_the_focus() {
    let (kit, g, _) = start(Game {
        button: true,
        twin: true,
        ..moving((0, 0))
    });
    let r = kit
        .run(
            json!({"action": "chase", "text": "catch me", "region": [0, 0, 190, 115], "repeat": 2}),
        )
        .unwrap();
    let g = g.lock().unwrap();
    assert_eq!((g.twin_presses, g.hits), (0, 2), "{}", note(&r));
}
