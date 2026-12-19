//! The global kill hotkey (Python `daemon.py:_hotkey_thread`, `HOTKEY_CANDIDATES`).
//!
//! `RegisterHotKey` belongs to the thread that registered it and its `WM_HOTKEY` arrives in that
//! thread's message queue, so one thread registers and then pumps messages for the life of the
//! process. The first chord Windows accepts wins; another program may already own a combination.
//!
//! When it got a later chord (or none), the same thread keeps trying the first one every 10 s and
//! moves to it once the other program lets go: the person's own key must not stay dead because a
//! test daemon held it when this one started (2026-12-18).

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hekaton_core::backend::{BackendError, BackendResult, HotkeyChord};
use hekaton_core::keys::{Key, windows_vk};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, KillTimer, MSG, SetTimer, WM_HOTKEY, WM_TIMER,
};

/// The id this process registers its one hotkey under (Python `KILL_HOTKEY_ID`).
const KILL_HOTKEY_ID: i32 = 0x57_48;

/// The id the first chord is registered under when a retry gets it, beside the stand-in's id.
const PREFERRED_HOTKEY_ID: i32 = 0x57_49;

/// How often the first chord is tried again while another program holds it.
const RETRY_EVERY_MS: u32 = 10_000;

/// The chord in force, shared between the hotkey thread and the backend (`None`: none yet).
pub(crate) type Current = Arc<Mutex<Option<String>>>;

/// Is a `WM_HOTKEY` with this `wParam` the kill hotkey, under either id?
fn is_kill_press(wparam: usize) -> bool {
    wparam == KILL_HOTKEY_ID as usize || wparam == PREFERRED_HOTKEY_ID as usize
}

/// The first candidate's modifiers and key, to try again, when the chord at `chosen` (an index
/// into `candidates`, `None` for none) is not it. `None` when the first one is in force or cannot
/// be a hotkey at all.
fn retry_target(candidates: &[HotkeyChord], chosen: Option<usize>) -> Option<(u32, u32)> {
    if chosen == Some(0) {
        return None;
    }
    chord_to_mods_vk(&candidates.first()?.keys)
}

/// Register `vk` with `mods` under `id` on this thread's queue. False when Windows refuses
/// (another program holds it).
fn try_register(id: i32, mods: u32, vk: u32) -> bool {
    // SAFETY: registers a hotkey on this thread's queue; a refusal is an Err.
    unsafe { RegisterHotKey(None, id, HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT, vk) }.is_ok()
}

fn set_current(current: &Current, name: Option<String>) {
    *current.lock().unwrap_or_else(|e| e.into_inner()) = name;
}

/// Split a chord into `RegisterHotKey`'s modifier mask and virtual-key code: modifiers first, exactly
/// one other key. `None` for a chord that has no key or more than one.
pub(crate) fn chord_to_mods_vk(keys: &[Key]) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut vk = None;
    for key in keys {
        match key {
            Key::Ctrl => mods |= MOD_CONTROL.0,
            Key::Alt => mods |= MOD_ALT.0,
            Key::Shift => mods |= MOD_SHIFT.0,
            Key::Meta => mods |= MOD_WIN.0,
            other => {
                if vk.is_some() {
                    return None;
                }
                vk = Some(u32::from(windows_vk(*other)));
            }
        }
    }
    vk.map(|v| (mods, v))
}

