//! Pixels for the sign, with no Windows calls, so every shape is unit-tested. Colours come from
//! the art settings (`assets/sign/sign.json`), never from constants here.
//!
//! Buffers are rows of premultiplied BGRA packed in a `u32` (`0xAARRGGBB`), the layout a 32-bit
//! top-down DIB section hands `UpdateLayeredWindow`.

/// `rgb` (0xRRGGBB) at `alpha`, premultiplied.
pub(crate) fn px(rgb: u32, alpha: u8) -> u32 {
    let a = u32::from(alpha);
    let ch = |shift: u32| ((rgb >> shift) & 0xFF) * a / 255;
    (a << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// The alpha of a premultiplied pixel.
#[cfg(test)]
pub(crate) fn alpha_of(p: u32) -> u8 {
    (p >> 24) as u8
}

/// `0xRRGGBB` as a GDI `COLORREF` value (`0x00BBGGRR`).
pub(crate) fn colorref(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

/// `a` moved towards `b` by `t` (0..1), per channel.
pub(crate) fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round().clamp(0.0, 255.0) as u32) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// A shape's coverage of one pixel from its signed distance (negative inside), for a 1 px soft edge.
fn coverage(distance: f32) -> f32 {
    (0.5 - distance).clamp(0.0, 1.0)
}

/// Lay `rgb` at `cover` (0..1) over the premultiplied pixel `dst`.
fn blend(dst: &mut u32, rgb: u32, cover: f32) {
    if cover <= 0.0 {
        return;
    }
    let a = (cover * 255.0).round().clamp(0.0, 255.0) as u32;
    if a >= 255 {
        *dst = px(rgb, 255);
        return;
    }
    let src = px(rgb, a as u8);
    let inv = 255 - a;
    let m = |shift: u32| {
        let s = (src >> shift) & 0xFF;
        let d = (*dst >> shift) & 0xFF;
        (s + d * inv / 255).min(255)
    };
    *dst = (m(24) << 24) | (m(16) << 16) | (m(8) << 8) | m(0);
}

/// A transparent buffer.
pub(crate) fn clear(w: i32, h: i32) -> Vec<u32> {
    vec![0; (w.max(0) * h.max(0)) as usize]
}

/// A ring of outer radius `r`, `thick` px wide, with an `edge`-coloured rim of `edge_px` both
/// sides, centred in a square of `size` px, at `alpha`. The placeholder mark and ripple until the
/// art arrives.
#[allow(clippy::too_many_arguments)]
pub(crate) fn ring(
    size: i32,
    r: f32,
    thick: f32,
    edge_px: f32,
    rgb: u32,
    edge: u32,
    alpha: f32,
) -> Vec<u32> {
    let mut buf = clear(size, size);
    let c = size as f32 / 2.0;
    let mid = r - thick / 2.0;
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 + 0.5 - c).powi(2) + (y as f32 + 0.5 - c).powi(2)).sqrt();
            let off = (d - mid).abs();
            let p = &mut buf[(y * size + x) as usize];
            blend(p, edge, coverage(off - (thick / 2.0 + edge_px)) * alpha);
            blend(p, rgb, coverage(off - thick / 2.0) * alpha);
        }
    }
    buf
}

