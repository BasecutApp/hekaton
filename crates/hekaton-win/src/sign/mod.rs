//! The "AI is driving" sign and the simple stop (0.5.1; the edge glow is the default look since 0.6.1).
//!
//! From the first action of a job to its end, the sign shows on the monitor Hekaton acts on, the
//! pointer becomes the Hekaton pointer, and the stop key is listened for. A program that knows when a job
//! starts and ends says so ([`Sign::job`], with a heartbeat that runs out); for everyone else a job
//! is over [`HOLD`] after the last action, or sooner when the person goes back to work. 2026-12-17: at
//! 1.5 s the sign and the pointer went and came back at 450 of 577 pauses in which a model was
//! thinking; 99.7% of those pauses are under 10 s. Owner settings
//! only (`driving_sign`, `driving_cursor`, `stop_key`); a call can never change them.
//!
//! What the AI receives does not change:
//! - every sign window is excluded from capture before it is shown ([`view`]), so Desktop
//!   Duplication and GDI (Hekaton's two capture paths) never contain it, and the settle check,
//!   which compares pixels, never sees it move;
//! - the pointer is not in either capture path ([`cursor`]);
//! - the AI's path pays one clock read and two atomic operations per acting step, plus one posted
//!   message when the sign goes up ([`Sign::driving`]); all drawing runs on the sign's own thread.

mod assets;
mod cursor;
pub(crate) mod draw;
mod font;
mod glow;
mod stop;
pub(crate) mod takeover;
mod view;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use hekaton_core::backend::{BackendError, BackendResult, DrivingSign, SignLook};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW,
    SetTimer, TranslateMessage, WM_APP, WM_TIMER,
};

pub(crate) use cursor::{GUARD, guard};
pub(crate) use stop::OwnPresses;

/// The tag Hekaton puts in `dwExtraInfo` of every key and mouse event it sends ("HEKA"), so the
/// stop hook can tell the AI's presses from a person's. Outside the pen and touch signature range
/// (`0xFF5157xx`), so no app takes our input for a pen.
pub(crate) const OURS: usize = 0x4845_4B41;

// The timing rules are shared with the Mac (`hekaton_core::signart`).
#[cfg(test)]
use hekaton_core::signart::BUSY_TICKS;
pub(crate) use hekaton_core::signart::HOLD;
use hekaton_core::signart::{END_AFTER_MS, JOB_MAX, MOUSE_RECENT, over};
/// The sign thread's timer while the sign is up.
const TICK_MS: u32 = 50;

const WM_SHOW: u32 = WM_APP + 1;
const WM_CLICK: u32 = WM_APP + 2;

