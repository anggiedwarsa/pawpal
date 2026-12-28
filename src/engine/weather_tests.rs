//! Unit tests for engine/weather.rs.

use super::*;

const HOUR: f64 = 3600.0;

fn forecast(now: Sky, hours: &[(f64, Sky, f64)]) -> Forecast { Forecast { now, hours: hours.to_vec() } }

#[test]
fn weather_codes_are_read() {
    for (code, sky) in [(0, Sky::Dry), (3, Sky::Dry), (45, Sky::Dry), (51, Sky::Drizzle), (61, Sky::Rain), (82, Sky::Rain), (95, Sky::Rain), (71, Sky::Snow), (86, Sky::Snow)] {
        assert_eq!(Sky::from_code(code), sky, "{code}");
    }
    assert_eq!(Sky::Dry.touch(), None);
    assert_eq!((Sky::Drizzle.touch(), Sky::Rain.touch(), Sky::Snow.touch()), (Some(Touch::Rain), Some(Touch::Rain), Some(Touch::Snow)));
}

#[test]
fn rain_is_mentioned_when_it_is_likely_and_soon() {
    let wet = |f: Forecast| f.wet_soon(0.0);
    assert_eq!(wet(forecast(Sky::Dry, &[(HOUR, Sky::Dry, 90.0), (2.0 * HOUR, Sky::Rain, 60.0)])), Some((2.0 * HOUR, Sky::Rain)));
    assert_eq!(wet(forecast(Sky::Drizzle, &[(HOUR, Sky::Snow, 60.0)])), Some((HOUR, Sky::Snow)));
    assert_eq!(wet(forecast(Sky::Rain, &[(HOUR, Sky::Rain, 90.0)])), None, "it's raining already");
    assert_eq!(wet(forecast(Sky::Dry, &[(HOUR, Sky::Rain, 20.0)])), None, "unlikely");
    assert_eq!(wet(forecast(Sky::Dry, &[(HOUR, Sky::Drizzle, 90.0)])), None, "only a drizzle");
    assert_eq!(wet(forecast(Sky::Dry, &[(3.0 * HOUR, Sky::Rain, 90.0)])), None, "a while off");
    assert_eq!(wet(forecast(Sky::Dry, &[(-60.0, Sky::Rain, 90.0)])), None, "that hour has begun");
}

#[test]
fn the_heads_up_says_when() {
    assert_eq!(wet_text(HOUR, Sky::Rain, 0.0, 14.0), "☔ Rain around 3:00 PM. Take an umbrella!");
    assert_eq!(wet_text(HOUR, Sky::Snow, 0.0, 14.0), "❄️ Snow around 3:00 PM. Wrap up warm!");
}
