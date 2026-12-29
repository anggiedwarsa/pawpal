//! The weather from Open-Meteo.com, which needs no account. It's told only the town the user typed in.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::web;
use crate::engine::weather::{Forecast, Sky};

/// How often the forecast is fetched again (seconds).
pub const REFRESH_EVERY: f64 = 30.0 * 60.0;

/// The town whose weather is followed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Town {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

/// Finds a town by name: Err when offline, None when there's no such town. Slow, so call it off the main thread.
pub fn find(name: &str) -> Result<Option<Town>, ()> {
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=1&name={}", web::encode(name.trim()));
    Ok(read_town(&web::get(&url, &[]).ok_or(())?))
}

fn read_town(json: &str) -> Option<Town> {
    let v: Value = serde_json::from_str(json).ok()?;
    let t = &v["results"][0];
    let name = t["name"].as_str()?;
    let name = t["country"].as_str().map_or(name.to_string(), |c| format!("{name}, {c}"));
    Some(Town { name, lat: t["latitude"].as_f64()?, lon: t["longitude"].as_f64()? })
}

/// The weather now and for the next day. Slow, so call it off the main thread.
pub fn fetch(t: &Town) -> Option<Forecast> {
    // Two decimals are about a kilometre, which is all a forecast needs.
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.2}&longitude={:.2}&current=weather_code&hourly=weather_code,precipitation_probability&forecast_hours=24&timeformat=unixtime",
        t.lat, t.lon
    );
    read_forecast(&web::get(&url, &[])?)
}

fn read_forecast(json: &str) -> Option<Forecast> {
    let v: Value = serde_json::from_str(json).ok()?;
    let now = Sky::from_code(v["current"]["weather_code"].as_u64()?);
    let (h, mut hours) = (&v["hourly"], Vec::new());
    for (i, at) in h["time"].as_array()?.iter().enumerate() {
        let (Some(at), Some(code)) = (at.as_f64(), h["weather_code"][i].as_u64()) else { continue };
        hours.push((at, Sky::from_code(code), h["precipitation_probability"][i].as_f64().unwrap_or(0.0)));
    }
    Some(Forecast { now, hours })
}

#[cfg(test)]
#[path = "weather_tests.rs"]
mod tests;
