//! How other programs tell the pets something: `pawpal --say "Build finished ✅"` leaves a small file in a
//! folder that the running app looks in every second. No port is opened, and only the user's own programs
//! can write there.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::domain::{web_link, Notice};

/// News left while PawPal wasn't running is dropped once it's this old (seconds).
const MAX_AGE: f64 = 10.0 * 60.0;
/// Biggest file read (bytes); a real one is far smaller.
const MAX_FILE: u64 = 64 * 1024;

pub fn dir() -> PathBuf { dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("PawPal").join("inbox") }

/// Reads `--say "text" [--open https://…] [--urgent]`.
pub fn parse_say(args: &[String], now: f64) -> Result<Notice, String> {
    let mut n = Notice { at: now, ..Default::default() };
    let mut rest = args.iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--say" => n.text = rest.next().cloned().unwrap_or_default(),
            "--open" => {
                let url = rest.next().map_or("", String::as_str);
                n.link = Some(web_link(url).ok_or_else(|| format!("--open needs a web address (https://…), not “{url}”"))?);
            }
            "--urgent" => n.urgent = true,
            other => return Err(format!("I don't know “{other}”. Try: pawpal --say \"Build finished\" --open https://example.com --urgent")),
        }
    }
    if n.text.trim().is_empty() { return Err("--say needs something to say, in quotes".into()) }
    Ok(n)
}

/// Leaves a notice for the running app. It's written under another name first, so it's never read half done.
pub fn leave(dir: &Path, n: &Notice) -> Result<(), String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let fail = |e: std::io::Error| format!("couldn't write to {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(fail)?;
    let name = format!("{:017.6}-{}-{}", n.at, std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
    let draft = dir.join(format!("{name}.tmp"));
    std::fs::write(&draft, serde_json::to_vec(n).map_err(|e| e.to_string())?).map_err(fail)?;
    std::fs::rename(&draft, dir.join(format!("{name}.json"))).map_err(fail)
}

/// Takes what's been left, oldest first.
pub fn collect(dir: &Path, now: f64) -> Vec<Notice> {
    let Ok(entries) = std::fs::read_dir(dir) else { return vec![] };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|f| {
            let small = std::fs::metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= MAX_FILE);
            let text = small.then(|| std::fs::read(&f).ok()).flatten();
            // One that can't be removed would be told again every second.
            std::fs::remove_file(&f).ok()?;
            let n: Notice = serde_json::from_slice(&text?).ok()?;
            (now - n.at < MAX_AGE).then_some(n)
        })
        .collect()
}

#[cfg(test)]
#[path = "inbox_tests.rs"]
mod tests;
