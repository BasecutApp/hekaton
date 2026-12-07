//! The sign's art, embedded at build time from `crates/hekaton-win/assets/sign/` (see `build.rs`
//! and that folder's README): the settings in `sign.json` (4 colours, the tag's fonts and layout,
//! sizes and timings), the turning mark (`mark/mark_NNN.png`), the click ripple
//! (`ripple/ripple_NNN.png`), the pointer (`pointer/pointer_NN.png`), the tag's optional border
//! image (`tag/border.png`) and the tag's fonts (`fonts/`). Anything missing, or art that breaks
//! the rules, falls back to drawing code in the settings' colours: bad art never breaks the sign.

use serde_json::Value;

use super::draw;

include!(concat!(env!("OUT_DIR"), "/sign_assets.rs"));

/// The art settings.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Style {
    /// The mark's colour (placeholder ring and ripple, drawn pointer badge).
    pub(crate) mark: u32,
    /// The dark keyline round the mark and the pointer.
    pub(crate) edge: u32,
    /// The tag's plate.
    pub(crate) tag_background: u32,
    /// The tag's first line.
    pub(crate) tag_text: u32,
    /// The tag's second line (the stop hint).
    pub(crate) tag_hint_text: u32,
    /// The tag's edge and its key strip (gilt).
    pub(crate) tag_edge: u32,
    /// The tag's blinking dot.
    pub(crate) tag_dot: u32,
    /// The drawn pointer's fill, top to bottom (used when there is no pointer art).
    pub(crate) pointer_top: u32,
    pub(crate) pointer_bottom: u32,
    /// The tag's fonts and layout.
    pub(crate) tag: TagStyle,
    /// The pointer's hot spot per pointer image size: `(size, x, y)` in that image's pixels,
    /// smallest size first. Other sizes scale from the nearest.
    pub(crate) pointer_hotspot: Vec<(i32, f32, f32)>,
    /// The mark's size on screen at 100% scale.
    pub(crate) mark_px: i32,
    /// The ripple's size on screen at 100% scale.
    pub(crate) ripple_px: i32,
    /// One full turn of the mark.
    pub(crate) turn_ms: u32,
    /// One ripple.
    pub(crate) ripple_ms: u32,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            mark: 0xECE6DA,
            edge: 0x100E0C,
            tag_background: 0x0B0A09,
            tag_text: 0xECE6DA,
            tag_hint_text: 0xC9C3B8,
            tag_edge: 0xC4AA70,
            tag_dot: 0xDECA96,
            pointer_top: 0xDECA96,
            pointer_bottom: 0xA0844E,
            tag: TagStyle::default(),
            pointer_hotspot: vec![(32, 1.0, 1.0)],
            mark_px: 64,
            ripple_px: 128,
            turn_ms: 8000,
            ripple_ms: 400,
        }
    }
}

/// The tag's layout: a plate with 2 lines of text, a key strip on the left and a blinking dot at
/// the top right. Lengths are px at 100% scale; the sign multiplies them by the monitor's scale.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TagStyle {
    /// Line 1, "HEKATON IS DRIVING": face, weight (100 to 900), size (em), letter spacing.
    pub(crate) head_font: String,
    pub(crate) head_weight: i32,
    pub(crate) head_px: f32,
    pub(crate) head_spacing: f32,
    /// Line 2, the stop hint ("ESC ESC ESC = STOP").
    pub(crate) hint_font: String,
    pub(crate) hint_weight: i32,
    pub(crate) hint_px: f32,
    pub(crate) hint_spacing: f32,
    /// Plate size. The width grows if the text needs more room (`text_x` + text + `text_right`).
    pub(crate) width: f32,
    pub(crate) height: f32,
    /// Plate opacity, 0 to 255.
    pub(crate) alpha: u8,
    /// Corner radius; negative = fully round ends.
    pub(crate) radius: f32,
    /// The edge round the plate in `tag_edge`; 0 = none.
    pub(crate) border_px: f32,
    /// An optional thin line in `tag_edge`, `hairline_inset` in from the plate's edge; 0 = none.
    pub(crate) hairline_px: f32,
    pub(crate) hairline_inset: f32,
    /// Where both lines start, and each line's baseline, from the plate's top left.
    pub(crate) text_x: f32,
    pub(crate) head_baseline: f32,
    pub(crate) hint_baseline: f32,
    /// Room kept right of the longer line (the dot lives there).
    pub(crate) text_right: f32,
    /// The dot: diameter (0 = none), centre from the plate's right edge and top.
    pub(crate) dot_px: f32,
    pub(crate) dot_right: f32,
    pub(crate) dot_y: f32,
    /// The key strip's box (`tag/strip.png` scaled into it, else a drawn Greek key): x, y, w, h;
    /// w or h 0 = no strip.
    pub(crate) strip: (f32, f32, f32, f32),
    /// Distance from the monitor's bottom and right edges.
    pub(crate) margin: f32,
    /// Optional `tag/border.png` (9-slice): corner size in image px, image px per screen px at
    /// 100%, and whether the edges tile (true) or stretch.
    pub(crate) border_slice: f32,
    pub(crate) border_image_scale: f32,
    pub(crate) border_tile: bool,
}