/// Shrink (or grow) a premultiplied image by area averaging: each output pixel is the mean of the
/// source area it covers. Exact for 2:1 (a 128 px master shown at 64 px).
pub(crate) fn resample(src: &[u32], sw: i32, sh: i32, dw: i32, dh: i32) -> Vec<u32> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut out = clear(dw, dh);
    let (fx, fy) = (sw as f32 / dw as f32, sh as f32 / dh as f32);
    for oy in 0..dh {
        let (y0, y1) = (oy as f32 * fy, (oy + 1) as f32 * fy);
        for ox in 0..dw {
            let (x0, x1) = (ox as f32 * fx, (ox + 1) as f32 * fx);
            let mut acc = [0f32; 4];
            let mut area = 0f32;
            let mut y = y0.floor() as i32;
            while (y as f32) < y1 && y < sh {
                let wy = (y1.min((y + 1) as f32) - y0.max(y as f32)).max(0.0);
                let mut x = x0.floor() as i32;
                while (x as f32) < x1 && x < sw {
                    let wx = (x1.min((x + 1) as f32) - x0.max(x as f32)).max(0.0);
                    let w = wx * wy;
                    let p = src[(y * sw + x) as usize];
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += ((p >> (k * 8)) & 0xFF) as f32 * w;
                    }
                    area += w;
                    x += 1;
                }
                y += 1;
            }
            if area > 0.0 {
                let mut v = 0u32;
                for (k, a) in acc.iter().enumerate() {
                    v |= ((a / area).round().clamp(0.0, 255.0) as u32) << (k * 8);
                }
                out[(oy * dw + ox) as usize] = v;
            }
        }
    }
    out
}

/// A premultiplied BGRA pixel back to straight alpha.
pub(crate) fn unpremultiply(p: u32) -> u32 {
    let a = p >> 24;
    if a == 0 || a == 255 {
        return if a == 0 { 0 } else { p };
    }
    let ch = |sh: u32| (((p >> sh) & 0xFF) * 255 / a).min(255) << sh;
    (a << 24) | ch(16) | ch(8) | ch(0)
}

/// Is `(x, y)` inside a `w` x `h` rounded rectangle with corner radius `r`?
pub(crate) fn in_pill(x: i32, y: i32, w: i32, h: i32, r: i32) -> bool {
    if x < 0 || y < 0 || x >= w || y >= h {
        return false;
    }
    let r = r.min(w / 2).min(h / 2);
    let cx = if x < r {
        r
    } else if x >= w - r {
        w - r - 1
    } else {
        return true;
    };
    let cy = if y < r {
        r
    } else if y >= h - r {
        h - r - 1
    } else {
        return true;
    };
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= r * r
}

/// Where the tag's pieces go, in screen px, from its layout and the two text widths.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TagGeometry {
    pub(crate) w: i32,
    pub(crate) h: i32,
    pub(crate) radius: i32,
    pub(crate) alpha: u8,
    pub(crate) border: i32,
    pub(crate) hairline: i32,
    pub(crate) hairline_inset: i32,
    /// The dot's centre and radius (radius 0 = no dot).
    pub(crate) dot: (f32, f32, f32),
    /// The key strip's box (w or h 0 = none).
    pub(crate) strip: (i32, i32, i32, i32),
    /// Both lines start at `text_x`; each is drawn on its baseline.
    pub(crate) text_x: i32,
    pub(crate) head_baseline: i32,
    pub(crate) hint_baseline: i32,
}

impl TagGeometry {
    /// Lay the tag out at `scale` for lines `head_w` and `hint_w` px wide.
    pub(crate) fn new(t: &super::assets::TagStyle, scale: f32, head_w: i32, hint_w: i32) -> Self {
        let s = |v: f32| (v * scale).round() as i32;
        let text_x = s(t.text_x);
        let w = s(t.width).max(text_x + head_w.max(hint_w) + s(t.text_right));
        let h = s(t.height).max(4);
        let radius = if t.radius < 0.0 { h / 2 } else { s(t.radius) };
        let thin = |v: f32| if v > 0.0 { s(v).max(1) } else { 0 };
        let r = t.dot_px * scale / 2.0;
        Self {
            w,
            h,
            radius,
            alpha: t.alpha,
            border: thin(t.border_px),
            hairline: thin(t.hairline_px),
            hairline_inset: s(t.hairline_inset),
            dot: (w as f32 - t.dot_right * scale, t.dot_y * scale, r),
            strip: (s(t.strip.0), s(t.strip.1), s(t.strip.2), s(t.strip.3)),
            text_x,
            head_baseline: s(t.head_baseline),
            hint_baseline: s(t.hint_baseline),
        }
    }
}

/// The tag's colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TagColours {
    pub(crate) plate: u32,
    pub(crate) edge: u32,
    pub(crate) dot: u32,
}

