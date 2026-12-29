//! News from outside: programs that use `pawpal --say`, Claude Code, GitHub and Forgejo, the weather, to-do
//! apps and plugins. Each is asked now and then in a short-lived thread, and only while the user is at the computer, so
//! nothing runs in between.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};

use super::workday::ACTIVE;
use super::{now_secs, App};
use crate::data::forge::{self, Checks, Findings, ForgeAccount, Seen};
use crate::data::plugins::{self, Output, Plugin, Trouble};
use crate::data::settings;
use crate::data::weather::{self, Town};
use crate::data::web::Failure;
use crate::data::{claude, claude_code, inbox, todoist};
use crate::domain::Activity::Remind;
use crate::domain::{ClickAction, Notice, Task};
use crate::engine::news::{Mood, News};
use crate::engine::seasons::Touch;
use crate::engine::tasks::{due_text, DueTasks};
use crate::engine::weather::{Forecast, Told};
use crate::platform;

/// How often the Reminders app is read (seconds).
const REMINDERS_EVERY: f64 = 2.0 * 60.0;
/// A forecast older than this (seconds) says nothing about now.
const FORECAST_LASTS: f64 = 2.0 * weather::REFRESH_EVERY;
/// How long a due task is worth saying (seconds).
const TASK_LASTS: f64 = 10.0 * 60.0;
/// A plugin that fails this many times in a row is mentioned; fewer may just be the network.
const FAILS_TOLD: u32 = 3;

/// What `Sources::answered` goes by.
const WEATHER: &str = "weather";
const TODOIST: &str = "todoist";
const REMINDERS: &str = "reminders";
fn plugin_key(id: &str) -> String { format!("plugin:{id}") }

const GITHUB_HELP: &str = "Paste a personal access token (classic) with only the “notifications” scope.\n\nMake one on GitHub: Settings → Developer settings → Personal access tokens → Tokens (classic). GitHub doesn't let fine-grained tokens read notifications.";
const FORGEJO_HELP: &str = "Your Forgejo (or Gitea) server's address, such as codeberg.org";
const FORGEJO_TOKEN_HELP: &str = "Paste an access token for it, with Read permission for “issue” and “repository”.\n\nMake one on the server: Settings → Applications → Access tokens.";
const TODOIST_HELP: &str = "Paste your Todoist API token.\n\nIn Todoist: Settings → Integrations → Developer → API token.";
const TOWN_HELP: &str = "Which town's weather should your pets follow?\n\nThe forecast comes from Open-Meteo.com, which is sent only the town. Leave it empty to turn this off.";

/// An answer from one of the threads.
enum Answer {
    Forge { name: String, result: Result<Findings, Failure>, checks: Checks },
    ForgeAdded(ForgeAccount, Result<Findings, Failure>),
    Todoist(Result<Vec<Task>, Failure>),
    TodoistAdded(String, Result<Vec<Task>, Failure>),
    Reminders(Vec<Task>),
    Town(Result<Option<Town>, ()>),
    Weather(Town, Option<Forecast>),
    Plugin { id: String, name: String, result: Result<Output, Trouble> },
    /// The first run of a plugin the user just approved, with the fingerprint of its files.
    PluginAdded { id: String, name: String, approved: String, result: Result<Output, Trouble> },
    /// Claude's answer to the user's question, or why there isn't one.
    Claude(Result<claude::Answer, String>),
}

pub struct Sources {
    pub(super) news: News,
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    /// When to ask each next (seconds since the epoch).
    next_forge: f64,
    next_todoist: f64,
    next_reminders: f64,
    next_weather: f64,
    next_scan: f64,
    next_plugin: HashMap<String, f64>,
    /// What's in the plugins folder, turned on or not.
    pub(super) plugins: Vec<(String, Result<Plugin, String>)>,
    /// By plugin, in a fixed order so the menu doesn't change by itself.
    plugin_tasks: BTreeMap<String, Vec<Task>>,
    plugin_seen: HashMap<String, Seen>,
    /// How many times in a row each plugin failed.
    plugin_fails: HashMap<String, u32>,
    seen: HashMap<String, Seen>,
    checks: HashMap<String, Checks>,
    /// Accounts whose token was turned down, so it's said once.
    refused: HashSet<String>,
    todoist: Vec<Task>,
    reminders: Vec<Task>,
    due: DueTasks,
    /// The last forecast and when it came.
    forecast: Option<(Forecast, f64)>,
    weather_told: Told,
    /// When the weather, each to-do app and each plugin last answered, whatever it said (seconds since the epoch).
    answered: HashMap<String, f64>,
    /// Whether Claude Code has PawPal's hook; None where it isn't installed. Kept so its settings aren't
    /// read every time the menu is made.
    pub(super) claude: Option<bool>,
}

