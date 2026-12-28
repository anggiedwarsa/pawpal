//! Tasks from the user's to-do apps: a pet comes out when one is due.

use std::collections::HashSet;

use crate::domain::{shorten, Task};

/// A task due longer ago than this (seconds) isn't announced, so starting PawPal doesn't bring up the whole day.
const STILL_NEWS: f64 = 10.0 * 60.0;
const MAX_TITLE: usize = 60;

/// Which tasks have been announced, so each is once (and a repeating one each time).
#[derive(Default)]
pub struct DueTasks {
    told: HashSet<(String, i64)>,
}

impl DueTasks {
    /// The next task that has just come due at `now`, if any.
    pub fn due<'a>(&mut self, tasks: impl IntoIterator<Item = &'a Task>, now: f64) -> Option<&'a Task> {
        tasks.into_iter().find(|t| t.due.is_some_and(|d| d <= now && now - d < STILL_NEWS && self.told.insert((t.id.clone(), d as i64))))
    }
}

pub fn due_text(title: &str) -> String { format!("✅ Due now: “{}”", shorten(title, MAX_TITLE)) }

#[cfg(test)]
#[path = "tasks_tests.rs"]
mod tests;
