//! Typing text. Port of `computer._type_text`.
//!
//! Text longer than `paste_over` characters (6 by default) is pasted through the clipboard and the
//! owner's clipboard is put back afterwards; short text (a game hotkey, a digit) is typed key by key
//! with a small gap. 2026-09-20 side-by-side test: a fast burst of synthetic key events typed
//! "...hekaton rrrrrrrr" into Windows 11 Notepad, while pasting came out clean.
//!
//! 2026-12-07 (round 1b, item 8): the typing rule has three paths.
//!   1. Short text (6 characters or fewer, a game hotkey, a digit, a menu letter) and any text for an
//!      app that is not a browser: key by key, one character per `type_text` call, [`KEY_GAP`] apart.
//!      This is the proven path (Win11 Notepad drops fast bursts) and it is left exactly as it was.
//!   2. Text longer than 6 characters that is still under `paste_over` and aimed at a browser
//!      (`TypeOptions::chunk` above 1, set by the caller): sent in bursts of `chunk` characters, one
//!      `type_text` call (one `SendInput` on Windows) per burst with [`BURST_GAP`] between bursts, then
//!      read back from the focused box. A 40 character address took about 0.9 s key by key and takes
//!      about 0.15 s this way. If the box shows the text, done. If it shows only the start of it (a
//!      dropped tail), the rest is typed key by key. If it shows something else, the text is left and
//!      the note says so. A password box is never read back (the backend hides its value). When the
//!      focus has left the box (the page took the text and moved on) there is nothing to read back:
//!      2026-12-17, 14 to 21 of 62 typed texts per race run waited 0.42 s here, reading the web
//!      page's address as "the box", and ended in a warning about text that had landed.
//!   3. Text over `paste_over`: pasted with the owner's clipboard put back, as before.
//!
//! Dropdowns, calculators and every non-browser app keep path 1 or 3; nothing here widens them.
//!
//! The owner's hard line applies first: this tool types into terminals, so a command typed here counts
//! as running it, pasted or keyed ([`Policy::check_text`]).

use std::fmt;
use std::thread;
use std::time::Duration;

use crate::backend::{Backend, BackendError, Element, InputGuard, no_guard};
use crate::destructive::{DestructiveAction, Policy};
use crate::keys::{Key, Platform};

/// Gap between typed characters.
const KEY_GAP: Duration = Duration::from_millis(12);
/// Gap between bursts of characters (path 2 of the module comment).
const BURST_GAP: Duration = Duration::from_millis(12);
/// Text of this many characters or fewer is always typed key by key, never in bursts.
const BURST_MIN_CHARS: usize = 6;
/// How long a burst-typed text may take to show in the box before it is judged.
const BURST_PATIENCE: Duration = Duration::from_millis(400);
/// The shortest start of the text that, seen at the end of the box, counts as "the tail was dropped"
/// (and so is typed again from there). Shorter overlaps are coincidence, not evidence.
const MIN_LANDED_CHARS: usize = 3;
/// Let the clipboard settle before pasting.
const BEFORE_PASTE: Duration = Duration::from_millis(30);
/// Let the app read the clipboard before the old contents go back.
const AFTER_PASTE: Duration = Duration::from_millis(120);
/// How long a paste may take to show in the box before the text is typed as keys instead.
const PASTE_PATIENCE: Duration = Duration::from_millis(600);
const PASTE_POLL: Duration = Duration::from_millis(40);

/// How `type_text` behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeOptions {
    /// Character count above which text is pasted instead of typed (config `paste_over`).
    pub paste_over: usize,
    /// Which paste shortcut to press.
    pub platform: Platform,
    /// Try the backend's direct insert first ([`Backend::insert_text`]).
    pub direct: bool,
    /// Characters sent per burst when keyed text is longer than 6 characters. 1 keeps it key by key.
    /// Only a caller that knows the target is a browser sets this.
    pub chunk: usize,
}

impl TypeOptions {
    /// This build's platform and the given threshold.
    pub fn new(paste_over: usize) -> Self {
        Self {
            paste_over,
            platform: Platform::current(),
            direct: true,
            chunk: 1,
        }
    }