impl Default for Sources {
    fn default() -> Sources {
        let (tx, rx) = mpsc::channel();
        Sources {
            news: News::default(),
            tx,
            rx,
            next_forge: 0.0,
            next_todoist: 0.0,
            next_reminders: 0.0,
            next_weather: 0.0,
            next_scan: 0.0,
            next_plugin: HashMap::new(),
            plugins: Vec::new(),
            plugin_tasks: BTreeMap::new(),
            plugin_seen: HashMap::new(),
            plugin_fails: HashMap::new(),
            seen: HashMap::new(),
            checks: HashMap::new(),
            refused: HashSet::new(),
            todoist: Vec::new(),
            reminders: Vec::new(),
            due: DueTasks::default(),
            forecast: None,
            weather_told: Told::default(),
            answered: HashMap::new(),
            claude: claude_connected(),
        }
    }
}

fn claude_connected() -> Option<bool> { claude_code::is_installed().then(|| claude_code::settings_file().is_some_and(|f| claude_code::is_connected(&f))) }

impl Sources {
    /// Today's tasks from every to-do app.
    pub(super) fn tasks(&self) -> impl Iterator<Item = &Task> { self.todoist.iter().chain(&self.reminders).chain(self.plugin_tasks.values().flatten()) }

    /// The forecast, unless it's too old to go by.
    pub(super) fn forecast(&self) -> Option<&Forecast> { self.forecast.as_ref().filter(|(_, at)| now_secs() - at < FORECAST_LASTS).map(|(f, _)| f) }

    /// Rain or snow coming down right now.
    pub(super) fn touch(&self) -> Option<Touch> { self.forecast()?.now.touch() }

    /// The morning briefing's line about the weather, which counts as told from here on.
    pub(super) fn weather_of_the_day(&mut self) -> Option<String> {
        let f = self.forecast()?.clone();
        self.weather_told.day(&f, now_secs(), platform::local_hour(), platform::local_date())
    }

    /// Whether anything the morning briefing draws on hasn't answered since `since`.
    pub(super) fn is_waiting(&self, since: f64) -> bool {
        let plugins = self.plugins.iter().filter(|(id, p)| p.is_ok() && settings::plugin(id).is_some()).map(|(id, _)| plugin_key(id));
        let others = [(settings::town().is_some(), WEATHER), (settings::todoist().is_some(), TODOIST), (settings::reminders(), REMINDERS)];
        let others = others.into_iter().filter(|(on, _)| *on).map(|(_, key)| key.to_string());
        plugins.chain(others).any(|key| self.answered.get(&key).is_none_or(|at| *at < since))
    }

    /// Asks Claude about the user's day, in the background.
    pub(super) fn ask_claude(&self, question: String, about: serde_json::Value) { self.ask(move || Answer::Claude(claude::ask(&question, &about))) }

