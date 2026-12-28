//! Unit tests for data/todoist.rs.

use super::*;

#[test]
fn todays_tasks_are_read() {
    let json = r#"{"results":[
        {"id":"6XGg","content":"Buy milk","due":{"date":"2026-12-01"}},
        {"id":"7Abc","content":"Call","due":{"date":"2026-12-01T09:00:00Z"}},
        {"content":"no id"}],"next_cursor":null}"#;
    let tasks = read_tasks(json).unwrap();
    assert_eq!(tasks.len(), 2);
    assert_eq!(tasks[0], Task { id: "todoist:6XGg".into(), title: "Buy milk".into(), due: None, link: Some("https://app.todoist.com/app/task/6XGg".into()) });
    assert_eq!(tasks[1].due, Some(1_796_115_600.0));
    assert_eq!(read_tasks("<html>"), None);
    assert_eq!(read_tasks(r#"{"error":"x"}"#), None);
}

#[test]
fn due_times_are_on_the_computers_clock_unless_they_say_utc() {
    let local = Local.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).earliest().unwrap().timestamp() as f64;
    assert_eq!(due_time("2026-12-01T09:00:00"), Some(local));
    assert_eq!(due_time("2026-12-01T09:00:00.000000"), Some(local));
    assert_eq!(due_time("2026-12-01T09:00:00.000000Z"), Some(1_796_115_600.0));
    assert_eq!(due_time("2026-12-01"), None);
}
