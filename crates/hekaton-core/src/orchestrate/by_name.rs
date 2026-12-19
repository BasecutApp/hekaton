//! `open_app` by the name a person says (2026-12-18, Skydive parity): "Downloads", "bluetooth
//! settings", "budget.xlsx". A person opens these from the Start menu, the Run box or Spotlight
//! without knowing where they live; a model used to click through Explorer or the Settings app to
//! get there, a picture and a turn per click.
//!
//! * A known folder by name opens through the shell's own name for it (`shell:Downloads`), which
//!   follows a folder that was moved to OneDrive.
//! * A Settings page by name opens its `ms-settings:` page directly (Windows), or its
//!   `x-apple.systempreferences:` page in System Settings (macOS 13 and later).
//! * A file name with an extension that is not a path is looked for in the person's own folders
//!   (Desktop, Documents, Downloads, Pictures, Videos, Music, OneDrive), newest first, then in the
//!   list of recently opened files. It opens in its default program.
//!
//! These are lookups only: what is found is launched by `do_open`'s own launch, with the owner's
//! command policy and the installer refusal applied to the found path.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::Ctx;
use super::error::{StepError, StepResult};
use super::open::is_installer;
use crate::backend::{AppTarget, LaunchSpec};
use crate::env::Env;
use crate::textutil::py_repr;

/// How long a search for a file by name may take, and how deep it goes.
const FIND_BUDGET: Duration = Duration::from_millis(1500);
const FIND_DEPTH: usize = 6;

/// Words around a name that add nothing ("the downloads folder", "open bluetooth settings page").
fn strip_words<'a>(text: &'a str, words: &[&str]) -> Vec<&'a str> {
    text.split_whitespace()
        .filter(|w| !words.contains(w))
        .collect()
}