impl Default for TagStyle {
    fn default() -> Self {
        Self {
            head_font: "Cinzel".into(),
            head_weight: 700,
            head_px: 18.0,
            head_spacing: 1.0,
            hint_font: "Cinzel".into(),
            hint_weight: 700,
            hint_px: 13.0,
            hint_spacing: 1.2,
            width: 300.0,
            height: 64.0,
            alpha: 245,
            radius: 4.0,
            border_px: 1.0,
            hairline_px: 0.0,
            hairline_inset: 5.0,
            text_x: 34.0,
            head_baseline: 29.0,
            hint_baseline: 50.0,
            text_right: 24.0,
            dot_px: 6.0,
            dot_right: 14.0,
            dot_y: 17.0,
            strip: (10.0, 10.0, 12.0, 44.0),
            margin: 16.0,
            border_slice: 16.0,
            border_image_scale: 2.0,
            border_tile: true,
        }
    }
}

/// `#RRGGBB` (or `RRGGBB`) as `0xRRGGBB`.
pub(crate) fn hex(text: &str) -> Option<u32> {
    let t = text.trim().trim_start_matches('#');
    if t.len() != 6 {
        return None;
    }
    u32::from_str_radix(t, 16).ok()
}

/// `[x, y]` as a pair inside `0..limit`.
fn pair(v: &Value, limit: f64) -> Option<(f32, f32)> {
    let Value::Array(a) = v else { return None };
    let [x, y] = a.as_slice() else { return None };
    let (x, y) = (x.as_f64()?, y.as_f64()?);
    ((0.0..limit).contains(&x) && (0.0..limit).contains(&y)).then_some((x as f32, y as f32))
}

