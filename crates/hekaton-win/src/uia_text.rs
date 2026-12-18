//! Text documents through the UI Automation TextPattern: a web page in a browser, a rich editor.
//! The document knows its real characters, so a search or a line read here is exact where OCR
//! guesses (2026-09-21 h-longsite: the page said TII5ML, OCR read T115LML).
//!
//! Python reference: `computer.py:_text_docs`, `_doc_text_uia`, `_doc_text_hits`, `_exact_line_at`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use hekaton_core::backend::{BackendResult, DocumentHit, Point, WindowRef};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{
    SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationTextPattern, IUIAutomationTextRange,
    IUIAutomationValuePattern, TextPatternRangeEndpoint_End, TextPatternRangeEndpoint_Start,
    TextUnit_Character, TextUnit_Line, TreeScope_Children, TreeScope_Descendants,
    UIA_ControlTypePropertyId, UIA_TextPatternId, UIA_ValuePatternId,
};
use windows::core::BSTR;

use crate::model::{self, ct};
use crate::uia::{self, Uia, uia, win_point};
use crate::util::hwnd_of;
use crate::wnd;

/// Longest line text read for a hit or a line lookup (`GetText(400)`).
/// Round 1d: long enough that a match late in a long line is in it; the core cuts around the match.
const LINE_CHARS: i32 = 2000;

// ------------------------------------------------------------------------------------ small reads

fn text_pattern(el: &IUIAutomationElement) -> Option<IUIAutomationTextPattern> {
    // SAFETY: asks a live element for its text pattern; absent is an error.
    unsafe { el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }.ok()
}

fn document_range(tp: &IUIAutomationTextPattern) -> Option<IUIAutomationTextRange> {
    // SAFETY: the document range of a live text pattern.
    unsafe { tp.DocumentRange() }.ok()
}

/// A range's text, up to `max` characters; "" when it cannot say.
fn range_text(range: &IUIAutomationTextRange, max: i32) -> String {
    // SAFETY: reads text from a live range.
    unsafe { range.GetText(max) }
        .map(|b| b.to_string())
        .unwrap_or_default()
}

/// The `left, top, width, height` doubles of a range's on-screen boxes, empty when it is scrolled
/// out of view.
fn range_rects(range: &IUIAutomationTextRange) -> Vec<f64> {
    // SAFETY: the call returns a SAFEARRAY we own.
    let Ok(sa) = (unsafe { range.GetBoundingRectangles() }) else {
        return Vec::new();
    };
    if sa.is_null() {
        return Vec::new();
    }
    // SAFETY: `sa` is a live one-dimensional array of doubles, read once and destroyed once.
    let out = unsafe { safe_array_doubles(sa) };
    // SAFETY: as above; nothing reads the array after this.
    let _ = unsafe { SafeArrayDestroy(sa) };
    out
}

/// Copy a one-dimensional array of doubles out of a SAFEARRAY.
///
/// # Safety
/// `sa` must point to a live one-dimensional SAFEARRAY of `f64`.
unsafe fn safe_array_doubles(sa: *const SAFEARRAY) -> Vec<f64> {
    // SAFETY: the caller guarantees a live one-dimensional array.
    let (lo, hi) = unsafe {
        (
            SafeArrayGetLBound(sa, 1).unwrap_or(0),
            SafeArrayGetUBound(sa, 1).unwrap_or(-1),
        )
    };
    let mut out = Vec::new();
    for i in lo..=hi {
        let mut v = 0.0f64;
        // SAFETY: `i` is inside the bounds just read and `v` is room for one double.
        if unsafe { SafeArrayGetElement(sa, &i, std::ptr::from_mut(&mut v).cast::<c_void>()) }
            .is_ok()
        {
            out.push(v);
        }
    }
    out
}

/// A copy of `range` widened to the line it sits on.
fn line_range(range: &IUIAutomationTextRange) -> Option<IUIAutomationTextRange> {
    // SAFETY: clones a live range.
    let line = unsafe { range.Clone() }.ok()?;
    // SAFETY: widens the clone, not the original. A refusal leaves it as it was.
    let _ = unsafe { line.ExpandToEnclosingUnit(TextUnit_Line) };
    Some(line)
}

/// The document's own text of the line a range sits on, whitespace collapsed; the range's own text
/// when the line cannot be read.
fn line_text(range: &IUIAutomationTextRange) -> String {
    let widened = line_range(range).map(|l| range_text(&l, LINE_CHARS));
    let text = match widened {
        Some(t) if !t.is_empty() => t,
        _ => range_text(range, LINE_CHARS),
    };
    model::collapse_ws(&text)
}

