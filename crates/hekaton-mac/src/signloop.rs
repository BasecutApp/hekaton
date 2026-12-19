//! The "AI is driving" sign on the Mac (2026-12-18, Mac parity): when it goes up, how it fades,
//! when it goes down, and the ripple on each click. The same rules and numbers as the Windows sign
//! (`hekaton_core::signart`): a job-scoped sign that fades in over 320 ms, holds while the job runs
//! (or for 10 s after the last step when nobody says), and fades out over 700 ms.
//!
//! This module decides; [`Screen`] draws. The AppKit windows are in `overlay` (macOS only), so the
//! whole timing loop is unit-tested on every system with a fake screen.
//!
//! Cost on the AI's path: one clock read and a few atomic stores per acting step, plus one channel
//! send when the sign is not up yet. Asleep (nothing up, nothing fading), the thread blocks on its
//! channel and costs nothing.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use hekaton_core::backend::SignLook;
use hekaton_core::signart::{
    END_AFTER_MS, JOB_MAX, TICK_MS, fade_alpha, fade_step, over, ripple_frame,
};

/// What draws the sign. Called only from the sign thread.
pub(crate) trait Screen: Send + 'static {
    /// Show the edge glow at `alpha` (0 = hidden) on every display.
    fn glow(&mut self, alpha: u8);
    /// Show ripple frame `frame` centred on the global point `at` (points, top-left origin), or
    /// hide the ripple (`None`).
    fn ripple(&mut self, at: (i32, i32), frame: Option<usize>);
    /// How many ripple frames there are.
    fn ripple_frames(&self) -> usize;
}

/// Reads (time since the person's last mouse or key event, time since Hekaton's last posted event).
pub(crate) type Probe = Box<dyn Fn() -> Option<(Duration, Duration)> + Send>;

/// Told when the sign goes up (`true`) and down (`false`): the simple stop key is held only
/// while it is up.
pub(crate) type Edge = Arc<dyn Fn(bool) + Send + Sync>;

/// The click ripple's frames: the same art the Windows sign plays (`hekaton-win/assets/sign/ripple`).
pub(crate) static RIPPLE_ART: [&[u8]; 12] = [
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_000.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_001.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_002.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_003.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_004.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_005.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_006.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_007.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_008.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_009.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_010.png"),
    include_bytes!("../../hekaton-win/assets/sign/ripple/ripple_011.png"),
];

/// A person's event must be at least this much newer than Hekaton's own: a posted event shows up in
/// the HID idle time too, a moment after it was posted.
const MARGIN: Duration = Duration::from_millis(150);

enum Msg {
    Show,
    Click(i32, i32),
}

/// What the AI's path and the sign thread share.
pub(crate) struct Shared {
    epoch: Instant,
    /// Milliseconds since `epoch` of the last acting step, plus 1 (0 = never).
    last_ms: AtomicU64,
    showing: AtomicBool,
    /// When the running job is over unless it says more (0 = no job).
    job_ms: AtomicU64,
    /// When the sign goes down after a stop or the end of a job (0 = no end is near).
    end_ms: AtomicU64,
    hold: Duration,
    look: SignLook,
    tx: Mutex<Sender<Msg>>,
}

impl Shared {
    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64 + 1
    }

    fn send(&self, m: Msg) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(m);
    }

    /// An acting step is coming.
    pub(crate) fn driving(&self) {
        self.last_ms.store(self.now_ms(), Ordering::Relaxed);
        self.end_ms.store(0, Ordering::Relaxed);
        if !self.showing.swap(true, Ordering::AcqRel) {
            self.send(Msg::Show);
        }
    }

    /// A job runs: the sign is up until `left` from now, unless the job says more or ends. `None`:
    /// the job is over or the person said stop, so the sign goes down.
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
            self.send(Msg::Show);
        }
    }

    /// Hekaton clicked at the global point `at`: a ripple there, while the sign is up.
    pub(crate) fn click(&self, at: (i32, i32)) {
        if self.look != SignLook::Off && self.showing.load(Ordering::Relaxed) {
            self.send(Msg::Click(at.0, at.1));
        }
    }

    fn since_ms(&self, at: &AtomicU64) -> u64 {
        let v = at.load(Ordering::Relaxed);
        if v == 0 {
            u64::MAX
        } else {
            self.now_ms().saturating_sub(v)
        }
    }

    fn over(&self, person: u32) -> bool {
        let at = |v: &AtomicU64| v.load(Ordering::Relaxed);
        over(
            self.now_ms(),
            at(&self.end_ms),
            at(&self.job_ms),
            self.since_ms(&self.last_ms),
            self.hold,
            person,
        )
    }
}

static SIGN: OnceLock<Arc<Shared>> = OnceLock::new();

