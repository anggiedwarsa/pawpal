//! What the weather means for a pet: a heads-up before rain or snow, and drops or flakes over the Dock
//! while it's really coming down.

use super::alarms::clock_label;
use super::seasons::Touch;

/// Rain further off than this (seconds) isn't mentioned yet.
const SOON: f64 = 2.0 * 3600.0;
/// Least chance of rain (percent) worth a heads-up.
const LIKELY: f64 = 50.0;
/// Once told, rain isn't mentioned again for this long (seconds), so a showery day isn't a day of heads-ups.
pub const QUIET_FOR: f64 = 6.0 * 3600.0;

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
    /// When rain or snow that's worth mentioning starts, if it's dry now.
    pub fn wet_soon(&self, now: f64) -> Option<(f64, Sky)> {
        if matches!(self.now, Sky::Rain | Sky::Snow) { return None }
        self.hours
            .iter()
            .find(|(at, sky, chance)| *at > now && *at <= now + SOON && matches!(sky, Sky::Rain | Sky::Snow) && *chance >= LIKELY)
            .map(|h| (h.0, h.1))
    }
}

/// The heads-up for rain or snow starting at `at`, with the local clock at `hour`.
pub fn wet_text(at: f64, sky: Sky, now: f64, hour: f64) -> String {
    let when = clock_label(at, now, hour);
    if sky == Sky::Snow { format!("❄️ Snow around {when}. Wrap up warm!") } else { format!("☔ Rain around {when}. Take an umbrella!") }
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
