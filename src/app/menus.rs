//! The 🐾 tray menu and the right-click menu on each pet, described as plain data
//! so the tray is only rebuilt when something in it actually changed.

use std::collections::HashMap;

use tray_icon::menu::{CheckMenuItem, IsMenuItem, Menu, MenuId, MenuItem, PredefinedMenuItem, Submenu};

use super::App;
use crate::data::plugins::Plugin;
use crate::data::settings::{self, Todo, WalkArea};
use crate::data::skin::{Skin, ACTIONS};
use crate::domain::Activity::{self, *};
use crate::domain::{shorten, Coat, Notice, Pet, Task};
use crate::engine::alarms::{clock_label, Alarm};
use crate::engine::breaks::BREAK_EVERY;
use crate::engine::focus::FOCUS_FOR;
use crate::engine::rhythm::BEDTIMES;
use crate::engine::tricks::Trick;
use crate::engine::workday::WRAP_UP_AT;
use crate::platform;

/// Longest news or task shown in the menu (characters).
const MAX_NEWS: usize = 70;

/// What a menu item does when chosen.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Do { pets: Vec<u64>, activity: Activity },
    ComeHome(u64),
    Trick { pet: u64, trick: Trick },
    FeedPet(u64),
    FeedAll,
    Treat,
    ThrowBall,
    ReleaseButterfly,
    ToggleLaser,
    HidePets(Option<u32>),
    ShowPets,
    WhatsNext,
    QuickAdd,
    AskPet,
    ToggleAsking,
    /// Puts the last reminder off for this many minutes, or until tomorrow morning.
    Snooze(Option<u32>),
    RemindMe,
    JotDown,
    DoneTodo(u64),
    Focus(u32),
    EndFocus,
    ToggleCallFocus,
    ToggleMusic,
    ToggleSeasonal,
    TogglePerch,
    CancelAlarm(u64),
    Rename(u64),
    Flip(String),
    Coat { pet: u64, coat: Coat },
    /// The clip a pet plays while telling the user about a reminder (None: the usual sit).
    RemindPose { skin: String, clip: Option<String> },
    Import { skin: Option<String>, action: String },
    Remove(u64),
    Share(String),
    ImportShared,
    Adopt(String),
    OpenClips,
    Scale(f64),
    Walk(WalkArea),
    AllowAccessibility,
    ToggleVisit,
    ToggleAvoidCursor,
    ToggleAuto,
    ToggleCalendar,
    ToggleAgenda,
    ToggleFocusOffers,
    ToggleBackToBack,
    ToggleLateNudges,
    ToggleWeekly,
    SetCalendarLink,
    ToggleClaude,
    ConnectGitHub,
    ConnectForgejo,
    DisconnectForge(String),
    ConnectTodoist,
    DisconnectTodoist,
    ToggleReminders,
    SetTown,
    TogglePlugin(String),
    OpenPlugins,
    WrapUp(Option<u32>),
    BreakEvery(u32),
    Bedtime(Option<u32>),
    ToggleLogin,
    ToggleUpdates,
    /// Gets the newer version that was found.
    Update,
    /// Opens a web page: some news, a task.
    OpenPage(String),
    About,
    Quit,
}

#[derive(Debug, PartialEq)]
pub enum Node {
    Item { title: String, cmd: Option<Command>, checked: Option<bool> },
    Sub { title: String, children: Vec<Node> },
    Sep,
}

fn item(title: impl Into<String>, cmd: Command) -> Node { Node::Item { title: title.into(), cmd: Some(cmd), checked: None } }
fn check(title: impl Into<String>, on: bool, cmd: Command) -> Node { Node::Item { title: title.into(), cmd: Some(cmd), checked: Some(on) } }
fn note(title: impl Into<String>) -> Node { Node::Item { title: title.into(), cmd: None, checked: None } }
fn sub(title: impl Into<String>, children: Vec<Node>) -> Node { Node::Sub { title: title.into(), children } }

