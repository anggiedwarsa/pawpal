//! Hearing from Claude Code: a hook in its settings runs `pawpal --claude-hook` when Claude is waiting for the
//! user. Claude Code only sends these once the user seems to be away from the terminal, so the pet doesn't
//! repeat what they're already looking at.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::domain::{shorten, Notice};

const FLAG: &str = "--claude-hook";
/// The kinds of notification passed on.
const KINDS: &str = "permission_prompt|idle_prompt|elicitation_dialog|agent_needs_input|agent_completed";
/// A question for the user isn't worth passing on after this long (seconds); they've likely seen it by then.
const FRESH_FOR: f64 = 10.0 * 60.0;

/// Claude Code's user settings file.
pub fn settings_file() -> Option<PathBuf> {
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| Some(dirs::home_dir()?.join(".claude")))?;
    Some(dir.join("settings.json"))
}

/// Whether Claude Code seems to be on this computer.
pub fn is_installed() -> bool { settings_file().is_some_and(|f| f.parent().is_some_and(Path::is_dir)) }

/// What to say for a hook's input (JSON on stdin), if anything.
pub fn read_hook(input: impl Read, now: f64) -> Option<Notice> {
    let v: Value = serde_json::from_reader(input).ok()?;
    let folder = v["cwd"].as_str().and_then(|d| d.rsplit(['/', '\\']).find(|p| !p.is_empty()));
    let place = folder.map_or(String::new(), |f| format!(" in {}", shorten(f, 30)));
    let (text, urgent) = match v["notification_type"].as_str()? {
        "permission_prompt" => (format!("🤖 Claude needs your OK{place}"), true),
        "elicitation_dialog" | "agent_needs_input" => (format!("🤖 Claude has a question for you{place}"), true),
        "idle_prompt" | "agent_completed" => (format!("🤖 Claude's done{place}. Your turn!"), false),
        _ => return None,
    };
    Some(Notice { text, urgent, at: now, until: urgent.then_some(now + FRESH_FOR), link: None })
}

fn is_ours(handler: &Value) -> bool {
    let has = |v: &Value| v.as_str().is_some_and(|s| s.split_whitespace().any(|w| w == FLAG));
    has(&handler["command"]) || handler["args"].as_array().is_some_and(|a| a.iter().any(has))
}

/// Whether these settings have PawPal's hook.
pub fn is_connected(file: &Path) -> bool {
    let settings = std::fs::read_to_string(file).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or_default();
    settings["hooks"]["Notification"].as_array().into_iter().flatten().any(|g| g["hooks"].as_array().into_iter().flatten().any(is_ours))
}

/// `settings` with PawPal's hook (running `exe`) added, or taken out when `exe` is None. Everything else stays as it is.
fn with_hook(mut settings: Value, exe: Option<&str>) -> Result<Value, String> {
    let odd = || "its settings aren't laid out the way PawPal expects".to_string();
    let root = settings.as_object_mut().ok_or_else(odd)?;
    if !root.contains_key("hooks") {
        if exe.is_none() { return Ok(settings) }
        root.insert("hooks".into(), Value::Object(Map::new()));
    }
    let hooks = root["hooks"].as_object_mut().ok_or_else(odd)?;
    let mut groups = match hooks.get("Notification") {
        None => vec![],
        Some(v) => v.as_array().ok_or_else(odd)?.clone(),
    };
    // Any earlier hook of ours goes first, so connecting again after PawPal has moved puts its place right.
    groups.retain_mut(|g| {
        let Some(list) = g.get_mut("hooks").and_then(Value::as_array_mut) else { return true };
        let before = list.len();
        list.retain(|h| !is_ours(h));
        list.len() == before || !list.is_empty()
    });
    if let Some(exe) = exe {
        // Windows may run a hook's command in either of two shells, so there it's started without one.
        let handler = if cfg!(windows) {
            json!({ "type": "command", "command": exe, "args": [FLAG], "timeout": 5 })
        } else {
            json!({ "type": "command", "command": format!("'{}' {FLAG}", exe.replace('\'', "'\\''")), "timeout": 5 })
        };
        groups.push(json!({ "matcher": KINDS, "hooks": [handler] }));
    }
    if groups.is_empty() { hooks.shift_remove("Notification"); } else { hooks.insert("Notification".into(), Value::Array(groups)); }
    if hooks.is_empty() { root.shift_remove("hooks"); }
    Ok(settings)
}

/// Adds PawPal's hook to Claude Code's settings, or takes it out when `exe` is None, keeping a copy of the
/// file as it was next to it.
pub fn connect(file: &Path, exe: Option<&str>) -> Result<(), String> {
    let old = match std::fs::read_to_string(file) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("{} couldn't be read: {e}", file.display())),
    };
    let current = match old.as_deref().map(str::trim) {
        None | Some("") => json!({}),
        Some(t) => serde_json::from_str(t).map_err(|e| format!("{} isn't valid JSON ({e}), so it was left alone", file.display()))?,
    };
    let new = with_hook(current.clone(), exe)?;
    if new == current { return Ok(()) }
    if let Some(old) = &old {
        std::fs::write(file.with_extension("json.before-pawpal"), old).map_err(|e| format!("a copy of its settings couldn't be saved: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&new).map_err(|e| e.to_string())? + "\n";
    std::fs::write(file, text).map_err(|e| format!("{} couldn't be saved: {e}", file.display()))
}

#[cfg(test)]
#[path = "claude_code_tests.rs"]
mod tests;