    /// The same options with keyed text sent `chunk` characters at a time.
    #[must_use]
    pub fn with_chunk(self, chunk: usize) -> Self {
        Self {
            chunk: chunk.max(1),
            ..self
        }
    }
}

/// How the text went in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TypeOutcome {
    /// Typed key by key.
    Typed,
    /// Pasted from the clipboard.
    Pasted,
    /// Written straight into the focused text control.
    Inserted,
    /// Pasted, but the box never showed it, so typed key by key instead.
    PasteMissed,
    /// Sent in bursts and the box showed only the start, so the rest was typed key by key.
    BurstRepaired,
    /// Sent in bursts and the box shows something else; nothing was typed again.
    BurstUnconfirmed,
    /// Sent in bursts, and the keyboard focus has left the box since: the page moved on.
    MovedOn,
}

impl TypeOutcome {
    /// The suffix Python appended to its note: "" or " (pasted)".
    pub fn note_suffix(self) -> &'static str {
        match self {
            TypeOutcome::Typed => "",
            TypeOutcome::Pasted => " (pasted)",
            TypeOutcome::Inserted => " (direct)",
            TypeOutcome::PasteMissed => " (the paste did not land, so typed as keys)",
            TypeOutcome::BurstRepaired => " (the end was dropped, so typed it again)",
            TypeOutcome::BurstUnconfirmed => {
                " (the box does not show this text; screenshot to check it)"
            }
            TypeOutcome::MovedOn => " (the focus then left this box)",
        }
    }
}

/// Why text was not typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeError {
    /// The text is on the destructive list; nothing was sent.
    Refused(DestructiveAction),
    /// The OS failed while typing or pasting.
    Backend(BackendError),
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TypeError::Refused(d) => d.fmt(f),
            TypeError::Backend(b) => b.fmt(f),
        }
    }
}

impl std::error::Error for TypeError {}

impl From<BackendError> for TypeError {
    fn from(e: BackendError) -> Self {
        TypeError::Backend(e)
    }
}

/// Type `text` into whatever has focus, pasting when it is long.
pub fn type_text(
    backend: &dyn Backend,
    policy: Policy,
    text: &str,
    options: &TypeOptions,
) -> Result<TypeOutcome, TypeError> {
    type_text_guarded(backend, policy, text, options, &no_guard)
}

/// Type with a caller guard before each injected group. Clipboard restoration is unconditional.
pub fn type_text_guarded(
    backend: &dyn Backend,
    policy: Policy,
    text: &str,
    options: &TypeOptions,
    guard: InputGuard<'_>,
) -> Result<TypeOutcome, TypeError> {
    guard()?;
    policy
        .check_text(text, "the text to type")
        .map_err(TypeError::Refused)?;
    // A trailing newline means "and press Enter" (a file name, a search box, a prompt). Pasted, a
    // single-line box drops it: 2026-10-28, Explorer's rename box kept "New folder" for a pasted
    // "made-by-hekaton\n" and took the name once Enter was a real key press.
    let body = text.trim_end_matches(['\r', '\n']);
    let enters = match text[body.len()..].matches('\n').count() {
        0 if body.len() < text.len() => 1,
        n => n,
    };
    let outcome = type_with_separators(backend, body, options, guard)?;
    if enters > 0 {
        guard()?;
        backend.key_chord(&[Key::Enter], u32::try_from(enters).unwrap_or(1), guard)?;
    }
    Ok(outcome)
}

/// Most tabs and newlines inside text that are sent as real key presses. Past this the text is a
/// document being pasted, and its own tabs and line breaks go in with it.
const MAX_SEPARATOR_KEYS: usize = 40;

