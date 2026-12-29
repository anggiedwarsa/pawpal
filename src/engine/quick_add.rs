//! Reads one line such as "call Budi tomorrow 9am" into what to remember and when. The time can come first or
//! last; without one, it's something for the to-do list.

use chrono::{DateTime, Datelike, Days, Duration, NaiveDateTime, TimeZone, Timelike};

use super::alarms::{clock_time, delay};

/// When a day is given without a time ("on Friday", "tomorrow morning").
const MORNING: f64 = 9.0;
const PARTS: [(&str, f64); 4] = [("morning", MORNING), ("afternoon", 14.0), ("evening", 18.0), ("night", 20.0)];
const WEEKDAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
/// The furthest ahead (days) a reminder can be.
const FURTHEST: u32 = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Quick {
    pub text: String,
    /// When to bring it up (seconds since the epoch).
    pub at: Option<f64>,
}

/// What to remember and when, from one line written at `now`.
pub fn read<T: TimeZone>(input: &str, now: &DateTime<T>) -> Quick {
    let mut words: Vec<&str> = input.split_whitespace().collect();
    if words.len() > 2 && words[0].eq_ignore_ascii_case("remind") && words[1].eq_ignore_ascii_case("me") { words.drain(..2); }
    let n = words.len();
    // As much as possible is taken for the time: "tomorrow 9am" rather than only "9am".
    let last = (0..n).find_map(|i| time(&words[i..], now).map(|at| (&words[..i], at)));
    let found = last.or_else(|| (1..n).rev().find_map(|i| time(&words[..i], now).map(|at| (&words[i..], at))));
    let (rest, at) = found.map_or((&words[..], None), |(rest, at)| (rest, Some(at)));
    Quick { text: to_do(rest), at }
}

/// The time a phrase stands for, such as "tomorrow 9am" or "in 2 hours".
pub fn when<T: TimeZone>(input: &str, now: &DateTime<T>) -> Option<f64> { time(&input.split_whitespace().collect::<Vec<_>>(), now) }

pub fn tomorrow_morning<T: TimeZone>(now: &DateTime<T>) -> Option<f64> { on(now, 1, MORNING) }

/// What there is to do, without the "to" of "remind me to" in front of it.
fn to_do(words: &[&str]) -> String {
    let text = words.join(" ");
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ':' | ';'));
    text.strip_prefix("to ").unwrap_or(text).to_string()
}

fn time<T: TimeZone>(words: &[&str], now: &DateTime<T>) -> Option<f64> {
    let words: Vec<String> = words.iter().map(|w| w.trim_matches([',', ':', ';', '!']).to_lowercase()).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let hour = now.hour() as f64 + now.minute() as f64 / 60.0;
    if let ["in", rest @ ..] = &words[..] { return ahead(rest, now, hour) }
    // A day, a time, or both in either order.
    (0..=words.len()).find_map(|i| {
        let (a, b) = words.split_at(i);
        let (day, clock) = match (a, b) {
            ([], []) => return None,
            ([], b) => (None, Some(clock(b)?)),
            (a, []) => (Some(day(a, now)?), None),
            (a, b) => match (day(a, now), clock(b)) {
                (Some(d), Some(c)) => (Some(d), Some(c)),
                _ => (Some(day(b, now)?), Some(clock(a)?)),
            },
        };
        let part = day.and_then(|d| d.1);
        let h = match clock {
            Some(c) => c.hour(part, if day.is_some_and(|d| d.0 > 0) { None } else { Some(hour) }),
            // "Today" alone says no time.
            None => part.or(day.filter(|d| d.0 > 0).map(|_| MORNING))?,
        };
        let days = day.map_or(if h > hour { 0 } else { 1 }, |d| d.0);
        if days == 0 && h <= hour { return None }
        on(now, days, h)
    })
}

/// "in 20 min", "in half an hour", "in 3 days".
fn ahead<T: TimeZone>(words: &[&str], now: &DateTime<T>, hour: f64) -> Option<f64> {
    let days = |n: &str, each: u32| {
        let n = if n == "a" { 1 } else { n.parse::<u32>().ok()? };
        let days = n.checked_mul(each).filter(|d| (1..=FURTHEST).contains(d))?;
        on(now, days, hour)
    };
    let secs = match words {
        [n, "day" | "days"] => return days(n, 1),
        [n, "week" | "weeks"] => return days(n, 7),
        ["half", "an", "hour"] => 1800.0,
        ["a" | "an", unit] => delay(&format!("1 {unit}"))?,
        // A bare number says nothing about what it counts.
        [n] if n.parse::<f64>().is_ok() => return None,
        _ => delay(&words.join(" "))?,
    };
    (secs > 0.0 && secs <= FURTHEST as f64 * 86400.0).then(|| now.timestamp() as f64 + secs)
}

