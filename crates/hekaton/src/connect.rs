//! `hekaton connect [app]`: add Hekaton to an AI app in one step.
//!
//! Each app is told about the one MCP server, `<this exe> mcp`, the way that app documents it:
//! - Claude Code: `claude mcp add -s user hekaton -- <exe> mcp`
//! - Codex (CLI, IDE and the ChatGPT desktop app, which share `~/.codex/config.toml`): `codex mcp add
//!   hekaton -- <exe> mcp`, or the `[mcp_servers.hekaton]` table written into that file
//! - Hermes Agent: `hermes mcp add hekaton --command <exe> --args mcp`
//! - Claude Desktop: `mcpServers.hekaton` in `claude_desktop_config.json` (both the classic and the
//!   Microsoft Store copy on Windows); restart the app after
//! - Cursor: `mcpServers.hekaton` in `~/.cursor/mcp.json`
//!
//! With no app named it connects every one it finds. A server already called `hekaton` is replaced
//! in the JSON files (it is ours), and kept in the Codex file when it is there already.
//!
//! `hekaton disconnect [app]` undoes it: the same places, with only the `hekaton` server taken out.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Map, Value, json};

/// The apps `connect` knows, by the name the person types.
pub const APPS: [&str; 5] = ["claude-code", "claude-desktop", "codex", "hermes", "cursor"];

/// What happened for one app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Connected; the sentence says how and what to do next.
    Done(String),
    /// Not installed here.
    Missing,
    /// It is there but could not be changed.
    Failed(String),
}

/// Merge `mcpServers.hekaton` into a JSON config's text (empty text: a new file).
pub fn merge_json(text: &str, exe: &str) -> Result<String, String> {
    let mut doc: Map<String, Value> = if text.trim().is_empty() {
        Map::new()
    } else {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(m)) => m,
            _ => return Err("the file is not a JSON object, so it was left alone".into()),
        }
    };
    let servers = doc
        .entry("mcpServers")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers.as_object_mut() else {
        return Err("its mcpServers is not an object, so it was left alone".into());
    };
    servers.insert("hekaton".into(), json!({"command": exe, "args": ["mcp"]}));
    let mut out = serde_json::to_string_pretty(&Value::Object(doc)).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(out)
}

/// A TOML string literal that needs no escapes (single quotes), or a basic string when the text
/// has a single quote in it.
fn toml_str(s: &str) -> String {
    if s.contains('\'') {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        format!("'{s}'")
    }
}

/// Add the `[mcp_servers.hekaton]` table to a Codex `config.toml`. `None` when one is already there.
pub fn merge_codex(text: &str, exe: &str) -> Option<String> {
    if text.lines().any(|l| {
        l.trim()
            .trim_start_matches('[')
            .trim_end_matches(']')
            .trim()
            == "mcp_servers.hekaton"
    }) {
        return None;
    }
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!(
        "[mcp_servers.hekaton]\ncommand = {}\nargs = [\"mcp\"]\nstartup_timeout_sec = 20\n",
        toml_str(exe)
    ));
    Some(out)
}

/// Take `mcpServers.hekaton` out of a JSON config's text. `None` when it is not there (or the file
/// is not one we understand, which is then left alone).
pub fn remove_json(text: &str) -> Option<String> {
    let Ok(Value::Object(mut doc)) = serde_json::from_str::<Value>(text) else {
        return None;
    };
    let servers = doc.get_mut("mcpServers")?.as_object_mut()?;
    servers.remove("hekaton")?;
    let mut out = serde_json::to_string_pretty(&Value::Object(doc)).ok()?;
    out.push('\n');
    Some(out)
}

/// Take the `[mcp_servers.hekaton]` table (and any `[mcp_servers.hekaton.*]` table under it) out of
/// a Codex `config.toml`. `None` when it is not there.
pub fn remove_codex(text: &str) -> Option<String> {
    let header = |l: &str| -> Option<String> {
        let t = l.trim();
        (t.starts_with('[') && t.ends_with(']'))
            .then(|| t.trim_matches(|c| c == '[' || c == ']').trim().to_string())
    };
    let mut out: Vec<&str> = Vec::new();
    let (mut skipping, mut found) = (false, false);
    for line in text.lines() {
        if let Some(name) = header(line) {
            skipping = name == "mcp_servers.hekaton" || name.starts_with("mcp_servers.hekaton.");
            found |= skipping;
        }
        if !skipping {
            out.push(line);
        }
    }
    if !found {
        return None;
    }
    // no run of blank lines where the table was, and none at the end
    let mut joined: Vec<&str> = Vec::new();
    for line in out {
        if line.trim().is_empty() && joined.last().is_none_or(|l: &&str| l.trim().is_empty()) {
            continue;
        }
        joined.push(line);
    }
    while joined.last().is_some_and(|l| l.trim().is_empty()) {
        joined.pop();
    }
    let mut s = joined.join("\n");
    if !s.is_empty() {
        s.push('\n');
    }
    Some(s)
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Where Claude Desktop keeps its config on this computer (the folders that exist).
pub fn claude_desktop_files() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if cfg!(windows) {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            let dir = PathBuf::from(appdata).join("Claude");
            if dir.is_dir() {
                out.push(dir.join("claude_desktop_config.json"));
            }
        }
        // the Microsoft Store build reads its own copy
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && let Ok(list) = std::fs::read_dir(PathBuf::from(local).join("Packages"))
        {
            for e in list.flatten() {
                if e.file_name().to_string_lossy().starts_with("Claude_") {
                    let dir = e.path().join("LocalCache").join("Roaming").join("Claude");
                    if dir.is_dir() {
                        out.push(dir.join("claude_desktop_config.json"));
                    }
                }
            }
        }
    } else if let Some(h) = home() {
        let dir = h.join("Library/Application Support/Claude");
        if dir.is_dir() {
            out.push(dir.join("claude_desktop_config.json"));
        }
    }
    out
}