/// Everything set once and left: how pets look and behave, then reminders and focus, then launching.
fn settings_items(login_enabled: Option<bool>, connections: Vec<Node>) -> Vec<Node> {
    let mut m = Vec::new();
    let scale = settings::scale();
    m.push(sub(
        "Size",
        [("Small", 0.8), ("Medium", 1.1), ("Large", 1.5), ("Huge", 2.0)]
            .into_iter()
            .map(|(name, v)| check(name, (scale - v).abs() < 0.01, Command::Scale(v)))
            .collect(),
    ));
    let walk = settings::walk_area();
    let shelf = if cfg!(target_os = "macos") { "On the Dock" } else { "On the Taskbar" };
    m.push(sub(
        "Walk Area",
        vec![
            check(shelf, walk == WalkArea::Dock, Command::Walk(WalkArea::Dock)),
            check("Whole Screen Width", walk == WalkArea::Screen, Command::Walk(WalkArea::Screen)),
        ],
    ));
    m.push(Node::Sep);
    m.push(check("Free Will (auto activities)", settings::auto(), Command::ToggleAuto));
    m.push(check("Visit Cursor After 1 Min Idle", settings::visit_idle_cursor(), Command::ToggleVisit));
    m.push(check("🙈 Avoid My Cursor", settings::avoid_cursor(), Command::ToggleAvoidCursor));
    m.push(check("🪟 Perch on Windows", settings::perch_on_windows(), Command::TogglePerch));
    let bed = settings::bedtime();
    let mut beds = vec![check("Off (no daily rhythm)", bed.is_none(), Command::Bedtime(None))];
    beds.extend(BEDTIMES.into_iter().map(|h| check(clock(h), bed == Some(h), Command::Bedtime(Some(h)))));
    m.push(sub("🌙 Bedtime", beds));
    m.push(check("🎵 Dance to Music", settings::dance_to_music(), Command::ToggleMusic));
    m.push(check("✨ Seasonal Touches", settings::seasonal(), Command::ToggleSeasonal));
    m.push(Node::Sep);
    m.push(sub("📅 Calendar", calendar_items(platform::has_calendar(), settings::calendar_url().is_some())));
    m.push(sub("🔌 Connections", connections));
    let every = settings::break_every();
    let mut breaks = vec![check("Off", every == 0, Command::BreakEvery(0))];
    breaks.extend(BREAK_EVERY.into_iter().map(|n| check(format!("Every {n} Minutes"), every == n, Command::BreakEvery(n))));
    m.push(sub("🧘 Break Reminders", breaks));
    m.push(check("☀️ Morning Briefing", settings::morning_agenda(), Command::ToggleAgenda));
    let wrap = settings::wrap_up();
    let mut wraps = vec![check("Off", wrap.is_none(), Command::WrapUp(None))];
    wraps.extend(WRAP_UP_AT.into_iter().map(|h| check(clock(h), wrap == Some(h), Command::WrapUp(Some(h)))));
    m.push(sub("🌇 Wrap-Up Reminder", wraps));
    m.push(check("📊 Weekly Summary on Fridays", settings::weekly_summary(), Command::ToggleWeekly));
    m.push(check("📞 Focus During Calls", settings::focus_in_calls(), Command::ToggleCallFocus));
    m.push(Node::Sep);
    if let Some(on) = login_enabled { m.push(check("Launch at Login", on, Command::ToggleLogin)) }
    m.push(check("Check for Updates", settings::check_updates(), Command::ToggleUpdates));
    m
}

/// What pets do with the calendar, and where it comes from: the system's (`system`) and/or an iCal link (`linked`).
fn calendar_items(system: bool, linked: bool) -> Vec<Node> {
    let mut m = vec![
        check("Heads-Ups (10, 5, 1 min before)", settings::calendar_heads_ups(), Command::ToggleCalendar),
        check("🎯 Offer Focus in Free Time", settings::focus_offers(), Command::ToggleFocusOffers),
        check("💧 Back-to-Back Warnings", settings::back_to_back(), Command::ToggleBackToBack),
        check("⏰ Late & Over-Time Nudges", settings::late_nudges(), Command::ToggleLateNudges),
        Node::Sep,
        item(if linked { "🔗 Change Calendar Link…" } else { "🔗 Add Calendar Link…" }, Command::SetCalendarLink),
    ];
    if !system && !linked { m.push(note("Add your calendar's private iCal link to turn these on")) }
    m
}

