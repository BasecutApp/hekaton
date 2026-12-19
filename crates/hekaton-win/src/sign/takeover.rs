//! Hand-back (2026-12-18): the moment a person moves the mouse, clicks, scrolls or types while
//! Hekaton drives, Hekaton stops, the same stop as the stop key. Before this, Hekaton only noticed a
//! person when its next step began (the human gate), waited up to 6 s for them, and an action list
//! already running went on to the end: "whenever I take over my mouse, it's still trying to drive".
//!
//! A low-level mouse hook (`WH_MOUSE_LL`) is put in place when Hekaton starts driving and taken out
//! [`HOLD`] after its last acting step, so a person who takes over while the
//! model is still thinking about its next step is heard too. With `hand_back = all` a low-level
//! keyboard hook (`WH_KEYBOARD_LL`) joins it, so typing takes over too; that one is off by default,
//! for the reason SECURITY.md gives (a keyboard hook is what a keylogger uses). The hooks keep nothing, look only at
//! the event's kind, its point and the tag, and always pass the event on. Hekaton's own input carries
//! [`super::OURS`] in `dwExtraInfo` and never counts. Windows' "injected" flag is not used: input
//! from Parsec and other remote tools is injected too, and a remote person must be able to take over.
//!
//! What counts:
//! - the pointer more than [`MOVE_PX`] from where Hekaton last put it (or where it was when the
//!   hooks went in), so a mouse that is only bumped does not stop anything;
//! - any button, wheel or tilt;
//! - with `hand_back = all`, a key press, except modifier keys on their own and chords with Ctrl, Alt or Win, so the talk
//!   bar's own keys (Ctrl+Shift+Space) and the stop key's Shift+Esc keep their own meaning.
//!
//! Input Windows sends on Hekaton's behalf is Hekaton's too (2026-12-19, TurboCASH's language list):
//! an accessibility action such as a classic list item's default action "Double Click" makes
//! Windows' accessibility layer move the pointer and click by itself, injected and without
//! Hekaton's tag. So injected input that arrives while Hekaton's own accessibility call runs, or
//! within [`OWN_CALL_GRACE`] after it, counts as Hekaton's ([`own_call`]). Input that is not injected
//! (a real mouse or keyboard) always counts as a person, also during such a call; injected input
//! outside it (Parsec, a remote person) still counts as a person, as before.
//!
//! The stop runs on this thread, outside the hook: it lets go of anything Hekaton holds, which sends
//! input, and no input may be sent from inside a hook.

use std::cell::RefCell;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use hekaton_core::backend::{BackendError, BackendResult};
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_LCONTROL, VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_RCONTROL, VK_RMENU,
    VK_RSHIFT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW,
    PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WH_MOUSE_LL, WM_APP, WM_KEYDOWN, WM_KEYUP, WM_MOUSEMOVE, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::PCWSTR;

use super::OURS;

/// The hooks stay in this long after Hekaton's last acting step: the gap while the model thinks
/// about its next step. A person who takes over in that gap stops the next step before it starts.
pub(crate) const HOLD: Duration = Duration::from_secs(20);

/// The pointer must be more than this far (in pixels, either axis) from where Hekaton put it.
pub(crate) const MOVE_PX: i32 = 3;

/// Injected input this soon after Hekaton's own accessibility call is still that call's: Windows
/// delivers the events to the hook a little after the call returns.
pub(crate) const OWN_CALL_GRACE: Duration = Duration::from_millis(500);

/// Hekaton's own accessibility calls in flight, and until when (ms on [`own_clock`]) the last one's
/// grace lasts. Set by `uia_ops::perform`, read by the hooks.
static OWN_CALLS: AtomicU64 = AtomicU64::new(0);
static OWN_UNTIL_MS: AtomicU64 = AtomicU64::new(0);

fn own_clock() -> u64 {
    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    u64::try_from(
        BASE.get_or_init(std::time::Instant::now)
            .elapsed()
            .as_millis(),
    )
    .unwrap_or(u64::MAX)
}