/// Register the first candidate the OS accepts and call `on_press` for every press, from a thread
/// this function starts. `current` follows the chord in force. Returns the registered chord's name
/// (`None` when none could be registered) and whether the thread lives on: it does while it holds a
/// chord or keeps trying the first one.
pub(crate) fn register(
    candidates: &[HotkeyChord],
    on_press: Arc<dyn Fn() + Send + Sync>,
    current: Current,
) -> BackendResult<(Option<String>, bool)> {
    let candidates = candidates.to_vec();
    let (tx, rx) = mpsc::channel::<(Option<String>, bool)>();
    std::thread::Builder::new()
        .name("hekaton-kill-hotkey".into())
        .spawn(move || {
            let chosen = candidates.iter().position(|chord| {
                chord_to_mods_vk(&chord.keys)
                    .is_some_and(|(mods, vk)| try_register(KILL_HOTKEY_ID, mods, vk))
            });
            let name = chosen.map(|i| candidates[i].name.clone());
            set_current(&current, name.clone());
            let retry = retry_target(&candidates, chosen);
            let lives = chosen.is_some() || retry.is_some();
            let _ = tx.send((name, lives));
            if !lives {
                return;
            }
            let mut timer = match retry {
                // SAFETY: a thread timer (no window); WM_TIMER comes to this queue.
                Some(_) => unsafe { SetTimer(None, 0, RETRY_EVERY_MS, None) },
                None => 0,
            };
            let mut msg = MSG::default();
            // SAFETY: `msg` is a live MSG; GetMessageW blocks until a message and returns <= 0 to end the loop.
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                if msg.message == WM_HOTKEY && is_kill_press(msg.wParam.0) {
                    // A panic in the callback must not end the pump and leave the hotkey dead.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_press()));
                } else if msg.message == WM_TIMER && timer != 0 && msg.wParam.0 == timer {
                    let Some((mods, vk)) = retry else { continue };
                    if !try_register(PREFERRED_HOTKEY_ID, mods, vk) {
                        continue;
                    }
                    if chosen.is_some() {
                        // SAFETY: the stand-in this thread registered; the first chord replaces it.
                        let _ = unsafe { UnregisterHotKey(None, KILL_HOTKEY_ID) };
                    }
                    // SAFETY: the thread timer this thread set.
                    let _ = unsafe { KillTimer(None, timer) };
                    timer = 0;
                    // the daemon notices and logs it (serve.rs, hekaton-stop-key-watch)
                    set_current(&current, Some(candidates[0].name.clone()));
                }
            }
        })
        .map_err(|e| BackendError::Os(format!("could not start the hotkey thread: {e}")))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| BackendError::Timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chords() -> Vec<HotkeyChord> {
        hekaton_core::daemon::hotkey_candidates()
    }

    #[test]
    fn a_press_under_either_id_is_the_kill_hotkey() {
        assert!(is_kill_press(KILL_HOTKEY_ID as usize));
        assert!(is_kill_press(PREFERRED_HOTKEY_ID as usize));
        assert!(!is_kill_press(0));
        assert!(!is_kill_press(KILL_HOTKEY_ID as usize + 2));
    }

    #[test]
    fn the_first_chord_is_tried_again_only_while_it_is_not_in_force() {
        let f12 = Some((MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0, 0x7B));
        assert_eq!(retry_target(&chords(), Some(0)), None);
        assert_eq!(retry_target(&chords(), Some(1)), f12);
        assert_eq!(retry_target(&chords(), Some(2)), f12);
        assert_eq!(retry_target(&chords(), None), f12);
        assert_eq!(retry_target(&[], None), None);
        let unmappable = vec![HotkeyChord {
            name: "ctrl+alt".into(),
            keys: vec![Key::Ctrl, Key::Alt],
        }];
        assert_eq!(retry_target(&unmappable, None), None);
    }

    #[test]
    fn modifiers_become_a_mask_and_the_last_key_the_vk() {
        let f12 = chord_to_mods_vk(&[Key::Ctrl, Key::Alt, Key::Shift, Key::F(12)]);
        assert_eq!(f12, Some((MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0, 0x7B)));
        let pause = chord_to_mods_vk(&[Key::Ctrl, Key::Alt, Key::Shift, Key::Pause]);
        assert_eq!(pause, Some((MOD_CONTROL.0 | MOD_ALT.0 | MOD_SHIFT.0, 0x13)));
        let win_k = chord_to_mods_vk(&[Key::Ctrl, Key::Shift, Key::Meta, Key::Char('k')]);
        assert_eq!(win_k, Some((MOD_CONTROL.0 | MOD_SHIFT.0 | MOD_WIN.0, 0x4B)));
    }

    #[test]
    fn the_key_may_come_anywhere_in_the_list() {
        assert_eq!(
            chord_to_mods_vk(&[Key::F(12), Key::Ctrl]),
            Some((MOD_CONTROL.0, 0x7B))
        );
        assert_eq!(chord_to_mods_vk(&[Key::Escape]), Some((0, 0x1B)));
    }

    #[test]
    fn chords_without_exactly_one_key_are_rejected() {
        assert_eq!(chord_to_mods_vk(&[]), None);
        assert_eq!(chord_to_mods_vk(&[Key::Ctrl, Key::Alt]), None);
        assert_eq!(
            chord_to_mods_vk(&[Key::Ctrl, Key::Char('a'), Key::Char('b')]),
            None
        );
    }

    #[test]
    fn the_python_candidates_all_map() {
        // The three chords daemon.py tried, in its order.
        let chords = [
            [Key::Ctrl, Key::Alt, Key::Shift, Key::F(12)].as_slice(),
            [Key::Ctrl, Key::Alt, Key::Shift, Key::Pause].as_slice(),
            [Key::Ctrl, Key::Shift, Key::Meta, Key::Char('k')].as_slice(),
        ];
        assert!(chords.iter().all(|c| chord_to_mods_vk(c).is_some()));
    }
}
