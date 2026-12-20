//! The `computer` tool's orchestration: one call, one action or a batch, over the [`Backend`] trait.
//! Port of `computer.py` (`run`, `run_many` and everything they call), the computer half of
//! `daemon.py` (`_execute_tool`: acknowledgement, pause, rate cap, audit, failure fields) and
//! the read formatting of `fast.py` and `core.py` (`snapshot`, `format_windows`,
//! `resolve_window_hwnd`, the window and element ref caches).
//!
//! # Shape
//!
//! * [`Computer`] is the long-lived object a daemon owns: the backend, the clock, the config and the
//!   cross-call memory the Python build kept in module globals (`_TARGET`, `_LAST_POINT`, `_PRE_KEY`,
//!   the window refs, the element ref cache, the monitor cache).
//! * [`Computer::run_many`] is the `computer` tool entry; [`Computer::execute`] wraps it with the
//!   per-call gates and the audit entry, and returns what the daemon sends back.
//! * Everything that was a module global *per call* in Python (`COORDS`, `LONG_EDGE`,
//!   `_DISPLAY_OVERRIDE`, `_ONLY_APPS`, `_SNAP_CALL`, the destructive opt-in) lives in a `CallOpts`
//!   that `run_many` builds fresh from the call's own arguments, so nothing leaks from one caller to
//!   the next (D1.1, 2026-09-21).
//! * All waiting goes through the injected [`Clock`], so the tests run the 3 s dialog waits and the
//!   settle loops without sleeping.
//!
//! Where the Python build raised an exception the Rust returns a [`StepError`] of the same class,
//! because `run_many` decides whether to attach a screenshot to a failure from that class.

mod actions;
mod args;
mod ask_first;
mod by_name;
mod cells;
mod chase;
mod copy;
mod ctx;
mod error;
mod excel;
mod failfast;
mod files;
mod fill;
mod find;
mod folder;
mod follow;
mod guard;
mod hear;
mod hidden;
mod hover;
mod live;
mod many;
mod named_keys;
mod open;
mod owner_rules;
mod privacy;
mod recipe;
pub(crate) mod reflex;
mod refs;
mod repeat;
mod scope;
mod sessions;
mod shortcuts;
mod shots;
mod snapshot;
mod track;
mod waste;

#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests_actions;
#[cfg(test)]
mod tests_approval;
#[cfg(test)]
mod tests_chase;
#[cfg(test)]
mod tests_copy;
#[cfg(test)]
mod tests_excel;
#[cfg(test)]
mod tests_fill;
#[cfg(test)]
mod tests_find;
#[cfg(test)]
mod tests_frames;
#[cfg(test)]
mod tests_guard;
#[cfg(test)]
mod tests_hidden;
#[cfg(test)]
mod tests_hold;
#[cfg(test)]
mod tests_hover;
#[cfg(test)]
mod tests_improvements;
#[cfg(test)]
mod tests_input_safety;
#[cfg(test)]
mod tests_leaks;
#[cfg(test)]
mod tests_lean;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_many;
#[cfg(test)]
mod tests_lists;
#[cfg(test)]
mod tests_named_keys;
#[cfg(test)]
mod tests_open;
#[cfg(test)]
mod tests_owner_rules;
#[cfg(test)]
mod tests_recipes;
#[cfg(test)]
mod tests_reflex;
#[cfg(test)]
mod tests_review;
#[cfg(test)]
mod tests_round1b_d;
#[cfg(test)]
mod tests_round1e;
#[cfg(test)]
mod tests_round1f;
#[cfg(test)]
mod tests_scope;
#[cfg(test)]
mod tests_sessions;
#[cfg(test)]
mod tests_shortcuts;
#[cfg(test)]
mod tests_sole_window;
#[cfg(test)]
mod tests_voice;
#[cfg(test)]
mod tests_waste;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::backend::{Backend, Display, Point, Rect, WindowRef};
use crate::caller::Caller;
use crate::clock::Clock;
use crate::config::Config;
use crate::destructive::Policy;
use crate::human::HumanGate;
use crate::recipes::RecipeStore;
use crate::scale::{Coords, Scale};
use crate::settle::UiaProbe;
use crate::state::{IdleTimer, PauseFlag, RateLimiter};