fn lower_words(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .replace(['-', '_', ':', ','], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Known folders: Windows shell names and macOS paths under the home folder.
const WIN_FOLDERS: &[(&[&str], &str)] = &[
    (&["downloads", "download"], "shell:Downloads"),
    (&["documents", "my documents", "docs"], "shell:Personal"),
    (&["desktop"], "shell:Desktop"),
    (&["pictures", "my pictures"], "shell:My Pictures"),
    (&["music", "my music"], "shell:My Music"),
    (&["videos", "my videos"], "shell:My Video"),
    (&["recycle bin", "trash", "bin"], "shell:RecycleBinFolder"),
    (
        &["this pc", "my computer", "computer", "drives"],
        "shell:MyComputerFolder",
    ),
    (&["control panel"], "shell:ControlPanelFolder"),
    (
        &["home", "user folder", "profile", "home folder"],
        "shell:Profile",
    ),
    (&["onedrive"], "shell:OneDrive"),
    (&["recent", "recent files", "recent items"], "shell:Recent"),
    (&["startup", "startup folder"], "shell:Startup"),
    (&["fonts"], "shell:Fonts"),
    (&["all apps", "apps folder"], "shell:AppsFolder"),
    (&["network"], "shell:NetworkPlacesFolder"),
];

const MAC_FOLDERS: &[(&[&str], &str)] = &[
    (&["downloads", "download"], "~/Downloads"),
    (&["documents", "my documents", "docs"], "~/Documents"),
    (&["desktop"], "~/Desktop"),
    (&["pictures"], "~/Pictures"),
    (&["music"], "~/Music"),
    (&["movies", "videos"], "~/Movies"),
    (&["applications", "apps"], "/Applications"),
    (&["home", "home folder", "user folder"], "~"),
    (&["trash", "bin"], "~/.Trash"),
    (
        &["icloud drive", "icloud"],
        "~/Library/Mobile Documents/com~apple~CloudDocs",
    ),
];

/// The folder a name means: a `shell:` name on Windows, a path on macOS. `None` for anything else.
pub(crate) fn known_folder(name: &str, mac: bool, home: &str) -> Option<String> {
    let l = lower_words(name);
    let words = strip_words(&l, &["the", "my", "folder", "open"]);
    if words.is_empty() {
        return None;
    }
    let key = words.join(" ");
    let table = if mac { MAC_FOLDERS } else { WIN_FOLDERS };
    // "my documents" is listed whole too, before "my" is dropped
    let hit = table
        .iter()
        .find(|(names, _)| names.contains(&l.as_str()) || names.contains(&key.as_str()))?;
    let path = hit.1;
    Some(match path.strip_prefix('~') {
        Some(rest) if mac => format!("{}{rest}", home.trim_end_matches('/')),
        _ => path.to_string(),
    })
}

/// Settings pages and the `ms-settings:` page each opens.
const SETTINGS_PAGES: &[(&[&str], &str)] = &[
    (
        &["display", "screen", "resolution", "brightness"],
        "display",
    ),
    (&["sound", "audio", "speakers", "microphone input"], "sound"),
    (&["volume mixer"], "apps-volume"),
    (&["notifications"], "notifications"),
    (
        &["power", "battery", "sleep", "power and battery"],
        "powersleep",
    ),
    (&["storage", "disk space"], "storage"),
    (
        &["bluetooth", "devices", "bluetooth and devices"],
        "bluetooth",
    ),
    (
        &["printers", "printer", "printers and scanners"],
        "printers",
    ),
    (&["mouse"], "mousetouchpad"),
    (&["touchpad"], "devices-touchpad"),
    (&["typing", "keyboard"], "typing"),
    (&["wifi", "wi fi", "wireless"], "network-wifi"),
    (
        &["network", "internet", "network and internet"],
        "network-status",
    ),
    (&["ethernet"], "network-ethernet"),
    (&["vpn"], "network-vpn"),
    (&["proxy"], "network-proxy"),
    (&["hotspot", "mobile hotspot"], "network-mobilehotspot"),
    (&["airplane mode", "flight mode"], "network-airplanemode"),
    (
        &["personalization", "background", "wallpaper"],
        "personalization-background",
    ),
    (
        &["colors", "dark mode", "light mode", "accent color"],
        "personalization-colors",
    ),
    (&["themes"], "themes"),
    (&["lock screen"], "lockscreen"),
    (&["taskbar"], "taskbar"),
    (&["start", "start menu"], "personalization-start"),
    (
        &["apps", "installed apps", "apps and features", "uninstall"],
        "appsfeatures",
    ),
    (&["default apps", "default browser"], "defaultapps"),
    (&["startup apps"], "startupapps"),
    (&["accounts", "account", "your info"], "yourinfo"),
    (
        &["sign in options", "password", "pin", "windows hello"],
        "signinoptions",
    ),
    (
        &["date", "time", "date and time", "clock", "time zone"],
        "dateandtime",
    ),
    (
        &["language", "region", "language and region"],
        "regionlanguage",
    ),
    (&["accessibility", "ease of access"], "easeofaccess"),
    (&["privacy", "privacy and security"], "privacy"),
    (&["camera privacy", "camera access"], "privacy-webcam"),
    (
        &["microphone", "microphone privacy", "microphone access"],
        "privacy-microphone",
    ),
    (&["location"], "privacy-location"),
    (&["windows update", "update", "updates"], "windowsupdate"),
    (
        &["about", "system info", "about this pc", "pc name"],
        "about",
    ),
    (&["multitasking", "snap"], "multitasking"),
    (&["clipboard"], "clipboard"),
    (&["focus", "do not disturb", "focus assist"], "quiethours"),
    (&["night light"], "nightlight"),
    (&["game mode", "gaming"], "gaming-gamemode"),
    (&["graphics", "gpu"], "display-advancedgraphics"),
    (&["backup", "windows backup"], "backup"),
    (&["recovery", "reset this pc"], "recovery"),
    (&["activation"], "activation"),
    (&["troubleshoot"], "troubleshoot"),
    (&["remote desktop"], "remotedesktop"),
    (
        &["for developers", "developer mode", "developers"],
        "developers",
    ),
    (
        &["windows security", "security", "defender", "antivirus"],
        "windowsdefender",
    ),
];

/// The `ms-settings:` address a request for a Settings page means. Only a request that says
/// "settings" (or already is an `ms-settings:` address) counts; bare "settings" is the app itself and
/// left to the normal launch.
pub(crate) fn settings_page(name: &str) -> Option<String> {
    let t = name.trim();
    if t.len() > 12 && t[..12].eq_ignore_ascii_case("ms-settings:") {
        let page = &t[12..];
        return page
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
            .then(|| format!("ms-settings:{}", page.to_lowercase()));
    }
    let l = lower_words(t);
    let words: Vec<&str> = l.split_whitespace().collect();
    if !words.iter().any(|w| matches!(*w, "settings" | "setting")) {
        return None;
    }
    let key = strip_words(
        &l,
        &[
            "settings", "setting", "windows", "open", "page", "the", "my",
        ],
    )
    .join(" ");
    // "windows update settings" and "windows security settings" keep their first word
    let whole = strip_words(&l, &["settings", "setting", "open", "page", "the", "my"]).join(" ");
    if key.is_empty() {
        return None;
    }
    SETTINGS_PAGES
        .iter()
        .find(|(names, _)| names.contains(&whole.as_str()))
        .or_else(|| {
            SETTINGS_PAGES
                .iter()
                .find(|(names, _)| names.contains(&key.as_str()))
        })
        .map(|(_, page)| format!("ms-settings:{page}"))
}

/// The address prefix of a System Settings page on the Mac.
const MAC_PREFIX: &str = "x-apple.systempreferences:";

/// System Settings pages on the Mac (macOS 13 Ventura and later) and the address after
/// [`MAC_PREFIX`] each opens. The same names as [`SETTINGS_PAGES`] where the Mac has such a page,
/// plus Mac names ("trackpad", "dock", "login items", "screen recording"). Sources, 2026-12-18:
/// identifiers read from System Settings' own bundle (github.com/bvanpeski/SystemPreferences,
/// macOS 13 and 14; gist rmcdongit f66ff91e, a macOS 26.2 scan; github.com/jaywcjlove/
/// SystemSettings-URLs-macOS) and macmost.com/mac-settings-links (macOS 15.2). Rows marked
/// "likely" have one such source; the rest have two or more. None has run on a Mac from here: the
/// Mac hand-off (`mac-handoff.md`) opens each one.
const MAC_SETTINGS_PAGES: &[(&[&str], &str)] = &[
    (
        &[
            "display",
            "displays",
            "screen",
            "resolution",
            "brightness",
            "night light",
            "night shift",
        ],
        "com.apple.Displays-Settings.extension",
    ),
    (
        &[
            "sound",
            "audio",
            "speakers",
            "microphone input",
            "volume mixer",
        ],
        "com.apple.Sound-Settings.extension",
    ),
    (
        &["notifications"],
        "com.apple.Notifications-Settings.extension",
    ),
    (
        &[
            "power",
            "battery",
            "sleep",
            "power and battery",
            "energy",
            "energy saver",
        ],
        "com.apple.Battery-Settings.extension",
    ),
    (&["storage", "disk space"], "com.apple.settings.Storage"),
    (
        &["bluetooth", "devices", "bluetooth and devices"],
        "com.apple.BluetoothSettings",
    ),
    (
        &["printers", "printer", "printers and scanners", "scanners"],
        "com.apple.Print-Scan-Settings.extension",
    ),
    (&["mouse"], "com.apple.Mouse-Settings.extension"),
    (
        &["touchpad", "trackpad"],
        "com.apple.Trackpad-Settings.extension",
    ),
    (
        &["typing", "keyboard"],
        "com.apple.Keyboard-Settings.extension",
    ),
    // likely: one source; another gives com.apple.Wi-Fi-Settings.extension
    (
        &["wifi", "wi fi", "wireless"],
        "com.apple.wifi-settings-extension",
    ),
    (
        &[
            "network",
            "internet",
            "network and internet",
            "ethernet",
            "proxy",
            "firewall",
        ],
        "com.apple.Network-Settings.extension",
    ),
    (
        &["vpn"],
        "com.apple.NetworkExtensionSettingsUI.NESettingsUIExtension",
    ),
    (
        &[
            "personalization",
            "background",
            "wallpaper",
            "desktop picture",
        ],
        "com.apple.Wallpaper-Settings.extension",
    ),
    // likely
    (
        &["screen saver", "screensaver"],
        "com.apple.ScreenSaver-Settings.extension",
    ),
    (
        &[
            "colors",
            "dark mode",
            "light mode",
            "accent color",
            "themes",
            "appearance",
        ],
        "com.apple.Appearance-Settings.extension",
    ),
    // likely
    (&["lock screen"], "com.apple.Lock-Screen-Settings.extension"),
    (
        &[
            "taskbar",
            "start",
            "start menu",
            "dock",
            "desktop and dock",
            "multitasking",
            "snap",
            "stage manager",
            "mission control",
            "hot corners",
            "default apps",
            "default browser",
        ],
        "com.apple.Desktop-Settings.extension",
    ),
    (
        &["startup apps", "login items", "login items and extensions"],
        "com.apple.LoginItems-Settings.extension",
    ),
    (
        &[
            "accounts",
            "account",
            "your info",
            "users",
            "users and groups",
        ],
        "com.apple.Users-Groups-Settings.extension",
    ),
    (
        &["apple id", "apple account", "icloud"],
        "com.apple.systempreferences.AppleIDSettings",
    ),
    (
        &[
            "sign in options",
            "password",
            "touch id",
            "touch id and password",
        ],
        "com.apple.Touch-ID-Settings.extension",
    ),
    (
        &["date", "time", "date and time", "clock", "time zone"],
        "com.apple.Date-Time-Settings.extension",
    ),
    (
        &["language", "region", "language and region"],
        "com.apple.Localization-Settings.extension",
    ),
    (
        &["accessibility", "ease of access"],
        "com.apple.Accessibility-Settings.extension",
    ),
    (
        &[
            "privacy",
            "privacy and security",
            "security",
            "windows security",
        ],
        "com.apple.settings.PrivacySecurity.extension",
    ),
    (
        &["camera privacy", "camera access"],
        "com.apple.settings.PrivacySecurity.extension?Privacy_Camera",
    ),
    (
        &["microphone", "microphone privacy", "microphone access"],
        "com.apple.settings.PrivacySecurity.extension?Privacy_Microphone",
    ),
    (
        &["location", "location services"],
        "com.apple.settings.PrivacySecurity.extension?Privacy_LocationServices",
    ),
    (
        &[
            "screen recording",
            "screen and system audio recording",
            "screen capture",
        ],
        "com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture",
    ),
    (
        &[
            "accessibility access",
            "accessibility privacy",
            "accessibility permission",
        ],
        "com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility",
    ),
    (
        &["input monitoring"],
        "com.apple.settings.PrivacySecurity.extension?Privacy_ListenEvent",
    ),
    // likely: may open only the top of Privacy & Security on some versions
    (
        &["full disk access"],
        "com.apple.settings.PrivacySecurity.extension?Privacy_AllFiles",
    ),
    (
        &[
            "windows update",
            "update",
            "updates",
            "software update",
            "macos update",
        ],
        "com.apple.Software-Update-Settings.extension",
    ),
    (
        &[
            "about",
            "system info",
            "about this pc",
            "about this mac",
            "pc name",
            "computer name",
        ],
        "com.apple.SystemProfiler.AboutExtension",
    ),
    (&["general"], "com.apple.systempreferences.GeneralSettings"),
    // likely
    (
        &["focus", "do not disturb", "focus assist"],
        "com.apple.Focus-Settings.extension",
    ),
    (
        &["backup", "time machine", "windows backup"],
        "com.apple.Time-Machine-Settings.extension",
    ),
    (
        &[
            "recovery",
            "reset this pc",
            "transfer or reset",
            "erase all content and settings",
        ],
        "com.apple.Transfer-Reset-Settings.extension",
    ),
    (
        &[
            "remote desktop",
            "sharing",
            "screen sharing",
            "file sharing",
        ],
        "com.apple.Sharing-Settings.extension",
    ),
    (
        &["siri", "apple intelligence", "apple intelligence and siri"],
        "com.apple.Siri-Settings.extension",
    ),
    // likely
    (
        &["control center", "menu bar"],
        "com.apple.ControlCenter-Settings.extension",
    ),
    // likely
    (&["screen time"], "com.apple.Screen-Time-Settings.extension"),
    // likely
    (
        &["spotlight", "search"],
        "com.apple.Spotlight-Settings.extension",
    ),
    (
        &["startup disk"],
        "com.apple.Startup-Disk-Settings.extension",
    ),
    (
        &["internet accounts", "mail accounts"],
        "com.apple.Internet-Accounts-Settings.extension",
    ),
];

/// The `x-apple.systempreferences:` address a request for a System Settings page means on the Mac.
/// Like [`settings_page`], only a request that says "settings" or "preferences" (or already is
/// such an address) counts; bare "settings" is the app itself.
pub(crate) fn mac_settings_page(name: &str) -> Option<String> {
    let t = name.trim();
    let n = MAC_PREFIX.len();
    if t.len() > n && t.is_char_boundary(n) && t[..n].eq_ignore_ascii_case(MAC_PREFIX) {
        let page = &t[n..];
        return page
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '?' | '_'))
            .then(|| format!("{MAC_PREFIX}{page}"));
    }
    let l = lower_words(t);
    let words: Vec<&str> = l.split_whitespace().collect();
    if !words
        .iter()
        .any(|w| matches!(*w, "settings" | "setting" | "preferences" | "preference"))
    {
        return None;
    }
    let noise = [
        "settings",
        "setting",
        "preferences",
        "preference",
        "system",
        "mac",
        "macos",
        "open",
        "page",
        "pane",
        "the",
        "my",
    ];
    let key = strip_words(&l, &noise).join(" ");
    // "windows update settings" and "mac update" keep their first word when the table has it
    let whole = strip_words(&l, &noise[..2]).join(" ");
    let whole = strip_words(&whole, &["open", "page", "pane", "the", "my"]).join(" ");
    if key.is_empty() {
        return None;
    }
    MAC_SETTINGS_PAGES
        .iter()
        .find(|(names, _)| names.contains(&whole.as_str()))
        .or_else(|| {
            MAC_SETTINGS_PAGES
                .iter()
                .find(|(names, _)| names.contains(&key.as_str()))
        })
        .map(|(_, page)| format!("{MAC_PREFIX}{page}"))
}

