//! Newer versions of PawPal: looking for one once a day, telling the user, and putting it in place when they say so.

use std::sync::mpsc::{Receiver, TryRecvError};

use super::{now_secs, App};
use crate::data::settings;
use crate::data::updater::{self, Ready};
use crate::data::updates::{self, Release};
use crate::platform;

const THIS: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Updates {
    /// A newer release than this build, once a check has found one.
    pub(super) found: Option<Release>,
    /// A check has got an answer from GitHub.
    checked: bool,
    rx: Option<Receiver<Option<Release>>>,
    /// When to look next (seconds since the epoch).
    pub(super) next_check: f64,
    /// The new version, while it's being downloaded.
    fetching: Option<Receiver<Result<Ready, String>>>,
    /// The new version is in place, and starts once this one has quit.
    pub(super) replaced: bool,
}

impl Updates {
    pub(super) fn is_fetching(&self) -> bool { self.fetching.is_some() }
}

/// The button that gets the new version, wherever this PawPal is.
fn get_it() -> &'static str { if updater::can_install() { "Update Now" } else { "Download Update" } }

impl App {
    /// Every second: looks for a newer PawPal once a day (and at launch) in the background, and picks up what came
    /// of that, or of getting it.
    pub(super) fn check_for_updates(&mut self) {
        self.put_in_place();
        if let Some(rx) = &self.updates.rx {
            let Ok(latest) = rx.try_recv() else { return };
            self.updates.rx = None;
            self.updates.checked |= latest.is_some();
            self.updates.found = updates::newer_than_this(latest);
            self.build_tray();
        }
        if !settings::check_updates() || now_secs() < self.updates.next_check { return }
        self.updates.next_check = now_secs() + updates::CHECK_EVERY;
        let (tx, rx) = std::sync::mpsc::channel();
        self.updates.rx = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(updates::fetch_latest()); });
    }

    /// What a pet says about a new version, once for each.
    pub(super) fn update_to_tell(&mut self) -> Option<String> {
        let r = self.updates.found.as_ref().filter(|r| !self.updates.is_fetching() && settings::update_told().as_ref() != Some(&r.version))?;
        settings::set_update_told(r.version.clone());
        Some(format!("🎁 PawPal {} is out! Click me to {}", r.version, if updater::can_install() { "update" } else { "get it" }))
    }

    /// Gets the new version and puts it in place, or opens its page where that isn't possible.
    pub(super) fn start_update(&mut self) {
        let Some(r) = self.updates.found.clone() else { return };
        if self.updates.is_fetching() { return }
        if !updater::can_install() { return platform::open(&r.url) }
        self.world.tell_for(&format!("Getting PawPal {}… ⬇️ I'll be right back after that", r.version), 6.0);
        let (tx, rx) = std::sync::mpsc::channel();
        self.updates.fetching = Some(rx);
        std::thread::spawn(move || { let _ = tx.send(updater::fetch(&r.version)); });
        self.build_tray();
    }

    /// Trades places with the new version, once it has been downloaded and checked.
    fn put_in_place(&mut self) {
        let got = match self.updates.fetching.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(got)) => got,
            Some(Err(TryRecvError::Disconnected)) => Err("Something went wrong while getting it.".into()),
        };
        self.updates.fetching = None;
        self.save_pets();
        match got.and_then(Ready::install) {
            Ok(()) => self.updates.replaced = true,
            Err(e) => {
                self.build_tray();
                let text = format!("{e}\n\nYou can also download it from its page and install it yourself.");
                if platform::alert("Couldn't update PawPal", &text, &["Open Page", "Close"], true) != Some(0) { return }
                if let Some(r) = &self.updates.found { platform::open(&r.url) }
            }
        }
    }

    /// Says so after an update, since nothing else shows that it worked.
    pub(super) fn greet_after_update(&mut self) {
        if std::env::args().any(|a| a == updater::UPDATED) { self.world.tell_for(&format!("All new! This is PawPal {THIS} 🎉"), 6.0) }
    }

    /// Shows the version and who made PawPal, with a way to its web page, or to the newer version if there is one.
    pub(super) fn about(&mut self) {
        let mut text = format!("Version {THIS}\n\n{}\n\nMade by anggiedwarsa\n{}", env!("CARGO_PKG_DESCRIPTION"), updates::WEBSITE);
        match &self.updates.found {
            Some(r) => {
                text += &format!("\n\nPawPal {} is out!", r.version);
                if platform::alert("About PawPal", &text, &[get_it(), "Close"], false) == Some(0) { self.start_update() }
            }
            None => {
                if self.updates.checked { text += "\n\nYou have the latest version." }
                match platform::alert("About PawPal", &text, &["Check for Updates", "Visit Website", "Close"], false) {
                    Some(0) => self.check_now(),
                    Some(1) => platform::open(updates::WEBSITE),
                    _ => {}
                }
            }
        }
    }

    /// "Check for Updates" in About: asks GitHub right away (even with the daily check off) and says what it found.
    fn check_now(&mut self) {
        let Some(latest) = updates::fetch_latest() else {
            let text = "PawPal couldn't reach GitHub. Check your internet connection and try again.";
            platform::alert("Couldn't check for updates", text, &["OK"], true);
            return;
        };
        self.updates.checked = true;
        self.updates.found = updates::newer_than_this(Some(latest));
        self.build_tray();
        match &self.updates.found {
            Some(r) => {
                // They know now, so no pet needs to come and tell it.
                settings::set_update_told(r.version.clone());
                let how = if updater::can_install() { "PawPal closes for a moment and comes back updated. Your pets and settings stay." } else { "Download the new one from its release page." };
                if platform::alert(&format!("PawPal {} is out!", r.version), &format!("You have version {THIS}. {how}"), &[get_it(), "Later"], false) == Some(0) { self.start_update() }
            }
            None => { platform::alert("You're up to date", &format!("PawPal {THIS} is the latest version."), &["OK"], false); }
        }
    }
}