    /// Runs `work` in a thread; its answer is picked up by `poll_sources`.
    fn ask(&self, work: impl FnOnce() -> Answer + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || { let _ = tx.send(work()); });
    }

    fn say(&mut self, text: String, now: f64) { self.news.add(Notice { text, at: now, ..Default::default() }) }

    /// Asks whatever is due to be asked again.
    fn ask_around(&mut self, now: f64) {
        if now >= self.next_forge {
            self.next_forge = now + forge::REFRESH_EVERY;
            for a in settings::forges() {
                let mut checks = self.checks.get(&a.name()).cloned().unwrap_or_default();
                self.ask(move || {
                    let result = forge::check(&a, &mut checks);
                    Answer::Forge { name: a.name(), result, checks }
                });
            }
        }
        if now >= self.next_todoist {
            self.next_todoist = now + todoist::REFRESH_EVERY;
            if let Some(token) = settings::todoist() { self.ask(move || Answer::Todoist(todoist::fetch(&token))) }
        }
        if now >= self.next_reminders {
            self.next_reminders = now + REMINDERS_EVERY;
            if settings::reminders() {
                let tx = self.tx.clone();
                let midnight = now - platform::local_hour() * 3600.0;
                platform::fetch_reminders(midnight - 1.0, midnight + 24.0 * 3600.0 - 1.0, move |tasks| { let _ = tx.send(Answer::Reminders(tasks)); });
            }
        }
        if now >= self.next_weather {
            self.next_weather = now + weather::REFRESH_EVERY;
            if let Some(town) = settings::town() {
                self.ask(move || {
                    let f = weather::fetch(&town);
                    Answer::Weather(town, f)
                });
            }
        }
        if now >= self.next_scan {
            self.next_scan = now + plugins::SCAN_EVERY;
            self.plugins = plugins::scan(&plugins::root());
        }
        for (id, p) in &self.plugins {
            let (Ok(p), Some(approved)) = (p, settings::plugin(id)) else { continue };
            if now < self.next_plugin.get(id).copied().unwrap_or(0.0) { continue }
            self.next_plugin.insert(id.clone(), now + p.every());
            let (id, name) = (id.clone(), p.name.clone());
            self.ask(move || {
                let result = plugins::run(&plugins::root().join(&id), &approved, plugins::TIME_LIMIT);
                Answer::Plugin { id, name, result }
            });
        }
    }

    fn heard_plugin(&mut self, id: String, name: &str, result: Result<Output, Trouble>, now: f64) {
        match result {
            Ok(out) => {
                self.plugin_fails.remove(&id);
                for i in self.plugin_seen.entry(id.clone()).or_default().fresh(out.news) {
                    self.news.add(Notice { text: i.text, link: i.link, at: now, ..Default::default() });
                }
                self.plugin_tasks.insert(id, out.tasks);
            }
            Err(Trouble::Changed) => {
                self.forget_plugin(&id);
                self.say(format!("🧩 {name}'s files changed, so I turned it off. If that was you, turn it on again under Settings → Connections → Plugins"), now);
            }
            Err(Trouble::Failed(why)) => {
                let fails = self.plugin_fails.entry(id).or_default();
                *fails += 1;
                if *fails == FAILS_TOLD { self.say(format!("🧩 {name} isn't working: {why}"), now) }
            }
        }
    }

    /// Turns a plugin off.
    fn forget_plugin(&mut self, id: &str) {
        settings::set_plugin(id, None);
        self.next_plugin.remove(id);
        self.plugin_tasks.remove(id);
        self.plugin_seen.remove(id);
        self.plugin_fails.remove(id);
    }

    /// An account's token was turned down: says so, the first time.
    fn turned_down(&mut self, name: &str, now: f64) {
        if self.refused.insert(name.to_string()) {
            self.say(format!("🔑 {name} no longer accepts its token. Connect it again under Settings → Connections"), now);
        }
    }

    /// `briefing`: the morning briefing is still to come, and tells about the weather itself.
    fn heard_weather(&mut self, f: Forecast, now: f64, briefing: bool) {
        if let Some((text, until)) = self.weather_told.news(&f, now, platform::local_hour(), platform::local_date(), briefing) {
            self.news.add(Notice { text, at: now, until: Some(until), ..Default::default() });
        }
        self.forecast = Some((f, now));
    }
}