/// The tag's plate: `plate` at the plate's alpha inside a rounded rectangle, an `edge` rim and
/// optional hairline, the key strip (`strip`, premultiplied `(w, h, pixels)`, scaled into its box;
/// else a drawn Greek key in `edge`), and, when `dot_on`, the dot. Text goes on afterwards (GDI);
/// [`seal_plate`] then puts the plate's alpha back under it.
pub(crate) fn tag_plate(
    g: &TagGeometry,
    c: &TagColours,
    dot_on: bool,
    strip: Option<&(i32, i32, Vec<u32>)>,
) -> Vec<u32> {
    let (w, h, r) = (g.w, g.h, g.radius);
    let mut buf = clear(w, h);
    let inset = |k: i32| in_pill_inset(w, h, r, k);
    let (hi0, hi1) = (g.hairline_inset, g.hairline_inset + g.hairline);
    for y in 0..h {
        for x in 0..w {
            if !inset(0)(x, y) {
                continue;
            }
            let rim = g.border > 0 && !inset(g.border)(x, y);
            let hair = g.hairline > 0 && inset(hi0)(x, y) && !inset(hi1)(x, y);
            buf[(y * w + x) as usize] = if rim || hair {
                px(c.edge, 255)
            } else {
                px(c.plate, g.alpha)
            };
        }
    }
    let (sx, sy, sw, sh) = g.strip;
    if sw > 0 && sh > 0 {
        let art = match strip {
            Some((iw, ih, img)) if *iw > 0 && *ih > 0 => resample(img, *iw, *ih, sw, sh),
            _ => key_strip(sw, sh, c.edge),
        };
        for y in 0..sh.min(h - sy) {
            for x in 0..sw.min(w - sx) {
                over(
                    &mut buf[((sy + y) * w + sx + x) as usize],
                    art[(y * sw + x) as usize],
                );
            }
        }
    }
    if dot_on && g.dot.2 > 0.0 {
        let (cx, cy, rad) = g.dot;
        for y in 0..h {
            for x in 0..w {
                let d =
                    ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt() - rad;
                if d < 1.0 {
                    blend(&mut buf[(y * w + x) as usize], c.dot, coverage(d));
                }
            }
        }
    }
    buf
}

/// Premultiplied "source over".
fn over(d: &mut u32, s: u32) {
    let keep = 255 - (s >> 24);
    let ch = |sh: u32| (((*d >> sh) & 0xFF) * keep / 255 + ((s >> sh) & 0xFF)).min(255) << sh;
    *d = ch(24) | ch(16) | ch(8) | ch(0);
}

/// A Greek key column `w` x `h` in `rgb`: stacked hooked frets, 1 px lines at 100% (the
/// fallback when there is no `tag/strip.png`). Units are 12 x 11 at 100%, scaled to fit.
pub(crate) fn key_strip(w: i32, h: i32, rgb: u32) -> Vec<u32> {
    let mut buf = clear(w, h);
    let units = ((h as f32 / (w as f32 * 11.0 / 12.0)).round() as i32).max(1);
    let uh = h as f32 / units as f32;
    let (kx, ky) = (w as f32 / 12.0, uh / 11.0);
    let line = kx.min(ky).max(1.0);
    // One fret in 12 x 11 units: outer hook open at the bottom left, inner spiral.
    let segs: [(f32, f32, f32, f32); 7] = [
        (0.0, 0.0, 12.0, 1.0),  // top
        (11.0, 0.0, 1.0, 11.0), // right
        (3.0, 10.0, 9.0, 1.0),  // bottom, open at the left
        (0.0, 0.0, 1.0, 8.0),   // left, stops short
        (3.0, 3.0, 1.0, 8.0),   // inner left
        (3.0, 3.0, 6.0, 1.0),   // inner top
        (8.0, 3.0, 1.0, 5.0),   // inner right
    ];
    for u in 0..units {
        let top = u as f32 * uh;
        for &(x0, y0, sw, sh) in &segs {
            let (ax, ay) = (x0 * kx, top + y0 * ky);
            let (bx, by) = (ax + (sw * kx).max(line), ay + (sh * ky).max(line));
            for y in ay.floor() as i32..by.ceil() as i32 {
                for x in ax.floor() as i32..bx.ceil() as i32 {
                    if (0..w).contains(&x) && (0..h).contains(&y) {
                        buf[(y * w + x) as usize] = px(rgb, 255);
                    }
                }
            }
        }
    }
    buf
}

