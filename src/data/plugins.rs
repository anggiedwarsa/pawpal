//! Plugins: programs the user puts in PawPal's plugins folder, asked for news and tasks now and then.
//!
//! A program can do whatever the user can, so nothing runs that the user hasn't looked at and turned on:
//! - Turning one on approves the files as they are then. When any of them changes, it isn't run again until
//!   it's approved again.
//! - It's started directly, never through a shell, with exactly the words in its `plugin.json`. Nothing from
//!   the network, from news or from another program becomes part of the command.
//! - It gets few of PawPal's environment variables, and a limited time and amount to say.
//! - What it prints is only ever shown as text; links must be web addresses.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::forge::{Findings, Item};
use super::todoist::due_time;
use crate::domain::{shorten, web_link, Task};

/// How often the folder is looked through for new plugins (seconds).
pub const SCAN_EVERY: f64 = 15.0;
/// How long a plugin may take to answer.
pub const TIME_LIMIT: Duration = Duration::from_secs(30);
/// Most a plugin may print (bytes).
const MAX_OUTPUT: u64 = 256 * 1024;
/// Most news, and most tasks, taken from one answer.
const MAX_ITEMS: usize = 50;
/// Biggest a plugin's folder may be, since all of it is read before each run.
const MAX_FILES: usize = 200;
const MAX_SIZE: u64 = 10 * 1024 * 1024;
const MAX_NAME: usize = 30;
const MAX_REASON: usize = 200;
const MANIFEST: &str = "plugin.json";
/// Where a plugin keeps what it remembers and its token. What's in here may change without a new approval.
const DATA: &str = "data";
/// Left behind by file browsers.
const LITTER: [&str; 2] = [".DS_Store", "Thumbs.db"];
/// Variables passed on to plugins; anything else PawPal was started with may be secret.
const PASSED_ON: [&str; 15] =
    ["HOME", "USER", "LANG", "LC_ALL", "LC_CTYPE", "TMPDIR", "TZ", "SystemRoot", "USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "PATHEXT", "COMSPEC"];

/// A plugin's `plugin.json`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Plugin {
    pub name: String,
    /// The program and its arguments: a file in the plugin's folder, or a program the system has (`python3`).
    pub run: Vec<String>,
    /// Minutes between runs.
    #[serde(default = "usually")]
    every: f64,
}

fn usually() -> f64 { 5.0 }

/// What one run of a plugin came back with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub news: Findings,
    pub tasks: Vec<Task>,
}

/// Why there's no output.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// Its files aren't the ones the user approved.
    Changed,
    Failed(String),
}

pub fn root() -> PathBuf { dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("PawPal").join("plugins") }

/// Every plugin in `root` by its folder's name, or what's wrong with it.
pub fn scan(root: &Path) -> Vec<(String, Result<Plugin, String>)> {
    let Ok(entries) = std::fs::read_dir(root) else { return vec![] };
    let mut found: Vec<_> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|id| !id.starts_with('.') && is_plain(id))
        .map(|id| (id.clone(), Plugin::load(&root.join(id))))
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

impl Plugin {
    pub fn load(dir: &Path) -> Result<Plugin, String> {
        let file = std::fs::File::open(dir.join(MANIFEST)).map_err(|_| format!("it has no {MANIFEST}"))?;
        let mut p: Plugin = serde_json::from_reader(file.take(MAX_OUTPUT)).map_err(|e| format!("{MANIFEST}: {e}"))?;
        p.name = shorten(&clean(&p.name), MAX_NAME);
        if p.name.is_empty() { return Err(format!("{MANIFEST}: it needs a “name”")) }
        let Some(program) = p.run.first() else { return Err(format!("{MANIFEST}: “run” is empty")) };
        // The user is shown the command before approving it, so it has to be what it looks like.
        if !p.run.iter().all(|w| is_plain(w)) { return Err(format!("{MANIFEST}: “run” has invisible characters")) }
        if program.is_empty() || program.starts_with('.') || program.contains(['/', '\\', ':']) {
            return Err(format!("{MANIFEST}: “run” has to start with a file in the plugin's folder or a program's name, not a path"));
        }
        Ok(p)
    }