/// Where news comes from. `claude` is whether Claude Code tells when it needs the user, and whether it answers
/// questions about the day (None: not installed), `forges` the names of the servers connected, and `reminders`
/// whether the Reminders app is read (None: there isn't one).
fn connection_items(claude: Option<(bool, bool)>, forges: &[String], reminders: Option<bool>, todoist: bool, town: Option<&str>, plugins: Vec<Node>) -> Vec<Node> {
    let mut m = Vec::new();
    if let Some((tells, answers)) = claude {
        m.push(check("🤖 Claude Code", tells, Command::ToggleClaude));
        m.push(check("💬 Let Claude Answer Questions", answers, Command::ToggleAsking));
    }
    if !forges.iter().any(|f| f == "GitHub") { m.push(item("🐙 Connect GitHub…", Command::ConnectGitHub)) }
    m.push(item("🦊 Connect Forgejo…", Command::ConnectForgejo));
    m.extend(forges.iter().map(|f| item(format!("✖ Disconnect {f}"), Command::DisconnectForge(f.clone()))));
    m.push(Node::Sep);
    if let Some(on) = reminders { m.push(check("✅ Apple Reminders", on, Command::ToggleReminders)) }
    m.push(if todoist { item("✖ Disconnect Todoist", Command::DisconnectTodoist) } else { item("✅ Connect Todoist…", Command::ConnectTodoist) });
    m.push(Node::Sep);
    m.push(item(town.map_or("☔ Weather…".into(), |t| format!("☔ Weather: {t}…")), Command::SetTown));
    if town.is_some() { m.push(item("Weather data by Open-Meteo.com", Command::OpenPage("https://open-meteo.com/".into()))) }
    m.push(Node::Sep);
    m.push(sub("🧩 Plugins", plugins));
    m
}

/// The plugins in the plugins folder; `on` tells whether one is turned on. One that can't be used says why.
fn plugin_items(plugins: &[(String, Result<Plugin, String>)], on: impl Fn(&str) -> bool) -> Vec<Node> {
    let mut m: Vec<Node> = plugins
        .iter()
        .map(|(id, p)| match p {
            Ok(p) => check(p.name.clone(), on(id), Command::TogglePlugin(id.clone())),
            Err(why) => note(shorten(&format!("⚠️ {id}: {why}"), MAX_NEWS)),
        })
        .collect();
    if m.is_empty() { m.push(note("None yet: put one in the plugins folder")) }
    m.push(Node::Sep);
    m.push(item("Open Plugins Folder", Command::OpenPlugins));
    m
}

/// The latest news, newest first; choosing one opens its page.
fn news_items<'a>(news: impl IntoIterator<Item = &'a Notice>) -> Vec<Node> {
    news.into_iter()
        .map(|n| match &n.link {
            Some(url) => item(shorten(&n.text, MAX_NEWS), Command::OpenPage(url.clone())),
            None => note(shorten(&n.text, MAX_NEWS)),
        })
        .collect()
}

/// Today's tasks from to-do apps; choosing one opens it there, where it can be ticked off.
fn task_items<'a>(tasks: impl IntoIterator<Item = &'a Task>, now: f64, hour: f64) -> Vec<Node> {
    tasks
        .into_iter()
        .map(|t| {
            let title = shorten(&t.title, MAX_NEWS);
            let title = t.due.map_or(title.clone(), |d| format!("{title} — {}", clock_label(d, now, hour)));
            match &t.link {
                Some(url) => item(title, Command::OpenPage(url.clone())),
                None => note(title),
            }
        })
        .collect()
}

/// `title` with its global shortcut, if that could be set up.
fn with_key(title: &str, shortcut: Option<String>) -> String { shortcut.map_or(title.to_string(), |k| format!("{title}  ({k})")) }

/// Putting off the reminder a pet just told.
pub fn snooze_items() -> Vec<Node> {
    vec![
        item("💤 10 More Minutes", Command::Snooze(Some(10))),
        item("💤 1 More Hour", Command::Snooze(Some(60))),
        item("💤 Tomorrow Morning", Command::Snooze(None)),
    ]
}

/// Putting the pets away for a while, or bringing them back; `shortcut` is the global key, if it could be set up.
fn hide_items(hidden: bool, shortcut: Option<String>) -> Node {
    if hidden { return item(with_key("🐾 Bring Pets Back", shortcut), Command::ShowPets) }
    sub(
        with_key("🙈 Hide Pets", shortcut),
        vec![
            item("For 15 Minutes", Command::HidePets(Some(15))),
            item("For 1 Hour", Command::HidePets(Some(60))),
            item("Until I Bring Them Back", Command::HidePets(None)),
        ],
    )
}

/// Set reminders, soonest first; choosing one cancels it.
fn alarm_items(mut alarms: Vec<Alarm>, now: f64, hour: f64) -> Vec<Node> {
    alarms.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut m = vec![note("Choose one to cancel it")];
    m.extend(alarms.iter().map(|a| item(format!("✖ {} — {}", clock_label(a.at, now, hour), a.text.trim()), Command::CancelAlarm(a.id))));
    m
}

