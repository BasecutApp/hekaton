//! Named commands and the keyboard shortcut each app uses for them (2026-12-18, Skydive parity).
//!
//! Why: a person who knows a program presses Ctrl+T for a new tab, Ctrl+Shift+N for a new folder
//! and Ctrl+Enter to send, instead of hunting through menus. A model driving hekaton often clicks
//! instead, which costs a picture and a turn per click and misses when the layout moves. The
//! `shortcut` action takes the name of a command ("new tab", "reply all", "new folder"), finds the
//! program in front (or the one named), and presses that program's own shortcut through the `key`
//! action, so every key check (the person-input wait, the allowlist, ask-first) still applies.
//!
//! The tables are data, read in order: a web app in a browser tab (Gmail, Google Docs), the program
//! itself (Explorer, Word, Slack), its family (every browser), the keys most programs share, then
//! the system's own (Windows or macOS). The first table that knows a name wins, so Windows
//! Terminal's Ctrl+Shift+C beats the general Ctrl+C, which would stop the running command there.
//!
//! A chord is written for Windows. The Mac chord is the same with Ctrl read as Command unless the
//! entry gives its own; `-` means the command has no shortcut on that system. Commands that send,
//! delete or leave something are marked `ask`: with ask-first on, the person says yes before the
//! keys go out, exactly like a click on a Send or Delete button.

use crate::keys::Platform;

/// One command of one program.
#[derive(Debug, Clone, Copy)]
pub struct Cmd {
    /// The name a caller uses, lowercase.
    pub name: &'static str,
    /// Other names for it.
    pub also: &'static [&'static str],
    /// The Windows chord, `-` when there is none. Space-separated chords are pressed in turn.
    pub win: &'static str,
    /// The Mac chord: empty means the Windows one with ctrl read as cmd, `-` means none.
    pub mac: &'static str,
    /// Sends, deletes or leaves something: asked about first when ask-first is on.
    pub ask: bool,
}

const fn c(
    name: &'static str,
    also: &'static [&'static str],
    win: &'static str,
    mac: &'static str,
) -> Cmd {
    Cmd {
        name,
        also,
        win,
        mac,
        ask: false,
    }
}

const fn ask(
    name: &'static str,
    also: &'static [&'static str],
    win: &'static str,
    mac: &'static str,
) -> Cmd {
    Cmd {
        name,
        also,
        win,
        mac,
        ask: true,
    }
}

/// The commands of one program, family or system.
#[derive(Debug)]
pub struct AppKeys {
    /// What the reply calls it.
    pub label: &'static str,
    /// Executable names (Windows) and bundle ids (macOS), lowercase. Empty: see `titles`/`always`.
    pub apps: &'static [&'static str],
    /// Words of a browser tab's title that mean this web app, lowercase.
    pub titles: &'static [&'static str],
    /// A caveat shown with the list.
    pub note: &'static str,
    /// Which systems it applies to: `None` both.
    pub only: Option<Platform>,
    /// The commands.
    pub cmds: &'static [Cmd],
}

/// Browsers by executable and bundle id.
pub const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "brave.exe",
    "firefox.exe",
    "opera.exe",
    "vivaldi.exe",
    "arc.exe",
    "com.apple.safari",
    "com.google.chrome",
    "com.microsoft.edgemac",
    "com.brave.browser",
    "org.mozilla.firefox",
    "com.operasoftware.opera",
    "com.vivaldi.vivaldi",
    "company.thebrowser.browser",
];

// ------------------------------------------------------------------------------------ web apps

const GMAIL: AppKeys = AppKeys {
    label: "Gmail",
    apps: &[],
    titles: &["gmail"],
    note: "single-letter keys need Gmail's Keyboard shortcuts setting on",
    only: None,
    cmds: &[
        c(
            "compose",
            &["new email", "new message", "write email"],
            "c",
            "c",
        ),
        c("reply", &[], "r", "r"),
        c("reply all", &[], "a", "a"),
        c("forward", &[], "f", "f"),
        c("archive", &[], "e", "e"),
        ask(
            "delete",
            &["trash", "delete email", "delete message"],
            "shift+3",
            "shift+3",
        ),
        // the key action asks about Ctrl+Enter itself
        c("send", &["send email", "send message"], "ctrl+enter", ""),
        c("search mail", &["search", "search email"], "/", "/"),
        c("mark read", &["mark as read"], "shift+i", "shift+i"),
        c("mark unread", &["mark as unread"], "shift+u", "shift+u"),
        c("go to inbox", &["inbox"], "g i", "g i"),
        c("go to sent", &["sent mail", "sent"], "g t", "g t"),
        c("go to drafts", &["drafts"], "g d", "g d"),
        c(
            "older conversation",
            &["next email", "next conversation"],
            "j",
            "j",
        ),
        c(
            "newer conversation",
            &["previous email", "previous conversation"],
            "k",
            "k",
        ),
        c("open conversation", &["open email"], "o", "o"),
        c("back to list", &["back to inbox"], "u", "u"),
        c("select conversation", &["select email"], "x", "x"),
    ],
};

const GOOGLE_DOCS: AppKeys = AppKeys {
    label: "Google Docs",
    apps: &[],
    titles: &["google docs"],
    note: "",
    only: None,
    cmds: &[
        c("insert link", &["link", "add link"], "ctrl+k", ""),
        c(
            "comment",
            &["add comment", "insert comment"],
            "ctrl+alt+m",
            "",
        ),
        c("word count", &[], "ctrl+shift+c", ""),
        c("heading 1", &["title heading"], "ctrl+alt+1", ""),
        c("heading 2", &[], "ctrl+alt+2", ""),
        c("heading 3", &[], "ctrl+alt+3", ""),
        c("normal text", &["normal style"], "ctrl+alt+0", ""),
        c("numbered list", &[], "ctrl+shift+7", ""),
        c(
            "bulleted list",
            &["bullet list", "bullets"],
            "ctrl+shift+8",
            "",
        ),
        c("strikethrough", &[], "alt+shift+5", "cmd+shift+x"),
        c("clear formatting", &[], "ctrl+\\", ""),
        c("align center", &["center"], "ctrl+shift+e", ""),
        c("align left", &[], "ctrl+shift+l", ""),
        c("align right", &[], "ctrl+shift+r", ""),
        c("voice typing", &[], "ctrl+shift+s", ""),
        c("show shortcuts", &["keyboard shortcuts"], "ctrl+/", ""),
    ],
};

