//! `fill`: a form in one call, on the fake desktop. The page is shaped like `bench/h2h/qa_server.py`
//! `/form`: labels are the accessible names a browser gives the inputs, the plan is a group of
//! radios, the add-ons a group of checkboxes, selects hold their options as list items.

use serde_json::json;

use super::StepError;
use super::fill::{Attempt, Verdict};
use super::testkit::Kit;
use crate::backend::fake::{InputEvent, Live};
use crate::backend::{
    Affordance, BackendError, Element, ElementAction, ElementId, Rect, Role, Toggle, WindowRef,
};
use crate::keys::Key;
use std::cell::Cell;

const STATES: [&str; 8] = [
    "Alabama",
    "Alaska",
    "Nebraska",
    "Nevada",
    "New Jersey",
    "Texas",
    "Utah",
    "Wyoming",
];

fn rect(n: i32) -> Rect {
    Rect::new(10, 4 + n * 12, 200, 14 + n * 12)
}

fn edit(id: &str, name: &str, n: i32, value: &str) -> Element {
    let mut e = Element::new(id, Role::Edit, name).at(rect(n)).valued(value);
    e.affordances.push(Affordance::Value);
    e
}

fn select(id: &str, name: &str, n: i32, options: &[&str]) -> Element {
    let mut c = Element::new(id, Role::ComboBox, name)
        .at(rect(n))
        .valued("Choose...");
    for (i, o) in options.iter().enumerate() {
        let mut item = Element::new(&format!("{id}-{i}"), Role::ListItem, o).at(rect(n));
        item.affordances.push(Affordance::Select);
        c = c.with_child(item);
    }
    c
}

fn radio(id: &str, name: &str, n: i32) -> Element {
    let mut e = Element::new(id, Role::RadioButton, name).at(rect(n));
    e.affordances.push(Affordance::Select);
    e
}

fn check(id: &str, name: &str, n: i32) -> Element {
    let mut e = Element::new(id, Role::CheckBox, name).at(rect(n));
    e.affordances.push(Affordance::Toggle);
    e.state.toggle = Some(Toggle::Off);
    e
}

/// The 12 fields of the sign-up form, each with a label text before it as a browser draws it.
fn form_tree() -> Element {
    let mut submit = Element::new("submit", Role::Button, "Submit sign-up").at(rect(20));
    submit.affordances.push(Affordance::Invoke);
    let mut root = Element::new("root", Role::Window, "Fleet sign-up");
    let mut n = 0;
    let mut add = |root: Element, e: Element| {
        n += 1;
        root.with_child(e)
    };
    for (label, e) in [
        ("Full name", edit("name", "Full name", 1, "")),
        ("Email", edit("email", "Email", 2, "")),
        ("Phone", edit("phone", "Phone", 3, "")),
        ("Company", edit("company", "Company", 4, "")),
    ] {
        root = add(
            root,
            Element::new(&format!("l-{label}"), Role::Text, label).at(rect(0)),
        );
        root = add(root, e);
    }
    root = add(root, Element::new("l-role", Role::Text, "Role").at(rect(0)));
    root = add(
        root,
        select(
            "role",
            "Role",
            5,
            &["Dispatcher", "Driver", "Manager", "Owner"],
        ),
    );
    root = add(root, edit("fleet", "Fleet size", 6, ""));
    root = add(root, edit("start", "Start date", 7, "mm/dd/yyyy"));
    root = add(
        root,
        Element::new("plan", Role::Pane, "Plan")
            .at(rect(8))
            .with_child(radio("plan-basic", "Basic", 8))
            .with_child(radio("plan-pro", "Pro", 9))
            .with_child(radio("plan-ent", "Enterprise", 10)),
    );
    root = add(
        root,
        Element::new("addons", Role::Pane, "Add-ons")
            .at(rect(11))
            .with_child(check("airport", "Airport", 11))
            .with_child(check("wheelchair", "Wheelchair", 12))
            .with_child(check("parcel", "Parcel", 13)),
    );
    root = add(root, select("state", "State", 14, &STATES));
    root = add(root, edit("notes", "Notes", 15, ""));
    root = add(root, check("agree", "I agree to the terms", 16));
    add(root, submit)
}