fn cap(max_chars: usize) -> i32 {
    i32::try_from(max_chars).unwrap_or(i32::MAX)
}

/// TextPatterns of the Document elements in a window, found by UIA's own search (it runs inside UIA,
/// so a page deep under a browser's toolbars is reached at once). The cap counts documents found,
/// as Python's did.
fn text_docs(u: &Uia, window: WindowRef, max_n: usize) -> Vec<IUIAutomationTextPattern> {
    let hwnd = hwnd_of(window);
    // SAFETY: the window may have closed; a failure just means no documents.
    let Ok(root) = (unsafe { u.auto.ElementFromHandle(hwnd) }) else {
        return Vec::new();
    };
    // SAFETY: builds a condition for the Document control type.
    let Ok(cond) = (unsafe {
        u.auto
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(ct::DOCUMENT))
    }) else {
        return Vec::new();
    };
    // SAFETY: a descendant search of a live element.
    let Ok(found) = (unsafe { root.FindAll(TreeScope_Descendants, &cond) }) else {
        return Vec::new();
    };
    // SAFETY: reading the length of the array just returned.
    let n = unsafe { found.Length() }.unwrap_or(0).max(0);
    (0..n.min(i32::try_from(max_n).unwrap_or(i32::MAX)))
        .filter_map(|i| {
            // SAFETY: an index inside the array's length.
            unsafe { found.GetElement(i) }.ok()
        })
        .filter_map(|el| text_pattern(&el))
        .collect()
}

// ------------------------------------------------------------------------------------ a page not yet described

/// The longest a first read waits, counted from the first read of that window, for a browser to
/// describe its page.
const PAGE_WAIT: Duration = Duration::from_millis(1200);

/// Browser windows by when they were first read: `None` once the page was seen or the wait is spent.
/// A window is its handle and its process, so a handle the system gives out again is a new window.
static PAGES: LazyLock<Mutex<Pages>> = LazyLock::new(Default::default);
type Pages = HashMap<(u64, u32), Option<Instant>>;
/// Above this many the windows that are gone are forgotten.
const PAGES_KEPT: usize = 64;

/// Has the browser not yet described its page: no document, or a document with nothing in it?
fn page_missing(u: &Uia, window: WindowRef) -> bool {
    let hwnd = hwnd_of(window);
    // SAFETY: the window may have closed; a failure counts as nothing to wait for.
    let Ok(root) = (unsafe { u.auto.ElementFromHandle(hwnd) }) else {
        return false;
    };
    // SAFETY: builds a condition for the Document control type.
    let Ok(cond) = (unsafe {
        u.auto
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(ct::DOCUMENT))
    }) else {
        return false;
    };
    // SAFETY: a descendant search of a live element, then one child query on what it found.
    unsafe {
        match root.FindFirst(TreeScope_Descendants, &cond) {
            Ok(doc) => doc.FindFirst(TreeScope_Children, &u.true_cond).is_err(),
            Err(_) => true,
        }
    }
}