const GOOGLE_SHEETS: AppKeys = AppKeys {
    label: "Google Sheets",
    apps: &[],
    titles: &["google sheets"],
    note: "",
    only: None,
    cmds: &[
        c("insert date", &["today", "current date"], "ctrl+;", ""),
        c("select column", &[], "ctrl+space", "ctrl+space"),
        c("select row", &[], "shift+space", "shift+space"),
        c("next sheet", &[], "alt+down", "alt+down"),
        c("previous sheet", &[], "alt+up", "alt+up"),
        c("fill down", &[], "ctrl+d", ""),
        c("fill right", &[], "ctrl+r", ""),
        c("insert link", &["link"], "ctrl+k", ""),
        c("comment", &["add comment"], "ctrl+alt+m", ""),
        c("clear formatting", &[], "ctrl+\\", ""),
        c("format as currency", &["currency"], "ctrl+shift+4", ""),
        c("format as percent", &["percent"], "ctrl+shift+5", ""),
    ],
};

const YOUTUBE: AppKeys = AppKeys {
    label: "YouTube",
    apps: &[],
    titles: &["youtube"],
    note: "",
    only: None,
    cmds: &[
        c("play pause", &["play", "pause"], "k", "k"),
        c("full screen", &["fullscreen"], "f", "f"),
        c("mute", &["unmute"], "m", "m"),
        c("captions", &["subtitles"], "c", "c"),
        c("back 10 seconds", &["rewind"], "j", "j"),
        c(
            "forward 10 seconds",
            &["skip ahead", "fast forward"],
            "l",
            "l",
        ),
        c("next video", &[], "shift+n", "shift+n"),
        c("theater mode", &[], "t", "t"),
        c("faster", &["speed up"], "shift+.", "shift+."),
        c("slower", &["slow down"], "shift+,", "shift+,"),
    ],
};

// ------------------------------------------------------------------------------------ programs

const EXPLORER: AppKeys = AppKeys {
    label: "File Explorer",
    apps: &["explorer.exe"],
    titles: &[],
    note: "",
    only: Some(Platform::Windows),
    cmds: &[
        c("new folder", &[], "ctrl+shift+n", "-"),
        c("new window", &[], "ctrl+n", "-"),
        c("new tab", &[], "ctrl+t", "-"),
        c("rename", &[], "f2", "-"),
        c(
            "address bar",
            &["go to folder", "path bar", "location"],
            "alt+d",
            "-",
        ),
        c("search", &["search folder", "find file"], "ctrl+e", "-"),
        c(
            "up one folder",
            &["up", "parent folder", "go up"],
            "alt+up",
            "-",
        ),
        c("back", &[], "alt+left", "-"),
        c("forward", &[], "alt+right", "-"),
        c("properties", &[], "alt+enter", "-"),
        c("copy path", &["copy as path"], "ctrl+shift+c", "-"),
        c("preview pane", &[], "alt+p", "-"),
        c("details pane", &[], "alt+shift+p", "-"),
        ask("delete", &["recycle", "move to recycle bin"], "delete", "-"),
        ask(
            "delete permanently",
            &["permanently delete", "shift delete"],
            "shift+delete",
            "-",
        ),
    ],
};

const FINDER: AppKeys = AppKeys {
    label: "Finder",
    apps: &["com.apple.finder"],
    titles: &[],
    note: "",
    only: Some(Platform::Mac),
    cmds: &[
        c("new folder", &[], "-", "cmd+shift+n"),
        c("new window", &[], "-", "cmd+n"),
        c("new tab", &[], "-", "cmd+t"),
        c("rename", &[], "-", "enter"),
        c(
            "go to folder",
            &["address bar", "path bar", "location"],
            "-",
            "cmd+shift+g",
        ),
        c("search", &["search folder", "find file"], "-", "cmd+f"),
        c(
            "up one folder",
            &["up", "parent folder", "go up"],
            "-",
            "cmd+up",
        ),
        c("open", &["open item"], "-", "cmd+down"),
        c("back", &[], "-", "cmd+["),
        c("forward", &[], "-", "cmd+]"),
        c("get info", &["properties"], "-", "cmd+i"),
        c("quick look", &["preview"], "-", "space"),
        c("duplicate", &[], "-", "cmd+d"),
        c("show hidden files", &["hidden files"], "-", "cmd+shift+."),
        c("downloads", &["go to downloads"], "-", "cmd+alt+l"),
        c("desktop", &["go to desktop"], "-", "cmd+shift+d"),
        c("applications", &["go to applications"], "-", "cmd+shift+a"),
        c("home folder", &["go home"], "-", "cmd+shift+h"),
        c("eject", &[], "-", "cmd+e"),
        ask("delete", &["move to trash", "trash"], "-", "cmd+backspace"),
        ask(
            "delete permanently",
            &["delete immediately", "permanently delete"],
            "-",
            "cmd+alt+backspace",
        ),
    ],
};

