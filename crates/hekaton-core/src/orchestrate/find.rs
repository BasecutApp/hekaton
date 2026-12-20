//! Finding and reading text on screen. Port of the text half of `computer.py`: `_uia_elements`,
//! `_locate_text`, `_find_text`, `_doc_text_hits`, `_doc_find_note`, `_lookalike_note`,
//! `_zoom_text`, `_ocr_zoom_items`, `_group_into_rows`, `_read_field_uia`, `_read_text`,
//! `_doc_text_by_copy`, `_snap_to_word`, and the context-menu helpers (`_menu_items`, `_wait_popup`,
//! `_right_click_menu_items`, `_menu_note`).
//!
//! Order of trust, everywhere: the document's own characters (exact), then the accessibility tree's
//! names (exact), then OCR (a guess, flagged when it could be confusing 1, l and I).

use std::sync::LazyLock;

use regex::Regex;

use super::error::{StepError, StepResult};
use super::hidden;
use super::{Ctx, secs};
use crate::backend::{
    ClipboardContent, Element, MenuItem, Point, Rect, Role, ScrollDirection, TreeLimits, WindowRef,
};
use crate::textutil::{filter_terms, py_repr};

/// Wheel steps `click_text` takes to bring an off screen match into view, and notches per step.
pub(crate) const SCROLL_STEPS: u32 = 6;
pub(crate) const SCROLL_NOTCHES: u32 = 5;
/// Page keys `click_text` presses each way in an open list before it gives up, and the letters of
/// a name it types there first (no more than `paste_over`'s 6: longer text is pasted, and a list
/// takes no paste).
pub(crate) const LIST_PAGES: u32 = 12;
pub(crate) const LIST_LEAD_CHARS: usize = 6;
/// Lines `wait_for_text` quotes, and the longest each may be.
pub(crate) const QUOTE_LINES: usize = 3;
pub(crate) const QUOTE_CHARS: usize = 200;

// ------------------------------------------------------------------------------------ element names

/// A named accessibility element with bounds and, when it has one, a value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UiaElem {
    pub name: String,
    pub rect: Rect,
    pub value: Option<String>,
    pub has_value: bool,
    /// A kind a person presses (button, link, menu item, tab, ...), not static text.
    pub actionable: bool,
    /// A text field.
    pub editable: bool,
    /// Part of a browser's own tab strip or toolbar, not of the page.
    pub chrome: bool,
    /// The platform says it is scrolled or clipped out of view (UIA `IsOffscreen`).
    pub offscreen: bool,
    /// Greyed out: shown, but pressing it does nothing.
    pub disabled: bool,
}

/// One OCR read of the whole display, kept so several texts can be matched against it.
pub(crate) struct OcrRead {
    pub origin: Point,
    pub scale: f64,
    pub result: crate::backend::OcrResult,
}

/// The OCR matches for `q` (lowercase, trimmed) in one read of the display.
pub(crate) fn ocr_cands_in(read: Option<&OcrRead>, q: &str) -> Vec<Cand> {
    let Some(read) = read else {
        return Vec::new();
    };
    // a phrase never fits inside one OCR word: match it against whole lines
    let rows = super::shots::ocr_rows(&read.result, !q.contains(' '));
    let mut out = Vec::new();
    for row in rows {
        let word = row.text.trim();
        if word.to_lowercase().contains(q) {
            let mx = f64::from(row.rect.left + row.rect.right) / 2.0 / read.scale;
            let my = f64::from(row.rect.top + row.rect.bottom) / 2.0 / read.scale;
            out.push(Cand {
                x: read.origin.x + mx as i32,
                y: read.origin.y + my as i32,
                source: "ocr",
                label: word.to_string(),
                actionable: false,
                editable: false,
                chrome: false,
            });
        }
    }
    out
}

/// A word that says something about a name: not `to`, `a`, `of`. A sign that is not a letter of the
/// alphabet (an emoji, a figure in another script) always does.
fn weighs(word: &str) -> bool {
    !word.is_ascii() || word.len() >= 3
}

/// Are two names one slip of the keys apart (a letter wrong, missing, added, or two swapped)? Short
/// names are not: every three-letter word is one slip from many others.
fn one_slip(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (short, long) = if a.len() <= b.len() {
        (&a, &b)
    } else {
        (&b, &a)
    };
    if short.len() < 5 || long.len() - short.len() > 1 {
        return false;
    }
    let head = short
        .iter()
        .zip(long.iter())
        .take_while(|(x, y)| x == y)
        .count();
    let tail = short[head..]
        .iter()
        .rev()
        .zip(long[head..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (s, l) = (
        &short[head..short.len() - tail],
        &long[head..long.len() - tail],
    );
    match (s.len(), l.len()) {
        (0, 0) => false,
        (0, 1) | (1, 1) => true,
        (2, 2) => s[0] == l[1] && s[1] == l[0],
        _ => false,
    }
}

/// The kinds click_text prefers when a word matches both body text and a control: things a click
/// does something to. Static text, panes and edit fields are not in it.
pub(crate) fn is_actionable(role: &Role) -> bool {
    matches!(
        role,
        Role::Button
            | Role::Hyperlink
            | Role::MenuItem
            | Role::TabItem
            | Role::RadioButton
            | Role::CheckBox
            | Role::ListItem
            | Role::TreeItem
            | Role::ComboBox
            | Role::SplitButton
    )
}

/// A place on screen that matches a query (Python `(cx, cy, source, label)`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cand {
    pub x: i32,
    pub y: i32,
    pub source: &'static str,
    pub label: String,
    /// Known to be a control (an accessibility button, link, menu item, ...). OCR and document-text
    /// hits are never known to be.
    pub actionable: bool,
    /// Known to be a text field.
    pub editable: bool,
    /// Known to belong to a browser's own tab strip, toolbar or bookmarks bar, not to the page.
    pub chrome: bool,
}

/// A label or query as the words it carries: case folded, whitespace runs as one space, a trailing
/// colon or full stop dropped. "Check All" and "check  all:" are the same words.
pub(crate) fn words_of(s: &str) -> String {
    let t = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    t.trim_end_matches([':', '.']).trim_end().to_string()
}

/// Which candidates a click_text with no `nth` may choose between. The rules narrow the list one
/// after the other, and a rule that would leave nothing is skipped:
///
/// 1. When the click is meant to type (`typing`), a text field beats everything.
/// 2. A label that is exactly the words asked for (case, spacing, a trailing colon ignored) beats one
///    that only contains them ("Save" is not "Save as type:"; "OK" is not "Bookmark this tab").
/// 3. A control (button, link, field, checkbox, radio, menu item) beats plain text.
/// 4. The page beats the browser's own tab strip, toolbar and bookmarks bar.
///
/// Earlier history: 2026-10-30 a common word matched body text and a link and click_text refused;
/// "Check All" matched an instruction sentence and the real link. 2026-11-09 a small local model hit
/// "Save" on "Save as type:", "OK" on the bookmark star, and "Full name" on a caption instead of the
/// field. Several candidates left after all four rules stay ambiguous. Indexes into `cands`, so the
/// numbers `nth` takes stay the same.
pub(crate) fn click_choices(cands: &[Cand], query: &str, typing: bool) -> Vec<usize> {
    let q = words_of(query);
    let mut idx: Vec<usize> = (0..cands.len()).collect();
    let mut narrow = |keep: &dyn Fn(&Cand) -> bool| {
        let kept: Vec<usize> = idx.iter().copied().filter(|&i| keep(&cands[i])).collect();
        if !kept.is_empty() {
            idx = kept;
        }
    };
    if typing {
        narrow(&|c| c.editable);
    }
    narrow(&|c| words_of(&c.label) == q);
    narrow(&|c| c.actionable || c.editable);
    narrow(&|c| !c.chrome);
    idx
}

/// Drop a candidate with the same label at the same spot as an earlier one. 2026-10-28 Mac stress
/// test: Safari's one "Learn more" link came back twice at [512, 458] (the link and its own text), and
/// click_text refused it as ambiguous.
pub(crate) fn one_per_spot(cands: Vec<Cand>) -> Vec<Cand> {
    let mut kept: Vec<Cand> = Vec::with_capacity(cands.len());
    for c in cands {
        let dup = kept.iter().any(|k| {
            (k.x - c.x).abs() <= 4
                && (k.y - c.y).abs() <= 4
                && k.label.eq_ignore_ascii_case(&c.label)
        });
        if !dup {
            kept.push(c);
        }
    }
    kept
}

/// The matches in `now` that were not already in `before`: a label seen at about the same spot at the
/// start of a `wait_for_text new_only` wait is old. A match that moved more than a few lines is new.
pub(crate) fn new_since(before: &[Cand], now: Vec<Cand>) -> Vec<Cand> {
    now.into_iter()
        .filter(|c| {
            !before.iter().any(|b| {
                (b.x - c.x).abs() <= 24
                    && (b.y - c.y).abs() <= 24
                    && b.label.eq_ignore_ascii_case(&c.label)
            })
        })
        .collect()
}

/// One line of a zoom's text: `(cy, cx, height, label)`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RowItem {
    pub cy: f64,
    pub cx: f64,
    pub h: f64,
    pub label: String,
}

/// What [`Ctx::page_elements`] read.
pub(crate) struct PageElems {
    /// The named elements.
    pub elems: Vec<UiaElem>,
    /// The read ran out of time or items: what is missing from it may still be there.
    pub partial: bool,
    /// A web page, and where it is shown (the browser's tabs and toolbar lie outside).
    pub web: Option<Option<Rect>>,
}

fn keep(e: &Element, chrome: bool, out: &mut Vec<UiaElem>) {
    let name = e.name.trim();
    let Some(rect) = e.rect.filter(|r| !r.is_empty()) else {
        return;
    };
    if name.is_empty() {
        return;
    }
    out.push(UiaElem {
        name: name.to_string(),
        rect,
        value: e.value.clone(),
        has_value: e.value.is_some() || e.affordances.contains(&crate::backend::Affordance::Value),
        actionable: is_actionable(&e.role),
        editable: e.role == Role::Edit,
        chrome,
        offscreen: e.offscreen,
        disabled: !e.enabled,
    });
}

/// OCR swaps these; a code copied off the screen needs a second look at them.
fn lookalike_group(ch: char) -> Option<&'static str> {
    Some(match ch {
        'I' | 'l' | '1' | '|' => "I/l/1",
        'O' | '0' => "O/0",
        'S' | '5' => "S/5",
        'B' | '8' => "B/8",
        _ => return None,
    })
}

static CODE_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[A-Za-z0-9|]+(?:-[A-Za-z0-9|]+)*").expect("CODE_TOKEN"));

/// A caution line naming code-like words (letters mixed with digits, or long all-capitals) whose
/// characters OCR commonly confuses, or "" when there are none. Only for OCR output: UIA text is exact.
/// Python `_lookalike_note`.
pub(crate) fn lookalike_note(texts: &[String]) -> String {
    let mut flagged: Vec<(String, Vec<&'static str>)> = Vec::new();
    for t in texts {
        for m in CODE_TOKEN.find_iter(t) {
            let tok = m.as_str();
            let bare: String = tok.chars().filter(|c| *c != '-').collect();
            if bare.chars().count() < 4 {
                continue;
            }
            let has_digit = bare.chars().any(|c| c.is_ascii_digit());
            let has_alpha = bare.chars().any(|c| c.is_alphabetic());
            let mut groups: Vec<&'static str> = bare.chars().filter_map(lookalike_group).collect();
            groups.sort_unstable();
            groups.dedup();
            let caps = bare.chars().any(|c| c.is_alphabetic())
                && !bare.chars().any(|c| c.is_lowercase())
                && bare.chars().count() >= 5
                && bare
                    .chars()
                    .filter(|c| lookalike_group(*c).is_some())
                    .count()
                    >= 2;
            if !groups.is_empty()
                && ((has_digit && has_alpha) || caps)
                && !flagged.iter().any(|(seen, _)| seen == tok)
            {
                flagged.push((tok.to_string(), groups));
            }
        }
    }
    if flagged.is_empty() {
        return String::new();
    }
    let parts = flagged
        .iter()
        .take(6)
        .map(|(tok, g)| format!("{tok} ({})", g.join(", ")))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        "\nOCR caution: these code-like words hold characters OCR often swaps: {parts}. Before \
         copying one, zoom a tight box around just that word (it renders larger) and compare; if the \
         reads disagree, say which characters are uncertain."
    )
}