fn on_path(name: &str) -> bool {
    let finder = if cfg!(windows) { "where" } else { "which" };
    Command::new(finder)
        .arg(name)
        .output()
        .is_ok_and(|o| o.status.success())
}

fn run(program: &str, args: &[&str]) -> Result<(), String> {
    // `claude`, `codex` and `hermes` are often .cmd shims on Windows; cmd finds them.
    let out = if cfg!(windows) {
        Command::new("cmd")
            .arg("/c")
            .arg(program)
            .args(args)
            .output()
    } else {
        Command::new(program).args(args).output()
    }
    .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().next().unwrap_or("it failed").trim().to_string())
    }
}

fn write_json(path: &Path, exe: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let merged = merge_json(&text, exe)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, merged).map_err(|e| e.to_string())
}

/// Connect one app.
pub fn connect(app: &str, exe: &str) -> Outcome {
    match app {
        "claude-code" => {
            if !on_path("claude") {
                return Outcome::Missing;
            }
            let _ = run("claude", &["mcp", "remove", "hekaton", "-s", "user"]);
            match run(
                "claude",
                &["mcp", "add", "-s", "user", "hekaton", "--", exe, "mcp"],
            ) {
                Ok(()) => Outcome::Done(
                    "Claude Code: added for every project. Start a new session.".into(),
                ),
                Err(e) => Outcome::Failed(e),
            }
        }
        "codex" => {
            let Some(h) = home() else {
                return Outcome::Missing;
            };
            let file = h.join(".codex").join("config.toml");
            if !on_path("codex") && !file.parent().is_some_and(Path::is_dir) {
                return Outcome::Missing;
            }
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            match merge_codex(&text, exe) {
                None => Outcome::Done(format!("Codex: already in {}.", file.display())),
                Some(new) => {
                    let wrote = file
                        .parent()
                        .map_or(Ok(()), std::fs::create_dir_all)
                        .and_then(|()| std::fs::write(&file, new));
                    match wrote {
                        Ok(()) => Outcome::Done(format!(
                            "Codex and the ChatGPT desktop app: added to {}. Start a new chat.",
                            file.display()
                        )),
                        Err(e) => Outcome::Failed(e.to_string()),
                    }
                }
            }
        }
        "hermes" => {
            if !on_path("hermes") {
                return Outcome::Missing;
            }
            let _ = run("hermes", &["mcp", "remove", "hekaton"]);
            match run(
                "hermes",
                &["mcp", "add", "hekaton", "--command", exe, "--args", "mcp"],
            ) {
                Ok(()) => {
                    Outcome::Done("Hermes: added. Run /reload mcp or start a new session.".into())
                }
                Err(e) => Outcome::Failed(e),
            }
        }
        "claude-desktop" => {
            let files = claude_desktop_files();
            if files.is_empty() {
                return Outcome::Missing;
            }
            for f in &files {
                if let Err(e) = write_json(f, exe) {
                    return Outcome::Failed(format!("{}: {e}", f.display()));
                }
            }
            Outcome::Done(
                "Claude Desktop: added. Quit it fully (also from the tray) and open it again."
                    .into(),
            )
        }
        "cursor" => {
            let Some(h) = home() else {
                return Outcome::Missing;
            };
            let dir = h.join(".cursor");
            if !dir.is_dir() {
                return Outcome::Missing;
            }
            match write_json(&dir.join("mcp.json"), exe) {
                Ok(()) => Outcome::Done("Cursor: added. Reload the window.".into()),
                Err(e) => Outcome::Failed(e),
            }
        }
        _ => Outcome::Failed(format!(
            "unknown app {app:?}; use one of {}",
            APPS.join(", ")
        )),
    }
}