const WORD: AppKeys = AppKeys {
    label: "Word",
    apps: &["winword.exe", "com.microsoft.word"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("save as", &[], "f12", "cmd+shift+s"),
        c("align center", &["center"], "ctrl+e", ""),
        c("align left", &[], "ctrl+l", ""),
        c("align right", &[], "ctrl+r", ""),
        c("justify", &[], "ctrl+j", ""),
        c("heading 1", &[], "ctrl+alt+1", "cmd+alt+1"),
        c("heading 2", &[], "ctrl+alt+2", "cmd+alt+2"),
        c("heading 3", &[], "ctrl+alt+3", "cmd+alt+3"),
        c("normal style", &["normal text"], "ctrl+shift+n", ""),
        c(
            "bulleted list",
            &["bullet list", "bullets"],
            "ctrl+shift+l",
            "",
        ),
        c("insert link", &["link", "hyperlink"], "ctrl+k", ""),
        c("page break", &[], "ctrl+enter", "cmd+enter"),
        c(
            "comment",
            &["new comment", "insert comment"],
            "ctrl+alt+m",
            "-",
        ),
        c(
            "spelling",
            &["spell check", "spelling and grammar"],
            "f7",
            "cmd+alt+l",
        ),
        c("word count", &[], "ctrl+shift+g", ""),
        c("track changes", &[], "ctrl+shift+e", ""),
        c(
            "bigger font",
            &["increase font size", "grow font"],
            "ctrl+shift+.",
            "",
        ),
        c(
            "smaller font",
            &["decrease font size", "shrink font"],
            "ctrl+shift+,",
            "",
        ),
        c("clear formatting", &[], "ctrl+space", "ctrl+space"),
        c("go to", &["go to page"], "ctrl+g", "cmd+alt+g"),
        c("superscript", &[], "ctrl+shift+=", ""),
        c("subscript", &[], "ctrl+=", ""),
        c("single spacing", &[], "ctrl+1", ""),
        c("double spacing", &[], "ctrl+2", ""),
    ],
};

const EXCEL: AppKeys = AppKeys {
    label: "Excel",
    apps: &["excel.exe", "com.microsoft.excel"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("save as", &[], "f12", "cmd+shift+s"),
        c("next sheet", &[], "ctrl+pagedown", "alt+right"),
        c("previous sheet", &[], "ctrl+pageup", "alt+left"),
        c("new sheet", &["insert sheet"], "shift+f11", "shift+f11"),
        c("edit cell", &[], "f2", "ctrl+u"),
        c("autosum", &["sum"], "alt+=", "cmd+shift+t"),
        c(
            "insert date",
            &["today", "current date"],
            "ctrl+;",
            "ctrl+;",
        ),
        c("insert time", &["current time"], "ctrl+shift+;", "cmd+;"),
        c("format cells", &[], "ctrl+1", ""),
        c(
            "filter",
            &["toggle filter", "autofilter"],
            "ctrl+shift+l",
            "cmd+shift+f",
        ),
        c("select column", &[], "ctrl+space", "ctrl+space"),
        c("select row", &[], "shift+space", "shift+space"),
        c(
            "insert cells",
            &["insert row", "insert column"],
            "ctrl+shift+=",
            "cmd+shift+=",
        ),
        c(
            "delete cells",
            &["delete row", "delete column"],
            "ctrl+-",
            "cmd+-",
        ),
        c("fill down", &[], "ctrl+d", ""),
        c("fill right", &[], "ctrl+r", ""),
        c(
            "make table",
            &["create table", "format as table"],
            "ctrl+t",
            "",
        ),
        c("chart", &["insert chart", "quick chart"], "alt+f1", "-"),
        c("recalculate", &["calculate"], "f9", "cmd+="),
        c("absolute reference", &["toggle reference"], "f4", "cmd+t"),
        c(
            "new line in cell",
            &["line break in cell"],
            "alt+enter",
            "ctrl+alt+enter",
        ),
        c("format as currency", &["currency"], "ctrl+shift+4", ""),
        c("format as percent", &["percent"], "ctrl+shift+5", ""),
        c("go to", &["go to cell"], "f5", "ctrl+g"),
        c("go to a1", &["first cell", "top left"], "ctrl+home", "-"),
        c("last cell", &["end of data"], "ctrl+end", "-"),
    ],
};

const POWERPOINT: AppKeys = AppKeys {
    label: "PowerPoint",
    apps: &["powerpnt.exe", "com.microsoft.powerpoint"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("new slide", &[], "ctrl+m", "cmd+shift+n"),
        c(
            "start slideshow",
            &["slideshow", "present", "play slideshow"],
            "f5",
            "cmd+shift+enter",
        ),
        c(
            "slideshow from here",
            &["present from current slide"],
            "shift+f5",
            "cmd+enter",
        ),
        c("duplicate", &["duplicate slide"], "ctrl+d", ""),
        c("group", &[], "ctrl+g", "cmd+alt+g"),
        c("ungroup", &[], "ctrl+shift+g", "cmd+alt+shift+g"),
        c(
            "end slideshow",
            &["end show", "stop slideshow"],
            "esc",
            "esc",
        ),
        c("save as", &[], "f12", "cmd+shift+s"),
    ],
};

const OUTLOOK: AppKeys = AppKeys {
    label: "Outlook",
    apps: &["outlook.exe", "olk.exe", "com.microsoft.outlook"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c(
            "new email",
            &["new message", "compose", "write email"],
            "ctrl+shift+m",
            "cmd+n",
        ),
        c("reply", &[], "ctrl+r", "cmd+r"),
        c("reply all", &[], "ctrl+shift+r", "cmd+shift+r"),
        c("forward", &[], "ctrl+f", "cmd+j"),
        ask(
            "send",
            &["send email", "send message"],
            "alt+s",
            "cmd+enter",
        ),
        c("mark read", &["mark as read"], "ctrl+q", "cmd+t"),
        c("mark unread", &["mark as unread"], "ctrl+u", "cmd+shift+t"),
        c("search mail", &["search"], "ctrl+e", "cmd+alt+f"),
        c("mail", &["go to mail", "inbox"], "ctrl+1", "cmd+1"),
        c("calendar", &["go to calendar"], "ctrl+2", "cmd+2"),
        c("people", &["contacts", "go to contacts"], "ctrl+3", "cmd+3"),
        c(
            "new appointment",
            &["new event", "new meeting"],
            "ctrl+shift+a",
            "-",
        ),
        c("address book", &[], "ctrl+shift+b", "-"),
        ask(
            "delete",
            &["delete email", "delete message"],
            "delete",
            "backspace",
        ),
    ],
};