    /// Seconds between runs.
    pub fn every(&self) -> f64 { if self.every.is_finite() { self.every.clamp(1.0, 24.0 * 60.0) * 60.0 } else { usually() * 60.0 } }

    /// The command as the user is shown it, each word in quotes where it's not clear where it ends.
    pub fn command(&self) -> String {
        let word = |w: &String| if w.is_empty() || w.contains([' ', '"', '\'']) { format!("{w:?}") } else { w.clone() };
        self.run.iter().map(word).collect::<Vec<_>>().join(" ")
    }
}

/// A fingerprint of everything in a plugin's folder but its `data`, which changes when any file does.
pub fn fingerprint(dir: &Path) -> Result<String, String> {
    let mut files = Vec::new();
    list(dir, "", &mut files)?;
    files.sort();
    let (mut hash, mut size) = (Sha256::new(), 0);
    for name in &files {
        let unreadable = |e: std::io::Error| format!("{name} can't be read: {e}");
        let mut content = Vec::new();
        std::fs::File::open(dir.join(name)).map_err(unreadable)?.take(MAX_SIZE + 1).read_to_end(&mut content).map_err(unreadable)?;
        size += content.len() as u64;
        if size > MAX_SIZE { return Err("its folder is too big".into()) }
        // With the lengths, moving text from one file to the next or into a name gives another fingerprint.
        for part in [name.as_bytes(), &content] {
            hash.update((part.len() as u64).to_le_bytes());
            hash.update(part);
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Adds the files under `dir`/`sub` to `files`, by their path from `dir`.
fn list(dir: &Path, sub: &str, files: &mut Vec<String>) -> Result<(), String> {
    let here = dir.join(sub);
    only_ours(&here, sub)?;
    for e in std::fs::read_dir(&here).map_err(|e| format!("its folder can't be read: {e}"))? {
        let e = e.map_err(|e| format!("its folder can't be read: {e}"))?;
        let name = e.file_name().into_string().map_err(|_| "it has a file with an unreadable name".to_string())?;
        if LITTER.contains(&name.as_str()) || (sub.is_empty() && name == DATA) { continue }
        let path = if sub.is_empty() { name } else { format!("{sub}/{name}") };
        let kind = e.file_type().map_err(|e| format!("{path} can't be read: {e}"))?;
        if kind.is_dir() {
            list(dir, &path, files)?;
        } else if kind.is_file() {
            only_ours(&e.path(), &path)?;
            files.push(path);
        } else {
            // What a link leads to could change without the link changing.
            return Err(format!("{path} is a link, and plugins can only have files of their own"));
        }
        if files.len() > MAX_FILES { return Err("it has too many files".into()) }
    }
    Ok(())
}

/// Refuses a file or folder that other people using this computer can change.
#[cfg(unix)]
fn only_ours(path: &Path, name: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    // On a Mac everyone is in the same group; Linux usually gives each user one of their own.
    let others = if cfg!(target_os = "macos") { 0o022 } else { 0o002 };
    let mode = std::fs::metadata(path).map_err(|e| format!("{name} can't be read: {e}"))?.permissions().mode();
    let name = if name.is_empty() { "its folder" } else { name };
    if mode & others != 0 { Err(format!("other people on this computer can change {name}")) } else { Ok(()) }
}

/// Windows keeps the settings folder to its user.
#[cfg(not(unix))]
fn only_ours(_: &Path, _: &str) -> Result<(), String> { Ok(()) }

/// Runs the plugin in `dir` if its files are the `approved` ones. Slow, so call it off the main thread.
pub fn run(dir: &Path, approved: &str, limit: Duration) -> Result<Output, Trouble> {
    if fingerprint(dir).map_err(Trouble::Failed)? != approved { return Err(Trouble::Changed) }
    let p = Plugin::load(dir).map_err(Trouble::Failed)?;
    let printed = start(&p, dir, limit).map_err(Trouble::Failed)?;
    read_output(&p.name, dir, &printed).ok_or_else(|| Trouble::Failed("what it printed isn't the JSON PawPal expects".into()))
}

/// Starts the program and returns what it printed.
fn start(p: &Plugin, dir: &Path, limit: Duration) -> Result<Vec<u8>, String> {
    let own = dir.join(&p.run[0]);
    let mut cmd = if own.is_file() { Command::new(own) } else { Command::new(&p.run[0]) };
    cmd.args(&p.run[1..]).current_dir(dir).env_clear();
    cmd.envs(PASSED_ON.iter().filter_map(|k| Some((k, std::env::var_os(k)?))));
    // Python would otherwise leave compiled files in the folder, which would count as a change.
    cmd.env("PYTHONDONTWRITEBYTECODE", "1");
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    {
        // Apps aren't given the PATH of the user's terminal. The system's programs come first.
        cmd.env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/opt/homebrew/bin");
        // A group of its own, so that whatever it starts can be stopped with it.
        std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    }
    #[cfg(windows)]
    {
        cmd.env("PATH", std::env::var_os("PATH").unwrap_or_default());
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().map_err(|e| format!("“{}” couldn't be started: {e}", p.run[0]))?;
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                stop(&mut child);
                return Err(format!("it took longer than {} seconds", limit.as_secs()));
            }
        }
    };
    // Something it left running may hold on to these, so they're not waited for long.
    let take = |r: Receiver<Vec<u8>>| r.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let out = take(out);
    if out.len() as u64 > MAX_OUTPUT { return Err("it printed too much".into()) }
    if status.success() { return Ok(out) }
    let err = take(err);
    let err = String::from_utf8_lossy(&err);
    let last = err.lines().rev().map(clean).find(|l| !l.trim().is_empty());
    Err(last.map_or("it stopped with an error".into(), |l| shorten(&l, MAX_REASON)))
}

/// Reads what's printed, up to just over the limit, in a thread.
fn read(from: Option<impl Read + Send + 'static>) -> Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(f) = from { let _ = f.take(MAX_OUTPUT + 1).read_to_end(&mut text); }
        let _ = tx.send(text);
    });
    rx
}