pub use args::Args;
pub(crate) use args::flag;
pub use error::{StepError, StepResult};
pub(crate) use files::fmt_size;
pub(crate) use guard::normalize_only_app;
pub use many::{ACTION_LIMIT, ManyResult, StepFailure, ToolOutcome};
pub use refs::{ElementRefs, WindowRefs};
pub use repeat::{FailureCounter, REPEAT_FAIL_LIMIT, REPEAT_WINDOW, RepeatNote};
pub use snapshot::{WindowLine, format_windows};

/// What a call remembers about the world between calls (the Python module globals that
/// `run_many` deliberately does NOT reset).
/// How long after a pointer action its marker is still drawn on screenshots.
pub(crate) const MARK_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a remembered picture frame still decides how coordinates are read.
pub(crate) const FRAME_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(600);

/// The frame of a picture sent to the model: the screen region it shows, the coordinate convention
/// and its long edge. Click and zoom coordinates are read in the frame of the LAST picture
/// (2026-12-07, trace rank 11), whatever `shot_long` the next call sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PicFrame {
    pub region: Rect,
    pub coords: Coords,
    pub long_edge: u32,
    /// The caller's nearest pid, so one caller's pictures never set another caller's frame.
    pub owner: u32,
    /// When it was sent ([`FRAME_MAX_AGE`]).
    pub at: std::time::Duration,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Memory {
    /// The last picture of the whole display or window sent to the model (zooms do not count).
    pub last_frame: Option<PicFrame>,
    /// The picture of the last explicit `screenshot`: the size later acting calls answer with unless
    /// they set `shot_long` or `scope` themselves.
    pub shot_pref: Option<PicFrame>,
    /// Screen point of the last pointer action, drawn on the next screenshot (`_LAST_POINT`).
    pub last_point: Option<Point>,
    /// When `last_point` was set. 2026-10-28: a click minutes old, in a window long closed, was
    /// still ringed on fresh screenshots, so only a recent one is drawn ([`MARK_MAX_AGE`]).
    pub last_point_at: std::time::Duration,
    /// The app window that was in front when the model last looked (`_TARGET`).
    pub target: Option<WindowRef>,
    /// Browser windows that were asked to name what is on their page (see `ask_first`).
    pub woken: std::collections::HashSet<WindowRef>,
    /// Foreground window and focus token just before the last key combo (`_PRE_KEY`).
    pub pre_key: (Option<WindowRef>, u64),
    /// `[when, monitors]` so the display lookup does not re-enumerate (`_MON_CACHE`).
    pub monitors: Option<(Duration, Vec<Display>)>,
    /// How the last call of this session failed, for a wait that follows at once (item 12b).
    pub last_failure: Option<failfast::LastFailure>,
    /// Round 1h (R4): where the last single-call clicks in a row landed, and how many.
    pub click_streak: Option<(Point, u32)>,
    /// The last repeat that did nothing, so that it is not sent again.
    pub wasted: Option<waste::Wasted>,
    /// The tip for that streak was given in this session.
    pub click_tip_given: bool,
    /// How often this session was told that `copy_text` saves a reply (at most twice).
    pub copy_tips: u8,
    /// Values `copy_text` read and keeps under a name for later steps.
    pub kept: Vec<copy::Kept>,
}

/// A background settle still running: its thread and the flag that tells it to stop.
pub(crate) struct PendingSettle {
    pub(crate) handle: std::thread::JoinHandle<()>,
    pub(crate) abandon: Arc<std::sync::atomic::AtomicBool>,
}

