//! The pet as a personal assistant: the morning briefing, what's next when asked, one line to remember
//! something by, putting a reminder off, and questions about the day answered by Claude.

use chrono::{Local, TimeZone};

use super::workday::READ_AHEAD;
use super::{now_secs, App};
use crate::data::settings::{self, Todo};
use crate::data::{claude, ical};
use crate::domain::Activity::{Petted, Remind};
use crate::domain::{shorten, CalendarEvent};
use crate::engine::alarms::{alarm_text, clock_label, take_due, Alarm};
use crate::engine::assistant::Day;
use crate::engine::quick_add;
use crate::platform;

/// The longest the morning briefing waits (seconds) for the forecast, the calendar and tasks to come in.
const BRIEFING_WAIT: f64 = 40.0;
/// What came in this long before the briefing (seconds) is recent enough for it.
const BRIEFING_RECENT: f64 = 3600.0;
/// How long a reminder can be put off after it was told (seconds).
const SNOOZE_WITHIN: f64 = 3600.0;
/// Longest to-do kept (characters).
const MAX_TODO: usize = 80;
/// How long what's next (seconds) stays up when asked for, and when petting the pet.
const NEXT_LASTS: f64 = 12.0;
const PETTED_LASTS: f64 = 6.0;

const ASK_HELP: &str = "Your pet can answer questions such as “Am I free at 3?” or “What's on tomorrow?”, and set reminders you ask for, using the Claude Code on this computer.\n\nEach time you ask, your question goes to Claude with the names, times and places of your events in the next week, today's tasks, your to-dos and reminders, and the forecast. Nothing is sent when you don't ask, and meeting links never are.\n\nIt uses your Claude Code sign-in, so each question counts a little towards your usage there. Claude can't open files or run anything for this.";

#[derive(Default)]
pub struct Assistant {
    /// When the morning briefing could first have been given, while it waits for news to come in.
    briefing_since: Option<f64>,
    /// The reminder told last, which can still be put off, and when that was.
    told: Option<(Alarm, f64)>,
    /// A question is on its way.
    asking: bool,
    /// Claude's answer, until a pet can tell it.
    answer: Option<String>,
}

impl App {
    /// What's known about the day, with these events (None where there's no calendar).
    fn day<'a>(&'a self, events: Option<&'a [CalendarEvent]>) -> Day<'a> {
        Day {
            now: now_secs(),
            hour: platform::local_hour(),
            events,
            tasks: self.sources.tasks().collect(),
            todos: settings::todos().into_iter().map(|t| t.text).collect(),
            alarms: settings::alarms(),
            forecast: self.sources.forecast(),
        }
    }

    /// Whether this morning's briefing is still to come.
    pub(super) fn briefing_due(&self) -> bool {
        settings::morning_agenda() && !self.world.pets.is_empty() && (5.0..12.0).contains(&platform::local_hour()) && self.workday.agenda_day != Some(platform::local_date())
    }

    /// The user went away before the briefing: it waits for fresh news again when they're back.
    pub(super) fn put_off_briefing(&mut self) { self.assistant.briefing_since = None }

    /// Gives the morning briefing once everything has come in, or enough time has passed. Whether a pet is, or
    /// soon will be, busy with it.
    pub(super) fn brief(&mut self, events: &[CalendarEvent]) -> bool {
        if !self.briefing_due() { return false }
        let now = now_secs();
        let since = *self.assistant.briefing_since.get_or_insert(now);
        let waiting = self.workday.is_fetching() || self.sources.is_waiting(since - BRIEFING_RECENT);
        if waiting && now - since < BRIEFING_WAIT { return true }
        self.assistant.briefing_since = None;
        self.workday.agenda_day = Some(platform::local_date());
        let weather = self.sources.weather_of_the_day();
        let Some(text) = self.day(self.has_calendar().then_some(events)).briefing(weather) else { return false };
        self.world.remind(&text);
        true
    }

    fn whats_next(&self) -> Option<String> {
        let events = self.has_calendar().then(|| self.calendar_events(READ_AHEAD));
        self.day(events.as_deref()).next()
    }