/// The to-do list; choosing one ticks it off.
fn todo_items(todos: &[Todo]) -> Vec<Node> {
    let mut m = vec![note("Choose one to tick it off")];
    m.extend(todos.iter().map(|t| check(t.text.clone(), false, Command::DoneTodo(t.id))));
    m
}

/// An hour on the clock, as a menu shows it.
fn clock(h: u32) -> String {
    match h {
        0 => "Midnight".into(),
        12 => "Noon".into(),
        h if h > 12 => format!("{} PM", h - 12),
        h => format!("{h} AM"),
    }
}

/// Activities, with ones the pet has no clip for greyed out and saying which clip to import.
/// Special powers only some pets have (transforming, breathing fire) are left out for the others instead.
/// A single pet's menu ends with its own skills (from its pet.json).
fn activity_items(pets: &[&Pet]) -> Vec<Node> {
    let mut m: Vec<Node> = Activity::MENU
        .iter()
        .filter_map(|&a| {
            let able: Vec<u64> = pets.iter().filter(|p| p.supports(a)).map(|p| p.id).collect();
            if able.is_empty() {
                if a.is_special() { return None }
                let missing = pets.first().and_then(|p| p.skin.as_ref()).map_or("walk", |s| s.missing_clip(a));
                return Some(note(format!("{}  — needs a “{missing}” clip", a.title())));
            }
            Some(item(a.title(), Command::Do { pets: able, activity: a }))
        })
        .collect();
    if let [p] = pets {
        let own = p.skin.as_ref().map_or(&[][..], |k| &k.pet.skills[..]);
        if !own.is_empty() { m.push(Node::Sep) }
        for (i, k) in own.iter().enumerate() {
            let a = Activity::Skill(i as u8);
            let name = k.name.trim();
            m.push(if p.supports(a) { item(name, Command::Do { pets: vec![p.id], activity: a }) } else { note(format!("{name}  — needs a “{}” clip", k.clip)) });
        }
    }
    m
}

fn bar(v: f64) -> String {
    let n = ((v / 10.0).round() as usize).min(10);
    "■".repeat(n) + &"□".repeat(10 - n)
}

fn stats_items(p: &Pet) -> Vec<Node> {
    let mood = if p.happiness > 75.0 { "😊 Happy" } else if p.happiness > 40.0 { "🙂 Okay" } else { "😢 Sad" };
    let moves = p.skin.as_ref().map_or("none".to_string(), |s| s.clips.keys().cloned().collect::<Vec<_>>().join(", "));
    vec![
        note(format!("{} · {mood}", p.name)),
        note(format!("Food   {}", bar(100.0 - p.hunger))),
        note(format!("Energy {}", bar(p.energy))),
        note(format!("Joy    {}", bar(p.happiness))),
        note(format!("Moves: {moves}")),
    ]
}

/// Every kind of clip, then the clips for the pet's own skills (from its pet.json).
fn import_items(skin: Option<&Skin>) -> Vec<Node> {
    let import = |action: &str| Command::Import { skin: skin.map(|k| k.name.clone()), action: action.to_string() };
    let mut m: Vec<Node> = ACTIONS.iter().map(|(name, title, _)| item(format!("{title}…"), import(name))).collect();
    let own = skin.map_or(&[][..], |k| &k.pet.skills[..]);
    let mut seen: Vec<&str> = ACTIONS.iter().map(|a| a.0).collect();
    for k in own {
        if seen.contains(&k.clip.as_str()) { continue }
        seen.push(&k.clip);
        if m.len() == ACTIONS.len() { m.push(Node::Sep) }
        m.push(item(format!("{}…", k.name.trim()), import(&k.clip)));
    }
    m
}

/// What the pet does while telling the user about a reminder: any clip it stands still for.
fn remind_items(skin: &Skin) -> Vec<Node> {
    let chosen = skin.pet.remind.as_deref().filter(|c| skin.clips.contains_key(*c));
    let pose = |clip: Option<&str>| Command::RemindPose { skin: skin.name.clone(), clip: clip.map(String::from) };
    let mut m = vec![check("Sit (usual)", chosen.is_none(), pose(None))];
    for name in skin.clips.keys().filter(|n| !matches!(n.as_str(), "walk" | "run" | "jump" | "sit")) {
        m.push(check(skin.clip_title(name), chosen == Some(name.as_str()), pose(Some(name))));
    }
    m
}