impl Style {
    /// Parse `sign.json`. A missing or bad value keeps its default.
    pub(crate) fn parse(json: &str) -> Self {
        let mut s = Self::default();
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(json) else {
            return s;
        };
        let colour = |k: &str| m.get(k).and_then(Value::as_str).and_then(hex);
        let num = |k: &str, lo: f64, hi: f64| {
            m.get(k)
                .and_then(Value::as_f64)
                .filter(|v| (lo..=hi).contains(v))
        };
        for (k, slot) in [
            ("mark", &mut s.mark),
            ("edge", &mut s.edge),
            ("tag_background", &mut s.tag_background),
            ("tag_text", &mut s.tag_text),
            ("tag_hint_text", &mut s.tag_hint_text),
            ("tag_edge", &mut s.tag_edge),
            ("tag_dot", &mut s.tag_dot),
            ("pointer_top", &mut s.pointer_top),
            ("pointer_bottom", &mut s.pointer_bottom),
        ] {
            if let Some(v) = colour(k) {
                *slot = v;
            }
        }
        let face = |k: &str| {
            m.get(k)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|v| !v.is_empty() && v.len() < 32)
                .map(str::to_string)
        };
        let t = &mut s.tag;
        // `tag_font` sets both faces; `tag_head_font` / `tag_hint_font` then override one.
        if let Some(v) = face("tag_font") {
            t.head_font = v.clone();
            t.hint_font = v;
        }
        if let Some(v) = face("tag_head_font") {
            t.head_font = v;
        }
        if let Some(v) = face("tag_hint_font") {
            t.hint_font = v;
        }
        let set = |slot: &mut f32, k: &str, lo: f64, hi: f64| {
            if let Some(v) = num(k, lo, hi) {
                *slot = v as f32;
            }
        };
        if let Some(v) = num("tag_head_weight", 100.0, 900.0) {
            t.head_weight = v as i32;
        }
        if let Some(v) = num("tag_hint_weight", 100.0, 900.0) {
            t.hint_weight = v as i32;
        }
        if let Some(v) = num("tag_alpha", 0.0, 255.0) {
            t.alpha = v as u8;
        }
        // `tag_letter_spacing` sets both lines; the per-line keys then override.
        set(&mut t.head_spacing, "tag_letter_spacing", 0.0, 20.0);
        set(&mut t.hint_spacing, "tag_letter_spacing", 0.0, 20.0);
        set(&mut t.head_spacing, "tag_head_spacing", 0.0, 20.0);
        set(&mut t.hint_spacing, "tag_hint_spacing", 0.0, 20.0);
        set(&mut t.head_px, "tag_head_px", 6.0, 96.0);
        set(&mut t.hint_px, "tag_hint_px", 6.0, 96.0);
        set(&mut t.width, "tag_width", 0.0, 2000.0);
        set(&mut t.height, "tag_height", 8.0, 400.0);
        set(&mut t.radius, "tag_radius", -1.0, 100.0);
        set(&mut t.border_px, "tag_border_px", 0.0, 20.0);
        set(&mut t.hairline_px, "tag_hairline_px", 0.0, 10.0);
        set(&mut t.hairline_inset, "tag_hairline_inset", 0.0, 50.0);
        set(&mut t.text_x, "tag_text_x", 0.0, 400.0);
        set(&mut t.head_baseline, "tag_head_baseline", 0.0, 400.0);
        set(&mut t.hint_baseline, "tag_hint_baseline", 0.0, 400.0);
        set(&mut t.text_right, "tag_text_right", 0.0, 400.0);
        set(&mut t.dot_px, "tag_dot_px", 0.0, 60.0);
        set(&mut t.dot_right, "tag_dot_right", 0.0, 400.0);
        set(&mut t.dot_y, "tag_dot_y", 0.0, 400.0);
        set(&mut t.strip.0, "tag_strip_x", 0.0, 400.0);
        set(&mut t.strip.1, "tag_strip_y", 0.0, 400.0);
        set(&mut t.strip.2, "tag_strip_w", 0.0, 400.0);
        set(&mut t.strip.3, "tag_strip_h", 0.0, 400.0);
        set(&mut t.margin, "tag_margin", 0.0, 400.0);
        set(&mut t.border_slice, "tag_border_slice", 1.0, 256.0);
        set(
            &mut t.border_image_scale,
            "tag_border_image_scale",
            0.25,
            8.0,
        );
        if let Some(v) = m.get("tag_border_tile").and_then(Value::as_bool) {
            t.border_tile = v;
        }
        // `[x, y]` (for 32 px, scaled for the others) or `{"32": [x, y], "48": [x, y], ...}`.
        match m.get("pointer_hotspot") {
            Some(Value::Object(per)) => {
                let mut v: Vec<(i32, f32, f32)> = per
                    .iter()
                    .filter_map(|(k, xy)| {
                        let size: i32 = k.trim().parse().ok().filter(|n| (16..=256).contains(n))?;
                        let (x, y) = pair(xy, f64::from(size))?;
                        Some((size, x, y))
                    })
                    .collect();
                v.sort_by_key(|h| h.0);
                if !v.is_empty() {
                    s.pointer_hotspot = v;
                }
            }
            Some(xy) => {
                if let Some((x, y)) = pair(xy, 32.0) {
                    s.pointer_hotspot = vec![(32, x, y)];
                }
            }
            None => {}
        }
        if let Some(v) = num("mark_px", 16.0, 256.0) {
            s.mark_px = v as i32;
        }
        if let Some(v) = num("ripple_px", 16.0, 512.0) {
            s.ripple_px = v as i32;
        }
        if let Some(v) = num("turn_seconds", 1.0, 120.0) {
            s.turn_ms = (v * 1000.0) as u32;
        }
        if let Some(v) = num("ripple_ms", 100.0, 3000.0) {
            s.ripple_ms = v as u32;
        }
        s
    }

    /// The settings built into this binary.
    pub(crate) fn embedded() -> Self {
        Self::parse(SETTINGS)
    }

    /// The hot spot for a pointer image of `size` px: that size's entry, else the nearest one
    /// scaled.
    pub(crate) fn hotspot_for(&self, size: i32) -> (u32, u32) {
        let near = self
            .pointer_hotspot
            .iter()
            .min_by_key(|h| (h.0 - size).abs())
            .copied()
            .unwrap_or((32, 1.0, 1.0));
        let k = size as f32 / near.0 as f32;
        let at = |v: f32| ((v * k).round().max(0.0) as u32).min(size.max(1) as u32 - 1);
        (at(near.1), at(near.2))
    }
}

