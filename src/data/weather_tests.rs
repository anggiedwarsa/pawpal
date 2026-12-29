//! Unit tests for data/weather.rs.

use super::*;

#[test]
fn a_town_is_read_with_its_country() {
    let json = r#"{"results":[{"name":"Paris","latitude":48.85341,"longitude":2.3488,"country":"France"}]}"#;
    assert_eq!(read_town(json), Some(Town { name: "Paris, France".into(), lat: 48.85341, lon: 2.3488 }));
    let json = r#"{"results":[{"name":"Atlantis","latitude":1.0,"longitude":2.0}]}"#;
    assert_eq!(read_town(json).unwrap().name, "Atlantis");
    assert_eq!(read_town(r#"{"generationtime_ms":0.5}"#), None, "no such town");
}

#[test]
#[ignore = "asks Open-Meteo, for checking by hand"]
fn the_real_forecast_can_be_read() {
    let town = find("São Paulo").unwrap().expect("a town that exists");
    assert_eq!(town.name, "São Paulo, Brazil");
    let f = fetch(&town).expect("a forecast");
    println!("{town:?} {f:?}");
    assert_eq!(f.hours.len(), 24);
    assert_eq!(find("Zzqxxzzq"), Ok(None));
}

#[test]
fn a_forecast_is_read() {
    let json = r#"{"current":{"time":1798443000,"weather_code":3},
        "hourly":{"time":[1798441200,1798444800,1798448400],"weather_code":[3,61,null],"precipitation_probability":[0,null,8]}}"#;
    assert_eq!(read_forecast(json), Some(Forecast { now: Sky::Dry, hours: vec![(1798441200.0, Sky::Dry, 0.0), (1798444800.0, Sky::Rain, 0.0)] }));
    assert_eq!(read_forecast(r#"{"error":true,"reason":"…"}"#), None);
}