/// A test for "inside the plate shrunk by `k` px on every side".
fn in_pill_inset(w: i32, h: i32, r: i32, k: i32) -> impl Fn(i32, i32) -> bool {
    move |x, y| in_pill(x - k, y - k, w - 2 * k, h - 2 * k, (r - k).max(0))
}

/// GDI text leaves alpha 0 where it drew. Inside the plate, put at least the plate's alpha back
/// and keep every channel within it (premultiplied).
pub(crate) fn seal_plate(buf: &mut [u32], g: &TagGeometry) {
    let floor = u32::from(g.alpha);
    for y in 0..g.h {
        for x in 0..g.w {
            if in_pill(x, y, g.w, g.h, g.radius) {
                let p = &mut buf[(y * g.w + x) as usize];
                let a = (*p >> 24).max(floor);
                let ch = |sh: u32| ((*p >> sh) & 0xFF).min(a) << sh;
                *p = (a << 24) | ch(16) | ch(8) | ch(0);
            }
        }
    }
}

/// Lay a 9-slice border image over `dst` (`w` x `h`): the 4 corners of `slice` image px are drawn
/// at `out` screen px, the edges between them tiled (or stretched) along the sides, the middle
/// left alone. `src` is premultiplied, `sw` x `sh`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn nine_slice(
    dst: &mut [u32],
    w: i32,
    h: i32,
    src: &[u32],
    sw: i32,
    sh: i32,
    slice: i32,
    out: i32,
    tile: bool,
) {
    let slice = slice.clamp(1, sw.min(sh) / 2);
    let out = out.clamp(1, w.min(h) / 2);
    // A sub-rectangle of the source, resampled to `dw` x `dh`.
    let part = |x0: i32, y0: i32, pw: i32, ph: i32, dw: i32, dh: i32| -> Vec<u32> {
        let mut cut = Vec::with_capacity((pw * ph) as usize);
        for y in y0..y0 + ph {
            cut.extend_from_slice(&src[(y * sw + x0) as usize..(y * sw + x0 + pw) as usize]);
        }
        resample(&cut, pw, ph, dw.max(1), dh.max(1))
    };
    let mut put = |img: &[u32], iw: i32, ih: i32, x0: i32, y0: i32, cw: i32, chh: i32| {
        for y in 0..chh.min(h - y0) {
            for x in 0..cw.min(w - x0) {
                let s = img[((y % ih) * iw + (x % iw)) as usize];
                let d = &mut dst[((y0 + y) * w + x0 + x) as usize];
                let a = s >> 24;
                // Premultiplied "source over".
                let keep = 255 - a;
                let ch = |v: u32, sh: u32| ((v >> sh) & 0xFF) * keep / 255 + ((s >> sh) & 0xFF);
                *d = (ch(*d, 24).min(255) << 24)
                    | (ch(*d, 16).min(255) << 16)
                    | (ch(*d, 8).min(255) << 8)
                    | ch(*d, 0).min(255);
            }
        }
    };
    let (mw, mh) = (sw - 2 * slice, sh - 2 * slice);
    let (inner_w, inner_h) = (w - 2 * out, h - 2 * out);
    // Corners.
    for (sx, sy, dx, dy) in [
        (0, 0, 0, 0),
        (sw - slice, 0, w - out, 0),
        (0, sh - slice, 0, h - out),
        (sw - slice, sh - slice, w - out, h - out),
    ] {
        let c = part(sx, sy, slice, slice, out, out);
        put(&c, out, out, dx, dy, out, out);
    }
    // Edges: one tile keeps the source's aspect at `out` thickness, or one stretch fills the side.
    if mw > 0 && inner_w > 0 {
        let len = if tile {
            ((mw * out) as f32 / slice as f32).round().max(1.0) as i32
        } else {
            inner_w
        };
        let top = part(slice, 0, mw, slice, len, out);
        let bottom = part(slice, sh - slice, mw, slice, len, out);
        put(&top, len, out, out, 0, inner_w, out);
        put(&bottom, len, out, out, h - out, inner_w, out);
    }
    if mh > 0 && inner_h > 0 {
        let len = if tile {
            ((mh * out) as f32 / slice as f32).round().max(1.0) as i32
        } else {
            inner_h
        };
        let left = part(0, slice, slice, mh, out, len);
        let right = part(sw - slice, slice, slice, mh, out, len);
        put(&left, out, len, 0, out, out, inner_h);
        put(&right, out, len, w - out, out, out, inner_h);
    }
}

