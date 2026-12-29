//! What the weather means for a pet: a line about the day in the morning, a heads-up before rain or snow, and
//! drops or flakes over the Dock while it's really coming down.

use super::alarms::clock_label;
use super::seasons::Touch;

/// Rain further off than this (seconds) isn't mentioned yet.
const SOON: f64 = 2.0 * 3600.0;
/// Least chance of rain (percent) worth a heads-up.
const LIKELY: f64 = 50.0;
/// Once told, rain isn't mentioned again for this long (seconds), so a showery day isn't a day of heads-ups.
const QUIET_FOR: f64 = 6.0 * 3600.0;
/// When the day's weather is told (local hours), and how long that's worth saying (seconds).
const MORNING: std::ops::Range<f64> = 5.0..12.0;
const MORNING_LASTS: f64 = 2.0 * 3600.0;
const HOUR: f64 = 3600.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Dry,
    /// Rain too light for an umbrella.
    Drizzle,
    Rain,
    Snow,
}

impl Sky {
    /// From a WMO weather code, as forecasts give it.
    pub fn from_code(code: u64) -> Sky {
        match code {
            51..=57 => Sky::Drizzle,
            61..=67 | 80..=82 | 95..=99 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            _ => Sky::Dry,
        }
    }

    /// Worth an umbrella or a warm coat.
    fn is_heavy(self) -> bool { matches!(self, Sky::Rain | Sky::Snow) }

    /// What drifts down over the Dock.
    pub fn touch(self) -> Option<Touch> {
        match self {
            Sky::Dry => None,
            Sky::Drizzle | Sky::Rain => Some(Touch::Rain),
            Sky::Snow => Some(Touch::Snow),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    pub now: Sky,
    /// The coming hours: when each starts (seconds since the epoch), its sky and the chance of rain or snow (percent).
    pub hours: Vec<(f64, Sky, f64)>,
}

impl Forecast {
    /// When rain or snow starts, if it's likely soon and more than what's coming down now. Real rain goes before
    /// a drizzle that starts earlier.
    fn wet_soon(&self, now: f64) -> Option<(f64, Sky)> {
        if self.now.is_heavy() { return None }
        let soon = || self.hours.iter().filter(|(at, _, chance)| *at > now && *at <= now + SOON && *chance >= LIKELY).map(|h| (h.0, h.1));
        soon().find(|h| h.1.is_heavy()).or_else(|| soon().find(|h| h.1 == Sky::Drizzle && self.now == Sky::Dry))
    }

    /// What's likely to come down in the rest of today, and when; None when it stays dry.
    pub fn rest_of_day(&self, now: f64, hour: f64) -> Option<String> { self.wet_today(now, hour).map(|wet| wet_day_text(wet, now, hour)) }

    /// The heaviest of what's likely to come down in the rest of today, and the hours it does. None when
    /// it stays dry.
    fn wet_today(&self, now: f64, hour: f64) -> Option<(Sky, Vec<f64>)> {
        let midnight = now + (24.0 - hour) * HOUR;
        let wet: Vec<(f64, Sky)> = self
            .hours
            .iter()
            .filter(|(at, ..)| at + HOUR > now && at + HOUR / 2.0 < midnight)
            // What's coming down now isn't a matter of chance.
            .map(|&(at, sky, chance)| if at <= now && self.now != Sky::Dry { (at, self.now, 100.0) } else { (at, sky, chance) })
            .filter(|&(_, sky, chance)| sky != Sky::Dry && chance >= LIKELY)
            .map(|(at, sky, _)| (at, sky))
            .collect();
        let sky = wet.iter().map(|w| w.1).find(|s| s.is_heavy()).or(wet.first().map(|w| w.1))?;
        Some((sky, wet.iter().filter(|w| w.1 == sky).map(|w| w.0).collect()))
    }
}

/// What has been told about the weather, so each thing is told once.
#[derive(Default)]
pub struct Told {
    /// The day (month, day) whose weather was told in the morning.
    day: Option<(u32, u32)>,
    /// Rain (or snow), and light rain, aren't mentioned again before these (seconds since the epoch). Light rain
    /// doesn't keep real rain from being mentioned.
    rain: f64,
    light: f64,
}

impl Told {
    /// What a pet should say about a forecast that just came in, if anything, and until when it's worth saying.
    /// `hour` is the local clock and `today` the local month and day. While the morning briefing is still to come
    /// (`briefing`), the weather is left for that.
    pub fn news(&mut self, f: &Forecast, now: f64, hour: f64, today: (u32, u32), briefing: bool) -> Option<(String, f64)> {
        if briefing { return None }
        if MORNING.contains(&hour) && self.day != Some(today) {
            if let Some(text) = self.day(f, now, hour, today) { return Some((text, now + MORNING_LASTS)) }
        }
        let (at, sky) = f.wet_soon(now).filter(|(_, sky)| now >= if sky.is_heavy() { self.rain } else { self.light })?;
        self.told(sky, now);
        Some((wet_text(at, sky, now, hour), at))
    }

    /// The morning's line about the day's weather, which counts as told from here on.
    pub fn day(&mut self, f: &Forecast, now: f64, hour: f64, today: (u32, u32)) -> Option<String> {
        if f.hours.is_empty() { return None }
        self.day = Some(today);
        let wet = f.wet_today(now, hour);
        // Rain that's near needs no heads-up of its own when this line tells about it.
        if let (Some((_, s)), Some((w, _))) = (f.wet_soon(now), &wet) {
            if s == *w { self.told(s, now) }
        }
        Some(wet.map_or("🌤️ No rain expected today".into(), |w| wet_day_text(w, now, hour)))
    }

    fn told(&mut self, sky: Sky, now: f64) {
        self.light = now + QUIET_FOR;
        if sky.is_heavy() { self.rain = now + QUIET_FOR }
    }
}

/// What comes down today and when, from `Forecast::wet_today`.
fn wet_day_text((sky, hours): (Sky, Vec<f64>), now: f64, hour: f64) -> String {
    let (first, end) = (hours[0], hours[hours.len() - 1] + HOUR);
    let on_and_off = if ((end - first) / HOUR).round() as usize > hours.len() { " on and off" } else { "" };
    let label = |at| clock_label(at, now, hour);
    let to_midnight = end + HOUR / 2.0 > now + (24.0 - hour) * HOUR;
    let when = match (first <= now, to_midnight) {
        (true, true) => " all day".into(),
        (true, false) => format!(" until {}", label(end)),
        (false, true) => format!(" from {} on", label(first)),
        (false, false) => format!(" from {} to {}", label(first), label(end)),
    };
    let (what, tip) = match sky {
        Sky::Snow => ("❄️ Snow", ". Wrap up warm!"),
        Sky::Rain => ("☔ Rain", ". Take an umbrella!"),
        _ => ("🌦️ Light rain", ""),
    };
    format!("{what} likely{on_and_off}{when}{tip}")
}

/// The heads-up for rain or snow starting at `at`, with the local clock at `hour`.
fn wet_text(at: f64, sky: Sky, now: f64, hour: f64) -> String {
    let when = clock_label(at, now, hour);
    match sky {
        Sky::Snow => format!("❄️ Snow around {when}. Wrap up warm!"),
        Sky::Rain => format!("☔ Rain around {when}. Take an umbrella!"),
        _ => format!("🌦️ Light rain around {when}"),
    }
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