/// Total size of the blocks `difflib.SequenceMatcher(None, a, b, autojunk=False)` finds: the longest
/// common block, then the same on each side of it.
fn matching_chars(a: &[char], b: &[char]) -> usize {
    fn longest(
        a: &[char],
        b: &[char],
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let (mut besti, mut bestj, mut bestsize) = (alo, blo, 0usize);
        let mut prev = vec![0usize; bhi - blo + 1];
        for (i, ca) in a.iter().enumerate().take(ahi).skip(alo) {
            let mut cur = vec![0usize; bhi - blo + 1];
            for (j, cb) in b.iter().enumerate().take(bhi).skip(blo) {
                if ca == cb {
                    let k = prev[j - blo] + 1;
                    cur[j - blo + 1] = k;
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            prev = cur;
        }
        (besti, bestj, bestsize)
    }
    fn total(a: &[char], b: &[char], alo: usize, ahi: usize, blo: usize, bhi: usize) -> usize {
        if alo >= ahi || blo >= bhi {
            return 0;
        }
        let (i, j, k) = longest(a, b, alo, ahi, blo, bhi);
        if k == 0 {
            return 0;
        }
        k + total(a, b, alo, i, blo, j) + total(a, b, i + k, ahi, j + k, bhi)
    }
    total(a, b, 0, a.len(), 0, b.len())
}

/// Does the exact line contain (most of) what OCR read, in order? Guards against `RangeFromPoint`
/// landing on a neighbouring line. Python `_same_line`.
pub(crate) fn same_line(ocr: &str, exact: &str) -> bool {
    let a: Vec<char> = ocr.to_lowercase().trim().chars().collect();
    let b: Vec<char> = exact.to_lowercase().chars().collect();
    if a.is_empty() {
        return false;
    }
    matching_chars(&a, &b) as f64 / a.len() as f64 >= 0.7
}

/// Items in reading order, one screen row per line. OCR (and a UIA tree walk) can return a table
/// column by column, so a list of names came back before its dates and a model paired "echo" with the
/// wrong date (2026-09-21 eval). Python `_group_into_rows`.
pub(crate) fn group_into_rows(items: &[RowItem]) -> Vec<String> {
    if items.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<&RowItem> = items.iter().collect();
    sorted.sort_by(|a, b| {
        a.cy.partial_cmp(&b.cy)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.cx.partial_cmp(&b.cx).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.h.partial_cmp(&b.h).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.label.cmp(&b.label))
    });
    let mut table: Vec<Vec<&RowItem>> = Vec::new();
    let mut row: Vec<&RowItem> = vec![sorted[0]];
    for it in &sorted[1..] {
        let last = row.last().copied().unwrap_or(sorted[0]);
        if (it.cy - last.cy).abs() < 0.6 * last.h.max(8.0) {
            row.push(it);
        } else {
            table.push(std::mem::replace(&mut row, vec![it]));
        }
    }
    table.push(row);
    table
        .into_iter()
        .map(|mut r| {
            r.sort_by(|a, b| a.cx.partial_cmp(&b.cx).unwrap_or(std::cmp::Ordering::Equal));
            r.iter()
                .map(|t| t.label.as_str())
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect()
}

impl Ctx<'_> {
    /// `[x, y]` of a screen point in the model's coordinates, as it prints (Python
    /// `from_screen(x, y)` inside an f-string).
    pub(crate) fn pt(&self, x: i32, y: i32) -> String {
        // the frame of the last picture: what the model reads coordinates in
        let [a, b] = self.read_scale().from_screen(x, y);
        format!("[{a}, {b}]")
    }

    // ------------------------------------------------------------------ accessibility names

    /// Every named UI Automation element under `window` as (name, bounds), time-boxed so a huge tree
    /// (a browser, a dense dialog) cannot stall a click. UIA runs before OCR for ordinary controls,
    /// which it names and locates exactly; OCR stays as the fallback for canvas-drawn text (games,
    /// custom-rendered UI) that exposes nothing to the tree. Python `_uia_elements`.
    pub(crate) fn uia_elements(
        &self,
        window: Option<WindowRef>,
        max_s: Option<f64>,
    ) -> Vec<UiaElem> {
        self.uia_elements_counted(window, max_s).0
    }

    /// Named elements of `window` INCLUDING those scrolled out of view. A normal read on Windows asks
    /// UIA for on-screen elements only, so a "Load more" button below the visible page is not in it
    /// (round 1c, live load-more run 2026-12-07). Slower than [`Self::uia_elements`]; only for
    /// "is it there at all" questions.
    pub(crate) fn uia_elements_all(&self, window: Option<WindowRef>) -> Vec<UiaElem> {
        let Some(w) = window else {
            return Vec::new();
        };
        let limits = TreeLimits {
            filter: crate::backend::ElementFilter::All,
            ..TreeLimits::named(secs(self.cfg().uia_time_box_s()))
        };
        let Ok(tree) = self.be().element_tree(w, &limits) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        keep(&tree.root, false, &mut out);
        let page = tree.web_items.unwrap_or(usize::MAX);
        for (i, e) in tree.root.children.iter().enumerate() {
            keep(e, i >= page, &mut out);
        }
        if !self.text_allowed(w) {
            return Vec::new();
        }
        out
    }

    /// What stands beside each of `spots` in its own row: the nearest other name there that no other
    /// spot has in its row too, "" when there is none. 2026-12-18: "2 matches for 'Unload',
    /// ambiguous" gave two places and nothing to tell them apart by; a model had to look again to
    /// learn which row was the wolf's. The row is what a person goes by, and `near` takes it.
    pub(crate) fn beside(&self, spots: &[Point]) -> Vec<String> {
        const LONGEST: usize = 40;
        // one row: as `near` judges it
        const ROW: i32 = 12;
        let none = vec![String::new(); spots.len()];
        let Some(root) = self.read_root() else {
            return none;
        };
        if !self.text_allowed(root)
            || self.check_allowed(root).is_err()
            || self.check_not_protected(root).is_err()
            || self.refuse_host(root).is_err()
        {
            return none;
        }
        let (elems, _) = self.uia_elements_counted(Some(root), None);
        let mut set: Option<hidden::HiddenSet> = None;
        // per spot: the names of its row, nearest first
        let mut rows: Vec<Vec<(i32, String)>> = vec![Vec::new(); spots.len()];
        for e in elems {
            let name = e.name.trim();
            let c = e.rect.center();
            if e.chrome || e.offscreen || name.is_empty() || name.chars().count() > LONGEST {
                continue;
            }
            for (row, p) in rows.iter_mut().zip(spots) {
                // not the thing itself, nor a box around it
                if (c.y - p.y).abs() > ROW || e.rect.contains(*p) {
                    continue;
                }
                let hides = set
                    .get_or_insert_with(|| self.hidden_set(root))
                    .hides(name, Some(e.rect))
                    .is_some();
                if !hides {
                    row.push(((c.x - p.x).abs(), name.to_string()));
                }
            }
        }
        for row in &mut rows {
            row.sort();
        }
        let shared = |i: usize, name: &str| {
            rows.iter()
                .enumerate()
                .any(|(j, r)| j != i && r.iter().any(|(_, n)| n.eq_ignore_ascii_case(name)))
        };
        (0..rows.len())
            .map(|i| {
                rows[i]
                    .iter()
                    .find(|(_, n)| !shared(i, n))
                    .map(|(_, n)| n.clone())
                    .unwrap_or_default()
            })
            .collect()
    }

    /// The names in view that come closest to words nothing matched, as the end of a sentence, or "".
    /// 2026-12-18: a model named a button after what it saw in the picture ('Emoji 🚙' where the page
    /// had 🚕 and 🚗), was told only that nothing matched, guessed again and lost 2 s a guess. The
    /// names a click can use are on the page; a miss hands them over.
    pub(crate) fn closest_names(&self, query: &str) -> String {
        const SHOWN: usize = 12;
        const LONGEST: usize = 60;
        let q = query.trim().to_lowercase();
        let Some(root) = self.read_root() else {
            return String::new();
        };
        let words: Vec<&str> = q.split_whitespace().filter(|w| weighs(w)).collect();
        // the same three questions every other reply that quotes a window's text asks first
        if q.is_empty()
            || !self.text_allowed(root)
            || self.check_allowed(root).is_err()
            || self.check_not_protected(root).is_err()
            || self.refuse_host(root).is_err()
        {
            return String::new();
        }
        let (elems, _) = self.uia_elements_counted(Some(root), None);
        let mut set: Option<hidden::HiddenSet> = None;
        let mut seen = std::collections::HashSet::new();
        // (words shared, something to press, name), in the page's order
        let mut close: Vec<(usize, bool, String)> = Vec::new();
        for e in elems {
            let name = e.name.trim();
            let c = e.rect.center();
            if e.chrome
                || e.offscreen
                || name.is_empty()
                || name.chars().count() > LONGEST
                || !self.in_view(f64::from(c.x), f64::from(c.y))
            {
                continue;
            }
            let low = name.to_lowercase();
            let shared = words
                .iter()
                .filter(|w| low.split_whitespace().any(|n| n == **w))
                .count();
            // a name one slip away is the one that was meant, before any that share a word
            let slip = one_slip(&q, &low);
            if shared == 0 && !slip {
                continue;
            }
            let shared = shared + if slip { words.len() + 1 } else { 0 };
            let hides = set
                .get_or_insert_with(|| self.hidden_set(root))
                .hides(name, Some(e.rect))
                .is_some();
            if hides || !seen.insert(low) {
                continue;
            }
            close.push((shared, e.actionable, name.to_string()));
        }
        if close.is_empty() {
            return String::new();
        }
        close.sort_by_key(|c| std::cmp::Reverse((c.0, c.1)));
        let more = match close.len().saturating_sub(SHOWN) {
            0 => String::new(),
            n => format!(" (+{n} more)"),
        };
        let shown: Vec<String> = close.iter().take(SHOWN).map(|c| py_repr(&c.2)).collect();
        // names a page chose: between marks, like every other text from the screen
        let names = format!("Closest names on the page: {}{more}", shown.join(", "));
        format!(".\n{}", crate::redact::screen_quote(&names))
    }

    /// How the page's elements that match `query` sit: (matches in the whole tree, of those off
    /// screen or outside the window). Browser chrome is not counted.
    pub(crate) fn match_census(&self, query: &str) -> (usize, usize) {
        let q = query.trim().to_lowercase();
        let Some(root) = self.read_root() else {
            return (0, 0);
        };
        let win = self.capture_rect(root);
        let hits: Vec<UiaElem> = self
            .uia_elements_all(Some(root))
            .into_iter()
            .filter(|e| !e.chrome && !q.is_empty() && e.name.to_lowercase().contains(&q))
            .collect();
        let off = hits
            .iter()
            .filter(|e| e.offscreen || win.is_some_and(|w| !w.contains(e.rect.center())))
            .count();
        (hits.len(), off)
    }

    /// A fingerprint of the front window, to tell whether a click changed the page: the on-screen
    /// element names and boxes, plus the page's whole document text. Round 1d (live load-more run
    /// 2026-12-07): with on-screen elements only, the last "Load more" click (10 items appended below
    /// the fold, the button turned "No more") looked like no change, and the repeat waited 4 s for
    /// nothing. Appended content always changes the document text.
    pub(crate) fn page_signature(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let root = self.read_root();
        for e in self.uia_elements(root, None) {
            e.name.hash(&mut h);
            (e.rect.left, e.rect.top, e.rect.right, e.rect.bottom).hash(&mut h);
        }
        if let Some(r) = root.filter(|r| self.text_allowed(*r)) {
            self.doc_text_uia(r).hash(&mut h);
        }
        h.finish()
    }

    /// The named elements of `window`'s page for a look that repeats (see `reflex`): the browser's own
    /// tabs, toolbar and title left out, whether the read was cut short, and whether it is a web
    /// page. `None` when the window did not answer or may not be read.
    pub(crate) fn page_elements(&self, window: WindowRef) -> Option<PageElems> {
        if !self.text_allowed(window) {
            return None;
        }
        let limits = TreeLimits::named(secs(self.cfg().uia_time_box_s()));
        let tree = self.be().element_tree(window, &limits).ok()?;
        let mut out = Vec::new();
        if tree.web_items.is_none() {
            keep(&tree.root, false, &mut out);
        }
        let page = tree.web_items.unwrap_or(usize::MAX);
        let mut web = None;
        for e in tree.root.children.iter().take(page) {
            // a page's own element carries its title, which is on the tab and not on the page
            if tree.web_items.is_some() && e.role == Role::Document {
                web = web.or(e.rect);
                continue;
            }
            keep(e, false, &mut out);
        }
        Some(PageElems {
            elems: out,
            partial: tree.truncated,
            web: tree
                .web_items
                .map(|_| web.or_else(|| self.info(window).map(|i| i.rect))),
        })
    }

    /// [`Self::uia_elements`] and how many named elements were left out because the window belongs to
    /// an app outside `only_apps` (the taskbar included). Those names never leave this function: the
    /// tree is read only to count them. Defect 3, 2026-12-06.
    pub(crate) fn uia_elements_counted(
        &self,
        window: Option<WindowRef>,
        max_s: Option<f64>,
    ) -> (Vec<UiaElem>, usize) {
        let Some(w) = window else {
            return (Vec::new(), 0);
        };
        let budget = max_s.unwrap_or_else(|| self.cfg().uia_time_box_s());
        let Ok(tree) = self.be().element_tree(w, &TreeLimits::named(secs(budget))) else {
            return (Vec::new(), 0);
        };
        self.o.no_page_seen.store(
            tree.web_items.is_none(),
            std::sync::atomic::Ordering::Relaxed,
        );
        let mut out = Vec::new();
        keep(&tree.root, false, &mut out);
        // the page's items come first; what follows is the browser's own tabs, toolbar and bookmarks
        let page = tree.web_items.unwrap_or(usize::MAX);
        for (i, e) in tree.root.children.iter().enumerate() {
            keep(e, i >= page, &mut out);
        }
        if !self.text_allowed(w) {
            return (Vec::new(), out.len());
        }
        (out, 0)
    }

    /// The line that says text was kept out of a reply because its window is outside `only_apps`.
    pub(crate) fn left_out_note(&self, n: usize) -> String {
        if n == 0 {
            String::new()
        } else {
            format!("\n({n} text items from windows of apps outside only_apps left out)")
        }
    }

    // ------------------------------------------------------------------ context menus

    /// Visible top-level popup windows that can hold a menu. One cheap enumeration, safe to poll.
    pub(crate) fn popup_menus(&self) -> Vec<WindowRef> {
        self.be().popup_menus().unwrap_or_default()
    }

    /// Items of an open context menu, via UIA, polling up to `wait_s` for one to appear. Windows draws
    /// a right-click menu as its own top-level popup (not a child of the app's window), so this looks
    /// at popup windows, then the desktop's direct children.
    ///
    /// 2026-09-21: after right_click a model always had to zoom and read menu labels off the picture.
    /// The file menu in Explorer came back with no items at all, because this read once, immediately
    /// after the click, before a menu with shell extensions had appeared. Python `_menu_items`.
    pub(crate) fn menu_items(&self, wait_s: f64, max_s: f64) -> Vec<MenuItem> {
        let end = self.now() + wait_s.max(0.0);
        loop {
            if self.check_cancelled().is_err() {
                return Vec::new();
            }
            let items = self.menu_items_once(max_s);
            if !items.is_empty() || self.now() >= end {
                return items;
            }
            self.sleep(0.08);
        }
    }

    pub(crate) fn menu_items_once(&self, max_s: f64) -> Vec<MenuItem> {
        self.be().menu_items(secs(max_s)).unwrap_or_default()
    }

    /// Poll for a popup-menu window for up to `wait_s`. One window enumeration, cheap, unlike a UIA
    /// read of a menu. Python `_wait_popup`.
    pub(crate) fn wait_popup(&self, wait_s: f64, step_s: f64) -> bool {
        let end = self.now() + wait_s;
        loop {
            if self.check_cancelled().is_err() {
                return false;
            }
            if !self.popup_menus().is_empty() {
                return true;
            }
            if self.now() >= end {
                return false;
            }
            self.sleep(step_s);
        }
    }

    /// Items of the menu a right_click opened, without paying for a menu that never came.
    ///
    /// 2026-10-08 (speed fix W5): right_click used to wait a full second for items even when no menu
    /// opened (a right-click on a game surface or a blank canvas). Now it waits about 200 ms for a
    /// popup window; if one shows up it keeps the old behaviour (Explorer's file menu builds its
    /// shell-extension items first, so read with up to 1 s of patience). If none shows up, one quick
    /// UIA look at the desktop's top-level children still catches a menu drawn in a window whose class
    /// is not popup-like (Chromium and Electron draw theirs as plain top-level windows). Python
    /// `_right_click_menu_items`.
    pub(crate) fn right_click_menu_items(&self) -> Vec<MenuItem> {
        if self.wait_popup(0.2, 0.03) {
            self.menu_items(1.0, 0.4)
        } else {
            self.menu_items_once(0.1)
        }
    }

    /// `Open @[x, y], Copy @[x, y], ...` with click points in the model's coordinates.
    pub(crate) fn menu_note(&self, items: &[MenuItem]) -> String {
        items
            .iter()
            .take(24)
            .map(|m| {
                let name = m.name.replace('\t', " ");
                let r = m.rect;
                if r.right > r.left && r.bottom > r.top {
                    let c = r.center();
                    format!("{name} @{}", self.pt(c.x, c.y))
                } else {
                    name
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    // ------------------------------------------------------------------ locating text

    /// Every on-screen candidate for `query`: the open context menu first (it is on top of everything
    /// and is what a person reads first; it is its own window, so the foreground-window walk never
    /// sees it), then UIA element names in the foreground window, then OCR words if UIA found
    /// nothing. Python `_locate_text`.
    pub(crate) fn locate_text(&self, query: &str) -> StepResult<Vec<Cand>> {
        self.locate_text_for(query, false)
    }

    /// [`Self::locate_text`]. With `typing` (the click is the first half of a click-then-type), a
    /// caption that is plain text and sits just before a text field stands for that field too.
    pub(crate) fn locate_text_for(&self, query: &str, typing: bool) -> StepResult<Vec<Cand>> {
        self.locate_text_inner(query, typing, false)
    }

    /// [`Self::locate_text_for`]. With `skip_offscreen` an element the platform reports as scrolled
    /// out of view is not a match (a click on its recorded spot would land on something else).
    fn locate_text_inner(
        &self,
        query: &str,
        typing: bool,
        skip_offscreen: bool,
    ) -> StepResult<Vec<Cand>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        if !self.popup_menus().is_empty() {
            let items: Vec<MenuItem> = self
                .menu_items(0.0, 0.3)
                .into_iter()
                .filter(|m| m.rect.right > m.rect.left && m.rect.bottom > m.rect.top)
                .collect();
            // a classic item reads "Undo Rename<TAB>Ctrl+Z": the label is the part before the tab
            let mut hits: Vec<&MenuItem> = items
                .iter()
                .filter(|m| {
                    m.name
                        .split('\t')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase()
                        == q
                })
                .collect();
            if hits.is_empty() {
                hits = items
                    .iter()
                    .filter(|m| m.name.to_lowercase().contains(&q))
                    .collect();
            }
            let cands: Vec<Cand> = hits
                .iter()
                .map(|m| {
                    let c = m.rect.center();
                    Cand {
                        x: c.x,
                        y: c.y,
                        source: "menu",
                        label: m.name.clone(),
                        actionable: true,
                        editable: false,
                        chrome: false,
                    }
                })
                .collect();
            if !cands.is_empty() {
                return Ok(cands);
            }
        }
        let elems = self.uia_elements(self.read_root(), None);
        let visible = |e: &UiaElem| {
            let c = e.rect.center();
            // scoped: the title bar is not in view
            self.in_view(f64::from(c.x), f64::from(c.y)) && !(skip_offscreen && e.offscreen)
        };
        let cand_of = |e: &UiaElem| {
            let c = e.rect.center();
            Cand {
                x: c.x,
                y: c.y,
                source: "uia",
                label: e.name.clone(),
                actionable: e.actionable,
                editable: e.editable,
                chrome: e.chrome,
            }
        };
        let mut cands: Vec<Cand> = elems
            .iter()
            .filter(|e| e.name.to_lowercase().contains(&q))
            .filter(|e| visible(e))
            .map(cand_of)
            .collect();
        if typing {
            // a caption labels the next field in the tree ("Full name" above an edit named by its
            // placeholder): the field is what a person types into
            for (i, e) in elems.iter().enumerate() {
                if e.editable || !e.name.to_lowercase().contains(&q) || !visible(e) {
                    continue;
                }
                if let Some(f) = elems
                    .iter()
                    .skip(i + 1)
                    .take(3)
                    .find(|f| f.editable && visible(f))
                {
                    let c = cand_of(f);
                    if !cands.contains(&c) {
                        cands.push(Cand {
                            // the caption's words, so the field is as exact as the caption was
                            label: e.name.clone(),
                            ..c
                        });
                    }
                }
            }
        }
        let cands = one_per_spot(cands);
        if !cands.is_empty() {
            return Ok(cands);
        }
        // 2026-10-11 (macOS TextEdit): find_text saw "2nd line" in the document text while
        // wait_for_text and replace_word, OCR word by word, never matched a two-word phrase.
        // Use the same document text first, keeping only matches that are on screen.
        let cands: Vec<Cand> = self
            .doc_text_hits(query.trim(), 6)
            .into_iter()
            .filter(|h| self.visible_box(h.match_rect))
            .map(|h| {
                let c = h.match_rect.unwrap_or_default().center();
                Cand {
                    x: c.x,
                    y: c.y,
                    source: "uia",
                    label: query.trim().to_string(),
                    actionable: false,
                    editable: false,
                    chrome: false,
                }
            })
            .collect();
        if !cands.is_empty() {
            return Ok(cands);
        }
        Ok(self.ocr_cands(&q))
    }

    /// The OCR matches for `q` (lowercase, trimmed) on the whole display.
    pub(crate) fn ocr_cands(&self, q: &str) -> Vec<Cand> {
        ocr_cands_in(self.ocr_display().as_ref(), q)
    }

    /// The whole display read once: where the picture starts, its scale, and what OCR found.
    /// `None` when OCR is off or fails.
    pub(crate) fn ocr_display(&self) -> Option<OcrRead> {
        if self.o.uia_only.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let img = self.grab(self.display_rect()).ok()?;
        let result = self.be().ocr(&img).ok()?;
        Some(OcrRead {
            origin: img.origin(),
            scale: img.scale(),
            result,
        })
    }

    /// [`Self::locate_text`] for a click. When the accessibility tree has the words only inside longer
    /// text (an instruction sentence) and no control or exact label, the real control may be drawn
    /// rather than exposed to accessibility, so OCR is asked too and its exact-label lines join the
    /// list, after the tree's matches. 2026-10-30: "Check All" was clicked as the sentence around it.
    pub(crate) fn locate_click_text(&self, query: &str) -> StepResult<Vec<Cand>> {
        let typing = self.o.types_next.load(std::sync::atomic::Ordering::Relaxed);
        let mut cands = self.locate_text_inner(query, typing, true)?;
        let q = words_of(query);
        let settled = cands
            .iter()
            .any(|c| c.actionable || c.editable || words_of(&c.label) == q);
        if cands.is_empty() || settled || cands.iter().any(|c| c.source != "uia") {
            return Ok(cands);
        }
        for extra in self.ocr_cands(query.trim().to_lowercase().as_str()) {
            if words_of(&extra.label) == q {
                cands.push(extra);
            }
        }
        Ok(cands)
    }

    /// The line or element text each match of `query` sits in (up to [`QUOTE_LINES`], whitespace
    /// collapsed, each cut to [`QUOTE_CHARS`] characters), so `wait_for_text` can say what it found.
    /// A match that is only the query's own words adds nothing and is left out. Text a person cannot
    /// see (the hidden-text judgement of `read_text`) is not quoted; the second value counts it.
    pub(crate) fn matched_lines(&self, query: &str, cands: &[Cand]) -> (Vec<String>, usize) {
        let want = hidden::norm(query);
        let mut lines: Vec<String> = Vec::new();
        let mut from_document = false;
        for c in cands {
            let label = c.label.split_whitespace().collect::<Vec<_>>().join(" ");
            // a document hit carries only the query as its label: the document has the whole line
            if c.source == "uia" && hidden::norm(&label) == want && !from_document {
                from_document = true;
                for h in self.doc_text_hits(query.trim(), QUOTE_LINES) {
                    lines.push(h.line.split_whitespace().collect::<Vec<_>>().join(" "));
                }
            }
            if !label.is_empty() {
                lines.push(label);
            }
        }
        let mut seen = std::collections::HashSet::new();
        lines.retain(|l| seen.insert(hidden::norm(l)));
        // a bare copy of the query is no answer when a longer line holds it
        if lines.iter().all(|l| hidden::norm(l) == want) {
            return (Vec::new(), 0);
        }
        lines.retain(|l| hidden::norm(l) != want);
        let mut removed = 0;
        if let Some(root) = self.read_root() {
            let set = self.hidden_set(root);
            let before = lines.len();
            lines.retain(|l| set.hides(l, None).is_none());
            removed = before - lines.len();
        }
        lines.truncate(QUOTE_LINES);
        let terms = vec![query.trim().to_string()];
        let cut = |l: String| -> String { crate::textutil::around_match(&l, &terms, QUOTE_CHARS) };
        (lines.into_iter().map(cut).collect(), removed)
    }

    /// Which way to scroll to bring `query` into view, when the accessibility tree (or the
    /// document's own text) has it but it is not on screen: an element flagged off screen or
    /// outside the window's box, a document hit with no box. `None` when nothing says it exists.
    pub(crate) fn offscreen_direction(&self, query: &str) -> Option<ScrollDirection> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return None;
        }
        let root = self.read_root()?;
        let win = self.capture_rect(root)?;
        // the whole tree: a normal Windows read holds on-screen elements only (round 1c)
        for e in self.uia_elements_all(Some(root)) {
            if e.chrome || !e.name.to_lowercase().contains(&q) {
                continue;
            }
            let c = e.rect.center();
            if c.y >= win.bottom {
                return Some(ScrollDirection::Down);
            }
            if c.y < win.top {
                return Some(ScrollDirection::Up);
            }
            if e.offscreen || !win.contains(c) {
                return Some(ScrollDirection::Down);
            }
        }
        self.doc_text_hits(query.trim(), 3)
            .iter()
            .any(|h| h.match_rect.is_none())
            .then_some(ScrollDirection::Down)
    }

    /// Ask the thing named `query`, which is in the page but out of view, to come into view, by
    /// the accessibility layer: its own container scrolls, whichever one that is. No wheel and no
    /// pointer. True when it was asked and took it; the caller looks for it again.
    ///
    /// 2026-12-18: a button inside a box that scrolls on its own (a list in a side panel, a table
    /// body, a row of cards that scrolls sideways) was never reached: the wheel turns over the
    /// middle of the window, which scrolls the page or nothing, and after 6 steps the answer was
    /// "it exists but stayed off screen". 0 of 6 runs, up and down or sideways.
    pub(crate) fn bring_into_view(&self, query: &str) -> StepResult<bool> {
        let q = query.trim().to_lowercase();
        let Some(root) = self.read_root() else {
            return Ok(false);
        };
        if q.is_empty()
            || self.o.read_only
            || !self.text_allowed(root)
            || self.check_allowed(root).is_err()
            || self.check_not_protected(root).is_err()
            || self.refuse_host(root).is_err()
        {
            return Ok(false);
        }
        let limits = TreeLimits {
            filter: crate::backend::ElementFilter::All,
            ..TreeLimits::named(secs(self.cfg().uia_time_box_s()))
        };
        let Ok(tree) = self.be().element_tree(root, &limits) else {
            return Ok(false);
        };
        let win = self.capture_rect(root);
        let page = tree.web_items.unwrap_or(usize::MAX);
        let words = words_of(query);
        // the exact words before a longer name that holds them, a control before plain text
        let best = tree
            .root
            .children
            .iter()
            .take(page)
            .filter(|e| e.name.to_lowercase().contains(&q))
            .filter(|e| {
                e.offscreen
                    || e.rect
                        .is_none_or(|r| win.is_some_and(|w| !w.contains(r.center())))
            })
            .min_by_key(|e| (words_of(&e.name) != words, !is_actionable(&e.role)));
        let Some(e) = best else {
            return Ok(false);
        };
        self.input_guard()?;
        self.check_cancelled()?;
        if !matches!(
            self.be()
                .perform(&e.id, crate::backend::ElementAction::Show),
            Ok(true)
        ) {
            return Ok(false);
        }
        self.settle(Some(0.5), 0.1, 2)?;
        Ok(true)
    }

    /// Scroll the window in front with real wheel steps until `query` is on screen, at most
    /// [`SCROLL_STEPS`] steps of [`SCROLL_NOTCHES`] notches, looking again after each. Returns the
    /// matches and the steps taken. The wheel turns over the window's centre, never outside it.
    pub(crate) fn scroll_to_text(
        &self,
        query: &str,
        dir: ScrollDirection,
    ) -> StepResult<(Vec<Cand>, u32)> {
        let Some(win) = self.read_root().and_then(|r| self.capture_rect(r)) else {
            return Ok((Vec::new(), 0));
        };
        let p = win.center();
        self.host_at(p)?;
        for step in 1..=SCROLL_STEPS {
            self.check_cancelled()?;
            self.be()
                .mouse_scroll(p, dir, SCROLL_NOTCHES, &|| self.pointer_guard(p))?;
            self.settle(Some(0.5), 0.1, 2)?;
            let cands = self.locate_click_text(query)?;
            if !cands.is_empty() {
                return Ok((cands, step));
            }
        }
        Ok((Vec::new(), SCROLL_STEPS))
    }

    /// Where the open lists of the front window's app are drawn now (the open part of a drop-down).
    pub(crate) fn open_lists(&self) -> Vec<Rect> {
        self.read_root()
            .and_then(|r| self.be().open_lists(r).ok())
            .unwrap_or_default()
    }

    /// Find `query` in a list that is open now but has it out of view, the way a person does: type
    /// its first letters, else page through it with the list's own keys (Page Up until it shows or
    /// the list stops moving, then Page Down), reading the list after each key. Returns the
    /// matches inside the list and what was done; no matches and an empty note when no list is
    /// open or input is not allowed there.
    ///
    /// 2026-12-20 film take: TurboCASH's account list opened scrolled to its last item. The wheel
    /// over it and a drag of its bar did nothing, and Hekaton spent 45 s on that and on clicks at a
    /// spot from an older picture, which twice chose the wrong account. Its keys move it.
    pub(crate) fn seek_in_open_list(&self, query: &str) -> StepResult<(Vec<Cand>, String)> {
        let q = query.trim().to_lowercase();
        let lists = self.open_lists();
        let Some(root) = self.read_root() else {
            return Ok((Vec::new(), String::new()));
        };
        if q.is_empty()
            || lists.is_empty()
            || self.o.read_only
            || !self.text_allowed(root)
            || self.check_allowed(root).is_err()
            || self.check_not_protected(root).is_err()
            || self.refuse_host(root).is_err()
        {
            return Ok((Vec::new(), String::new()));
        }
        // the whole display, not only the list: on a picture as small as a list Windows OCR put
        // each row's box about 11 px low (on screen 2026-12-20: "Account 03" clicked as 04)
        let look = || {
            let read = self.ocr_display();
            let inside = |p: Point| lists.iter().any(|r| r.contains(p));
            let found: Vec<Cand> = ocr_cands_in(read.as_ref(), &q)
                .into_iter()
                .filter(|c| inside(Point::new(c.x, c.y)))
                .map(|c| Cand {
                    source: "open list",
                    ..c
                })
                .collect();
            let shown: Vec<String> = read.as_ref().map_or_else(Vec::new, |r| {
                super::shots::ocr_rows(&r.result, false)
                    .into_iter()
                    .filter(|row| {
                        let c = row.rect.center();
                        inside(Point::new(
                            r.origin.x + (f64::from(c.x) / r.scale) as i32,
                            r.origin.y + (f64::from(c.y) / r.scale) as i32,
                        ))
                    })
                    .map(|row| row.text)
                    .collect()
            });
            (found, shown)
        };
        // a list takes its first letters; a box with a text cursor would take them as text
        let lead: String = query
            .split_whitespace()
            .next()
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(LIST_LEAD_CHARS)
            .collect();
        let editable = self.be().has_caret(Some(root)).unwrap_or(true)
            || matches!(self.be().focused_element(), Ok(Some(e))
                if matches!(e.role, crate::backend::Role::Edit | crate::backend::Role::Document));
        // a list that scrolls smoothly is drawn between rows for a moment: click only where two
        // reads agree (on screen 2026-12-20 a read mid-scroll put the click one row low)
        let steady = |mut found: Vec<Cand>, mut shown: Vec<String>| -> StepResult<Vec<Cand>> {
            for _ in 0..4 {
                self.settle(Some(0.3), 0.05, 2)?;
                let (again, rows) = look();
                let same = rows == shown
                    && again
                        .iter()
                        .map(|c| (c.x, c.y))
                        .eq(found.iter().map(|c| (c.x, c.y)));
                if same || again.is_empty() {
                    return Ok(if again.is_empty() { found } else { again });
                }
                (found, shown) = (again, rows);
            }
            Ok(found)
        };
        let (found, mut last) = look();
        if !found.is_empty() {
            return Ok((steady(found, last)?, "in the open list".into()));
        }
        if !lead.is_empty() && !editable {
            self.input_guard()?;
            self.check_cancelled()?;
            self.type_text(&lead)?;
            self.mark_ours();
            self.settle(Some(0.5), 0.1, 2)?;
            let (found, shown) = look();
            if !found.is_empty() {
                let found = steady(found, shown)?;
                return Ok((found, format!("typed {} in the open list", py_repr(&lead))));
            }
            last = shown;
        }
        let mut pressed = 0;
        for key in ["pageup", "pagedown"] {
            for _ in 0..LIST_PAGES {
                self.input_guard()?;
                self.check_cancelled()?;
                self.send_combo(key, 1)?;
                self.mark_ours();
                pressed += 1;
                self.settle(Some(0.5), 0.1, 2)?;
                let (found, shown) = look();
                if !found.is_empty() {
                    let found = steady(found, shown)?;
                    return Ok((found, format!("{pressed} page keys in the open list")));
                }
                // the list's end: nothing moved
                let still = shown == last;
                last = shown;
                if still {
                    break;
                }
            }
        }
        let typed = if !lead.is_empty() && !editable {
            format!("typed {} and ", py_repr(&lead))
        } else {
            String::new()
        };
        Ok((
            Vec::new(),
            format!(
                "{typed}pressed {pressed} page keys in the open list, which moved its highlight"
            ),
        ))
    }

    /// Verify an action's effect: `expect={"text":.., "gone_text":.., "title":..}`. Any mismatch is a
    /// FAIL, so a batch can stop there instead of building on a wrong screen state. Python
    /// `_check_expect`.
    #[cfg(test)]
    pub(crate) fn check_expect(&self, expect: &serde_json::Value) -> StepResult<String> {
        Ok(match self.check_expect_result(expect)? {
            None => "expect: PASS".into(),
            Some(reason) => format!("expect: FAIL ({reason})"),
        })
    }

    /// The verdict is data: None means pass, Some carries the mismatch reason.
    /// Callers must not recover success or failure by parsing the rendered explanation.
    pub(crate) fn check_expect_result(
        &self,
        expect: &serde_json::Value,
    ) -> StepResult<Option<String>> {
        let Some(map) = expect.as_object() else {
            return Ok(Some(
                "expect must be an object with text/gone_text/title".into(),
            ));
        };
        let pick = |key: &str| -> Option<String> {
            map.get(key)
                .filter(|v| crate::config::truthy(v))
                .map(crate::textutil::py_str)
        };
        let (title, text, gone) = (pick("title"), pick("text"), pick("gone_text"));
        let mut fails: Vec<String> = Vec::new();
        if let Some(t) = &title {
            let cur = self
                .read_root()
                .map(|w| self.title_of(w))
                .unwrap_or_default();
            if !cur.contains(&t.trim().to_lowercase()) {
                fails.push(format!("title is {}, wanted {}", py_repr(&cur), py_repr(t)));
            }
        }
        if let Some(t) = &text
            && self.locate_text(t)?.is_empty()
        {
            fails.push(format!("text {} not found", py_repr(t)));
        }
        if let Some(t) = &gone
            && !self.locate_text(t)?.is_empty()
        {
            fails.push(format!("text {} is still there", py_repr(t)));
        }
        let number = map.contains_key("number");
        if number {
            match self.number_fails(expect) {
                Ok(None) => {}
                Ok(Some(why)) | Err(why) => fails.push(why),
            }
        }
        if title.is_none() && text.is_none() && gone.is_none() && !number {
            return Ok(Some(
                "expect needs at least one of text, gone_text, title".into(),
            ));
        }
        if fails.is_empty() {
            Ok(None)
        } else {
            Ok(Some(fails.join("; ")))
        }
    }

    // ------------------------------------------------------------------ documents

    /// Is the box's centre on the model's screen and inside the foreground window? (`_visible_box`)
    pub(crate) fn visible_box(&self, rect: Option<Rect>) -> bool {
        let Some(r) = rect else {
            return false;
        };
        let (cx, cy) = (
            f64::from(r.left + r.right) / 2.0,
            f64::from(r.top + r.bottom) / 2.0,
        );
        let d = self.display_rect();
        if !(f64::from(d.left) <= cx
            && cx < f64::from(d.left + d.width())
            && f64::from(d.top) <= cy
            && cy < f64::from(d.top + d.height()))
        {
            return false;
        }
        if let Some(info) = self.read_root().and_then(|w| self.info(w))
            && info.rect.right > info.rect.left
        {
            let w = info.rect;
            return f64::from(w.left) <= cx
                && cx < f64::from(w.right)
                && f64::from(w.top) <= cy
                && cy < f64::from(w.bottom);
        }
        true
    }

    /// Round 1h (R1), text view: the numbered controls of the last listing on the same row as a hit
    /// (`; beside it: 9 Button "View"`), so the model can press one without reading again. Empty in
    /// picture view, or when the listing has nothing on that row.
    fn beside_note(&self, top: i32, bottom: i32, hit: &str) -> String {
        if !self.o.no_picture_view {
            return String::new();
        }
        let cy = (top + bottom) / 2;
        let hit = hit.trim().to_lowercase();
        // round 1i: no listing of this window yet in this session (a batch that starts with
        // find_text): take one, so the numbers exist and press(text=N) works on them
        let root = self.read_root();
        if root.is_some() && self.c.element_refs().latest_window() != root {
            let Some(r) = root.filter(|r| {
                self.text_allowed(*r)
                    && self.check_allowed(*r).is_ok()
                    && self.check_not_protected(*r).is_ok()
            }) else {
                return String::new();
            };
            if self
                .do_snapshot(Some(&r.spec()), 60, "", false, false, false)
                .is_err()
            {
                return String::new();
            }
        }
        let beside: Vec<String> = self
            .c
            .element_refs()
            .latest()
            .into_iter()
            .filter(|e| {
                let role = e.native_role.trim_end_matches("Control");
                [
                    "Button",
                    "Link",
                    "Hyperlink",
                    "MenuItem",
                    "TabItem",
                    "CheckBox",
                    "RadioButton",
                    "ComboBox",
                    "Edit",
                ]
                .iter()
                .any(|k| role.ends_with(k))
                    && !e.name.trim().is_empty()
                    && !hit.contains(&e.name.trim().to_lowercase())
                    && e.rect
                        .is_some_and(|r| r.top <= cy && cy < r.bottom.max(r.top + 1))
            })
            .take(3)
            .map(|e| {
                format!(
                    "{} {} {}",
                    e.reference,
                    e.native_role.trim_end_matches("Control"),
                    py_repr(&e.name)
                )
            })
            .collect();
        if beside.is_empty() {
            String::new()
        } else {
            format!("; beside it: {}", beside.join(", "))
        }
    }

    /// Round 1d: `find_text` found nothing on screen, so search the page's whole text (what
    /// `read_text` reads) and answer in the same call. Up to 3 lines, each cut around the match and
    /// marked as not on screen. `Err(true)` when the whole page text was searched and has no
    /// match, `Err(false)` when it could not be read.
    pub(crate) fn page_text_hits_note(
        &self,
        query: &str,
        include_hidden: bool,
    ) -> Result<String, bool> {
        let root = self
            .read_root()
            .filter(|r| self.text_allowed(*r))
            .ok_or(false)?;
        if self.check_allowed(root).is_err() || self.check_not_protected(root).is_err() {
            return Err(false);
        }
        let text = self.doc_text_uia(root);
        if text.trim().is_empty() {
            return Err(false);
        }
        let q = query.trim().to_lowercase();
        let terms = vec![query.trim().to_string()];
        let set = (!include_hidden).then(|| self.hidden_set(root));
        let mut hidden = 0;
        let mut found = Vec::new();
        for ln in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
            let ln = ln.trim();
            if !ln.to_lowercase().contains(&q) {
                continue;
            }
            if set.as_ref().is_some_and(|s| s.hides(ln, None).is_some()) {
                hidden += 1;
                continue;
            }
            found.push(crate::textutil::around_match(ln, &terms, QUOTE_CHARS));
            if found.len() == 3 {
                break;
            }
        }
        if found.is_empty() {
            return Err(true);
        }
        let mut note = format!(
            "nothing on screen matches {}, but the page text has it (not on screen now: scroll to it \
             before clicking):\n{}",
            py_repr(query.trim()),
            found.join("\n")
        );
        if let Some(s) = &set {
            note.push_str(&s.note(hidden, "line"));
        }
        Ok(note)
    }

    /// Every match of `q` (lowercase) in the front window's document text, in order, as the line it
    /// sits on (a line with two matches appears twice). Empty when there is no document text.
    fn match_lines_in_order(&self, q: &str) -> Vec<String> {
        let Some(root) = self.read_root().filter(|r| self.text_allowed(*r)) else {
            return Vec::new();
        };
        let text = self.doc_text_uia(root);
        let mut out = Vec::new();
        for ln in text.replace("\r\n", "\n").split(['\n', '\r']) {
            let ln = ln.trim();
            let n = ln.to_lowercase().matches(q).count();
            out.extend(std::iter::repeat_n(ln.to_string(), n));
        }
        out
    }

    /// The "found N line(s)" note for matches taken straight from a document's text, and a picture
    /// around the first one that is on screen. Python `_doc_find_note`.
    fn doc_find_note(
        &self,
        query: &str,
        hits: &[crate::backend::DocumentHit],
    ) -> (String, Option<String>) {
        let mut lines = Vec::new();
        let mut first: Option<Rect> = None;
        let terms = vec![query.trim().to_string()];
        let q = query.trim().to_lowercase();
        // round 1d: a hit whose line does not hold the query came from the wrong row; take the
        // matching line of the document's own text instead (the i-th match is the i-th hit)
        let mut by_order: Option<Vec<String>> = None;
        for (i, h) in hits.iter().enumerate() {
            let own = if q.is_empty() || h.line.to_lowercase().contains(&q) {
                h.line.clone()
            } else {
                let occ = by_order.get_or_insert_with(|| self.match_lines_in_order(&q));
                occ.get(i)
                    .cloned()
                    .unwrap_or_else(|| query.trim().to_string())
            };
            let text = &crate::textutil::around_match(&own, &terms, QUOTE_CHARS);
            if self.visible_box(h.match_rect) {
                let box_ = h.match_rect.unwrap_or_default();
                let anchor = if self.visible_box(h.line_rect) {
                    h.line_rect.unwrap_or(box_)
                } else {
                    box_
                };
                let ac = anchor.center();
                let bc = box_.center();
                lines.push(format!(
                    "{text} @{}   <- {} itself @{}{}",
                    self.pt(ac.x, ac.y),
                    py_repr(query.trim()),
                    self.pt(bc.x, bc.y),
                    self.beside_note(anchor.top, anchor.bottom, &own)
                ));
                first = first.or(Some(anchor));
            } else {
                lines.push(format!(
                    "{text}   (not on screen now: scroll to it before clicking)"
                ));
            }
        }
        let img = first.and_then(|f| {
            let d = self.display_rect();
            let (w, h) = (f64::from(d.width()), f64::from(d.height()));
            let a = self.scale().from_screen(
                d.left.max(f.left - (0.03 * w) as i32),
                d.top.max(f.top - (0.04 * h) as i32),
            );
            let b = self.scale().from_screen(
                (d.left + d.width() - 1).min(f.left + (0.35 * w) as i32),
                (d.top + d.height() - 1).min(f.bottom + (0.04 * h) as i32),
            );
            self.screenshot_b64(Some([
                f64::from(a[0]),
                f64::from(a[1]),
                f64::from(b[0]),
                f64::from(b[1]),
            ]))
            .ok()
        });
        let note = format!(
            "found {} line(s) with {} (uia text: the document's own characters, exact, including \
             lines scrolled out of view); click points in the last picture's pixels:\n{}",
            hits.len(),
            py_repr(query),
            lines.join("\n")
        );
        (note, img)
    }

    /// Read the whole screen and return every line containing `query`, together with the text on the
    /// same row to its right, each with a click point, plus a zoom image around the first match.
    ///
    /// 2026-09-21 eval: to read "Developer: Mega Crit" off a Wikipedia infobox, a model aimed four
    /// zooms at the wrong height and finally typed its guess "MegaCrit". A person scans for the label
    /// and reads across; this does the same in one step. Python `_find_text`.
    pub(crate) fn find_text(&self, query: &str) -> StepResult<(String, Option<String>)> {
        self.find_text_with(query, false)
    }

    /// [`Self::find_text`]; with `include_hidden` the text a person cannot see (off screen, tiny, no
    /// ink, an image's alt text) is searched too, as before 2026-12-06.
    pub(crate) fn find_text_with(
        &self,
        query: &str,
        include_hidden: bool,
    ) -> StepResult<(String, Option<String>)> {
        let (note, img) = self.find_text_found(query, include_hidden)?;
        if !self.o.no_picture_view {
            return Ok((note, img));
        }
        // round 1i: text view has no picture, so its points are not what to act with
        Ok((
            note.replace(
                "click points in the last picture's pixels",
                "the @ points are for a picture; in text view act with press(text=N) or click_text",
            ),
            img,
        ))
    }

    fn find_text_found(
        &self,
        query: &str,
        include_hidden: bool,
    ) -> StepResult<(String, Option<String>)> {
        const MAX_HITS: usize = 6;
        let d = self.display_rect();
        let (left, top, w) = (d.left, d.top, f64::from(d.width()));
        let h = f64::from(d.height());
        let q = query.trim().to_lowercase();
        let mut doc_hits = if q.is_empty() {
            Vec::new()
        } else {
            self.doc_text_hits(query.trim(), MAX_HITS)
        };
        // judged once, when something matched; the text is kept when it cannot be judged
        let mut judged: Option<super::hidden::HiddenSet> = None;
        let mut removed = 0usize;
        let judge = |judged: &mut Option<super::hidden::HiddenSet>| {
            judged
                .get_or_insert_with(|| {
                    self.read_root()
                        .map(|r| self.hidden_set(r))
                        .unwrap_or_default()
                })
                .clone()
        };
        if !doc_hits.is_empty() && !include_hidden {
            let set = judge(&mut judged);
            let before = doc_hits.len();
            doc_hits.retain(|h| {
                set.hides(&h.line, None).is_none()
                    && h.match_rect.is_none_or(|r| set.hides_rect(r).is_none())
            });
            removed += before - doc_hits.len();
        }
        if !doc_hits.is_empty() {
            let (mut note, img) = self.doc_find_note(query, &doc_hits);
            if let Some(set) = &judged {
                note.push_str(&set.note(removed, "line"));
            }
            return Ok((note, img));
        }
        let mut source = "ocr";
        let (uia, left_out) = self.uia_elements_counted(self.read_root(), None);
        let left_out_note = self.left_out_note(left_out);
        // (left, top, right, bottom, text)
        let mut items: Vec<(f64, f64, f64, f64, String)> = uia
            .into_iter()
            .filter(|e| {
                // scoped: only what the window's picture shows
                self.in_view(
                    f64::from(e.rect.left + e.rect.right) / 2.0,
                    f64::from(e.rect.top + e.rect.bottom) / 2.0,
                )
            })
            .map(|e| {
                (
                    f64::from(e.rect.left),
                    f64::from(e.rect.top),
                    f64::from(e.rect.right),
                    f64::from(e.rect.bottom),
                    e.name,
                )
            })
            .collect();
        if !include_hidden && items.iter().any(|it| it.4.to_lowercase().contains(&q)) {
            let set = judge(&mut judged);
            let before = items
                .iter()
                .filter(|it| it.4.to_lowercase().contains(&q))
                .count();
            items.retain(|it| {
                let r = Rect::new(it.0 as i32, it.1 as i32, it.2 as i32, it.3 as i32);
                set.hides(&it.4, Some(r)).is_none()
            });
            removed += before
                - items
                    .iter()
                    .filter(|it| it.4.to_lowercase().contains(&q))
                    .count();
        }
        let mut hits: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.4.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .take(MAX_HITS)
            .collect();
        if !hits.is_empty() {
            source = "uia";
        } else {
            items.clear();
            if let Ok(img) = self.grab(d) {
                let (origin, scale) = (img.origin(), img.scale());
                for row in self.ocr_rows_of(&img, false).unwrap_or_default() {
                    let words = row.text.trim().to_string();
                    if !words.is_empty() {
                        items.push((
                            f64::from(origin.x) + f64::from(row.rect.left) / scale,
                            f64::from(origin.y) + f64::from(row.rect.top) / scale,
                            f64::from(origin.x) + f64::from(row.rect.right) / scale,
                            f64::from(origin.y) + f64::from(row.rect.bottom) / scale,
                            words,
                        ));
                    }
                }
            }
            hits = items
                .iter()
                .enumerate()
                .filter(|(_, it)| it.4.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .take(MAX_HITS)
                .collect();
        }
        let mut whole_page = false;
        if hits.is_empty() && !q.is_empty() {
            match self.page_text_hits_note(query, include_hidden) {
                Ok(note) => return Ok((format!("{note}{left_out_note}"), None)),
                Err(searched) => whole_page = searched,
            }
        }
        if hits.is_empty() {
            // round 1h: the old text sent the model to read_text for the same words, one wasted
            // reply per miss; say plainly whether the whole page was searched
            let page = if whole_page {
                "Not in the page either (whole page searched)."
            } else {
                "The page's own text could not be read."
            };
            return Ok((
                format!(
                    "no text on screen matches {} (tried UIA then OCR, may miss stylised text). \
                     {page} Try a shorter word, or zoom{left_out_note}{}",
                    py_repr(query),
                    judged
                        .as_ref()
                        .map(|s| s.note(removed, "line"))
                        .unwrap_or_default()
                ),
                None,
            ));
        }
        let _ = (left, top);
        let mut out = Vec::new();
        for &i in &hits {
            let (x0, y0, x1, y1, words) = &items[i];
            let cy = (y0 + y1) / 2.0;
            let lh = (y1 - y0).max(8.0);
            let mut row: Vec<&(f64, f64, f64, f64, String)> = items
                .iter()
                .filter(|it| {
                    ((it.1 + it.3) / 2.0 - cy).abs() < 0.6 * lh
                        && it.0 >= x0 - 4.0
                        && it.0 < x0 + 0.45 * w
                })
                .collect();
            row.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let parts: Vec<String> = row
                .iter()
                .map(|it| {
                    format!(
                        "{} @{}",
                        it.4,
                        self.pt(((it.0 + it.2) / 2.0) as i32, ((it.1 + it.3) / 2.0) as i32)
                    )
                })
                .collect();
            let mut line = parts.join(" | ");
            let words_l = words.to_lowercase();
            let wlen = words.chars().count();
            let qlen = q.chars().count();
            if let Some(byte) = words_l.find(&q)
                && qlen < wlen
            {
                // The match inside a longer line: estimate its own spot from its place in the line, so
                // a double_click lands on the word. 2026-09-21: a model's double-click on "draft" in
                // "status: draft" hit the space before it and it typed over the wrong text.
                let idx = words_l[..byte].chars().count();
                let mx = x0 + (x1 - x0) * (idx as f64 + qlen as f64 / 2.0) / (wlen.max(1) as f64);
                line.push_str(&format!(
                    "   <- {} itself @{}",
                    py_repr(query.trim()),
                    self.pt(mx as i32, cy as i32)
                ));
            }
            line.push_str(&self.beside_note(*y0 as i32, *y1 as i32, words));
            out.push(line);
        }
        let (x0, y0, _x1, y1, _) = &items[hits[0]];
        let sc = self.scale();
        let a = sc.from_screen(
            left.max((*x0 as i32) - (0.03 * w) as i32),
            top.max((*y0 as i32) - (0.04 * h) as i32),
        );
        let b = sc.from_screen(
            (left + d.width() - 1).min((*x0 as i32) + (0.35 * w) as i32),
            (top + d.height() - 1).min((*y1 as i32) + (0.04 * h) as i32),
        );
        // the text below is the answer; never lose it to a bad picture box
        let img = if self.o.helper_images {
            self.screenshot_b64(Some([
                f64::from(a[0]),
                f64::from(a[1]),
                f64::from(b[0]),
                f64::from(b[1]),
            ]))
            .ok()
        } else {
            None
        };
        let mut note = format!(
            "found {} line(s) with {} ({source}); each row reads left to right with click points in \
             the last picture's pixels:\n{}",
            hits.len(),
            py_repr(query),
            out.join("\n")
        );
        if source == "ocr" {
            let texts: Vec<String> = hits.iter().map(|&i| items[i].4.clone()).collect();
            note.push_str(&lookalike_note(&texts));
        }
        note.push_str(&left_out_note);
        if let Some(set) = &judged {
            note.push_str(&set.note(removed, "line"));
        }
        Ok((note, img))
    }

    /// Every match for `query` in the foreground window's documents, straight from the document's text.
    /// A missing box means the match is not on screen (scrolled away); the text is still exact.
    /// Python `_doc_text_hits`.
    pub(crate) fn doc_text_hits(
        &self,
        query: &str,
        max_hits: usize,
    ) -> Vec<crate::backend::DocumentHit> {
        let Some(root) = self.read_root().filter(|r| self.text_allowed(*r)) else {
            return Vec::new();
        };
        self.be()
            .find_in_documents(root, query, max_hits, secs(1.0))
            .unwrap_or_default()
    }

    // ------------------------------------------------------------------ zoom text

    /// UIA elements (foreground window) whose centre falls inside the screen box, ready for
    /// [`group_into_rows`]. Python `_uia_items_in_box`.
    fn uia_items_in_box(&self, x0: i32, y0: i32, x1: i32, y1: i32) -> (Vec<RowItem>, usize) {
        let (elems, left_out) = self.uia_elements_counted(self.read_root(), None);
        let items = elems
            .into_iter()
            .filter_map(|e| {
                let (cx, cy) = (
                    f64::from(e.rect.left + e.rect.right) / 2.0,
                    f64::from(e.rect.top + e.rect.bottom) / 2.0,
                );
                if f64::from(x0) <= cx
                    && cx <= f64::from(x1)
                    && f64::from(y0) <= cy
                    && cy <= f64::from(y1)
                {
                    Some(RowItem {
                        cy,
                        cx,
                        h: f64::from((e.rect.bottom - e.rect.top).max(8)),
                        label: format!("{} @{}", e.name, self.pt(cx as i32, cy as i32)),
                    })
                } else {
                    None
                }
            })
            .collect();
        (items, left_out)
    }

    /// The document's own text for the line at each screen point, "" where there is none. Python
    /// `_exact_line_at`, batched.
    fn exact_lines_at(&self, root: Option<WindowRef>, points: &[Point]) -> Vec<String> {
        let found = root
            .and_then(|root| self.be().document_lines_at(root, points).ok())
            .unwrap_or_default();
        (0..points.len())
            .map(|i| {
                found
                    .get(i)
                    .cloned()
                    .flatten()
                    .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
                    .unwrap_or_default()
            })
            .collect()
    }

    /// OCR of a zoom box: (items for [`group_into_rows`], source label, caution text). Each line gets
    /// its click point in FULL-screenshot coordinates. 2026-09-21 eval: a model read Calculator's
    /// button positions off the zoomed picture and clicked them as if they were full-screen points,
    /// closing the window by accident. Python `_ocr_zoom_items`.
    fn ocr_zoom_items(
        &self,
        x0: i32,
        y0: i32,
        x1: i32,
        y1: i32,
    ) -> (Vec<RowItem>, &'static str, String) {
        let none = || (Vec::new(), "ocr", String::new());
        let Ok(mut img) = self.grab(Rect::new(x0, y0, x1, y1)) else {
            return none();
        };
        if img.height() < 300 {
            let k = (300 / img.height().max(1)).clamp(2, 4);
            match crate::imaging::resize_bicubic(&img, img.width() * k, img.height() * k) {
                Ok(big) => img = big,
                Err(_) => return none(),
            }
        }
        let origin = img.origin();
        let f = img.scale();
        let Some(rows) = self.ocr_rows_of(&img, false) else {
            return none();
        };
        let root = self.read_root();
        let caret = if rows.is_empty() {
            None
        } else {
            self.be().caret().ok().flatten()
        };
        let mut items = Vec::new();
        let (mut fixed, mut unsure, mut at_caret): (usize, Vec<String>, Vec<String>) =
            (0, Vec::new(), Vec::new());
        let rows: Vec<_> = rows
            .into_iter()
            .filter(|row| !row.text.trim().is_empty())
            .collect();
        // A page or rich editor knows its own characters: swap the OCR guess for the real line
        // when it is clearly the same line (h-longsite: OCR said T115YIL for TII5ML). One batched
        // lookup for every row, not one UIA round trip per row.
        let points: Vec<Point> = rows
            .iter()
            .map(|row| {
                let r = row.rect;
                Point {
                    x: (f64::from(origin.x) + f64::from(r.left) / f + 2.0) as i32,
                    y: (f64::from(origin.y) + f64::from(r.top + r.bottom) / 2.0 / f) as i32,
                }
            })
            .collect();
        let exact_lines = self.exact_lines_at(root, &points);
        for (row, exact) in rows.into_iter().zip(exact_lines) {
            let mut words = row.text.trim().to_string();
            let r = row.rect;
            let cx = f64::from(origin.x) + f64::from(r.left + r.right) / 2.0 / f;
            let cy = f64::from(origin.y) + f64::from(r.top + r.bottom) / 2.0 / f;
            let lh = f64::from(r.bottom - r.top) / f;
            if !exact.is_empty() && same_line(&words, &exact) {
                words = exact;
                fixed += 1;
            } else {
                unsure.push(words.clone());
                if let Some(c) = caret
                    && words.ends_with(['l', 'I', '|', '1', '!'])
                {
                    // 2026-09-21 openedit: the blinking cursor right after "final" was read as a
                    // letter, "status: finall", and the model "fixed" it by deleting a real
                    // character elsewhere. Say where the cursor is when a thin glyph ends there.
                    let top_ = f64::from(origin.y) + f64::from(r.top) / f;
                    let bot_ = f64::from(origin.y) + f64::from(r.bottom) / f;
                    let ccy = f64::from(c.y);
                    let on_line = top_ - 4.0 <= ccy + f64::from(c.height).min(lh) / 2.0
                        && ccy + f64::from(c.height).min(lh) / 2.0 <= bot_ + 4.0;
                    let end_x = f64::from(origin.x) + f64::from(r.right) / f;
                    if on_line && (end_x - f64::from(c.x)).abs() <= 6.0_f64.max(0.6 * lh) {
                        at_caret.push(words.clone());
                    }
                }
            }
            items.push(RowItem {
                cy,
                cx,
                h: lh,
                label: format!("{words} @{}", self.pt(cx as i32, cy as i32)),
            });
        }
        let source = if fixed > 0 {
            if unsure.is_empty() {
                "uia text"
            } else {
                "uia text + ocr"
            }
        } else {
            "ocr"
        };
        let mut caution = lookalike_note(&unsure);
        for words in at_caret {
            let last: String = words.chars().last().map(String::from).unwrap_or_default();
            caution.push_str(&format!(
                "\ntext cursor: it sits right after {}; the last {} there may be the blinking cursor, \
                 not a letter. Check with read_text before correcting it.",
                py_repr(&words),
                py_repr(&last)
            ));
        }
        (items, source, caution)
    }

    /// The text inside a zoom box, UIA element names first, OCR as the fallback, as a line after the
    /// image note. A person just reads it; handing back the words with the picture ends the zoom loop
    /// (2026-09-21 eval: a local model spent 9 of 20 steps zooming smaller and smaller strips of a
    /// paragraph trying to read one name). With fewer than 3 names, OCR runs too and is merged in
    /// (openedit: a lone title-bar element used to hide the text). `region` is in model coordinates.
    /// Python `_zoom_text`.
    pub(crate) fn zoom_text(&self, region: [i32; 4]) -> StepResult<String> {
        if !self.cfg().zoom_ocr() {
            return Ok(String::new());
        }
        let sc = self.read_scale();
        let (x0, y0) = sc.to_screen(f64::from(region[0]), f64::from(region[1]))?;
        let (x1, y1) = sc.to_screen(f64::from(region[2]), f64::from(region[3]))?;
        let (mut items, left_out) = self.uia_items_in_box(x0, y0, x1, y1);
        let left_out_note = self.left_out_note(left_out);
        let mut source = "uia".to_string();
        let mut caution = String::new();
        if items.len() < 3 {
            let (ocr_items, ocr_source, c) = self.ocr_zoom_items(x0, y0, x1, y1);
            caution = c;
            let seen: Vec<String> = items
                .iter()
                .map(|it| {
                    it.label
                        .split(" @")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase()
                })
                .collect();
            let fresh: Vec<RowItem> = ocr_items
                .into_iter()
                .filter(|it| {
                    !seen.contains(
                        &it.label
                            .split(" @")
                            .next()
                            .unwrap_or("")
                            .trim()
                            .to_lowercase(),
                    )
                })
                .collect();
            if !fresh.is_empty() {
                source = if items.is_empty() {
                    ocr_source.to_string()
                } else {
                    format!("uia + {ocr_source}")
                };
            }
            items.extend(fresh);
        }
        if items.is_empty() {
            return Ok(format!(
                "\nno text found in the zoom box: it may be off target. Take a bigger box \
                       around where you think the text is.{left_out_note}"
            ));
        }
        let mut text = group_into_rows(&items).join("\n");
        if text.chars().count() > 1400 {
            text = format!("{} ...", text.chars().take(1400).collect::<String>());
        }
        Ok(format!(
            "\ntext in the zoom box ({source}), one screen row per line, left to right, click points \
             in the last picture's pixels:\n{text}{caution}{left_out_note}"
        ))
    }

    /// The value shown next to `label`, via UIA: an edit/text element whose own name is the label (a
    /// properly wired accessible name), else the nearest element to the right of a caption that reads
    /// `label` on the same row (a plain Win32 dialog with no LabeledBy link). `None` if UIA finds
    /// nothing, so the caller can fall back to the OCR row reader. Python `_read_field_uia`.
    pub(crate) fn read_field_uia(&self, label: &str) -> Option<String> {
        let root = self.read_root()?;
        let q = label.trim().to_lowercase();
        let q = q.trim_end_matches(':').trim().to_string();
        let elems = self.uia_elements(Some(root), None);
        for e in &elems {
            if e.name.to_lowercase().contains(&q) && e.has_value {
                return Some(e.value.clone().unwrap_or_default());
            }
        }
        for e in &elems {
            if e.name.to_lowercase().trim_end_matches(':').trim() != q {
                continue;
            }
            let (r, cy) = (e.rect, f64::from(e.rect.top + e.rect.bottom) / 2.0);
            let mut best: Option<(i32, String)> = None;
            for other in &elems {
                if other.rect == e.rect {
                    continue;
                }
                let cy2 = f64::from(other.rect.top + other.rect.bottom) / 2.0;
                if (cy2 - cy).abs() < 8.0 && other.rect.left >= r.right - 4 {
                    let val = if other.has_value {
                        other.value.clone().unwrap_or_default()
                    } else {
                        other.name.clone()
                    };
                    if best.as_ref().is_none_or(|b| other.rect.left < b.0) {
                        best = Some((other.rect.left, val));
                    }
                }
            }
            if let Some((_, v)) = best {
                return Some(v);
            }
        }
        None
    }

    // ------------------------------------------------------------------ double-click aim

    /// A double-click selects a word, so when it lands in the gap next to one (a space, a colon), move
    /// it onto the nearest word on that line within `reach` screen pixels. Off by default: in a game,
    /// snapping a double-click onto the nearest OCR'd label is wrong (adversarial review, 2026-09-21);
    /// a runner turns it on per call with `snap: true`.
    ///
    /// 2026-09-21 evals: a model double-clicked between "status" and ":" and at the line's edge three
    /// times while trying to select "draft"; each time it typed over the wrong text. Python
    /// `_snap_to_word`. Returns the point and the word it moved onto ("" when it did not move).
    pub(crate) fn snap_to_word(&self, x: i32, y: i32) -> (i32, i32, String) {
        const REACH: f64 = 28.0;
        let stay = (x, y, String::new());
        if !(self.cfg().snap() || self.o.snap_call) {
            return stay;
        }
        let area = Rect::from_xywh(x - 160, y - 30, 320, 60);
        let Ok(img) = self.grab(area) else {
            return stay;
        };
        let Ok(img) = crate::imaging::resize_bicubic(&img, 960, 180) else {
            return stay;
        };
        let (origin, f) = (img.origin(), img.scale());
        let Some(rows) = self.ocr_rows_of(&img, true) else {
            return stay;
        };
        let (px, py) = (f64::from(x), f64::from(y));
        let mut best: Option<(f64, i32, i32, String)> = None;
        for row in rows {
            let (l, t) = (
                f64::from(origin.x) + f64::from(row.rect.left) / f,
                f64::from(origin.y) + f64::from(row.rect.top) / f,
            );
            let (r, b) = (
                f64::from(origin.x) + f64::from(row.rect.right) / f,
                f64::from(origin.y) + f64::from(row.rect.bottom) / f,
            );
            if l - 1.0 <= px && px <= r + 1.0 && t - 2.0 <= py && py <= b + 2.0 {
                return stay; // already on a word
            }
            if !(t - 4.0 <= py && py <= b + 4.0) {
                continue;
            }
            let d = if px < l { l - px } else { px - r };
            if d <= REACH && best.as_ref().is_none_or(|bst| d < bst.0) {
                best = Some((
                    d,
                    ((l + r) / 2.0) as i32,
                    ((t + b) / 2.0) as i32,
                    row.text.clone(),
                ));
            }
        }
        match best {
            Some((_, bx, by, word)) => (bx, by, word),
            None => stay,
        }
    }

    // ------------------------------------------------------------------ read_text

    /// The whole text of the window's document or focused edit box via UIA, or "" if it exposes none
    /// (a Tk or canvas-drawn editor). Python `_doc_text_uia`.
    pub(crate) fn doc_text_uia(&self, root: WindowRef) -> String {
        self.be()
            .document_text(root, 500_000)
            .ok()
            .flatten()
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_default()
    }

    /// Select all + copy in the front window, read the clipboard, put the old clipboard text back and
    /// clear the selection (so a later keystroke cannot replace the whole document). Python
    /// `_doc_text_by_copy`.
    ///
    /// `collapse` false (a browser page) sends no Left key afterwards: it does not clear a page's
    /// highlight, and with a radio button focused an arrow key moves the choice (2026-10-30: a quiz
    /// answer flipped after a read). The page stays highlighted; that is harmless and no mouse click
    /// or key is a safe way to clear it.
    fn doc_text_by_copy(&self, collapse: bool) -> StepResult<String> {
        if matches!(self.be().clipboard()?, ClipboardContent::Files(_)) {
            return Err(StepError::target(
                "read_text needs the clipboard, which holds copied files right now; paste them first, \
                 then read",
            ));
        }
        let prior = self.be().clipboard_text().unwrap_or_default();
        let marker = format!("hekaton-read-{}", self.clock().now().as_nanos());
        self.be().set_clipboard_text(&marker)?;
        let copied = (|| -> StepResult<String> {
            self.send_combo(self.select_all(), 1)?;
            self.sleep(0.05);
            self.send_combo(self.copy_combo(), 1)?;
            let (got, _took) = self.poll(
                || {
                    let v = self.be().clipboard_text().unwrap_or_default();
                    (!v.is_empty() && v != marker).then_some(v)
                },
                1.0,
                0.05,
            );
            Ok(got.unwrap_or_default())
        })();
        // put the owner's clipboard back and drop the select-all, whatever happened
        let _ = self.be().set_clipboard_text(&prior);
        let dropped = if collapse {
            self.send_combo("left", 1)
        } else {
            Ok(())
        };
        let text = copied?;
        dropped?;
        Ok(text)
    }

    /// The front window's whole document as numbered lines, or with `query` only the lines that
    /// contain it. UIA text first; editors that expose none are read by select-all + copy.
    ///
    /// 2026-09-21 h-longdoc: the line with the answer was in a 180-line file in a Tk editor with no
    /// UIA text and no Find. find_text and zoom only see what is on screen, so a model scrolled for 20
    /// steps, skipped past the line and ran out. A person presses ctrl+f; this is the tool's ctrl+f
    /// for any document. Python `_read_text`.
    ///
    /// The text a window without a page or document shows: its controls' names and values in
    /// reading order (top to bottom, then left to right), or, when it exposes none, what OCR reads
    /// in it row by row. Empty when neither gives anything.
    fn control_text(&self, root: WindowRef) -> (String, &'static str) {
        let mut elems: Vec<UiaElem> = self
            .uia_elements(Some(root), None)
            .into_iter()
            .filter(|e| !e.chrome && !e.offscreen && !e.name.trim().is_empty())
            .collect();
        elems.sort_by_key(|e| (e.rect.top, e.rect.left));
        let mut lines: Vec<String> = Vec::new();
        for e in &elems {
            let value = e.value.as_deref().map(str::trim).unwrap_or_default();
            let line = if e.has_value && !value.is_empty() && value != e.name.trim() {
                format!("{}: {value}", e.name.trim())
            } else {
                e.name.trim().to_string()
            };
            if lines.last() != Some(&line) {
                lines.push(line);
            }
        }
        if !lines.is_empty() {
            return (
                lines.join("\n"),
                "the window's controls (no page or document here)",
            );
        }
        let Some(r) = self.info(root).map(|i| i.rect) else {
            return (String::new(), "ocr");
        };
        let (items, _, _) = self.ocr_zoom_items(r.left, r.top, r.right, r.bottom);
        let text = group_into_rows(&items).join("\n");
        (
            text,
            "OCR of the window (no page, document or named controls here)",
        )
    }

    /// 2026-10-29: `window` names the window to read. A leads run read_text(window="Untitled") with
    /// the browser in front and was refused for the browser's app; now the named window is read
    /// (its UIA text needs no focus; the copy fallback brings it to the front first).
    #[cfg(test)]
    pub(crate) fn read_text(&self, query: &str, window: &str) -> StepResult<String> {
        self.read_text_lines(query, window, 30, false)
    }

    /// [`Self::read_text`] showing up to `limit` matching lines. 2026-10-29 leads rerun: 30 was
    /// fixed, `limit` was ignored, and the AI asked again with other words (or ".") to see the
    /// rest of a YouTube page; 48 commands where the old Python tool, looking at pictures, took 23.
    pub(crate) fn read_text_lines(
        &self,
        query: &str,
        window: &str,
        limit: usize,
        include_hidden: bool,
    ) -> StepResult<String> {
        const MAX_CHARS: usize = 6000;
        // 2026-10-30: read_text cut every long line to 200 characters and the whole output to 6000
        // even when the caller passed max_chars=40000, and a quiz page's question came back with "...".
        // A caller who names a budget gets whole lines, and only an output that passes it is cut.
        // Room is kept for the header and notes, which the call's own cut would otherwise eat.
        let explicit = self.o.max_chars;
        let budget = explicit.map_or(MAX_CHARS, |n| n.saturating_sub(400).max(128));
        let line_cap = if explicit.is_some() { budget } else { 200 };
        let fg = self.read_root();
        let root = if window.trim().is_empty() {
            fg
        } else {
            Some(self.root_of(self.c.window_refs().resolve(Some(window.trim()))?))
        };
        let Some(root) = root else {
            return Err(StepError::target("no window is in front to read"));
        };
        self.check_not_protected(root)?;
        self.refuse_host(root)?;
        self.check_allowed(root)?;
        if self
            .info(root)
            .as_ref()
            .is_some_and(super::ctx::is_file_manager)
        {
            return Err(StepError::target(
                "read_text reads a document or page; for the files in a folder use list_files, for \
                 what is on screen use find_text or zoom",
            ));
        }
        let mut text = self.doc_text_uia(root);
        let mut source = "uia";
        if text.trim().is_empty() {
            if fg != Some(root) {
                self.raise(root)?;
                self.sleep(0.15);
            }
            let cached = self
                .o
                .copied_text
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .filter(|(w, _)| *w == root)
                .map(|(_, t)| t.clone());
            text = match cached {
                Some(t) => t,
                None => {
                    let t = self.doc_text_by_copy(!self.is_browser(root))?;
                    if !t.trim().is_empty() {
                        *self.o.copied_text.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some((root, t.clone()));
                    }
                    t
                }
            };
            // 2026-10-29 Mac demo: a web page's select-all is not dropped by the arrow key (only an
            // editable box's is), so the page stayed highlighted while the note said "cleared".
            // 2026-10-30: the note must not invite a click (one flipped a quiz answer).
            source = if self.is_browser(root) {
                "select-all + copy; the page may stay highlighted, which is harmless: do not click \
                 the page to clear it"
            } else {
                "select-all + copy; selection cleared"
            };
        }
        if text.trim().is_empty() {
            // 2026-12-19: a native window (a WinForms form) has no page or document, and an empty
            // answer read as "nothing there" while its labels said "Saved 3 times". Its controls'
            // names and values come next, then what OCR sees in it.
            let (t, from) = self.control_text(root);
            text = t;
            source = from;
        }
        if text.trim().is_empty() {
            return Ok(
                "read_text: the window gave no text (it is empty, or it draws its text as pictures); use zoom to look"
                    .to_string(),
            );
        }
        let mut normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        // Lines a person cannot see (off screen, tiny, no ink, a label or an image's alt text) are
        // blanked, so the line numbers hold, and counted in one closing line. 2026-12-06.
        let mut hidden_note = String::new();
        if !include_hidden {
            let set = self.hidden_set(root);
            let mut removed = 0;
            if !set.items.is_empty() {
                normalized = normalized
                    .split('\n')
                    .map(|ln| {
                        if set.hides(ln, None).is_some() {
                            removed += 1;
                            ""
                        } else {
                            ln
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            hidden_note = set.note(removed, "line");
        }
        let lines: Vec<&str> = normalized.split('\n').collect();
        let head = format!(
            "read_text ({source}, exact characters, {} lines)",
            lines.len()
        );
        let q = query.trim().to_lowercase();
        let terms: Vec<String> = if q.is_empty() {
            Vec::new()
        } else {
            filter_terms(query.trim())
        };
        if !terms.is_empty() {
            // 2026-10-29 Mac demo: read_text("Total") on a Wikipedia page gave the infobox label
            // ("Total") without its value on the next line, and every long paragraph with the word
            // in full. A short line that ends in the word now brings the next non-blank line (the value), and a
            // long one is cut to its first 200 characters.
            let found: Vec<String> = lines
                .iter()
                .enumerate()
                .filter(|(_, ln)| {
                    let l = ln.to_lowercase();
                    terms.iter().any(|t| l.contains(t.as_str()))
                })
                .map(|(i, ln)| {
                    let ln = ln.trim();
                    let mut row = if ln.chars().count() > line_cap {
                        // round 1d: the part around the match, never the head with the match cut off
                        format!(
                            "{}: {}",
                            i + 1,
                            crate::textutil::around_match(ln, &terms, line_cap)
                        )
                    } else {
                        format!("{}: {}", i + 1, ln)
                    };
                    // a label: short, and nothing but punctuation after the word asked for
                    let lower = ln.to_lowercase();
                    // the term that sits last in the line decides what follows it
                    let after = terms
                        .iter()
                        .filter_map(|t| lower.rfind(t.as_str()).map(|at| &lower[at + t.len()..]))
                        .min_by_key(|rest| rest.len())
                        .unwrap_or("");
                    if ln.chars().count() <= 60
                        && after.chars().all(|c| !c.is_alphanumeric())
                        && let Some((j, next)) = lines
                            .iter()
                            .enumerate()
                            .skip(i + 1)
                            .take(3)
                            .find(|(_, n)| !n.trim().is_empty())
                        && {
                            let n = next.to_lowercase();
                            !terms.iter().any(|t| n.contains(t.as_str()))
                        }
                    {
                        let next: String = next.trim().chars().take(line_cap).collect();
                        row.push_str(&format!("\n   {}: {next}", j + 1));
                    }
                    row
                })
                .collect();
            if found.is_empty() {
                return Ok(format!(
                    "{head}: no line contains {}{hidden_note}",
                    py_repr(query.trim())
                ));
            }
            // whole lines up to `limit`, and never past the whole-text budget
            let mut shown = 0;
            let mut used = 0;
            for row in found.iter().take(limit) {
                if shown > 0 && used + row.chars().count() > budget {
                    break;
                }
                used += row.chars().count() + 1;
                shown += 1;
            }
            let more = if found.len() > shown {
                format!(
                    "\n({} more matching lines; pass limit= up to 400 to see more)",
                    found.len() - shown
                )
            } else {
                String::new()
            };
            return Ok(format!(
                "{head}, {} contain {}:\n{}{more}{hidden_note}",
                found.len(),
                py_repr(query.trim()),
                found
                    .iter()
                    .take(shown)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n")
            ));
        }
        // blank lines keep their numbers but are not printed: a web page copy is a third blank
        let rows: Vec<String> = lines
            .iter()
            .enumerate()
            .filter(|(_, ln)| !ln.trim().is_empty())
            .map(|(i, ln)| format!("{}: {}", i + 1, ln.trim_end()))
            .collect();
        let total: usize = rows.iter().map(|r| r.chars().count() + 1).sum();
        if total <= budget {
            return Ok(format!("{head}:\n{}{hidden_note}", rows.join("\n")));
        }
        // 2026-10-29 leads rerun: a web page's pop-up (YouTube's About box) comes last in its copied
        // text, past the cut. Keep the start and the end; the middle is what gets cut.
        let (head_budget, tail_budget) = (budget * 2 / 3, budget / 3);
        let mut first = 0;
        let mut used = 0;
        for r in &rows {
            if used + r.chars().count() > head_budget {
                break;
            }
            used += r.chars().count() + 1;
            first += 1;
        }
        let mut last = rows.len();
        used = 0;
        while last > first {
            let n = rows[last - 1].chars().count();
            if used + n > tail_budget {
                break;
            }
            used += n + 1;
            last -= 1;
        }
        let first = first.max(1);
        let mut out: Vec<String> = rows[..first]
            .iter()
            .map(|r| r.chars().take(head_budget).collect())
            .collect();
        if last > first {
            out.push(format!(
                "({} lines cut from the middle; pass text = a word to get only the lines that contain it)",
                last - first
            ));
        }
        out.extend(rows[last.max(first)..].iter().cloned());
        Ok(format!("{head}:\n{}{hidden_note}", out.join("\n")))
    }
}
