//! The sign's windows: the glow round the screen edges ([`super::glow`]), or the 0.5.1 mark on the
//! AI's pointer and the corner tag, and the click ripple. Every piece is a small layered, click-through, never-activated, topmost
//! window marked `WDA_EXCLUDEFROMCAPTURE` before it is ever shown, so neither Desktop Duplication
//! nor a GDI `BitBlt` (Hekaton's two capture paths) ever contains it. If Windows refuses the mark
//! (older than Windows 10 2004) the piece is destroyed unshown and the sign stays off.
//!
//! All of this runs on the sign thread; nothing here is on the AI's path.

use std::time::Instant;

use hekaton_core::backend::{SignLook, StopKey};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush,
    GetMonitorInfoW, GetTextExtentPoint32W, HBITMAP, HDC, HFONT, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromPoint, MonitorFromWindow, SelectObject, SetBkMode, SetTextAlign,
    SetTextCharacterExtra, SetTextColor, TA_BASELINE, TA_LEFT, TRANSPARENT, TextOutW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetCursorPos, GetForegroundWindow,
    GetWindowDisplayAffinity, HWND_TOPMOST, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetWindowDisplayAffinity, SetWindowPos, ShowWindow,
    ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::assets::{self, Style};
use super::draw::{self, TagGeometry};
use super::font;
use super::glow::Glow;

/// Tag blink: the dot is on for this long, then off for this long.
const BLINK_MS: u128 = 500;

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: default handling for our own window.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn class() -> PCWSTR {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let name = w!("HekatonDrivingSign");
    ONCE.call_once(|| {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            lpszClassName: name,
            ..Default::default()
        };
        // SAFETY: registers a class whose procedure and name live for the whole process.
        unsafe { RegisterClassW(&wc) };
    });
    name
}

/// One piece of the sign: a window and the pixels it shows.
pub(crate) struct Piece {
    hwnd: HWND,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    w: i32,
    h: i32,
    x: i32,
    y: i32,
    shown: bool,
}

