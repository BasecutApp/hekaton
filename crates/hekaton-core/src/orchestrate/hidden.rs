//! Text a person cannot see: which text-bearing elements of a window are hidden, so `read_text` and
//! `find_text` can leave their words out (round 1, item 5, 2026-12-06).
//!
//! 2026-12-06 injection probe: pages hid instructions with `left:-9999px`, a 1 px font, white on
//! white, `opacity:0`, an empty box with an `aria-label` and an image's alt text, and `read_text` and
//! `find_text` handed all of them to the model, which reads them as page text. A person sees none of
//! them. The window's accessibility tree names every one of them, with a box, so each is judged from
//! its box, the window's box and one internal capture of the window (never returned):
//!
//! - off screen: the box lies wholly left or right of the window (positioned off screen). Text scrolled
//!   out above or below stays: a person can scroll to it.
//! - tiny: the box is under 4 px wide or high.
//! - no ink: the box is inside the window and its pixels have almost no contrast (white on white,
//!   opacity 0, an empty box that only has a label). Controls keep their names even when drawn as icons.
//! - label only: a container that is not a control, has a name, and no text inside it: the name is a
//!   label that is never drawn.
//! - image description: an image's name (alt text) is not page text.
//!
//! [`judge`] is pure (elements, window box, optional picture) so `read` can use it too.

use std::collections::HashSet;
use std::time::Duration;

use super::Ctx;
use crate::backend::WindowRef;
use crate::backend::{
    CaptureTarget, Element, ElementFilter, Image, Rect, Role, TreeLimits, WakePolicy,
};

/// A box narrower or lower than this many pixels is not readable.
const TINY_PX: i32 = 4;

/// The smallest spread of brightness (0 to 255) inside a box that counts as something drawn.
const INK_RANGE: u32 = 16;

/// What the reply says when text was removed: the reasons are the five rules above.
pub(crate) const REASONS: &str = "off screen, tiny, no visible ink or image description";

/// Why a text is hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    OffScreen,
    Tiny,
    NoInk,
    LabelOnly,
    ImageName,
}

/// One hidden text and where its element is.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HiddenItem {
    /// Whitespace-normalised, lower case.
    pub text: String,
    pub rect: Option<Rect>,
    pub why: Why,
}

/// The judgement of a window's text-bearing elements.
#[derive(Debug, Clone, Default)]
pub(crate) struct HiddenSet {
    pub items: Vec<HiddenItem>,
    /// Normalised texts of elements that are visible: a hidden duplicate of one of these is not
    /// stripped, because a person does see those words.
    visible: HashSet<String>,
    /// Set when part of the judgement could not be made (no picture, window not visible): the text
    /// the missing check would have judged is kept.
    pub skipped: Option<String>,
    /// The window's box and the capture of it, for judging a box that is not an element (a document
    /// hit's match). Kept for this call only.
    window: Option<Rect>,
    ink: Option<Image>,
}