    /// "👉 What's Next?", from the menu or its shortcut.
    pub(super) fn tell_whats_next(&mut self) {
        let text = self.whats_next().unwrap_or("Nothing coming up. Enjoy the free time 🐾".into());
        self.reply(&text, NEXT_LASTS);
    }

    /// A pet that's petted says what's next too, if there's anything.
    pub(super) fn check_petted(&mut self) {
        let Some(id) = self.world.petted.take() else { return };
        if self.world.sharing { return }
        let Some(text) = self.whats_next() else { return };
        self.world.with_id(id, |_, p| if p.activity == Petted { p.say(&text, PETTED_LASTS) });
    }

    /// Answers something the user just asked for: on the spot, or by coming out when the pets are hiding.
    /// Nothing while the screen is shared, since others would read it.
    fn reply(&mut self, text: &str, seconds: f64) {
        if self.world.sharing { return }
        if self.world.fullscreen { self.world.remind(text) } else { self.world.tell_for(text, seconds) }
    }

    /// "➕ Quick Add…": one line, which becomes a reminder if there's a time in it and a to-do if not.
    pub(super) fn quick_add(&mut self) {
        if self.world.pets.is_empty() { return }
        let message = "What should I remember?\n\nFor example: call Budi tomorrow 9am. Without a time, it goes on your to-do list.";
        let Some(line) = platform::prompt_text("PawPal", message, "") else { return };
        let q = quick_add::read(&line, &Local::now());
        match q.at {
            Some(at) => self.add_alarm(q.text, at),
            None => self.add_todo(&q.text),
        }
    }

    /// Sets a reminder, and says when it will come.
    pub(super) fn add_alarm(&mut self, text: String, at: f64) {
        let now = now_secs();
        let mut alarms = settings::alarms();
        alarms.push(Alarm { id: (now * 1000.0) as u64, text, at });
        settings::set_alarms(alarms);
        self.reply(&format!("Okay! I'll remind you at {} ⏰", clock_label(at, now, platform::local_hour())), 4.0);
        self.build_tray();
    }

    pub(super) fn add_todo(&mut self, text: &str) {
        let text: String = text.trim().chars().take(MAX_TODO).collect();
        if text.is_empty() { return }
        let mut todos = settings::todos();
        todos.push(Todo { id: (now_secs() * 1000.0) as u64, text });
        settings::set_todos(todos);
        self.reply("Got it! I'll keep it on your list 📝", 3.0);
        self.build_tray();
    }

    /// Every few seconds: sends a pet out with a reminder the user set, once it's due (one at a time).
    pub(super) fn check_alarms(&mut self) {
        if self.world.pets.is_empty() || self.world.pets.iter().any(|p| p.activity == Remind) { return }
        let now = now_secs();
        let mut alarms = settings::alarms();
        if let Some(a) = take_due(&mut alarms, now) {
            settings::set_alarms(alarms);
            self.world.remind(&due_text(&a));
            self.assistant.told = Some((a, now));
            self.build_tray();
        }
    }

    /// The reminder that can be put off, if one was told not long ago.
    pub(super) fn snoozable(&self) -> Option<&Alarm> { self.assistant.told.as_ref().filter(|(_, at)| now_secs() - at < SNOOZE_WITHIN).map(|(a, _)| a) }

    /// The reminder pet `id` is out with right now, if it is.
    pub(super) fn telling(&self, id: u64) -> Option<&Alarm> {
        let a = self.snoozable()?;
        let p = &self.world.pets[self.world.index_of(id)?];
        p.is_telling(&due_text(a)).then_some(a)
    }

    /// Puts the last reminder off for `minutes`, or until tomorrow morning.
    pub(super) fn snooze(&mut self, minutes: Option<u32>) {
        let Some((a, _)) = self.assistant.told.take() else { return };
        self.world.stop_telling(&due_text(&a));
        let Some(at) = minutes.map(|m| now_secs() + m as f64 * 60.0).or_else(|| quick_add::tomorrow_morning(&Local::now())) else { return };
        self.add_alarm(a.text, at);
    }