/// What the AI's path and the sign thread share.
pub(crate) struct Shared {
    tid: u32,
    epoch: Instant,
    /// Milliseconds since `epoch` of the last acting step, plus 1 (0 = never).
    last_ms: AtomicU64,
    /// Milliseconds since `epoch` of the last mouse action, plus 1 (0 = never).
    mouse_ms: AtomicU64,
    showing: AtomicBool,
    /// When the running job is over unless it says more, in the same clock (0 = no job).
    job_ms: AtomicU64,
    /// When the sign goes down after a stop or the end of a job (0 = no end is near).
    end_ms: AtomicU64,
    /// The tick count of Windows at Hekaton's own last input or step.
    own_tick: AtomicU32,
    hold: Duration,
    /// Hekaton's own presses of Esc and Pause, for the hotkey stop modes.
    pub(crate) own: Arc<OwnPresses>,
    settings: DrivingSign,
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64 + 1
    }

    /// An acting step is coming. The whole cost on the AI's path: a clock read, a store, a swap,
    /// and a posted message only when the sign is not up yet.
    pub(crate) fn driving(&self) {
        self.last_ms.store(self.now_ms(), Ordering::Relaxed);
        self.end_ms.store(0, Ordering::Relaxed);
        self.sent();
        if !self.showing.swap(true, Ordering::AcqRel) {
            self.post(WM_SHOW, 0, 0);
        }
    }

    /// A job runs: the sign is up until `left` from now, unless the job says more or ends. `None`: the
    /// job is over or the person said stop, so the sign goes down and the pointer comes back.
    pub(crate) fn job(&self, left: Option<Duration>) {
        let now = self.now_ms();
        let Some(left) = left else {
            self.job_ms.store(0, Ordering::Relaxed);
            self.end_ms.store(now + END_AFTER_MS, Ordering::Relaxed);
            return;
        };
        if left.is_zero() {
            // `hekaton job end`: another app may still be acting (hk-review 16). A step in the last
            // moment keeps the sign up under the hold rule; otherwise it goes down as before.
            self.job_ms.store(0, Ordering::Relaxed);
            if !hekaton_core::signart::still_acting(self.since_ms(&self.last_ms)) {
                self.end_ms.store(now + END_AFTER_MS, Ordering::Relaxed);
            }
            return;
        }
        let left = left.min(JOB_MAX).as_millis() as u64;
        self.end_ms.store(0, Ordering::Relaxed);
        self.job_ms.store(now + left, Ordering::Relaxed);
        if !self.showing.swap(true, Ordering::AcqRel) {
            self.post(WM_SHOW, 0, 0);
        }
    }

    /// Hekaton sends input now, so what Windows counts as the last input is not the person's.
    pub(crate) fn sent(&self) {
        // SAFETY: no arguments; the milliseconds since Windows started.
        self.own_tick
            .store(unsafe { GetTickCount() }, Ordering::Relaxed);
    }

    /// Is the sign's work over? `person`: ticks in which the person used the PC since the last step.
    fn over(&self, person: u32) -> bool {
        let at = |v: &AtomicU64| v.load(Ordering::Relaxed);
        let (end, job) = (at(&self.end_ms), at(&self.job_ms));
        let quiet = self.since_ms(&self.last_ms);
        over(self.now_ms(), end, job, quiet, self.hold, person)
    }

    /// Hekaton moved or clicked the mouse.
    pub(crate) fn mouse(&self, click_at: Option<(i32, i32)>) {
        self.mouse_ms.store(self.now_ms(), Ordering::Relaxed);
        if let Some((x, y)) = click_at
            && self.showing.load(Ordering::Relaxed)
            && self.settings.look != SignLook::Off
        {
            self.post(WM_CLICK, x as usize, y as isize);
        }
    }

    /// Hekaton is about to press `vk`.
    pub(crate) fn own_key(&self, vk: u16) {
        self.own.note(vk, self.now_ms());
    }

    fn post(&self, msg: u32, w: usize, l: isize) {
        // SAFETY: posts a plain message to the sign thread, which lives for the process.
        let _ = unsafe { PostThreadMessageW(self.tid, msg, WPARAM(w), LPARAM(l)) };
    }

    fn since_ms(&self, at: &AtomicU64) -> u64 {
        let v = at.load(Ordering::Relaxed);
        if v == 0 {
            u64::MAX
        } else {
            self.now_ms().saturating_sub(v)
        }
    }
}

static SIGN: OnceLock<Arc<Shared>> = OnceLock::new();

/// Set the sign up once per process. A second call keeps the first.
pub(crate) fn arm(
    settings: DrivingSign,
    on_stop: Arc<dyn Fn() + Send + Sync>,
) -> BackendResult<()> {
    if SIGN.get().is_some() {
        return Ok(());
    }
    let shared = start(settings, on_stop, true)?;
    let _ = SIGN.set(shared);
    Ok(())
}

/// When the person last used the mouse or keyboard, as a tick count, if that was after `own` (plus a
/// little, since Windows stamps our own input a moment after we send it).
/// The stop, saying first which listener fired, so the pause can name it in `hekaton status`.
fn named(
    on_stop: &Arc<dyn Fn() + Send + Sync>,
    cause: &'static str,
) -> Arc<dyn Fn() + Send + Sync> {
    let on_stop = on_stop.clone();
    Arc::new(move || {
        hekaton_core::state::stop_cause(cause);
        on_stop();
    })
}