fn form(kit: &Kit) -> WindowRef {
    let w = kit.front("Fleet sign-up", "brave.exe", 77);
    kit.fake.set_tree(w, form_tree());
    kit.fake.set_live(Live {
        press: true,
        click: true,
        set_value: true,
        typing: true,
    });
    w
}

fn el(kit: &Kit, id: &str) -> Element {
    crate::backend::Backend::element(&*kit.fake, &ElementId(id.into())).expect("element")
}

fn fill(kit: &Kit, params: serde_json::Value) -> Result<String, StepError> {
    kit.step(json!({"action": "fill", "params": params}))
        .map(|(note, _)| note)
}

fn only_keys_and_types(kit: &Kit) -> bool {
    kit.fake
        .events()
        .iter()
        .all(|e| !matches!(e, InputEvent::Click { .. }))
}

#[test]
fn every_kind_of_field_is_set_in_one_call_through_accessibility() {
    let kit = Kit::new();
    form(&kit);
    let note = fill(
        &kit,
        json!({
            "Full name": "Ada Lovelace",
            "Email": "ada@example.org",
            "Phone": "555-0100",
            "Company": "Acme",
            "Role": "Driver",
            "Fleet size": 12,
            "Start date": "2027-01-15",
            "Plan": "Pro",
            "Wheelchair": true,
            "Airport": true,
            "State": "Texas",
            "Notes": "line one\nline two",
            "I agree to the terms": true
        }),
    )
    .unwrap();
    assert_eq!(note.matches("(accessibility)").count(), 13, "{note}");
    assert!(!note.contains("failed"), "{note}");
    assert!(note.starts_with(
        "Full name: set \"Ada Lovelace\" (accessibility)
"
    ));
    assert!(note.contains(
        "
Role: chose \"Driver\" (accessibility)
"
    ));
    assert!(note.contains(
        "
Fleet size: set \"12\" (accessibility)
"
    ));
    assert!(note.contains(
        "
Plan: chose \"Pro\" (accessibility)
"
    ));
    assert!(note.contains(
        "
Wheelchair: checked (accessibility)
"
    ));
    assert!(note.ends_with(
        "
I agree to the terms: checked (accessibility)"
    ));
    assert_eq!(el(&kit, "name").value.as_deref(), Some("Ada Lovelace"));
    assert_eq!(el(&kit, "role").value.as_deref(), Some("Driver"));
    assert_eq!(el(&kit, "state").value.as_deref(), Some("Texas"));
    assert_eq!(el(&kit, "start").value.as_deref(), Some("2027-01-15"));
    assert!(el(&kit, "plan-pro").state.selected);
    assert!(!el(&kit, "plan-basic").state.selected);
    assert_eq!(el(&kit, "wheelchair").state.toggle, Some(Toggle::On));
    assert_eq!(el(&kit, "parcel").state.toggle, Some(Toggle::Off));
    assert_eq!(el(&kit, "agree").state.toggle, Some(Toggle::On));
    assert!(kit.fake.events().is_empty(), "no mouse, no keys");
    assert!(
        !kit.fake.performed().iter().any(|(id, _)| id.0 == "submit"),
        "fill never presses submit"
    );
}

#[test]
fn a_radio_can_be_named_by_its_own_label_and_a_checkbox_cleared() {
    let kit = Kit::new();
    form(&kit);
    fill(&kit, json!({"Airport": true})).unwrap();
    let note = fill(&kit, json!({"Enterprise": true, "Airport": false})).unwrap();
    assert_eq!(
        note,
        "Enterprise: chose \"Enterprise\" (accessibility)\nAirport: unchecked (accessibility)"
    );
    assert!(el(&kit, "plan-ent").state.selected);
    assert_eq!(el(&kit, "airport").state.toggle, Some(Toggle::Off));
    // already in the wanted state: nothing pressed
    let before = kit.fake.performed().len();
    let note = fill(&kit, json!({"Airport": false, "Enterprise": true})).unwrap();
    assert_eq!(
        note,
        "Airport: already unchecked\nEnterprise: already chosen \"Enterprise\""
    );
    assert_eq!(kit.fake.performed().len(), before);
}