/// Give a browser that has just opened the moment it needs to describe its page.
///
/// Chromium builds a page's tree only after something has asked for it, and the answer arrives a
/// little later. 2026-12-18: the first find_text after a browser start missed a button that was on
/// screen ("The page's own text could not be read"), and the same call a moment later found it; a
/// read_text in that gap falls back to select-all and copy. So the first read of a browser window
/// waits here, up to `allowance` now and [`PAGE_WAIT`] in all, until the page has a document with
/// something in it. Once per window: after that the tree follows the page by itself.
pub(crate) fn await_page(u: &Uia, window: WindowRef, allowance: Duration) {
    // A browser's menu or bubble has no page: nothing to wait for, and nothing to remember, since
    // each one that opens is a new window.
    if !wnd::is_chromium(hwnd_of(window)) || !wnd::shows_a_page(hwnd_of(window)) {
        return;
    }
    let raw = (window.raw(), wnd::pid_of(hwnd_of(window)));
    let first = {
        let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
        if pages.len() > PAGES_KEPT && !pages.contains_key(&raw) {
            pages.retain(|(w, _), _| wnd::is_window(hwnd_of(WindowRef::from_raw(*w))));
        }
        match pages.entry(raw).or_insert_with(|| Some(Instant::now())) {
            Some(t) => *t,
            None => return,
        }
    };
    let done = || {
        PAGES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(raw, None);
    };
    let stop = Instant::now() + allowance;
    loop {
        if !page_missing(u, window) || Instant::now() >= first + PAGE_WAIT {
            return done();
        }
        if Instant::now() >= stop {
            return;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

// ------------------------------------------------------------------------------------ public

/// The text of the focused element, if it has any: its TextPattern, else its value.
fn focused_text(u: &Uia, window: WindowRef, max_chars: usize) -> Option<String> {
    // SAFETY: the focused element, if any.
    let focus = unsafe { u.auto.GetFocusedElement() }.ok()?;
    // Only this window's own focused control counts. A browser's page element has no window handle
    // of its own, so its window is found through its parents (Python let it through unchecked).
    let wanted = wnd::root_hwnd(hwnd_of(window)).unwrap_or_else(|| hwnd_of(window));
    if let Some(top) = uia::top_level_of(u, &focus, None)
        && top != wanted
    {
        return None;
    }
    if let Some(range) = text_pattern(&focus).and_then(|tp| document_range(&tp)) {
        let text = range_text(&range, cap(max_chars));
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    // SAFETY: asks the focused element for its value pattern.
    let vp = unsafe { focus.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId) }
        .ok()?;
    // SAFETY: reads the value through the pattern just fetched.
    let value = unsafe { vp.CurrentValue() }.ok()?.to_string();
    (!value.trim().is_empty()).then_some(value)
}

/// The whole text of a window's first document or, failing that, of the focused text control; `None`
/// when the window exposes no text (`_doc_text_uia`).
pub(crate) fn document_text(window: WindowRef, max_chars: usize) -> BackendResult<Option<String>> {
    let raw = window.raw();
    uia::with_deadline(
        Duration::from_secs(4),
        move || -> BackendResult<Option<String>> {
            let u = uia()?;
            let window = WindowRef::from_raw(raw);
            await_page(u, window, PAGE_WAIT);
            for tp in text_docs(u, window, 1) {
                if let Some(range) = document_range(&tp) {
                    let text = range_text(&range, cap(max_chars));
                    if !text.trim().is_empty() {
                        return Ok(Some(text));
                    }
                }
            }
            Ok(focused_text(u, window, max_chars))
        },
    )?
}

/// Does `line` hold `part` (case-insensitive, whitespace collapsed)? An empty part counts as held.
fn holds(line: &str, part: &str) -> bool {
    let p = model::collapse_ws(part).to_lowercase();
    !line.is_empty() && model::collapse_ws(line).to_lowercase().contains(&p)
}

/// The line `hit` sits on, from the document's own characters: what comes before the hit back to
/// the last line break, the hit, and what follows up to the next break (at most [`LINE_CHARS`] each
/// side). The hit's own text when the neighbours cannot be read.
fn text_around(hit: &IUIAutomationTextRange, hit_text: &str) -> String {
    let side = |forward: bool| -> String {
        // SAFETY: clones a live range; the clone is moved, never the hit.
        let Ok(r) = (unsafe { hit.Clone() }) else {
            return String::new();
        };
        let n = LINE_CHARS;
        // SAFETY: collapses the clone to one side of the hit, then widens it by characters.
        let ok = unsafe {
            if forward {
                r.MoveEndpointByRange(
                    TextPatternRangeEndpoint_Start,
                    hit,
                    TextPatternRangeEndpoint_End,
                )
                .and_then(|()| {
                    r.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, n)
                })
            } else {
                r.MoveEndpointByRange(
                    TextPatternRangeEndpoint_End,
                    hit,
                    TextPatternRangeEndpoint_Start,
                )
                .and_then(|()| {
                    r.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -n)
                })
            }
        };
        if ok.is_err() {
            return String::new();
        }
        range_text(&r, n)
    };
    let before = side(false);
    let after = side(true);
    let head = before.rsplit(['\n', '\r']).next().unwrap_or_default();
    let tail = after.split(['\n', '\r']).next().unwrap_or_default();
    format!("{head}{hit_text}{tail}")
}

/// Matches for `query` in one document, from its own text. Stops at `max_hits` or the deadline.
fn search_document(
    tp: &IUIAutomationTextPattern,
    needle: &BSTR,
    max_hits: usize,
    deadline: Instant,
) -> Vec<DocumentHit> {
    let mut hits = Vec::new();
    let Some(doc) = document_range(tp) else {
        return hits;
    };
    // SAFETY: a clone of the document range to search forward through.
    let Ok(search) = (unsafe { doc.Clone() }) else {
        return hits;
    };
    let mut rounds = 0;
    while hits.len() < max_hits && Instant::now() < deadline && rounds < max_hits + 64 {
        rounds += 1;
        // SAFETY: a forward, case-insensitive search; no match is an error.
        let Ok(hit) = (unsafe { search.FindText(needle, false, true) }) else {
            break;
        };
        let mut line = line_range(&hit);
        let hit_text = range_text(&hit, LINE_CHARS);
        let mut text = line
            .as_ref()
            .map(|l| range_text(l, LINE_CHARS))
            .unwrap_or_default();
        // Round 1d (live load-more run 2026-12-07): Chromium's Line unit can widen a hit to a line
        // one or two rows away ("PRIZE" came back as "Update #45 ..."). A line that does not hold
        // the hit is wrong: build it from the characters around the hit instead, and drop its box.
        if !holds(&text, &hit_text) {
            text = text_around(&hit, &hit_text);
            line = None;
        }
        hits.push(DocumentHit {
            line: model::collapse_ws(&text),
            match_rect: model::first_rect(&range_rects(&hit)),
            line_rect: line.and_then(|l| model::first_rect(&range_rects(&l))),
        });
        // carry on after this match
        // SAFETY: moves the search range's start to the end of the hit.
        let moved = unsafe {
            search.MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &hit,
                TextPatternRangeEndpoint_End,
            )
        };
        if moved.is_err() {
            break;
        }
    }
    hits
}

