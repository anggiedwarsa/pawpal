//! Unit tests for data/claude.rs.

use super::*;
use crate::domain::{CalendarEvent, Task};
use crate::engine::alarms::Alarm;
use crate::engine::weather::Forecast;

#[test]
fn claude_gets_nothing_it_could_act_with() {
    let after = |flag: &str| ARGS.iter().position(|a| *a == flag).map(|i| ARGS[i + 1]);
    assert_eq!(after("--tools"), Some(""), "no tools at all");
    assert_eq!(after("--permission-prompts"), Some("none"));
    for flag in ["--safe-mode", "--strict-mcp-config", "--disable-slash-commands", "--no-chrome", "--no-session-persistence"] { assert!(ARGS.contains(&flag), "{flag}") }
    assert_eq!(ARGS.last(), Some(&"--system-prompt"), "its text comes right after");
}

#[test]
fn a_question_goes_along_with_the_day() {
    assert_eq!(prompt("Am I free\nat 3?", &json!({ "now": "Tue 14:00" })), "Data about my day:\n{\"now\":\"Tue 14:00\"}\n\nMy question: Am I free at 3?");
    assert!(prompt(&"x".repeat(9999), &json!({})).chars().count() < 600);
}

#[test]
fn the_answer_or_what_went_wrong_is_read() {
    let read = |v: Value| read_answer(v.to_string().as_bytes());
    assert_eq!(read(json!({ "is_error": false, "result": "Yes!\nYou're free until 4 🐾" })), Ok("Yes! You're free until 4 🐾".into()));
    assert_eq!(read(json!({ "is_error": false, "result": "x".repeat(999) })).unwrap().chars().count(), MAX_ANSWER);
    assert_eq!(read(json!({ "is_error": true, "result": "Not logged in · Please run /login" })), Err("Claude Code says: Not logged in · Please run /login".into()));
    for odd in [json!({}), json!({ "is_error": false, "result": " " }), json!({ "is_error": true }), json!([1])] { assert_eq!(read(odd), Err(ODD.into())) }
    assert_eq!(read_answer(b"oops"), Err(ODD.into()));
}

#[test]
fn links_and_ids_are_left_out_of_what_is_sent() {
    let events = [
        CalendarEvent { id: "secret-id".into(), title: "Standup".into(), start: 10.0, end: 20.0, link: Some("https://meet.google.com/abc".into()), place: Some("Room 4".into()) },
        CalendarEvent { id: "x".into(), title: "Over".into(), start: -20.0, end: -10.0, link: None, place: None },
    ];
    let task = Task { id: "todoist:9".into(), title: "Report".into(), due: Some(30.0), link: Some("https://t.com".into()) };
    let forecast = Forecast { now: Sky::Dry, hours: vec![(40.0, Sky::Drizzle, 80.0)] };
    let day = Day {
        now: 0.0,
        hour: 8.0,
        events: Some(&events),
        tasks: vec![&task],
        todos: vec!["Buy milk".into()],
        alarms: vec![Alarm { id: 1, text: "Call".into(), at: 50.0 }],
        forecast: Some(&forecast),
    };
    assert_eq!(
        about(&day, 100.0, Some("Medan"), |t| format!("t{t}")),
        json!({
            "now": "t0",
            "calendar": [{ "title": "Standup", "start": "t10", "end": "t20", "place": "Room 4" }],
            "calendar_until": "t100",
            "tasks_due_today": [{ "title": "Report", "due": "t30" }],
            "to_do_list": ["Buy milk"],
            "reminders": [{ "text": "Call", "at": "t50" }],
            "weather": { "town": "Medan", "now": "dry", "hours": [{ "at": "t40", "sky": "light rain", "chance_percent": 80.0 }] },
        })
    );
    let bare = Day { events: None, tasks: vec![], todos: vec![], alarms: vec![], forecast: None, ..day };
    assert_eq!(about(&bare, 0.0, None, |_| String::new())["calendar"], Value::Null, "no calendar isn't an empty one");
}

/// Asks the Claude Code on this computer, which counts towards the user's plan, so it's only run by hand.
#[test]
#[ignore]
fn the_real_claude_code_answers() {
    let about = json!({ "now": "Tue 2026-12-29 14:00", "calendar": [{ "title": "Standup", "start": "Tue 2026-12-29 15:00", "end": "Tue 2026-12-29 15:30" }] });
    let answer = ask("Which meeting do I have at 3 PM today? Name it.", &about).unwrap();
    println!("{answer}");
    assert!(answer.contains("Standup"));
}