/// The Hekaton pointer when there is no pointer art: the classic arrow (the spec's 7 points,
/// 19.5 units tall) filled with a vertical gradient from `top` to `bottom`, with an `edge` keyline
/// of 1.5 px at 32 px, in a square of `size` px. The tip (the hot spot) is at `size / 32` px.
pub(crate) fn pointer(size: i32, top: u32, bottom: u32, edge: u32) -> Vec<u32> {
    let s = size as f32 / 32.0;
    let unit = 26.0 * s / 19.5; // the arrow is 26 px tall at 32
    let tip = s.round();
    let arrow: [(f32, f32); 7] = [
        (0.0, 0.0),
        (0.0, 17.0),
        (4.0, 13.0),
        (7.0, 19.5),
        (9.5, 18.5),
        (6.6, 12.2),
        (12.0, 12.2),
    ];
    let poly: Vec<(f32, f32)> = arrow
        .iter()
        .map(|&(x, y)| (tip + x * unit, tip + y * unit))
        .collect();
    let keyline = 1.5 * s;
    let mut buf = clear(size, size);
    // 4x4 supersampling: how much of a pixel is inside the arrow, and inside it shrunk by the
    // keyline (approximated by testing the keyline distance in 8 directions).
    let dirs: [(f32, f32); 8] = [
        (1.0, 0.0),
        (-1.0, 0.0),
        (0.0, 1.0),
        (0.0, -1.0),
        (0.707, 0.707),
        (-0.707, 0.707),
        (0.707, -0.707),
        (-0.707, -0.707),
    ];
    let height = 19.5 * unit;
    for y in 0..size {
        for x in 0..size {
            let (mut outer, mut inner) = (0u32, 0u32);
            for sy in 0..4 {
                for sx in 0..4 {
                    let (fx, fy) = (
                        x as f32 + (sx as f32 + 0.5) / 4.0,
                        y as f32 + (sy as f32 + 0.5) / 4.0,
                    );
                    if point_in_polygon(&poly, fx, fy) {
                        outer += 1;
                        if dirs.iter().all(|&(dx, dy)| {
                            point_in_polygon(&poly, fx + dx * keyline, fy + dy * keyline)
                        }) {
                            inner += 1;
                        }
                    }
                }
            }
            if outer == 0 {
                continue;
            }
            let t = ((y as f32 + 0.5 - tip) / height).clamp(0.0, 1.0);
            let fill = mix(top, bottom, t);
            let p = &mut buf[(y * size + x) as usize];
            blend(p, edge, outer as f32 / 16.0);
            blend(p, fill, inner as f32 / 16.0);
        }
    }
    buf
}