/// Marks Hekaton's own accessibility call while it lives: input Windows injects for it is
/// Hekaton's. Ends with [`OWN_CALL_GRACE`] to spare.
pub(crate) struct OwnCall;

/// Start marking one accessibility call (see [`OwnCall`]).
pub(crate) fn own_call() -> OwnCall {
    OWN_CALLS.fetch_add(1, Ordering::SeqCst);
    OwnCall
}

impl Drop for OwnCall {
    fn drop(&mut self) {
        let until =
            own_clock().saturating_add(u64::try_from(OWN_CALL_GRACE.as_millis()).unwrap_or(0));
        OWN_UNTIL_MS.fetch_max(until, Ordering::SeqCst);
        OWN_CALLS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Is an own accessibility call running, or did one end within its grace?
pub(crate) fn own_call_now() -> bool {
    OWN_CALLS.load(Ordering::SeqCst) > 0 || own_clock() < OWN_UNTIL_MS.load(Ordering::SeqCst)
}

/// Is this input Hekaton's: tagged by Hekaton, or injected while Hekaton's own accessibility call
/// runs. Real (not injected) input is never Hekaton's.
pub(crate) fn is_ours(tagged: bool, injected: bool, own_call: bool) -> bool {
    tagged || (injected && own_call)
}

const WM_ARM: u32 = WM_APP + 21;
const WM_DISARM: u32 = WM_APP + 22;
const WM_FIRE: u32 = WM_APP + 23;

/// How many low-level hooks this process has in place for hand-back right now (0, 1, or 2 with keys).
pub(crate) static HOOKS_IN_PLACE: AtomicU64 = AtomicU64::new(0);

/// One input event, as far as hand-back cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Event {
    /// The pointer is now at this point.
    Move(i32, i32),
    /// A button, the wheel or a tilt.
    Button,
    /// A key went down (`true`) or up, by its virtual-key code.
    Key(u16, bool),
}

/// Tells a person's input from Hekaton's and decides when it is a takeover. No OS calls: the hooks
/// feed it, tests feed it by hand.
#[derive(Debug, Default)]
pub(crate) struct Detector {
    /// Where Hekaton last put the pointer, or where it was when listening began.
    anchor: Option<(i32, i32)>,
    /// Ctrl, Alt or Win held by the person (a chord is not a takeover).
    chord: u8,
    fired: bool,
}

fn modifier(vk: u16) -> Option<u8> {
    let is = |k: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| k.0 == vk;
    if [VK_CONTROL, VK_LCONTROL, VK_RCONTROL].into_iter().any(is) {
        Some(1)
    } else if [VK_MENU, VK_LMENU, VK_RMENU].into_iter().any(is) {
        Some(2)
    } else if [VK_LWIN, VK_RWIN].into_iter().any(is) {
        Some(4)
    } else if [VK_SHIFT, VK_LSHIFT, VK_RSHIFT].into_iter().any(is) {
        Some(0)
    } else {
        None
    }
}

impl Detector {
    /// Start listening with the pointer at `at`.
    pub(crate) fn reset(&mut self, at: Option<(i32, i32)>) {
        *self = Self {
            anchor: at,
            ..Self::default()
        };
    }