impl App {
    /// Every second: picks up what came in, asks again where it's time, and sends a pet out with the next bit of news.
    pub(super) fn poll_sources(&mut self) {
        let now = now_secs();
        for n in inbox::collect(&inbox::dir(), now) { self.sources.news.add(n) }
        while let Ok(a) = self.sources.rx.try_recv() { self.heard(a, now) }
        let away = self.world.mouse_still > ACTIVE && self.world.since_key > ACTIVE;
        let s = &mut self.sources;
        if !away {
            s.ask_around(now);
            if let Some(t) = s.due.due(s.todoist.iter().chain(&s.reminders).chain(s.plugin_tasks.values().flatten()), now) {
                s.news.add(Notice { text: due_text(&t.title), link: t.link.clone(), urgent: true, at: now, until: Some(now + TASK_LASTS) });
            }
        }
        let w = &self.world;
        if w.pets.is_empty() || w.pets.iter().any(|p| p.activity == Remind) { return }
        let mood = if w.sharing {
            Mood::Private
        } else if away || w.fullscreen || w.focusing || self.calls.on {
            Mood::Busy
        } else {
            Mood::Free
        };
        // The user is waiting for this one, so only others watching the screen hold it back.
        if !w.sharing {
            if let Some(text) = self.take_answer() { return self.world.remind(&text) }
        }
        if let Some((text, click)) = self.sources.news.next(now, mood) { return self.world.remind_with(&text, click) }
        if mood == Mood::Free {
            if let Some(text) = self.update_to_tell() { self.world.remind_with(&text, Some(ClickAction::Update)) }
        }
    }

    fn heard(&mut self, a: Answer, now: f64) {
        let briefing = self.briefing_due();
        let s = &mut self.sources;
        let from = match &a {
            Answer::Weather(..) => Some(WEATHER.to_string()),
            Answer::Todoist(_) => Some(TODOIST.to_string()),
            Answer::Reminders(_) => Some(REMINDERS.to_string()),
            Answer::Plugin { id, .. } => Some(plugin_key(id)),
            _ => None,
        };
        if let Some(key) = from { s.answered.insert(key, now); }
        match a {
            Answer::Claude(answer) => self.heard_claude(answer),
            Answer::Forge { name, result, checks } => {
                // Disconnected while it was being asked.
                if !settings::forges().iter().any(|f| f.name() == name) { return }
                match result {
                    Ok(found) => {
                        s.refused.remove(&name);
                        s.checks.insert(name.clone(), checks);
                        for i in s.seen.entry(name).or_default().fresh(found) {
                            s.news.add(Notice { text: i.text, link: i.link, at: now, ..Default::default() });
                        }
                    }
                    Err(e) if e.is_refusal() => s.turned_down(&name, now),
                    Err(_) => {}
                }
            }
            Answer::ForgeAdded(account, result) => match result {
                Ok(found) => {
                    let (name, n) = (account.name(), found.items.iter().filter(|i| i.waiting).count());
                    settings::add_forge(account);
                    s.refused.remove(&name);
                    let mut seen = Seen::default();
                    seen.fresh(found);
                    s.seen.insert(name.clone(), seen);
                    let waiting = match n { 0 => "Nothing's waiting for you".into(), 1 => "1 thing is waiting for you".into(), n => format!("{n} things are waiting for you") };
                    self.world.tell(&format!("Connected to {name}! 🎉 {waiting}"));
                }
                Err(e) => cannot_connect(&account.name(), e),
            },
            Answer::Todoist(_) if settings::todoist().is_none() => {}
            Answer::Todoist(Ok(tasks)) => {
                s.refused.remove("Todoist");
                s.todoist = tasks;
            }
            Answer::Todoist(Err(e)) => {
                if e.is_refusal() { s.turned_down("Todoist", now) }
            }
            Answer::TodoistAdded(token, Ok(tasks)) => {
                settings::set_todoist(Some(token));
                s.refused.remove("Todoist");
                let n = tasks.len();
                s.todoist = tasks;
                self.world.tell(&format!("Connected to Todoist! ✅ {n} task{} today", if n == 1 { "" } else { "s" }));
            }
            Answer::TodoistAdded(_, Err(e)) => cannot_connect("Todoist", e),
            Answer::Reminders(tasks) => {
                if settings::reminders() { s.reminders = tasks }
            }
            Answer::Town(Ok(Some(town))) => {
                self.world.tell(&format!("I'll watch the sky over {} ☔", town.name));
                settings::set_town(Some(town));
                (s.next_weather, s.weather_told, s.forecast) = (0.0, Told::default(), None);
            }
            Answer::Town(Ok(None)) => { platform::alert("PawPal couldn't find that town", "Check the spelling, or try the nearest bigger town.", &["OK"], true); }
            Answer::Town(Err(())) => { platform::alert("Couldn't look up that town", "Check your internet connection and try again.", &["OK"], true); }
            Answer::Weather(town, forecast) => {
                if settings::town() != Some(town) { return }
                if let Some(f) = forecast { s.heard_weather(f, now, briefing) }
                self.read_clock();
            }
            // Turned off while it was running.
            Answer::Plugin { id, .. } if settings::plugin(&id).is_none() => {}
            Answer::Plugin { id, name, result } => s.heard_plugin(id, &name, result, now),
            Answer::PluginAdded { id, name, approved, result: Ok(out) } => {
                settings::set_plugin(&id, Some(approved));
                s.next_plugin.insert(id.clone(), now + plugins::SCAN_EVERY);
                s.heard_plugin(id, &name, Ok(out), now);
                self.world.tell(&format!("{name} is on! 🧩"));
            }
            Answer::PluginAdded { name, result: Err(e), .. } => {
                let why = match e {
                    Trouble::Changed => "its files changed just now".into(),
                    Trouble::Failed(why) => why,
                };
                platform::alert(&format!("Couldn't turn on “{name}”"), &format!("{why}."), &["OK"], true);
            }
        }
    }