/// A set of square frames of one size, premultiplied BGRA.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Frames {
    pub(crate) size: i32,
    pub(crate) frames: Vec<Vec<u32>>,
}

impl Frames {
    /// Every frame shrunk (or grown) to `px` square.
    pub(crate) fn at_size(&self, px: i32) -> Vec<Vec<u32>> {
        self.frames
            .iter()
            .map(|f| draw::resample(f, self.size, self.size, px, px))
            .collect()
    }
}

/// One PNG as premultiplied BGRA, any colour type expanded to RGBA. `None` when it does not decode.
pub(crate) fn decode(bytes: &[u8]) -> Option<(i32, i32, Vec<u32>)> {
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
            out.push(draw::px(rgb, a));
        }
    }
    Some((w as i32, h as i32, out))
}

/// Decode a frame set: every PNG square, all the same size, at least `min` of them. `None`
/// otherwise (and a line on stderr saying why, once per start).
pub(crate) fn load(set: &str, pngs: &[&[u8]], min: usize, max: usize) -> Option<Frames> {
    if pngs.is_empty() {
        return None;
    }
    let why = (|| {
        if !(min..=max).contains(&pngs.len()) {
            return Err(format!("{} frames, want {min} to {max}", pngs.len()));
        }
        let mut size = None;
        let mut frames = Vec::with_capacity(pngs.len());
        for (i, bytes) in pngs.iter().enumerate() {
            let (w, h, px) = decode(bytes).ok_or(format!("frame {i} does not decode"))?;
            if w != h {
                return Err(format!("frame {i} is {w}x{h}, not square"));
            }
            if *size.get_or_insert(w) != w {
                return Err(format!(
                    "frame {i} is {w} px, frame 0 is {} px",
                    size.unwrap_or(0)
                ));
            }
            frames.push(px);
        }
        Ok(Frames {
            size: size.unwrap_or(0),
            frames,
        })
    })();
    match why {
        Ok(f) => Some(f),
        Err(e) => {
            eprintln!("hekaton: sign art: {set}: {e}; using the placeholder ring");
            None
        }
    }
}

/// The embedded mark frames (24 to 48 for one turn), if usable.
pub(crate) fn mark() -> Option<Frames> {
    load("mark", MARK, 1, 96)
}

/// The embedded ripple frames, if usable.
pub(crate) fn ripple() -> Option<Frames> {
    load("ripple", RIPPLE, 1, 64)
}

/// The embedded pointer images (`pointer_32.png`, `pointer_48.png`, `pointer_64.png`), each a
/// square of its own size, smallest first. Bad ones are skipped with a line on stderr.
pub(crate) fn pointers() -> Vec<(i32, Vec<u32>)> {
    let mut out: Vec<(i32, Vec<u32>)> = POINTER
        .iter()
        .enumerate()
        .filter_map(|(i, bytes)| match decode(bytes) {
            Some((w, h, px)) if w == h && (16..=256).contains(&w) => Some((w, px)),
            _ => {
                eprintln!(
                    "hekaton: sign art: pointer {i} is not a square PNG of 16 to 256 px; skipped"
                );
                None
            }
        })
        .collect();
    out.sort_by_key(|p| p.0);
    out
}

