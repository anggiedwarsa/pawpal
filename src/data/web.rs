//! Fetching a web page with the system's curl, so PawPal needs no TLS library of its own.

use std::io::Write;
use std::process::{Command, Stdio};

/// Why a page couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No connection, no such server, or it took too long.
    Offline,
    /// The server answered with this error status.
    Status(u16),
}

impl Failure {
    /// The server didn't accept the token, or it isn't allowed to read this.
    pub fn is_refusal(self) -> bool { matches!(self, Failure::Status(401 | 403)) }
}

/// The body at `url`, or None when offline, on an error status, or if curl is missing.
/// Slow (it goes over the network), so call it off the main thread.
pub fn get(url: &str, headers: &[&str]) -> Option<String> { fetch(url, headers, &[]).ok() }

/// The body at `url` for a request with a secret token: over https only, wherever it's sent on to.
pub fn get_private(url: &str, headers: &[&str]) -> Result<String, Failure> { fetch(url, headers, &["--proto", "=https"]) }

fn fetch(url: &str, headers: &[&str], extra: &[&str]) -> Result<String, Failure> {
    let mut cmd = Command::new("curl");
    // The address and headers can hold secrets, so they're passed on stdin (-K -): arguments show in the
    // system's list of running programs.
    cmd.args(["-q", "-sSL", "-g", "--max-time", "20", "-A", "PawPal", "-w", "\n%{http_code}"]).args(extra).args(["-K", "-"]);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console flashing up
    }
    let mut child = cmd.spawn().map_err(|_| Failure::Offline)?;
    // Dropping stdin at the end of the statement closes it, so curl knows that's all.
    let sent = child.stdin.take().map(|mut i| i.write_all(config(url, headers).as_bytes()));
    let out = child.wait_with_output().map_err(|_| Failure::Offline)?;
    if !out.status.success() || !matches!(sent, Some(Ok(()))) { return Err(Failure::Offline) }
    split_status(&String::from_utf8_lossy(&out.stdout))
}

/// A curl config file asking for `url` with these headers.
fn config(url: &str, headers: &[&str]) -> String {
    let quote = |s: &str| s.replace(['\r', '\n'], "").replace('\\', "\\\\").replace('"', "\\\"");
    let mut c = format!("url = \"{}\"\n", quote(url));
    for h in headers { c += &format!("header = \"{}\"\n", quote(h)) }
    c
}

/// Splits what curl printed into the body and, on the last line, the status.
fn split_status(out: &str) -> Result<String, Failure> {
    let (body, status) = out.rsplit_once('\n').ok_or(Failure::Offline)?;
    match status.trim().parse::<u16>() {
        Ok(200..=299) => Ok(body.to_string()),
        Ok(s) => Err(Failure::Status(s)),
        Err(_) => Err(Failure::Offline),
    }
}

/// `text` as part of a web address (`São Paulo` → `S%C3%A3o%20Paulo`).
pub fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
