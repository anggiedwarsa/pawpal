//! Running another program for a moment: what it prints is read up to a limit, and it's stopped, with everything
//! it started, when it takes too long.

use std::io::{Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// Most a program may print (bytes).
const MAX_OUTPUT: u64 = 256 * 1024;

#[derive(Debug)]
pub struct Finished {
    pub status: ExitStatus,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

/// Why a program didn't finish.
#[derive(Debug)]
pub enum Unfinished {
    NotStarted(std::io::Error),
    TooSlow,
    TooMuch,
}

/// Runs `cmd` with `input` on its stdin. Slow, so call it off the main thread.
pub fn run(mut cmd: Command, input: Option<&str>, limit: Duration) -> Result<Finished, Unfinished> {
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    // A group of its own, so that whatever it starts can be stopped with it.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().map_err(Unfinished::NotStarted)?;
    if let (Some(mut to), Some(text)) = (child.stdin.take(), input.map(String::from)) {
        // In a thread, since a program that doesn't read it would hold this up. Dropping `to` tells it that's all.
        std::thread::spawn(move || { let _ = to.write_all(text.as_bytes()); });
    }
    let (out, err) = (read(child.stdout.take()), read(child.stderr.take()));
    let began = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < limit => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                stop(&mut child);
                return Err(Unfinished::TooSlow);
            }
        }
    };
    // Something it left running may hold on to these, so they're not waited for long.
    let take = |r: Receiver<Vec<u8>>| r.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    let out = take(out);
    if out.len() as u64 > MAX_OUTPUT { return Err(Unfinished::TooMuch) }
    Ok(Finished { status, out, err: take(err) })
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

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