const VSCODE: AppKeys = AppKeys {
    label: "VS Code",
    apps: &[
        "code.exe",
        "cursor.exe",
        "com.microsoft.vscode",
        "com.todesktop.230313mzl4w4u92",
    ],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("command palette", &["commands"], "ctrl+shift+p", ""),
        c(
            "quick open",
            &["go to file", "open file by name"],
            "ctrl+p",
            "",
        ),
        c("terminal", &["toggle terminal"], "ctrl+`", "ctrl+`"),
        c("sidebar", &["toggle sidebar"], "ctrl+b", ""),
        c(
            "find in files",
            &["search files", "search project"],
            "ctrl+shift+f",
            "",
        ),
        c("go to line", &[], "ctrl+g", "ctrl+g"),
        c("comment line", &["toggle comment"], "ctrl+/", ""),
        c("format document", &[], "shift+alt+f", "shift+alt+f"),
        c("split editor", &[], "ctrl+\\", ""),
        c("settings", &["preferences"], "ctrl+,", ""),
        c("close editor", &["close file"], "ctrl+w", ""),
        c("rename symbol", &[], "f2", "f2"),
        c("go to definition", &[], "f12", "f12"),
        c("extensions", &[], "ctrl+shift+x", ""),
        c("source control", &["git"], "ctrl+shift+g", ""),
        c("explorer", &["file tree"], "ctrl+shift+e", ""),
        c("zen mode", &[], "ctrl+k z", ""),
    ],
};

const WINDOWS_TERMINAL: AppKeys = AppKeys {
    label: "Terminal",
    apps: &["windowsterminal.exe"],
    titles: &[],
    note: "",
    only: Some(Platform::Windows),
    cmds: &[
        c("new tab", &[], "ctrl+shift+t", "-"),
        c("close tab", &[], "ctrl+shift+w", "-"),
        c("copy", &[], "ctrl+shift+c", "-"),
        c("paste", &[], "ctrl+shift+v", "-"),
        c("find", &["search"], "ctrl+shift+f", "-"),
        c("settings", &[], "ctrl+,", "-"),
        c("split pane", &["duplicate pane"], "alt+shift+d", "-"),
        c("command palette", &[], "ctrl+shift+p", "-"),
    ],
};

const MAC_TERMINAL: AppKeys = AppKeys {
    label: "Terminal",
    apps: &["com.apple.terminal", "com.googlecode.iterm2"],
    titles: &[],
    note: "",
    only: Some(Platform::Mac),
    cmds: &[
        c("new tab", &[], "-", "cmd+t"),
        c("new window", &[], "-", "cmd+n"),
        c("clear", &["clear screen"], "-", "cmd+k"),
    ],
};

const SLACK: AppKeys = AppKeys {
    label: "Slack",
    apps: &["slack.exe", "com.tinyspeck.slackmacgap"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c(
            "jump to",
            &["switch conversation", "go to channel", "quick switcher"],
            "ctrl+k",
            "",
        ),
        c("new message", &["compose"], "ctrl+n", ""),
        c("search", &[], "ctrl+g", ""),
        c("all unreads", &["unreads"], "ctrl+shift+a", ""),
        c("threads", &[], "ctrl+shift+t", ""),
        c("direct messages", &["dms"], "ctrl+shift+k", ""),
        c("mentions", &["activity"], "ctrl+shift+m", ""),
        c("upload file", &["attach file"], "ctrl+u", ""),
        c("mark all read", &[], "shift+esc", "shift+esc"),
        c("previous unread", &[], "alt+shift+up", "alt+shift+up"),
        c("next unread", &[], "alt+shift+down", "alt+shift+down"),
        c("edit last message", &[], "ctrl+up", ""),
        c("preferences", &["settings"], "ctrl+,", ""),
    ],
};

const DISCORD: AppKeys = AppKeys {
    label: "Discord",
    apps: &["discord.exe", "com.hnc.discord"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c(
            "jump to",
            &["quick switcher", "switch channel"],
            "ctrl+k",
            "",
        ),
        c(
            "mute",
            &["mute mic", "unmute"],
            "ctrl+shift+m",
            "cmd+shift+m",
        ),
        c("deafen", &["undeafen"], "ctrl+shift+d", "cmd+shift+d"),
        c("search", &[], "ctrl+f", ""),
        c("upload file", &["attach file"], "ctrl+shift+u", ""),
        c("emoji picker", &["emoji"], "ctrl+e", ""),
        c("previous channel", &[], "alt+up", "alt+up"),
        c("next channel", &[], "alt+down", "alt+down"),
        c("mark read", &["mark channel read"], "esc", "esc"),
    ],
};

const TEAMS: AppKeys = AppKeys {
    label: "Teams",
    apps: &[
        "ms-teams.exe",
        "teams.exe",
        "com.microsoft.teams2",
        "com.microsoft.teams",
    ],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("search", &[], "ctrl+e", ""),
        c("go to", &["jump to"], "ctrl+g", ""),
        c("new chat", &[], "ctrl+n", ""),
        c("mute", &["mute mic", "unmute"], "ctrl+shift+m", ""),
        c("camera", &["toggle camera", "video"], "ctrl+shift+o", ""),
        c("raise hand", &["lower hand"], "ctrl+shift+k", ""),
        c("share screen", &[], "ctrl+shift+e", ""),
        ask(
            "leave meeting",
            &["hang up", "end call"],
            "ctrl+shift+h",
            "",
        ),
        c("show shortcuts", &["keyboard shortcuts"], "ctrl+.", ""),
    ],
};

const ZOOM: AppKeys = AppKeys {
    label: "Zoom",
    apps: &["zoom.exe", "us.zoom.xos"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("mute", &["mute mic", "unmute"], "alt+a", "cmd+shift+a"),
        c(
            "camera",
            &["toggle camera", "video", "start video", "stop video"],
            "alt+v",
            "cmd+shift+v",
        ),
        c("share screen", &[], "alt+s", "cmd+shift+s"),
        c("chat", &[], "alt+h", "cmd+shift+h"),
        c("participants", &[], "alt+u", "cmd+u"),
        c("raise hand", &["lower hand"], "alt+y", "alt+y"),
        ask("record", &["start recording"], "alt+r", "cmd+shift+r"),
        ask("leave meeting", &["hang up", "end call"], "alt+q", "cmd+w"),
    ],
};

