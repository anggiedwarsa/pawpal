//! Unit tests for engine/tasks.rs.

use super::*;

fn task(id: &str, due: Option<f64>) -> Task { Task { id: id.into(), title: id.into(), due, link: None } }

#[test]
fn a_task_is_announced_once_when_due() {
    let mut d = DueTasks::default();
    let tasks = [task("all day", None), task("milk", Some(1000.0)), task("post", Some(1000.0))];
    assert_eq!(d.due(&tasks, 999.0), None);
    assert_eq!(d.due(&tasks, 1000.0).map(|t| t.id.as_str()), Some("milk"));
    assert_eq!(d.due(&tasks, 1001.0).map(|t| t.id.as_str()), Some("post"));
    assert_eq!(d.due(&tasks, 1002.0), None);
}

#[test]
fn long_past_tasks_stay_quiet_and_repeats_come_again() {
    let mut d = DueTasks::default();
    assert_eq!(d.due(&[task("milk", Some(0.0))], STILL_NEWS), None);
    assert!(d.due(&[task("milk", Some(1000.0))], 1000.0).is_some());
    assert!(d.due(&[task("milk", Some(87_400.0))], 87_400.0).is_some(), "the next day's");
    assert_eq!(due_text("Buy\nmilk"), "✅ Due now: “Buy milk”");
}
