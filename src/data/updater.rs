//! Putting a newer PawPal in place of this one, when the user asks for it.
//!
//! What's downloaded gets to run on the user's computer, so it's only used when it's in a list of checksums signed
//! with the project's own key (see packaging/sign-release.sh). Being on the release page isn't enough. The names in
//! the list hold the version, so an older release can't be passed off as a newer one.

use std::io::Read;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

use super::updates::WEBSITE;
use super::web::{self, Failure};

/// The public half of the key releases are signed with. The key itself is the last 32 bytes of the file.
const PUBLIC_KEY: &[u8; 44] = include_bytes!("../../packaging/update-key.der");
const CHECKSUMS: &str = "SHA256SUMS";
const SIGNATURE: &str = "SHA256SUMS.sig";
/// Most that's downloaded (bytes): the list or its signature, and the new version.
const MAX_LIST: u64 = 64 * 1024;
const MAX_APP: u64 = 200 * 1024 * 1024;
/// What the new version is started with, so that it can say it's there.
pub const UPDATED: &str = "--updated";

/// A newer version that was checked and is ready to be put in place.
pub struct Ready(os::Ready);

impl Ready {
    /// Puts it in place and has it start as soon as this PawPal has quit, which has to come right after.
    pub fn install(self) -> Result<(), String> { self.0.install() }
}

/// Whether this copy of PawPal can be replaced. Otherwise the user gets the new one from its page.
pub fn can_install() -> bool { os::folder().is_some() }

/// Downloads `version` and checks it. Slow, so call it off the main thread.
pub fn fetch(version: &str) -> Result<Ready, String> {
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_digit() || c == '.') { return Err("Its version number looks odd.".into()) }
    let folder = os::folder().ok_or("This copy of PawPal can't be replaced.")?;
    os::clear(&folder);
    std::fs::create_dir(&folder).map_err(|e| format!("There's nowhere to put it: {e}."))?;
    let ready = download(version, &os::file(version), &folder).and_then(|file| os::prepare(&file, &folder, version));
    if ready.is_err() { os::clear(&folder) }
    ready.map(Ready)
}

/// Downloads the release's `name` into `folder`, and makes sure it's the one that was signed.
fn download(version: &str, name: &str, folder: &Path) -> Result<PathBuf, String> {
    let get = |name: &str, max| {
        let to = folder.join(name);
        web::download(&format!("{WEBSITE}/releases/download/v{version}/{name}"), &to, max).map(|()| to).map_err(|e| match e {
            Failure::Offline => "The download didn't finish. Check your internet connection and try again.".to_string(),
            Failure::Status(404) => "Its files aren't all there yet. Try again in a few minutes.".into(),
            Failure::Status(s) => format!("GitHub answered with an error ({s})."),
        })
    };
    let read = |p: PathBuf| std::fs::read(p).map_err(|e| e.to_string());
    let (list, signature) = (read(get(CHECKSUMS, MAX_LIST)?)?, read(get(SIGNATURE, MAX_LIST)?)?);
    let key = PUBLIC_KEY.last_chunk().expect("a key of 32 bytes");
    let expected = signed_checksum(&list, &signature, key, name).ok_or("It isn't signed by PawPal's maker, so it wasn't installed.")?;
    let file = get(name, MAX_APP)?;
    if checksum(&file).map_err(|e| e.to_string())? != expected { return Err("The download isn't what PawPal's maker signed, so it wasn't installed.".into()) }
    Ok(file)
}

/// The SHA-256 of `name` in `list` (as `sha256sum` prints it), if `key` signed the list.
fn signed_checksum(list: &[u8], signature: &[u8], key: &[u8; 32], name: &str) -> Option<String> {
    VerifyingKey::from_bytes(key).ok()?.verify_strict(list, &Signature::from_slice(signature).ok()?).ok()?;
    let line = std::str::from_utf8(list).ok()?.lines().find_map(|l| l.split_once("  ").filter(|(_, n)| *n == name))?;
    Some(line.0.to_string())
}

fn checksum(file: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(file)?;
    let (mut hash, mut part) = (Sha256::new(), vec![0; 64 * 1024]);
    loop {
        match file.read(&mut part)? {
            0 => return Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect()),
            n => hash.update(&part[..n]),
        }
    }
}

/// The new app is copied out of its disk image to next to this one, and then they trade places.
#[cfg(target_os = "macos")]
mod os {
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::time::Duration;

    use crate::data::program;

    /// Waits for this PawPal (its process id is $1) to quit, opens the new one ($2), and clears up ($3).
    const REOPEN: &str = r#"n=0; while kill -0 "$1" 2>/dev/null && [ $n -lt 150 ]; do sleep 0.2; n=$((n+1)); done; /usr/bin/open "$2" --args "$4"; rm -rf "$3""#;

    pub struct Ready { app: PathBuf, folder: PathBuf }

    /// The PawPal.app that `exe` is in. None when macOS runs it from a temporary place, or from its disk image.
    pub fn bundle(exe: &Path) -> Option<PathBuf> {
        let app = exe.parent()?.parent()?.parent()?;
        let temporary = app.starts_with("/Volumes") || app.components().any(|c| c.as_os_str() == "AppTranslocation");
        (app.extension()? == "app" && !temporary).then(|| app.to_path_buf())
    }

