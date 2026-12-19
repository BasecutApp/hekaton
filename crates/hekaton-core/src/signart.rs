//! The "AI is driving" sign's look and timing, shared by the Windows and Mac backends so both show
//! the same glow, fade and ripple at the same moments (2026-12-18, Mac parity). Pixels and rules
//! only, no OS calls, so every shape and every timing rule is unit-tested on any system.
//!
//! Pixel buffers are rows of premultiplied BGRA packed in a `u32` (`0xAARRGGBB`): what a Windows
//! DIB section hands `UpdateLayeredWindow`, and what a CoreGraphics bitmap context reads with
//! `kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little`.

use std::time::Duration;

// ------------------------------------------------------------------------------------- timing

/// With no word about the job, it is over this long after the last acting step.
pub const HOLD: Duration = Duration::from_secs(10);
/// After this long without a step, a person who uses the mouse or keyboard gets the screen back.
pub const GRACE: Duration = Duration::from_millis(1500);
/// How many ticks with the person's own input that takes: a nudge of the mouse is not work.
pub const BUSY_TICKS: u32 = 10;
/// A job that says nothing for this long is over, whatever it said at the start.
pub const JOB_MAX: Duration = Duration::from_secs(60);
/// A stop that is taken back this fast (a program cutting off one call) does not blink the sign.
pub const END_AFTER_MS: u64 = 400;
/// A mouse action this recent puts the sign on the pointer's monitor, else the front window's.
pub const MOUSE_RECENT: Duration = Duration::from_secs(3);
/// The sign thread's timer while the sign is up or still fading.
pub const TICK_MS: u32 = 50;

/// At a job's end: did a step come so lately (`quiet` ms ago) that someone else may still be acting?
pub fn still_acting(quiet: u64) -> bool {
    quiet <= GRACE.as_millis() as u64
}

/// The rule for taking the sign down. `end` and `job` are times like `now` (0 = none), `quiet` is
/// how long ago the last step was, in ms, `person` the ticks in which the person used the computer
/// since the last step.
pub fn over(now: u64, end: u64, job: u64, quiet: u64, hold: Duration, person: u32) -> bool {
    if end != 0 {
        return now >= end;
    }
    now >= job
        && (quiet > hold.as_millis() as u64
            || (quiet > GRACE.as_millis() as u64 && person >= BUSY_TICKS))
}

// ------------------------------------------------------------------------------------- pixels

/// `rgb` (0xRRGGBB) at `alpha`, premultiplied.
pub fn px(rgb: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let ch = |shift: u32| ((rgb >> shift) & 0xFF) * a / 255;
    (a << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// `a` moved towards `b` by `t` (0..1), per channel.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << shift
    };
    ch(16) | ch(8) | ch(0)
}

// --------------------------------------------------------------------------------------- glow

/// How far the light reaches into the screen at 100% scale (96 dpi on Windows, 1 point on a Mac).
pub const REACH_PX: f32 = 46.0;
/// The bright line right at the edge.
pub const LINE: u32 = 0xFFD98F;
/// The light further in.
pub const DEEP: u32 = 0xE08A2C;
/// Fade in, in ms.
pub const FADE_IN_MS: f32 = 320.0;
/// Fade out, in ms.
pub const FADE_OUT_MS: f32 = 700.0;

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
pub fn strip(mon_w: i32, mon_h: i32, part: (i32, i32, i32, i32), scale: f32) -> Vec<u32> {
    let (x0, y0, w, h) = part;
    let reach = (REACH_PX * scale).max(8.0);
    let mut out = vec![0; (w.max(0) * h.max(0)) as usize];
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
            out[(y * w + x) as usize] = px(
                mix(DEEP, LINE, t),
                (a * 255.0).round().clamp(0.0, 255.0) as u8,
            );
        }
    }
    out
}

/// The 4 strips of a monitor `w` x `h` with light reaching `r` px: (x, y, w, h) each, in monitor
/// coordinates, covering every lit pixel once. The middle of the screen has no window at all.
pub fn parts(w: i32, h: i32, r: i32) -> [(i32, i32, i32, i32); 4] {
    let r = r.min(w / 2).min(h / 2).max(1);
    [
        (0, 0, w, r),
        (0, h - r, w, r),
        (0, r, r, h - 2 * r),
        (w - r, r, r, h - 2 * r),
    ]
}

/// The glow's fade: 0 = gone, 1 = full, moved towards `target` over `dt_ms`.
pub fn fade_step(level: f32, target: f32, dt_ms: f32) -> f32 {
    if level < target {
        (level + dt_ms / FADE_IN_MS).min(target)
    } else if level > target {
        (level - dt_ms / FADE_OUT_MS).max(target)
    } else {
        level
    }
}

/// The glow's window alpha (0..255) at fade `level`: a smooth step, so it eases in and out.
pub fn fade_alpha(level: f32) -> u8 {
    let k = level.clamp(0.0, 1.0);
    (k * k * (3.0 - 2.0 * k) * 255.0).round() as u8
}