#[test]
fn a_checkbox_group_label_with_an_option_name_checks_that_box() {
    let kit = Kit::new();
    form(&kit);
    let note = fill(&kit, json!({"Add-ons": "Parcel"})).unwrap();
    assert_eq!(note, "Add-ons: checked (accessibility)");
    assert_eq!(el(&kit, "parcel").state.toggle, Some(Toggle::On));
}

#[test]
fn a_date_that_does_not_stick_is_typed_in_the_order_the_field_shows() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_live(Live {
        press: true,
        click: true,
        set_value: false, // the app says yes and keeps the old value
        typing: true,
    });
    let note = fill(&kit, json!({"Start date": "2027-01-15"})).unwrap();
    assert_eq!(note, "Start date: typed \"2027-01-15\"");
    assert_eq!(el(&kit, "start").value.as_deref(), Some("01/15/2027"));
}

#[test]
fn a_field_with_no_value_route_is_clicked_into_and_typed() {
    let kit = Kit::new();
    let w = form(&kit);
    let mut tree = form_tree();
    // the name box exposes no value pattern
    tree.children
        .iter_mut()
        .find(|c| c.id.0 == "name")
        .unwrap()
        .affordances
        .clear();
    kit.fake.set_tree(w, tree);
    let note = fill(&kit, json!({"Full name": "Ada Lovelace"})).unwrap();
    assert_eq!(note, "Full name: typed \"Ada Lovelace\"");
    assert_eq!(el(&kit, "name").value.as_deref(), Some("Ada Lovelace"));
    let ev = kit.fake.events();
    assert!(
        ev.contains(&InputEvent::KeyDown(Key::Ctrl))
            || ev.contains(&InputEvent::KeyDown(Key::Meta)),
        "select-all first: {ev:?}"
    );
}

#[test]
fn a_checkbox_whose_press_does_nothing_is_reached_with_the_keyboard() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_live(Live {
        press: false, // Press returns true and changes nothing
        click: true,
        set_value: true,
        typing: true,
    });
    let note = fill(&kit, json!({"Parcel": true})).unwrap();
    // focus + Space: the live fake flips it on Space
    assert_eq!(note, "Parcel: checked (keys)");
    assert_eq!(el(&kit, "parcel").state.toggle, Some(Toggle::On));
    assert!(only_keys_and_types(&kit));
}

#[test]
fn a_select_whose_option_press_does_nothing_is_typed() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_live(Live {
        press: false,
        click: true,
        set_value: true,
        typing: true,
    });
    let note = fill(&kit, json!({"State": "Utah"})).unwrap();
    assert_eq!(note, "State: chose \"Utah\" (typed)");
    assert_eq!(el(&kit, "state").value.as_deref(), Some("Utah"));
}

#[test]
fn a_missing_option_names_the_closest_and_the_other_fields_still_go_in() {
    let kit = Kit::new();
    form(&kit);
    let note = fill(
        &kit,
        json!({"Full name": "Ada", "State": "Nebraska2", "Role": "Narnia", "Phone": "1"}),
    )
    .unwrap();
    let lines: Vec<&str> = note.lines().collect();
    assert_eq!(lines[0], "Full name: set \"Ada\" (accessibility)");
    assert!(
        lines[1].starts_with("State: failed, no option \"Nebraska2\" (closest: Nebraska"),
        "{note}"
    );
    assert!(
        lines[2].starts_with("Role: failed, no option \"Narnia\" (closest: "),
        "{note}"
    );
    assert_eq!(lines[3], "Phone: set \"1\" (accessibility)");
    assert_eq!(el(&kit, "phone").value.as_deref(), Some("1"));
    assert_eq!(el(&kit, "state").value.as_deref(), Some("Choose..."));
}