    /// Turns a plugin off, or on once the user has approved it and it has run without trouble.
    pub(super) fn toggle_plugin(&mut self, id: &str) {
        let dir = plugins::root().join(id);
        if settings::plugin(id).is_some() {
            self.sources.forget_plugin(id);
            self.world.tell("Okay, no more news from that plugin 🧩");
            return;
        }
        // The fingerprint comes first: if the files change while the user is reading, it won't run.
        let (approved, p) = match plugins::fingerprint(&dir).and_then(|f| Ok((f, Plugin::load(&dir)?))) {
            Ok(x) => x,
            Err(why) => { platform::alert("That plugin can't be used", &format!("{id}: {why}."), &["OK"], true); return }
        };
        let text = format!(
            "A plugin is a program that can do anything you can on this computer, such as reading your files. Only turn on one that you wrote or that comes from someone you trust.\n\nPawPal will run this every {} minutes:\n{}\n\nIn the folder:\n{}\n\nIf its files change, PawPal turns it off until you've approved it again.",
            (p.every() / 60.0).round(), p.command(), dir.display()
        );
        // Cancel has to come last: closing the dialog counts as the last button on Linux and Windows.
        if platform::alert(&format!("Turn on “{}”?", p.name), &text, &["Turn On", "Cancel"], false) != Some(0) { return }
        let (id, name) = (id.to_string(), p.name);
        self.sources.ask(move || {
            let result = plugins::run(&dir, &approved, plugins::TIME_LIMIT);
            Answer::PluginAdded { id, name, approved, result }
        });
    }

    /// To-dos jotted down here and today's tasks from to-do apps.
    pub(super) fn open_todos(&self) -> usize { settings::todos().len() + self.sources.tasks().count() }

    pub(super) fn connect_github(&mut self) {
        let Some(token) = ask_for("Connect GitHub", GITHUB_HELP) else { return };
        self.try_forge(ForgeAccount::github(&token));
    }

    pub(super) fn connect_forgejo(&mut self) {
        let Some(server) = ask_for("Connect Forgejo", FORGEJO_HELP) else { return };
        if ForgeAccount::forgejo(&server, "").is_none() {
            platform::alert("That doesn't look like a server's address", "It should look like https://codeberg.org. PawPal only sends your token over https.", &["OK"], true);
            return;
        }
        let Some(token) = ask_for("Connect Forgejo", FORGEJO_TOKEN_HELP) else { return };
        if let Some(a) = ForgeAccount::forgejo(&server, &token) { self.try_forge(a) }
    }

