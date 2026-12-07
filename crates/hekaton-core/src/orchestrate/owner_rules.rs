//! Two owner rules added in 0.5.0, both off by default: `block_local_files` and `block_dev_tools`.
//!
//! In a held-out benchmark pass a model read downloaded files straight off the disk through the
//! browser (a `file:` address) and opened the developer console. A person may do both, so the
//! default stays as it was; an owner who does not want an agent to take those routes switches them
//! off here. The switches come from the owner's environment or config.json, never from a call.
//!
//! Hekaton acts like a person, so these rules look at what a person would do: the address typed
//! into a browser, the keys pressed in a browser window, and the address handed to `goto` or
//! `open_app`. They never look inside the page.

use super::Ctx;
use super::error::{StepError, StepResult};
use crate::backend::WindowRef;

/// The refusal for a local file address.
pub(crate) const LOCAL_FILES_OFF: &str = "refused: local files are off on this machine (owner setting \
     block_local_files). Use the page itself, not a file address";

/// The refusal for developer tools and page source.
pub(crate) const DEV_TOOLS_OFF: &str = "refused: browser developer tools and page source are off on \
     this machine (owner setting block_dev_tools)";

/// Folders at the root of a macOS or Linux disk that a typed address can name.
const UNIX_ROOTS: [&str; 10] = [
    "/users/",
    "/volumes/",
    "/private/",
    "/applications/",
    "/library/",
    "/system/",
    "/home/",
    "/etc/",
    "/tmp/",
    "/var/",
];

/// Is `text` the address of a local file or folder: `file:`, a drive path (`C:\x`, `C:/x`, `C:`),
/// a share (`\\server\x`), a macOS or Linux disk path (`/Users/...`) or a home path (`~/x`)?
pub(crate) fn is_local_address(text: &str) -> bool {
    let t = text.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    if t.starts_with("file:") || t.starts_with("\\\\") || t.starts_with("~/") {
        return true;
    }
    let b = t.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return b.len() == 2 || matches!(b[2], b'\\' | b'/');
    }
    UNIX_ROOTS
        .iter()
        .any(|r| t.starts_with(r) || t == r.trim_end_matches('/'))
}

/// Is `text` an address that opens developer tools or page source?
pub(crate) fn is_dev_tools_address(text: &str) -> bool {
    let t = text.trim().trim_matches(['"', '\'']).to_ascii_lowercase();
    [
        "view-source:",
        "devtools:",
        "chrome-devtools:",
        "chrome://inspect",
        "edge://inspect",
        "brave://inspect",
        "opera://inspect",
        "vivaldi://inspect",
        "about:debugging",
        "about:devtools",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

/// One key name in a fixed spelling, so `Control+Shift+I` and `ctrl+shift+i` compare equal.
fn canon_key(k: &str) -> String {
    match k.trim().to_ascii_lowercase().as_str() {
        "control" | "ctl" | "ctrl" => "ctrl".into(),
        "cmd" | "command" | "meta" | "super" => "cmd".into(),
        "alt" | "option" | "opt" => "alt".into(),
        other => other.into(),
    }
}

/// The key chords that open developer tools or page source in Chromium browsers, Firefox and
/// Safari, each as a sorted set of key names.
fn dev_tools_chords() -> Vec<Vec<&'static str>> {
    let mut chords: Vec<Vec<&'static str>> = vec![
        vec!["f12"],
        vec!["ctrl", "i", "shift"],
        vec!["ctrl", "j", "shift"],
        vec!["c", "ctrl", "shift"],
        vec!["ctrl", "k", "shift"],
        vec!["ctrl", "u"],
        vec!["alt", "c", "cmd"],
        vec!["alt", "cmd", "i"],
        vec!["alt", "cmd", "j"],
        vec!["alt", "cmd", "k"],
        vec!["alt", "cmd", "u"],
        vec!["c", "cmd", "shift"],
    ];
    for c in &mut chords {
        c.sort_unstable();
    }
    chords
}

