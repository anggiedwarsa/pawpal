//! News from outside (scripts, Claude Code, GitHub, Forgejo, the weather) waiting for a pet to tell it.
//! A pet tells one at a time; anything that isn't urgent waits until the user is free, and if a lot has
//! piled up by then, one line sums it up. The last few stay in the tray menu.

use std::collections::VecDeque;

use crate::domain::{shorten, web_link, ClickAction, Notice};

/// Longest text a pet says (characters).
const MAX_TEXT: usize = 140;
/// More than this many waiting are summed up in one line.
const ONE_BY_ONE: usize = 3;
/// How many are kept to tell, and to look back at in the tray menu.
const MAX_WAITING: usize = 50;
const MAX_RECENT: usize = 10;

/// What the user is up to, as far as interrupting goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Free,
    /// Focusing, in a call, watching something full screen or away: only urgent news.
    Busy,
    /// Sharing the screen: nothing, since others would read it.
    Private,
}

#[derive(Default)]
pub struct News {
    waiting: VecDeque<Notice>,
    /// The latest news, newest first, told or not.
    pub recent: VecDeque<Notice>,
}

impl News {
    pub fn add(&mut self, mut n: Notice) {
        n.text = shorten(&n.text, MAX_TEXT);
        n.link = n.link.as_deref().and_then(web_link);
        if n.text.is_empty() || self.waiting.iter().any(|w| w.text == n.text && w.link == n.link) { return }
        self.recent.push_front(n.clone());
        self.recent.truncate(MAX_RECENT);
        self.waiting.push_back(n);
        if self.waiting.len() > MAX_WAITING { self.waiting.pop_front(); }
    }

    /// What a pet should say now, if anything, and what clicking it does.
    pub fn next(&mut self, now: f64, mood: Mood) -> Option<(String, Option<ClickAction>)> {
        self.waiting.retain(|n| n.until.is_none_or(|t| now < t));
        if mood == Mood::Private { return None }
        let urgent = self.waiting.iter().position(|n| n.urgent);
        if urgent.is_none() && mood == Mood::Busy { return None }
        if urgent.is_none() && self.waiting.len() > ONE_BY_ONE {
            let n = self.waiting.len();
            self.waiting.clear();
            return Some((format!("📬 {n} updates came in. They're in the 🐾 menu, under Updates"), None));
        }
        let n = self.waiting.remove(urgent.unwrap_or(0))?;
        Some(match n.link {
            Some(url) => (format!("{} Click me to open it 🔗", n.text), Some(ClickAction::Open(url))),
            None => (n.text, None),
        })
    }
}

#[cfg(test)]
#[path = "news_tests.rs"]
mod tests;
