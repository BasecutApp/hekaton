//! The driving sign's windows on the Mac (2026-12-18, Mac parity): the edge glow on every display
//! and the ripple on each click, drawn by AppKit. [`crate::signloop`] decides when; this draws.
//!
//! Every window is:
//! - borderless, transparent and click-through (`ignoresMouseEvents`), so the person's and the
//!   AI's clicks go to the app under it;
//! - above everything, full-screen apps included (screen saver level, on all spaces, a
//!   full-screen auxiliary), and left out of Mission Control and the window cycle;
//! - left out of screen captures (`sharingType = none`, unless the owner chose
//!   `driving_sign_capture = visible`), and Hekaton's own captures also leave out Hekaton's own
//!   app (`capture.rs`), so the AI never sees the sign either way;
//! - never in `list_windows` (`winlist::copy_list` leaves out this process's windows).
//!
//! Like Windows, the glow is 4 thin strips per display, never a window over the middle of a
//! screen. The pixels are made on the sign thread, once per display layout; a fade only changes
//! the windows' alpha. AppKit is only touched on the main thread, through the main dispatch queue,
//! which the daemon's main thread drains (`run_main_run_loop_forever`).

use std::cell::RefCell;

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSColor, NSImage,
    NSImageScaling, NSImageView, NSScreenSaverWindowLevel, NSWindow, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGBitmapContextGetData, CGColorSpace,
    CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
};
use objc2_foundation::NSSize;

use hekaton_core::backend::Rect;
use hekaton_core::signart::{REACH_PX, RIPPLE_PX, decode_png, parts, strip};

use crate::signloop::{RIPPLE_ART, Screen};

/// A premultiplied BGRA picture `w` x `h` px that can cross to the main thread.
struct Picture {
    w: usize,
    h: usize,
    px: Vec<u32>,
}

/// One glow strip: its picture and where it goes, in global points (top-left origin).
struct Piece {
    pic: Picture,
    at: (f64, f64, f64, f64),
}

/// What the main thread keeps.
#[derive(Default)]
struct Main {
    glow: Vec<Retained<NSWindow>>,
    glow_alpha: u8,
    ripple: Option<(Retained<NSWindow>, Retained<NSImageView>)>,
    frames: Vec<Retained<NSImage>>,
    ripple_shown: Option<usize>,
}

thread_local! {
    static MAIN: RefCell<Main> = RefCell::new(Main::default());
}

/// Run `work` on the main thread, later. Never waits.
fn on_main(work: impl FnOnce(MainThreadMarker, &mut Main) + Send + 'static) {
    DispatchQueue::main().exec_async(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        MAIN.with(|m| work(mtm, &mut m.borrow_mut()));
    });
}

/// The process becomes an accessory app (no Dock icon, never active) the first time it draws.
fn accessory(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    if app.activationPolicy() != NSApplicationActivationPolicy::Accessory {
        let _ = app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

/// A picture as a CGImage. CoreGraphics owns the pixels (the context is made with no buffer of
/// ours), so nothing of ours has to outlive the image.
fn cg_image(p: &Picture) -> Option<CFRetained<CGImage>> {
    if p.w == 0 || p.h == 0 || p.px.len() != p.w * p.h {
        return None;
    }
    // SAFETY: reading an immutable CoreGraphics constant.
    let name = unsafe { objc2_core_graphics::kCGColorSpaceSRGB };
    let space = CGColorSpace::with_name(Some(name)).or_else(CGColorSpace::new_device_rgb)?;
    // 0xAARRGGBB words, little-endian in memory: B, G, R, A bytes, alpha premultiplied.
    let info = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
    // SAFETY: a null data pointer asks CoreGraphics to allocate w*h*4 bytes it owns; the other
    // arguments describe that layout (8 bits per component, 4 bytes per pixel).
    let ctx = unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            p.w,
            p.h,
            8,
            p.w * 4,
            Some(&space),
            info,
        )
    }?;
    let data = CGBitmapContextGetData(Some(&ctx)).cast::<u32>();
    if data.is_null() {
        return None;
    }
    // SAFETY: the context's buffer holds w*h 4-byte pixels, rows w*4 bytes apart (asked for
    // above), it is aligned for u32, and `p.px` holds exactly w*h of them; the regions are apart.
    unsafe { std::ptr::copy_nonoverlapping(p.px.as_ptr(), data, p.px.len()) };
    CGBitmapContextCreateImage(Some(&ctx))
}