/// Wait for `pending` to finish, at most `cap` of real time (the cap bounds how long a real call
/// blocks, so it does not use the test clock). Past the cap the settle is told to stop (it ends at
/// its next look) and left to finish alone. True when it finished in time.
pub(crate) fn join_capped(pending: PendingSettle, cap: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        if pending.handle.is_finished() {
            let _ = pending.handle.join();
            return true;
        }
        if start.elapsed() >= cap {
            pending
                .abandon
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

/// The `computer` tool over one backend. See the [module docs](self).
pub struct Computer {
    pub(crate) backend: Arc<dyn Backend>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) cfg: Arc<Config>,
    pub(crate) pause: Arc<PauseFlag>,
    pub(crate) idle: Arc<IdleTimer>,
    pub(crate) rate: RateLimiter,
    pub(crate) human: HumanGate,
    pub(crate) probe: UiaProbe,
    pub(crate) mem: Mutex<Memory>,
    pub(crate) refs: Mutex<refs::RefTables>,
    pub(crate) fails: FailureCounter,
    pub(crate) repeats: RepeatNote,
    /// The bundled recipes and the owner's, for the `recipe` actions.
    pub(crate) recipes: RecipeStore,
    sessions: Mutex<sessions::Sessions>,
    observation_epoch: std::sync::atomic::AtomicU64,
    /// Ownership of the raw left-button hold; never includes human-held input.
    pub(crate) owned_mouse: Mutex<bool>,
    /// The window the last call's pinned allowlist resolved to (pin text, window), so the next
    /// call checks one title instead of searching every window ([`Ctx::apply_call_scope`]).
    pub(crate) pinned: Mutex<Option<(String, crate::backend::WindowRef)>>,
    /// Until when the model's own opt-in flags are ignored because a reply carried text aimed at
    /// an AI ([`Computer::tainted`]).
    pub(crate) tainted_until: Mutex<Option<std::time::Instant>>,
    tool_lock: Mutex<()>,
    /// The previous blind call's trailing settle, still running; the next call joins it first.
    pub(crate) pending_settle: Mutex<Option<PendingSettle>>,
    /// The last `game_lock: "auto"` process scan: when it ran and the game it found.
    game_scan: Mutex<Option<(std::time::Duration, Option<String>)>>,
    /// Approvals issued (card tokens and chat codes) and not used yet (see [`crate::approval`]).
    pub(crate) approvals: Mutex<crate::approval::Store>,
    /// Round 1f: a click whose page text had not changed when its call ended (window, hash of the
    /// text before the click, when the call ended). A look call right after it waits a moment for
    /// the click to land first.
    pub(crate) landing: Mutex<Option<(crate::backend::WindowRef, u64, std::time::Duration)>>,
    /// A window whose accessibility tree ran out of time lately, and until when that counts
    /// (clock time): the optional reads around a press (the "new text" report, the landing note)
    /// are left out there instead of waiting out their budget again on every call. 2026-12-19
    /// (Slay the Spire, Talk): a lone click took 1.5 s and a lone key 1.1 s inside the daemon.
    pub(crate) slow_uia: Mutex<Option<(crate::backend::WindowRef, std::time::Duration)>>,
    /// The pixels of the last full picture that was sent, so that a thing named on it can be found
    /// again when it has moved (see `chase`). One picture for all sessions: it is 4 to 5 MB.
    pub(crate) last_view: Mutex<Option<LastView>>,
    /// What the screen did lately (see `live`).
    pub(crate) live: Arc<live::Watcher>,
    /// Where and when the last single left click was checked, so that a second one on the same
    /// spot does not become a double-click (see `Ctx::check_click`).
    pub(crate) last_left: Mutex<Option<(crate::backend::Point, Duration)>>,
    /// What the person says aloud, from an ear outside Hekaton (see [`crate::voice`]).
    pub(crate) voice: Arc<crate::voice::Voice>,
    /// The pause a spoken "stop" made (its generation), the only one a spoken "go on" may lift.
    pub(crate) voice_stop: std::sync::atomic::AtomicU64,
    /// A short hold on the hands: the running call waits before its next input (see
    /// [`Ctx::check_stopped`]).
    pub(crate) hold: Arc<crate::state::HoldFlag>,
}

/// See [`Computer::last_view`].
pub(crate) struct LastView {
    /// When it was sent; the same moment as its session's `last_frame`.
    pub at: Duration,
    /// The part of the screen it shows.
    pub area: Rect,
    pub img: crate::backend::Image,
}

impl Computer {
    /// The most the next call waits for the previous call's background settle. After that the settle
    /// is told to stop and the new call goes on (it does its own settle).
    pub(crate) const SETTLE_JOIN_CAP: std::time::Duration = std::time::Duration::from_millis(300);

    /// How long a sighting of injected instructions keeps the model's own flags switched off.
    pub(crate) const TAINT: std::time::Duration = std::time::Duration::from_secs(600);

    /// Has a reply in the last [`Computer::TAINT`] carried text aimed at an AI? While it has, a
    /// model-set `allow_irreversible` or `allow_destructive` is ignored, as under the strict profile:
    /// the model may be acting for the page now, not the owner. The open profile is exempt (the owner
    /// chose to let the model run loose).
    pub(crate) fn tainted(&self) -> bool {
        !self.cfg.profile().unrestricted()
            && self
                .tainted_until
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_some_and(|t| std::time::Instant::now() < t)
    }

    /// Does this call's own opt-in flag count? Not under strict, and not while [`Self::tainted`].
    pub(crate) fn honours_opt_in(&self) -> bool {
        self.cfg.profile().honours_call_opt_in() && !self.tainted()
    }

    /// Cheap capabilities and limits without capturing or targeting the desktop.
    pub fn status(&self) -> serde_json::Value {
        serde_json::json!({
            "backend": self.backend.name(), "version": env!("CARGO_PKG_VERSION"),
            "paused": self.pause.is_paused(), "read_only": crate::config::truthy(&self.cfg.get("read_only")),
            "safety_profile": self.cfg.profile().name(), "model_location": if self.cfg.local_model() { "local" } else { "cloud" }, "game_lock": self.game_lock(),
            "max_actions": ACTION_LIMIT, "max_images": 8, "budget_ms": 60000,
            "max_budget_ms": 120000, "compact": true, "sessions": true,
            "excel": self.backend.excel_available(),
            "power_channels": self.cfg.power_channels(),
            "live_view": {"on": self.cfg.live_view(), "looks": self.live.cost().0, "share_of_one_processor": (self.live.cost().1 * 1000.0).round() / 1000.0},
            "snapshot_scope": "single unscoped screenshot; tokens consumed per attempted request",
            "native_validation": "not established by this status call"
        })
    }

    /// Start the thread of the live view: while a call runs and for a while after one it looks at the
    /// screen about 20 times a second, so the history has no hole (see `live`). It does not look
    /// while Hekaton is paused, and it looks less often where a look is dear. The daemon calls this
    /// once; a test never does, its clock is not real.
    pub fn start_live(self: &Arc<Self>) -> bool {
        if !self.cfg.live_view() {
            return false;
        }
        let me = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("live".into())
            .spawn(move || {
                if let Some(c) = me.upgrade() {
                    c.live.set_sleeper(std::thread::current());
                }
                loop {
                    let Some(c) = me.upgrade() else {
                        return;
                    };
                    let began = std::time::Instant::now();
                    let t = c.clock.now().as_secs_f64();
                    let looking = !c.pause.is_paused() && c.live.wanted(t);
                    if looking {
                        c.live.pump(c.backend.as_ref(), t);
                    }
                    drop(c);
                    let cost = began.elapsed();
                    if !looking {
                        // nothing to watch: sleep until a call begins (`Watcher::begin` wakes it);
                        // the timeout only lets the thread see that the computer is gone
                        std::thread::park_timeout(Duration::from_secs(30));
                        continue;
                    }
                    let gap = live::Watcher::gap_after(cost.as_secs_f64());
                    std::thread::sleep(Duration::from_secs_f64(gap).saturating_sub(cost));
                }
            })
            .is_ok()
    }

    /// A tool over `backend`, with its own pause flag, idle timer and rate cap.
    pub fn new(backend: Arc<dyn Backend>, clock: Arc<dyn Clock>, cfg: Arc<Config>) -> Self {
        let idle = Arc::new(IdleTimer::new(cfg.idle_timeout_seconds(), clock.as_ref()));
        Self::with_state(backend, clock, cfg, Arc::new(PauseFlag::new()), idle)
    }

    /// A tool that shares the daemon's pause flag and idle timer (the kill hotkey toggles the former,
    /// every handled call touches the latter).
    pub fn with_state(
        backend: Arc<dyn Backend>,
        clock: Arc<dyn Clock>,
        cfg: Arc<Config>,
        pause: Arc<PauseFlag>,
        idle: Arc<IdleTimer>,
    ) -> Self {
        let recipes = RecipeStore::standard(cfg.paths().recipes_dir());
        Self {
            backend,
            clock,
            cfg,
            pause,
            idle,
            rate: RateLimiter::new(),
            human: HumanGate::new(),
            probe: UiaProbe::new(),
            mem: Mutex::new(Memory::default()),
            refs: Mutex::new(refs::RefTables::default()),
            fails: FailureCounter::default(),
            repeats: RepeatNote::default(),
            recipes,
            sessions: Mutex::new(sessions::Sessions::default()),
            observation_epoch: std::sync::atomic::AtomicU64::new(0),
            owned_mouse: Mutex::new(false),
            pinned: Mutex::new(None),
            tainted_until: Mutex::new(None),
            tool_lock: Mutex::new(()),
            pending_settle: Mutex::new(None),
            game_scan: Mutex::new(None),
            approvals: Mutex::new(crate::approval::Store::default()),
            last_view: Mutex::new(None),
            live: Arc::default(),
            landing: Mutex::new(None),
            slow_uia: Mutex::new(None),
            last_left: Mutex::new(None),
            voice: Arc::default(),
            voice_stop: std::sync::atomic::AtomicU64::new(u64::MAX),
            hold: Arc::default(),
        }
    }

    /// Why input is refused right now, or `None`: the owner's gaming lock, or under
    /// `game_lock: "auto"` a running game. The process scan is reused for two seconds.
    pub(crate) fn game_lock(&self) -> Option<String> {
        if let Some(reason) = crate::safety::locked(self.cfg.paths().dir()) {
            let why = if reason.is_empty() {
                String::new()
            } else {
                format!(" ({reason})")
            };
            return Some(format!(
                "the owner turned the gaming lock on{why}; only the owner can release it, with \
                 `hekaton unlock` at a terminal"
            ));
        }
        if !self.cfg.game_lock_auto() {
            return None;
        }
        let now = self.clock.now();
        let mut scan = self.game_scan.lock().unwrap_or_else(|e| e.into_inner());
        let game = match scan.as_ref() {
            Some((at, game)) if now.saturating_sub(*at) < std::time::Duration::from_secs(2) => {
                game.clone()
            }
            _ => {
                let procs = self.backend.process_table().unwrap_or_default();
                let game = crate::safety::running_game(&procs, &self.cfg.game_processes());
                *scan = Some((now, game.clone()));
                game
            }
        };
        game.map(|exe| {
            format!(
                "{exe} is running and game_lock is \"auto\"; input resumes once the game closes"
            )
        })
    }

    /// Wait for the previous blind call's background settle. True when there was one.
    pub(crate) fn join_background_settle(&self) -> bool {
        let pending = self
            .pending_settle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        pending.is_some_and(|p| {
            join_capped(p, Self::SETTLE_JOIN_CAP);
            true
        })
    }

    /// What the person says aloud (see [`crate::voice`]).
    pub fn voice(&self) -> &crate::voice::Voice {
        &self.voice
    }

    /// The pause flag the kill hotkey toggles.
    pub fn pause_flag(&self) -> &PauseFlag {
        &self.pause
    }

    /// The idle-shutdown timer.
    pub fn idle_timer(&self) -> &IdleTimer {
        &self.idle
    }

    /// The window ref table (`w3` handles stable for a window's life).
    pub fn window_refs(&self) -> WindowRefs<'_> {
        WindowRefs::new(self)
    }

    /// The element ref cache a `read` fills.
    pub fn element_refs(&self) -> ElementRefs<'_> {
        ElementRefs::new(self)
    }

    /// The "same result as Ns ago" memory used by the read routes.
    pub fn repeat_note(&self) -> &RepeatNote {
        &self.repeats
    }

    /// The identical-failure counter.
    pub fn failure_counter(&self) -> &FailureCounter {
        &self.fails
    }

    /// The lock the daemon holds around anything that can move focus or send input, so two agents
    /// (or a batch and a stray click) never interleave mouse and keyboard input.
    pub fn tool_lock(&self) -> &Mutex<()> {
        &self.tool_lock
    }

    /// Take [`Self::tool_lock`]. A call that can send input never queues (it could fire after its
    /// caller gave up, 2026-10-28), so `wait = false` answers `None` at once when busy. A read-only
    /// call (`wait = true`) waits its turn, up to its request deadline or 30 s, on real time: the
    /// other holder is a real thread, not the injected clock.
    pub fn lock_tool(&self, wait: bool) -> Option<std::sync::MutexGuard<'_, ()>> {
        let most = std::time::Duration::from_secs(30);
        let give_up =
            std::time::Instant::now() + crate::request::remaining().map_or(most, |d| d.min(most));
        loop {
            match self.tool_lock.try_lock() {
                Ok(guard) => return Some(guard),
                Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock)
                    if wait && std::time::Instant::now() < give_up =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(std::sync::TryLockError::WouldBlock) => return None,
            }
        }
    }

    /// The backend this tool drives.
    pub fn backend(&self) -> &dyn Backend {
        self.backend.as_ref()
    }

    /// The config this tool reads.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    pub(crate) fn mem(&self) -> std::sync::MutexGuard<'_, Memory> {
        self.mem
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for Computer {
    /// An Excel this tool started does not outlive it.
    fn drop(&mut self) {
        self.backend.excel_shutdown();
    }
}