/// Take Hekaton out of one app. `Missing` when the app is not here or had no Hekaton server.
pub fn disconnect(app: &str) -> Outcome {
    match app {
        "claude-code" => {
            if !on_path("claude") {
                return Outcome::Missing;
            }
            match run("claude", &["mcp", "remove", "hekaton", "-s", "user"]) {
                Ok(()) => Outcome::Done("Claude Code: removed.".into()),
                // "No user-scoped MCP server found with name: hekaton"
                Err(e) if e.to_lowercase().contains("no ") => Outcome::Missing,
                Err(e) => Outcome::Failed(e),
            }
        }
        "codex" => {
            let Some(file) = home().map(|h| h.join(".codex").join("config.toml")) else {
                return Outcome::Missing;
            };
            let Some(new) = std::fs::read_to_string(&file)
                .ok()
                .and_then(|t| remove_codex(&t))
            else {
                return Outcome::Missing;
            };
            match std::fs::write(&file, new) {
                Ok(()) => Outcome::Done(format!(
                    "Codex and the ChatGPT desktop app: removed from {}.",
                    file.display()
                )),
                Err(e) => Outcome::Failed(e.to_string()),
            }
        }
        "hermes" => {
            if !on_path("hermes") {
                return Outcome::Missing;
            }
            match run("hermes", &["mcp", "remove", "hekaton"]) {
                Ok(()) => Outcome::Done("Hermes: removed.".into()),
                Err(_) => Outcome::Missing,
            }
        }
        "claude-desktop" | "cursor" => {
            let files = if app == "cursor" {
                home()
                    .map(|h| vec![h.join(".cursor").join("mcp.json")])
                    .unwrap_or_default()
            } else {
                claude_desktop_files()
            };
            let mut removed = 0;
            for f in &files {
                let Some(new) = std::fs::read_to_string(f)
                    .ok()
                    .and_then(|t| remove_json(&t))
                else {
                    continue;
                };
                if let Err(e) = std::fs::write(f, new) {
                    return Outcome::Failed(format!("{}: {e}", f.display()));
                }
                removed += 1;
            }
            match (removed, app) {
                (0, _) => Outcome::Missing,
                (_, "cursor") => Outcome::Done("Cursor: removed.".into()),
                _ => Outcome::Done(
                    "Claude Desktop: removed. Quit it fully and open it again.".into(),
                ),
            }
        }
        _ => Outcome::Failed(format!(
            "unknown app {app:?}; use one of {}",
            APPS.join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_configs_keep_other_servers_and_replace_ours() {
        let before = r#"{"mcpServers": {"other": {"command": "x"}, "hekaton": {"command": "old"}}, "theme": "dark"}"#;
        let out: Value =
            serde_json::from_str(&merge_json(before, r"C:\h\hekaton.exe").unwrap()).unwrap();
        assert_eq!(out["mcpServers"]["other"]["command"], "x");
        assert_eq!(
            out["mcpServers"]["hekaton"],
            json!({"command": r"C:\h\hekaton.exe", "args": ["mcp"]})
        );
        assert_eq!(out["theme"], "dark");
        assert!(merge_json("", "h").unwrap().contains("\"mcpServers\""));
        assert!(merge_json("[1]", "h").is_err());
    }

    #[test]
    fn codex_gets_one_table_with_a_path_that_needs_no_escapes() {
        let out = merge_codex("model = \"gpt\"", r"C:\Users\you\hekaton.exe").unwrap();
        assert!(out.starts_with("model = \"gpt\"\n\n[mcp_servers.hekaton]\n"));
        assert!(out.contains(r"command = 'C:\Users\you\hekaton.exe'"));
        assert!(merge_codex(&out, "x").is_none(), "added once");
        assert!(
            merge_codex("", "/a/it's")
                .unwrap()
                .contains("command = \"/a/it's\"")
        );
    }

    #[test]
    fn json_configs_lose_only_our_server() {
        let before = r#"{"mcpServers": {"other": {"command": "x"}, "hekaton": {"command": "old"}}, "theme": "dark"}"#;
        let out: Value = serde_json::from_str(&remove_json(before).unwrap()).unwrap();
        assert_eq!(out["mcpServers"]["other"]["command"], "x");
        assert!(out["mcpServers"].get("hekaton").is_none());
        assert_eq!(out["theme"], "dark");
        assert!(remove_json(r#"{"mcpServers": {"other": {}}}"#).is_none());
        assert!(remove_json("not json").is_none());
        assert!(remove_json("").is_none());
    }

    #[test]
    fn codex_loses_our_table_and_keeps_the_rest() {
        let text = "model = \"gpt\"\n\n[mcp_servers.other]\ncommand = 'x'\n\n[mcp_servers.hekaton]\ncommand = 'h'\nargs = [\"mcp\"]\n\n[mcp_servers.hekaton.env]\nA = '1'\n\n[profiles.fast]\nmodel = 'm'\n";
        let out = remove_codex(text).unwrap();
        assert_eq!(
            out,
            "model = \"gpt\"\n\n[mcp_servers.other]\ncommand = 'x'\n\n[profiles.fast]\nmodel = 'm'\n"
        );
        assert!(remove_codex(&out).is_none());
        // added then removed gives the file back
        let added = merge_codex("model = \"gpt\"\n", r"C:\h\hekaton.exe").unwrap();
        assert_eq!(remove_codex(&added).unwrap(), "model = \"gpt\"\n");
    }
}