#[test]
fn a_missing_field_fails_alone_and_the_call_fails_only_when_nothing_was_set() {
    let kit = Kit::new();
    form(&kit);
    let note = fill(&kit, json!({"Shoe size": "9", "Email": "a@b.co"})).unwrap();
    assert!(
        note.starts_with("Shoe size: failed, no field named \"Shoe size\" (fields here: Full name"),
        "{note}"
    );
    assert!(
        note.ends_with("Email: set \"a@b.co\" (accessibility)"),
        "{note}"
    );
    let err = fill(&kit, json!({"Shoe size": "9"})).unwrap_err();
    assert!(
        err.message().contains("Shoe size: failed"),
        "{}",
        err.message()
    );
    assert!(kit.fake.performed().iter().all(|(id, _)| id.0 != "shoe"));
}

#[test]
fn a_radio_group_option_that_does_not_exist_is_a_failed_line() {
    let kit = Kit::new();
    form(&kit);
    let err = fill(&kit, json!({"Plan": "Gold"})).unwrap_err();
    assert!(
        err.message()
            .starts_with("Plan: failed, no option \"Gold\" (closest: "),
        "{}",
        err.message()
    );
    assert!(!el(&kit, "plan-pro").state.selected);
}

#[test]
fn read_only_refuses_fill_and_changes_nothing() {
    let kit = Kit::new();
    form(&kit);
    let ctx = kit.ctx(json!({"read_only": true}));
    let err = ctx
        .run(&Kit::args(
            json!({"action": "fill", "params": {"Full name": "x"}}),
        ))
        .unwrap_err();
    assert!(err.message().contains("read_only"), "{}", err.message());
    assert_eq!(el(&kit, "name").value.as_deref(), Some(""));
    assert!(kit.fake.performed().is_empty());
}

#[test]
fn an_app_outside_only_apps_is_refused() {
    let kit = Kit::new();
    form(&kit);
    let err = kit
        .step_only(
            &["notepad.exe"],
            json!({"action": "fill", "params": {"Full name": "x"}}),
        )
        .unwrap_err();
    assert!(err.message().contains("allow"), "{}", err.message());
    assert!(kit.fake.performed().is_empty());
    // the allowed app works
    kit.step_only(
        &["brave.exe"],
        json!({"action": "fill", "params": {"Full name": "x"}}),
    )
    .unwrap();
    assert_eq!(el(&kit, "name").value.as_deref(), Some("x"));
}

#[test]
fn a_protected_app_is_refused() {
    let kit = Kit::new();
    form(&kit);
    let file = kit.computer.cfg.paths().protected();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        file,
        "brave.exe
",
    )
    .unwrap();
    let err = fill(&kit, json!({"Full name": "x"})).unwrap_err();
    assert!(err.message().contains("protected"), "{}", err.message());
    assert!(kit.fake.performed().is_empty());
}

#[test]
fn a_secret_looking_value_is_refused_and_a_password_is_never_echoed() {
    let kit = Kit::new();
    let w = form(&kit);
    let mut tree = form_tree();
    let mut pw = edit("pw", "Password", 17, "");
    pw.password = true;
    tree.children.push(pw);
    kit.fake.set_tree(w, tree);
    let note = fill(
        &kit,
        json!({"Notes": "api_key=sk-abcdefghijklmnopqrstuvwxyz0123456789", "Full name": "ok"}),
    )
    .unwrap();
    assert!(
        note.lines()
            .next()
            .unwrap()
            .starts_with("Notes: failed, refused:"),
        "{note}"
    );
    assert_eq!(el(&kit, "notes").value.as_deref(), Some(""));
    let note = fill(&kit, json!({"Password": "correct horse"})).unwrap();
    assert_eq!(
        note,
        "Password: set (value hidden) (accessibility, not read back)"
    );
    assert!(!note.contains("correct horse"));
}

#[test]
fn a_label_drawn_as_text_over_a_nameless_field_still_finds_the_field() {
    let kit = Kit::new();
    let w = kit.front("Plain", "brave.exe", 78);
    kit.fake.set_live(Live {
        set_value: true,
        ..Live::default()
    });
    let mut e = edit("anon", "", 2, "");
    e.name.clear();
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Plain")
            .with_child(Element::new("lbl", Role::Text, "Reference:").at(rect(1)))
            .with_child(e),
    );
    let note = fill(&kit, json!({"Reference": "A-1"})).unwrap();
    assert_eq!(note, "Reference: set \"A-1\" (accessibility)");
}

