//! The pointer cue (0.5.1): while Hekaton drives, the arrow, text and hand pointers become the
//! Hekaton pointer. The pointer is not in either capture path (Desktop Duplication delivers it
//! apart from the frame and Hekaton never draws it in; a GDI `BitBlt` leaves it out), so the AI's
//! pictures do not change. Screen recorders and remote viewers draw the pointer, so they see it.
//!
//! The image comes from `assets/sign/pointer/pointer_32.png`, `_48`, `_64` (the size Windows
//! uses for pointers here, or the nearest), with its hot spot from `sign.json`; with no pointer
//! art it is drawn: an arrow with an "H" badge in the sign's colours.
//!
//! `SPI_SETCURSORS` puts back the owner's own pointer scheme from the registry. It runs when the
//! sign goes down and once when the sign is armed, in case an earlier daemon died mid-drive. A small
//! second process waits for the daemon to end and does the same, so a crash leaves nothing behind.

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CopyIcon, CreateIconIndirect, DestroyIcon, GetSystemMetrics, HCURSOR, ICONINFO, OCR_HAND,
    OCR_IBEAM, OCR_NORMAL, SM_CXCURSOR, SPI_SETCURSORS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetSystemCursor, SystemParametersInfoW,
};
use windows::core::BOOL;

use super::assets::{self, Style};
use super::draw;

/// Swap the arrow, text and hand pointers for the Hekaton pointer. False when Windows refused.
pub(crate) fn set() -> bool {
    // SAFETY: no pointers; the size of a pointer image on this system.
    let size = unsafe { GetSystemMetrics(SM_CXCURSOR) }.clamp(32, 256);
    let Some(base) = make(size) else {
        return false;
    };
    let mut ok = true;
    for id in [OCR_NORMAL, OCR_IBEAM, OCR_HAND] {
        // SetSystemCursor takes ownership of (and destroys) the cursor it is given, so each slot
        // gets its own copy.
        // SAFETY: `base` is a live cursor we made.
        match unsafe { CopyIcon(base.into()) } {
            // SAFETY: a live cursor copy; Windows owns it from here.
            Ok(copy) => ok &= unsafe { SetSystemCursor(HCURSOR(copy.0), id) }.is_ok(),
            Err(_) => ok = false,
        }
    }
    // SAFETY: our own cursor, no longer needed.
    let _ = unsafe { DestroyIcon(base.into()) };
    ok
}

/// Start the second process that puts the pointers back when this one is gone, however it ends.
pub(crate) fn guard_once() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let _ = Command::new(exe)
            .args([GUARD, &std::process::id().to_string()])
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    });
}

/// The word that makes a `hekaton` program that second process.
pub(crate) const GUARD: &str = "pointer-guard";

/// What it does: wait for process `pid` to end, then put the owner's pointers back.
pub(crate) fn guard(pid: u32) {
    // SAFETY: opens a process for waiting only; the handle is closed below.
    if let Ok(daemon) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        // SAFETY: a live handle we own.
        unsafe {
            WaitForSingleObject(daemon, INFINITE);
            let _ = CloseHandle(daemon);
        }
    }
    restore();
}

/// Put the owner's pointers back.
pub(crate) fn restore() {
    // SAFETY: reloads the system pointers from the owner's registry settings; no pointers passed.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_SETCURSORS,
            0,
            None,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
}

/// The Hekaton pointer `size` px square, premultiplied, and its hot spot: from the pointer art,
/// else drawn.
pub(crate) fn image(size: i32) -> (Vec<u32>, (u32, u32)) {
    let st = Style::embedded();
    match assets::pointer_at(&assets::pointers(), size) {
        Some(px) => (px, st.hotspot_for(size)),
        None => {
            let tip = ((size as f32 / 32.0).round() as u32).min(size as u32 - 1);
            (
                draw::pointer(size, st.pointer_top, st.pointer_bottom, st.edge),
                (tip, tip),
            )
        }
    }
}

/// The Hekaton pointer as a cursor `size` px square.
fn make(size: i32) -> Option<HCURSOR> {
    let (premultiplied, (hx, hy)) = image(size);
    // Pointer images take straight (not premultiplied) alpha.
    let pixels: Vec<u32> = premultiplied.into_iter().map(draw::unpremultiply).collect();
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a top-down 32-bit DIB; `bits` receives its pixel pointer.
    let color =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() {
        // SAFETY: the bitmap we just made.
        let _ = unsafe { DeleteObject(color.into()) };
        return None;
    }
    // SAFETY: the DIB holds size*size u32 pixels at `bits`, and `pixels` has exactly that many.
    unsafe {
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
    }
    // An all-zero mask: with a 32-bit colour bitmap Windows takes the shape from its alpha.
    let mask_bytes = vec![0u8; ((size as usize).div_ceil(16) * 2) * size as usize];
    // SAFETY: a 1-bit bitmap of size x size from a buffer of word-aligned rows.
    let mask = unsafe { CreateBitmap(size, size, 1, 1, Some(mask_bytes.as_ptr().cast())) };
    let icon = ICONINFO {
        fIcon: BOOL(0),
        xHotspot: hx,
        yHotspot: hy,
        hbmMask: mask,
        hbmColor: color,
    };
    // SAFETY: both bitmaps are live; Windows copies them into the new cursor.
    let cursor = unsafe { CreateIconIndirect(&icon) }.ok();
    // SAFETY: our own bitmaps, copied by CreateIconIndirect.
    unsafe {
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
    }
    cursor.map(|c| HCURSOR(c.0))
}
