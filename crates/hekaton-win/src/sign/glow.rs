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

use super::draw;
use super::view::Piece;

/// How far the light reaches into the screen at 96 dpi, in px.
pub(crate) const REACH_PX: f32 = 46.0;
/// The bright line right at the edge.
const LINE: u32 = 0xFFD98F;
/// The light further in.
const DEEP: u32 = 0xE08A2C;
/// Fade in and fade out, in ms.
const FADE_IN_MS: f32 = 320.0;
const FADE_OUT_MS: f32 = 700.0;

/// How strong the light is `d` px in from one edge (0..1), and how much of it is the bright line.
fn light(d: f32, scale: f32, reach: f32) -> (f32, f32) {
    if d >= reach {
        return (0.0, 0.0);
    }
    let line = 0.80 * (-d / (1.5 * scale)).exp();
    let k = 1.0 - d / reach;
    let wide = 0.40 * k * k * (3.0 - 2.0 * k) * k;
    let a = (line + wide).min(1.0);
    (a, if a > 0.0 { line / (line + wide) } else { 0.0 })
}

/// The glow's pixels for the part `(x, y, w, h)` of a monitor `mon_w` x `mon_h` px, in monitor
/// coordinates. Premultiplied BGRA rows. Corners take light from both edges.
pub(crate) fn strip(mon_w: i32, mon_h: i32, part: (i32, i32, i32, i32), scale: f32) -> Vec<u32> {
    let (x0, y0, w, h) = part;
    let reach = (REACH_PX * scale).max(8.0);
    let mut out = draw::clear(w, h);
    for y in 0..h {
        let gy = y0 + y;
        let dy = gy.min(mon_h - 1 - gy).max(0) as f32;
        let (ay, ly) = light(dy, scale, reach);
        for x in 0..w {
            let gx = x0 + x;
            let dx = gx.min(mon_w - 1 - gx).max(0) as f32;
            let (ax, lx) = light(dx, scale, reach);
            let a = 1.0 - (1.0 - ax) * (1.0 - ay);
            if a <= 0.002 {
                continue;
            }
            let t = if ax >= ay { lx } else { ly };
            out[(y * w + x) as usize] = draw::px(
                draw::mix(DEEP, LINE, t),
                (a * 255.0).round().clamp(0.0, 255.0) as u8,
            );
        }
    }
    out
}

/// The 4 strips of a monitor `w` x `h` with light reaching `r` px: (x, y, w, h) each, in monitor
/// coordinates, covering every lit pixel once.
pub(crate) fn parts(w: i32, h: i32, r: i32) -> [(i32, i32, i32, i32); 4] {
    let r = r.min(w / 2).min(h / 2).max(1);
    [
        (0, 0, w, r),
        (0, h - r, w, r),
        (0, r, r, h - 2 * r),
        (w - r, r, r, h - 2 * r),
    ]
}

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
        if self.level < self.target {
            self.level = (self.level + dt / FADE_IN_MS).min(self.target);
        } else if self.level > self.target {
            self.level = (self.level - dt / FADE_OUT_MS).max(self.target);
        }
        let k = self.level;
        let alpha = (k * k * (3.0 - 2.0 * k) * 255.0).round() as u8;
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