/// The pointer image for a `want` px pointer: the exact size, else the smallest larger one shrunk,
/// else the largest one grown. `None` when there is no pointer art (the drawn arrow is used).
pub(crate) fn pointer_at(set: &[(i32, Vec<u32>)], want: i32) -> Option<Vec<u32>> {
    let (size, px) = set.iter().find(|p| p.0 >= want).or_else(|| set.last())?;
    Some(draw::resample(px, *size, *size, want, want))
}

/// The tag's optional 9-slice border image, if usable.
pub(crate) fn border() -> Option<(i32, i32, Vec<u32>)> {
    let bytes = BORDER.first()?;
    let got = decode(bytes);
    if got.is_none() {
        eprintln!("hekaton: sign art: tag/border.png does not decode; no border image");
    }
    got
}

/// The tag's key strip image (`tag/strip.png`), if usable; else the strip is drawn.
pub(crate) fn strip() -> Option<(i32, i32, Vec<u32>)> {
    let bytes = STRIP.first()?;
    let got = decode(bytes);
    if got.is_none() {
        eprintln!("hekaton: sign art: tag/strip.png does not decode; the strip is drawn");
    }
    got
}

/// Which frame of `count` to show `elapsed_ms` into a loop of `period_ms`.
pub(crate) fn frame_at(elapsed_ms: u128, period_ms: u32, count: usize) -> usize {
    if count <= 1 || period_ms == 0 {
        return 0;
    }
    let pos = (elapsed_ms % u128::from(period_ms)) as f64 / f64::from(period_ms);
    ((pos * count as f64) as usize).min(count - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_of(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, w, h);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut wr = enc.write_header().unwrap();
            let data: Vec<u8> = (0..w * h).flat_map(|_| rgba).collect();
            wr.write_image_data(&data).unwrap();
        }
        out
    }

    #[test]
    fn the_shipped_settings_parse_and_name_four_colours() {
        let s = Style::embedded();
        assert_eq!(s, Style::parse(SETTINGS));
        let m: Value = serde_json::from_str(SETTINGS).expect("sign.json is JSON");
        for k in ["mark", "edge", "tag_background", "tag_text"] {
            assert!(
                m.get(k).and_then(Value::as_str).and_then(hex).is_some(),
                "{k} is a #RRGGBB colour"
            );
        }
        assert!(s.mark_px >= 16 && s.turn_ms >= 1000);
    }

    #[test]
    fn bad_settings_keep_the_defaults() {
        assert_eq!(Style::parse("not json"), Style::default());
        let s = Style::parse(
            r##"{"mark": "#12345", "edge": "#ABCDEF", "mark_px": 9999, "turn_seconds": 12}"##,
        );
        assert_eq!(s.mark, Style::default().mark, "5 digits is not a colour");
        assert_eq!(s.edge, 0xABCDEF);
        assert_eq!(s.mark_px, 64, "out of range");
        assert_eq!(s.turn_ms, 12_000);
        assert_eq!(hex("#c6ff3a"), Some(0xC6FF3A));
        assert_eq!(hex("zzzzzz"), None);
    }

    #[test]
    fn a_png_decodes_to_premultiplied_pixels() {
        let (w, h, px) = decode(&png_of(4, 4, [255, 0, 0, 128])).unwrap();
        assert_eq!((w, h), (4, 4));
        assert_eq!(px[0], draw::px(0xFF0000, 128));
        assert_eq!(decode(b"not a png"), None);
    }

    #[test]
    fn a_frame_set_must_be_square_and_one_size() {
        let a = png_of(128, 128, [255, 255, 255, 255]);
        let b = png_of(128, 128, [0, 0, 0, 0]);
        let wide = png_of(128, 64, [0, 0, 0, 255]);
        let small = png_of(64, 64, [0, 0, 0, 255]);
        let ok = load("t", &[&a, &b], 1, 96).expect("two frames");
        assert_eq!((ok.size, ok.frames.len()), (128, 2));
        let shown = ok.at_size(64);
        assert_eq!(shown[0].len(), 64 * 64);
        assert!(shown[0].iter().all(|&p| p == 0xFFFF_FFFF));
        assert_eq!(load("t", &[&a, &wide], 1, 96), None);
        assert_eq!(load("t", &[&a, &small], 1, 96), None);
        assert_eq!(load("t", &[&a], 2, 96), None, "too few");
        assert_eq!(load("t", &[], 1, 96), None);
    }

    #[test]
    fn frames_step_evenly_through_one_turn() {
        assert_eq!(frame_at(0, 8000, 32), 0);
        assert_eq!(frame_at(250, 8000, 32), 1);
        assert_eq!(frame_at(7999, 8000, 32), 31);
        assert_eq!(frame_at(8000, 8000, 32), 0, "loops");
        assert_eq!(frame_at(12345, 8000, 1), 0);
    }

    #[test]
    fn the_tag_layout_comes_from_the_settings() {
        let s = Style::parse(
            r##"{"tag_font": "Marcellus", "tag_hint_font": "IBM Plex Sans Condensed", "tag_head_px": 18,
                 "tag_radius": 0, "tag_border_tile": false, "tag_dot_px": 0, "tag_head_weight": 1200,
                 "pointer_hotspot": [3, 2]}"##,
        );
        assert_eq!(s.tag.head_font, "Marcellus");
        assert_eq!(s.tag.hint_font, "IBM Plex Sans Condensed");
        assert_eq!(s.tag.head_px, 18.0);
        assert_eq!(s.tag.radius, 0.0);
        assert!(!s.tag.border_tile);
        assert_eq!(s.tag.dot_px, 0.0);
        assert_eq!(s.tag.head_weight, 700, "out of range keeps the default");
        assert_eq!(s.pointer_hotspot, vec![(32, 3.0, 2.0)]);
        let per = Style::parse(
            r##"{"pointer_hotspot": {"32": [3, 3], "48": [4, 4], "64": [4, 4], "9": [1, 1]}}"##,
        );
        assert_eq!(
            per.pointer_hotspot,
            vec![(32, 3.0, 3.0), (48, 4.0, 4.0), (64, 4.0, 4.0)]
        );
        assert_eq!(per.hotspot_for(48), (4, 4));
        assert_eq!(per.hotspot_for(96), (6, 6), "nearest (64) scaled");
    }

    #[test]
    fn the_pointer_picks_the_right_size() {
        let set = vec![
            (32, vec![0xFF00_0000; 32 * 32]),
            (64, vec![0xFFFF_FFFF; 64 * 64]),
        ];
        assert_eq!(pointer_at(&set, 32).unwrap()[0], 0xFF00_0000, "exact");
        assert_eq!(pointer_at(&set, 48).unwrap().len(), 48 * 48);
        assert_eq!(
            pointer_at(&set, 48).unwrap()[0],
            0xFFFF_FFFF,
            "larger one shrunk"
        );
        assert_eq!(
            pointer_at(&set, 96).unwrap().len(),
            96 * 96,
            "largest grown"
        );
        assert_eq!(pointer_at(&[], 32), None);
    }

    /// Whatever art is in the folder now must load, or there must be none (placeholder).
    #[test]
    fn the_embedded_art_is_usable_or_absent() {
        assert_eq!(mark().is_some(), !MARK.is_empty(), "mark art is broken");
        assert_eq!(
            ripple().is_some(),
            !RIPPLE.is_empty(),
            "ripple art is broken"
        );
        assert_eq!(pointers().len(), POINTER.len(), "pointer art is broken");
        assert_eq!(
            border().is_some(),
            !BORDER.is_empty(),
            "border art is broken"
        );
        assert_eq!(strip().is_some(), !STRIP.is_empty(), "strip art is broken");
    }
}
