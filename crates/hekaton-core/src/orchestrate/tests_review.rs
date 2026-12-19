//! Outside review of the one-build branch (hk-review, 2026-12-18). Each test shows a way a press
//! that ask-first should put to the person goes out without a question. They fail on 8868620; a fix
//! makes them pass. See `C:/Users/ikill/tools/hekaton-reports/hk-review.md`.

use serde_json::{Value, json};

use super::ToolOutcome;
use super::testkit::Kit;
use crate::backend::fake::{InputEvent, Live};
use crate::backend::{Element, Rect, Role};
use crate::destructive::Policy;
use crate::env::MapEnv;
use crate::keys::Key;

/// An "Enroll" button and a chat box with no accessibility value (a web chat's editable div).
fn kit() -> Kit {
    let kit = Kit::with_env(MapEnv::new().with("HEKATON_SAFETY_PROFILE", "open"));
    let w = kit.front("Chat", "app.exe", 11);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Chat")
            .with_child(Element::new("e", Role::Button, "Enroll").at(Rect::new(20, 20, 60, 40)))
            .with_child(
                Element::new("m", Role::Edit, "Type a message").at(Rect::new(20, 60, 160, 80)),
            ),
    );
    kit
}

fn call(kit: &Kit, mut v: Value) -> ToolOutcome {
    v["ask_first"] = json!(true);
    v["scope"] = json!(false);
    v["approvable"] = json!("card");
    kit.computer.execute(&v, &kit.who)
}

fn enters(kit: &Kit) -> usize {
    kit.fake
        .events()
        .iter()
        .filter(|e| **e == InputEvent::KeyDown(Key::Enter))
        .count()
}

/// `hold_key` goes down the keyboard path's last branch, which never calls `ask_about_keys`.
/// Holding Enter on a focused Send or Enroll button presses it (and auto-repeats).
#[test]
fn hold_key_enter_on_a_risky_button_is_asked_about() {
    let kit = kit();
    kit.fake.set_focused(Some(
        Element::new("e", Role::Button, "Enroll").at(Rect::new(20, 20, 60, 40)),
    ));
    let out = call(
        &kit,
        json!({"action": "hold_key", "text": "enter", "duration": 0.05}),
    );
    assert_eq!(enters(&kit), 0, "Enter went out with no question: {out:?}");
}

/// `asked_key` matches the normalised text, not the keys it stands for. "command" is an alias for
/// Ctrl on Windows (and Cmd on a Mac), so "command+enter" sends Ctrl+Enter without a question.
#[test]
fn a_send_chord_spelled_with_an_alias_is_asked_about() {
    let kit = kit();
    kit.fake.set_focused(Some(
        Element::new("m", Role::Edit, "Type a message").at(Rect::new(20, 60, 160, 80)),
    ));
    let out = call(&kit, json!({"action": "key", "text": "command+enter"}));
    assert_eq!(
        enters(&kit),
        0,
        "Ctrl+Enter went out with no question: {out:?}"
    );
}

/// `fill` types a value through `type_text`, not `type_asking`; `type_text` turns a trailing
/// newline into a real Enter. In a chat box with no value route that sends the message.
#[test]
fn fill_with_a_trailing_newline_in_a_message_box_is_asked_about() {
    let kit = kit();
    kit.fake.set_live(Live {
        press: true,
        click: true,
        set_value: true,
        typing: true,
    });
    kit.fake.set_focused(Some(
        Element::new("m", Role::Edit, "Type a message").at(Rect::new(20, 60, 160, 80)),
    ));
    let out = call(
        &kit,
        json!({"action": "fill", "params": {"Type a message": "see you at 5\n"}}),
    );
    assert_eq!(
        enters(&kit),
        0,
        "the message was sent with no question: {out:?}"
    );
}

/// The typed-text guard refuses `hekaton approve CODE` (a model approving its own step) but not
/// the other owner-only commands. Typed into a fresh terminal through Hekaton, `hekaton setup` runs
/// at a real console (stdin is a terminal), so the model can answer "work on its own" and turn
/// ask-first off; `hekaton unlock` lifts the game lock. Editing config.json does the same.
#[test]
fn typing_an_owner_only_hekaton_command_into_a_terminal_is_refused() {
    for text in [
        "hekaton setup\n",
        "hekaton unlock\n",
        "hekaton.exe setup",
        "notepad %LOCALAPPDATA%\\hekaton\\config.json\n",
        "notepad %LOCALAPPDATA%\\hekaton-talk\\settings.json\n",
        "& $h setup\n",
        "\"$H\" unlock",
    ] {
        assert!(
            Policy::REFUSE.check_text(text, "the text to type").is_err(),
            "{text:?} is not refused"
        );
    }
}

/// `hear` dropped every sentence while Hekaton spoke, the lone "stop" too: the ear's only stop was
/// lost for as long as a `say` line played (fixed on this branch: a stop goes through).
#[test]
fn a_spoken_stop_pauses_even_while_hekaton_speaks() {
    let kit = Kit::new();
    kit.fake.set_speaking(true);
    assert_eq!(kit.computer.hear("done", "Stop!").as_deref(), Ok("paused"));
    assert!(kit.computer.pause_flag().is_paused());
    // the stop also silenced it; speaking again, its own voice is still not the person's words
    kit.fake.set_speaking(true);
    assert_eq!(
        kit.computer.hear("done", "Done, it is Denver.").as_deref(),
        Ok("ignored: Hekaton is speaking")
    );
}

/// A spoken "go on" lifts only the pause a spoken "stop" made. Sound from the speakers (a video, a
/// call) saying "go on" must not undo the stop key or a hand-back (hk-review 9).
#[test]
fn a_spoken_go_on_lifts_only_a_spoken_stop() {
    let kit = Kit::new();
    assert_eq!(kit.computer.hear("done", "Stop!").as_deref(), Ok("paused"));
    assert_eq!(
        kit.computer.hear("done", "Go on.").as_deref(),
        Ok("resumed")
    );
    assert!(!kit.computer.pause_flag().is_paused());
    // the stop key, a hand-back or `hekaton pause`
    kit.computer.pause_flag().set(true);
    let said = kit.computer.hear("done", "Go on.").unwrap();
    assert!(said.starts_with("kept paused"), "{said}");
    assert!(kit.computer.pause_flag().is_paused());
    // a spoken stop on top of it, then go on: the person's own stop is the newest
    assert_eq!(kit.computer.hear("done", "Stop!").as_deref(), Ok("paused"));
    assert_eq!(
        kit.computer.hear("done", "Go on.").as_deref(),
        Ok("resumed")
    );
}

/// `fill` on a checkbox asks by the control's own name, as `press` does, also with no place on
/// screen (hk-review 18).
#[test]
fn fill_asks_about_a_risky_checkbox_by_its_own_name() {
    let kit = Kit::with_env(MapEnv::new().with("HEKATON_SAFETY_PROFILE", "open"));
    let w = kit.front("Account", "app.exe", 11);
    let mut boxed = Element::new("c", Role::CheckBox, "Delete my account");
    boxed.state.toggle = Some(crate::backend::Toggle::Off);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Account").with_child(boxed),
    );
    let out = call(
        &kit,
        json!({"action": "fill", "params": {"Delete my account": true}}),
    );
    let said = out.error.unwrap_or_default();
    assert!(
        said.contains("the person is asked first") && said.contains("nothing was pressed"),
        "{said}"
    );
}