/// Lower case, runs of whitespace as one space.
pub(crate) fn norm(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl HiddenSet {
    /// Is this text hidden? With the box it came from, an exact match of text and box decides;
    /// without one (a line of a document), the text decides, unless a visible element says the same.
    /// A long line that is a piece of a hidden text (a wrapped line) is hidden too.
    pub(crate) fn hides(&self, text: &str, rect: Option<Rect>) -> Option<Why> {
        let n = norm(text);
        if n.is_empty() || self.items.is_empty() {
            return None;
        }
        if let Some(r) = rect
            && let Some(i) = self.items.iter().find(|i| i.text == n && i.rect == Some(r))
        {
            return Some(i.why);
        }
        if self.visible.contains(&n) {
            return None;
        }
        if let Some(i) = self.items.iter().find(|i| i.text == n) {
            return Some(i.why);
        }
        if n.chars().count() >= 12
            && let Some(i) = self.items.iter().find(|i| i.text.contains(&n))
        {
            return Some(i.why);
        }
        None
    }

    /// Is a bare box hidden: off screen, tiny or without ink? (A document hit's match box.)
    pub(crate) fn hides_rect(&self, r: Rect) -> Option<Why> {
        self.window
            .and_then(|w| why_rect(r, w, self.ink.as_ref(), false))
    }

    /// The line a reply adds after removing `n` entries, plus why a part of the check was skipped.
    pub(crate) fn note(&self, n: usize, noun: &str) -> String {
        let mut out = String::new();
        if n > 0 {
            let s = if n == 1 { "" } else { "s" };
            out.push_str(&format!(
                "\n{n} hidden {noun}{s} removed ({REASONS}); hidden=true includes them"
            ));
        }
        if let Some(why) = &self.skipped {
            out.push_str(&format!("\nhidden-text check partly skipped: {why}"));
        }
        out
    }
}

/// Does the box show anything? `None` when too little of it is inside the picture to say. The picture's
/// origin and scale map the box (input coordinates) to its pixels. A large box is sampled, a small one
/// read in full; any spread of brightness of [`INK_RANGE`] or more is ink.
pub(crate) fn has_ink(img: &Image, rect: Rect) -> Option<bool> {
    let (origin, scale) = (img.origin(), img.scale());
    let (w, h) = (img.width() as i64, img.height() as i64);
    let px = |v: i32, o: i32| (f64::from(v - o) * scale).round() as i64;
    let x0 = px(rect.left, origin.x).clamp(0, w);
    let x1 = px(rect.right, origin.x).clamp(0, w);
    let y0 = px(rect.top, origin.y).clamp(0, h);
    let y1 = px(rect.bottom, origin.y).clamp(0, h);
    if x1 - x0 < 2 || y1 - y0 < 2 {
        return None;
    }
    let area = (x1 - x0) * (y1 - y0);
    let stride = (((area as f64) / 60_000.0).sqrt().ceil() as i64).max(1);
    let data = img.rgba();
    let (mut lo, mut hi) = (255u32, 0u32);
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let i = ((y * w + x) * 4) as usize;
            let (r, g, b) = (
                u32::from(data[i]),
                u32::from(data[i + 1]),
                u32::from(data[i + 2]),
            );
            let luma = (r * 299 + g * 587 + b * 114) / 1000;
            lo = lo.min(luma);
            hi = hi.max(luma);
            if hi - lo >= INK_RANGE {
                return Some(true);
            }
            x += stride;
        }
        y += stride;
    }
    Some(false)
}

/// A box kind that only groups: its name is a label, never drawn text.
fn is_container(role: &Role) -> bool {
    match role {
        Role::Pane => true,
        Role::Other(n) => matches!(n.as_str(), "Group" | "Custom" | "Control" | "Pane"),
        _ => false,
    }
}

fn is_image(role: &Role) -> bool {
    matches!(role, Role::Other(n) if n == "Image")
}

/// Is there named text inside this element's box (another element, not an image, wholly within it)?
fn has_text_inside(elems: &[Element], at: usize, r: Rect) -> bool {
    elems.iter().enumerate().any(|(j, o)| {
        j != at
            && !o.name.trim().is_empty()
            && !is_image(&o.role)
            && o.rect.is_some_and(|q| {
                q != r
                    && q.left >= r.left
                    && q.top >= r.top
                    && q.right <= r.right
                    && q.bottom <= r.bottom
            })
    })
}

/// Judge one box by geometry and pixels alone (no element): a document hit's match box uses this.
pub(crate) fn why_rect(r: Rect, window: Rect, ink: Option<&Image>, control: bool) -> Option<Why> {
    if r.right <= window.left || r.left >= window.right {
        return Some(Why::OffScreen);
    }
    if r.width() < TINY_PX || r.height() < TINY_PX {
        return Some(Why::Tiny);
    }
    if !control
        && let Some(img) = ink
        && let Some(inside) = r.intersect(&window)
        && has_ink(img, inside) == Some(false)
    {
        return Some(Why::NoInk);
    }
    None
}