/// 2026-12-06 (defect 9): a tab inside typed text is a real Tab key press and a newline a real Enter,
/// so in a form they move between fields (typed or pasted as characters, a tab never left the box).
/// In a document the Tab and Enter keys insert a tab and a line break, so literal tabs still land.
fn type_with_separators(
    backend: &dyn Backend,
    text: &str,
    options: &TypeOptions,
    guard: InputGuard<'_>,
) -> Result<TypeOutcome, TypeError> {
    let seps = text.chars().filter(|&c| c == '\t' || c == '\n').count();
    if seps == 0 || seps > MAX_SEPARATOR_KEYS {
        return type_body(backend, text, options, guard);
    }
    let mut outcome = TypeOutcome::Typed;
    let mut piece = String::new();
    let flush = |piece: &mut String, outcome: &mut TypeOutcome| -> Result<(), TypeError> {
        if !piece.is_empty() {
            *outcome = type_body(backend, piece, options, guard)?;
            piece.clear();
        }
        Ok(())
    };
    for ch in text.chars() {
        match ch {
            '\t' | '\n' => {
                flush(&mut piece, &mut outcome)?;
                guard()?;
                let key = if ch == '\t' { Key::Tab } else { Key::Enter };
                backend.key_chord(&[key], 1, guard)?;
                thread::sleep(KEY_GAP);
            }
            c => piece.push(c),
        }
    }
    flush(&mut piece, &mut outcome)?;
    Ok(outcome)
}

/// The element with the keyboard focus.
fn focused(backend: &dyn Backend) -> Option<Element> {
    backend.focused_element().ok().flatten()
}

/// What the focused box holds, when it shows a value and is not a password box.
fn focused_value(backend: &dyn Backend) -> Option<String> {
    focused(backend)
        .filter(|e| !e.password)
        .and_then(|e| e.value)
}

/// Key by key: one character per call, [`KEY_GAP`] apart. A newline is a real Enter press.
fn type_keys(backend: &dyn Backend, text: &str, guard: InputGuard<'_>) -> Result<(), TypeError> {
    for ch in text.chars().filter(|&ch| ch != '\r') {
        if ch == '\n' {
            backend.key_chord(&[Key::Enter], 1, guard)?;
        } else {
            let mut buf = [0u8; 4];
            backend.type_text(ch.encode_utf8(&mut buf), guard)?;
        }
        thread::sleep(KEY_GAP);
    }
    Ok(())
}

/// Where in `text` a box that shows `got` stopped taking it: the byte length of the start of `text`
/// that `got` ends with (a dropped tail), at least [`MIN_LANDED_CHARS`] characters long, or 0 when the
/// box is empty (nothing landed). `None` when `got` is something else.
fn landed_prefix(got: &str, text: &str) -> Option<usize> {
    if got.is_empty() {
        return Some(0);
    }
    text.char_indices()
        .map(|(i, _)| i)
        .skip(MIN_LANDED_CHARS)
        .filter(|&end| got.ends_with(&text[..end]))
        .max()
}

/// Path 2 of the module comment: `chunk` characters per `type_text` call, then a read-back.
fn type_in_bursts(
    backend: &dyn Backend,
    text: &str,
    chunk: usize,
    guard: InputGuard<'_>,
) -> Result<TypeOutcome, TypeError> {
    let target = focused(backend).map(|e| e.id);
    let chars: Vec<char> = text.chars().collect();
    for part in chars.chunks(chunk.max(1)) {
        guard()?;
        let burst: String = part.iter().collect();
        backend.type_text(&burst, guard)?;
        thread::sleep(BURST_GAP);
    }
    let mut waited = Duration::ZERO;
    let got = loop {
        let now = focused(backend);
        let moved = match (&target, &now) {
            (Some(was), Some(is)) => *was != is.id,
            _ => false,
        };
        // A box that shows no value (or a password box) cannot be checked: the text went in as it
        // always did.
        let shown = now.filter(|e| !e.password).and_then(|e| e.value);
        if shown.as_deref().is_some_and(|v| v.contains(text)) {
            return Ok(TypeOutcome::Typed);
        }
        if moved {
            return Ok(TypeOutcome::MovedOn);
        }
        let Some(shown) = shown else {
            return Ok(TypeOutcome::Typed);
        };
        if waited >= BURST_PATIENCE {
            break shown;
        }
        thread::sleep(PASTE_POLL);
        waited += PASTE_POLL;
    };
    match landed_prefix(&got, text) {
        Some(at) => {
            guard()?;
            type_keys(backend, &text[at..], guard)?;
            Ok(TypeOutcome::BurstRepaired)
        }
        None => Ok(TypeOutcome::BurstUnconfirmed),
    }
}