/// Extensions never opened by name: programs and scripts start through their own paths only.
const NOT_BY_NAME: &[&str] = &[
    "exe", "lnk", "bat", "cmd", "ps1", "msi", "msix", "appx", "com", "scr", "vbs", "vbe", "js",
    "jse", "wsf", "wsh", "hta", "reg", "app", "pkg", "dmg", "sh", "command", "jar", "py",
];

/// Is `text` a bare file name ("budget.xlsx", "Q3 report.docx"): no folder in it, an extension of
/// letters and digits, and not a program?
pub(crate) fn is_bare_file_name(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
        return false;
    }
    let Some((stem, ext)) = t.rsplit_once('.') else {
        return false;
    };
    !stem.trim().is_empty()
        && (1..=5).contains(&ext.len())
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
        && ext.chars().any(|c| c.is_ascii_alphabetic())
        && !NOT_BY_NAME.contains(&ext.to_lowercase().as_str())
}

/// Folders never walked: program data, caches, version control, the bin.
fn skip_dir(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('$')
        || matches!(
            name.to_lowercase().as_str(),
            "appdata"
                | "node_modules"
                | "target"
                | "library"
                | "__pycache__"
                | "venv"
                | ".venv"
                | "site-packages"
                | "cache"
                | "caches"
        )
}

