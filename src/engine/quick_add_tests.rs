//! Unit tests for engine/quick_add.rs.

use super::*;
use chrono_tz::Tz;

/// Tuesday, December 29, 2026, 2:15 PM in Jakarta.
fn now() -> DateTime<Tz> { chrono_tz::Asia::Jakarta.with_ymd_and_hms(2026, 12, 29, 14, 15, 0).unwrap() }

/// What is remembered, and the local day and time it's for.
fn quick(input: &str) -> (String, Option<String>) {
    let q = read(input, &now());
    (q.text, q.at.map(|t| now().timezone().timestamp_opt(t as i64, 0).unwrap().format("%a %d %H:%M").to_string()))
}

fn at(input: &str) -> String { quick(input).1.unwrap_or_else(|| "no time".into()) }

#[test]
fn a_day_and_a_time_are_taken_off_the_end() {
    for (input, time) in [
        ("call Budi tomorrow 9am", "Wed 30 09:00"),
        ("call Budi 9am tomorrow", "Wed 30 09:00"),
        ("call Budi tomorrow at 9:30", "Wed 30 09:30"),
        ("call Budi tomorrow", "Wed 30 09:00"),
        ("call Budi tomorrow evening", "Wed 30 18:00"),
        ("call Budi on Friday 3:30 pm", "Fri 01 15:30"),
        ("call Budi friday afternoon", "Fri 01 14:00"),
        ("call Budi tuesday", "Tue 05 09:00"),
        ("call Budi at 5 pm", "Tue 29 17:00"),
        ("call Budi 15:30", "Tue 29 15:30"),
        ("call Budi today at 16:00", "Tue 29 16:00"),
        ("call Budi tonight", "Tue 29 20:00"),
        ("call Budi at noon", "Wed 30 12:00"),
        ("call Budi in 20 min", "Tue 29 14:35"),
        ("call Budi in 1 hour and 15 minutes", "Tue 29 15:30"),
        ("call Budi in an hour", "Tue 29 15:15"),
        ("call Budi in half an hour", "Tue 29 14:45"),
        ("call Budi in 3 days", "Fri 01 14:15"),
        ("call Budi in a week", "Tue 05 14:15"),
    ] {
        assert_eq!(quick(input), ("call Budi".into(), Some(time.into())), "{input:?}");
    }
}

#[test]
fn the_time_can_come_first() {
    assert_eq!(quick("Tomorrow 9am: call Budi"), ("call Budi".into(), Some("Wed 30 09:00".into())));
    assert_eq!(quick("in 20 minutes, check the oven"), ("check the oven".into(), Some("Tue 29 14:35".into())));
    assert_eq!(quick("Remind me tomorrow to call Budi"), ("call Budi".into(), Some("Wed 30 09:00".into())));
    assert_eq!(quick("Remind me to call Budi in 20 min"), ("call Budi".into(), Some("Tue 29 14:35".into())));
    assert_eq!(quick("tomorrow at 10"), (String::new(), Some("Wed 30 10:00".into())), "only a time");
}

#[test]
fn an_hour_without_am_or_pm_is_the_one_that_makes_sense() {
    assert_eq!(at("gym at 5"), "Tue 29 17:00", "the next 5 o'clock");
    assert_eq!(at("gym at 9"), "Tue 29 21:00");
    assert_eq!(at("gym at 1"), "Wed 30 13:00", "gone by, and not in the middle of the night");
    assert_eq!(at("gym tomorrow at 3"), "Wed 30 15:00");
    assert_eq!(at("gym tomorrow at 8"), "Wed 30 08:00");
    assert_eq!(at("gym tonight at 8"), "Tue 29 20:00");
    assert_eq!(at("gym tonight 9:30"), "Tue 29 21:30");
    assert_eq!(at("gym tomorrow morning at 6"), "Wed 30 06:00");
}

#[test]
fn without_a_time_it_is_a_to_do() {
    for text in ["buy milk", "buy milk today", "run 20 min", "order 20", "update to 1.30", "I am", "look in 20", "meet at 25", "today at 9am standup notes", "plan in 90 days", ""] {
        assert_eq!(quick(text), (text.into(), None), "{text:?}");
    }
    assert_eq!(at("read this at 9am tomorrow"), "Wed 30 09:00");
}

#[test]
fn a_phrase_alone_gives_its_time() {
    let hours = |s: &str| when(s, &now()).map(|t| (t - now().timestamp() as f64) / 3600.0);
    assert_eq!(hours("tomorrow 9am"), Some(18.75));
    assert_eq!((hours("soon"), hours("")), (None, None));
    assert_eq!(tomorrow_morning(&now()), when("tomorrow", &now()));
}

#[test]
fn an_exact_time_must_be_one_a_reminder_can_be_set_for() {
    let minutes = |s: &str| exact(s, &now()).map(|t| (t - now().timestamp() as f64) / 60.0);
    assert_eq!(minutes("2026-12-29 14:50"), Some(35.0));
    assert_eq!(minutes("2026-12-30 09:00"), Some(18.75 * 60.0));
    assert_eq!(minutes("2026-12-29 14:14"), Some(-1.0), "the minute turned while waiting for the answer");
    for no in ["2026-12-29 14:00", "2025-12-30 09:00", "2027-06-01 09:00", "2026-12-32 09:00", "tomorrow 9am", ""] { assert_eq!(minutes(no), None, "{no:?}") }
}

#[test]
fn the_clocks_going_forward_or_back_do_not_shift_it() {
    // In Paris, March 28, 2027, 2:00 to 3:00 doesn't exist.
    let now = chrono_tz::Europe::Paris.with_ymd_and_hms(2027, 3, 27, 14, 0, 0).unwrap();
    let at = |s: &str| now.timezone().timestamp_opt(when(s, &now).unwrap() as i64, 0).unwrap().format("%d %H:%M").to_string();
    assert_eq!(at("tomorrow 9am"), "28 09:00");
    assert_eq!(at("tomorrow 2:30 am"), "28 03:30");
}