/// Stops a program and everything it started.
fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        // SAFETY: a plain system call. The child hasn't been waited for, so its number is still its own.
        unsafe { kill(-(child.id() as i32), 9) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Reads `{"news": [{"id", "text", "link"}], "tasks": [{"id", "title", "due", "link"}]}`.
fn read_output(name: &str, dir: &Path, printed: &[u8]) -> Option<Output> {
    let v: Value = serde_json::from_slice(printed).ok()?;
    v.as_object()?;
    let list = |key: &str| v[key].as_array().map_or(&[][..], |l| l.as_slice());
    let text = |v: &Value| v.as_str().map(clean).filter(|t| !t.trim().is_empty());
    let id = |v: &Value, or: &str| v["id"].as_str().map(String::from).or_else(|| v["id"].as_i64().map(|n| n.to_string())).unwrap_or_else(|| or.to_string());
    let link = |v: &Value| v["link"].as_str().and_then(web_link);
    let news = |n: &Value| {
        let t = text(&n["text"])?;
        // With its name in front, a plugin can't pass for PawPal or another connection.
        Some(Item { key: id(n, &t), text: format!("{name}: {t}"), link: link(n), waiting: true })
    };
    let folder = dir.file_name().unwrap_or_default().to_string_lossy();
    let task = |t: &Value| {
        let title = text(&t["title"])?;
        Some(Task { id: format!("plugin:{folder}:{}", id(t, &title)), title, due: t["due"].as_str().and_then(due_time), link: link(t) })
    };
    Some(Output {
        news: Findings { items: list("news").iter().filter_map(news).take(MAX_ITEMS).collect(), complete: list("news").len() <= MAX_ITEMS },
        tasks: list("tasks").iter().filter_map(task).take(MAX_ITEMS).collect(),
    })
}

/// Characters that hide or reorder the text around them.
fn is_hidden(c: char) -> bool { c.is_control() || matches!(c, '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}') }
fn is_plain(text: &str) -> bool { !text.contains(is_hidden) }
fn clean(text: &str) -> String { text.replace(char::is_control, " ").replace(is_hidden, "") }

#[cfg(test)]
#[path = "plugins_tests.rs"]
mod tests;