const SPOTIFY: AppKeys = AppKeys {
    label: "Spotify",
    apps: &["spotify.exe", "com.spotify.client"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("play pause", &["play", "pause"], "space", "space"),
        c("next track", &["next song", "skip"], "ctrl+right", ""),
        c("previous track", &["previous song"], "ctrl+left", ""),
        c("volume up", &["louder"], "ctrl+up", ""),
        c("volume down", &["quieter"], "ctrl+down", ""),
        c(
            "like song",
            &["save song", "like"],
            "alt+shift+b",
            "alt+shift+b",
        ),
    ],
};

const NOTEPAD: AppKeys = AppKeys {
    label: "Notepad",
    apps: &["notepad.exe"],
    titles: &[],
    note: "",
    only: Some(Platform::Windows),
    cmds: &[
        c("go to line", &[], "ctrl+g", "-"),
        c("insert date", &["time and date", "insert time"], "f5", "-"),
        c("find next", &[], "f3", "-"),
    ],
};

// ------------------------------------------------------------------------------------ browsers

const FIREFOX: AppKeys = AppKeys {
    label: "Firefox",
    apps: &["firefox.exe", "org.mozilla.firefox"],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c(
            "new private window",
            &["private window", "incognito", "new incognito window"],
            "ctrl+shift+p",
            "",
        ),
        c("downloads", &[], "ctrl+shift+y", "cmd+shift+j"),
        c("history", &[], "ctrl+h", "cmd+shift+h"),
        c(
            "bookmark manager",
            &["bookmarks"],
            "ctrl+shift+o",
            "cmd+shift+o",
        ),
        c("task manager", &[], "-", "-"),
    ],
};

const SAFARI: AppKeys = AppKeys {
    label: "Safari",
    apps: &["com.apple.safari"],
    titles: &[],
    note: "",
    only: Some(Platform::Mac),
    cmds: &[
        c(
            "new private window",
            &["private window", "incognito", "new incognito window"],
            "-",
            "cmd+shift+n",
        ),
        c("downloads", &[], "-", "cmd+alt+l"),
        c("history", &[], "-", "cmd+y"),
        c(
            "dev tools",
            &["developer tools", "inspect", "web inspector"],
            "-",
            "cmd+alt+i",
        ),
        c("reader view", &["reader"], "-", "cmd+shift+r"),
        c("show all tabs", &["tab overview"], "-", "cmd+shift+\\"),
        c("hard reload", &["reload without cache"], "-", "cmd+alt+r"),
        c("bookmark manager", &["bookmarks"], "-", "cmd+alt+b"),
        c("task manager", &[], "-", "-"),
    ],
};

const BROWSER: AppKeys = AppKeys {
    label: "browser",
    apps: BROWSERS,
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("new tab", &["open tab"], "ctrl+t", ""),
        c(
            "reopen closed tab",
            &["reopen tab", "undo close tab", "restore tab"],
            "ctrl+shift+t",
            "",
        ),
        c("new window", &[], "ctrl+n", ""),
        c(
            "new private window",
            &[
                "private window",
                "incognito",
                "new incognito window",
                "inprivate",
            ],
            "ctrl+shift+n",
            "",
        ),
        c(
            "address bar",
            &[
                "url bar",
                "location bar",
                "focus address bar",
                "go to address",
            ],
            "ctrl+l",
            "",
        ),
        c("back", &["go back", "previous page"], "alt+left", "cmd+["),
        c(
            "forward",
            &["go forward", "next page"],
            "alt+right",
            "cmd+]",
        ),
        c("reload", &["refresh", "reload page"], "f5", "cmd+r"),
        c(
            "hard reload",
            &["reload without cache", "hard refresh"],
            "ctrl+shift+r",
            "",
        ),
        c("bookmark page", &["bookmark", "add bookmark"], "ctrl+d", ""),
        c("history", &[], "ctrl+h", "cmd+y"),
        c("downloads", &[], "ctrl+j", "cmd+shift+j"),
        c("find on page", &["find in page"], "ctrl+f", ""),
        c(
            "dev tools",
            &["developer tools", "inspect", "devtools"],
            "f12",
            "cmd+alt+i",
        ),
        c("view source", &["page source"], "ctrl+u", "cmd+alt+u"),
        c(
            "bookmarks bar",
            &["toggle bookmarks bar"],
            "ctrl+shift+b",
            "",
        ),
        c(
            "bookmark manager",
            &["bookmarks"],
            "ctrl+shift+o",
            "cmd+alt+b",
        ),
        c(
            "clear browsing data",
            &["clear history", "clear cache"],
            "ctrl+shift+delete",
            "cmd+shift+backspace",
        ),
        c("search the web", &["web search"], "ctrl+k", "-"),
        c(
            "paste as plain text",
            &["paste plain", "paste without formatting"],
            "ctrl+shift+v",
            "",
        ),
        c("home page", &["home"], "alt+home", "cmd+shift+h"),
        c("stop loading", &["stop"], "esc", "esc"),
        c("task manager", &["browser task manager"], "shift+esc", "-"),
        c("first tab", &["tab 1"], "ctrl+1", ""),
        c("tab 2", &["second tab"], "ctrl+2", ""),
        c("tab 3", &["third tab"], "ctrl+3", ""),
        c("tab 4", &[], "ctrl+4", ""),
        c("tab 5", &[], "ctrl+5", ""),
        c("last tab", &[], "ctrl+9", ""),
    ],
};

// ------------------------------------------------------------------------------------ shared

