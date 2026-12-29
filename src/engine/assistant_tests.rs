//! Unit tests for engine/assistant.rs.

use super::*;
use crate::engine::weather::Sky;

const HOUR: f64 = 3600.0;

fn ev(title: &str, start: f64, end: f64) -> CalendarEvent {
    CalendarEvent { id: title.into(), title: title.into(), start: start * HOUR, end: end * HOUR, link: None, place: None }
}
fn task(title: &str, due: Option<f64>) -> Task { Task { id: title.into(), title: title.into(), due: due.map(|d| d * HOUR), link: None } }
fn alarm(text: &str, at: f64) -> Alarm { Alarm { id: 1, text: text.into(), at: at * HOUR } }

/// 8:00 AM (now = 0), with nothing known about the day.
fn morning<'a>() -> Day<'a> { Day { now: 0.0, hour: 8.0, events: None, tasks: vec![], todos: vec![], alarms: vec![], forecast: None } }

#[test]
fn the_briefing_puts_the_whole_day_in_one_message() {
    let events = [ev("Design", 5.0, 6.0), ev("Standup", 2.0, 2.25), ev("Tomorrow", 20.0, 21.0)];
    let (a, b) = (task("Reply to Sari", None), task("Send the report", Some(7.0)));
    let day = Day { events: Some(&events), tasks: vec![&a, &b], todos: vec!["Buy milk".into(); 3], ..morning() };
    assert_eq!(
        day.briefing(Some("☔ Rain likely from 12:00 PM on. Take an umbrella!".into())).unwrap(),
        "☀️ Good morning! 2 meetings today. First up: Standup at 10:00 AM\n\
         ✅ 2 tasks due. First up: Send the report at 3:00 PM\n\
         📝 3 to-dos on your list\n\
         ☔ Rain likely from 12:00 PM on. Take an umbrella!"
    );
}

#[test]
fn the_briefing_only_tells_what_is_known() {
    let briefing = |d: Day| d.briefing(None);
    let events = [ev("Design", 5.0, 6.0), ev("Tomorrow", 20.0, 21.0)];
    assert_eq!(briefing(Day { events: Some(&events), ..morning() }).unwrap(), "☀️ Good morning! One meeting today: Design at 1:00 PM");
    assert_eq!(briefing(Day { events: Some(&events[1..]), ..morning() }).unwrap(), "☀️ Good morning! No meetings today, a great day to focus 🎯", "tomorrow's don't count");
    let late = task("Pay rent", Some(-20.0));
    assert_eq!(briefing(Day { tasks: vec![&late], ..morning() }).unwrap(), "☀️ Good morning! ✅ One task due: Pay rent", "without a calendar, nothing about meetings");
    assert_eq!(briefing(Day { todos: vec!["Buy milk".into()], ..morning() }).unwrap(), "☀️ Good morning! 📝 1 to-do on your list");
    assert_eq!(briefing(morning()), None);
}

#[test]
fn what_is_next_names_the_nearest_of_each_kind() {
    let events = [ev("Later", 9.0, 10.0), ev("Standup", 0.4, 1.0), ev("Review", -0.5, 0.25), ev("Done", -2.0, -1.0)];
    let (a, b) = (task("Reply to Sari", None), task("Send the report", Some(7.0)));
    let rain = Forecast { now: Sky::Dry, hours: vec![(HOUR, Sky::Rain, 90.0)] };
    let day = Day {
        events: Some(&events),
        tasks: vec![&a, &b],
        todos: vec!["Buy milk".into()],
        alarms: vec![alarm("Laundry", 3.0), alarm("Call Budi", 2.0)],
        forecast: Some(&rain),
        ..morning()
    };
    assert_eq!(
        day.next().unwrap(),
        "📅 Now: Review until 8:15 AM\n\
         📅 Next: Standup at 8:24 AM, in 24 min\n\
         ⏰ Call Budi at 10:00 AM\n\
         ✅ Send the report, due at 3:00 PM\n\
         ☔ Rain likely from 9:00 AM to 10:00 AM. Take an umbrella!"
    );
}

#[test]
fn what_is_next_skips_what_there_is_not() {
    assert_eq!(morning().next(), None);
    let dry = Forecast { now: Sky::Dry, hours: vec![(HOUR, Sky::Dry, 0.0)] };
    let days_away = [ev("Trip", 30.0, 40.0)];
    assert_eq!(Day { events: Some(&days_away), forecast: Some(&dry), alarms: vec![alarm("Rent", 50.0)], ..morning() }.next(), None, "dry weather and days ahead aren't next");
    let (late, today) = (task("Pay rent", Some(-1.0)), task("Reply to Sari", None));
    assert_eq!(Day { tasks: vec![&today, &late], ..morning() }.next().unwrap(), "✅ Pay rent is overdue");
    assert_eq!(Day { tasks: vec![&today], ..morning() }.next().unwrap(), "✅ Reply to Sari, due today");
    assert_eq!(Day { todos: vec!["Buy milk".into(), "Tea".into()], ..morning() }.next().unwrap(), "📝 Buy milk", "the list's first when no task is due");
    assert_eq!(Day { alarms: vec![alarm(" ", 1.0)], ..morning() }.next().unwrap(), "⏰ Your reminder at 9:00 AM");
}