/// Where a person keeps their own files.
pub(crate) fn search_roots(env: &dyn Env, mac: bool) -> Vec<PathBuf> {
    let home = env
        .var(if mac { "HOME" } else { "USERPROFILE" })
        .filter(|h| !h.trim().is_empty());
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = &home {
        let home = Path::new(home);
        let names: &[&str] = if mac {
            &[
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Movies",
                "Music",
            ]
        } else {
            &[
                "Desktop",
                "Documents",
                "Downloads",
                "Pictures",
                "Videos",
                "Music",
            ]
        };
        roots.extend(names.iter().map(|n| home.join(n)));
        if mac {
            roots.push(home.join("Library/Mobile Documents/com~apple~CloudDocs"));
        }
    }
    if !mac {
        for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
            if let Some(od) = env.var(var).filter(|v| !v.trim().is_empty()) {
                let p = PathBuf::from(od);
                if !roots.contains(&p) {
                    roots.push(p);
                }
            }
        }
    }
    roots
}

/// The recently-opened list (Windows keeps a shortcut per file there).
pub(crate) fn recent_dir(env: &dyn Env, mac: bool) -> Option<PathBuf> {
    if mac {
        return None;
    }
    env.var("APPDATA")
        .filter(|v| !v.trim().is_empty())
        .map(|a| {
            Path::new(&a)
                .join("Microsoft")
                .join("Windows")
                .join("Recent")
        })
}