/// Tricks, with ones the pet has no clip for greyed out and saying which clip to import.
fn trick_items(p: &Pet) -> Vec<Node> {
    Trick::ALL
        .iter()
        .map(|&t| {
            if p.supports(t.activity()) { return item(t.title(), Command::Trick { pet: p.id, trick: t }) }
            let missing = p.skin.as_ref().map_or("walk", |s| s.missing_clip(t.activity()));
            note(format!("{}  — needs a “{missing}” clip", t.title()))
        })
        .collect()
}

pub fn pet_menu(p: &Pet) -> Vec<Node> {
    let mut m = stats_items(p);
    m.push(Node::Sep);
    m.push(sub("Do Activity", activity_items(&[p])));
    m.push(sub("🎾 Tricks", trick_items(p)));
    if p.activity == VisitCursor || p.floor > 0.0 { m.push(item("🏠 Come Home", Command::ComeHome(p.id))) }
    m.push(item("🍗 Feed", Command::FeedPet(p.id)));
    m.push(item("✏️ Rename…", Command::Rename(p.id)));
    if let Some(skin) = &p.skin {
        if let Some(kind) = &skin.pet.kind { m.push(note(format!("🐾 {kind}"))) }
        if let Some(credit) = &skin.credit { m.push(note(credit.trim())) }
        m.push(item("↔️ Flip Direction", Command::Flip(skin.name.clone())));
        if p.recolor().is_some() {
            m.push(sub("🎨 Color", Coat::ALL.iter().map(|&c| check(c.title(), p.coat == c, Command::Coat { pet: p.id, coat: c })).collect()));
        }
        m.push(sub("📅 Reminder Pose", remind_items(skin)));
        m.push(sub(format!("➕ Add a Clip for {}", skin.name), import_items(Some(skin))));
        m.push(item(format!("📤 Share {}…", skin.name), Command::Share(skin.name.clone())));
    }
    m.push(item("👋 Say Goodbye (Remove)", Command::Remove(p.id)));
    m
}

