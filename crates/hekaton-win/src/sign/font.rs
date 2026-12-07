//! The tag's fonts. Font files embedded from `assets/sign/fonts/` are loaded from memory with
//! `AddFontMemResourceEx`: private to this process, not installed, not visible to other apps, and
//! gone when the process ends (nothing is written to disk or the registry). A face that does not
//! load, or that Windows would silently swap for another, falls back to Segoe UI.
//!
//! GDI reads only the Regular and Bold styles of a variable font (measured 2026-12-07 with
//! `Cinzel[wght].ttf`: weight 400 and 500 draw the same glyphs, 700 draws Bold). A Medium or other
//! in-between weight needs its own static font file in `assets/sign/fonts/`.

use std::sync::OnceLock;

use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, AddFontMemResourceEx, CLIP_DEFAULT_PRECIS, CreateCompatibleDC,
    CreateFontW, DEFAULT_CHARSET, DeleteDC, DeleteObject, GetTextFaceW, HFONT, OUT_DEFAULT_PRECIS,
    SelectObject,
};
use windows::core::{HSTRING, PCWSTR};

use super::assets::FONTS;

/// The face every tag falls back to; ships with Windows.
pub(crate) const FALLBACK: &str = "Segoe UI";

/// Load every embedded font into this process, once. Returns how many files loaded.
pub(crate) fn load_embedded() -> usize {
    static LOADED: OnceLock<usize> = OnceLock::new();
    *LOADED.get_or_init(|| {
        let mut ok = 0;
        for (i, bytes) in FONTS.iter().enumerate() {
            let mut count = 0u32;
            // SAFETY: `bytes` is a static buffer that outlives the process; Windows copies it and writes
            // the number of fonts into `count` (the binding types that out-pointer as const).
            let h = unsafe {
                AddFontMemResourceEx(
                    bytes.as_ptr().cast(),
                    bytes.len() as u32,
                    None,
                    (&raw mut count).cast_const(),
                )
            };
            if h.is_invalid() || count == 0 {
                eprintln!("hekaton: sign font {i} did not load; the tag uses {FALLBACK}");
            } else {
                ok += 1;
            }
        }
        ok
    })
}

/// `face` at `weight` (100 to 900) and `px` character height, only if Windows really gives that
/// face (GDI otherwise substitutes a different one without saying so).
pub(crate) fn exact(face: &str, weight: i32, px: i32) -> Option<HFONT> {
    load_embedded();
    let name = HSTRING::from(face);
    // SAFETY: creates a font; the face name outlives the call.
    let f = unsafe {
        CreateFontW(
            -px.max(1),
            0,
            0,
            0,
            weight.clamp(100, 900),
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            PCWSTR(name.as_ptr()),
        )
    };
    if f.is_invalid() {
        return None;
    }
    if face_of(f).is_some_and(|got| got.eq_ignore_ascii_case(face.trim())) {
        Some(f)
    } else {
        // SAFETY: the font we just made.
        let _ = unsafe { DeleteObject(f.into()) };
        None
    }
}

/// `face`, else Segoe UI, else whatever Windows gives for Segoe UI.
pub(crate) fn pick(face: &str, weight: i32, px: i32) -> Option<HFONT> {
    exact(face, weight, px).or_else(|| exact(FALLBACK, weight, px))
}

/// The face name Windows actually selected for `font`.
pub(crate) fn face_of(font: HFONT) -> Option<String> {
    // SAFETY: a memory DC of our own for the query, deleted before return.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let old = SelectObject(dc, font.into());
        let mut buf = [0u16; 64];
        let n = GetTextFaceW(dc, Some(&mut buf));
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        (n > 0).then(|| String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_font_loads_for_this_process_only() {
        assert_eq!(load_embedded(), FONTS.len(), "every embedded font loads");
    }

    #[test]
    fn the_default_face_is_used_and_a_missing_face_falls_back() {
        let style = super::super::assets::Style::embedded();
        if !FONTS.is_empty() {
            let f = exact(&style.tag.head_font, style.tag.head_weight, 20)
                .expect("the shipped head font resolves to itself");
            // SAFETY: our font.
            let _ = unsafe { DeleteObject(f.into()) };
        }
        assert!(exact("No Such Face Hekaton", 400, 20).is_none());
        let f = pick("No Such Face Hekaton", 400, 20).expect("falls back");
        assert_eq!(face_of(f).as_deref(), Some(FALLBACK));
        // SAFETY: our font.
        let _ = unsafe { DeleteObject(f.into()) };
    }
}