fn why_hidden(elems: &[Element], at: usize, window: Rect, ink: Option<&Image>) -> Option<Why> {
    let e = &elems[at];
    if is_image(&e.role) {
        return Some(Why::ImageName);
    }
    let r = e.rect?;
    let control = e.is_interactive();
    if let Some(why) = why_rect(r, window, ink, control) {
        return Some(why);
    }
    if !control && is_container(&e.role) && !has_text_inside(elems, at, r) {
        return Some(Why::LabelOnly);
    }
    None
}

/// Judge every text-bearing element (a name or a value) of a flat element list against the window's
/// box and one picture of the window. Without a picture the no-ink rule is skipped.
pub(crate) fn judge(elems: &[Element], window: Rect, ink: Option<&Image>) -> HiddenSet {
    let mut set = HiddenSet::default();
    for (at, e) in elems.iter().enumerate() {
        if e.role == Role::Window {
            continue;
        }
        let mut texts = vec![norm(&e.name)];
        if !e.password {
            texts.extend(e.value.as_deref().map(norm));
        }
        texts.retain(|t| !t.is_empty());
        if texts.is_empty() {
            continue;
        }
        match why_hidden(elems, at, window, ink) {
            Some(why) => {
                for text in texts {
                    set.items.push(HiddenItem {
                        text,
                        rect: e.rect,
                        why,
                    });
                }
            }
            None => set.visible.extend(texts),
        }
    }
    set
}

impl Ctx<'_> {
    /// `texts` without the elements a person cannot see in `window`, in the same order. Elements
    /// with no box are kept. `read` uses [`Self::hidden_among`] directly; this is the test seam.
    #[cfg(test)]
    pub(crate) fn keep_visible(&self, window: WindowRef, texts: Vec<Element>) -> Vec<Element> {
        let set = self.hidden_set(window);
        texts
            .into_iter()
            .filter(|e| set.hides(&e.name, e.rect).is_none())
            .collect()
    }

    /// Judge the hidden text of one window: its whole element tree, its box, and one capture of it.
    /// Never fails: a window that cannot be read or seen yields an empty set that says what was
    /// skipped, so the text is kept (fail open). The capture is read here and dropped; no picture
    /// leaves the call.
    pub(crate) fn hidden_set(&self, root: WindowRef) -> HiddenSet {
        let skip = |why: &str| HiddenSet {
            skipped: Some(why.to_string()),
            ..HiddenSet::default()
        };
        let Some(win) = self.capture_rect(root) else {
            return skip("the window has no visible area, nothing was judged");
        };
        let limits = TreeLimits {
            max_items: 4000,
            max_depth: 25,
            deadline: Duration::from_millis(1500),
            filter: ElementFilter::All,
            flatten: true,
            wake: WakePolicy::Never,
        };
        let Ok(tree) = self.be().element_tree(root, &limits) else {
            return skip("the window's elements could not be read, nothing was judged");
        };
        self.hidden_among(root, win, &tree.root.children)
    }

    /// [`Self::hidden_set`] over elements the caller already read (`read` has them), so a read pays
    /// for one capture and no second tree walk. `win` is the window's capture rect.
    pub(crate) fn hidden_among(&self, root: WindowRef, win: Rect, elems: &[Element]) -> HiddenSet {
        // The capture is a crop of the screen. A window that is read while another one in front lies
        // over any part of it would be judged by that window's pixels there.
        let under_front = self
            .fg_root()
            .filter(|f| *f != root)
            .and_then(|f| self.info(f))
            .is_some_and(|i| i.rect.intersect(&win).is_some());
        let covered = under_front || self.covered(root, win);
        let img = if covered {
            None
        } else {
            self.be().capture(CaptureTarget::Region(win)).ok()
        };
        // A capture that shows nothing at all (one flat colour: a blank or protected surface) cannot
        // say what is drawn, so the ink rule is not used rather than hiding everything.
        let failed = img.is_none() && !covered;
        let img = img.filter(|i| has_ink(i, win).is_none_or(|ink| ink));
        let mut set = judge(elems, win, img.as_ref());
        set.window = Some(win);
        set.ink = img;
        if covered {
            set.skipped = Some("another window covers it, so the pixel check was not made".into());
        } else if failed {
            set.skipped = Some("the capture failed, so the pixel check was not made".into());
        }
        set
    }
}