/// A window and the text lines it showed at one moment.
pub(crate) type WindowLines = (crate::backend::WindowRef, Vec<String>);

/// The options one call carries: this call's own arguments layered on the configured defaults.
/// Built fresh by every `run_many`; nothing here survives into the next call.
#[derive(Debug, Clone)]
pub(crate) struct CallOpts {
    /// Pause generation captured before running any steps. Resuming cannot revive cancelled work.
    pub cancel_generation: u64,
    /// Paths this call saved through `file_dialog`: wait_for_file may watch them even under
    /// only_apps (shared with recipe steps, which clone these options).
    pub saved_paths: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Set when a step returned cells of the owner's spreadsheet; the audit log then keeps a fixed
    /// line instead of the call's output.
    pub private_output: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The call's `max_chars`, when it passed one (128 to 64000). `read_text` then cuts nothing it
    /// prints until the whole output would pass it.
    pub max_chars: Option<usize>,
    /// The step after the running one sends input without looking first. A `wait` then runs its
    /// full time instead of returning once the screen looks calm (2026-10-28: a `wait 1.5` cut to
    /// 0.6 s pasted a table into Excel's start screen while the blank workbook was still loading).
    pub input_follows: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The next step in the batch is `type`: a text-targeted click before it is meant to put the
    /// caret in a field, so a text field is what it should find (2026-11-09).
    pub types_next: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A step of this call has acted, so the page may still be on its way to an answer (see `reflex`).
    pub acted: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The window that was in front when this call's steps began (see `Ctx::read_root`).
    pub front_at_start: std::sync::Arc<std::sync::OnceLock<Option<crate::backend::WindowRef>>>,
    /// The last look for text in a window found no web page in it. A browser with one of its own
    /// boxes up (a page's question box) lists the box and no page.
    pub no_page_seen: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Round 1h (S1): a repeated click_text in a batch looks in the accessibility tree only while
    /// it waits for its target (a list re-rendering under "Load more"); OCR only at the end.
    pub uia_only: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// A page read_text copied with select-all in this batch, kept until a step that is not
    /// read_text runs. 2026-10-29 leads run: three read_text steps (for "@", "instagram",
    /// "subscribers") copied the same YouTube page three times, about 1 s per channel.
    pub copied_text: std::sync::Arc<std::sync::Mutex<Option<(crate::backend::WindowRef, String)>>>,
    /// The text lines of the window when this call began, for a `copy_text` that follows a step which
    /// may have changed them (see `copy`).
    pub text_before: std::sync::Arc<std::sync::Mutex<Option<WindowLines>>>,
    /// The running step uses a value `copy_text` kept: text from the page the model did not write.
    pub from_page: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Absolute deadline on the injected clock.
    pub deadline: Option<Duration>,
    /// Refuse any operation that can mutate desktop or clipboard state.
    pub read_only: bool,
    /// Whether optional OCR helper pictures may be generated.
    pub helper_images: bool,
    /// Pixels of the screenshot or 0 to 1000.
    pub coords: Coords,
    /// The screenshot's long edge for this call.
    pub long_edge: u32,
    /// The call itself sent `shot_long` (so its pictures use `long_edge`, not the size of the last
    /// explicit screenshot).
    pub shot_long_set: bool,
    /// The display this call chose with `display`, if it did.
    pub display: Option<Rect>,
    /// The `only_apps` allowlist, entries normalised (process part lowercased). Empty = no limit.
    pub only_apps: BTreeSet<String>,
    /// The owner's `ask_first` setting (see [`ask_first`]).
    pub ask_first: bool,
    /// `snap: true` for this call.
    pub snap_call: bool,
    /// The call is in text view: its replies carry no full picture (round 1g).
    pub no_picture_view: bool,
    /// The destructive opt-in for this call.
    pub policy: Policy,
    /// The window this call is scoped to, if any (`scope`). Shared by every context made from these
    /// options, so a recipe step's narrowed context sees the same one.
    pub scope: scope::ScopeCell,
    /// How this call can ask the person about a refused step, and the approval it resumes on.
    pub approval: crate::approval::CallApproval,
}