fn type_body(
    backend: &dyn Backend,
    text: &str,
    options: &TypeOptions,
    guard: InputGuard<'_>,
) -> Result<TypeOutcome, TypeError> {
    if text.is_empty() {
        return Ok(TypeOutcome::Typed);
    }
    if options.direct && !text.contains('\r') && backend.insert_text(text)? {
        return Ok(TypeOutcome::Inserted);
    }
    let count = text.chars().count();
    if count <= options.paste_over {
        if options.chunk > 1 && count > BURST_MIN_CHARS && !text.contains(['\r', '\n']) {
            return type_in_bursts(backend, text, options.chunk, guard);
        }
        type_keys(backend, text, guard)?;
        return Ok(TypeOutcome::Typed);
    }
    // 2026-10-29: about 1 paste in 6 into a Brave text box never landed, with no error (the same
    // silent drop the old Python tool had). When the focused box shows its value, keep the clipboard until
    // the value changes, and type the text as keys if it never does.
    let box_value = || focused_value(backend);
    let before = box_value();
    let saved = backend.clipboard_text().ok();
    guard()?;
    backend.set_clipboard_text(text)?;
    thread::sleep(BEFORE_PASTE);
    let paste_modifier = match options.platform {
        Platform::Windows => Key::Ctrl,
        Platform::Mac => Key::Meta,
    };
    let pasted = backend.key_chord(&[paste_modifier, Key::Char('v')], 1, guard);
    let mut landed = true;
    if pasted.is_ok() {
        thread::sleep(AFTER_PASTE);
        // a box that already holds the text (a paste over the same words) shows no change
        if before.as_deref().is_some_and(|v| !v.contains(text)) {
            landed = box_value() != before;
            let mut waited = AFTER_PASTE;
            while !landed && waited < PASTE_PATIENCE {
                thread::sleep(PASTE_POLL);
                waited += PASTE_POLL;
                landed = box_value() != before;
            }
        }
    }
    if let Some(saved) = saved {
        // Putting the old text back is best effort, as in Python.
        let _ = backend.set_clipboard_text(&saved);
    }
    pasted?;
    if !landed {
        let keys = TypeOptions {
            paste_over: usize::MAX,
            direct: false,
            chunk: 1,
            ..*options
        };
        type_body(backend, text, &keys, guard)?;
        return Ok(TypeOutcome::PasteMissed);
    }
    Ok(TypeOutcome::Pasted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::ClipboardContent;
    use crate::backend::fake::{FakeBackend, InputEvent};

    const OFF: Policy = Policy::REFUSE;

    #[test]
    fn a_native_text_box_takes_the_text_directly_with_no_keys_or_clipboard() {
        let backend = FakeBackend::new();
        backend.set_direct_insert(true);
        let out = type_text(
            &backend,
            OFF,
            "a long sentence, no paste",
            &TypeOptions::new(6),
        )
        .unwrap();
        assert_eq!(out, TypeOutcome::Inserted);
        assert_eq!(out.note_suffix(), " (direct)");
        assert_eq!(
            backend.inserted(),
            vec!["a long sentence, no paste".to_string()]
        );
        assert!(backend.events().is_empty(), "no key events, no paste chord");
    }

    #[test]
    fn a_trailing_newline_is_still_a_real_enter_after_a_direct_insert() {
        let backend = FakeBackend::new();
        backend.set_direct_insert(true);
        type_text(&backend, OFF, "query\n", &TypeOptions::new(6)).unwrap();
        assert_eq!(backend.inserted(), vec!["query".to_string()]);
        let events = backend.events();
        assert!(!events.is_empty(), "Enter was pressed");
        assert!(
            !events.iter().any(|e| matches!(e, InputEvent::Type(_))),
            "no characters typed: {events:?}"
        );
    }

    #[test]
    fn direct_insert_is_skipped_when_switched_off() {
        let backend = FakeBackend::new();
        backend.set_direct_insert(true);
        let mut opts = TypeOptions::new(6);
        opts.direct = false;
        assert_eq!(
            type_text(&backend, OFF, "abc", &opts).unwrap(),
            TypeOutcome::Typed
        );
        assert!(backend.inserted().is_empty());
    }

    #[test]
    fn short_text_is_typed_key_by_key() {
        let backend = FakeBackend::new();
        let out = type_text(&backend, OFF, "abc", &TypeOptions::new(6)).unwrap();
        assert_eq!(out, TypeOutcome::Typed);
        assert_eq!(out.note_suffix(), "");
        assert_eq!(backend.typed_text(), "abc");
        assert_eq!(backend.events().len(), 3, "one event per character");
    }

    #[test]
    fn the_threshold_is_in_characters_and_inclusive() {
        let backend = FakeBackend::new();
        let six = type_text(&backend, OFF, "123456", &TypeOptions::new(6)).unwrap();
        assert_eq!(six, TypeOutcome::Typed);
        let emoji = type_text(
            &backend,
            OFF,
            "\u{1F642}\u{1F642}\u{1F642}",
            &TypeOptions::new(3),
        )
        .unwrap();
        assert_eq!(
            emoji,
            TypeOutcome::Typed,
            "three characters, though six UTF-16 units"
        );
    }

    #[test]
    fn long_text_is_pasted_and_the_owners_clipboard_comes_back() {
        let backend = FakeBackend::new();
        backend.set_clipboard(ClipboardContent::Text("ada's clipboard".into()));
        // Pinned to Windows: this test asserts Ctrl+V, and `TypeOptions::new` follows the OS the
        // tests run on (a_mac_pastes_with_command covers the other half).
        let opts = TypeOptions {
            paste_over: 6,
            platform: Platform::Windows,
            direct: true,
            chunk: 1,
        };
        let out = type_text(&backend, OFF, "a long sentence to paste", &opts).unwrap();
        assert_eq!(out, TypeOutcome::Pasted);
        assert_eq!(out.note_suffix(), " (pasted)");
        assert_eq!(backend.typed_text(), "", "nothing was keyed");
        let keys: Vec<InputEvent> = backend.events();
        assert_eq!(
            keys,
            [
                InputEvent::KeyDown(Key::Ctrl),
                InputEvent::KeyDown(Key::Char('v')),
                InputEvent::KeyUp(Key::Char('v')),
                InputEvent::KeyUp(Key::Ctrl),
            ]
        );
        assert_eq!(backend.clipboard_text().unwrap(), "ada's clipboard");
    }

    #[test]
    fn a_trailing_newline_is_pasted_as_a_real_enter_press() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            paste_over: 6,
            platform: Platform::Windows,
            direct: true,
            chunk: 1,
        };
        let out = type_text(&backend, OFF, "made-by-hekaton\n", &opts).unwrap();
        assert_eq!(out, TypeOutcome::Pasted);
        let keys: Vec<InputEvent> = backend.events();
        assert_eq!(
            &keys[4..],
            [
                InputEvent::KeyDown(Key::Enter),
                InputEvent::KeyUp(Key::Enter)
            ],
            "{keys:?}"
        );
        assert!(
            backend
                .clipboard_history()
                .iter()
                .any(|t| t == "made-by-hekaton"),
            "the newline is not pasted"
        );
    }

    #[test]
    fn short_text_presses_enter_for_a_newline() {
        let backend = FakeBackend::new();
        type_text(&backend, OFF, "ab\r\n", &TypeOptions::new(6)).unwrap();
        assert_eq!(backend.typed_text(), "ab");
        assert_eq!(
            backend.events().last(),
            Some(&InputEvent::KeyUp(Key::Enter))
        );
    }

    fn tab_down(e: &InputEvent) -> bool {
        matches!(e, InputEvent::KeyDown(Key::Tab))
    }

    #[test]
    fn a_tab_in_short_text_is_a_real_tab_key_press() {
        let backend = FakeBackend::new();
        type_text(&backend, OFF, "ab\tcd", &TypeOptions::new(50)).unwrap();
        assert_eq!(backend.typed_text(), "abcd", "no tab character typed");
        let ev = backend.events();
        assert_eq!(ev.iter().filter(|e| tab_down(e)).count(), 1, "{ev:?}");
        let at = ev.iter().position(tab_down).unwrap();
        assert_eq!(ev[at - 1], InputEvent::Type('b'), "{ev:?}");
        assert_eq!(ev[at + 2], InputEvent::Type('c'), "{ev:?}");
    }

    #[test]
    fn tabs_and_newlines_in_long_text_move_between_fields_and_the_pieces_are_pasted() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            paste_over: 6,
            platform: Platform::Windows,
            direct: false,
            chunk: 1,
        };
        type_text(
            &backend,
            OFF,
            "Ada Lovelace\tada@example.org\n555-0100",
            &opts,
        )
        .unwrap();
        let ev = backend.events();
        assert!(ev.iter().any(tab_down), "{ev:?}");
        assert!(ev.contains(&InputEvent::KeyDown(Key::Enter)), "{ev:?}");
        let hist = backend.clipboard_history();
        for want in ["Ada Lovelace", "ada@example.org", "555-0100"] {
            assert!(hist.iter().any(|t| t == want), "{want}: {hist:?}");
        }
        assert!(!hist.iter().any(|t| t.contains('\t') || t.contains('\n')));
    }

    #[test]
    fn a_big_document_is_pasted_whole_with_its_own_tabs() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            paste_over: 6,
            platform: Platform::Windows,
            direct: false,
            chunk: 1,
        };
        let doc = "a\tb\n".repeat(50);
        type_text(&backend, OFF, &doc, &opts).unwrap();
        assert!(!backend.events().iter().any(tab_down));
        assert!(backend.clipboard_history().iter().any(|t| t.contains('\t')));
    }

    #[test]
    fn a_mac_pastes_with_command() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            paste_over: 2,
            platform: Platform::Mac,
            direct: true,
            chunk: 1,
        };
        type_text(&backend, OFF, "hello", &opts).unwrap();
        assert_eq!(backend.events()[0], InputEvent::KeyDown(Key::Meta));
    }

    #[test]
    fn an_empty_clipboard_is_not_restored_as_something() {
        let backend = FakeBackend::new();
        type_text(&backend, OFF, "paste this please", &TypeOptions::new(6)).unwrap();
        // the saved text was "" (empty clipboard) and goes back as ""
        assert_eq!(backend.clipboard_text().unwrap(), "");
    }

    // Ported from tests/test_destructive.py::test_the_typed_text_path_is_guarded.
    #[test]
    fn the_typed_text_path_is_guarded() {
        let backend = FakeBackend::new();
        let err = type_text(
            &backend,
            OFF,
            "vssadmin delete shadows /all",
            &TypeOptions::new(500),
        )
        .unwrap_err();
        assert!(matches!(err, TypeError::Refused(_)));
        assert!(err.to_string().contains("allow_destructive"));
        assert!(backend.typed_text().is_empty() && backend.events().is_empty());
        // a long refused command is not pasted either
        let err = type_text(
            &backend,
            OFF,
            "vssadmin delete shadows /all",
            &TypeOptions::new(3),
        )
        .unwrap_err();
        assert!(matches!(err, TypeError::Refused(_)));
        assert!(backend.events().is_empty());
        assert_eq!(backend.clipboard_text().unwrap(), "");
    }

    #[test]
    fn the_opt_in_lets_a_destructive_looking_text_through() {
        let backend = FakeBackend::new();
        type_text(
            &backend,
            Policy::allow(),
            "vssadmin delete shadows",
            &TypeOptions::new(500),
        )
        .unwrap();
        assert_eq!(backend.typed_text(), "vssadmin delete shadows");
    }

    fn text_box(value: &str) -> crate::backend::Element {
        let mut e = crate::backend::Element::new("box", crate::backend::Role::Edit, "Email");
        e.value = Some(value.to_string());
        e
    }

    #[test]
    fn a_paste_the_box_never_shows_is_typed_as_keys_instead() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("")));
        let out = type_text(&backend, OFF, "t@example.com", &TypeOptions::new(6)).unwrap();
        assert_eq!(out, TypeOutcome::PasteMissed);
        assert_eq!(backend.typed_text(), "t@example.com");
    }

    #[test]
    fn a_paste_that_shows_in_the_box_is_not_typed_again() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("")));
        backend.set_chord_hook(|fake, keys| {
            if keys.contains(&Key::Char('v')) {
                fake.set_focused(Some(text_box("t@example.com")));
            }
        });
        let out = type_text(&backend, OFF, "t@example.com", &TypeOptions::new(6)).unwrap();
        assert_eq!(out, TypeOutcome::Pasted);
        assert_eq!(backend.typed_text(), "");
    }

    // ---- item 8 (2026-12-07): typing in bursts

    fn burst_opts() -> TypeOptions {
        TypeOptions {
            paste_over: 60,
            platform: Platform::Windows,
            direct: false,
            chunk: 8,
        }
    }

    #[test]
    fn text_over_six_characters_for_a_browser_goes_in_bursts() {
        let backend = FakeBackend::new();
        let url = "https://example.com/dash"; // 24 characters
        let out = type_text(&backend, OFF, url, &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::Typed);
        assert_eq!(backend.typed_text(), url);
        assert_eq!(
            backend.type_calls(),
            ["https://", "example.", "com/dash"],
            "three bursts, not 24 calls"
        );
    }

    #[test]
    fn short_text_stays_key_by_key_even_when_bursts_are_on() {
        let backend = FakeBackend::new();
        type_text(&backend, OFF, "abcdef", &burst_opts()).unwrap();
        assert_eq!(
            backend.type_calls().len(),
            6,
            "6 characters or fewer: per key"
        );
    }

    #[test]
    fn without_a_chunk_long_keyed_text_stays_key_by_key() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            chunk: 1,
            ..burst_opts()
        };
        type_text(&backend, OFF, "https://example.com", &opts).unwrap();
        assert_eq!(backend.type_calls().len(), 19);
    }

    #[test]
    fn text_over_paste_over_is_still_pasted_not_burst() {
        let backend = FakeBackend::new();
        let opts = TypeOptions {
            paste_over: 10,
            ..burst_opts()
        };
        let out = type_text(&backend, OFF, "a text well over ten chars", &opts).unwrap();
        assert_eq!(out, TypeOutcome::Pasted);
        assert!(backend.type_calls().is_empty());
    }

    #[test]
    fn a_tab_inside_burst_text_is_still_a_real_tab_and_each_piece_is_a_burst() {
        let backend = FakeBackend::new();
        type_text(
            &backend,
            OFF,
            "Ada Lovelace\tada@example.org",
            &burst_opts(),
        )
        .unwrap();
        let ev = backend.events();
        assert_eq!(ev.iter().filter(|e| tab_down(e)).count(), 1, "{ev:?}");
        assert_eq!(backend.typed_text(), "Ada Lovelaceada@example.org");
        assert_eq!(
            backend.type_calls(),
            ["Ada Love", "lace", "ada@exam", "ple.org"]
        );
    }

    #[test]
    fn a_trailing_newline_after_burst_text_is_a_real_enter() {
        let backend = FakeBackend::new();
        type_text(&backend, OFF, "https://example.com\n", &burst_opts()).unwrap();
        assert_eq!(backend.typed_text(), "https://example.com");
        assert_eq!(
            backend.events().last(),
            Some(&InputEvent::KeyUp(Key::Enter))
        );
    }

    #[test]
    fn burst_text_the_box_shows_is_not_typed_again() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("https://example.com/dash")));
        let out = type_text(&backend, OFF, "https://example.com/dash", &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::Typed);
        assert_eq!(backend.typed_text(), "https://example.com/dash");
    }

    #[test]
    fn a_dropped_tail_is_typed_again_key_by_key() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("https://exam")));
        let out = type_text(&backend, OFF, "https://example.com", &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::BurstRepaired);
        assert_eq!(
            out.note_suffix(),
            " (the end was dropped, so typed it again)"
        );
        let calls = backend.type_calls();
        // 3 bursts, then the missing "ple.com" one character at a time
        assert_eq!(
            &calls[3..],
            ["p", "l", "e", ".", "c", "o", "m"],
            "{calls:?}"
        );
    }

    #[test]
    fn nothing_landed_in_an_empty_box_types_it_all_again() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("")));
        let out = type_text(&backend, OFF, "https://example.com", &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::BurstRepaired);
        assert_eq!(
            backend.typed_text(),
            "https://example.comhttps://example.com"
        );
    }

    #[test]
    fn a_box_with_other_content_is_reported_not_retyped() {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("something else entirely")));
        let out = type_text(&backend, OFF, "https://example.com", &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::BurstUnconfirmed);
        assert_eq!(
            backend.typed_text(),
            "https://example.com",
            "typed once only"
        );
    }

    /// Types with a guard that hands the focus to `then` once some of the text has gone in.
    fn focus_leaves_for(then: crate::backend::Element) -> (TypeOutcome, Duration, String) {
        let backend = FakeBackend::new();
        backend.set_focused(Some(text_box("")));
        let guard = || {
            if !backend.typed_text().is_empty() {
                backend.set_focused(Some(then.clone()));
            }
            Ok(())
        };
        let t0 = std::time::Instant::now();
        let out = type_text_guarded(&backend, OFF, "https://example.com", &burst_opts(), &guard);
        (out.unwrap(), t0.elapsed(), backend.typed_text())
    }

    // 2026-12-17 race logs: the page took the text and gave the focus to the next thing; the read
    // back then waited its full 0.4 s on the web page's address and warned about nothing.
    #[test]
    fn when_the_focus_leaves_the_box_the_read_back_ends_at_once() {
        let mut page = crate::backend::Element::new("page", crate::backend::Role::Document, "Shop");
        page.value = Some("http://127.0.0.1/next".into());
        let (out, took, typed) = focus_leaves_for(page);
        assert_eq!(out, TypeOutcome::MovedOn);
        assert_eq!(out.note_suffix(), " (the focus then left this box)");
        assert!(took < BURST_PATIENCE, "{took:?}");
        // and nothing is typed into whatever has the focus now, an empty box included
        assert_eq!(typed, "https://example.com");
        let mut next = text_box("");
        next.id = crate::backend::ElementId("next".into());
        let (out, _, typed) = focus_leaves_for(next);
        assert_eq!(out, TypeOutcome::MovedOn);
        assert_eq!(typed, "https://example.com");
    }

    // A page that redraws its box under the same text has still taken it.
    #[test]
    fn a_redrawn_box_that_shows_the_text_is_plain_typed() {
        let mut again = text_box("https://example.com");
        again.id = crate::backend::ElementId("box2".into());
        let (out, _, _) = focus_leaves_for(again);
        assert_eq!(out, TypeOutcome::Typed);
    }

    #[test]
    fn a_password_box_is_never_read_back() {
        let backend = FakeBackend::new();
        let mut pw = text_box("");
        pw.password = true;
        backend.set_focused(Some(pw));
        let out = type_text(&backend, OFF, "correct horse battery", &burst_opts()).unwrap();
        assert_eq!(out, TypeOutcome::Typed, "no read-back, no retype");
        assert_eq!(backend.typed_text(), "correct horse battery");
    }

    #[test]
    fn landed_prefix_needs_real_overlap() {
        assert_eq!(
            landed_prefix("https://exam", "https://example.com"),
            Some(12)
        );
        assert_eq!(landed_prefix("", "abc"), Some(0));
        assert_eq!(landed_prefix("xx ht", "https://example.com"), None);
        assert_eq!(landed_prefix("unrelated", "https://example.com"), None);
    }
}