fn person_after(own: u32) -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` is a live struct with its size filled in.
    let ok = unsafe { GetLastInputInfo(&mut info) }.as_bool();
    let after = info.dwTime.wrapping_sub(own);
    (ok && after > 100 && after < u32::MAX / 2).then_some(info.dwTime)
}

/// The armed sign, if any.
pub(crate) fn get() -> Option<&'static Arc<Shared>> {
    SIGN.get()
}

/// Start the sign thread. `visual` false runs everything but the windows and the pointer (tests,
/// which must never draw on the screen).
pub(crate) fn start(
    settings: DrivingSign,
    on_stop: Arc<dyn Fn() + Send + Sync>,
    visual: bool,
) -> BackendResult<Arc<Shared>> {
    start_holding(settings, on_stop, visual, HOLD)
}

fn start_holding(
    settings: DrivingSign,
    on_stop: Arc<dyn Fn() + Send + Sync>,
    visual: bool,
    hold: Duration,
) -> BackendResult<Arc<Shared>> {
    let (tx, rx) = mpsc::channel::<BackendResult<Arc<Shared>>>();
    std::thread::Builder::new()
        .name("hekaton-driving-sign".into())
        .spawn(move || {
            let mut msg = MSG::default();
            // SAFETY: a non-blocking peek on our own queue creates it before anyone posts.
            unsafe {
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
            }
            // SAFETY: no arguments; this thread's id.
            let tid = unsafe { GetCurrentThreadId() };
            let own = Arc::new(OwnPresses::default());
            let shared = Arc::new(Shared {
                tid,
                epoch: Instant::now(),
                last_ms: AtomicU64::new(0),
                mouse_ms: AtomicU64::new(0),
                showing: AtomicBool::new(false),
                job_ms: AtomicU64::new(0),
                end_ms: AtomicU64::new(0),
                own_tick: AtomicU32::new(0),
                hold,
                own: own.clone(),
                settings,
            });
            let clock = {
                let s = shared.clone();
                Arc::new(move || s.now_ms()) as Arc<dyn Fn() -> u64 + Send + Sync>
            };
            let listener = if settings.stop == hekaton_core::backend::StopKey::Off {
                None
            } else {
                match stop::Listener::start(
                    settings.stop,
                    own,
                    clock,
                    named(&on_stop, "the stop key"),
                ) {
                    Ok(l) => Some(l),
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            };
            let hand_back = if settings.hand_back {
                match takeover::Listener::start(
                    settings.hand_back_keys,
                    named(&on_stop, "a hand-back"),
                ) {
                    Ok(l) => Some(l),
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
            } else {
                None
            };
            let _ = tx.send(Ok(shared.clone()));
            run(&shared, listener, hand_back, visual);
        })
        .map_err(|e| BackendError::Os(format!("could not start the sign thread: {e}")))?;
    rx.recv_timeout(Duration::from_secs(5))
        .map_err(|_| BackendError::Timeout)?
}

fn run(
    shared: &Shared,
    listener: Option<stop::Listener>,
    hand_back: Option<takeover::Listener>,
    visual: bool,
) {
    let settings = shared.settings;
    let use_cursor = visual && settings.cursor;
    if use_cursor {
        // An earlier daemon may have died with the Hekaton pointer up.
        cursor::restore();
    }
    let mut view = (visual && settings.look != SignLook::Off)
        .then(|| view::View::new(settings.look, settings.stop, !settings.capture_visible));
    let mut timer = 0usize;
    let mut up = false;
    // how often the person was seen using the PC since Hekaton last did something
    let (mut person, mut seen, mut step) = (0u32, 0u32, 0u64);
    // Hand-back listens on after the sign goes down, while the model thinks about its next step.
    let mut listening = false;
    let mut msg = MSG::default();
    // SAFETY: `msg` is a live MSG; GetMessageW blocks and returns <= 0 to end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        let mouse_recent = shared.since_ms(&shared.mouse_ms) <= MOUSE_RECENT.as_millis() as u64;
        match msg.message {
            WM_SHOW => {
                if let Some(h) = hand_back.as_ref() {
                    h.arm();
                    listening = true;
                }
                if !up {
                    up = true;
                    if let Some(v) = view.as_mut() {
                        v.show(mouse_recent);
                    }
                    if let Some(l) = listener.as_ref() {
                        l.arm();
                    }
                    if use_cursor {
                        cursor::guard_once();
                        cursor::set();
                    }
                    if timer == 0 {
                        // SAFETY: a thread timer (no window); WM_TIMER comes to this queue.
                        timer = unsafe { SetTimer(None, 0, TICK_MS, None) };
                    }
                }
            }
            WM_CLICK => {
                if let Some(v) = view.as_mut() {
                    v.ripple(msg.wParam.0 as i32, msg.lParam.0 as i32);
                    v.tick(mouse_recent);
                }
            }
            WM_TIMER if timer != 0 && msg.wParam.0 == timer => {
                let last = shared.last_ms.load(Ordering::Relaxed);
                if last != step {
                    (person, step) = (0, last);
                }
                if let Some(at) = person_after(shared.own_tick.load(Ordering::Relaxed))
                    && at != seen
                {
                    (person, seen) = (person + 1, at);
                }
                if up && shared.over(person) {
                    // Down: hide, stop listening for the stop key, pointer back.
                    if let Some(v) = view.as_mut() {
                        v.hide();
                    }
                    if let Some(l) = listener.as_ref() {
                        l.disarm();
                    }
                    if use_cursor {
                        cursor::restore();
                    }
                    (up, person) = (false, 0);
                    shared.showing.store(false, Ordering::Release);
                    // A step that came in between the check and the store found `showing` still
                    // true and posted nothing: bring the sign straight back for it.
                    if !shared.over(0) && !shared.showing.swap(true, Ordering::AcqRel) {
                        shared.post(WM_SHOW, 0, 0);
                    }
                }
                // The glow fades out after the sign went down; the 0.5.1 look ignores a tick then.
                if let Some(v) = view.as_mut() {
                    v.tick(mouse_recent);
                }
                if listening
                    && !up
                    && shared.since_ms(&shared.last_ms) > takeover::HOLD.as_millis() as u64
                {
                    if let Some(h) = hand_back.as_ref() {
                        h.disarm();
                    }
                    listening = false;
                }
                if !up && !listening && !view.as_ref().is_some_and(view::View::busy) {
                    // SAFETY: the thread timer this thread set.
                    let _ = unsafe { KillTimer(None, timer) };
                    timer = 0;
                }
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
    use hekaton_core::backend::StopKey;

    fn quiet() -> DrivingSign {
        DrivingSign {
            look: SignLook::Hands,
            cursor: true,
            stop: StopKey::Off,
            capture_visible: false,
            hand_back: false,
            hand_back_keys: false,
        }
    }

    /// Makes a sign window but never shows it (nothing appears on the screen): Windows must
    /// confirm it is excluded from capture before it could ever be shown.
    #[test]
    fn a_sign_piece_is_excluded_from_capture_before_it_is_ever_shown() {
        let piece =
            view::Piece::new(40, 40, true).expect("this Windows can exclude a window from capture");
        assert_eq!(
            piece.affinity(),
            windows::Win32::UI::WindowsAndMessaging::WDA_EXCLUDEFROMCAPTURE.0
        );
        assert!(!piece.visible(), "made hidden");
    }

    /// `driving_sign_capture = visible`: the piece is made without the exclude mark (never shown).
    #[test]
    fn a_visible_to_capture_piece_has_no_exclude_mark() {
        let piece = view::Piece::new(40, 40, false).expect("piece");
        assert_eq!(piece.affinity(), 0, "WDA_NONE");
        assert!(!piece.visible(), "made hidden");
    }

    /// LIVE, needs the screen (run when the PC is free, with nothing moving on it):
    /// `cargo test -p hekaton-win --release sign_never_reaches_a_capture -- --ignored --nocapture`
    ///
    /// On every monitor (or the 0-based indexes in `HEKATON_SIGN_TEST_MONITORS`, comma-separated):
    /// shows the real sign (the mark, a ripple, the tag, pointer cue on), checks its windows are up,
    /// on that monitor and marked excluded, and captures a full monitor, a window-sized region and a
    /// zoom-sized region through both capture paths (Desktop Duplication and GDI), sign down then
    /// up. Every pair must be byte-identical; a pair that differs is retried up to 5 times, since
    /// anything else moving on the screen also changes it. Prints every pair, then times settle
    /// looks (a 64x36 preview) with the sign down and up (live check 2).
    #[test]
    #[ignore = "draws on the screen"]
    fn sign_never_reaches_a_capture() {
        use crate::WindowsBackend;
        use hekaton_core::backend::{Backend, CaptureTarget, Rect};
        use windows::Win32::Foundation::{HWND, RECT};
        use windows::Win32::UI::WindowsAndMessaging::{
            EnumThreadWindows, GetWindowDisplayAffinity, GetWindowRect, IsWindowVisible,
        };
        use windows::core::BOOL;

        unsafe extern "system" fn each(hwnd: HWND, lparam: LPARAM) -> BOOL {
            // SAFETY: `lparam` is the address of the Vec that `sign_windows` keeps alive.
            let out = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
            out.push(hwnd);
            true.into()
        }
        // (visible, affinity, rect) of every window on the sign thread.
        let sign_windows = |tid: u32| -> Vec<(bool, u32, RECT)> {
            let mut hw: Vec<HWND> = Vec::new();
            // SAFETY: the callback only pushes into `hw`, which outlives this synchronous call.
            let _ = unsafe {
                EnumThreadWindows(tid, Some(each), LPARAM(&mut hw as *mut Vec<HWND> as isize))
            };
            hw.into_iter()
                .map(|h| {
                    let (mut aff, mut r) = (0u32, RECT::default());
                    // SAFETY: read-only queries on the sign's own windows.
                    unsafe {
                        let _ = GetWindowDisplayAffinity(h, &mut aff);
                        let _ = GetWindowRect(h, &mut r);
                        (IsWindowVisible(h).as_bool(), aff, r)
                    }
                })
                .collect()
        };

        let be = WindowsBackend::new();
        be.init().expect("init");
        let mons = crate::display::monitors().expect("monitors");
        for (i, m) in mons.iter().enumerate() {
            eprintln!("monitor {i}: {:?} {}", m.rect, m.name);
        }
        let pick: Vec<usize> = std::env::var("HEKATON_SIGN_TEST_MONITORS")
            .ok()
            .map(|v| v.split(',').filter_map(|s| s.trim().parse().ok()).collect())
            .unwrap_or_else(|| (0..mons.len()).collect());
        let grab = |r: Rect| {
            (
                be.capture(CaptureTarget::Region(r))
                    .expect("dxgi")
                    .rgba()
                    .to_vec(),
                be.capture_gdi(r).expect("gdi").rgba().to_vec(),
            )
        };
        let shared = start(
            DrivingSign {
                look: SignLook::Hands,
                cursor: true,
                stop: StopKey::Off,
                capture_visible: false,
                hand_back: false,
                hand_back_keys: false,
            },
            Arc::new(|| {}),
            true,
        )
        .expect("sign");
        let mut failed = Vec::new();
        for &mi in &pick {
            let full = mons[mi].rect;
            let window = Rect::from_xywh(full.left, full.top, full.width() / 2, full.height() / 2);
            let zoom = Rect::from_xywh(full.left + 8, full.top + 8, 400, 300);
            for (name, r) in [("full", full), ("window", window), ("zoom", zoom)] {
                let (mut dxgi_ok, mut gdi_ok, mut tries, mut checked) = (false, false, 0, false);
                while tries < 5 && !(dxgi_ok && gdi_ok) {
                    tries += 1;
                    std::thread::sleep(HOLD + Duration::from_millis(400));
                    let off = grab(r);
                    shared.driving();
                    // A click in the middle of the region, so a ripple is up on this monitor too.
                    shared.mouse(Some((r.left + r.width() / 2, r.top + r.height() / 2)));
                    std::thread::sleep(Duration::from_millis(150));
                    let on = grab(r);
                    if !checked {
                        checked = true;
                        let wins = sign_windows(shared.tid);
                        let up: Vec<_> = wins.iter().filter(|w| w.0).collect();
                        let inside = up.iter().filter(|w| {
                            let c = ((w.2.left + w.2.right) / 2, (w.2.top + w.2.bottom) / 2);
                            c.0 >= full.left
                                && c.0 < full.right
                                && c.1 >= full.top
                                && c.1 < full.bottom
                        });
                        eprintln!(
                            "  monitor {mi} {name}: sign windows {} made, {} visible, {} of them on this monitor, affinities {:?}",
                            wins.len(),
                            up.len(),
                            inside.count(),
                            up.iter().map(|w| w.1).collect::<Vec<_>>()
                        );
                        assert!(
                            !up.is_empty(),
                            "the sign is not up: the test proves nothing"
                        );
                        assert!(
                            up.iter().all(|w| w.1 == 0x11),
                            "a visible sign window is not excluded from capture"
                        );
                        // Tool windows never reach the window list (wnd.rs is_listable).
                        let listed = be.list_windows(true).expect("list windows");
                        assert!(
                            listed.iter().all(|w| w.title != "Hekaton is driving"),
                            "a sign window is in list_windows"
                        );
                    }
                    shared.driving();
                    dxgi_ok |= on.0 == off.0;
                    gdi_ok |= on.1 == off.1;
                }
                for (path, ok) in [("dxgi", dxgi_ok), ("gdi", gdi_ok)] {
                    eprintln!(
                        "  monitor {mi} {name} {path}: {} (tries {tries})",
                        if ok { "identical" } else { "DIFFERENT" }
                    );
                    if !ok {
                        failed.push(format!("monitor {mi} {name} {path}"));
                    }
                }
            }
            // Live check 2: settle looks with the sign down, then up (mark turning, ripples).
            let looks = |sign: bool| {
                // Time only the look itself; a look over 200 us copied a new frame from the GPU.
                let (n, mut total, mut fresh) = (60u32, Duration::ZERO, 0u32);
                for k in 0..n {
                    if sign {
                        shared.driving();
                        if k % 20 == 0 {
                            shared.mouse(Some((full.left + 200, full.top + 200)));
                        }
                    }
                    std::thread::sleep(Duration::from_millis(50));
                    let t = Instant::now();
                    let _ = be.capture_preview(full, 64, 36);
                    let took = t.elapsed();
                    total += took;
                    fresh += u32::from(took > Duration::from_micros(200));
                }
                (total / n, fresh)
            };
            // The sign thread's own CPU time (kernel + user), from GetThreadTimes.
            let cpu = || {
                use windows::Win32::Foundation::{CloseHandle, FILETIME};
                use windows::Win32::System::Threading::{
                    GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
                };
                let (mut a, mut b, mut k, mut u) = (
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                    FILETIME::default(),
                );
                // SAFETY: a query-only handle to the sign thread, closed below.
                unsafe {
                    let h = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, shared.tid)
                        .expect("open the sign thread");
                    GetThreadTimes(h, &mut a, &mut b, &mut k, &mut u).expect("thread times");
                    let _ = CloseHandle(h);
                }
                let t =
                    |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
                Duration::from_nanos((t(k) + t(u)) * 100)
            };
            for round in 0..3 {
                std::thread::sleep(HOLD + Duration::from_millis(400));
                let down = looks(false);
                let (c0, w0) = (cpu(), Instant::now());
                let up = looks(true);
                let share = (cpu() - c0).as_secs_f64() / w0.elapsed().as_secs_f64() * 100.0;
                eprintln!(
                    "  monitor {mi} settle look, round {round}: sign down {:?} ({} of 60 new frames), sign up {:?} ({} of 60 new frames), sign thread CPU {share:.2}% of one core",
                    down.0, down.1, up.0, up.1
                );
            }
        }
        std::thread::sleep(HOLD + Duration::from_millis(400));
        assert!(
            failed.is_empty(),
            "capture changed with the sign up: {failed:?}"
        );
    }

    /// LIVE, draws on the screen: the design check. Opens 2 plain test windows of its own (white
    /// and dark) on the primary monitor, draws the real sign inside each in `visible` mode (the
    /// tag in the window's bottom-right corner, the mark and a ripple 140 ms into a click in its
    /// middle), adds the Hekaton pointer the way a recorder draws it, and saves true-size PNGs
    /// cropped to the test windows to the folder in `HEKATON_SIGN_SHOT_DIR`. Never moves the mouse.
    /// `cargo test -p hekaton-win --release sign_design_screenshots -- --ignored --nocapture`
    #[test]
    #[ignore = "draws on the screen"]
    fn sign_design_screenshots() {
        use crate::WindowsBackend;
        use hekaton_core::backend::{Backend, CaptureTarget, Rect};
        use windows::Win32::Foundation::{HWND, LRESULT, POINT, RECT};
        use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE,
            PeekMessageW, RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, TranslateMessage,
            WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };
        use windows::core::PCWSTR;

        extern "system" fn proc_(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            // SAFETY: default handling for our own test window.
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        let pump = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            let mut msg = MSG::default();
            while Instant::now() < end {
                // SAFETY: drains this thread's queue into a local MSG.
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    // SAFETY: a message we just took off our own queue.
                    unsafe {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let window = |name: &str, colour: u32, r: Rect| -> HWND {
            let cls: Vec<u16> = format!("HekatonSignTest{name}\0").encode_utf16().collect();
            // SAFETY: a solid brush and a window class of our own, registered once per name.
            unsafe {
                let brush: HBRUSH =
                    CreateSolidBrush(windows::Win32::Foundation::COLORREF(draw::colorref(colour)));
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(proc_),
                    lpszClassName: PCWSTR(cls.as_ptr()),
                    hbrBackground: brush,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let h = CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    PCWSTR(cls.as_ptr()),
                    PCWSTR(cls.as_ptr()),
                    WS_POPUP,
                    r.left,
                    r.top,
                    r.width(),
                    r.height(),
                    None,
                    None,
                    None,
                    None,
                )
                .expect("test window");
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                h
            }
        };

        let out_dir = std::env::var("HEKATON_SIGN_SHOT_DIR").unwrap_or_else(|_| ".".into());
        let be = WindowsBackend::new();
        be.init().expect("init");
        let mon = crate::display::monitors().expect("monitors")[0].rect;
        let (w, h) = (860, 420);
        let white_r = Rect::from_xywh(mon.left + 40, mon.top + 120, w, h);
        let dark_r = Rect::from_xywh(mon.left + 40 + w + 40, mon.top + 120, w, h);
        let white = window("White", 0xFFFFFF, white_r);
        let dark = window("Dark", 0x232428, dark_r);
        pump(400);
        let shared = start(
            DrivingSign {
                look: SignLook::Hands,
                cursor: false,
                stop: StopKey::ShiftEsc,
                capture_visible: true,
                hand_back: false,
                hand_back_keys: false,
            },
            Arc::new(|| {}),
            true,
        )
        .expect("sign");
        let (pointer, (hx, hy)) = cursor::image(32);
        for (name, r) in [("white", white_r), ("dark", dark_r)] {
            pump(HOLD.as_millis() as u64 + 400);
            let tip = POINT {
                x: r.left + r.width() * 2 / 3,
                y: r.top + r.height() / 2,
            };
            *view::TEST_AREA.lock().unwrap() = Some((
                RECT {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
                tip,
            ));
            shared.driving();
            shared.mouse(Some((tip.x, tip.y)));
            pump(140);
            let shot = be.capture(CaptureTarget::Region(r)).expect("capture");
            let mut rgba = shot.rgba().to_vec();
            // The pointer as a recorder draws it: premultiplied "over", hot spot on the tip.
            for py in 0..32 {
                for px in 0..32 {
                    let p = pointer[(py * 32 + px) as usize];
                    let (x, y) = (
                        tip.x - r.left + px - hx as i32,
                        tip.y - r.top + py - hy as i32,
                    );
                    if x < 0 || y < 0 || x >= r.width() || y >= r.height() {
                        continue;
                    }
                    let i = ((y * r.width() + x) * 4) as usize;
                    let a = p >> 24;
                    let keep = 255 - a;
                    for (c, sh) in [(0usize, 16u32), (1, 8), (2, 0)] {
                        let src = (p >> sh) & 0xFF;
                        rgba[i + c] = ((u32::from(rgba[i + c]) * keep / 255) + src).min(255) as u8;
                    }
                }
            }
            let path = std::path::Path::new(&out_dir).join(format!("sign-real-{name}.png"));
            let file = std::fs::File::create(&path).expect("png file");
            let mut enc = png::Encoder::new(file, r.width() as u32, r.height() as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .and_then(|mut wr| wr.write_image_data(&rgba))
                .expect("png");
            eprintln!("saved {} ({}x{})", path.display(), r.width(), r.height());
            shared.driving();
        }
        pump(HOLD.as_millis() as u64 + 400);
        *view::TEST_AREA.lock().unwrap() = None;
        // SAFETY: our own test windows.
        unsafe {
            let _ = DestroyWindow(white);
            let _ = DestroyWindow(dark);
        }
    }

    #[test]
    fn our_tag_is_not_a_pen_signature() {
        assert_ne!(OURS & 0xFFFF_FF00, 0xFF51_5700);
        assert_ne!(OURS, 0);
    }

    /// The cost on the AI's path, measured on a live sign thread that draws nothing (no windows,
    /// no pointer change: a person is using this PC). Release builds print the numbers for the report.
    #[test]
    fn driving_costs_microseconds_on_the_ais_path() {
        // First call of a drive: the sign is down, so this one posts a message. The best of three
        // fresh signs: under the whole workspace's tests one start can wait 17 ms for a processor.
        let mut first = Duration::MAX;
        let mut shared = None;
        for _ in 0..3 {
            let s = start(quiet(), Arc::new(|| {}), false).expect("sign thread");
            let t = Instant::now();
            s.driving();
            first = first.min(t.elapsed());
            shared = Some(s);
        }
        let shared = shared.expect("a sign");
        // Every later call while the sign is up.
        let n = 100_000u32;
        let t = Instant::now();
        for _ in 0..n {
            shared.driving();
        }
        let per = t.elapsed() / n;
        // A click while up posts a message too.
        let t = Instant::now();
        for _ in 0..1000 {
            shared.mouse(Some((10, 10)));
        }
        let click = t.elapsed() / 1000;
        eprintln!("sign cost: first call {first:?}, each later call {per:?}, click {click:?}");
        assert!(first < Duration::from_millis(2), "first {first:?}");
        assert!(per < Duration::from_micros(50), "per call {per:?}");
        assert!(click < Duration::from_millis(1), "click {click:?}");
    }

    fn held(hold_ms: u64) -> Arc<Shared> {
        let hold = Duration::from_millis(hold_ms);
        start_holding(quiet(), Arc::new(|| {}), false, hold).expect("sign thread")
    }

    fn down_within(shared: &Shared, ms: u64) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while shared.showing.load(Ordering::Acquire) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        !shared.showing.load(Ordering::Acquire)
    }

    #[test]
    fn the_sign_goes_down_after_the_hold_and_comes_back_for_the_next_step() {
        let shared = held(400);
        shared.driving();
        assert!(shared.showing.load(Ordering::Acquire));
        assert!(down_within(&shared, 2400), "down after the hold");
        shared.driving();
        assert!(shared.showing.load(Ordering::Acquire), "up again");
    }

    #[test]
    fn steps_inside_the_hold_keep_it_up() {
        let shared = held(600);
        let end = Instant::now() + Duration::from_millis(1400);
        while Instant::now() < end {
            shared.driving();
            std::thread::sleep(Duration::from_millis(200));
            assert!(shared.showing.load(Ordering::Acquire));
        }
    }

    #[test]
    fn a_job_keeps_it_up_between_steps_until_it_ends_or_goes_silent() {
        let shared = held(100);
        shared.job(Some(Duration::from_millis(1500)));
        shared.driving();
        assert!(
            !down_within(&shared, 800),
            "the hold is long over, the job is not"
        );
        shared.job(None);
        assert!(down_within(&shared, 1000), "down at the end of the job");
        shared.job(Some(Duration::from_millis(400)));
        assert!(
            shared.showing.load(Ordering::Acquire),
            "up from the start of a job"
        );
        assert!(down_within(&shared, 1500), "no heartbeat: down by itself");
    }

    #[test]
    fn one_apps_job_end_leaves_the_sign_up_while_another_app_acts() {
        let shared = held(1000);
        shared.job(Some(Duration::from_millis(60_000)));
        shared.driving(); // another app's step, a moment ago
        shared.job(Some(Duration::ZERO));
        assert!(
            !down_within(&shared, 600),
            "Talk's job ended, but someone acted a moment ago"
        );
        assert!(
            down_within(&shared, 1500),
            "then the hold rule takes it down"
        );
        // a job end with nobody acting lately: down at once, as before
        let shared = held(5000);
        shared.job(Some(Duration::from_millis(60_000)));
        shared.job(Some(Duration::ZERO)); // no step since the job began
        assert!(down_within(&shared, 1000));
    }

    #[test]
    fn a_stop_takes_it_down_at_once_but_a_cut_off_call_does_not_blink_it() {
        let shared = held(5000);
        shared.driving();
        shared.job(None);
        shared.driving(); // the next call came straight after
        assert!(!down_within(&shared, 500));
        shared.job(None);
        assert!(down_within(&shared, 1000));
    }

    #[test]
    fn a_person_who_goes_back_to_work_gets_the_pointer_back_sooner() {
        let rule = |quiet, job, person| over(50_000, 0, job, quiet, HOLD, person);
        assert!(!rule(2000, 0, BUSY_TICKS - 1), "a nudge is not work");
        assert!(rule(2000, 0, BUSY_TICKS));
        assert!(!rule(1000, 0, BUSY_TICKS), "Hekaton acted a moment ago");
        assert!(!rule(9000, 60_000, BUSY_TICKS), "a running job stays");
        assert!(
            !rule(9000, 0, 0) && rule(10_001, 0, 0),
            "nobody there: the hold"
        );
    }
}