#[test]
fn fill_needs_params() {
    let kit = Kit::new();
    form(&kit);
    let err = kit.step(json!({"action": "fill"})).unwrap_err();
    assert!(
        err.message().contains("fill needs params"),
        "{}",
        err.message()
    );
    let err = kit
        .step(json!({"action": "fill", "params": {}}))
        .unwrap_err();
    assert!(err.message().contains("at least one"), "{}", err.message());
}

// ---------------------------------------------------------------- the reusable core

#[test]
fn act_verified_takes_the_accessibility_route_when_it_sticks() {
    let kit = Kit::new();
    let ctx = kit.ctx(json!({}));
    let fell_back = Cell::new(false);
    let r = ctx
        .act_verified(&Attempt {
            noun: "value",
            accessibility: &|| Ok(true),
            verify: &|| Verdict::Yes,
            fallback: &|| {
                fell_back.set(true);
                Ok("typed")
            },
        })
        .unwrap();
    assert_eq!((r.route.as_str(), r.verified), ("accessibility", true));
    assert!(!fell_back.get());
}

#[test]
fn act_verified_falls_back_and_says_why() {
    let kit = Kit::new();
    let ctx = kit.ctx(json!({}));
    let run = |acc: BackendErrOrBool, first: Verdict, then: Verdict| {
        // `first` until the fallback ran (every read of the settle), `then` after it
        let fell = Cell::new(false);
        ctx.act_verified(&Attempt {
            noun: "state",
            accessibility: &|| acc.clone().into(),
            verify: &|| if fell.get() { then } else { first },
            fallback: &|| {
                fell.set(true);
                Ok("keys")
            },
        })
    };
    let r = run(BackendErrOrBool::Yes, Verdict::No, Verdict::Yes).unwrap();
    assert_eq!(r.route, "keys, accessibility state did not stick");
    let r = run(BackendErrOrBool::No, Verdict::Unknown, Verdict::Unknown).unwrap();
    assert_eq!(
        (r.route.as_str(), r.verified),
        ("keys, no accessibility route", false)
    );
    let r = run(BackendErrOrBool::Os, Verdict::Yes, Verdict::Yes).unwrap();
    assert_eq!(r.route, "keys, accessibility refused: boom");
    // neither route worked
    let e = run(BackendErrOrBool::Yes, Verdict::No, Verdict::No).unwrap_err();
    assert!(
        e.message().starts_with("keys did not take effect either"),
        "{}",
        e.message()
    );
    // a refusal by the OS is not a reason to try other input
    let e = run(BackendErrOrBool::Denied, Verdict::No, Verdict::Yes).unwrap_err();
    assert!(matches!(e, StepError::Permission(_)), "{e:?}");
}

#[derive(Clone)]
enum BackendErrOrBool {
    Yes,
    No,
    Os,
    Denied,
}

impl From<BackendErrOrBool> for Result<bool, BackendError> {
    fn from(v: BackendErrOrBool) -> Self {
        match v {
            BackendErrOrBool::Yes => Ok(true),
            BackendErrOrBool::No => Ok(false),
            BackendErrOrBool::Os => Err(BackendError::Os("boom".into())),
            BackendErrOrBool::Denied => Err(BackendError::Denied("no".into())),
        }
    }
}

#[test]
fn unused_import_guard() {
    let _ = ElementAction::Press;
}

// ---------------------------------------------------------------- round 1h (P, U)

/// Round 1h (P): Edge redrew the checkbox a moment after the press; the read-back ran at once, saw
/// it off, and Space then undid the change. The read-back now waits a short settle.
#[test]
fn a_checkbox_that_shows_its_press_a_moment_late_is_not_toggled_back() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_press_late(3);
    let note = fill(&kit, json!({"Parcel": true})).unwrap();
    assert_eq!(note, "Parcel: checked (accessibility)");
    assert_eq!(el(&kit, "parcel").state.toggle, Some(Toggle::On));
    assert!(kit.fake.typed_text().is_empty() && only_keys_and_types(&kit));
    assert!(
        !kit.fake
            .events()
            .iter()
            .any(|e| matches!(e, InputEvent::KeyDown(_))),
        "no Space after a press that worked: {:?}",
        kit.fake.events()
    );
}