/// The armed sign, if any.
pub(crate) fn get() -> Option<&'static Arc<Shared>> {
    SIGN.get()
}

/// Set the sign up once per process (a second call keeps the first). `screen` is made on the sign
/// thread, so it never crosses threads before it draws.
pub(crate) fn arm<S: Screen>(
    look: SignLook,
    screen: impl FnOnce() -> S + Send + 'static,
    probe: Probe,
    edge: Edge,
) -> std::io::Result<()> {
    if SIGN.get().is_some() {
        return Ok(());
    }
    let shared = start(look, screen, probe, edge, hekaton_core::signart::HOLD)?;
    let _ = SIGN.set(shared);
    Ok(())
}

fn start<S: Screen>(
    look: SignLook,
    screen: impl FnOnce() -> S + Send + 'static,
    probe: Probe,
    edge: Edge,
    hold: Duration,
) -> std::io::Result<Arc<Shared>> {
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Shared {
        epoch: Instant::now(),
        last_ms: AtomicU64::new(0),
        showing: AtomicBool::new(false),
        job_ms: AtomicU64::new(0),
        end_ms: AtomicU64::new(0),
        hold,
        look,
        tx: Mutex::new(tx),
    });
    let me = Arc::clone(&shared);
    std::thread::Builder::new()
        .name("hekaton-driving-sign".into())
        .spawn(move || run(&me, screen(), &probe, &edge, &rx))?;
    Ok(shared)
}