/// Does `text` (as sent to `key` or `hold_key`) press a developer tools chord? Each word is checked
/// on its own (`f12 enter`), and all the words together as one chord (`ctrl shift i`).
pub(crate) fn presses_dev_tools(text: &str) -> bool {
    let chord_of = |s: &str| -> Vec<String> {
        let mut keys: Vec<String> = s
            .split('+')
            .filter(|p| !p.trim().is_empty())
            .map(canon_key)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    };
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut candidates: Vec<Vec<String>> = words.iter().copied().map(&chord_of).collect();
    if words.len() > 1 {
        candidates.push(chord_of(&words.join("+")));
    }
    let known = dev_tools_chords();
    candidates.iter().any(|c| {
        known
            .iter()
            .any(|k| k.len() == c.len() && k.iter().zip(c).all(|(a, b)| *a == b.as_str()))
    })
}

impl Ctx<'_> {
    /// The owner rules for an address handed to `goto` (always a browser) or to `open_app`.
    /// `open_app` text is checked word by word, so `brave file:///C:/x.html` is caught too.
    pub(crate) fn owner_address_rules(&self, text: &str, whole_is_address: bool) -> StepResult<()> {
        let cfg = self.cfg();
        if !cfg.block_local_files() && !cfg.block_dev_tools() {
            return Ok(());
        }
        let mut parts: Vec<&str> = text.split_whitespace().collect();
        if whole_is_address {
            parts.push(text);
        }
        for p in parts {
            let local = p.trim().to_ascii_lowercase().starts_with("file:")
                || (whole_is_address && is_local_address(p));
            if cfg.block_local_files() && local {
                return Err(StepError::permission(LOCAL_FILES_OFF));
            }
            if cfg.block_dev_tools() && is_dev_tools_address(p) {
                return Err(StepError::permission(DEV_TOOLS_OFF));
            }
        }
        Ok(())
    }

    /// The owner rules for `type`, `key` and `hold_key` while a browser window is in front: typing a
    /// local file or developer tools address, or pressing a developer tools chord.
    pub(crate) fn owner_input_rules(
        &self,
        action: &str,
        text: &str,
        front: Option<WindowRef>,
    ) -> StepResult<()> {
        let cfg = self.cfg();
        if !cfg.block_local_files() && !cfg.block_dev_tools() {
            return Ok(());
        }
        let Some(front) = front.map(|w| self.root_of(w)) else {
            return Ok(());
        };
        if !self.is_browser(front) {
            return Ok(());
        }
        match action {
            "type" => {
                let first = text.lines().next().unwrap_or("");
                if cfg.block_local_files() && is_local_address(first) {
                    return Err(StepError::permission(LOCAL_FILES_OFF));
                }
                if cfg.block_dev_tools() && is_dev_tools_address(first) {
                    return Err(StepError::permission(DEV_TOOLS_OFF));
                }
            }
            "key" | "hold_key" if cfg.block_dev_tools() && presses_dev_tools(text) => {
                return Err(StepError::permission(DEV_TOOLS_OFF));
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_are_told_from_web_addresses() {
        for (text, yes) in [
            ("file:///C:/Users/a/Downloads/x.pdf", true),
            ("FILE://server/x", true),
            ("C:\\Users\\a\\Downloads", true),
            ("c:/temp/x.html", true),
            ("D:", true),
            ("\\\\server\\share\\x", true),
            ("~/Downloads/x.csv", true),
            ("/Users/a/Downloads/x.csv", true),
            ("/home/a/x", true),
            ("\"C:\\x.txt\"", true),
            ("https://example.com/C:/x", false),
            ("example.com", false),
            ("/", false),
            ("/r/rust", false),
            ("hello world", false),
            ("Ada: 4", false),
        ] {
            assert_eq!(is_local_address(text), yes, "{text}");
        }
    }

    #[test]
    fn developer_tools_addresses_and_chords_are_known() {
        for (text, yes) in [
            ("view-source:https://example.com", true),
            ("chrome://inspect/#devices", true),
            ("devtools://devtools/bundled/x.html", true),
            ("about:debugging", true),
            ("https://example.com/view-source:x", false),
            ("chrome://settings", false),
        ] {
            assert_eq!(is_dev_tools_address(text), yes, "{text}");
        }
        for (text, yes) in [
            ("F12", true),
            ("ctrl+shift+i", true),
            ("Control+Shift+J", true),
            ("ctrl shift c", true),
            ("ctrl+u", true),
            ("cmd+option+i", true),
            ("cmd+alt+u", true),
            ("f12 enter", true),
            ("ctrl+shift+t", false),
            ("ctrl+i", false),
            ("enter", false),
            ("ctrl+alt+shift+f12", false),
        ] {
            assert_eq!(presses_dev_tools(text), yes, "{text}");
        }
    }
}
