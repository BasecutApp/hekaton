//! `ask_first`: the owner wants to see every press that is hard to take back before it happens.
//!
//! The irreversible-button guard ([`super::guard`]) only looks under `only_apps`, and the open
//! profile switches it off. This setting (`HEKATON_ASK_FIRST=1`, for a program that can put a question
//! in front of the person) works in every profile and cannot be turned on or off by a call. It looks
//! at the button at the moment of each press, whatever step caused it: a click by place, by text or by
//! number, a click inside a loop, and Enter on a button that has the focus. 2026-12-17: a voice
//! front end checked names before the list of steps started, so it saw the screen as it was then, only
//! the first 6 clicks, and no keys. "Can you click and roll?" ended on a real Enroll button.

use std::sync::LazyLock;

use regex::{Regex, RegexBuilder};
use serde_json::Value;

use super::{Args, Ctx, StepError, StepResult};
use crate::approval::{Kind, Need};
use crate::backend::{Element, Point, Rect, Role};
use crate::textutil::py_repr;

/// Names that mean "this cannot simply be undone". They count at the start of a name only: "Enroll"
/// and "Yes, delete it" ask, "How to enroll" does not.
static RISKY: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"^\W*(?:(?:yes|ok|okay)\b\W*)?(?:send|delete|erase|buy|purchase|pay|donate|post|publish|submit|place (?:your |my )?order|order now|checkout|check out|transfer|empty (?:trash|recycle bin|bin)|discard|uninstall|(?:un|dis)?enroll?|(?:un|de)?register|drop|swap|withdraw|confirm|finish|complete (?:purchase|order|enrollment|registration)|always allow|authorize|grant access)\b",
    )
    .case_insensitive(true)
    .build()
    .expect("RISKY")
});

/// A drop-down is a list, not a goodbye.
static DROP_DOWN: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(r"^\W*drop\W?downs?\b")
        .case_insensitive(true)
        .build()
        .expect("DROP_DOWN")
});

/// A box where Enter sends what was written to somebody.
static MESSAGE_BOX: LazyLock<Regex> = LazyLock::new(|| {
    RegexBuilder::new(
        r"^\W*(?:(?:type|write|add|send|enter)\b.{0,12}?\b)?(?:message|reply|comment)\b",
    )
    .case_insensitive(true)
    .build()
    .expect("MESSAGE_BOX")
});

/// Longer names are sentences, not buttons.
const NAME_MAX: usize = 60;

/// Is a press on something with this name one to ask about?
pub(crate) fn risky(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && name.chars().count() <= NAME_MAX
        && RISKY.is_match(name)
        && !DROP_DOWN.is_match(name)
}

pub(crate) fn pressable(role: &Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::SplitButton
            | Role::Hyperlink
            | Role::MenuItem
            | Role::ListItem
            | Role::CheckBox
            | Role::RadioButton
            | Role::TabItem
    )
}

