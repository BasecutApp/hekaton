//! `read`: a window's accessibility elements as text. Port of `core.snapshot` (the line format and the
//! ref bookkeeping), `core.snapshot_wake_policy` and `core.WAKE_HINT`, and `fast.do_snapshot` (junk
//! pruning, filtering, capping, compaction).
//!
//! Local models pay for every token on every turn, so the default is 40 useful items, and refs stay
//! valid because they number the full list the backend returned, not the trimmed one.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use super::error::{StepError, StepResult};
use super::refs::CachedElement;
use super::{Computer, Ctx};
use crate::backend::{Element, Role, TreeLimits, WakePolicy, WindowRef};
use crate::textutil::{filter_terms, py_repr};

pub use super::refs::{WindowLine, format_windows};

/// What `read` appends when a Chromium window looks empty and was left alone
/// (`core.WAKE_HINT`).
/// The line `read` ends with when a browser's chrome (tab strip, toolbar) was left out. It starts
/// this way so the trimming in [`render_snapshot`] keeps it whatever the filter and cap.
pub(crate) const CHROME_NOTE_PREFIX: &str = "(browser chrome";

pub const WAKE_HINT: &str = "(accessibility tree looks empty: pass wake=true to wake this window's \
accessibility tree; it is brought to the front briefly)";

/// Elements a model can never use: parked off screen at 0,0, or nameless AND disabled. A nameless
/// element that is enabled and on screen (an icon button, a slider) is kept: it can still be clicked
/// by number. In a browser these are most of the list. Dropping them (2026-09-19) roughly halves
/// snapshot tokens.
static JUNK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^\d+ \w+ ".*?"(?: \[\w+\])* @0,0$|^\d+ \w+ "" (?:\[\w+\] )*\[disabled\](?: \[\w+\])* @-?\d+,-?\d+$"#,
    )
    .expect("JUNK")
});
/// macOS containers with no name and no value (`AXGroup "" =""`): a web page on Mac is mostly these,
/// and nobody clicks a nameless group by number (2026-10-29: 30 of the first 44 lines of a YouTube
/// read). Windows roles are left to JUNK, since a nameless pane there can be a canvas worth clicking.
static MAC_EMPTY_CONTAINER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"^\d+ AX(?:Group|GenericElement|Section|List|ScrollArea|SplitGroup|LayoutArea|Unknown|Grid|Column) "" (?:\[\w+\] )*(?:="" )?@-?\d+,-?\d+$"#,
    )
    .expect("MAC_EMPTY_CONTAINER")
});
static TYPE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+) (\w+?)Control ").expect("TYPE_RE"));
static COORD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r" @-?\d+,-?\d+$").expect("COORD_RE"));

/// `4 ButtonControl "Button A" @177,304` becomes `4 Button "Button A"`. 2026-09-20: the "Control"
/// suffix and the coordinates were about 40 percent of every snapshot's tokens, and the model clicks by
/// number or name, never by those coordinates. Pass `coords=true` when you really need them. Python
/// `fast._compact_line`.
pub(crate) fn compact_line(line: &str) -> String {
    let line = TYPE_RE.replace(line, "${1} ${2} ");
    COORD_RE.replace(&line, "").into_owned()
}

/// Longest static text line `read` prints before cutting it.
const TEXT_LINE_CHARS: usize = 160;
/// How long the named-elements read behind static text may take.
const TEXT_READ_BUDGET: Duration = Duration::from_millis(400);
/// At most this many elements are asked of that read.
const TEXT_READ_ITEMS: usize = 600;

/// Words on one line: runs of white space become one space, ends trimmed.
pub(crate) fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Does this element carry words a person reads on the page (not a control's own label)?
fn is_static_text(e: &Element) -> bool {
    matches!(&e.role, Role::Text) || matches!(&e.role, Role::Other(n) if n == "StatusBar")
}

/// A static text line cut to [`TEXT_LINE_CHARS`].
fn text_line(text: &str) -> String {
    if text.chars().count() > TEXT_LINE_CHARS {
        format!(
            "{}...",
            text.chars().take(TEXT_LINE_CHARS).collect::<String>()
        )
    } else {
        text.to_string()
    }
}

/// A static text line as `read` prints it (no number: it cannot be pressed).
fn text_row(text: &str) -> String {
    format!("Text \"{}\"", text.replace('"', "'"))
}

/// The host (and port) of an address: `http://127.0.0.1:62468/x` gives `127.0.0.1:62468`.
fn host_of(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://").map_or(url.trim(), |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next()?.to_lowercase();
    (!host.is_empty() && host.contains(['.', ':'])).then_some(host)
}

/// One word that is an address on `host` (with or without scheme or path).
fn is_own_address(text: &str, host: &str) -> bool {
    let t = text.trim().to_lowercase();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return false;
    }
    let rest = t.split_once("://").map_or(t.as_str(), |(_, r)| r);
    rest == host || rest.starts_with(&format!("{host}/"))
}