/// Matches for `query` in the window's documents, from their own text (`_doc_text_hits`). The first
/// document that has any wins. A hit scrolled out of view has no boxes.
pub(crate) fn find_in_documents(
    window: WindowRef,
    query: &str,
    max_hits: usize,
    budget: Duration,
) -> BackendResult<Vec<DocumentHit>> {
    if query.is_empty() || max_hits == 0 {
        return Ok(Vec::new());
    }
    let raw = window.raw();
    let query = query.to_string();
    let deadline = Instant::now() + budget;
    uia::with_deadline(
        budget + Duration::from_millis(500),
        move || -> BackendResult<Vec<DocumentHit>> {
            let u = uia()?;
            await_page(u, WindowRef::from_raw(raw), budget / 2);
            let needle = BSTR::from(query.as_str());
            for tp in text_docs(u, WindowRef::from_raw(raw), 4) {
                let hits = search_document(&tp, &needle, max_hits, deadline);
                if !hits.is_empty() {
                    return Ok(hits);
                }
            }
            Ok(Vec::new())
        },
    )?
}

/// The document's own text of the line at a screen point (`_exact_line_at`).
/// [`document_line_at`] for many points: the documents are found once and every point is one
/// `RangeFromPoint` inside one deadline. A point whose line is empty in every document is `None`.
pub(crate) fn document_lines_at(
    window: WindowRef,
    points: &[Point],
) -> BackendResult<Vec<Option<String>>> {
    let raw = window.raw();
    let points = points.to_vec();
    uia::with_deadline(
        Duration::from_millis(1500),
        move || -> BackendResult<Vec<Option<String>>> {
            let u = uia()?;
            let docs = text_docs(u, WindowRef::from_raw(raw), 4);
            Ok(points
                .iter()
                .map(|p| {
                    docs.iter().find_map(|tp| {
                        // SAFETY: asks a live text pattern for the range at a point.
                        let range = unsafe { tp.RangeFromPoint(win_point(*p)) }.ok()?;
                        let text = line_text(&range);
                        (!text.is_empty()).then_some(text)
                    })
                })
                .collect())
        },
    )?
}

pub(crate) fn document_line_at(window: WindowRef, p: Point) -> BackendResult<Option<String>> {
    let raw = window.raw();
    uia::with_deadline(
        Duration::from_millis(1500),
        move || -> BackendResult<Option<String>> {
            let u = uia()?;
            for tp in text_docs(u, WindowRef::from_raw(raw), 4) {
                // SAFETY: asks a live text pattern for the range at a point.
                let Ok(range) = (unsafe { tp.RangeFromPoint(win_point(p)) }) else {
                    continue;
                };
                let text = line_text(&range);
                if !text.is_empty() {
                    return Ok(Some(text));
                }
            }
            Ok(None)
        },
    )?
}
