//! Unit tests for engine/weather.rs.

use super::*;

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
    assert_eq!(wet(forecast(Sky::Dry, &[(HOUR, Sky::Drizzle, 90.0)])), Some((HOUR, Sky::Drizzle)));
    assert_eq!(wet(forecast(Sky::Drizzle, &[(HOUR, Sky::Drizzle, 90.0)])), None, "it's drizzling already");
    assert_eq!(wet(forecast(Sky::Dry, &[(HOUR, Sky::Drizzle, 90.0), (2.0 * HOUR, Sky::Rain, 90.0)])), Some((2.0 * HOUR, Sky::Rain)), "real rain matters more");
    assert_eq!(wet(forecast(Sky::Dry, &[(3.0 * HOUR, Sky::Rain, 90.0)])), None, "a while off");
    assert_eq!(wet(forecast(Sky::Dry, &[(-60.0, Sky::Rain, 90.0)])), None, "that hour has begun");
}

#[test]
fn the_heads_up_says_when() {
    assert_eq!(wet_text(HOUR, Sky::Rain, 0.0, 14.0), "☔ Rain around 3:00 PM. Take an umbrella!");
    assert_eq!(wet_text(HOUR, Sky::Snow, 0.0, 14.0), "❄️ Snow around 3:00 PM. Wrap up warm!");
    assert_eq!(wet_text(HOUR, Sky::Drizzle, 0.0, 14.0), "🌦️ Light rain around 3:00 PM");
}

const TODAY: (u32, u32) = (12, 29);

#[test]
fn light_rain_does_not_keep_real_rain_from_being_told() {
    let mut told = Told::default();
    let soon = |sky, now: f64| forecast(Sky::Dry, &[(now + HOUR, sky, 90.0)]);
    let mut news = |sky, now: f64| told.news(&soon(sky, now), now, 13.0, TODAY, false).map(|n| n.0);
    assert_eq!(news(Sky::Drizzle, 0.0).as_deref(), Some("🌦️ Light rain around 2:00 PM"));
    assert_eq!(news(Sky::Drizzle, HOUR), None, "told already");
    assert_eq!(news(Sky::Rain, HOUR).as_deref(), Some("☔ Rain around 2:00 PM. Take an umbrella!"));
    assert_eq!((news(Sky::Rain, 2.0 * HOUR), news(Sky::Drizzle, 6.5 * HOUR)), (None, None), "rain was told, so light rain isn't news");
    assert!(news(Sky::Drizzle, 7.0 * HOUR).is_some() && news(Sky::Rain, 7.5 * HOUR).is_some());
    assert_eq!(Told::default().news(&soon(Sky::Rain, 0.0), 0.0, 13.0, TODAY, false).unwrap().1, HOUR, "worth saying until it starts");
}

/// The rest of a day from 8:30 AM (now = 0), with these skies from the hour that began at 8:00.
fn day(now: Sky, skies: &[(Sky, f64)]) -> Forecast { Forecast { now, hours: skies.iter().enumerate().map(|(i, &(s, c))| ((i as f64 - 0.5) * HOUR, s, c)).collect() } }

#[test]
fn the_morning_tells_when_it_will_rain() {
    use Sky::*;
    let (dry, light, rain, snow) = ((Dry, 0.0), (Drizzle, 80.0), (Rain, 80.0), (Snow, 80.0));
    let text = |now, skies: &[(Sky, f64)]| Told::default().news(&day(now, skies), 0.0, 8.5, TODAY, false).unwrap();
    let says = |now, skies: &[(Sky, f64)]| text(now, skies).0;
    assert_eq!(text(Dry, &[dry; 24]), ("🌤️ No rain expected today".into(), MORNING_LASTS));
    assert_eq!(says(Dry, &[dry, dry, light, light, light, dry]), "🌦️ Light rain likely from 10:00 AM to 1:00 PM");
    assert_eq!(says(Dry, &[dry, light, dry, dry, light, dry]), "🌦️ Light rain likely on and off from 9:00 AM to 1:00 PM");
    assert_eq!(says(Dry, &[dry, light, rain, rain, light]), "☔ Rain likely from 10:00 AM to 12:00 PM. Take an umbrella!", "the heaviest is what counts");
    assert_eq!(says(Snow, &[snow, snow, dry]), "❄️ Snow likely until 10:00 AM. Wrap up warm!");
    assert_eq!(says(Drizzle, &[(Dry, 0.0), dry]), "🌦️ Light rain likely until 9:00 AM", "it's coming down, whatever the forecast said");
    assert_eq!(says(Drizzle, &[light; 24]), "🌦️ Light rain likely all day");
    let mut late = [dry; 24];
    late[16] = rain;
    assert_eq!(says(Dry, &late), "🌤️ No rain expected today", "midnight is tomorrow");
    late[15] = rain;
    assert_eq!(says(Dry, &late), "☔ Rain likely from 11:00 PM on. Take an umbrella!");
}

#[test]
fn the_morning_line_comes_once_a_day_and_covers_rain_that_is_near() {
    let mut told = Told::default();
    let f = day(Sky::Dry, &[(Sky::Dry, 0.0), (Sky::Rain, 90.0)]);
    let mut news = |f: &Forecast, hour, today| told.news(f, 0.0, hour, today, false).map(|n| n.0);
    assert_eq!(news(&Forecast { now: Sky::Dry, hours: vec![] }, 8.5, TODAY), None, "nothing to go by");
    assert!(news(&f, 8.5, TODAY).unwrap().starts_with("☔ Rain likely"));
    assert_eq!(news(&f, 8.5, TODAY), None, "no heads-up for the same rain");
    assert!(news(&f, 8.5, (12, 30)).unwrap().starts_with("☔ Rain likely"));
    assert!(Told::default().news(&f, 0.0, 12.0, TODAY, false).unwrap().0.starts_with("☔ Rain around"), "only in the morning");
    let mut told = Told::default();
    let f = day(Sky::Dry, &[(Sky::Dry, 0.0), (Sky::Drizzle, 90.0), (Sky::Dry, 0.0), (Sky::Dry, 0.0), (Sky::Rain, 90.0)]);
    assert!(told.news(&f, 0.0, 8.5, TODAY, false).unwrap().0.starts_with("☔ Rain likely from 12:00 PM"));
    assert!(told.news(&f, 0.0, 8.5, TODAY, false).unwrap().0.starts_with("🌦️ Light rain around 9:00 AM"), "that wasn't in the morning's line");
}

#[test]
fn the_weather_is_left_for_the_briefing_while_that_is_still_to_come() {
    let mut told = Told::default();
    let f = day(Sky::Dry, &[(Sky::Dry, 0.0), (Sky::Rain, 90.0)]);
    assert_eq!(told.news(&f, 0.0, 8.5, TODAY, true), None);
    assert!(told.day(&f, 0.0, 8.5, TODAY).unwrap().starts_with("☔ Rain likely"));
    assert_eq!(told.news(&f, 0.0, 8.5, TODAY, false), None, "the briefing told it");
    assert_eq!(told.day(&Forecast { now: Sky::Dry, hours: vec![] }, 0.0, 8.5, TODAY), None);
}

#[test]
fn the_rest_of_the_day_is_only_told_when_wet() {
    assert_eq!(day(Sky::Dry, &[(Sky::Dry, 0.0); 24]).rest_of_day(0.0, 8.5), None);
    assert_eq!(day(Sky::Dry, &[(Sky::Dry, 0.0), (Sky::Drizzle, 90.0)]).rest_of_day(0.0, 8.5).as_deref(), Some("🌦️ Light rain likely from 9:00 AM to 10:00 AM"));
}