    /// One event; `ours` when it carries Hekaton's tag. True once, at the event that is a takeover.
    pub(crate) fn on(&mut self, event: Event, ours: bool) -> bool {
        if ours {
            if let Event::Move(x, y) = event {
                self.anchor = Some((x, y));
            }
            // Hekaton acts again (the person said go on): the next takeover counts again.
            self.fired = false;
            return false;
        }
        let person = match event {
            Event::Move(x, y) => match self.anchor {
                Some((ax, ay)) => (x - ax).abs() > MOVE_PX || (y - ay).abs() > MOVE_PX,
                None => {
                    self.anchor = Some((x, y));
                    false
                }
            },
            Event::Button => true,
            Event::Key(vk, down) => match modifier(vk) {
                Some(bit) => {
                    if down {
                        self.chord |= bit;
                    } else {
                        self.chord &= !bit;
                    }
                    false
                }
                None => down && self.chord == 0,
            },
        };
        if person && !self.fired {
            self.fired = true;
            return true;
        }
        false
    }
}

thread_local! {
    /// The hooks' state. Both hook procedures run on the listener thread, which installed them.
    static STATE: RefCell<Option<(Detector, u32)>> = const { RefCell::new(None) };
}

fn feed(event: Event, ours: bool) {
    STATE.with(|s| {
        if let Some((det, tid)) = s.borrow_mut().as_mut()
            && det.on(event, ours)
        {
            // SAFETY: posts a plain message to our own live thread.
            let _ = unsafe { PostThreadMessageW(*tid, WM_FIRE, WPARAM(0), LPARAM(0)) };
        }
    });
}

extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_MOUSE_LL with HC_ACTION, lparam points at a live MSLLHOOKSTRUCT.
        let m = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        let event = if wparam.0 as u32 == WM_MOUSEMOVE {
            Event::Move(m.pt.x, m.pt.y)
        } else {
            Event::Button
        };
        let injected = m.flags & LLMHF_INJECTED != 0;
        feed(
            event,
            is_ours(m.dwExtraInfo == OURS, injected, injected && own_call_now()),
        );
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

extern "system" fn key_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL with HC_ACTION, lparam points at a live KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        if down || msg == WM_KEYUP || msg == WM_SYSKEYUP {
            let injected = k.flags.0 & LLKHF_INJECTED.0 != 0;
            feed(
                Event::Key(u16::try_from(k.vkCode).unwrap_or(0), down),
                is_ours(k.dwExtraInfo == OURS, injected, injected && own_call_now()),
            );
        }
    }
    // SAFETY: passes the event on unchanged, as every hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// The listener thread: arms and disarms on request, calls `on_takeover` when a person takes over.
pub(crate) struct Listener {
    tid: u32,
}

impl Listener {
    /// Start the thread. `keys`: hear key presses too (a keyboard hook while listening).
    pub(crate) fn start(
        keys: bool,
        on_takeover: Arc<dyn Fn() + Send + Sync>,
    ) -> BackendResult<Self> {
        let (tx, rx) = mpsc::channel::<u32>();
        std::thread::Builder::new()
            .name("hekaton-hand-back".into())
            .spawn(move || run(keys, on_takeover, tx))
            .map_err(|e| BackendError::Os(format!("could not start the hand-back thread: {e}")))?;
        let tid = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| BackendError::Timeout)?;
        Ok(Self { tid })
    }

    /// Start listening (Hekaton started driving). Again while listening: nothing changes.
    pub(crate) fn arm(&self) {
        post(self.tid, WM_ARM);
    }

    /// Stop listening.
    pub(crate) fn disarm(&self) {
        post(self.tid, WM_DISARM);
    }
}

fn post(tid: u32, msg: u32) {
    // SAFETY: posts a plain message to a live thread of ours.
    let _ = unsafe { PostThreadMessageW(tid, msg, WPARAM(0), LPARAM(0)) };
}

fn pointer() -> Option<(i32, i32)> {
    let mut p = POINT::default();
    // SAFETY: writes the pointer position into a live POINT.
    unsafe { GetCursorPos(&mut p) }.ok().map(|()| (p.x, p.y))
}

fn unhook(hooks: &mut Vec<HHOOK>) {
    for h in hooks.drain(..) {
        // SAFETY: a hook this thread installed.
        let _ = unsafe { UnhookWindowsHookEx(h) };
        HOOKS_IN_PLACE.fetch_sub(1, Ordering::SeqCst);
    }
}