/// The sign thread.
fn run<S: Screen>(shared: &Shared, mut screen: S, probe: &Probe, edge: &Edge, rx: &Receiver<Msg>) {
    let visual = shared.look != SignLook::Off;
    let tick = Duration::from_millis(u64::from(TICK_MS));
    let (mut up, mut level, mut target, mut shown) = (false, 0.0f32, 0.0f32, 0u8);
    let mut ripple: Option<(Instant, i32, i32)> = None;
    let (mut person, mut step) = (0u32, 0u64);
    let mut last = Instant::now();
    loop {
        let busy = up || level != target || level > 0.0 || ripple.is_some();
        let msg = if busy {
            match rx.recv_timeout(tick) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match rx.recv() {
                Ok(m) => {
                    last = Instant::now();
                    Some(m)
                }
                Err(_) => return,
            }
        };
        match msg {
            Some(Msg::Show) => {
                if !up {
                    up = true;
                    target = 1.0;
                    edge(true);
                }
            }
            Some(Msg::Click(x, y)) if up && visual => {
                ripple = Some((Instant::now(), x, y));
            }
            Some(Msg::Click(..)) | None => {}
        }
        // The person's own input, counted once per tick, only while the sign is up.
        let at = shared.last_ms.load(Ordering::Relaxed);
        if at != step {
            (person, step) = (0, at);
        }
        if up
            && let Some((theirs, ours)) = probe()
            && theirs < tick * 2
            && theirs + MARGIN < ours
        {
            person += 1;
        }
        if up && shared.over(person) {
            (up, person, target) = (false, 0, 0.0);
            shared.showing.store(false, Ordering::Release);
            // A step that came in while it went down puts it straight back up.
            if !shared.over(0) && !shared.showing.swap(true, Ordering::AcqRel) {
                (up, target) = (true, 1.0);
            } else {
                edge(false);
            }
        }
        let dt = last.elapsed().as_secs_f32() * 1000.0;
        last = Instant::now();
        level = fade_step(level, target, dt);
        let alpha = if visual { fade_alpha(level) } else { 0 };
        if alpha != shown {
            shown = alpha;
            screen.glow(alpha);
        }
        if let Some((t0, x, y)) = ripple {
            let frame = ripple_frame(t0.elapsed().as_millis(), screen.ripple_frames());
            screen.ripple((x, y), frame);
            if frame.is_none() {
                ripple = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Seen {
        glow: Arc<Mutex<Vec<u8>>>,
        ripple: Arc<Mutex<Vec<Option<usize>>>>,
    }

    impl Screen for Seen {
        fn glow(&mut self, alpha: u8) {
            self.glow.lock().unwrap().push(alpha);
        }
        fn ripple(&mut self, _at: (i32, i32), frame: Option<usize>) {
            self.ripple.lock().unwrap().push(frame);
        }
        fn ripple_frames(&self) -> usize {
            12
        }
    }

    fn sign(hold_ms: u64) -> (Arc<Shared>, Seen) {
        let (shared, seen, _) = sign_edges(hold_ms);
        (shared, seen)
    }

    fn sign_edges(hold_ms: u64) -> (Arc<Shared>, Seen, Arc<Mutex<Vec<bool>>>) {
        let seen = Seen::default();
        let s = seen.clone();
        let edges: Arc<Mutex<Vec<bool>>> = Arc::default();
        let e = Arc::clone(&edges);
        let shared = start(
            SignLook::Glow,
            move || s,
            Box::new(|| Some((Duration::from_secs(60), Duration::from_secs(60)))),
            Arc::new(move |up| e.lock().unwrap().push(up)),
            Duration::from_millis(hold_ms),
        )
        .unwrap();
        (shared, seen, edges)
    }

    #[test]
    fn the_stop_key_is_held_only_while_the_sign_is_up() {
        let (shared, _, edges) = sign_edges(300);
        shared.driving();
        std::thread::sleep(Duration::from_millis(100));
        shared.driving();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(*edges.lock().unwrap(), [true], "held once, while up");
        std::thread::sleep(Duration::from_millis(600));
        assert_eq!(
            *edges.lock().unwrap(),
            [true, false],
            "let go when it went down"
        );
    }

    fn last_glow(seen: &Seen) -> u8 {
        seen.glow.lock().unwrap().last().copied().unwrap_or(0)
    }

    #[test]
    fn a_step_fades_the_glow_in_and_the_hold_fades_it_out() {
        let (shared, seen) = sign(600);
        shared.driving();
        std::thread::sleep(Duration::from_millis(450));
        assert_eq!(last_glow(&seen), 255, "fully in after 320 ms");
        let steps = seen.glow.lock().unwrap().len();
        assert!(steps >= 4, "a fade, not a jump: {steps} steps");
        std::thread::sleep(Duration::from_millis(1600));
        assert_eq!(last_glow(&seen), 0, "faded out after the hold");
        assert!(!shared.showing.load(Ordering::Acquire));
    }

    #[test]
    fn steps_inside_the_hold_keep_it_up_without_a_flicker() {
        let (shared, seen) = sign(500);
        for _ in 0..10 {
            shared.driving();
            std::thread::sleep(Duration::from_millis(150));
        }
        let g = seen.glow.lock().unwrap().clone();
        let peak = g.iter().position(|&a| a == 255).expect("reached full");
        assert!(
            g[peak..].iter().all(|&a| a == 255),
            "never dipped while steps came: {g:?}"
        );
    }

    #[test]
    fn a_job_holds_it_and_its_end_takes_it_down_soon() {
        let (shared, seen) = sign(100);
        shared.job(Some(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(
            last_glow(&seen),
            255,
            "a running job stays up past the hold"
        );
        shared.job(None);
        std::thread::sleep(Duration::from_millis(400 + 50 + 900));
        assert_eq!(last_glow(&seen), 0);
    }

    #[test]
    fn a_click_ripples_once_and_only_while_up() {
        let (shared, seen) = sign(2000);
        shared.click((10, 10));
        std::thread::sleep(Duration::from_millis(100));
        assert!(seen.ripple.lock().unwrap().is_empty(), "no sign, no ripple");
        shared.driving();
        std::thread::sleep(Duration::from_millis(60));
        shared.click((10, 10));
        std::thread::sleep(Duration::from_millis(600));
        let r = seen.ripple.lock().unwrap().clone();
        assert_eq!(r.last(), Some(&None), "hidden at the end: {r:?}");
        assert_eq!(r.iter().filter(|f| f.is_none()).count(), 1, "{r:?}");
        assert!(r.iter().flatten().count() >= 4, "{r:?}");
    }

    #[test]
    fn the_ripple_art_is_every_windows_frame_and_decodes() {
        let dir = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../hekaton-win/assets/sign/ripple"
        );
        let on_disk = std::fs::read_dir(dir)
            .unwrap()
            .filter(|e| {
                let n = e.as_ref().unwrap().file_name();
                let n = n.to_string_lossy().to_lowercase();
                n.starts_with("ripple_") && n.ends_with(".png")
            })
            .count();
        assert_eq!(
            on_disk,
            RIPPLE_ART.len(),
            "a ripple frame was added or removed"
        );
        let sizes: Vec<(i32, i32)> = RIPPLE_ART
            .iter()
            .map(|b| {
                let (w, h, _) = hekaton_core::signart::decode_png(b).expect("decodes");
                (w, h)
            })
            .collect();
        assert!(
            sizes.iter().all(|&(w, h)| w == h && (w, h) == sizes[0]),
            "{sizes:?}"
        );
    }

    #[test]
    fn off_draws_nothing() {
        let seen = Seen::default();
        let s = seen.clone();
        let shared = start(
            SignLook::Off,
            move || s,
            Box::new(|| None),
            Arc::new(|_| {}),
            Duration::from_millis(300),
        )
        .unwrap();
        shared.driving();
        shared.click((1, 1));
        std::thread::sleep(Duration::from_millis(500));
        assert!(seen.glow.lock().unwrap().is_empty());
        assert!(seen.ripple.lock().unwrap().is_empty());
    }
}