impl Ctx<'_> {
    /// Before a press at `p`. `own` is the name and place of the control a step chose itself (`press`
    /// by number), for when something else lies over it.
    pub(crate) fn ask_about_press(
        &self,
        p: Point,
        args: &Args,
        own: Option<(&str, Option<Rect>)>,
    ) -> StepResult<()> {
        if !self.o.ask_first {
            return Ok(());
        }
        let found = own
            .filter(|(name, _)| risky(name))
            .map(|(name, rect)| (name.to_string(), rect))
            .or_else(|| self.risky_at(p))
            // a program that does not name its buttons: the words the step looked for are the name
            .or_else(|| {
                let text = args.get("text").and_then(Value::as_str)?;
                let by_text = args.get("action").and_then(Value::as_str) == Some("click_text");
                (by_text && risky(text)).then(|| (text.trim().to_string(), None))
            });
        let Some((name, rect)) = found else {
            return Ok(());
        };
        let verb = match args.get("action").and_then(Value::as_str) {
            Some("double_click") => "Double-click",
            _ => "Click",
        };
        self.ask(
            &name,
            verb,
            rect,
            self.be().window_at_point(p).ok().flatten(),
        )
    }

    /// Before Enter, Space or a send shortcut goes to whatever has the focus.
    pub(crate) fn ask_about_keys(&self, combo: &str) -> StepResult<()> {
        if !self.o.ask_first {
            return Ok(());
        }
        let key = match combo {
            "enter" | "return" | "\n" => "Enter",
            "space" => "Space",
            "ctrl+enter" | "ctrl+return" | "cmd+enter" | "cmd+return" => "Ctrl+Enter",
            _ => return Ok(()),
        };
        let window = self.be().foreground_window().ok().flatten();
        let at = self.be().focused_element().ok().flatten();
        let (name, rect) = at.as_ref().map_or((String::new(), None), |e| {
            (e.name.trim().to_string(), e.rect)
        });
        let sends = key == "Ctrl+Enter" // sends in nearly every mail and chat program
            || at.as_ref().is_some_and(|e| pressable(&e.role) && risky(&name))
            || (key == "Enter"
                && at.as_ref().is_some_and(|e| e.role == Role::Edit)
                && MESSAGE_BOX.is_match(&name));
        if !sends {
            return Ok(());
        }
        if name.is_empty() {
            return self.ask(key, "Press", rect, window);
        }
        self.ask(&name, &format!("Press {key} in"), rect, window)
    }

    /// The risky thing at a point: what is there, or the button around it (the point is often on the
    /// icon or the text inside).
    fn risky_at(&self, p: Point) -> Option<(String, Option<Rect>)> {
        let look = || self.be().element_at(p, 3, super::secs(0.35)).ok().flatten();
        let mut hit = look();
        if hit.as_ref().is_none_or(|h| asleep(&h.element)) && self.wake_names_at(p) {
            hit = look();
        }
        let hit = hit?;
        std::iter::once(&hit.element)
            .chain(hit.ancestors.iter().filter(|e| pressable(&e.role)))
            .find(|e| risky(&e.name))
            .map(|e| (e.name.trim().to_string(), e.rect))
    }

    /// A browser starts to name what is on a page only after something has asked it to. Ask once per
    /// window and wait a moment for the first names. True when it is worth looking again.
    fn wake_names_at(&self, p: Point) -> bool {
        let Some(w) = self
            .be()
            .window_at_point(p)
            .ok()
            .flatten()
            .map(|w| self.root_of(w))
        else {
            return false;
        };
        if !self.is_browser(w) || !self.c.mem().woken.insert(w) {
            return false;
        }
        let _ = self.do_snapshot(Some(&w.spec()), 1, "", false, true, true);
        self.poll(
            || {
                let hit = self
                    .be()
                    .element_at(p, 0, super::secs(0.35))
                    .ok()
                    .flatten()?;
                (!asleep(&hit.element)).then_some(())
            },
            0.6,
            0.05,
        );
        true
    }

    /// Put the press to the person, or let it pass when they already said yes to exactly this one.
    fn ask(
        &self,
        name: &str,
        verb: &str,
        rect: Option<Rect>,
        window: Option<crate::backend::WindowRef>,
    ) -> StepResult<()> {
        let reason = format!(
            "refused: {} is hard to take back, so the person is asked first; nothing was pressed",
            py_repr(name)
        );
        let mut need = Need::new(Kind::IrreversibleButton, name, "", reason.as_str());
        need.action = format!("{verb} \"{}\"", crate::approval::shown(name));
        need.rect = rect.filter(|r| !r.is_empty());
        if let Some(app) = window
            .and_then(|w| self.info(self.root_of(w)))
            .map(|i| i.app)
            .filter(|a| !a.is_empty())
        {
            need.place = format!("in {app}");
        }
        if self.o.approval.granted.as_deref() == Some(need.key().as_str()) {
            return Ok(());
        }
        if self.o.approval.active() {
            self.o.approval.note(need);
        }
        Err(StepError::target(reason))
    }
}

