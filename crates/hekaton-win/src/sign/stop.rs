//! The simple stop (0.5.1): Shift+Esc (the default), Esc 3 times, Esc held, or Pause, heard only
//! while the sign is up.
//!
//! Shift+Esc and Pause use `RegisterHotKey`: no keyboard hook. Only the Esc modes, which an owner
//! has to pick, use a low-level keyboard hook (`WH_KEYBOARD_LL`). Windows hands such a hook every key
//! press on the desktop, so it is installed when Hekaton starts driving and removed when the sign
//! goes down (SECURITY.md says so). The hook looks at Esc only, keeps nothing, and always passes
//! the key on: the app still gets every press, the person's and Hekaton's.
//!
//! Hekaton marks its own input (`dwExtraInfo` = [`super::OURS`]), so the AI pressing Esc never
//! counts. Windows' own "injected" flag is not used for that: input from Parsec and other remote
//! tools is injected too, and a remote person must be able to stop Hekaton.
//!
//! Pause and Shift+Esc use `RegisterHotKey`, also only while driving. It cannot tell who pressed,
//! so a press within [`OWN_PRESS_WINDOW`] of Hekaton's own press of that key is ignored.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use hekaton_core::backend::{BackendError, BackendResult, StopKey};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
    VK_PAUSE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_APP, WM_HOTKEY, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::PCWSTR;

use super::OURS;

/// 3 presses of Esc must fall within this.
pub(crate) const ESC3_WINDOW_MS: u32 = 1000;
/// Esc must be held this long.
pub(crate) const HOLD_MS: u32 = 1000;
/// A hotkey press this soon after Hekaton pressed the same key is Hekaton's.
pub(crate) const OWN_PRESS_WINDOW: Duration = Duration::from_millis(250);

const WM_ARM: u32 = WM_APP + 11;
const WM_DISARM: u32 = WM_APP + 12;
const WM_FIRE: u32 = WM_APP + 13;
const HOTKEY_ID: i32 = 0x57_49;

/// How many low-level keyboard hooks this process has in place right now (0 or 1). Read by
/// tests and the sign's log line; the hook exists only in the Esc modes, only while driving.
pub(crate) static HOOKS_IN_PLACE: AtomicU64 = AtomicU64::new(0);

/// Watches one key's presses and says when they add up to a stop. Times are the hook's
/// millisecond ticks; they wrap, so only differences are used.
#[derive(Debug)]
pub(crate) struct EscDetector {
    mode: StopKey,
    presses: Vec<u32>,
    down_since: Option<u32>,
    fired: bool,
}

impl EscDetector {
    pub(crate) fn new(mode: StopKey) -> Self {
        Self {
            mode,
            presses: Vec::with_capacity(3),
            down_since: None,
            fired: false,
        }
    }