/// Round 1h (P): when neither the press nor Space takes, a real click (the route press uses) does
/// before fill gives up.
#[test]
fn a_checkbox_that_ignores_press_and_space_is_clicked() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_live(Live {
        press: false,
        click: true,
        set_value: true,
        typing: false,
    });
    let note = fill(&kit, json!({"Parcel": true})).unwrap();
    assert_eq!(note, "Parcel: checked (clicked)");
    assert_eq!(el(&kit, "parcel").state.toggle, Some(Toggle::On));
    assert!(!only_keys_and_types(&kit), "a click was sent");
}

/// Round 1h (U): a value typed after the accessibility route did not take, and read back, is
/// reported as typed, not as a failure.
#[test]
fn a_typed_value_that_reads_back_is_reported_as_typed() {
    let kit = Kit::new();
    form(&kit);
    kit.fake.set_live(Live {
        press: true,
        click: true,
        set_value: false,
        typing: true,
    });
    let note = fill(&kit, json!({"Email": "buyer@acme.test"})).unwrap();
    assert_eq!(note, "Email: typed \"buyer@acme.test\"");
    assert!(!note.contains("stick"), "{note}");
}

// ------------------------------------------------------------------ a date in three boxes, a slider

// 2026-12-18: a sum was done in a calculator, then the page behind it was to get the answer, in a
// call scoped to the page. `fill` looked for the field in the calculator: "no fields found in this
// window".
#[test]
fn fill_works_in_the_scoped_window_while_another_program_is_in_front() {
    let kit = Kit::new();
    form(&kit);
    let other = kit.window("Calculator", "calc.exe", 9, Rect::new(400, 250, 600, 350));
    kit.fake
        .set_tree(other, Element::new("root", Role::Window, "Calculator"));
    kit.fake.set_foreground(Some(other));
    let r = kit
        .run(
            json!({"scope": "Fleet sign-up", "shot": false, "action": "fill",
            "params": {"Full name": "Ada Lovelace"}}),
        )
        .unwrap();
    assert!(r.failure.is_none(), "{}", r.text);
    assert_eq!(el(&kit, "name").value.as_deref(), Some("Ada Lovelace"));
}

fn spinner(id: &str, name: &str, n: i32, value: &str) -> Element {
    let mut e = Element::new(id, Role::Other("Spinner".into()), name)
        .at(rect(n))
        .valued(value);
    e.native_role = "SpinnerControl".into();
    e.affordances.push(Affordance::Value);
    e
}

fn slider(id: &str, name: &str, n: i32, value: &str) -> Element {
    let mut e = Element::new(id, Role::Slider, name)
        .at(rect(n))
        .valued(value);
    e.affordances.push(Affordance::Value);
    e
}

/// A date field as a browser lists its own: the field, which holds no value, then a box each for
/// month, day and year, then a slider and one more field.
fn dated(kit: &Kit, set_value: bool) -> WindowRef {
    let w = kit.front("Booking", "brave.exe", 77);
    kit.fake.set_tree(
        w,
        Element::new("root", Role::Window, "Booking")
            .with_child(edit("start", "Start date", 1, ""))
            .with_child(spinner("mm", "Month Start date", 2, ""))
            .with_child(Element::new("s1", Role::Text, "/").at(rect(2)))
            .with_child(spinner("dd", "Day Start date", 3, ""))
            .with_child(spinner("yy", "Year Start date", 4, ""))
            .with_child(slider("vol", "Volume", 5, "50"))
            .with_child(edit("notes", "Notes", 6, "")),
    );
    kit.fake.set_live(Live {
        press: true,
        click: true,
        set_value,
        typing: true,
    });
    w
}