/// What a browser answers for any point of a page it has not started to describe.
fn asleep(e: &Element) -> bool {
    matches!(e.role, Role::Window | Role::Pane | Role::Document) || e.name.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_ask_and_names_that_do_not() {
        for name in [
            "Enroll",
            "enroll in class",
            "Drop",
            "Drop selected classes",
            "Swap",
            "Withdraw",
            "Register",
            "Unenroll",
            "Confirm",
            "Finish Enrolling",
            "Submit",
            "Send",
            "Yes, delete it",
            "Place your order",
            "Pay now",
            "Check out",
            "Empty Recycle Bin",
            "Confirm and pay",
        ] {
            assert!(risky(name), "{name}");
        }
        for name in [
            "",
            "Cancel",
            "How to enroll",
            "Drop-down list",
            "dropdown",
            "Dropbox",
            "Sender",
            "Shopping Cart",
            "Search for classes",
            "Payments",
            "Finished tasks",
            "Registered: 2",
            "Confirmation number",
            "Post a picture of something long enough that nobody would put it on a button",
        ] {
            assert!(!risky(name), "{name}");
        }
        for name in [
            "Message",
            "Message #general",
            "Type a message",
            "Write a reply...",
            "Add a comment",
        ] {
            assert!(MESSAGE_BOX.is_match(name), "{name}");
        }
        for name in ["Search messages", "Subject", "Search", "To"] {
            assert!(!MESSAGE_BOX.is_match(name), "{name}");
        }
    }

    use serde_json::json;

    use crate::backend::fake::InputEvent;
    use crate::env::MapEnv;
    use crate::orchestrate::ToolOutcome;
    use crate::orchestrate::testkit::Kit;

    /// Enroll at (20,20)-(60,40), Cancel at (100,20)-(160,40), a message box at (20,60)-(160,80).
    fn kit(profile: &str) -> Kit {
        let kit = Kit::with_env(MapEnv::new().with("HEKATON_SAFETY_PROFILE", profile));
        let w = kit.front("Cart", "app.exe", 11);
        let icon = Element::new("i", Role::Text, "").at(Rect::new(22, 22, 30, 30));
        kit.fake.set_tree(
            w,
            Element::new("root", Role::Window, "Cart")
                .with_child(
                    Element::new("e", Role::Button, "Enroll")
                        .at(Rect::new(20, 20, 60, 40))
                        .with_child(icon),
                )
                .with_child(
                    Element::new("c", Role::Button, "Cancel").at(Rect::new(100, 20, 160, 40)),
                )
                .with_child(
                    Element::new("m", Role::Edit, "Type a message").at(Rect::new(20, 60, 160, 80)),
                ),
        );
        kit
    }

    fn call(kit: &Kit, mut v: Value) -> ToolOutcome {
        v["ask_first"] = json!(true);
        v["scope"] = json!(false);
        kit.computer.execute(&v, &kit.who)
    }

    fn clicks(kit: &Kit) -> usize {
        kit.fake
            .events()
            .iter()
            .filter(|e| matches!(e, InputEvent::Click { .. }))
            .count()
    }

    #[test]
    fn it_asks_in_the_open_profile_and_says_which_button_and_where() {
        let kit = kit("open");
        let click = json!({"action": "left_click", "coordinate": [50, 30], "approvable": "card"});
        let out = call(&kit, click.clone());
        assert!(!out.ok, "{out:?}");
        assert_eq!(clicks(&kit), 0);
        let offer = out.offer.expect("a question");
        assert_eq!(offer.name, "Enroll");
        assert_eq!(offer.rect, Some(Rect::new(20, 20, 60, 40)));
        assert!(
            offer.summary.starts_with("Click \"Enroll\""),
            "{}",
            offer.summary
        );
        // yes: exactly this press goes ahead, once
        let mut yes = click;
        yes["approval_token"] = json!(offer.token);
        let done = call(&kit, yes.clone());
        assert!(done.ok, "{done:?}");
        assert_eq!(clicks(&kit), 1);
        assert!(!call(&kit, yes).ok, "a yes works once");
        assert_eq!(clicks(&kit), 1);
    }

    #[test]
    fn the_seventh_click_of_a_list_asks_too_and_the_first_six_are_done() {
        let kit = kit("open");
        let at = |n: i32| json!({"action": "left_click", "coordinate": [130 + n % 2 * 20, 30]});
        let mut steps: Vec<Value> = (0..6).map(at).collect();
        steps.push(json!({"action": "left_click", "coordinate": [25, 25]})); // on the icon inside it
        let out = call(&kit, json!({"actions": steps, "approvable": "card"}));
        let offer = out.offer.expect("a question");
        assert_eq!((offer.step, offer.name.as_str()), (7, "Enroll"));
        assert_eq!(clicks(&kit), 6);
    }

    #[test]
    fn enter_on_the_button_and_enter_in_a_message_ask_but_other_keys_do_not() {
        let kit = kit("open");
        let focus = |role, name: &str| {
            kit.fake.set_focused(Some(
                Element::new("f", role, name).at(Rect::new(20, 20, 60, 40)),
            ));
        };
        let press = |v: Value| call(&kit, v).offer.map(|o| o.summary);
        focus(Role::Button, "Enroll");
        let asked = press(json!({"action": "key", "text": "Return", "approvable": "card"}));
        assert!(asked.is_some_and(|s| s.contains("Enroll")));
        assert!(press(json!({"action": "key", "text": "space", "approvable": "card"})).is_some());
        assert_eq!(
            press(json!({"action": "key", "text": "Tab", "approvable": "card"})),
            None
        );
        focus(Role::Edit, "Type a message");
        assert_eq!(
            press(json!({"action": "type", "text": "hi", "approvable": "card"})),
            None
        );
        assert!(press(json!({"action": "type", "text": "hi\n", "approvable": "card"})).is_some());
        assert!(
            press(json!({"action": "key", "text": "ctrl+enter", "approvable": "card"})).is_some()
        );
        focus(Role::Edit, "Search");
        assert_eq!(
            press(json!({"action": "key", "text": "Return", "approvable": "card"})),
            None
        );
        assert_eq!(
            press(json!({"action": "type", "text": "cats\n", "approvable": "card"})),
            None
        );
    }

    #[test]
    fn a_call_cannot_turn_it_off_and_without_anyone_to_ask_it_refuses() {
        let kit = kit("open");
        let out = call(
            &kit,
            json!({"action": "left_click", "coordinate": [50, 30], "allow_irreversible": true, "allow_destructive": true}),
        );
        assert!(!out.ok);
        assert!(out.offer.is_none());
        assert_eq!(clicks(&kit), 0);
        // and with the setting off nothing changes: the open profile clicks
        let free = kit.computer.execute(
            &json!({"action": "left_click", "coordinate": [50, 30], "scope": false}),
            &kit.who,
        );
        assert!(free.ok, "{free:?}");
        assert_eq!(clicks(&kit), 1);
    }

    #[test]
    fn a_reply_says_where_its_picture_is_on_the_screen() {
        let kit = kit("open");
        let out = call(&kit, json!({"action": "cursor_position"}));
        let f = out.frame.expect("a frame");
        let scale = f["scale"].as_f64().unwrap();
        assert!(scale > 0.0 && scale <= 1.0, "{f}");
        assert!(
            f["width"].as_i64().unwrap() > 0 && f["left"].is_i64(),
            "{f}"
        );
    }
}