fn run(keys: bool, on_takeover: Arc<dyn Fn() + Send + Sync>, tx: mpsc::Sender<u32>) {
    // SAFETY: no arguments; the id of this thread.
    let tid = unsafe { GetCurrentThreadId() };
    let mut msg = MSG::default();
    // SAFETY: a non-blocking peek on our own queue creates it before anyone posts.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    let _ = tx.send(tid);
    let mut hooks: Vec<HHOOK> = Vec::new();
    STATE.with(|s| *s.borrow_mut() = Some((Detector::default(), tid)));
    // SAFETY: `msg` is a live MSG; GetMessageW blocks and returns <= 0 to end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_ARM => {
                if hooks.is_empty() {
                    let at = pointer();
                    STATE.with(|s| {
                        if let Some((det, _)) = s.borrow_mut().as_mut() {
                            det.reset(at);
                        }
                    });
                }
                // Windows drops a low-level hook whose procedure was late once (a starved CPU),
                // without a word: put the hooks back at every arm (hk-review 12). Microseconds.
                unhook(&mut hooks);
                // SAFETY: our own module handle; the hook procedures live in this binary.
                let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok();
                let kinds = [
                    (WH_MOUSE_LL, mouse_proc as extern "system" fn(_, _, _) -> _),
                    (WH_KEYBOARD_LL, key_proc),
                ];
                for (kind, proc_) in kinds.into_iter().take(if keys { 2 } else { 1 }) {
                    // SAFETY: installs a hook whose procedure is a plain extern fn of this binary.
                    let put = unsafe {
                        SetWindowsHookExW(kind, Some(proc_), module.map(|m| m.into()), 0)
                    };
                    if let Ok(h) = put {
                        hooks.push(h);
                        HOOKS_IN_PLACE.fetch_add(1, Ordering::SeqCst);
                    }
                }
            }
            WM_DISARM => unhook(&mut hooks),
            WM_FIRE => {
                // a closed stderr must not end this thread: writeln! returns the error, eprintln! panics
                let _ = writeln!(
                    std::io::stderr(),
                    "hekaton: a person took over the mouse or keyboard, stopping"
                );
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| on_takeover()));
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

    const A: u16 = 0x41;

    fn armed() -> Detector {
        let mut d = Detector::default();
        d.reset(Some((500, 500)));
        d
    }

    /// TurboCASH's "Choose a language" list (2026-12-19 16:57): pressing a list item ran its
    /// default action "Double Click", and Windows' accessibility layer moved the pointer 600 px and
    /// clicked twice, injected, without Hekaton's tag. The old rule (only the tag is Hekaton's) took
    /// that for a person and paused Hekaton before its next step.
    fn accessibility_double_click(d: &mut Detector, own: bool) -> bool {
        let events = [
            Event::Move(1110, 652),
            Event::Button,
            Event::Button,
            Event::Button,
            Event::Button,
        ];
        let mut took = false;
        for e in events {
            took |= d.on(e, is_ours(false, true, own));
        }
        took
    }

    #[test]
    fn windows_input_for_hekatons_own_accessibility_call_is_not_a_person() {
        let mut old = armed();
        let mut took_old = false;
        for e in [Event::Move(1110, 652), Event::Button] {
            took_old |= old.on(e, false);
        }
        assert!(took_old, "the old rule paused here: the bug");
        let mut d = armed();
        assert!(!accessibility_double_click(&mut d, true));
        // the pointer is where Windows left it: a real move from there still counts
        assert!(d.on(Event::Move(1200, 652), is_ours(false, false, true)));
    }

    #[test]
    fn injected_input_outside_an_own_call_is_still_a_person() {
        // Parsec and other remote tools inject: a remote person must still be able to take over
        let mut d = armed();
        assert!(accessibility_double_click(&mut d, false));
    }

    #[test]
    fn real_input_during_an_own_call_is_a_person() {
        let mut d = armed();
        assert!(d.on(Event::Button, is_ours(false, false, true)));
        let mut d = armed();
        assert!(d.on(Event::Move(560, 500), is_ours(false, false, true)));
    }

    #[test]
    fn an_own_call_counts_while_it_runs_and_for_its_grace() {
        let call = own_call();
        assert!(own_call_now());
        drop(call);
        assert!(own_call_now(), "inside the grace");
        std::thread::sleep(OWN_CALL_GRACE + Duration::from_millis(60));
        assert!(!own_call_now());
    }

    #[test]
    fn the_first_real_move_is_a_takeover() {
        let mut d = armed();
        assert!(d.on(Event::Move(520, 500), false));
    }

    #[test]
    fn hekatons_own_moves_never_count_and_move_the_anchor() {
        let mut d = armed();
        assert!(!d.on(Event::Move(1200, 300), true));
        assert!(!d.on(Event::Button, true));
        assert!(!d.on(Event::Key(A, true), true));
        // the person's event right where Hekaton left the pointer is no takeover
        assert!(!d.on(Event::Move(1201, 302), false));
        assert!(d.on(Event::Move(1190, 300), false));
    }

    #[test]
    fn a_bump_of_a_few_pixels_is_not_a_takeover() {
        let mut d = armed();
        assert!(!d.on(Event::Move(503, 497), false));
        assert!(!d.on(Event::Move(501, 502), false));
    }

    #[test]
    fn a_click_wheel_or_key_is_a_takeover() {
        for e in [Event::Button, Event::Key(A, true)] {
            let mut d = armed();
            assert!(d.on(e, false), "{e:?}");
        }
    }

    #[test]
    fn it_fires_once_until_hekaton_acts_again() {
        let mut d = armed();
        assert!(d.on(Event::Button, false));
        assert!(!d.on(Event::Button, false));
        assert!(!d.on(Event::Move(0, 0), false));
        assert!(!d.on(Event::Move(700, 700), true), "resumed: Hekaton moves");
        assert!(d.on(Event::Button, false), "a new takeover counts");
        d.reset(Some((0, 0)));
        assert!(d.on(Event::Button, false), "and after a new arm");
    }

    #[test]
    fn chords_and_lone_modifiers_are_not_a_takeover() {
        let mut d = armed();
        let (ctrl, shift, space) = (VK_LCONTROL.0, VK_LSHIFT.0, 0x20);
        assert!(!d.on(Event::Key(ctrl, true), false));
        assert!(!d.on(Event::Key(shift, true), false));
        assert!(
            !d.on(Event::Key(space, true), false),
            "Ctrl+Shift+Space: the talk bar's key"
        );
        assert!(!d.on(Event::Key(space, false), false));
        assert!(!d.on(Event::Key(ctrl, false), false));
        assert!(!d.on(Event::Key(shift, false), false));
        assert!(d.on(Event::Key(A, true), false), "plain typing is");
    }

    #[test]
    fn shift_with_a_key_is_typing_and_counts() {
        let mut d = armed();
        assert!(!d.on(Event::Key(VK_SHIFT.0, true), false));
        assert!(d.on(Event::Key(A, true), false));
    }

    #[test]
    fn with_no_known_pointer_the_first_move_sets_the_anchor() {
        let mut d = Detector::default();
        d.reset(None);
        assert!(!d.on(Event::Move(10, 10), false));
        assert!(d.on(Event::Move(30, 10), false));
    }

    /// A live listener puts its hooks in when armed and takes them out when disarmed: by default
    /// only the mouse hook, the keyboard one only with `hand_back = all`. Installs hooks for a
    /// moment; sends no input and draws nothing.
    #[test]
    fn arming_puts_the_hooks_in_and_disarming_takes_them_out() {
        let settle = || std::thread::sleep(Duration::from_millis(100));
        for (keys, n) in [(false, 1), (true, 2)] {
            let l = Listener::start(keys, Arc::new(|| {})).expect("listener");
            let before = HOOKS_IN_PLACE.load(Ordering::SeqCst);
            l.arm();
            l.arm();
            settle();
            assert_eq!(
                HOOKS_IN_PLACE.load(Ordering::SeqCst),
                before + n,
                "keys={keys}"
            );
            l.disarm();
            settle();
            assert_eq!(HOOKS_IN_PLACE.load(Ordering::SeqCst), before);
        }
    }
}