/// How many days ahead a day is, and the hour of the part of it that's mentioned ("tomorrow evening"), if any.
fn day<T: TimeZone>(words: &[&str], now: &DateTime<T>) -> Option<(u32, Option<f64>)> {
    match words {
        ["today"] => Some((0, None)),
        ["tonight"] => Some((0, part(&["night"])?)),
        ["this", rest @ ..] if !rest.is_empty() => Some((0, part(rest)?)),
        ["on", name, rest @ ..] if WEEKDAYS.contains(name) => weekday(name, rest, now),
        [name, rest @ ..] if WEEKDAYS.contains(name) => weekday(name, rest, now),
        ["tomorrow" | "tmr" | "tmrw", rest @ ..] => Some((1, part(rest)?)),
        _ => None,
    }
}

/// The next day with that name, a week from now if it's today.
fn weekday<T: TimeZone>(name: &str, rest: &[&str], now: &DateTime<T>) -> Option<(u32, Option<f64>)> {
    let to = WEEKDAYS.iter().position(|w| *w == name)? as u32;
    let days = (to + 7 - now.weekday().num_days_from_monday()) % 7;
    Some((if days == 0 { 7 } else { days }, part(rest)?))
}

/// The hour of a part of the day, or no hour for no words. None when it's something else.
fn part(words: &[&str]) -> Option<Option<f64>> {
    match words {
        [] => Some(None),
        [p] => PARTS.iter().find(|x| x.0 == *p).map(|x| Some(x.1)),
        _ => None,
    }
}

/// A time as written. `loose` when it could be before or after noon.
#[derive(Clone, Copy)]
struct Clock { hour: f64, loose: Loose }

#[derive(Clone, Copy, PartialEq)]
enum Loose {
    No,
    /// "9:30": 24-hour time, unless the evening is meant.
    Written,
    /// "at 9": whichever makes sense.
    Bare,
}

impl Clock {
    /// The hour meant, given the part of the day that was mentioned, and the hour it is now if it's for today.
    fn hour(self, part: Option<f64>, now: Option<f64>) -> f64 {
        let (h, later) = (self.hour, self.hour + 12.0);
        if self.loose == Loose::No || h >= 12.0 { return h }
        if part.is_some_and(|p| p >= 12.0) { return later }
        match (self.loose, now) {
            (Loose::Bare, Some(now)) if h <= now && later > now => later,
            // Nobody means 3 at night.
            (Loose::Bare, _) if h < 7.0 && part != Some(MORNING) => later,
            _ => h,
        }
    }
}

fn clock(words: &[&str]) -> Option<Clock> {
    let (at, words) = match words {
        ["at", rest @ ..] => (true, rest),
        _ => (false, words),
    };
    if words == ["noon"] { return Some(Clock { hour: 12.0, loose: Loose::No }) }
    let text = words.join(" ");
    let half = text.ends_with('m') || text.ends_with("m.");
    if let (true, Ok(h)) = (at, text.parse::<u32>()) {
        let loose = if (1..12).contains(&h) { Loose::Bare } else { Loose::No };
        return (h < 24).then_some(Clock { hour: h as f64, loose });
    }
    // "1.30" may just as well be a version or a price.
    if !at && !half && !text.contains(':') { return None }
    Some(Clock { hour: clock_time(&text)?, loose: if half { Loose::No } else { Loose::Written } })
}

/// The moment "2026-12-30 09:00" is on the user's clock, when a reminder can be set for it. The minute that has
/// just begun still counts.
pub fn exact<T: TimeZone>(written: &str, now: &DateTime<T>) -> Option<f64> {
    let at = moment(now, NaiveDateTime::parse_from_str(written, "%Y-%m-%d %H:%M").ok()?)?;
    let ahead = at - now.timestamp() as f64;
    (-60.0..=FURTHEST as f64 * 86400.0).contains(&ahead).then_some(at)
}

/// `hour` on the clock, `days` from now.
fn on<T: TimeZone>(now: &DateTime<T>, days: u32, hour: f64) -> Option<f64> {
    let minutes = (hour * 60.0).round() as u32;
    moment(now, now.date_naive().checked_add_days(Days::new(days as u64))?.and_hms_opt(minutes / 60, minutes % 60, 0)?)
}

fn moment<T: TimeZone>(now: &DateTime<T>, t: NaiveDateTime) -> Option<f64> {
    // An hour that's skipped when the clocks go forward: the one after it.
    let local = |t| now.timezone().from_local_datetime(&t).earliest();
    Some(local(t).or_else(|| local(t + Duration::hours(1)))?.timestamp() as f64)
}

#[cfg(test)]
#[path = "quick_add_tests.rs"]
mod tests;