/// Static text elements as lines, with the pieces that sit side by side on one row joined: a page
/// that writes "Showing <b>3</b> products." gives three elements, and the "new text" report showed
/// them as three lines (round 1f, F). Pieces join when they follow each other in document order,
/// overlap vertically by at least half the shorter height, and the next starts at most three line
/// heights to the right of where the previous ends.
pub(crate) fn join_inline(elems: &[Element]) -> Vec<String> {
    inline_groups(elems)
        .into_iter()
        .map(|row| {
            row.iter()
                .map(|&i| text_line(&one_line(&elems[i].name)))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// The rows of [`join_inline`] as indexes into `elems`; elements without words are left out.
pub(crate) fn inline_groups(elems: &[Element]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut prev: Option<crate::backend::Rect> = None;
    for (i, e) in elems.iter().enumerate() {
        if one_line(&e.name).is_empty() {
            continue;
        }
        let joins = match (prev, e.rect) {
            (Some(p), Some(r)) => {
                let h = p.height().min(r.height()).max(1);
                let overlap = p.bottom.min(r.bottom) - p.top.max(r.top);
                let gap = r.left - p.right;
                overlap * 2 >= h && gap >= -2 && gap <= 3 * p.height().max(r.height())
            }
            _ => false,
        };
        match out.last_mut() {
            Some(row) if joins => row.push(i),
            _ => out.push(vec![i]),
        }
        prev = e.rect;
    }
    out
}

/// One element as the list prints it (`core.snapshot`).
pub(crate) fn element_line(reference: usize, e: &Element) -> String {
    let flags = flags_of(e);
    let val = match &e.value {
        // 2026-10-29 (form job): a document's value was cut at 60 characters with no word on how
        // to get the rest, and the AI hunted for it. Say how long it is and what reads it all.
        Some(v) if v.chars().count() > 60 => format!(
            " =\"{}...\" ({} chars; read_text shows all)",
            v.chars().take(60).collect::<String>(),
            v.chars().count()
        ),
        Some(v) if v.is_empty() => String::new(),
        Some(v) => format!(" =\"{v}\""),
        None => String::new(),
    };
    let (cx, cy) = center_of(e);
    format!(
        "{reference} {} \"{}\"{flags}{val} @{cx},{cy}",
        e.native_role, e.name
    )
}

/// ` [disabled] [on] ...` as the list prints them after the name.
fn flags_of(e: &Element) -> String {
    let mut flags = String::new();
    if !e.enabled {
        flags.push_str(" [disabled]");
    }
    for f in e.state.flags() {
        flags.push_str(&format!(" [{f}]"));
    }
    flags
}

/// A container that tells nothing: no name, no value, not something a press lands on (item 3).
/// A browser page is full of them, and nobody presses a nameless group by its number. The focused
/// one stays, so a read still shows where the keyboard is.
fn is_empty_container(e: &Element) -> bool {
    let container = match &e.role {
        Role::Pane => true,
        Role::Other(n) => matches!(
            n.as_str(),
            "Group" | "Custom" | "Generic" | "GenericElement" | "Section" | "Unknown"
        ),
        _ => false,
    };
    container
        && !super::find::is_actionable(&e.role)
        // a nameless box a press or a toggle lands on stays; a bare "selectable" one does not
        // (Chromium marks plain groups selectable, 65 of 177 lines of an Electron read, 2026-12-06)
        && !e.affordances.iter().any(|a| {
            matches!(
                a,
                crate::backend::Affordance::Invoke
                    | crate::backend::Affordance::Toggle
                    | crate::backend::Affordance::ExpandCollapse
                    | crate::backend::Affordance::Value
            )
        })
        && !e.focused
        && e.name.trim().is_empty()
        && e.value.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// What one cell of a table row says: its name, else its value, both when they differ.
fn cell_text(e: &Element) -> String {
    let name = one_line(&e.name);
    let value = e.value.as_deref().map(one_line).unwrap_or_default();
    match (name.is_empty(), value.is_empty() || value == name) {
        (true, _) => value,
        (false, true) => name,
        (false, false) => format!("{name}={value}"),
    }
}

/// Is `e` the next member of the table row that `head` starts? `wraps` says the head is a row
/// element holding its cells (its box contains them); otherwise the cells follow each other left
/// to right on the head's own line.
fn joins_row(head: &Element, prev: &Element, e: &Element, wraps: bool) -> bool {
    let (Some(h), Some(r), Some(p)) = (head.rect, e.rect, prev.rect) else {
        return false;
    };
    let cy = (r.top + r.bottom) / 2;
    let in_band = cy >= h.top && cy < h.bottom;
    let placed = if wraps {
        r.left >= h.left && r.right <= h.right
    } else {
        r.left >= p.right - 2
    };
    let kind = e.role == Role::DataItem
        || (e.role != Role::Window && !is_empty_container(e) && e.is_interactive());
    in_band && placed && kind && !(e.role == Role::DataItem && is_empty_container(e))
}

/// The list's rows for `items`, one slot each so numbers and positions stay: `None` for an element
/// that is left out (an empty container, or a table cell folded into its row's line), else the
/// line to print. A table row (cells of one band, or a row element and the cells inside it) is
/// folded into one line, `N DataItem "cell | cell | cell"`, with a cell that is itself a control
/// (a button, a link) listed whole after it, so it keeps its own number (items 3).
/// `base` is the number the first item has.
pub(crate) fn fold_rows(items: &[Element], base: usize) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::with_capacity(items.len());
    let mut i = 0;
    while i < items.len() {
        let e = &items[i];
        if is_empty_container(e) {
            out.push(None);
            i += 1;
            continue;
        }
        if e.role == Role::DataItem
            && let Some(h) = e.rect
        {
            let wraps = items.get(i + 1).and_then(|n| n.rect).is_some_and(|n| {
                n.left >= h.left
                    && n.right <= h.right
                    && n.top >= h.top
                    && n.bottom <= h.bottom
                    && i64::from(n.width()) * i64::from(n.height())
                        < i64::from(h.width()) * i64::from(h.height())
            });
            let mut j = i + 1;
            while j < items.len() && joins_row(e, &items[j - 1], &items[j], wraps) {
                j += 1;
            }
            if j - i >= 2 {
                let members = &items[i..j];
                // a wrapping row element names its cells, not itself
                let cells = if wraps { &members[1..] } else { members };
                let text: Vec<String> = cells
                    .iter()
                    .filter(|c| c.role == Role::DataItem)
                    .map(cell_text)
                    .filter(|t| !t.is_empty())
                    .collect();
                let mut line = format!(
                    "{} {} \"{}\"{}",
                    base + i,
                    e.native_role,
                    text.join(" | ").replace('"', "'"),
                    flags_of(e)
                );
                let (cx, cy) = center_of(e);
                let mut controls = String::new();
                for (k, c) in cells.iter().enumerate() {
                    if c.role != Role::DataItem {
                        let at = i + usize::from(wraps) + k;
                        controls.push_str(" | ");
                        controls.push_str(&compact_line(&element_line(base + at, c)));
                    }
                }
                line.push_str(&controls);
                line.push_str(&format!(" @{cx},{cy}"));
                out.push(Some(line));
                out.extend((i + 1..j).map(|_| None));
                i = j;
                continue;
            }
        }
        out.push(Some(element_line(base + i, e)));
        i += 1;
    }
    out
}

fn center_of(e: &Element) -> (i32, i32) {
    e.rect.map_or((0, 0), |r| {
        let c = r.center();
        (c.x, c.y)
    })
}

/// A line that only names the group of items after it.
fn is_heading(line: &str) -> bool {
    line.starts_with("Dialog:") || line == "Window:"
}

/// Prune, filter, cap and compact a full snapshot (`fast.do_snapshot` after `core.snapshot`).
pub(crate) fn render_snapshot(
    lines: &[String],
    max_items: usize,
    filter: &str,
    coords: bool,
) -> String {
    let max_items = max_items.max(1);
    let head: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("window "))
        .take(1)
        .collect();
    let notes: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with(CHROME_NOTE_PREFIX))
        .collect();
    let terms = (!filter.is_empty()).then(|| filter_terms(filter));
    // Headings ("Dialog: ...", "Window:") split the items into groups. A heading is shown only when
    // an item of its group is, and "Window:" only after a dialog was shown.
    let mut groups: Vec<(Option<&String>, Vec<&String>)> = vec![(None, Vec::new())];
    for l in lines
        .iter()
        .filter(|l| !l.starts_with("window ") && l.as_str() != "(truncated)")
        .filter(|l| !l.starts_with(CHROME_NOTE_PREFIX))
    {
        if is_heading(l) {
            groups.push((Some(l), Vec::new()));
            continue;
        }
        if JUNK.is_match(l) || MAC_EMPTY_CONTAINER.is_match(l) {
            continue;
        }
        if let Some(terms) = &terms {
            let low = l.to_lowercase();
            if !terms.iter().any(|t| low.contains(t.as_str())) {
                continue;
            }
        }
        if let Some(g) = groups.last_mut() {
            g.1.push(l);
        }
    }
    let total: usize = groups.iter().map(|g| g.1.len()).sum();
    let mut out: Vec<String> = head.iter().map(|s| (*s).clone()).collect();
    let mut room = max_items;
    let mut dialog_shown = false;
    for (heading, items) in &groups {
        if items.is_empty() || room == 0 {
            continue;
        }
        if let Some(h) = heading {
            dialog_shown |= h.starts_with("Dialog:");
            if dialog_shown {
                out.push((*h).clone());
            }
        }
        let take = items.len().min(room);
        out.extend(items.iter().take(take).map(|s| (*s).clone()));
        room -= take;
    }
    if total > max_items {
        out.push(format!(
            "(truncated, {} more; pass filter= to narrow)",
            total - max_items
        ));
    }
    out.extend(notes.iter().map(|s| (*s).clone()));
    if total == 0 && filter.is_empty() {
        out.push(
            "(this app exposes no clickable elements to Windows: it is drawn by a game engine or an \
             embedded browser. Use read_text for its words, look for a picture with numbered boxes, \
             or click by 'x,y'. For a browser page use read_page.)"
                .to_string(),
        );
    }
    if !filter.is_empty() && total == 0 {
        out.push(format!(
            "(no element matches {}; try a shorter word (a|b matches either), or read_page/read_text for content)",
            py_repr(filter)
        ));
    }
    if !coords {
        out = out.iter().map(|l| compact_line(l)).collect();
    }
    out.join("\n")
}

impl Ctx<'_> {
    /// `core.snapshot`: the window's interactive elements as lines, and whether a Chromium window
    /// looked empty and was left alone (`wake` false). The refs it prints are remembered for the
    /// window until it is read again or closes.
    pub(crate) fn snapshot_lines(
        &self,
        spec: Option<&str>,
        max_items: usize,
        wake: bool,
        chrome: bool,
    ) -> StepResult<(Vec<String>, bool)> {
        let refs = self.c.window_refs();
        let wins = refs.list(true)?;
        let window = refs.resolve_in(spec, Some(&wins))?;
        let live: BTreeSet<WindowRef> = wins.iter().map(|w| w.window).collect();
        self.c.element_refs().prune(&live);
        let title = wins
            .iter()
            .find(|w| w.window == window)
            .map_or_else(|| "?".to_string(), |w| w.title.clone());
        let mut limits = TreeLimits::snapshot(max_items);
        limits.wake = if wake {
            WakePolicy::IfEmpty
        } else {
            WakePolicy::Never
        };
        let tree = self.be().element_tree(window, &limits)?;
        // A browser's tab strip and toolbar come after the page's own elements (the backend orders
        // them so). 2026-10-30: Brave lists every open tab as a radio button, so a read of a quiz page
        // showed other sites' tab titles and shifted the numbers. They stay out unless chrome=true.
        let page = tree.web_items.filter(|n| *n < tree.root.children.len());
        let items = match page {
            Some(n) if !chrome => &tree.root.children[..n],
            _ => &tree.root.children[..],
        };
        let mut lines = vec![format!("window \"{title}\"")];
        let mut cached = Vec::with_capacity(items.len());
        let cache_of = |reference: usize, e: &Element| CachedElement {
            reference,
            id: e.id.clone(),
            native_role: e.native_role.clone(),
            name: e.name.clone(),
            disabled: !e.enabled,
            center: center_of(e),
            value: e.value.clone(),
            rect: e.rect,
            state: e.state.flags().iter().map(|f| format!(" [{f}]")).collect(),
        };
        let folded = fold_rows(items, 0);
        let mut rows: Vec<(usize, String)> = Vec::with_capacity(items.len());
        for (i, e) in items.iter().enumerate() {
            if let Some(line) = &folded[i] {
                rows.push((i, line.clone()));
            }
            cached.push(cache_of(i, e));
        }
        // The window's own words (headings, paragraphs, status lines) go between the numbered rows,
        // in reading order. They have no number and change none.
        let texts = self.static_text_rows(window, items, max_items);
        let rows_in_order = |rows: &[(usize, String)]| -> Vec<String> {
            let mut out: Vec<String> = texts
                .iter()
                .filter(|(after, _)| after.is_none())
                .map(|(_, t)| t.clone())
                .collect();
            for i in 0..items.len() {
                if let Some((_, line)) = rows.iter().find(|(n, _)| *n == i) {
                    out.push(line.clone());
                }
                out.extend(
                    texts
                        .iter()
                        .filter(|(after, _)| *after == Some(i))
                        .map(|(_, t)| t.clone()),
                );
            }
            out
        };
        // Dialogs, sheets and alerts go first, marked, with the numbers they have in the list (a
        // press takes the number, so the order of the lines does not matter). A dialog that is a
        // window of its own is read and its items numbered after the window's.
        let mut dialogs: Vec<(String, Vec<String>)> = Vec::new();
        let inside: Vec<String> = items
            .iter()
            .enumerate()
            .filter(|(_, e)| e.in_dialog)
            .filter_map(|(i, _)| folded[i].clone())
            .collect();
        if !inside.is_empty() {
            dialogs.push(("Dialog:".to_string(), inside));
        }
        for (d, d_title) in self.dialog_windows_of(window) {
            let mut dl = TreeLimits::snapshot(30);
            dl.wake = WakePolicy::Never;
            let Ok(dt) = self.be().element_tree(d, &dl) else {
                continue;
            };
            let n = cached.len();
            let rows_d: Vec<String> = fold_rows(&dt.root.children, n)
                .into_iter()
                .flatten()
                .collect();
            for (k, e) in dt.root.children.iter().enumerate() {
                cached.push(cache_of(n + k, e));
            }
            dialogs.push((format!("Dialog: {}", py_repr(&d_title)), rows_d));
        }
        if dialogs.is_empty() {
            lines.extend(rows_in_order(&rows));
        } else {
            let is_dialog_row = |l: &str| dialogs.iter().any(|(_, r)| r.iter().any(|x| x == l));
            for (heading, rows_d) in &dialogs {
                lines.push(heading.clone());
                lines.extend(rows_d.iter().cloned());
            }
            lines.push("Window:".to_string());
            lines.extend(
                rows_in_order(&rows)
                    .into_iter()
                    .filter(|l| !is_dialog_row(l)),
            );
        }
        self.c.element_refs().store(window, cached);
        if tree.truncated {
            lines.push("(truncated)".to_string());
        }
        if let Some(n) = page {
            let hidden = tree.root.children.len() - n;
            lines.push(if chrome {
                format!(
                    "{CHROME_NOTE_PREFIX}: items {n} to {} are the browser's own tabs and toolbar, \
                     the page ends at {})",
                    tree.root.children.len() - 1,
                    n - 1
                )
            } else {
                format!(
                    "{CHROME_NOTE_PREFIX}: {hidden} tab strip and toolbar items left out; pass \
                     chrome=true to list them)"
                )
            });
        }
        Ok((lines, !wake && tree.wake_hint))
    }

    /// The window's named elements in document order, from one bounded read (`None` when the
    /// backend cannot give it). Static text goes through [`Self::visible_static_text`] first.
    fn named_in_order(&self, window: WindowRef) -> Option<Vec<Element>> {
        let all = self.named_raw(window)?;
        if !all.iter().any(is_static_text) {
            return Some(all);
        }
        Some(self.visible_only(window, all))
    }

    /// The window's named elements in document order, one tree read, no hidden-text judgement.
    pub(super) fn named_raw(&self, window: WindowRef) -> Option<Vec<Element>> {
        let limits = TreeLimits {
            max_items: TEXT_READ_ITEMS,
            ..TreeLimits::named(TEXT_READ_BUDGET)
        };
        let tree = self.be().element_tree(window, &limits).ok()?;
        let mut items = tree.root.children;
        // round 1f (G): a browser's own tab strip, toolbar and favorites bar come after the page's
        // elements; their words are not the page's
        if let Some(n) = tree.web_items.filter(|n| *n < items.len()) {
            items.truncate(n);
        }
        // round 1g (M): after a scroll the reply said `new text: 127.0.0.1:62468`, Edge's status
        // bubble (a link address under the pointer). A one-word text that is an address on the
        // page's own host is the browser's, not the page's.
        let host = items
            .iter()
            .find(|e| e.role == crate::backend::Role::Document)
            .and_then(|e| e.value.as_deref())
            .and_then(host_of);
        if let Some(h) = host {
            items.retain(|e| !(is_static_text(e) && is_own_address(&e.name, &h)));
        }
        Some(items)
    }

    /// `all` without the static text a person cannot see (one capture, judged against `all`).
    fn visible_only(&self, window: WindowRef, all: Vec<Element>) -> Vec<Element> {
        // Text a person cannot see (off screen, tiny, no ink, an image's description) is left out
        // of `read` and of the "changed:" report, as it is of read_text and find_text (item 5).
        // One capture, judged against the elements already read: no second tree walk.
        let Some(win) = self.capture_rect(window) else {
            return all;
        };
        let set = self.hidden_among(window, win, &all);
        all.into_iter()
            .filter(|e| !is_static_text(e) || set.hides(&e.name, e.rect).is_none())
            .collect()
    }

    /// Round 1d "new text": the window's static text elements, one tree read and no capture
    /// (measured 2026-12-07 on a Brave page of 87 elements: read 46 ms, window grab 34 ms).
    pub(crate) fn static_text_elems(&self, window: WindowRef) -> Option<Vec<Element>> {
        Some(
            self.named_raw(window)?
                .into_iter()
                .filter(|e| is_static_text(e) && !text_line(&one_line(&e.name)).is_empty())
                .collect(),
        )
    }

    /// The one-line text of a static text element, as `read` and the "new text" report show it.
    pub(crate) fn static_line_of(e: &Element) -> String {
        text_line(&one_line(&e.name))
    }

    /// `new` (static text elements) without those a person cannot see; one capture.
    pub(crate) fn visible_static(&self, window: WindowRef, new: Vec<Element>) -> Vec<Element> {
        self.visible_only(window, new)
    }

    /// Static text rows for `read`: each with the index (in `items`) of the numbered element it
    /// follows, `None` for text before the first one. Text that only repeats a control's own name or
    /// value is left out, and so is a line shown before. Capped by the size of the read.
    fn static_text_rows(
        &self,
        window: WindowRef,
        items: &[Element],
        ask: usize,
    ) -> Vec<(Option<usize>, String)> {
        let Some(named) = self.named_in_order(window) else {
            return Vec::new();
        };
        let cap = (ask / 8).clamp(8, 60);
        let at: HashMap<&crate::backend::ElementId, usize> =
            items.iter().enumerate().map(|(i, e)| (&e.id, i)).collect();
        let own: HashSet<String> = items
            .iter()
            .flat_map(|e| [Some(e.name.as_str()), e.value.as_deref()])
            .flatten()
            .map(|t| one_line(t).to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        let mut seen: HashSet<String> = HashSet::new();
        let mut out = Vec::new();
        let mut anchor: Option<usize> = None;
        // round 1f (G): in a browser, text outside the page's own document box is the browser's
        // (Edge's "For quick access, place your favorites here on the favorites bar.")
        let page_box = named
            .iter()
            .find(|e| e.role == crate::backend::Role::Document)
            .and_then(|e| e.rect)
            .filter(|r| r.width() > 0 && r.height() > 0);
        for e in &named {
            if let Some(i) = at.get(&e.id) {
                anchor = Some(*i);
                continue;
            }
            if !is_static_text(e) || out.len() >= cap {
                continue;
            }
            // above or beside the page box only: text below it may be page text scrolled out of
            // view (a Mac read lists it)
            if let (Some(page), Some(r)) = (page_box, e.rect) {
                let c = r.center();
                if c.y < page.top || c.x < page.left || c.x > page.right {
                    continue;
                }
            }
            let text = one_line(&e.name);
            let key = text.to_lowercase();
            if text.is_empty() || own.contains(&key) || !seen.insert(key) {
                continue;
            }
            out.push((anchor, text_row(&text_line(&text))));
        }
        out
    }

    /// Dialog windows (at most three) that belong to `window`: owned by it, or of the same process.
    /// Empty when `window` is itself a dialog.
    fn dialog_windows_of(&self, window: WindowRef) -> Vec<(WindowRef, String)> {
        let Ok(all) = self.be().list_windows(false) else {
            return Vec::new();
        };
        let Some(me) = all.iter().find(|w| w.window == window) else {
            return Vec::new();
        };
        if me.kind == crate::backend::WindowKind::Dialog {
            return Vec::new();
        }
        let pid = me.pid;
        all.iter()
            .filter(|d| {
                d.kind == crate::backend::WindowKind::Dialog
                    && d.window != window
                    && !d.hidden
                    && !d.minimized
            })
            .filter(|d| {
                (pid != 0 && d.pid == pid)
                    || self
                        .be()
                        .owner_chain(d.window)
                        .is_ok_and(|c| c.contains(&window))
            })
            .filter(|d| {
                self.check_not_protected(d.window).is_ok() && self.check_allowed(d.window).is_ok()
            })
            .take(3)
            .map(|d| (d.window, d.title.clone()))
            .collect()
    }

    /// `fast.do_snapshot`: the trimmed, compact listing a model reads. The bool is the wake hint.
    pub(crate) fn do_snapshot(
        &self,
        spec: Option<&str>,
        max_items: i64,
        filter: &str,
        coords: bool,
        wake: bool,
        chrome: bool,
    ) -> StepResult<(String, bool)> {
        let max_items = max_items.max(1) as usize;
        let ask = if filter.is_empty() {
            80.max(300.min(max_items.saturating_mul(4)))
        } else {
            500
        };
        let (lines, hint) = self.snapshot_lines(spec, ask, wake, chrome)?;
        Ok((render_snapshot(&lines, max_items, filter, coords), hint))
    }
}

impl Computer {
    /// `fast.do_snapshot` for a caller outside a `computer` call (the daemon's `snapshot` route):
    /// element list of `window` (a `wN` ref, title, `pid:N`, `hwnd:N`, or the window in front).
    /// `wake` lets an empty Chromium tree be woken by raising the window, as `core.snapshot` does
    /// outside a `read`. The text is returned as it would print; when the tree looked empty and was
    /// left alone the wake hint is appended.
    pub fn read_snapshot(
        &self,
        window: Option<&str>,
        max_items: i64,
        filter: &str,
        coords: bool,
        wake: bool,
    ) -> Result<String, StepError> {
        let who = crate::caller::Caller::unknown();
        let ctx = self.read_ctx(&who);
        let (mut text, hint) = ctx.do_snapshot(window, max_items, filter, coords, wake, true)?;
        if hint {
            text.push('\n');
            text.push_str(WAKE_HINT);
        }
        Ok(text)
    }

    /// `core.format_windows(core.list_windows(...))` joined by newlines, as the `windows` route and
    /// the `list_windows` action print it.
    pub fn windows_text(&self, include_cloaked: bool) -> Result<String, StepError> {
        let wins = self.window_refs().list(include_cloaked)?;
        Ok(format_windows(&wins).join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{Affordance, Expand, Rect, Role, Toggle, WindowInfo};
    use crate::orchestrate::testkit::Kit;
    use serde_json::json;

    // ---- ported from tests/test_20260919_fixes.py ----

    #[test]
    fn nameless_mac_containers_are_dropped_but_named_ones_and_windows_panes_stay() {
        let lines: Vec<String> = [
            "window \"Dale Philip - YouTube\"",
            "0 AXButton \"Back\" =\"\" @20,50",
            "1 AXGroup \"\" =\"\" @300,400",
            "2 AXGroup \"\" [collapsed] =\"\" @300,420",
            "3 AXGroup \"Comments\" =\"\" @300,440",
            "4 AXGroup \"\" =\"3.74M\" @300,460",
            "5 PaneControl \"\" @300,480",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = render_snapshot(&lines, 40, "", false);
        assert!(
            !out.contains("1 AXGroup") && !out.contains("2 AXGroup"),
            "{out}"
        );
        assert!(out.contains("3 AXGroup \"Comments\""), "{out}");
        assert!(out.contains("4 AXGroup \"\" =\"3.74M\""), "{out}");
        assert!(out.contains("5 Pane"), "{out}");
    }

    #[test]
    fn snapshot_filter_applies_before_cap() {
        let mut lines = vec!["window \"X\"".to_string()];
        lines.extend((0..300).map(|i| format!("{i} ButtonControl \"Item {i}\" @5,5")));
        lines.push("300 ButtonControl \"Save as\" @10,10".to_string());
        let out = render_snapshot(&lines, 40, "save", false);
        assert!(
            out.contains("300 Button ") && out.starts_with("window \"X\""),
            "{out}"
        );
    }

    // 2026-10-30: `radio|Submit` matched nothing; a bar now lists alternatives.
    #[test]
    fn snapshot_filter_takes_alternatives_split_by_a_bar() {
        let lines = vec![
            "window \"X\"".to_string(),
            "1 RadioButton \"Yes\" @5,5".to_string(),
            "2 ButtonControl \"Submit\" @6,6".to_string(),
            "3 ButtonControl \"Cancel\" @7,7".to_string(),
        ];
        let out = render_snapshot(&lines, 40, "radio|Submit", false);
        assert!(out.contains("1 Radio") && out.contains("2 Button"), "{out}");
        assert!(!out.contains("Cancel"), "{out}");
        let out = render_snapshot(&lines, 40, " radio | | SUBMIT ", false);
        assert!(out.contains("1 Radio") && out.contains("2 Button"), "{out}");
        // no bar: the one literal string, as before
        let out = render_snapshot(&lines, 40, "radio", false);
        assert!(out.contains("1 Radio") && !out.contains("Submit"), "{out}");
        // a literal bar in the text still matches when the filter is only bars
        let out = render_snapshot(&lines, 40, "|", false);
        assert!(out.contains("no element matches"), "{out}");
    }

    #[test]
    fn snapshot_default_is_small() {
        let lines: Vec<String> = (0..80).map(|i| format!("{i} x")).collect();
        let out = render_snapshot(&lines, 40, "", false);
        assert_eq!(out.lines().count(), 41, "40 items plus the truncation note");
        assert!(out.ends_with("(truncated, 40 more; pass filter= to narrow)"));
    }

    #[test]
    fn snapshot_drops_unusable_elements() {
        let lines: Vec<String> = [
            "window \"B\"",
            "0 ButtonControl \"\" @0,0",
            "1 ButtonControl \"\" [disabled] @0,0",
            "2 ButtonControl \"Maximize\" @0,0",
            "3 EditControl \"Address bar\" =\"x\" @10,60",
            "4 SliderControl \"\" @300,200",
            "5 ButtonControl \"\" [disabled] @400,60",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = render_snapshot(&lines, 40, "", false);
        assert!(
            out.contains("Address bar") && !out.contains("Maximize"),
            "{out}"
        );
        assert!(
            out.contains("4 Slider"),
            "a nameless but enabled on-screen element must survive"
        );
        assert!(!out.contains("[disabled]"));
    }

    #[test]
    fn empty_snapshot_says_what_to_do_instead() {
        let out = render_snapshot(&["window \"Steam\"".to_string()], 40, "", false);
        assert!(out.contains("read_text") && out.contains("x,y"), "{out}");
        let none = render_snapshot(&["window \"Steam\"".to_string()], 40, "zzz", false);
        assert!(none.contains("no element matches 'zzz'"), "{none}");
    }

    #[test]
    fn snapshot_lines_are_compact_by_default() {
        let lines: Vec<String> = [
            "window \"B\"",
            "3 EditControl \"Address bar\" =\"x\" @10,60",
            "7 CheckBoxControl \"Check me\" [on] @197,341",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = render_snapshot(&lines, 40, "", false);
        assert!(
            out.contains("3 Edit \"Address bar\" =\"x\"")
                && out.contains("7 CheckBox \"Check me\" [on]")
        );
        assert!(!out.contains('@'));
        assert!(render_snapshot(&lines, 40, "", true).contains("@197,341"));
    }

    // ---- element line format (core.snapshot) ----

    #[test]
    fn an_element_prints_role_name_flags_value_and_centre() {
        let mut e =
            Element::new("e", Role::CheckBox, "Remember me").at(Rect::new(100, 200, 140, 220));
        e.state.toggle = Some(Toggle::On);
        e.state.selected = true;
        e.state.expanded = Some(Expand::Collapsed);
        e.enabled = false;
        e.value = Some("v".repeat(70));
        let line = element_line(7, &e);
        assert_eq!(
            line,
            format!(
                "7 CheckBoxControl \"Remember me\" [disabled] [on] [selected] [collapsed] =\"{}...\" (70 chars; read_text shows all) @120,210",
                "v".repeat(60)
            )
        );
        let bare = Element::new("b", Role::Button, "OK");
        assert_eq!(element_line(0, &bare), "0 ButtonControl \"OK\" @0,0");
    }

    #[test]
    fn read_lists_a_window_through_the_backend_and_remembers_the_refs() {
        let kit = Kit::new();
        let w = kit.fake.add_window(WindowInfo::basic(
            "Notepad",
            "notepad.exe",
            5,
            Rect::from_xywh(0, 0, 800, 600),
        ));
        let tree = Element::new("root", Role::Window, "Notepad")
            .with_child(Element::new("save", Role::Button, "Save").at(Rect::new(10, 10, 50, 30)))
            .with_child(Element::new("pane", Role::Pane, "chrome"))
            .with_child(
                Element::new("name", Role::Edit, "File name")
                    .at(Rect::new(0, 40, 100, 60))
                    .valued("a.txt"),
            );
        kit.fake.set_tree(w, tree);
        let text = kit
            .computer
            .read_snapshot(Some("Notepad"), 40, "", false, false)
            .unwrap();
        assert_eq!(
            text,
            "window \"Notepad\"\n0 Button \"Save\"\n1 Edit \"File name\" =\"a.txt\""
        );
        let cached = kit.computer.element_refs().get(1, Some(w)).unwrap();
        assert_eq!(cached.name, "File name");
        assert_eq!(cached.center, (50, 50));
        assert_eq!(
            kit.computer.element_refs().get(0, None).unwrap().id.0,
            "save"
        );
        // a filter narrows what is printed but refs still number the full list
        let narrowed = kit
            .computer
            .read_snapshot(Some("Notepad"), 40, "file", false, false)
            .unwrap();
        assert_eq!(
            narrowed,
            "window \"Notepad\"\n1 Edit \"File name\" =\"a.txt\""
        );
    }

    /// A browser as Brave shows it on the Mac: its tab strip and toolbar come before the page in the
    /// tree, and every open tab is a radio button.
    fn brave(kit: &Kit) -> WindowRef {
        let w = kit.fake.add_window(WindowInfo::basic(
            "Quiz - Brave",
            "brave.exe",
            5,
            Rect::from_xywh(0, 0, 800, 600),
        ));
        let at = |y: i32| Rect::new(10, y, 200, y + 20);
        let tree = Element::new("root", Role::Window, "Quiz - Brave")
            .with_child(
                Element::new("tab1", Role::RadioButton, "Inbox (178) - Memory usage").at(at(5)),
            )
            .with_child(Element::new("tab2", Role::RadioButton, "Quiz - Brave").at(at(30)))
            .with_child(Element::new("back", Role::Button, "Back").at(at(55)))
            .with_child(
                Element::new("page", Role::Document, "Quiz")
                    .at(Rect::new(0, 80, 800, 600))
                    .with_child(Element::new("a", Role::RadioButton, "Paris").at(at(100)))
                    .with_child(Element::new("b", Role::RadioButton, "Rome").at(at(130))),
            );
        kit.fake.set_tree(w, tree);
        w
    }

    // 2026-10-30: read filter=radio listed the page's radios and the browser's tabs, which leaked other
    // sites' titles and shifted every index. The page comes first and the chrome stays out.
    #[test]
    fn read_in_a_browser_lists_the_page_and_leaves_the_tab_strip_out() {
        let kit = Kit::new();
        let w = brave(&kit);
        kit.fake.set_foreground(Some(w));
        let (out, _) = kit
            .step(json!({"action": "read", "filter": "radio"}))
            .unwrap();
        assert!(out.contains("0 RadioButton \"Paris\""), "{out}");
        assert!(out.contains("1 RadioButton \"Rome\""), "{out}");
        assert!(!out.contains("Inbox (178)"), "{out}");
        assert!(
            out.contains(
                "(browser chrome: 3 tab strip and toolbar items left out; pass chrome=true"
            ),
            "{out}"
        );
        // press-by-number targets the page's first radio
        assert_eq!(
            kit.computer.element_refs().get(0, Some(w)).unwrap().name,
            "Paris"
        );
    }

    #[test]
    fn read_in_a_browser_with_chrome_true_lists_the_page_first_then_the_chrome() {
        let kit = Kit::new();
        let w = brave(&kit);
        kit.fake.set_foreground(Some(w));
        let (out, _) = kit
            .step(json!({"action": "read", "filter": "radio", "chrome": true}))
            .unwrap();
        let at = |needle: &str| {
            out.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {out}"))
        };
        assert!(
            at("Paris") < at("Rome") && at("Rome") < at("Inbox (178)"),
            "{out}"
        );
        assert!(out.contains("(browser chrome: items 2 to 4"), "{out}");
    }

    // a window with no web view is listed as before, no note
    #[test]
    fn a_native_window_has_no_browser_chrome_note() {
        let kit = Kit::new();
        let w = kit.fake.add_window(WindowInfo::basic(
            "App",
            "app.exe",
            5,
            Rect::from_xywh(0, 0, 80, 60),
        ));
        kit.fake.set_tree(
            w,
            Element::new("root", Role::Window, "App")
                .with_child(Element::new("ok", Role::Button, "OK").at(Rect::new(0, 0, 10, 10))),
        );
        let (out, _) = kit.step(json!({"action": "read", "text": "App"})).unwrap();
        assert!(
            out.contains("0 Button \"OK\"") && !out.contains("browser chrome"),
            "{out}"
        );
    }

    #[test]
    fn a_pane_with_a_pattern_counts_as_interactive() {
        let kit = Kit::new();
        let w = kit.fake.add_window(WindowInfo::basic(
            "App",
            "app.exe",
            5,
            Rect::from_xywh(0, 0, 80, 60),
        ));
        let mut pane = Element::new("p", Role::Pane, "Clickable").at(Rect::new(0, 0, 10, 10));
        pane.affordances.push(Affordance::Invoke);
        kit.fake.set_tree(
            w,
            Element::new("root", Role::Window, "App").with_child(pane),
        );
        let text = kit
            .computer
            .read_snapshot(Some("App"), 40, "", false, false)
            .unwrap();
        assert!(text.contains("0 Pane \"Clickable\""), "{text}");
    }

    #[test]
    fn reading_a_vanished_window_is_a_target_error() {
        let kit = Kit::new();
        let err = kit
            .computer
            .read_snapshot(Some("hwnd:99999"), 40, "", false, false)
            .unwrap_err();
        assert!(matches!(err, StepError::Target(_)));
        assert_eq!(err.message(), "window handle unavailable; refresh windows");
    }
}