    /// "💬 Ask Your Pet…": a question about the day, or something to be reminded of.
    pub(super) fn ask_pet(&mut self) {
        if !settings::ask_claude() && !self.allow_asking() { return }
        if self.assistant.asking { return self.reply("Hold on, I'm still thinking about the last one 🤔", 4.0) }
        let message = "Ask about your day, or for a reminder.\n\nFor example: am I free at 3? Or: remind me 10 minutes before my next meeting.";
        let Some(question) = platform::prompt_text("PawPal", message, "") else { return };
        if question.trim().is_empty() { return }
        let events = self.has_calendar().then(|| self.calendar_events(ical::LOOK_AHEAD));
        let town = settings::town().map(|t| t.name);
        let local = |t: f64| Local.timestamp_opt(t as i64, 0).single().map_or(String::new(), |t| t.format("%a %Y-%m-%d %H:%M").to_string());
        let told = self.snoozable().map(|a| a.text.trim());
        let about = claude::about(&self.day(events.as_deref()), now_secs() + ical::LOOK_AHEAD, told, town.as_deref(), local);
        self.assistant.asking = true;
        self.reply("Hmm, let me think… 🤔", 10.0);
        self.sources.ask_claude(question, about);
    }

    pub(super) fn heard_claude(&mut self, answer: Result<claude::Answer, String>) {
        self.assistant.asking = false;
        self.assistant.answer = Some(match answer {
            Ok(a) => {
                let said = (!a.text.is_empty()).then(|| format!("💬 {}", a.text));
                said.into_iter().chain(self.set_wanted(a.reminders)).collect::<Vec<_>>().join("\n")
            }
            Err(e) => format!("🙀 {e}"),
        });
    }

    /// Sets the reminders asked for through Claude, and gives a line on each. Those lines are PawPal's own, so
    /// they're right whatever the answer says.
    fn set_wanted(&mut self, wanted: Vec<claude::Wanted>) -> Vec<String> {
        if wanted.is_empty() { return vec![] }
        let (now, hour) = (now_secs(), platform::local_hour());
        let mut alarms = settings::alarms();
        let mut lines = Vec::new();
        for (i, w) in wanted.into_iter().enumerate() {
            let Some(at) = quick_add::exact(&w.when, &Local::now()) else {
                lines.push(format!("🙀 I can't set a reminder for {}", shorten(&w.when, 20)));
                continue;
            };
            lines.push(format!("⏰ {}: {}", clock_label(at, now, hour), w.text));
            // The one told last is put off by this, so it's not there to snooze anymore.
            if let Some((a, _)) = self.assistant.told.take_if(|(a, _)| a.text.trim().eq_ignore_ascii_case(&w.text)) { self.world.stop_telling(&due_text(&a)) }
            alarms.push(Alarm { id: (now * 1000.0) as u64 + i as u64, text: w.text, at });
        }
        settings::set_alarms(alarms);
        self.build_tray();
        lines
    }

    /// Claude's answer, once a pet can tell it.
    pub(super) fn take_answer(&mut self) -> Option<String> { self.assistant.answer.take() }

    /// Asks whether questions may go to Claude, and remembers it if so.
    fn allow_asking(&mut self) -> bool {
        // Cancel comes last: closing the dialog counts as the last button on Linux and Windows.
        let yes = platform::alert("Ask your pet about your day?", ASK_HELP, &["Continue", "Cancel"], false) == Some(0);
        if yes { settings::set_ask_claude(true) }
        yes
    }

    pub(super) fn toggle_asking(&mut self) {
        if !settings::ask_claude() { self.allow_asking(); return }
        settings::set_ask_claude(false);
        self.world.tell("Okay, I won't ask Claude anymore");
    }
}

/// What a pet says when a reminder is due, and how to put it off. Linux has no menu on the pets themselves.
fn due_text(a: &Alarm) -> String {
    let how = if cfg!(target_os = "linux") { "Snooze it from the 🐾 menu" } else { "Right-click me to snooze" };
    format!("{}\n{how} 💤", alarm_text(&a.text))
}