/// What a search for a file name found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// Files of that name, newest first.
    pub files: Vec<PathBuf>,
    /// A shortcut in the recently-opened list, when no file was found.
    pub recent: Option<PathBuf>,
    /// The walk stopped at its time or count limit.
    pub cut_short: bool,
}

/// Look for files named `name` (case does not matter) under `roots`, at most `depth` folders down,
/// for at most `budget`; then, if none, for `name.lnk` in `recent`.
pub(crate) fn find_file(
    name: &str,
    roots: &[PathBuf],
    recent: Option<&Path>,
    depth: usize,
    budget: Duration,
) -> Found {
    let want = name.trim().to_lowercase();
    let start = Instant::now();
    let mut found: Vec<(PathBuf, SystemTime)> = Vec::new();
    let mut seen_entries = 0usize;
    let mut cut_short = false;
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> =
        roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut visited: Vec<PathBuf> = Vec::new();
    'walk: while let Some((dir, d)) = queue.pop_front() {
        if visited.contains(&dir) {
            continue;
        }
        visited.push(dir.clone());
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            seen_entries += 1;
            if seen_entries > 200_000 || start.elapsed() > budget {
                cut_short = true;
                break 'walk;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let fname = entry.file_name().to_string_lossy().to_string();
            if kind.is_dir() {
                if d < depth && !skip_dir(&fname) {
                    queue.push_back((entry.path(), d + 1));
                }
            } else if fname.to_lowercase() == want {
                let when = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                found.push((entry.path(), when));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.1));
    let files: Vec<PathBuf> = found.into_iter().map(|(p, _)| p).collect();
    let recent = if files.is_empty() {
        recent.and_then(|dir| {
            let lnk = format!("{want}.lnk");
            std::fs::read_dir(dir).ok()?.flatten().find_map(|e| {
                (e.file_name().to_string_lossy().to_lowercase() == lnk).then(|| e.path())
            })
        })
    } else {
        None
    };
    Found {
        files,
        recent,
        cut_short,
    }
}

