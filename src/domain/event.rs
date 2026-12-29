use serde::{Deserialize, Serialize};

/// An upcoming event from the user's calendar.
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarEvent {
    /// The same on every read: the calendar's id for the event plus its start, so each repeat of a meeting counts.
    pub id: String,
    pub title: String,
    /// Seconds since the Unix epoch.
    pub start: f64,
    pub end: f64,
    /// The video call to join (Zoom, Meet, Teams…), when the event has one.
    pub link: Option<String>,
    /// Where it is, for a meeting in person (a room or address rather than a call).
    pub place: Option<String>,
}

/// Something to tell the user that came from outside: a script, Claude Code, GitHub, Forgejo, the weather.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notice {
    pub text: String,
    /// The web page clicking the pet opens.
    pub link: Option<String>,
    /// Comes through focus time, calls and films instead of waiting for them to end.
    pub urgent: bool,
    /// When it came (seconds since the epoch).
    pub at: f64,
    /// When it stops being worth saying (seconds since the epoch).
    pub until: Option<f64>,
}

/// A task due today in one of the user's to-do apps.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// When it's due (seconds since the epoch); None for a task due some time today.
    pub due: Option<f64>,
    /// Its page in the app, if it has one.
    pub link: Option<String>,
}

/// What clicking a pet that's out with a heads-up does, besides sending it home.
#[derive(Clone, Debug, PartialEq)]
pub enum ClickAction {
    /// Opens a meeting's video call.
    Join(String),
    /// Opens a web page.
    Open(String),
    /// Starts focus mode until then (seconds since the epoch).
    FocusUntil(f64),
    /// Gets the newer version of PawPal.
    Update,
}

/// `url` if it's a web address. Links come from outside, and opening anything else (a file, an app's own
/// scheme) could run something.
pub fn web_link(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    (!rest.is_empty() && !url.contains(|c: char| c.is_whitespace() || c.is_control())).then(|| url.to_string())
}

/// `text` on one line, cut to `max` characters.
pub fn shorten(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > max { text.chars().take(max - 1).collect::<String>() + "…" } else { text }
}

/// `text` in lines of at most `max` characters, broken between words where that's possible. Line breaks that
/// are there already stay.
pub fn wrap(text: &str, max: usize) -> String { text.split('\n').map(|l| wrap_line(l, max)).collect::<Vec<_>>().join("\n") }

fn wrap_line(line: &str, max: usize) -> String {
    let (mut out, mut len) = (String::new(), 0);
    for word in line.split(' ') {
        if len > 0 {
            let fits = len + 1 + word.chars().count() <= max;
            out.push(if fits { ' ' } else { '\n' });
            len = if fits { len + 1 } else { 0 };
        }
        // A word longer than a line, or a language written without spaces.
        for c in word.chars() {
            if len == max {
                out.push('\n');
                len = 0;
            }
            out.push(c);
            len += 1;
        }
    }
    out
}

#[cfg(test)]
#[path = "event_tests.rs"]
mod tests;