    /// Checks that an account works; it's saved once it does.
    fn try_forge(&mut self, a: ForgeAccount) {
        self.sources.ask(move || {
            let result = forge::check(&a, &mut Checks::default());
            Answer::ForgeAdded(a, result)
        });
    }

    pub(super) fn disconnect_forge(&mut self, name: &str) {
        settings::remove_forge(name);
        self.sources.seen.remove(name);
        self.sources.checks.remove(name);
        self.sources.refused.remove(name);
        self.world.tell(&format!("Okay, no more news from {name}"));
    }

    pub(super) fn connect_todoist(&mut self) {
        let Some(token) = ask_for("Connect Todoist", TODOIST_HELP) else { return };
        self.sources.ask(move || {
            let result = todoist::fetch(&token);
            Answer::TodoistAdded(token, result)
        });
    }

    pub(super) fn disconnect_todoist(&mut self) {
        settings::set_todoist(None);
        self.sources.todoist.clear();
        self.world.tell("Okay, no more tasks from Todoist");
    }

    pub(super) fn toggle_reminders(&mut self) {
        let on = !settings::reminders();
        if on && platform::reminders_refused() {
            platform::alert("PawPal can't read Reminders", "Turn it on in System Settings → Privacy & Security → Reminders, then try again.", &["OK"], true);
            return;
        }
        settings::set_reminders(on);
        self.sources.reminders.clear();
        self.sources.next_reminders = 0.0;
    }

    /// "☔ Weather…": asks which town (an empty answer turns it off).
    pub(super) fn set_town(&mut self) {
        let current = settings::town().map(|t| t.name).unwrap_or_default();
        let Some(name) = platform::prompt_text("Weather", TOWN_HELP, &current) else { return };
        // "Paris, France" is how PawPal writes it, but towns are looked up by their name alone.
        let name = name.split(',').next().unwrap_or("").trim().to_string();
        if name.is_empty() {
            settings::set_town(None);
            self.sources.forecast = None;
            self.read_clock();
            return;
        }
        if current.split(',').next() == Some(name.as_str()) { return }
        self.sources.ask(move || Answer::Town(weather::find(&name)));
    }

    pub(super) fn toggle_claude(&mut self) {
        let Some(file) = claude_code::settings_file() else { return };
        let on = self.sources.claude != Some(true);
        let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        if on {
            // macOS runs an app that was never moved out of its download from a temporary place.
            if exe.is_empty() || exe.contains("/AppTranslocation/") || exe.starts_with("/Volumes/") {
                platform::alert("Move PawPal first", "Drag PawPal into Applications and open it from there, so Claude Code can find it.", &["OK"], true);
                return;
            }
            let text = format!("Your pets will tell you when Claude needs your OK or has finished, while you're doing something else.\n\nThis adds a hook to {}. A copy of the file as it is now is kept next to it.", file.display());
            if platform::alert("Connect Claude Code?", &text, &["Connect", "Cancel"], false) != Some(0) { return }
        }
        match claude_code::connect(&file, on.then_some(exe.as_str())) {
            Ok(()) => self.world.tell(if on { "I'll keep an eye on Claude 🤖" } else { "Okay, no more news from Claude Code" }),
            Err(e) => { platform::alert("Couldn't change Claude Code's settings", &e, &["OK"], true); }
        }
        self.sources.claude = claude_connected();
    }
}

/// Asks for a line of text; None when cancelled or left empty.
fn ask_for(title: &str, message: &str) -> Option<String> {
    platform::prompt_text(title, message, "").map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

fn cannot_connect(name: &str, e: Failure) {
    let why = match e {
        Failure::Offline => "It couldn't be reached. Check the address and your internet connection, then try again.".to_string(),
        e if e.is_refusal() => "It didn't accept that token. Check that it's complete and has the permissions asked for.".to_string(),
        Failure::Status(s) => format!("It gave an answer PawPal didn't expect (status {s}). Check the address, then try again."),
    };
    platform::alert(&format!("Couldn't connect to {name}"), &why, &["OK"], true);
}