const GENERAL: AppKeys = AppKeys {
    label: "general",
    apps: &[],
    titles: &[],
    note: "",
    only: None,
    cmds: &[
        c("copy", &[], "ctrl+c", ""),
        c("cut", &[], "ctrl+x", ""),
        c("paste", &[], "ctrl+v", ""),
        c("undo", &[], "ctrl+z", ""),
        c("redo", &[], "ctrl+y", "cmd+shift+z"),
        c("select all", &[], "ctrl+a", ""),
        c("save", &[], "ctrl+s", ""),
        c("save as", &[], "ctrl+shift+s", ""),
        c("open", &["open file"], "ctrl+o", ""),
        c("new", &["new document", "new file"], "ctrl+n", ""),
        c("print", &[], "ctrl+p", ""),
        c("find", &["search"], "ctrl+f", ""),
        c("replace", &["find and replace"], "ctrl+h", "-"),
        c("bold", &[], "ctrl+b", ""),
        c("italic", &[], "ctrl+i", ""),
        c("underline", &[], "ctrl+u", ""),
        c("zoom in", &["bigger"], "ctrl+=", ""),
        c("zoom out", &["smaller"], "ctrl+-", ""),
        c("actual size", &["reset zoom", "zoom 100"], "ctrl+0", ""),
        c("refresh", &["reload"], "f5", "cmd+r"),
        c("close tab", &["close document"], "ctrl+w", ""),
        c("close window", &[], "alt+f4", "cmd+w"),
        c("quit app", &["quit", "exit app"], "alt+f4", "cmd+q"),
        c("next tab", &[], "ctrl+tab", "ctrl+tab"),
        c("previous tab", &[], "ctrl+shift+tab", "ctrl+shift+tab"),
        c("help", &[], "f1", "cmd+shift+/"),
        c("full screen", &["fullscreen"], "f11", "ctrl+cmd+f"),
        c(
            "start of document",
            &["go to top", "top"],
            "ctrl+home",
            "cmd+up",
        ),
        c(
            "end of document",
            &["go to bottom", "bottom"],
            "ctrl+end",
            "cmd+down",
        ),
        c("start of line", &[], "home", "cmd+left"),
        c("end of line", &[], "end", "cmd+right"),
        c("word left", &["previous word"], "ctrl+left", "alt+left"),
        c("word right", &["next word"], "ctrl+right", "alt+right"),
        c(
            "delete previous word",
            &["delete word"],
            "ctrl+backspace",
            "alt+backspace",
        ),
        c("select to end of line", &[], "shift+end", "cmd+shift+right"),
        c("context menu", &["right click menu"], "shift+f10", "-"),
        c("settings", &["preferences"], "-", "cmd+,"),
        c("rename", &[], "f2", "-"),
        c("cancel", &["close dialog", "escape"], "esc", "esc"),
    ],
};

const WINDOWS: AppKeys = AppKeys {
    label: "Windows",
    apps: &[],
    titles: &[],
    note: "",
    only: Some(Platform::Windows),
    cmds: &[
        c("show desktop", &["desktop"], "win+d", "-"),
        c("task view", &["all windows"], "win+tab", "-"),
        c("switch app", &["switch window", "last app"], "alt+tab", "-"),
        c(
            "file explorer",
            &["open explorer", "explorer"],
            "win+e",
            "-",
        ),
        c(
            "windows settings",
            &["system settings", "open settings"],
            "win+i",
            "-",
        ),
        c(
            "windows search",
            &["start search", "search computer"],
            "win+s",
            "-",
        ),
        c("run dialog", &["run"], "win+r", "-"),
        c(
            "screenshot area",
            &["snip", "snipping tool", "screen snip"],
            "win+shift+s",
            "-",
        ),
        c("emoji panel", &["emoji"], "win+.", "-"),
        c("clipboard history", &[], "win+v", "-"),
        c("minimize all", &[], "win+m", "-"),
        c("snap left", &[], "win+left", "-"),
        c("snap right", &[], "win+right", "-"),
        c("maximize window", &["maximize"], "win+up", "-"),
        c("minimize window", &["minimize"], "win+down", "-"),
        c("notifications", &["notification center"], "win+n", "-"),
        c("quick settings", &[], "win+a", "-"),
        c("task manager", &[], "ctrl+shift+esc", "-"),
        c("voice typing", &["dictation"], "win+h", "-"),
        c("next desktop", &[], "win+ctrl+right", "-"),
        c("previous desktop", &[], "win+ctrl+left", "-"),
    ],
};

const MACOS: AppKeys = AppKeys {
    label: "macOS",
    apps: &[],
    titles: &[],
    note: "",
    only: Some(Platform::Mac),
    cmds: &[
        c(
            "spotlight",
            &["search computer", "open spotlight"],
            "-",
            "cmd+space",
        ),
        c("switch app", &["switch window", "last app"], "-", "cmd+tab"),
        c(
            "screenshot area",
            &["snip", "screen snip"],
            "-",
            "cmd+shift+4",
        ),
        c(
            "screenshot",
            &["whole screen screenshot"],
            "-",
            "cmd+shift+3",
        ),
        c("screenshot tool", &["screen recording"], "-", "cmd+shift+5"),
        c("emoji panel", &["emoji"], "-", "ctrl+cmd+space"),
        c("force quit", &["force quit dialog"], "-", "cmd+alt+esc"),
        c("hide app", &["hide"], "-", "cmd+h"),
        c("minimize window", &["minimize"], "-", "cmd+m"),
        c(
            "mission control",
            &["all windows", "task view"],
            "-",
            "ctrl+up",
        ),
        c("app windows", &[], "-", "ctrl+down"),
        c("next desktop", &["next space"], "-", "ctrl+right"),
        c("previous desktop", &["previous space"], "-", "ctrl+left"),
    ],
};

/// Every table, in the order a lookup reads them.
pub const TABLES: &[&AppKeys] = &[
    &GMAIL,
    &GOOGLE_DOCS,
    &GOOGLE_SHEETS,
    &YOUTUBE,
    &EXPLORER,
    &FINDER,
    &WORD,
    &EXCEL,
    &POWERPOINT,
    &OUTLOOK,
    &VSCODE,
    &WINDOWS_TERMINAL,
    &MAC_TERMINAL,
    &SLACK,
    &DISCORD,
    &TEAMS,
    &ZOOM,
    &SPOTIFY,
    &NOTEPAD,
    &FIREFOX,
    &SAFARI,
    &BROWSER,
    &GENERAL,
    &WINDOWS,
    &MACOS,
];

/// Is this executable or bundle id a browser?
pub fn is_browser(app: &str) -> bool {
    BROWSERS.contains(&app.trim().to_lowercase().as_str())
}

