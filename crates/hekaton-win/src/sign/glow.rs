//! The glow (0.6.1, `driving_sign = glow`, the default): soft warm light along the edges of every
//! monitor while Hekaton acts. It replaces the corner tag and the mark on the pointer, which blinked
//! between steps. It fades in when the first step comes and fades out when the job is over.
//!
//! Each monitor gets 4 thin strips (top, bottom, left, right), never a window over the whole
//! screen: the middle of the screen has no window of ours at all. Every strip is a [`Piece`], so it
//! is click-through, never activated, topmost, and excluded from capture before it is ever shown.
//! The pixels are drawn once per monitor layout; a fade only changes the window's alpha.

use std::time::Instant;

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::BOOL;

#[cfg(test)]
use super::draw;
use super::view::Piece;

// The light, the strips and the fade are shared with the Mac (`hekaton_core::signart`), so both
// show the same glow at the same moments.
pub(crate) use hekaton_core::signart::{REACH_PX, parts, strip};
use hekaton_core::signart::{fade_alpha, fade_step};

/// Every monitor's rectangle and scale (1.0 = 96 dpi).
fn monitors() -> Vec<(RECT, f32)> {
    #[cfg(test)]
    if let Some((area, _)) = *super::view::TEST_AREA
        .lock()
        .unwrap_or_else(|e| e.into_inner())
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
        let mid = POINT {
            x: (area.left + area.right) / 2,
            y: (area.top + area.bottom) / 2,
        };
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: plain value lookups; the DPI goes into locals.
        let _ = unsafe {
            GetDpiForMonitor(
                MonitorFromPoint(mid, MONITOR_DEFAULTTONEAREST),
                MDT_EFFECTIVE_DPI,
                &mut dx,
                &mut dy,
            )
        };
        return vec![(area, (dx.max(48) as f32 / 96.0).clamp(0.5, 4.0))];
    }
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
        let (mut dx, mut dy) = (96u32, 96u32);
        // SAFETY: reads the monitor's DPI into locals.
        let _ = unsafe { GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
        let scale = (dx.max(48) as f32 / 96.0).clamp(0.5, 4.0);
        // SAFETY: `l` is the Vec passed below; `r` is the monitor's rectangle.
        unsafe { (*(l.0 as *mut Vec<(RECT, f32)>)).push((*r, scale)) };
        BOOL(1)
    }
    let mut out: Vec<(RECT, f32)> = Vec::new();
    // SAFETY: the callback only pushes into `out`, which outlives the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut out as isize)) };
    out
}

/// The glow's windows and its fade.
pub(crate) struct Glow {
    exclude: bool,
    layout: Vec<(RECT, f32)>,
    pieces: Vec<(Piece, i32, i32)>,
    /// 0 = gone, 1 = full.
    level: f32,
    target: f32,
    last: Instant,
    shown_alpha: u8,
}

impl Glow {
    pub(crate) fn new(exclude: bool) -> Self {
        Self {
            exclude,
            layout: Vec::new(),
            pieces: Vec::new(),
            level: 0.0,
            target: 0.0,
            last: Instant::now(),
            shown_alpha: 0,
        }
    }

    /// Make the strips for the monitors as they are now. False when a piece could not be made.
    fn build(&mut self, layout: Vec<(RECT, f32)>) -> bool {
        self.pieces.clear();
        self.shown_alpha = 0;
        for &(m, scale) in &layout {
            let (w, h) = (m.right - m.left, m.bottom - m.top);
            let reach = (REACH_PX * scale).round() as i32;
            for (x, y, pw, ph) in parts(w, h, reach) {
                if pw <= 0 || ph <= 0 {
                    continue;
                }
                let Some(mut p) = Piece::new(pw, ph, self.exclude) else {
                    self.pieces.clear();
                    return false;
                };
                if !p.paint(pw, ph, &strip(w, h, (x, y, pw, ph), scale)) {
                    self.pieces.clear();
                    return false;
                }
                self.pieces.push((p, m.left + x, m.top + y));
            }
        }
        self.layout = layout;
        true
    }

    /// Fade in (or back in, from wherever a fade out has got to). False when Windows refused.
    pub(crate) fn show(&mut self) -> bool {
        let now = monitors();
        if (now != self.layout || self.pieces.is_empty()) && !self.build(now) {
            return false;
        }
        if self.level <= 0.0 {
            self.last = Instant::now();
        }
        self.target = 1.0;
        true
    }

    /// Fade out.
    pub(crate) fn hide(&mut self) {
        self.target = 0.0;
    }

    /// Still fading?
    pub(crate) fn busy(&self) -> bool {
        self.level != self.target
    }

    /// One frame of the fade.
    pub(crate) fn tick(&mut self) {
        let dt = self.last.elapsed().as_secs_f32() * 1000.0;
        self.last = Instant::now();
        self.level = fade_step(self.level, self.target, dt);
        let alpha = fade_alpha(self.level);
        if alpha == self.shown_alpha {
            return;
        }
        self.shown_alpha = alpha;
        for (p, x, y) in &mut self.pieces {
            if alpha == 0 {
                p.hide();
            } else {
                p.commit(*x, *y, alpha);
            }
        }
    }

    /// Hide at once (the sign is being switched off).
    pub(crate) fn drop_now(&mut self) {
        self.level = 0.0;
        self.target = 0.0;
        self.shown_alpha = 0;
        for (p, ..) in &mut self.pieces {
            p.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_is_brightest_at_the_edge_and_gone_by_its_reach() {
        let px = strip(800, 600, (0, 0, 800, 60), 1.0);
        let a = |y: i32| draw::alpha_of(px[(y * 800 + 400) as usize]);
        assert!(a(0) > 200, "edge {}", a(0));
        for y in 1..46 {
            assert!(a(y) <= a(y - 1), "falls off at {y}");
        }
        assert!(a(8) < 140 && a(8) > 20, "soft, not a line: {}", a(8));
        assert_eq!(a(46), 0);
        assert_eq!(a(59), 0);
    }

    #[test]
    fn the_middle_of_the_screen_has_no_window() {
        for (x, y, w, h) in parts(1920, 1080, 46) {
            let inside_middle = x < 960 && x + w > 960 && y < 540 && y + h > 540;
            assert!(!inside_middle, "a strip covers the middle: {x},{y} {w}x{h}");
        }
        // Every lit pixel is in exactly one strip.
        let mut count = vec![0u8; 1920 * 1080];
        for (x, y, w, h) in parts(1920, 1080, 46) {
            for yy in y..y + h {
                for xx in x..x + w {
                    count[(yy * 1920 + xx) as usize] += 1;
                }
            }
        }
        for y in 0..1080 {
            for x in 0..1920 {
                let edge = x < 46 || y < 46 || x >= 1920 - 46 || y >= 1080 - 46;
                assert_eq!(count[y * 1920 + x], u8::from(edge), "{x},{y}");
            }
        }
    }

    #[test]
    fn corners_take_light_from_both_edges() {
        let px = strip(800, 600, (0, 0, 800, 46), 1.0);
        let a = |x: i32, y: i32| draw::alpha_of(px[(y * 800 + x) as usize]);
        assert!(a(10, 10) > a(400, 10));
        assert_eq!(a(10, 20), a(20, 10), "the same both ways");
    }

    #[test]
    fn strips_are_premultiplied() {
        for p in strip(400, 300, (0, 0, 400, 46), 1.5) {
            let a = p >> 24;
            for sh in [0, 8, 16] {
                assert!((p >> sh) & 0xFF <= a, "{p:08x}");
            }
        }
    }
}