    fn app() -> Option<PathBuf> { bundle(&std::env::current_exe().ok()?) }

    /// Next to the app, since trading places only works on the same disk.
    pub fn folder() -> Option<PathBuf> { Some(app()?.parent()?.join(".PawPal-update")) }

    pub fn file(version: &str) -> String { format!("PawPal-{version}-macOS.dmg") }

    /// Takes away what an update that was cut short left behind.
    pub fn clear(folder: &Path) {
        if folder.join("image").exists() { let _ = detach(folder); }
        let _ = std::fs::remove_dir_all(folder);
    }

    fn tool(cmd: &mut Command) -> Result<(), String> {
        let name = cmd.get_program().to_string_lossy().into_owned();
        let cmd = std::mem::replace(cmd, Command::new(""));
        match program::run(cmd, None, Duration::from_secs(120)) {
            Ok(done) if done.status.success() => Ok(()),
            _ => Err(format!("The new version couldn't be unpacked ({name}).")),
        }
    }

    fn detach(folder: &Path) -> Result<(), String> { tool(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(folder.join("image"))) }

    pub fn prepare(image: &Path, folder: &Path, version: &str) -> Result<Ready, String> {
        let (inside, new) = (folder.join("image"), folder.join("new.app"));
        std::fs::create_dir(&inside).map_err(|e| e.to_string())?;
        tool(Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&inside).arg(image))?;
        let copied = tool(Command::new("/usr/bin/ditto").arg(inside.join("PawPal.app")).arg(&new));
        detach(folder)?;
        copied?;
        tool(Command::new("/usr/bin/codesign").args(["--verify", "--deep"]).arg(&new))?;
        let info = plist::Value::from_file(new.join("Contents/Info.plist")).ok();
        let found = info.as_ref().and_then(|i| i.as_dictionary()?.get("CFBundleShortVersionString")?.as_string());
        if found != Some(version) { return Err("The download holds another version.".into()) }
        Ok(Ready { app: app().ok_or("PawPal was moved.")?, folder: folder.to_path_buf() })
    }

    /// Puts `new` where `app` is, and `app` at `old`. Everything stays as it was when that doesn't work.
    pub fn trade(app: &Path, new: &Path, old: &Path) -> std::io::Result<()> {
        std::fs::rename(app, old)?;
        std::fs::rename(new, app).inspect_err(|_| { let _ = std::fs::rename(old, app); })
    }

    impl Ready {
        pub fn install(self) -> Result<(), String> {
            let Ready { app, folder } = self;
            trade(&app, &folder.join("new.app"), &folder.join("old.app")).map_err(|e| {
                clear(&folder);
                format!("macOS didn't let PawPal replace itself: {e}.")
            })?;
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", REOPEN, "PawPal update"]).arg(std::process::id().to_string()).arg(&app).arg(&folder).arg(super::UPDATED);
            // A group of its own, so it isn't stopped along with PawPal.
            std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
            cmd.spawn().map(drop).map_err(|_| "The new version is in place. Quit PawPal and open it again to use it.".into())
        }
    }
}

/// The new version's own installer does it, without asking anything.
#[cfg(windows)]
mod os {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub struct Ready { setup: PathBuf }

    /// Only for a PawPal that was installed: its uninstaller is next to it.
    pub fn folder() -> Option<PathBuf> {
        let installed = std::env::current_exe().ok()?.parent()?.join("unins000.exe").exists();
        installed.then(|| std::env::temp_dir().join("PawPal-update"))
    }

    pub fn file(version: &str) -> String { format!("PawPal-{version}-Windows-Setup.exe") }

    pub fn clear(folder: &Path) { let _ = std::fs::remove_dir_all(folder); }

    pub fn prepare(setup: &Path, _folder: &Path, _version: &str) -> Result<Ready, String> { Ok(Ready { setup: setup.to_path_buf() }) }

    impl Ready {
        pub fn install(self) -> Result<(), String> {
            // /REOPEN is PawPal's own: see packaging/windows/pawpal.iss.
            let started = Command::new(&self.setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/REOPEN"]).spawn();
            started.map(drop).map_err(|e| format!("The installer didn't start: {e}."))
        }
    }
}

/// On Linux a package can only be installed with the user's password, so the new version is got from its page.
#[cfg(not(any(target_os = "macos", windows)))]
mod os {
    use std::path::{Path, PathBuf};

    pub struct Ready;

    pub fn folder() -> Option<PathBuf> { None }
    pub fn file(version: &str) -> String { format!("PawPal-{version}-Linux-x86_64.tar.gz") }
    pub fn clear(_folder: &Path) {}
    pub fn prepare(_file: &Path, _folder: &Path, _version: &str) -> Result<Ready, String> { Err("Get it from its page.".into()) }

    impl Ready {
        pub fn install(self) -> Result<(), String> { Err("Get it from its page.".into()) }
    }
}

#[cfg(test)]
#[path = "updater_tests.rs"]
mod tests;