    /// One Esc event from a person. True when this event is the stop.
    pub(crate) fn on_key(&mut self, down: bool, t: u32) -> bool {
        if !down {
            self.down_since = None;
            self.fired = false;
            return false;
        }
        let repeat = self.down_since.is_some();
        match self.mode {
            StopKey::Esc3 => {
                if repeat {
                    return false;
                }
                self.down_since = Some(t);
                self.presses
                    .retain(|&p| t.wrapping_sub(p) <= ESC3_WINDOW_MS);
                self.presses.push(t);
                if self.presses.len() >= 3 {
                    self.presses.clear();
                    return true;
                }
                false
            }
            StopKey::EscHold => {
                let since = *self.down_since.get_or_insert(t);
                if !self.fired && t.wrapping_sub(since) >= HOLD_MS {
                    self.fired = true;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Forget everything (the sign went down).
    pub(crate) fn reset(&mut self) {
        self.presses.clear();
        self.down_since = None;
        self.fired = false;
    }
}

/// When Hekaton itself last pressed Esc and Pause, for the hotkey modes.
#[derive(Debug, Default)]
pub(crate) struct OwnPresses {
    esc_ms: AtomicU64,
    pause_ms: AtomicU64,
}

impl OwnPresses {
    /// Hekaton is about to press `vk` (`now_ms` from the sign's clock, never 0).
    pub(crate) fn note(&self, vk: u16, now_ms: u64) {
        if vk == VK_ESCAPE.0 {
            self.esc_ms.store(now_ms, Ordering::Relaxed);
        } else if vk == VK_PAUSE.0 {
            self.pause_ms.store(now_ms, Ordering::Relaxed);
        }
    }

    /// Did Hekaton press the key `mode` listens for in the last [`OWN_PRESS_WINDOW`]?
    pub(crate) fn recent(&self, mode: StopKey, now_ms: u64) -> bool {
        let at = match mode {
            StopKey::Pause => self.pause_ms.load(Ordering::Relaxed),
            StopKey::ShiftEsc => self.esc_ms.load(Ordering::Relaxed),
            _ => return false,
        };
        at != 0 && now_ms.saturating_sub(at) <= OWN_PRESS_WINDOW.as_millis() as u64
    }
}

/// The modifier mask and key a hotkey mode registers.
pub(crate) fn hotkey_of(mode: StopKey) -> Option<(u32, u32)> {
    match mode {
        StopKey::Pause => Some((0, u32::from(VK_PAUSE.0))),
        StopKey::ShiftEsc => Some((MOD_SHIFT.0, u32::from(VK_ESCAPE.0))),
        _ => None,
    }
}

thread_local! {
    /// The hook's state. The hook procedure runs on the listener thread, which installed it.
    static HOOK: RefCell<Option<(EscDetector, u32)>> = const { RefCell::new(None) };
}

/// The low-level keyboard hook. Looks at Esc only and always passes the key on.
extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points at a live KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if k.vkCode == u32::from(VK_ESCAPE.0) && k.dwExtraInfo != OURS {
            let msg = wparam.0 as u32;
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if down || up {
                HOOK.with(|h| {
                    if let Some((det, tid)) = h.borrow_mut().as_mut()
                        && det.on_key(down, k.time)
                    {
                        // Act outside the hook: the stop sends input, which must not happen here.
                        // SAFETY: posts a plain message to our own live thread.
                        let _ = unsafe { PostThreadMessageW(*tid, WM_FIRE, WPARAM(0), LPARAM(0)) };
                    }
                });
            }
        }
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The listener thread: arms and disarms on request, calls `on_stop` when a person stops Hekaton.
pub(crate) struct Listener {
    tid: u32,
}

impl Listener {
    /// Start the thread for `mode`. `now_ms` is the sign's clock, for the own-press check.
    pub(crate) fn start(
        mode: StopKey,
        own: Arc<OwnPresses>,
        now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
        on_stop: Arc<dyn Fn() + Send + Sync>,
    ) -> BackendResult<Self> {
        let (tx, rx) = mpsc::channel::<u32>();
        std::thread::Builder::new()
            .name("hekaton-stop-key".into())
            .spawn(move || run(mode, own, now_ms, on_stop, tx))
            .map_err(|e| BackendError::Os(format!("could not start the stop-key thread: {e}")))?;
        let tid = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| BackendError::Timeout)?;
        Ok(Self { tid })
    }

    /// Start listening (the sign went up).
    pub(crate) fn arm(&self) {
        post(self.tid, WM_ARM);
    }

    /// Stop listening (the sign went down).
    pub(crate) fn disarm(&self) {
        post(self.tid, WM_DISARM);
    }
}

fn post(tid: u32, msg: u32) {
    // SAFETY: posts a plain message to a live thread of ours.
    let _ = unsafe { PostThreadMessageW(tid, msg, WPARAM(0), LPARAM(0)) };
}

fn run(
    mode: StopKey,
    own: Arc<OwnPresses>,
    now_ms: Arc<dyn Fn() -> u64 + Send + Sync>,
    on_stop: Arc<dyn Fn() + Send + Sync>,
    tx: mpsc::Sender<u32>,
) {
    // SAFETY: no arguments; the id of this thread.
    let tid = unsafe { GetCurrentThreadId() };
    let mut msg = MSG::default();
    // Make sure this thread has a message queue before anyone posts to it.
    // SAFETY: a non-blocking peek on our own queue creates it.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PeekMessageW(
            &mut msg,
            None,
            0,
            0,
            windows::Win32::UI::WindowsAndMessaging::PM_NOREMOVE,
        );
    }
    let _ = tx.send(tid);
    let mut hook: Option<HHOOK> = None;
    let mut hotkey = false;
    HOOK.with(|h| *h.borrow_mut() = Some((EscDetector::new(mode), tid)));
    // SAFETY: `msg` is a live MSG; GetMessageW blocks and returns <= 0 to end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_ARM => match mode {
                m if m.needs_hook() && hook.is_none() => {
                    HOOK.with(|h| {
                        if let Some((det, _)) = h.borrow_mut().as_mut() {
                            det.reset();
                        }
                    });
                    // SAFETY: our own module handle; the hook procedure lives in this binary.
                    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok();
                    // SAFETY: installs a hook whose procedure is a plain extern fn of this binary.
                    hook = unsafe {
                        SetWindowsHookExW(
                            WH_KEYBOARD_LL,
                            Some(hook_proc),
                            module.map(|m| m.into()),
                            0,
                        )
                    }
                    .ok();
                    if hook.is_some() {
                        HOOKS_IN_PLACE.fetch_add(1, Ordering::SeqCst);
                    }
                }
                StopKey::Pause | StopKey::ShiftEsc if !hotkey => {
                    if let Some((mods, vk)) = hotkey_of(mode) {
                        // SAFETY: registers a hotkey on this thread's queue; a refusal is an Err.
                        hotkey = unsafe {
                            RegisterHotKey(
                                None,
                                HOTKEY_ID,
                                HOT_KEY_MODIFIERS(mods) | MOD_NOREPEAT,
                                vk,
                            )
                        }
                        .is_ok();
                    }
                }
                _ => {}
            },
            WM_DISARM => {
                if let Some(h) = hook.take() {
                    // SAFETY: a hook this thread installed.
                    let _ = unsafe { UnhookWindowsHookEx(h) };
                    HOOKS_IN_PLACE.fetch_sub(1, Ordering::SeqCst);
                }
                if hotkey {
                    // SAFETY: the hotkey this thread registered.
                    let _ = unsafe { UnregisterHotKey(None, HOTKEY_ID) };
                    hotkey = false;
                }
            }
            WM_HOTKEY if msg.wParam.0 == HOTKEY_ID as usize => {
                if !own.recent(mode, now_ms()) {
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_stop()));
                }
            }
            WM_FIRE => {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_stop()));
            }
            _ => {
                // SAFETY: standard dispatch of a message this thread received.
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_escapes_within_a_second_stop() {
        let mut d = EscDetector::new(StopKey::Esc3);
        assert!(!d.on_key(true, 1000));
        assert!(!d.on_key(false, 1050));
        assert!(!d.on_key(true, 1300));
        assert!(!d.on_key(false, 1350));
        assert!(d.on_key(true, 1600));
    }

    #[test]
    fn three_slow_escapes_do_not_stop() {
        let mut d = EscDetector::new(StopKey::Esc3);
        for t in [0u32, 600, 1200, 1800, 2400] {
            assert!(!d.on_key(true, t), "{t}");
            assert!(!d.on_key(false, t + 50));
        }
    }

    #[test]
    fn auto_repeat_of_one_held_escape_is_not_three_presses() {
        let mut d = EscDetector::new(StopKey::Esc3);
        assert!(!d.on_key(true, 0));
        for t in (500..900).step_by(33) {
            assert!(!d.on_key(true, t), "repeat at {t}");
        }
    }

    #[test]
    fn the_tick_count_wrapping_does_not_break_the_window() {
        let mut d = EscDetector::new(StopKey::Esc3);
        let base = u32::MAX - 300;
        assert!(!d.on_key(true, base));
        d.on_key(false, base + 10);
        assert!(!d.on_key(true, base.wrapping_add(250)));
        d.on_key(false, base.wrapping_add(260));
        assert!(d.on_key(true, base.wrapping_add(500)));
    }

    #[test]
    fn after_a_stop_it_takes_three_more() {
        let mut d = EscDetector::new(StopKey::Esc3);
        for t in [0, 100, 200] {
            d.on_key(true, t);
            d.on_key(false, t + 20);
        }
        assert!(!d.on_key(true, 300));
        d.on_key(false, 320);
        assert!(!d.on_key(true, 400));
    }

    #[test]
    fn a_held_escape_stops_after_a_second_once() {
        let mut d = EscDetector::new(StopKey::EscHold);
        assert!(!d.on_key(true, 0));
        assert!(!d.on_key(true, 533));
        assert!(!d.on_key(true, 966));
        assert!(d.on_key(true, 1000));
        assert!(!d.on_key(true, 1033), "fires once per hold");
        assert!(!d.on_key(false, 1100));
        assert!(!d.on_key(true, 1200), "a new hold starts over");
    }

    #[test]
    fn taps_never_count_as_a_hold() {
        let mut d = EscDetector::new(StopKey::EscHold);
        for t in (0..3000).step_by(200) {
            assert!(!d.on_key(true, t));
            assert!(!d.on_key(false, t + 80));
        }
    }

    #[test]
    fn hotkey_modes_ignore_hekatons_own_recent_press() {
        let own = OwnPresses::default();
        assert!(!own.recent(StopKey::Pause, 10_000));
        own.note(VK_PAUSE.0, 10_000);
        assert!(own.recent(StopKey::Pause, 10_100));
        assert!(!own.recent(StopKey::Pause, 10_400));
        assert!(!own.recent(StopKey::ShiftEsc, 10_100), "Pause is not Esc");
        own.note(VK_ESCAPE.0, 20_000);
        assert!(own.recent(StopKey::ShiftEsc, 20_200));
        assert!(
            !own.recent(StopKey::Esc3, 20_200),
            "hook modes use the tag instead"
        );
    }

    #[test]
    fn only_the_esc_modes_install_a_keyboard_hook() {
        assert!(!StopKey::ShiftEsc.needs_hook(), "the default: no hook");
        assert!(!StopKey::Pause.needs_hook());
        assert!(!StopKey::Off.needs_hook());
        assert!(StopKey::Esc3.needs_hook());
        assert!(StopKey::EscHold.needs_hook());
    }

    /// A live listener in the default mode (Shift+Esc), armed as when driving: no keyboard hook
    /// is put in place. The same listener in Esc 3 mode does put one in, and takes it out again.
    #[test]
    fn the_default_stop_key_installs_no_keyboard_hook_while_driving() {
        assert_eq!(hotkey_of(StopKey::ShiftEsc), Some((MOD_SHIFT.0, 0x1B)));
        let quiet = || Arc::new(OwnPresses::default());
        let clock: Arc<dyn Fn() -> u64 + Send + Sync> = Arc::new(|| 0);
        let settle = || std::thread::sleep(Duration::from_millis(100));
        let shift = Listener::start(StopKey::ShiftEsc, quiet(), clock.clone(), Arc::new(|| {}))
            .expect("listener");
        shift.arm();
        settle();
        assert_eq!(
            HOOKS_IN_PLACE.load(Ordering::SeqCst),
            0,
            "Shift+Esc: no hook"
        );
        shift.disarm();
        let esc =
            Listener::start(StopKey::Esc3, quiet(), clock, Arc::new(|| {})).expect("listener");
        esc.arm();
        settle();
        assert_eq!(
            HOOKS_IN_PLACE.load(Ordering::SeqCst),
            1,
            "Esc 3: hook while driving"
        );
        esc.disarm();
        settle();
        assert_eq!(HOOKS_IN_PLACE.load(Ordering::SeqCst), 0, "and gone after");
    }

    #[test]
    fn hotkey_modes_register_the_right_keys() {
        assert_eq!(hotkey_of(StopKey::Pause), Some((0, 0x13)));
        assert_eq!(hotkey_of(StopKey::ShiftEsc), Some((MOD_SHIFT.0, 0x1B)));
        assert_eq!(hotkey_of(StopKey::Esc3), None);
        assert_eq!(hotkey_of(StopKey::Off), None);
    }
}