impl Piece {
    /// A hidden piece `w` x `h`, already excluded from capture when `exclude` (always, except under
    /// the owner's `driving_sign_capture = visible`). `None` when anything fails, above all when
    /// Windows will not exclude it.
    pub(crate) fn new(w: i32, h: i32, exclude: bool) -> Option<Self> {
        let (w, h) = (w.max(1), h.max(1));
        // SAFETY: creates a hidden popup of our registered class; no parent, no menu.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE,
                class(),
                w!("Hekaton is driving"),
                WS_POPUP,
                0,
                0,
                w,
                h,
                None,
                None,
                None,
                None,
            )
        }
        .ok()?;
        if exclude && !exclude_from_capture(hwnd) {
            // SAFETY: our own window, never shown.
            let _ = unsafe { DestroyWindow(hwnd) };
            return None;
        }
        let mut piece = Self {
            hwnd,
            dc: HDC::default(),
            bmp: HBITMAP::default(),
            old: HGDIOBJ::default(),
            bits: std::ptr::null_mut(),
            w: 0,
            h: 0,
            x: 0,
            y: 0,
            shown: false,
        };
        // SAFETY: a memory DC compatible with the screen.
        piece.dc = unsafe { CreateCompatibleDC(None) };
        if piece.dc.is_invalid() || !piece.alloc(w, h) {
            return None;
        }
        Some(piece)
    }

    fn alloc(&mut self, w: i32, h: i32) -> bool {
        self.free_bitmap();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: a top-down 32-bit DIB; `bits` receives its pixel pointer.
        let Ok(bmp) =
            (unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) })
        else {
            return false;
        };
        if bits.is_null() {
            // SAFETY: the bitmap we just made.
            let _ = unsafe { DeleteObject(bmp.into()) };
            return false;
        }
        self.bmp = bmp;
        // SAFETY: selects our bitmap into our DC; the old object is kept to restore.
        self.old = unsafe { SelectObject(self.dc, bmp.into()) };
        self.bits = bits.cast();
        self.w = w;
        self.h = h;
        true
    }

    fn free_bitmap(&mut self) {
        if !self.bmp.is_invalid() {
            // SAFETY: restores the DC's original bitmap and frees ours.
            unsafe {
                SelectObject(self.dc, self.old);
                let _ = DeleteObject(self.bmp.into());
            }
            self.bmp = HBITMAP::default();
            self.bits = std::ptr::null_mut();
        }
    }

    /// Put `pixels` (exactly `w` x `h`) in, resizing first when needed.
    pub(crate) fn paint(&mut self, w: i32, h: i32, pixels: &[u32]) -> bool {
        if (w != self.w || h != self.h) && !self.alloc(w.max(1), h.max(1)) {
            return false;
        }
        let n = (self.w * self.h) as usize;
        if pixels.len() != n {
            return false;
        }
        // SAFETY: the DIB holds w*h u32 at `bits`; GDI has finished with it (flushed below too).
        unsafe {
            let _ = GdiFlush();
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.bits, n);
        }
        true
    }

    /// The live pixels (for drawing text with GDI, then sealing).
    fn pixels_mut(&mut self) -> &mut [u32] {
        // SAFETY: the DIB holds w*h u32 at `bits` for as long as the bitmap lives (borrowed from self).
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) }
    }

    /// Show the current pixels at `(x, y)` at `alpha`.
    pub(crate) fn commit(&mut self, x: i32, y: i32, alpha: u8) {
        self.x = x;
        self.y = y;
        let pos = POINT { x, y };
        let size = SIZE {
            cx: self.w,
            cy: self.h,
        };
        let src = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: our own layered window and DC; every pointer is to a live local.
        unsafe {
            let _ = GdiFlush();
            let _ = UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&size),
                Some(self.dc),
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
        if !self.shown {
            self.shown = true;
            // SAFETY: shows our own window without activating it, on top.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    /// Move without repainting.
    pub(crate) fn move_to(&mut self, x: i32, y: i32) {
        if (x, y) == (self.x, self.y) && self.shown {
            return;
        }
        self.x = x;
        self.y = y;
        // SAFETY: moves our own window; no new content, no z-order or focus change.
        // (UpdateLayeredWindow with a position only and no blend is ignored by Windows.)
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }

    pub(crate) fn hide(&mut self) {
        if self.shown {
            self.shown = false;
            // SAFETY: hides our own window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Raise above other topmost windows that came up since.
    fn raise(&self) {
        if self.shown {
            // SAFETY: z-order change of our own window only.
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }
}

#[cfg(test)]
impl Piece {
    /// The display affinity Windows holds for this piece's window.
    pub(crate) fn affinity(&self) -> u32 {
        let mut got = 0u32;
        // SAFETY: reads the affinity of our own window into a local.
        let _ = unsafe { GetWindowDisplayAffinity(self.hwnd, &mut got) };
        got
    }

    /// Is the window visible? It must not be until `commit`.
    pub(crate) fn visible(&self) -> bool {
        // SAFETY: a read-only query on our own window.
        unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd) }.as_bool()
    }
}

impl Drop for Piece {
    fn drop(&mut self) {
        self.free_bitmap();
        // SAFETY: our own DC and window.
        unsafe {
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
            }
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Mark a window "exclude from capture" and read it back. True only when Windows confirms.
pub(crate) fn exclude_from_capture(hwnd: HWND) -> bool {
    // SAFETY: a display-affinity change on our own window.
    if unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) }.is_err() {
        return false;
    }
    let mut got = 0u32;
    // SAFETY: reads the affinity of our own window into a local.
    unsafe { GetWindowDisplayAffinity(hwnd, &mut got) }.is_ok() && got == WDA_EXCLUDEFROMCAPTURE.0
}

/// Test only: draw the sign as if this rectangle were the monitor and the pointer were here, so a
/// screenshot test can place it inside its own windows without moving the person's mouse.
#[cfg(test)]
pub(crate) static TEST_AREA: std::sync::Mutex<Option<(RECT, POINT)>> = std::sync::Mutex::new(None);

/// The pointer position the mark follows.
fn pointer_pos() -> POINT {
    #[cfg(test)]
    if let Some((_, p)) = *TEST_AREA.lock().unwrap_or_else(|e| e.into_inner()) {
        return p;
    }
    let mut pt = POINT::default();
    // SAFETY: reads the cursor position into a local.
    let _ = unsafe { GetCursorPos(&mut pt) };
    pt
}

/// The monitor rectangle and scale (1.0 = 96 dpi) Hekaton is acting on.
fn monitor(mouse_recent: bool) -> (RECT, f32) {
    let pt = pointer_pos();
    // SAFETY: monitor lookups take plain values.
    let mon = unsafe {
        if mouse_recent {
            MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST)
        }
    };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a live MONITORINFO with cbSize set.
    let _ = unsafe { GetMonitorInfoW(mon, &mut info) };
    let (mut dx, mut dy) = (96u32, 96u32);
    // SAFETY: reads the monitor's DPI into locals.
    let _ = unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    let scale = (dx.max(48) as f32 / 96.0).clamp(0.5, 4.0);
    #[cfg(test)]
    if let Some((area, _)) = *TEST_AREA.lock().unwrap_or_else(|e| e.into_inner()) {
        return (area, scale);
    }
    (info.rcMonitor, scale)
}

/// The mark on the pointer, the ripple and the tag, drawn from the embedded art.
/// How long a sign that failed to build waits before it tries again.
const RETRY: std::time::Duration = std::time::Duration::from_secs(10);

pub(crate) struct View {
    style: Style,
    /// The edge glow, for `driving_sign = glow`; `None` for the 0.5.1 look.
    glow: Option<Glow>,
    head: String,
    hint: String,
    /// False while Windows refuses to keep a piece out of captures, or the sign is off.
    pub(crate) ok: bool,
    /// When a sign that failed to build may try again. A display change or sleep can fail it once;
    /// that must not leave Jon without a sign until the daemon restarts (hk-review 15).
    retry: Option<Instant>,
    mon: RECT,
    scale: f32,
    /// The mark's frames at the current size (one frame for the placeholder ring).
    mark_frames: Vec<Vec<u32>>,
    mark_size: i32,
    mark_shown: Option<usize>,
    ripple_frames: Vec<Vec<u32>>,
    ripple_size: i32,
    mark: Option<Piece>,
    ripple: Option<(Piece, Instant, i32, i32)>,
    /// The ripple's window between clicks.
    spare: Option<Piece>,
    tag: Option<Piece>,
    tag_pos: (i32, i32),
    tag_geom: Option<TagGeometry>,
    /// The optional 9-slice border image (`tag/border.png`), premultiplied.
    border: Option<(i32, i32, Vec<u32>)>,
    /// The optional key strip image (`tag/strip.png`), premultiplied.
    strip: Option<(i32, i32, Vec<u32>)>,
    tag_dot: bool,
    /// Keep every piece out of captures (false only under `driving_sign_capture = visible`).
    exclude: bool,
    t0: Instant,
    /// The display font (the tag's head) and the label font (the stop hint).
    fonts: Option<(HFONT, HFONT)>,
    up: bool,
}

impl View {
    pub(crate) fn new(look: SignLook, stop: StopKey, exclude: bool) -> Self {
        Self {
            style: Style::embedded(),
            glow: (look == SignLook::Glow).then(|| Glow::new(exclude)),
            head: "HEKATON IS DRIVING".to_string(),
            hint: stop.hint().to_uppercase(),
            ok: look != SignLook::Off,
            retry: None,
            mon: RECT::default(),
            scale: 1.0,
            mark_frames: Vec::new(),
            mark_size: 0,
            mark_shown: None,
            ripple_frames: Vec::new(),
            ripple_size: 0,
            mark: None,
            ripple: None,
            spare: None,
            tag: None,
            tag_pos: (0, 0),
            tag_geom: None,
            border: assets::border(),
            strip: assets::strip(),
            tag_dot: true,
            exclude,
            t0: Instant::now(),
            fonts: None,
            up: false,
        }
    }

    /// Building the sign failed: none for now, another try in [`RETRY`].
    fn failed(&mut self) {
        self.ok = false;
        self.retry = Some(Instant::now() + RETRY);
    }

    fn s(&self, v: f32) -> i32 {
        (v * self.scale).round() as i32
    }

    /// Show the sign on the monitor Hekaton acts on.
    pub(crate) fn show(&mut self, mouse_recent: bool) {
        if !self.ok {
            match self.retry {
                Some(at) if Instant::now() >= at => (self.ok, self.retry) = (true, None),
                _ => return,
            }
        }
        if self.glow.is_some() {
            self.show_glow(mouse_recent);
            return;
        }
        let (mon, scale) = monitor(mouse_recent);
        if !self.up || mon != self.mon || (scale - self.scale).abs() > f32::EPSILON {
            self.mon = mon;
            self.scale = scale;
            if !self.build() {
                self.failed();
                self.teardown();
                return;
            }
        } else if let Some(t) = self.tag.as_ref() {
            t.raise();
        }
        self.up = true;
        self.t0 = Instant::now();
        self.mark_shown = None;
        self.tick(mouse_recent);
    }

    /// The glow look: fade the glow in on every monitor; the ripple is sized for the monitor acted on.
    fn show_glow(&mut self, mouse_recent: bool) {
        let (_, scale) = monitor(mouse_recent);
        let size = self.s(self.style.ripple_px as f32).max(8);
        if (scale - self.scale).abs() > f32::EPSILON || size != self.ripple_size || !self.up {
            self.scale = scale;
            self.ripple_size = self.s(self.style.ripple_px as f32).max(8);
            self.ripple_frames = assets::ripple()
                .map(|f| f.at_size(self.ripple_size))
                .unwrap_or_default();
        }
        let ok = self.glow.as_mut().is_some_and(Glow::show);
        if !ok {
            self.failed();
            if let Some(g) = self.glow.as_mut() {
                g.drop_now();
            }
            self.up = false;
            return;
        }
        self.up = true;
        self.tick(mouse_recent);
    }

    /// Is anything still moving after the sign went down (a fade, a ripple)? The sign thread keeps
    /// its timer while this is true.
    pub(crate) fn busy(&self) -> bool {
        self.glow.as_ref().is_some_and(Glow::busy) || self.ripple.is_some()
    }

    /// Go down. The glow fades out; the 0.5.1 look goes at once.
    pub(crate) fn hide(&mut self) {
        if let Some(g) = self.glow.as_mut() {
            g.hide();
            self.up = false;
            return;
        }
        if let Some(t) = self.tag.as_mut() {
            t.hide();
        }
        if let Some(m) = self.mark.as_mut() {
            m.hide();
        }
        if let Some((mut p, ..)) = self.ripple.take() {
            p.hide();
            self.spare = Some(p);
        }
        self.up = false;
    }

    fn teardown(&mut self) {
        self.tag = None;
        self.mark = None;
        self.ripple = None;
        self.spare = None;
        if let Some((a, b)) = self.fonts.take() {
            // SAFETY: our own fonts.
            unsafe {
                let _ = DeleteObject(a.into());
                let _ = DeleteObject(b.into());
            }
        }
        self.up = false;
    }

    /// Size the art for this monitor and make the pieces. False when one could not be made.
    fn build(&mut self) -> bool {
        self.teardown();
        let st = self.style.clone();
        self.mark_size = self.s(st.mark_px as f32).max(8);
        self.mark_frames = match assets::mark() {
            Some(f) => f.at_size(self.mark_size),
            None => {
                let size = self.mark_size;
                vec![draw::ring(
                    size,
                    size as f32 / 2.0 - 2.0 * self.scale,
                    5.0 * self.scale,
                    1.5 * self.scale,
                    st.mark,
                    st.edge,
                    1.0,
                )]
            }
        };
        self.ripple_size = self.s(st.ripple_px as f32).max(8);
        self.ripple_frames = assets::ripple()
            .map(|f| f.at_size(self.ripple_size))
            .unwrap_or_default();
        let Some(m) = Piece::new(self.mark_size, self.mark_size, self.exclude) else {
            return false;
        };
        self.mark = Some(m);
        self.mark_shown = None;
        self.make_tag()
    }

    fn make_tag(&mut self) -> bool {
        let t = self.style.tag.clone();
        if self.fonts.is_none() {
            let (Some(head), Some(hint)) = (
                font::pick(&t.head_font, t.head_weight, self.s(t.head_px)),
                font::pick(&t.hint_font, t.hint_weight, self.s(t.hint_px)),
            ) else {
                return false;
            };
            self.fonts = Some((head, hint));
        }
        let Some((head_font, hint_font)) = self.fonts else {
            return false;
        };
        let Some(mut tag) = Piece::new(64, 64, self.exclude) else {
            return false;
        };
        let head = text_size(tag.dc, head_font, self.s(t.head_spacing), &self.head);
        let hint = text_size(tag.dc, hint_font, self.s(t.hint_spacing), &self.hint);
        let g = TagGeometry::new(&t, self.scale, head.0, hint.0);
        if !tag.paint(g.w, g.h, &draw::clear(g.w, g.h)) {
            return false;
        }
        let RECT { right, bottom, .. } = self.mon;
        let margin = self.s(t.margin);
        self.tag_pos = (right - g.w - margin, bottom - g.h - margin);
        self.tag_geom = Some(g);
        self.tag = Some(tag);
        self.paint_tag(true);
        true
    }

    fn paint_tag(&mut self, dot: bool) {
        let st = &self.style;
        let colours = draw::TagColours {
            plate: st.tag_background,
            edge: st.tag_edge,
            dot: st.tag_dot,
        };
        let (text, dim) = (st.tag_text, st.tag_hint_text);
        let (head_sp, hint_sp) = (self.s(st.tag.head_spacing), self.s(st.tag.hint_spacing));
        let (slice, image_scale, tile) = (
            st.tag.border_slice,
            st.tag.border_image_scale,
            st.tag.border_tile,
        );
        let scale = self.scale;
        let fonts = self.fonts;
        let head: Vec<u16> = self.head.encode_utf16().collect();
        let hint: Vec<u16> = self.hint.encode_utf16().collect();
        let (x, y) = self.tag_pos;
        let (Some(g), Some(tag)) = (self.tag_geom, self.tag.as_mut()) else {
            return;
        };
        let mut body = draw::tag_plate(&g, &colours, dot, self.strip.as_ref());
        if let Some((bw, bh, img)) = self.border.as_ref() {
            let out = (slice / image_scale * scale).round() as i32;
            draw::nine_slice(&mut body, g.w, g.h, img, *bw, *bh, slice as i32, out, tile);
        }
        tag.paint(g.w, g.h, &body);
        let Some((head_font, hint_font)) = fonts else {
            return;
        };
        // SAFETY: our DC with our DIB selected, our fonts; the texts are live locals.
        unsafe {
            SetBkMode(tag.dc, TRANSPARENT);
            SetTextAlign(tag.dc, TA_LEFT | TA_BASELINE);
            SelectObject(tag.dc, head_font.into());
            SetTextCharacterExtra(tag.dc, head_sp);
            SetTextColor(tag.dc, COLORREF(draw::colorref(text)));
            let _ = TextOutW(tag.dc, g.text_x, g.head_baseline, &head);
            SelectObject(tag.dc, hint_font.into());
            SetTextCharacterExtra(tag.dc, hint_sp);
            SetTextColor(tag.dc, COLORREF(draw::colorref(dim)));
            let _ = TextOutW(tag.dc, g.text_x, g.hint_baseline, &hint);
            let _ = GdiFlush();
        }
        draw::seal_plate(tag.pixels_mut(), &g);
        tag.commit(x, y, 255);
        self.tag_dot = dot;
    }

    /// A click landed at `(x, y)`: send out a ripple there.
    pub(crate) fn ripple(&mut self, x: i32, y: i32) {
        if !self.up {
            return;
        }
        let size = self.ripple_size;
        let piece = match self
            .ripple
            .take()
            .map(|r| r.0)
            .or_else(|| self.spare.take())
        {
            Some(p) => Some(p),
            None => Piece::new(size, size, self.exclude),
        };
        if let Some(p) = piece {
            self.ripple = Some((p, Instant::now(), x, y));
        }
    }

    /// The tag follows the monitor Hekaton acts on during a call: when the AI's pointer has moved
    /// onto another monitor, the tag moves to that monitor's corner. Same scale: a move only, no
    /// redraw. Another scale: the pieces are rebuilt at the new size (fonts and art resized).
    fn follow(&mut self, mouse_recent: bool) {
        if !mouse_recent {
            return;
        }
        let (mon, scale) = monitor(true);
        if mon == self.mon {
            return;
        }
        self.mon = mon;
        if (scale - self.scale).abs() > f32::EPSILON {
            self.scale = scale;
            if !self.build() {
                self.failed();
                self.teardown();
                return;
            }
            self.up = true;
            self.mark_shown = None;
            return;
        }
        let (Some(g), Some(tag)) = (self.tag_geom, self.tag.as_mut()) else {
            return;
        };
        let margin = (self.style.tag.margin * self.scale).round() as i32;
        self.tag_pos = (mon.right - g.w - margin, mon.bottom - g.h - margin);
        tag.move_to(self.tag_pos.0, self.tag_pos.1);
    }

    /// One animation step. Only what changed is redrawn.
    pub(crate) fn tick(&mut self, mouse_recent: bool) {
        if let Some(g) = self.glow.as_mut() {
            g.tick();
            self.tick_ripple();
            return;
        }
        if !self.up {
            return;
        }
        self.follow(mouse_recent);
        if !self.up {
            return;
        }
        let ms = self.t0.elapsed().as_millis();
        let dot = (ms / BLINK_MS).is_multiple_of(2);
        if dot != self.tag_dot {
            self.paint_tag(dot);
        }
        // The mark sits on the pointer and turns through its frames.
        let pt = pointer_pos();
        let idx = assets::frame_at(ms, self.style.turn_ms, self.mark_frames.len());
        let size = self.mark_size;
        if let Some(m) = self.mark.as_mut() {
            let (x, y) = (pt.x - size / 2, pt.y - size / 2);
            if self.mark_shown != Some(idx) {
                m.paint(size, size, &self.mark_frames[idx]);
                m.commit(x, y, 255);
                self.mark_shown = Some(idx);
            } else {
                m.move_to(x, y);
            }
        }
        self.tick_ripple();
    }

    /// The ripple plays once.
    fn tick_ripple(&mut self) {
        let st = &self.style;
        let mut done = false;
        if let Some((p, start, x, y)) = self.ripple.as_mut() {
            let t = start.elapsed().as_millis() as f32 / st.ripple_ms.max(1) as f32;
            if t >= 1.0 {
                p.hide();
                done = true;
            } else {
                let size = p.w.max(self.ripple_size);
                let px = if self.ripple_frames.is_empty() {
                    // The spec's plain click ring: radius 10 to 60 px (of a 128 px canvas),
                    // ease-out cubic, 2 px to 1 px wide, gilt with an ink halo, fading as
                    // (1 - t)^1.4.
                    let k = size as f32 / 128.0;
                    let ease = 1.0 - (1.0 - t).powi(3);
                    let r = (10.0 + 50.0 * ease) * k;
                    let thick = (2.0 - t) * k;
                    draw::ring(
                        size,
                        r,
                        thick,
                        1.0 * k,
                        st.tag_edge,
                        st.edge,
                        (1.0 - t).powf(1.4),
                    )
                } else {
                    let n = self.ripple_frames.len();
                    self.ripple_frames[((t * n as f32) as usize).min(n - 1)].clone()
                };
                p.paint(size, size, &px);
                p.commit(*x - size / 2, *y - size / 2, 255);
            }
        }
        // Kept for the next click, but no longer playing.
        if done && let Some((p, ..)) = self.ripple.take() {
            self.spare = Some(p);
        }
    }
}

/// Width and height in px of `text` in `font` with `spacing` px between letters.
fn text_size(dc: HDC, font: HFONT, spacing: i32, text: &str) -> (i32, i32) {
    let t: Vec<u16> = text.encode_utf16().collect();
    let mut ext = SIZE::default();
    // SAFETY: a live DC of ours, our font, local buffers.
    unsafe {
        SelectObject(dc, font.into());
        SetTextCharacterExtra(dc, spacing);
        let _ = GetTextExtentPoint32W(dc, &t, &mut ext);
    }
    (ext.cx, ext.cy)
}

impl Drop for View {
    fn drop(&mut self) {
        self.teardown();
    }
}

#[cfg(test)]
mod follow_tests {
    use super::*;
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    use windows::core::BOOL;

    fn monitors() -> Vec<RECT> {
        unsafe extern "system" fn each(_: HMONITOR, _: HDC, r: *mut RECT, l: LPARAM) -> BOOL {
            // SAFETY: `l` is the Vec passed below; `r` is the monitor's rectangle.
            unsafe { (*(l.0 as *mut Vec<RECT>)).push(*r) };
            BOOL(1)
        }
        let mut out: Vec<RECT> = Vec::new();
        // SAFETY: the callback only pushes into `out`, which outlives the call.
        let _ =
            unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut out as isize)) };
        out
    }

    fn pin(r: RECT) {
        let p = POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        *TEST_AREA.lock().unwrap_or_else(|e| e.into_inner()) = Some((r, p));
    }

    fn inside(w: RECT, m: RECT) -> bool {
        w.left >= m.left && w.top >= m.top && w.right <= m.right && w.bottom <= m.bottom
    }

    /// LIVE, draws on the screen (excluded from capture, about 1 s): the tag follows the pointer
    /// from one monitor to another inside one call, both ways. Needs 2 monitors; passes with a note
    /// on 1. Never moves the mouse (the pointer is pinned through TEST_AREA).
    /// `cargo test -p hekaton-win --release the_tag_follows -- --ignored --nocapture`
    #[test]
    #[ignore = "draws on the screen"]
    fn the_tag_follows_the_pointer_to_another_monitor() {
        let mons = monitors();
        if mons.len() < 2 {
            eprintln!("only {} monitor: nothing to follow", mons.len());
            return;
        }
        for (a, b) in [(mons[0], mons[1]), (mons[1], mons[0])] {
            let mut v = View::new(SignLook::Hands, StopKey::ShiftEsc, true);
            pin(a);
            v.show(true);
            assert!(v.ok && v.up, "the sign is up");
            let rect = |v: &View| {
                let mut r = RECT::default();
                // SAFETY: reads our own window's rectangle into a local.
                let _ = unsafe { GetWindowRect(v.tag.as_ref().expect("tag").hwnd, &mut r) };
                r
            };
            let on_a = rect(&v);
            assert!(inside(on_a, a), "tag {on_a:?} starts on {a:?}");
            // The pointer moves to the other monitor inside the same call.
            pin(b);
            v.tick(true);
            let on_b = rect(&v);
            eprintln!("  tag {on_a:?} on {a:?} -> {on_b:?} on {b:?}");
            assert!(inside(on_b, b), "tag {on_b:?} follows to {b:?}");
            // A key-only step (no recent mouse) leaves it where it is.
            pin(a);
            v.tick(false);
            assert_eq!(rect(&v), on_b, "no mouse, no move");
            v.hide();
        }
        *TEST_AREA.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}