/// The tables that apply to a window of `app` titled `title`, most specific first.
pub fn tables_for(platform: Platform, app: &str, title: &str) -> Vec<&'static AppKeys> {
    let app = app.trim().to_lowercase();
    let title = title.to_lowercase();
    let browser = is_browser(&app);
    TABLES
        .iter()
        .copied()
        .filter(|t| t.only.is_none_or(|p| p == platform))
        .filter(|t| {
            if !t.titles.is_empty() {
                browser && t.titles.iter().any(|w| title.contains(w))
            } else if !t.apps.is_empty() {
                t.apps.contains(&app.as_str())
            } else {
                true
            }
        })
        .collect()
}

/// The chord for this platform, `None` when the command has none there.
pub fn chord(cmd: &Cmd, platform: Platform) -> Option<String> {
    let raw = match platform {
        Platform::Windows => cmd.win,
        Platform::Mac if cmd.mac.is_empty() => {
            if cmd.win == "-" {
                return None;
            }
            return Some(cmd.win.replace("ctrl+", "cmd+"));
        }
        Platform::Mac => cmd.mac,
    };
    (raw != "-" && !raw.is_empty()).then(|| raw.to_string())
}

/// A query as the tables spell names: lowercase, single spaces, no "the", no trailing "shortcut".
pub fn normalize(query: &str) -> String {
    let lower = query.to_lowercase().replace(['-', '_'], " ");
    let mut words: Vec<&str> = lower.split_whitespace().collect();
    while words
        .first()
        .is_some_and(|w| matches!(*w, "the" | "a" | "an"))
    {
        words.remove(0);
    }
    while words
        .last()
        .is_some_and(|w| matches!(*w, "shortcut" | "key" | "keys"))
    {
        words.pop();
    }
    words.join(" ")
}

/// The command a lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The table's label ("browser", "Gmail").
    pub table: &'static str,
    /// The command's own name.
    pub name: &'static str,
    /// The chord to press.
    pub chord: String,
    /// Asked about first under ask-first.
    pub ask: bool,
}

/// Every name of a command.
fn names(cmd: &Cmd) -> impl Iterator<Item = &'static str> {
    std::iter::once(cmd.name).chain(cmd.also.iter().copied())
}

/// Find the command `query` names for this window. `Err` carries the reason and any close names.
pub fn find(platform: Platform, app: &str, title: &str, query: &str) -> Result<Hit, String> {
    let q = normalize(query);
    let tables = tables_for(platform, app, title);
    let hit = |t: &AppKeys, cmd: &Cmd| -> Option<Hit> {
        Some(Hit {
            table: t.label,
            name: cmd.name,
            chord: chord(cmd, platform)?,
            ask: cmd.ask,
        })
    };
    // 1. an exact name; the first table that has the name decides, even when it has no chord here
    for t in &tables {
        if let Some(cmd) = t.cmds.iter().find(|c| names(c).any(|n| n == q)) {
            return hit(t, cmd)
                .ok_or_else(|| format!("{} has no shortcut for {} here", t.label, cmd.name));
        }
    }
    // 2. every word of the query in one name, when that picks a single command and the query has
    //    two words or more
    let words: Vec<&str> = q.split_whitespace().collect();
    if !words.is_empty() {
        let mut found: Vec<Hit> = Vec::new();
        for t in &tables {
            for cmd in t.cmds {
                let fits = names(cmd).any(|n| {
                    let have: Vec<&str> = n.split_whitespace().collect();
                    words.iter().all(|w| have.contains(w))
                });
                if fits
                    && let Some(h) = hit(t, cmd)
                    && !found.iter().any(|f| f.name == h.name)
                {
                    found.push(h);
                }
            }
        }
        // one word is too little to press on: "delete" must not become "delete previous word"
        if found.len() == 1 && words.len() >= 2 {
            return Ok(found.remove(0));
        }
        if found.len() == 1 {
            return Err(format!(
                "no shortcut named {}; did you mean {}?",
                crate::textutil::py_repr(query.trim()),
                crate::textutil::py_repr(found[0].name)
            ));
        }
        if found.len() > 1 {
            let list: Vec<&str> = found.iter().take(6).map(|h| h.name).collect();
            return Err(format!(
                "{} could mean: {}; say which",
                crate::textutil::py_repr(query.trim()),
                list.join(", ")
            ));
        }
    }
    // 3. nothing: suggest names that share a word
    let mut close: Vec<&str> = Vec::new();
    for t in &tables {
        for cmd in t.cmds {
            if chord(cmd, platform).is_some()
                && words.iter().any(|w| w.len() > 2 && cmd.name.contains(w))
                && !close.contains(&cmd.name)
            {
                close.push(cmd.name);
            }
        }
    }
    let mut msg = format!(
        "no shortcut named {} for this window",
        crate::textutil::py_repr(query.trim())
    );
    if !close.is_empty() {
        close.truncate(8);
        msg.push_str(&format!("; close: {}", close.join(", ")));
    }
    msg.push_str(
        ". shortcut with no text lists this window's commands; key(text=...) presses any chord",
    );
    Err(msg)
}

