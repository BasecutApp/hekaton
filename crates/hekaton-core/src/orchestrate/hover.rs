//! What a hover opened. `mouse_move` is how a person opens a menu bar's menus or a tooltip, and the
//! reply now names what came up and where: `moved to [304, 208]; now shows 'Security' [350, 234],
//! 'Appearance' [350, 260]`.
//!
//! 2026-12-17: menus in web pages are usually made of buttons, and the "new text" report lists plain
//! text only, so a model hovering along a menu bar needed one reply and one picture per menu (15.6
//! to 41.3 s for a task a person does in 5). With this, one call can hover every menu and read them
//! all.

use std::collections::HashSet;

use super::Ctx;
use super::snapshot::one_line;
use crate::backend::{Element, WindowRef};
use crate::textutil::py_repr;

/// The most entries one hover lists.
const SHOWN: usize = 12;
/// The longest entry.
const NAME_CHARS: usize = 40;
/// After this many hovers in a row that opened nothing, the rest of the call is not watched: a game
/// that only moves the pointer must not pay for a read per move.
const IDLE_MOVES: u32 = 2;

/// The names a window showed at the last look, while a call hovers.
pub(super) struct HoverWatch {
    window: WindowRef,
    names: HashSet<String>,
    idle: u32,
}

fn name_of(e: &Element) -> Option<String> {
    let name = one_line(&e.name);
    let drawn = e.rect.is_some_and(|r| r.width() > 0 && r.height() > 0);
    // no letters: a clock or a counter, which changes by itself
    (drawn && name.chars().any(char::is_alphabetic)).then_some(name)
}

impl Ctx<'_> {
    /// Start watching `window` for what the hovers of this call open.
    pub(super) fn hover_watch(&self, window: WindowRef) -> Option<HoverWatch> {
        let names = self.named_raw(window)?.iter().filter_map(name_of).collect();
        Some(HoverWatch {
            window,
            names,
            idle: 0,
        })
    }

    /// `; now shows ...` for what came up since the last look, or nothing. Ends the watch when
    /// hovering opens nothing here.
    pub(super) fn hover_shows(&self, slot: &mut Option<HoverWatch>) -> String {
        let Some(watch) = slot.as_mut() else {
            return String::new();
        };
        let Some(now) = self.named_raw(watch.window) else {
            *slot = None;
            return String::new();
        };
        let names: HashSet<String> = now.iter().filter_map(name_of).collect();
        let new: Vec<Element> = now
            .into_iter()
            .filter(|e| name_of(e).is_some_and(|n| !watch.names.contains(&n)))
            .collect();
        watch.names = names;
        let mut told: HashSet<String> = HashSet::new();
        let mut shown: Vec<String> = Vec::new();
        if !new.is_empty() {
            for e in self.visible_static(watch.window, new) {
                let (Some(name), Some(r)) = (name_of(&e), e.rect) else {
                    continue;
                };
                if told.insert(name.clone()) {
                    let c = r.center();
                    let short: String = name.chars().take(NAME_CHARS).collect();
                    shown.push(format!("{} {}", py_repr(&short), self.pt(c.x, c.y)));
                }
            }
        }
        if shown.is_empty() {
            watch.idle += 1;
            if watch.idle >= IDLE_MOVES {
                *slot = None;
            }
            return String::new();
        }
        watch.idle = 0;
        let more = shown.len().saturating_sub(SHOWN);
        shown.truncate(SHOWN);
        let more = if more > 0 {
            format!(" (+{more} more)")
        } else {
            String::new()
        };
        format!("; now shows {}{more}", shown.join(", "))
    }
}