// 2026-12-18, a browser's own date field: "2027-09-20" typed as one text ended as month 02, day 02,
// year 70920, and it was called a failure whatever went in, since the field itself holds no value.
#[test]
fn a_date_goes_into_the_three_boxes_of_a_date_field_each_with_its_own_digits() {
    for (set_value, said) in [
        (false, "Start date: typed \"2027-09-20\""),
        (true, "Start date: set \"2027-09-20\" (accessibility)"),
    ] {
        let kit = Kit::new();
        dated(&kit, set_value);
        assert_eq!(
            fill(&kit, json!({"Start date": "2027-09-20"})).unwrap(),
            said
        );
        let now = |id: &str| el(&kit, id).value.unwrap_or_default();
        assert_eq!(
            (now("mm"), now("dd"), now("yy")),
            ("09".into(), "20".into(), "2027".into())
        );
        assert_eq!(now("start"), "");
    }
}

#[test]
fn a_date_field_with_no_boxes_is_filled_as_before() {
    let kit = Kit::new();
    form(&kit);
    let note = fill(&kit, json!({"Start date": "2027-01-15"})).unwrap();
    assert_eq!(note, "Start date: set \"2027-01-15\" (accessibility)");
}

#[test]
fn a_slider_is_set_by_its_own_action() {
    let kit = Kit::new();
    dated(&kit, true);
    let note = fill(&kit, json!({"Volume": 11})).unwrap();
    assert_eq!(note, "Volume: set \"11\" (accessibility)");
    assert_eq!(el(&kit, "vol").value.as_deref(), Some("11"));
}

/// Arrow keys move the slider `per_key` a push, between 0 and 100.
fn arrows_move_the_slider(kit: &Kit, per_key: i32) {
    kit.fake.set_chord_hook(move |f, keys| {
        let by = match keys {
            [Key::Right] => per_key,
            [Key::Left] => -per_key,
            _ => return,
        };
        let id = ElementId("vol".into());
        let now: i32 = crate::backend::Backend::element(f, &id)
            .ok()
            .and_then(|e| e.value)
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        f.set_element_value(&id, &(now + by).clamp(0, 100).to_string());
    });
}

fn arrow_keys(kit: &Kit) -> usize {
    kit.fake
        .events()
        .into_iter()
        .filter(|e| matches!(e, InputEvent::KeyDown(Key::Left | Key::Right)))
        .count()
}

// its own action said yes and changed nothing: the arrow keys, read back after every push
#[test]
fn a_slider_that_does_not_take_a_value_is_steered_there_with_the_arrow_keys() {
    for (per_key, want, keys) in [(1, 11, 39), (1, 97, 47), (5, 20, 6)] {
        let kit = Kit::new();
        dated(&kit, false);
        arrows_move_the_slider(&kit, per_key);
        let note = fill(&kit, json!({"Volume": want})).unwrap();
        assert_eq!(note, format!("Volume: set \"{want}\" (keys)"));
        assert_eq!(el(&kit, "vol").value, Some(want.to_string()));
        assert_eq!(arrow_keys(&kit), keys, "{per_key} a key to {want}");
    }
}

// 11 on a slider that moves in fives: it stops on the nearer side and says it is not there
#[test]
fn a_slider_that_cannot_stand_on_the_number_says_so_and_stops() {
    let kit = Kit::new();
    dated(&kit, false);
    arrows_move_the_slider(&kit, 5);
    let err = fill(&kit, json!({"Volume": 11})).unwrap_err();
    assert_eq!(
        err.message(),
        "Volume: failed, the slider stands at 10 and the arrow keys did not bring it to 11: it may \
         move in steps that pass that number"
    );
    assert_eq!(el(&kit, "vol").value.as_deref(), Some("10"));
    assert!(arrow_keys(&kit) <= 9, "{}", arrow_keys(&kit));
}

#[test]
fn a_slider_given_words_is_refused_before_anything_moves() {
    let kit = Kit::new();
    dated(&kit, true);
    let err = fill(&kit, json!({"Volume": "loud"})).unwrap_err();
    assert_eq!(
        err.message(),
        "Volume: failed, \"Volume\" is a slider: give it a number"
    );
    assert_eq!(el(&kit, "vol").value.as_deref(), Some("50"));
}