/// The commands this window has, table by table, as one compact line each. `filter` keeps names
/// that contain it.
pub fn list(platform: Platform, app: &str, title: &str, filter: &str) -> String {
    let filter = normalize(filter);
    let mut seen: Vec<&str> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for t in tables_for(platform, app, title) {
        let mut items: Vec<String> = Vec::new();
        for cmd in t.cmds {
            if seen.contains(&cmd.name) {
                continue; // a more specific table already answers for this name
            }
            seen.push(cmd.name);
            let Some(ch) = chord(cmd, platform) else {
                continue;
            };
            if !filter.is_empty() && !names(cmd).any(|n| n.contains(&filter)) {
                continue;
            }
            let mark = if cmd.ask { " (asks)" } else { "" };
            items.push(format!("{} {ch}{mark}", cmd.name));
        }
        if items.is_empty() {
            continue;
        }
        let note = if t.note.is_empty() {
            String::new()
        } else {
            format!(" ({})", t.note)
        };
        out.push(format!("{}{note}: {}", t.label, items.join(", ")));
    }
    if out.is_empty() {
        return format!(
            "no shortcut names contain {}",
            crate::textutil::py_repr(&filter)
        );
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{key_from_name, parse_key_combo};

    const W: Platform = Platform::Windows;
    const M: Platform = Platform::Mac;

    fn presses(chord: &str, platform: Platform) -> bool {
        chord.split(' ').all(|piece| {
            parse_key_combo(piece, platform).is_ok()
                || (piece.chars().count() == 1 && key_from_name(piece).is_some())
        })
    }

    #[test]
    fn every_chord_in_every_table_is_a_real_key_combo_on_its_system() {
        for t in TABLES {
            for cmd in t.cmds {
                for p in [W, M] {
                    if t.only.is_some_and(|o| o != p) {
                        continue;
                    }
                    if let Some(ch) = chord(cmd, p) {
                        assert!(
                            presses(&ch, p),
                            "{} / {}: {ch:?} on {p:?}",
                            t.label,
                            cmd.name
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn no_table_names_a_command_twice() {
        for t in TABLES {
            let mut all: Vec<&str> = Vec::new();
            for cmd in t.cmds {
                for n in names(cmd) {
                    assert_eq!(n, normalize(n), "{}: {n:?} is not in normal form", t.label);
                    assert!(!all.contains(&n), "{}: {n:?} twice", t.label);
                    all.push(n);
                }
            }
        }
    }

    #[test]
    fn a_browser_tab_gets_the_browser_keys_and_its_web_app_first() {
        let h = find(
            W,
            "brave.exe",
            "Inbox (3) - me@x.com - Gmail - Brave",
            "reply all",
        )
        .unwrap();
        assert_eq!((h.table, h.chord.as_str()), ("Gmail", "a"));
        let h = find(W, "chrome.exe", "Inbox - Gmail - Google Chrome", "new tab").unwrap();
        assert_eq!((h.table, h.chord.as_str()), ("browser", "ctrl+t"));
        let h = find(M, "com.google.chrome", "x", "back").unwrap();
        assert_eq!(h.chord, "cmd+[");
        // a page about Gmail in another program is not Gmail
        assert!(
            tables_for(W, "notepad.exe", "gmail notes.txt")
                .iter()
                .all(|t| t.label != "Gmail")
        );
    }

    #[test]
    fn the_program_beats_the_general_keys() {
        // Windows Terminal: Ctrl+C would stop the running command
        assert_eq!(
            find(W, "WindowsTerminal.exe", "pwsh", "copy")
                .unwrap()
                .chord,
            "ctrl+shift+c"
        );
        assert_eq!(
            find(W, "notepad.exe", "a.txt", "copy").unwrap().chord,
            "ctrl+c"
        );
        assert_eq!(
            find(W, "explorer.exe", "Downloads", "new folder")
                .unwrap()
                .chord,
            "ctrl+shift+n"
        );
        assert_eq!(
            find(M, "com.apple.finder", "Downloads", "new folder")
                .unwrap()
                .chord,
            "cmd+shift+n"
        );
        assert_eq!(
            find(W, "firefox.exe", "x", "private window").unwrap().chord,
            "ctrl+shift+p"
        );
        assert_eq!(
            find(W, "msedge.exe", "x", "private window").unwrap().chord,
            "ctrl+shift+n"
        );
    }

    #[test]
    fn the_mac_reads_ctrl_as_cmd_unless_the_entry_says_otherwise() {
        assert_eq!(
            find(M, "com.microsoft.word", "d", "bold").unwrap().chord,
            "cmd+b"
        );
        assert_eq!(
            find(M, "com.microsoft.vscode", "x", "terminal")
                .unwrap()
                .chord,
            "ctrl+`"
        );
        assert_eq!(
            find(M, "com.microsoft.vscode", "x", "zen mode")
                .unwrap()
                .chord,
            "cmd+k z"
        );
        assert_eq!(find(M, "x", "x", "redo").unwrap().chord, "cmd+shift+z");
        assert!(find(M, "x", "x", "show desktop").is_err());
        assert!(find(W, "x", "x", "spotlight").is_err());
    }

    #[test]
    fn sending_deleting_and_leaving_are_marked_to_ask() {
        assert!(find(W, "explorer.exe", "x", "delete").unwrap().ask);
        assert!(find(W, "explorer.exe", "x", "shift delete").unwrap().ask);
        assert!(find(W, "outlook.exe", "x", "send").unwrap().ask);
        assert!(find(W, "zoom.exe", "x", "leave meeting").unwrap().ask);
        assert!(
            find(W, "chrome.exe", "Inbox - Gmail", "delete")
                .unwrap()
                .ask
        );
        assert!(!find(W, "chrome.exe", "x", "new tab").unwrap().ask);
    }

    #[test]
    fn names_are_forgiving_but_never_guess_between_two() {
        assert_eq!(
            find(W, "chrome.exe", "x", "The New-Tab shortcut")
                .unwrap()
                .name,
            "new tab"
        );
        assert_eq!(
            find(W, "chrome.exe", "x", "reopen closed").unwrap().name,
            "reopen closed tab"
        );
        let e = find(W, "notepad.exe", "x", "delete").unwrap_err();
        assert!(e.contains("did you mean 'delete previous word'"), "{e}");
        let e = find(W, "chrome.exe", "x", "tab").unwrap_err();
        assert!(e.contains("could mean"), "{e}");
        let e = find(W, "chrome.exe", "x", "teleport").unwrap_err();
        assert!(e.contains("no shortcut named 'teleport'"), "{e}");
    }

    #[test]
    fn the_list_is_compact_and_each_name_appears_once() {
        let l = list(W, "WindowsTerminal.exe", "pwsh", "");
        assert!(l.starts_with("Terminal: new tab ctrl+shift+t"), "{l}");
        assert_eq!(l.matches("copy ").count(), 1, "{l}");
        assert!(l.contains("\nWindows: show desktop win+d"), "{l}");
        let f = list(W, "explorer.exe", "x", "delete");
        assert!(f.contains("delete permanently shift+delete (asks)"), "{f}");
        assert!(!f.contains("new folder"), "{f}");
        assert!(list(W, "x", "x", "").chars().count() < 1500);
    }
}