impl Ctx<'_> {
    /// `open_app` on a name that is a known folder, a Settings page or a file name: open it and say
    /// what was opened. `None` when the text is none of these (the normal launch handles it).
    pub(crate) fn open_by_name(&self, text: &str, wait: f64) -> StepResult<Option<String>> {
        let mac = cfg!(target_os = "macos");
        let text = text.trim();
        let page = if mac {
            mac_settings_page(text)
        } else {
            settings_page(text)
        };
        if let Some(uri) = page {
            return self.open_settings_page(&uri, wait, mac).map(Some);
        }
        // an installed app of that name wins: "Photos" and "Music" are apps on some systems
        let installed = || {
            matches!(
                self.be().resolve_app(text).ok().flatten(),
                Some(AppTarget::Shortcut(_) | AppTarget::Packaged(_))
            )
        };
        let env = self.cfg().env();
        let home = env
            .var(if mac { "HOME" } else { "USERPROFILE" })
            .unwrap_or_default();
        if let Some(folder) = known_folder(text, mac, &home)
            && !installed()
        {
            return self.open_folder_path(&folder, wait).map(Some);
        }
        if !is_bare_file_name(text) || Path::new(text).exists() {
            return Ok(None);
        }
        // "notepad notes.txt" is a program and its argument
        if let Some((first, _)) = text.split_once(char::is_whitespace)
            && self.be().resolve_app(first).ok().flatten().is_some()
        {
            return Ok(None);
        }
        let roots = search_roots(env, mac);
        let found = find_file(
            text,
            &roots,
            recent_dir(env, mac).as_deref(),
            FIND_DEPTH,
            FIND_BUDGET,
        );
        let (path, more) = match (found.files.first(), &found.recent) {
            (Some(p), _) => (p.clone(), found.files.len() - 1),
            (None, Some(r)) => (r.clone(), 0),
            (None, None) => {
                let where_ = if mac {
                    "Desktop, Documents, Downloads, Pictures, Movies, Music or iCloud Drive"
                } else {
                    "Desktop, Documents, Downloads, Pictures, Videos, Music, OneDrive or the recent files"
                };
                let cut = if found.cut_short {
                    " (the search stopped at its time limit)"
                } else {
                    ""
                };
                return Err(StepError::target(format!(
                    "no file named {} in {where_}{cut}; nothing was opened. Give its full path, or \
                     list_files(text=folder, filter=...) to look",
                    py_repr(text)
                )));
            }
        };
        let shown = path.to_string_lossy().to_string();
        self.o.policy.check_command(&shown, "the launch string")?;
        if is_installer(&shown) && !self.cfg().profile().unrestricted() {
            return Err(StepError::permission(format!(
                "refused: {} is an installer, script or downloaded app; the owner opens those \
                 themselves",
                py_repr(&shown)
            )));
        }
        let target = if shown.to_lowercase().ends_with(".lnk") {
            AppTarget::Shortcut(shown.clone())
        } else {
            // through the shell's "open", not as a program: a document has no process of its own
            AppTarget::Other(shown.clone())
        };
        let opened = self.launch_and_wait(target, wait)?;
        let also = match more {
            0 => String::new(),
            1 => "; 1 older file has the same name, give its full path for that one".to_string(),
            n => format!("; {n} older files have the same name, give a full path for another"),
        };
        Ok(Some(format!("{opened} (found {shown}{also})")))
    }

    /// Launch `target` and bring the first new window forward. A document that opens as a tab of a
    /// program already running shows no new window: that is said, not treated as a failure.
    fn launch_and_wait(&self, target: AppTarget, wait: f64) -> StepResult<String> {
        let before: std::collections::BTreeSet<crate::backend::WindowRef> = self
            .c
            .window_refs()
            .list(false)?
            .iter()
            .map(|w| w.window)
            .collect();
        self.be().launch(&LaunchSpec {
            target,
            args: String::new(),
            deelevate: true,
        })?;
        let deadline = self.now() + wait;
        loop {
            self.sleep(0.05);
            let wins = self.c.window_refs().list(false)?;
            if let Some(w) = wins
                .iter()
                .find(|w| !w.cloaked && !before.contains(&w.window))
            {
                self.check_not_protected(w.window)?;
                self.be().bring_to_foreground(w.window)?;
                return Ok(format!("ok opened in w{} \"{}\"", w.reference, w.title));
            }
            if self.now() >= deadline {
                return Ok(format!(
                    "ok started it; no new window showed within {wait:.0}s (it may have opened as \
                     a tab of a program already running): list_windows to find it, do not open \
                     it again"
                ));
            }
        }
    }

    /// Open a Settings page and bring its window forward. The Settings app shows one window, so
    /// an open one changes page instead of a new one appearing. On the Mac that window is System
    /// Settings' (`com.apple.systempreferences`), titled with the page's name.
    fn open_settings_page(&self, uri: &str, wait: f64, mac: bool) -> StepResult<String> {
        self.be().launch(&LaunchSpec {
            target: AppTarget::Other(uri.to_string()),
            args: String::new(),
            deelevate: true,
        })?;
        let deadline = self.now() + wait;
        loop {
            self.sleep(0.05);
            let wins = self.c.window_refs().list(false)?;
            let settings_window = |w: &&super::refs::WindowLine| {
                if mac {
                    w.process
                        .eq_ignore_ascii_case("com.apple.systempreferences")
                        || w.process.eq_ignore_ascii_case("System Settings")
                } else {
                    w.title.trim().eq_ignore_ascii_case("settings")
                }
            };
            if let Some(w) = wins.iter().filter(|w| !w.cloaked).find(settings_window) {
                self.check_not_protected(w.window)?;
                self.be().bring_to_foreground(w.window)?;
                return Ok(format!(
                    "ok opened {uri} in w{} \"{}\"",
                    w.reference, w.title
                ));
            }
            if self.now() >= deadline {
                return Err(StepError::target(format!(
                    "{uri} was started but no {} window showed within {wait:.0}s; do not \
                     open it again, call list_windows in a moment",
                    if mac { "System Settings" } else { "Settings" }
                )));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::MapEnv;
    use crate::testutil::TempDir;

    #[test]
    fn folder_names_mean_the_shells_own_folders() {
        assert_eq!(
            known_folder("Downloads", false, "").as_deref(),
            Some("shell:Downloads")
        );
        assert_eq!(
            known_folder("my documents", false, "").as_deref(),
            Some("shell:Personal")
        );
        assert_eq!(
            known_folder("the Recycle Bin", false, "").as_deref(),
            Some("shell:RecycleBinFolder")
        );
        assert_eq!(
            known_folder("downloads folder", false, "").as_deref(),
            Some("shell:Downloads")
        );
        assert_eq!(
            known_folder("Downloads", true, "/Users/a").as_deref(),
            Some("/Users/a/Downloads")
        );
        assert_eq!(
            known_folder("Applications", true, "/Users/a").as_deref(),
            Some("/Applications")
        );
        for other in ["Brave", "notepad", "Downloads Manager Pro", "", "settings"] {
            assert_eq!(known_folder(other, false, ""), None, "{other}");
        }
    }

    #[test]
    fn a_settings_page_needs_the_word_settings() {
        assert_eq!(
            settings_page("Bluetooth settings").as_deref(),
            Some("ms-settings:bluetooth")
        );
        assert_eq!(
            settings_page("settings: display").as_deref(),
            Some("ms-settings:display")
        );
        assert_eq!(
            settings_page("open the Wi-Fi settings page").as_deref(),
            Some("ms-settings:network-wifi")
        );
        assert_eq!(
            settings_page("Windows Update settings").as_deref(),
            Some("ms-settings:windowsupdate")
        );
        assert_eq!(
            settings_page("dark mode settings").as_deref(),
            Some("ms-settings:personalization-colors")
        );
        assert_eq!(
            settings_page("ms-settings:sound").as_deref(),
            Some("ms-settings:sound")
        );
        assert_eq!(settings_page("ms-settings:sound&x=1"), None);
        // the app itself, and words without "settings", are not pages
        for other in [
            "Settings",
            "settings",
            "Bluetooth",
            "display",
            "teleport settings",
        ] {
            assert_eq!(settings_page(other), None, "{other}");
        }
    }

    #[test]
    fn a_mac_settings_page_opens_by_the_same_names_and_mac_ones() {
        let p = |t: &str| mac_settings_page(t);
        let at = |page: &str| Some(format!("{MAC_PREFIX}{page}"));
        assert_eq!(p("Bluetooth settings"), at("com.apple.BluetoothSettings"));
        assert_eq!(
            p("settings: display"),
            at("com.apple.Displays-Settings.extension")
        );
        assert_eq!(
            p("open the Wi-Fi settings page"),
            at("com.apple.wifi-settings-extension")
        );
        assert_eq!(
            p("dark mode settings"),
            at("com.apple.Appearance-Settings.extension")
        );
        assert_eq!(
            p("trackpad preferences"),
            at("com.apple.Trackpad-Settings.extension")
        );
        assert_eq!(
            p("Dock settings"),
            at("com.apple.Desktop-Settings.extension")
        );
        assert_eq!(
            p("screen recording settings"),
            at("com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture")
        );
        assert_eq!(
            p("system settings software update"),
            at("com.apple.Software-Update-Settings.extension")
        );
        assert_eq!(
            p("Windows Update settings"),
            at("com.apple.Software-Update-Settings.extension")
        );
        assert_eq!(
            p("about this mac settings"),
            at("com.apple.SystemProfiler.AboutExtension")
        );
        assert_eq!(
            p("x-apple.systempreferences:com.apple.Sound-Settings.extension"),
            at("com.apple.Sound-Settings.extension")
        );
        assert_eq!(p("x-apple.systempreferences:com.apple.x;rm -rf"), None);
        for other in [
            "Settings",
            "System Settings",
            "settings",
            "Bluetooth",
            "display",
            "teleport settings",
        ] {
            assert_eq!(p(other), None, "{other}");
        }
    }

    #[test]
    fn every_mac_settings_page_is_a_plain_address() {
        for (names, page) in MAC_SETTINGS_PAGES {
            assert!(!names.is_empty());
            assert!(page.starts_with("com.apple."), "{page}");
            assert!(
                page.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '?' | '_')),
                "{page}"
            );
            for n in *names {
                assert_eq!(
                    *n,
                    lower_words(n),
                    "names are written as they are matched: {n}"
                );
            }
        }
    }

    #[test]
    fn a_bare_file_name_is_a_name_with_an_extension_and_no_folder() {
        for yes in [
            "budget.xlsx",
            "Q3 report.docx",
            "notes.TXT",
            "photo.jpeg",
            "a.pdf",
        ] {
            assert!(is_bare_file_name(yes), "{yes}");
        }
        for no in [
            "notepad",
            "notepad.exe",
            "setup.msi",
            "run.bat",
            "C:\\a\\b.txt",
            "docs/a.txt",
            "https://x.com",
            "v1.2",
            ".env",
            "x.",
            "Hermes",
            "script.ps1",
        ] {
            assert!(!is_bare_file_name(no), "{no}");
        }
    }

    #[test]
    fn a_file_is_found_by_name_newest_first_and_hidden_folders_are_skipped() {
        let tmp = TempDir::new("by-name");
        let docs = tmp.path().join("Documents");
        let deep = docs.join("2026").join("q3");
        let hidden = docs.join(".git");
        for d in [&deep, &hidden] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(docs.join("Budget.xlsx"), "old").unwrap();
        std::fs::write(hidden.join("budget.xlsx"), "no").unwrap();
        std::thread::sleep(Duration::from_millis(30));
        std::fs::write(deep.join("budget.xlsx"), "new").unwrap();
        let f = find_file(
            "budget.xlsx",
            std::slice::from_ref(&docs),
            None,
            6,
            Duration::from_secs(5),
        );
        assert_eq!(
            f.files,
            vec![deep.join("budget.xlsx"), docs.join("Budget.xlsx")]
        );
        assert!(!f.cut_short);
        // too deep is not looked at
        let f = find_file(
            "budget.xlsx",
            std::slice::from_ref(&docs),
            None,
            1,
            Duration::from_secs(5),
        );
        assert_eq!(f.files, vec![docs.join("Budget.xlsx")]);
        // nothing on disk: the recently-opened list
        let recent = tmp.path().join("Recent");
        std::fs::create_dir_all(&recent).unwrap();
        std::fs::write(recent.join("Plan.docx.lnk"), "lnk").unwrap();
        let f = find_file(
            "plan.docx",
            &[docs],
            Some(&recent),
            6,
            Duration::from_secs(5),
        );
        assert!(f.files.is_empty());
        assert_eq!(f.recent, Some(recent.join("Plan.docx.lnk")));
    }

    #[test]
    fn the_roots_are_the_persons_own_folders() {
        let env = MapEnv::new()
            .with("USERPROFILE", "C:\\Users\\a")
            .with("OneDrive", "C:\\Users\\a\\OneDrive");
        let r = search_roots(&env, false);
        assert!(r.contains(&Path::new("C:\\Users\\a").join("Downloads")));
        assert!(r.contains(&PathBuf::from("C:\\Users\\a\\OneDrive")));
        assert_eq!(r.len(), 7);
        assert!(search_roots(&MapEnv::new(), false).is_empty());
    }
}