/// An NSImage of `p`, `size` points across (the pixels may be more: a Retina screen shows them all).
fn ns_image(p: &Picture, size: (f64, f64)) -> Option<Retained<NSImage>> {
    let cg = cg_image(p)?;
    Some(NSImage::initWithCGImage_size(
        NSImage::alloc(),
        &cg,
        NSSize {
            width: size.0,
            height: size.1,
        },
    ))
}

/// Global points with a top-left origin to an AppKit frame (bottom-left origin of the main display).
fn cocoa(at: (f64, f64, f64, f64), main_h: f64) -> CGRect {
    CGRect {
        origin: CGPoint {
            x: at.0,
            y: main_h - (at.1 + at.3),
        },
        size: CGSize {
            width: at.2,
            height: at.3,
        },
    }
}

/// A borderless, click-through, topmost window on every space that shows `image`, made hidden.
fn sign_window(
    mtm: MainThreadMarker,
    frame: CGRect,
    image: &NSImage,
    exclude: bool,
) -> (Retained<NSWindow>, Retained<NSImageView>) {
    // SAFETY: the designated initialiser with a borderless style and buffered backing, on the
    // main thread (`mtm`).
    let w = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            frame,
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // SAFETY: we hold the window in a Retained and never call `close`; AppKit must not free it.
    unsafe { w.setReleasedWhenClosed(false) };
    // Out of captures before it is ever on screen.
    if exclude {
        w.setSharingType(NSWindowSharingType::None);
    }
    w.setOpaque(false);
    w.setBackgroundColor(Some(&NSColor::clearColor()));
    w.setHasShadow(false);
    w.setIgnoresMouseEvents(true);
    w.setLevel(NSScreenSaverWindowLevel);
    w.setCollectionBehavior(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::Stationary
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    w.setAnimationBehavior(NSWindowAnimationBehavior::None);
    w.setAlphaValue(0.0);
    let view = NSImageView::imageViewWithImage(image, mtm);
    view.setImageScaling(NSImageScaling::ScaleAxesIndependently);
    w.setContentView(Some(&view));
    (w, view)
}

/// The displays as (bounds in global points, pixels per point), and the main display's height.
fn layout() -> (Vec<(Rect, f64)>, f64) {
    let list = crate::displays::list().unwrap_or_default();
    let main_h = list
        .iter()
        .find(|d| d.primary)
        .map_or(0.0, |d| f64::from(d.rect.height()));
    (
        list.into_iter().map(|d| (d.rect, d.scale)).collect(),
        main_h,
    )
}

/// The glow strips for a layout, pixels made here (on the sign thread).
fn glow_pieces(layout: &[(Rect, f64)]) -> Vec<Piece> {
    let mut out = Vec::new();
    for &(r, scale) in layout {
        let s = scale.max(1.0);
        let (w, h) = (
            (f64::from(r.width()) * s).round() as i32,
            (f64::from(r.height()) * s).round() as i32,
        );
        let reach = (f64::from(REACH_PX) * s).round() as i32;
        for (x, y, pw, ph) in parts(w, h, reach) {
            if pw <= 0 || ph <= 0 {
                continue;
            }
            out.push(Piece {
                pic: Picture {
                    w: pw as usize,
                    h: ph as usize,
                    px: strip(w, h, (x, y, pw, ph), s as f32),
                },
                at: (
                    f64::from(r.left) + f64::from(x) / s,
                    f64::from(r.top) + f64::from(y) / s,
                    f64::from(pw) / s,
                    f64::from(ph) / s,
                ),
            });
        }
    }
    out
}

/// The sign's AppKit screen. Lives on the sign thread; every AppKit call hops to the main thread.
pub(crate) struct AppKitScreen {
    exclude: bool,
    layout: Option<(Vec<(Rect, f64)>, f64)>,
    frames: usize,
    main_h: f64,
}

impl AppKitScreen {
    /// Decode the ripple art and hand it to the main thread. `exclude`: keep every sign window out
    /// of captures (false only under `driving_sign_capture = visible`).
    pub(crate) fn new(exclude: bool) -> Self {
        let pics: Vec<Picture> = RIPPLE_ART
            .iter()
            .filter_map(|b| decode_png(b))
            .filter(|(w, h, _)| w == h && *w > 0)
            .map(|(w, h, px)| Picture {
                w: w as usize,
                h: h as usize,
                px,
            })
            .collect();
        let frames = pics.len();
        let size = f64::from(RIPPLE_PX);
        on_main(move |mtm, m| {
            accessory(mtm);
            m.frames = pics
                .iter()
                .filter_map(|p| ns_image(p, (size, size)))
                .collect();
        });
        Self {
            exclude,
            layout: None,
            frames,
            main_h: 0.0,
        }
    }
}

impl Screen for AppKitScreen {
    fn glow(&mut self, alpha: u8) {
        if alpha > 0 {
            let now = layout();
            if self.layout.as_ref() != Some(&now) {
                let pieces = glow_pieces(&now.0);
                let (exclude, main_h) = (self.exclude, now.1);
                self.main_h = main_h;
                self.layout = Some(now);
                on_main(move |mtm, m| {
                    for w in m.glow.drain(..) {
                        w.orderOut(None);
                    }
                    m.glow_alpha = 0;
                    for p in &pieces {
                        let size = (p.at.2, p.at.3);
                        if let Some(img) = ns_image(&p.pic, size) {
                            let (w, _view) = sign_window(mtm, cocoa(p.at, main_h), &img, exclude);
                            m.glow.push(w);
                        }
                    }
                    // After the windows exist, so a fresh list can name Hekaton's app.
                    crate::capture::sign_windows_changed();
                });
            }
        }
        on_main(move |_, m| {
            let was = m.glow_alpha;
            m.glow_alpha = alpha;
            for w in &m.glow {
                w.setAlphaValue(f64::from(alpha) / 255.0);
                if alpha == 0 {
                    w.orderOut(None);
                } else if was == 0 {
                    w.orderFrontRegardless();
                }
            }
        });
    }

    fn ripple(&mut self, at: (i32, i32), frame: Option<usize>) {
        if self.layout.is_none() && self.main_h == 0.0 {
            self.main_h = layout().1;
        }
        let (exclude, main_h) = (self.exclude, self.main_h);
        let size = f64::from(RIPPLE_PX);
        let spot = (
            f64::from(at.0) - size / 2.0,
            f64::from(at.1) - size / 2.0,
            size,
            size,
        );
        on_main(move |mtm, m| {
            let Some(i) = frame else {
                if let Some((w, _)) = m.ripple.as_ref() {
                    w.orderOut(None);
                }
                m.ripple_shown = None;
                return;
            };
            let Some(img) = m.frames.get(i).cloned() else {
                return;
            };
            if m.ripple.is_none() {
                m.ripple = Some(sign_window(mtm, cocoa(spot, main_h), &img, exclude));
                crate::capture::sign_windows_changed();
            }
            let Some((w, view)) = m.ripple.as_ref() else {
                return;
            };
            view.setImage(Some(&img));
            w.setFrame_display(cocoa(spot, main_h), false);
            if m.ripple_shown.is_none() {
                w.setAlphaValue(1.0);
                w.orderFrontRegardless();
            }
            m.ripple_shown = Some(i);
        });
    }

    fn ripple_frames(&self) -> usize {
        self.frames
    }
}