impl App {
    pub fn tray_menu(&self) -> Vec<Node> {
        let mut m = Vec::new();
        let pets: Vec<&Pet> = self.world.pets.iter().collect();
        if pets.is_empty() {
            m.push(note("No pets yet — import a clip of a real cat to start"));
        } else {
            m.push(sub("All Pets: Do Activity", activity_items(&pets)));
            m.push(item("🍗 Feed Everyone", Command::FeedAll));
            m.push(item("🐟 Give Treats", Command::Treat));
            m.push(item("⚽ Throw a Ball", Command::ThrowBall));
            m.push(item("🦋 Release a Butterfly", Command::ReleaseButterfly));
            if !self.world.tucked { m.push(check("🔴 Laser Pointer", self.world.laser, Command::ToggleLaser)) }
            m.push(hide_items(self.world.tucked, self.hotkey_label(super::HIDE_KEY)));
            m.push(Node::Sep);
            if let Some(a) = self.snoozable() {
                let what = if a.text.trim().is_empty() { "Your Reminder".into() } else { format!("“{}”", shorten(&a.text, 30)) };
                m.push(sub(format!("💤 Snooze {what}"), snooze_items()));
            }
            m.push(item(with_key("👉 What's Next?", self.hotkey_label(super::NEXT_KEY)), Command::WhatsNext));
            if self.sources.claude.is_some() { m.push(item(with_key("💬 Ask Your Pet…", self.hotkey_label(super::ASK_KEY)), Command::AskPet)) }
            m.push(item(with_key("➕ Quick Add…", self.hotkey_label(super::ADD_KEY)), Command::QuickAdd));
            m.push(item("⏰ Remind Me…", Command::RemindMe));
            m.push(item("📝 Jot It Down…", Command::JotDown));
            let todos = settings::todos();
            let mut list = if todos.is_empty() { vec![] } else { todo_items(&todos) };
            let tasks = task_items(self.sources.tasks(), super::now_secs(), platform::local_hour());
            if !tasks.is_empty() {
                if !list.is_empty() { list.push(Node::Sep) }
                list.push(note("Today, from your to-do apps"));
                list.extend(tasks);
            }
            if !list.is_empty() { m.push(sub(format!("📝 To-Dos ({})", self.open_todos()), list)) }
            let news = news_items(&self.sources.news.recent);
            if !news.is_empty() { m.push(sub("📬 Updates", news)) }
            match self.focus_until {
                Some(until) => {
                    let left = ((until - super::now_secs()) / 60.0).ceil().max(1.0);
                    m.push(item(format!("🎯 End Focus ({left} min left)"), Command::EndFocus));
                }
                None if self.call_focus => m.push(item("🎯 End Focus (in a call)", Command::EndFocus)),
                None => m.push(sub("🎯 Focus", FOCUS_FOR.into_iter().map(|n| item(format!("{n} Minutes"), Command::Focus(n))).collect())),
            }
            let alarms = settings::alarms();
            if !alarms.is_empty() {
                m.push(sub(format!("⏰ Upcoming Reminders ({})", alarms.len()), alarm_items(alarms, super::now_secs(), platform::local_hour())));
            }
            m.push(Node::Sep);
            for p in &pets {
                m.push(sub(format!("🐈 {}", p.name), pet_menu(p)));
            }
        }

        let mut adopt: Vec<Node> = self
            .skins
            .iter()
            .map(|(name, s)| item(format!("{name}  ({})", s.clips.keys().cloned().collect::<Vec<_>>().join(", ")), Command::Adopt(name.clone())))
            .collect();
        if !adopt.is_empty() { adopt.push(Node::Sep) }
        adopt.push(sub("Import Clip (video, GIF or WebP)", import_items(None)));
        adopt.push(item("Import a Shared Pet (.pawpal)…", Command::ImportShared));
        adopt.push(item("Open Clips Folder", Command::OpenClips));
        adopt.push(note("Tip: same cat, side view, plain background, 2–6 s"));
        m.push(sub("➕ Adopt / Import a Pet", adopt));
        m.push(Node::Sep);

        if platform::has_accessibility_setting() && !platform::accessibility_trusted() {
            m.push(item("Fit Dock & Avoid My Typing (allow Accessibility)…", Command::AllowAccessibility));
        }
        let forges: Vec<String> = settings::forges().iter().map(|f| f.name()).collect();
        let reminders = platform::has_reminders().then(settings::reminders);
        let town = settings::town().map(|t| t.name);
        let plugins = plugin_items(&self.sources.plugins, |id| settings::plugin(id).is_some());
        let claude = self.sources.claude.map(|tells| (tells, settings::ask_claude()));
        let connections = connection_items(claude, &forges, reminders, settings::todoist().is_some(), town.as_deref(), plugins);
        m.push(sub("⚙️ Settings", settings_items(self.login_enabled, connections)));
        m.push(Node::Sep);
        if let Some(r) = &self.updates.found {
            m.push(if self.updates.is_fetching() { note(format!("⬇️ Getting PawPal {}…", r.version)) } else { item(format!("⬆️ Update to PawPal {}", r.version), Command::Update) });
        }
        m.push(item("About PawPal…", Command::About));
        m.push(item("Quit PawPal", Command::Quit));
        m
    }
}

/// Something menu items can be added to.
trait Container {
    fn add(&self, item: &dyn IsMenuItem);
}
impl Container for Menu {
    fn add(&self, item: &dyn IsMenuItem) { let _ = self.append(item); }
}
impl Container for Submenu {
    fn add(&self, item: &dyn IsMenuItem) { let _ = self.append(item); }
}

/// Builds real menu items, recording which command each id stands for. `prefix` keeps ids unique across menus.
pub fn materialize(nodes: &[Node], prefix: &str) -> (Menu, HashMap<MenuId, Command>) {
    let menu = Menu::new();
    let mut cmds = HashMap::new();
    let mut n = 0;
    fill(&menu, nodes, prefix, &mut n, &mut cmds);
    (menu, cmds)
}

fn fill(parent: &dyn Container, nodes: &[Node], prefix: &str, n: &mut u32, cmds: &mut HashMap<MenuId, Command>) {
    for node in nodes {
        match node {
            Node::Sep => parent.add(&PredefinedMenuItem::separator()),
            Node::Sub { title, children } => {
                let s = Submenu::new(title, true);
                fill(&s, children, prefix, n, cmds);
                parent.add(&s);
            }
            Node::Item { title, cmd, checked } => {
                *n += 1;
                let id = MenuId::new(format!("{prefix}{n}"));
                if let Some(c) = cmd { cmds.insert(id.clone(), c.clone()); }
                match checked {
                    Some(on) => parent.add(&CheckMenuItem::with_id(id, title, cmd.is_some(), *on, None)),
                    None => parent.add(&MenuItem::with_id(id, title, cmd.is_some(), None)),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "menus_tests.rs"]
mod tests;
