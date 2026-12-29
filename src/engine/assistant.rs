//! The pet as a personal assistant: the morning briefing, and what's next whenever the user asks. Both draw on
//! everything PawPal knows about the day, so a to-do app or plugin that's connected is part of them by itself.

use super::alarms::{clock_label, Alarm};
use super::weather::Forecast;
use super::workday::short;
use crate::domain::{shorten, CalendarEvent, Task};

/// Longest task or reminder named (characters).
const MAX_TITLE: usize = 40;
const DAY: f64 = 24.0 * 3600.0;

/// What's known about the day at `now` (seconds since the epoch), with the local clock at `hour`.
pub struct Day<'a> {
    pub now: f64,
    pub hour: f64,
    /// None where there's no calendar, which isn't the same as a day without meetings.
    pub events: Option<&'a [CalendarEvent]>,
    /// Today's tasks from to-do apps and plugins.
    pub tasks: Vec<&'a Task>,
    /// What the user jotted down.
    pub todos: Vec<String>,
    pub alarms: Vec<Alarm>,
    pub forecast: Option<&'a Forecast>,
}

impl Day<'_> {
    fn clock(&self, at: f64) -> String { clock_label(at, self.now, self.hour) }

    /// The task to do first: the one due soonest, or else any for today.
    fn first_task(&self) -> Option<&Task> {
        self.tasks.iter().copied().min_by(|a, b| a.due.unwrap_or(f64::INFINITY).total_cmp(&b.due.unwrap_or(f64::INFINITY)))
    }

    /// The morning briefing, a line for each kind of thing. `weather` is the day's weather (see `weather::Told`).
    /// None when there's nothing to brief about.
    pub fn briefing(&self, weather: Option<String>) -> Option<String> {
        let mut lines: Vec<String> = [self.meetings_today(), self.tasks_today(), self.todos_left(), weather].into_iter().flatten().collect();
        let first = lines.first_mut()?;
        *first = format!("☀️ Good morning! {first}");
        Some(lines.join("\n"))
    }

    fn meetings_today(&self) -> Option<String> {
        let midnight = self.now + DAY - self.hour * 3600.0;
        let today = || self.events.into_iter().flatten().filter(|e| e.start >= self.now && e.start < midnight);
        self.events?;
        let Some(first) = today().min_by(|a, b| a.start.total_cmp(&b.start)) else { return Some("No meetings today, a great day to focus 🎯".into()) };
        let what = format!("{} at {}", short(&first.title), self.clock(first.start));
        Some(match today().count() {
            1 => format!("One meeting today: {what}"),
            n => format!("{n} meetings today. First up: {what}"),
        })
    }

    fn tasks_today(&self) -> Option<String> {
        let first = self.first_task()?;
        let what = shorten(&first.title, MAX_TITLE);
        // One that's overdue has no time worth telling.
        let what = first.due.filter(|d| *d >= self.now).map_or(what.clone(), |d| format!("{what} at {}", self.clock(d)));
        Some(match self.tasks.len() {
            1 => format!("✅ One task due: {what}"),
            n => format!("✅ {n} tasks due. First up: {what}"),
        })
    }

    fn todos_left(&self) -> Option<String> {
        match self.todos.len() {
            0 => None,
            1 => Some("📝 1 to-do on your list".into()),
            n => Some(format!("📝 {n} to-dos on your list")),
        }
    }

    /// What's coming up: the meeting that's on and the next one, the next reminder, the most urgent task, and rain.
    /// None when there's nothing.
    pub fn next(&self) -> Option<String> {
        let lines: Vec<String> = [self.meeting_now(), self.next_meeting(), self.next_alarm(), self.next_task(), self.forecast.and_then(|f| f.rest_of_day(self.now, self.hour))]
            .into_iter()
            .flatten()
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    fn meeting_now(&self) -> Option<String> {
        let on = self.events?.iter().filter(|e| e.start <= self.now && self.now < e.end).max_by(|a, b| a.start.total_cmp(&b.start))?;
        Some(format!("📅 Now: {} until {}", short(&on.title), self.clock(on.end)))
    }

    fn next_meeting(&self) -> Option<String> {
        let e = self.events?.iter().filter(|e| e.start > self.now && e.start < self.now + DAY).min_by(|a, b| a.start.total_cmp(&b.start))?;
        let left = ((e.start - self.now) / 60.0).ceil();
        let soon = if left < 60.0 { format!(", in {left} min") } else { String::new() };
        Some(format!("📅 Next: {} at {}{soon}", short(&e.title), self.clock(e.start)))
    }

    fn next_alarm(&self) -> Option<String> {
        let a = self.alarms.iter().filter(|a| a.at < self.now + DAY).min_by(|a, b| a.at.total_cmp(&b.at))?;
        let what = if a.text.trim().is_empty() { "Your reminder".into() } else { shorten(&a.text, MAX_TITLE) };
        Some(format!("⏰ {what} at {}", self.clock(a.at)))
    }

    fn next_task(&self) -> Option<String> {
        let Some(t) = self.first_task() else { return self.todos.first().map(|t| format!("📝 {}", shorten(t, MAX_TITLE))) };
        let what = shorten(&t.title, MAX_TITLE);
        Some(match t.due {
            Some(d) if d >= self.now => format!("✅ {what}, due at {}", self.clock(d)),
            Some(_) => format!("✅ {what} is overdue"),
            None => format!("✅ {what}, due today"),
        })
    }
}

#[cfg(test)]
#[path = "assistant_tests.rs"]
mod tests;