// ------------------------------------------------------------------------------------- ripple

/// The ripple's size on screen at 100% scale (`ripple_px` in `sign.json`).
pub const RIPPLE_PX: i32 = 128;
/// One ripple (`ripple_ms` in `sign.json`).
pub const RIPPLE_MS: u32 = 400;

/// Which of `count` ripple frames shows `elapsed_ms` into a ripple; `None` once it is over.
pub fn ripple_frame(elapsed_ms: u128, count: usize) -> Option<usize> {
    let t = elapsed_ms as f32 / RIPPLE_MS.max(1) as f32;
    if t >= 1.0 || count == 0 {
        return None;
    }
    Some(((t * count as f32) as usize).min(count - 1))
}

/// One PNG as premultiplied BGRA, any colour type expanded to RGBA: (width, height, pixels).
/// `None` when it does not decode.
pub fn decode_png(bytes: &[u8]) -> Option<(i32, i32, Vec<u32>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let chans = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => return None,
    };
    let stride = info.line_size;
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &buf[y * stride..y * stride + w * chans];
        for p in row.chunks_exact(chans) {
            let (r, g, b, a) = match chans {
                4 => (p[0], p[1], p[2], p[3]),
                3 => (p[0], p[1], p[2], 255),
                2 => (p[0], p[0], p[0], p[1]),
                _ => (p[0], p[0], p[0], 255),
            };
            let rgb = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
            out.push(px(rgb, a));
        }
    }
    Some((w as i32, h as i32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_of(p: u32) -> u8 {
        (p >> 24) as u8
    }

    #[test]
    fn the_light_is_brightest_at_the_edge_and_gone_by_its_reach() {
        let px = strip(800, 600, (0, 0, 800, 60), 1.0);
        let a = |y: i32| alpha_of(px[(y * 800 + 400) as usize]);
        assert!(a(0) > 200, "edge {}", a(0));
        for y in 1..46 {
            assert!(a(y) <= a(y - 1), "falls off at {y}");
        }
        assert!(a(8) < 140 && a(8) > 20, "soft, not a line: {}", a(8));
        assert_eq!(a(46), 0);
    }

    #[test]
    fn a_retina_strip_is_the_same_light_at_twice_the_pixels() {
        let one = strip(800, 600, (0, 0, 800, 46), 1.0);
        let two = strip(1600, 1200, (0, 0, 1600, 92), 2.0);
        let a1 = alpha_of(one[(10 * 800 + 400) as usize]);
        let a2 = alpha_of(two[(20 * 1600 + 800) as usize]);
        assert!(a1.abs_diff(a2) <= 12, "{a1} vs {a2}");
    }

    #[test]
    fn the_fade_takes_its_time_both_ways_and_eases() {
        let mut level = 0.0;
        let mut steps = 0;
        while level < 1.0 {
            level = fade_step(level, 1.0, TICK_MS as f32);
            steps += 1;
        }
        assert_eq!(steps, (FADE_IN_MS / TICK_MS as f32).ceil() as i32);
        let mut out = 0;
        while level > 0.0 {
            level = fade_step(level, 0.0, TICK_MS as f32);
            out += 1;
        }
        assert_eq!(out, (FADE_OUT_MS / TICK_MS as f32).ceil() as i32);
        assert_eq!(fade_alpha(0.0), 0);
        assert_eq!(fade_alpha(1.0), 255);
        assert!(fade_alpha(0.1) < 25, "eases in: {}", fade_alpha(0.1));
    }

    #[test]
    fn a_ripple_plays_each_frame_once_then_ends() {
        let seen: Vec<usize> = (0..400)
            .step_by(10)
            .filter_map(|ms| ripple_frame(ms, 12))
            .collect();
        assert_eq!(seen.first(), Some(&0));
        assert_eq!(seen.last(), Some(&11));
        assert!(seen.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(ripple_frame(400, 12), None);
        assert_eq!(ripple_frame(0, 0), None);
    }

    #[test]
    fn the_rule_for_taking_the_sign_down() {
        let rule = |quiet, job, person| over(50_000, 0, job, quiet, HOLD, person);
        assert!(!rule(2000, 0, BUSY_TICKS - 1), "a nudge is not work");
        assert!(rule(2000, 0, BUSY_TICKS));
        assert!(!rule(1000, 0, BUSY_TICKS), "Hekaton acted a moment ago");
        assert!(!rule(9000, 60_000, BUSY_TICKS), "a running job stays");
        assert!(
            !rule(9000, 0, 0) && rule(10_001, 0, 0),
            "nobody there: the hold"
        );
        assert!(over(100, 100, 0, 0, HOLD, 0), "an end that has come");
        assert!(
            !over(99, 100, 0, 99_999, HOLD, 99),
            "an end still to come wins"
        );
    }
}
