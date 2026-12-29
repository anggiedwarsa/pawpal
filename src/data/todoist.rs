//! Today's tasks from Todoist. PawPal only reads them.

use chrono::{DateTime, Local, NaiveDateTime, TimeZone};
use serde_json::Value;

use super::web::{self, Failure};
use crate::domain::Task;

/// How often the tasks are fetched again (seconds).
pub const REFRESH_EVERY: f64 = 5.0 * 60.0;
const TODAY: &str = "https://api.todoist.com/api/v1/tasks/filter?query=today&limit=100";

/// Tasks due today. Slow, so call it off the main thread.
pub fn fetch(token: &str) -> Result<Vec<Task>, Failure> {
    let text = web::get_private(TODAY, &[&format!("Authorization: Bearer {}", token.trim())])?;
    read_tasks(&text).ok_or(Failure::Status(404))
}

fn read_tasks(json: &str) -> Option<Vec<Task>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let task = |t: &Value| {
        let id = t["id"].as_str()?;
        Some(Task {
            id: format!("todoist:{id}"),
            title: t["content"].as_str()?.to_string(),
            due: t["due"]["date"].as_str().and_then(due_time),
            link: Some(format!("https://app.todoist.com/app/task/{}", web::encode(id))),
        })
    };
    Some(v["results"].as_array()?.iter().filter_map(task).collect())
}

/// A due date's time: `2026-12-01T09:00:00` is on the computer's clock, one ending in Z is UTC, and a date
/// alone has none.
pub(super) fn due_time(date: &str) -> Option<f64> {
    if let Ok(t) = DateTime::parse_from_rfc3339(date) { return Some(t.timestamp() as f64) }
    let t = NaiveDateTime::parse_from_str(date, "%Y-%m-%dT%H:%M:%S%.f").ok()?;
    Local.from_local_datetime(&t).earliest().map(|t| t.timestamp() as f64)
}

#[cfg(test)]
#[path = "todoist_tests.rs"]
mod tests;