/// Even-odd point in polygon.
fn point_in_polygon(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;

    const FG: u32 = 0xF2F2F2;
    const INK: u32 = 0x111111;

    fn at(buf: &[u32], w: i32, x: i32, y: i32) -> u32 {
        buf[(y * w + x) as usize]
    }

    #[test]
    fn premultiply_scales_colour_by_alpha() {
        assert_eq!(px(0xFFFFFF, 255), 0xFFFF_FFFF);
        assert_eq!(px(0xFFFFFF, 0), 0);
        assert_eq!(px(0xFF0000, 128), 0x8080_0000);
    }

    #[test]
    fn colorref_swaps_red_and_blue_and_mix_blends() {
        assert_eq!(colorref(0xC6FF3A), 0x3AFFC6);
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.5), 0x808080);
        assert_eq!(mix(0x102030, 0x102030, 0.7), 0x102030);
    }

    #[test]
    fn a_ring_is_hollow_with_an_edge() {
        let r = ring(48, 20.0, 4.0, 1.5, FG, INK, 1.0);
        assert_eq!(alpha_of(at(&r, 48, 24, 24)), 0, "centre is clear");
        assert_eq!(alpha_of(at(&r, 48, 0, 0)), 0, "corner is clear");
        assert_eq!(at(&r, 48, 24, 24 - 18), px(FG, 255), "on the ring");
        let faded = ring(48, 20.0, 4.0, 1.5, FG, INK, 0.5);
        assert!(alpha_of(at(&faded, 48, 24, 6)) < 200);
    }

    #[test]
    fn resample_halves_by_averaging_and_keeps_same_size_as_is() {
        let w = px(0xFFFFFF, 255);
        // 4x2: the left 2x2 block is half covered, the right one fully.
        let src = vec![w, 0, w, w, 0, w, w, w];
        let half = resample(&src, 4, 2, 2, 1);
        assert_eq!(half.len(), 2);
        assert_eq!(alpha_of(half[0]), 128, "half covered");
        assert_eq!(half[1], w, "fully covered");
        assert_eq!(resample(&src, 4, 2, 4, 2), src);
        let big = resample(&vec![w; 128 * 128], 128, 128, 64, 64);
        assert!(big.iter().all(|&p| p == w));
        let odd = resample(&vec![w; 128 * 128], 128, 128, 96, 96);
        assert!(
            odd.iter().all(|&p| p == w),
            "150% scale keeps a solid image solid"
        );
    }

    #[test]
    fn unpremultiply_undoes_px() {
        assert_eq!(unpremultiply(px(0xFF8040, 128)) >> 24, 128);
        let back = unpremultiply(px(0xFF8040, 128)) & 0xFF_FFFF;
        assert!((back >> 16) >= 0xFD && ((back >> 8) & 0xFF).abs_diff(0x80) <= 2);
        assert_eq!(unpremultiply(px(0x123456, 0)), 0);
        assert_eq!(unpremultiply(px(0x123456, 255)), px(0x123456, 255));
    }

    #[test]
    fn the_pill_test_rounds_its_corners() {
        assert!(in_pill(20, 10, 100, 36, 18));
        assert!(!in_pill(0, 0, 100, 36, 18));
        assert!(in_pill(18, 0, 100, 36, 18));
        assert!(!in_pill(100, 10, 100, 36, 18));
    }

    fn geometry(t: &super::super::assets::TagStyle) -> TagGeometry {
        TagGeometry::new(t, 1.0, 229, 141)
    }

    const GILT: u32 = 0xC4AA70;
    const DOT: u32 = 0xDECA96;
    fn colours() -> TagColours {
        TagColours {
            plate: INK,
            edge: GILT,
            dot: DOT,
        }
    }

    #[test]
    fn the_tag_is_laid_out_to_the_spec() {
        let t = super::super::assets::TagStyle::default();
        let g = geometry(&t);
        assert_eq!((g.w, g.h, g.radius, g.alpha), (300, 64, 4, 245));
        assert_eq!((g.text_x, g.head_baseline, g.hint_baseline), (34, 29, 50));
        assert_eq!(g.dot, (286.0, 17.0, 3.0));
        assert_eq!(g.strip, (10, 10, 12, 44));
        assert_eq!(
            TagGeometry::new(&t, 1.0, 300, 10).w,
            34 + 300 + 24,
            "grows to fit"
        );
        let big = TagGeometry::new(&t, 1.5, 344, 212);
        assert_eq!((big.w, big.h, big.text_x), (450, 96, 51), "150%");
    }

    #[test]
    fn the_tag_plate_has_its_edge_strip_dot_and_alpha() {
        let t = super::super::assets::TagStyle::default();
        let g = geometry(&t);
        let w = g.w;
        let on = tag_plate(&g, &colours(), true, None);
        let off = tag_plate(&g, &colours(), false, None);
        assert_eq!(alpha_of(at(&on, w, 0, 0)), 0, "rounded corner clear");
        assert_eq!(at(&on, w, 150, 0), px(GILT, 255), "edge");
        assert_eq!(at(&on, w, 150, 40), px(INK, 245), "plate at its alpha");
        assert_eq!(at(&on, w, 286, 17), px(DOT, 255), "dot on");
        assert_eq!(at(&off, w, 286, 17), px(INK, 245), "dot off");
        let strip_ink = (10..22)
            .flat_map(|x| (10..54).map(move |y| (x, y)))
            .filter(|&(x, y)| at(&on, w, x, y) == px(GILT, 255))
            .count();
        assert!(strip_ink > 60, "the key strip is drawn ({strip_ink} px)");
        let mut gdi = on.clone();
        gdi[(40 * w + 150) as usize] = 0x00FF_FFFF; // GDI text with alpha 0
        seal_plate(&mut gdi, &g);
        assert_eq!(
            gdi[(40 * w + 150) as usize],
            0xF5F5_F5F5,
            "plate alpha, channels within it"
        );
        assert_eq!(alpha_of(gdi[0]), 0, "corners stay clear");
        let image = (2, 2, vec![px(0x00FF00, 255); 4]);
        let with = tag_plate(&g, &colours(), true, Some(&image));
        assert_eq!(
            at(&with, w, 15, 30),
            px(0x00FF00, 255),
            "strip image scaled into its box"
        );
    }

    #[test]
    fn a_nine_slice_border_keeps_corners_and_tiles_edges() {
        // A 6x6 source: red corners (2 px), blue edge middles, clear centre.
        let (red, blue) = (px(0xFF0000, 255), px(0x0000FF, 255));
        let mut src = vec![0u32; 36];
        for y in 0..6 {
            for x in 0..6 {
                let edge_x = !(2..4).contains(&x);
                let edge_y = !(2..4).contains(&y);
                src[y * 6 + x] = if edge_x && edge_y {
                    red
                } else if edge_x || edge_y {
                    blue
                } else {
                    0
                };
            }
        }
        let (w, h) = (40, 20);
        let mut dst = vec![px(INK, 255); (w * h) as usize];
        nine_slice(&mut dst, w, h, &src, 6, 6, 2, 4, true);
        assert_eq!(at(&dst, w, 0, 0), red);
        assert_eq!(at(&dst, w, 39, 19), red);
        assert_eq!(at(&dst, w, 20, 1), blue, "top edge");
        assert_eq!(at(&dst, w, 1, 10), blue, "left edge");
        assert_eq!(at(&dst, w, 20, 10), px(INK, 255), "middle untouched");
    }

    #[test]
    fn the_drawn_pointer_is_a_gilt_arrow_with_a_keyline() {
        let (top, bottom) = (0xDECA96, 0xA0844E);
        let p = pointer(32, top, bottom, INK);
        assert_eq!(p.len(), 32 * 32);
        assert!(alpha_of(at(&p, 32, 1, 1)) > 0, "the tip is at the hot spot");
        assert_eq!(at(&p, 32, 1, 10), px(INK, 255), "left keyline is ink");
        let fill = at(&p, 32, 5, 12);
        assert_eq!(alpha_of(fill), 255);
        let want = mix(top, bottom, (12.5 - 1.0) / 26.0);
        for sh in [16, 8, 0] {
            assert!(
                ((fill >> sh) & 0xFF).abs_diff((want >> sh) & 0xFF) <= 3,
                "gilt fill"
            );
        }
        assert_eq!(
            alpha_of(at(&p, 32, 20, 4)),
            0,
            "right of the arrow is clear"
        );
        assert_eq!(pointer(64, top, bottom, INK).len(), 64 * 64);
    }
}