/// A call in flight: the long-lived tool, this call's options and who is calling.
pub(crate) struct Ctx<'a> {
    pub c: &'a Computer,
    pub o: CallOpts,
    pub who: &'a Caller,
}

impl Ctx<'_> {
    /// The screen the model sees, the convention and the screenshot size for this call.
    ///
    /// This is the frame of the picture the call RETURNS. An acting call that sets no `shot_long`
    /// answers in the size of the last explicit screenshot of the same region, so the frame does
    /// not jump between 800 and 1024 wide. Coordinates the model sends are read with
    /// [`Self::read_scale`] instead.
    pub(crate) fn scale(&self) -> Scale {
        let display = self.display_rect();
        let long_edge = if self.o.shot_long_set {
            self.o.long_edge
        } else {
            self.frame_of(display, |m| m.shot_pref)
                .map_or(self.o.long_edge, |f| f.long_edge)
        };
        Scale::new(display, self.o.coords, long_edge)
    }

    /// The scale a coordinate from the model is read in: the frame of the last picture sent, when
    /// it showed the same region in the same convention (a `shot_long` sent with a click only
    /// changes the picture that comes back). Otherwise this call's own scale.
    pub(crate) fn read_scale(&self) -> Scale {
        let display = self.display_rect();
        match self.frame_of(display, |m| m.last_frame) {
            Some(f) => Scale::new(display, self.o.coords, f.long_edge),
            None => self.scale(),
        }
    }

    /// A remembered frame that is this caller's, recent, and of `region` in this convention.
    fn frame_of(&self, region: Rect, pick: fn(&Memory) -> Option<PicFrame>) -> Option<PicFrame> {
        let now = self.clock().now();
        let owner = self.owner_pid();
        let frame = pick(&self.c.mem())?;
        (frame.region == region
            && frame.coords == self.o.coords
            && frame.owner == owner
            && now.saturating_sub(frame.at) <= FRAME_MAX_AGE)
            .then_some(frame)
    }

    fn owner_pid(&self) -> u32 {
        self.who.owner_pid()
    }

    /// The frame the model's coordinates are read in, for a caller that has to find the same spot.
    pub(crate) fn frame(&self) -> serde_json::Value {
        let s = self.read_scale();
        let norm = s.coords == crate::scale::Coords::Norm1000;
        serde_json::json!({
            "left": s.display.left, "top": s.display.top,
            "width": s.display.width(), "height": s.display.height(),
            "scale": if norm { 0.0 } else { s.factor() },
        })
    }

    /// Remember the picture just sent.
    pub(crate) fn note_picture(&self, scale: &Scale) {
        let frame = PicFrame {
            region: scale.display,
            coords: scale.coords,
            long_edge: scale.long_edge,
            owner: self.owner_pid(),
            at: self.clock().now(),
        };
        if let Some(v) = self
            .c
            .last_view
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
            && v.at == Duration::MAX
        {
            v.at = frame.at;
        }
        self.c.mem().last_frame = Some(frame);
    }

    /// The picture just noted is one the model asked for (a `screenshot`): later acting calls
    /// answer in its frame. It is the same picture, so it keeps its stamp. 2026-12-18: it was noted a
    /// second time here, a moment later, and the picture kept for `chase` and `follow` carried the
    /// first moment: on a real clock both answered "there is none now" after every screenshot.
    pub(crate) fn picture_was_asked_for(&self) {
        let mut mem = self.c.mem();
        mem.shot_pref = mem.last_frame;
    }
}

/// `Duration::from_secs_f64` that never panics on a negative or NaN input.
pub(crate) fn secs(s: f64) -> Duration {
    if s.is_finite() && s > 0.0 {
        Duration::from_secs_f64(s)
    } else {
        Duration::ZERO
    }
}
