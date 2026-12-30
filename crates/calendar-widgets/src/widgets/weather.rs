//! The hourly forecast from MET Norway (CC BY 4.0, see data/NOTICE.txt).
//! Ported from Tinycast (AGPL-3.0), Tinycast/Features/Widgets: Service/WeatherService.swift, Model/WidgetForecast.swift
use super::places::Place;
use crate::calendar::{model::Time, offline};
use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const URL: &str = "https://api.met.no/weatherapi/locationforecast/2.0/compact";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hour {
    #[serde(with = "chrono::serde::ts_milliseconds")]
    pub at: Time,
    pub celsius: f64,
    /// MET Norway's symbol code, such as `partlycloudy_day`.
    pub condition: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Forecast {
    pub place: Place,
    pub hours: Vec<Hour>,
    #[serde(with = "chrono::serde::ts_milliseconds")]
    pub fetched: Time,
    #[serde(with = "chrono::serde::ts_milliseconds")]
    pub next: Time,
    pub modified: Option<String>,
}

impl Forecast {
    /// Readings count for six hours after they were fetched.
    pub fn remaining(&self, now: Time) -> &[Hour] {
        if self.fetched > now || now - self.fetched >= TimeDelta::hours(6) {
            return &[];
        }
        let past = self.hours.iter().take_while(|h| h.at + TimeDelta::hours(1) <= now).count();
        &self.hours[past..]
    }
}

pub fn parse(body: &str) -> Option<Vec<Hour>> {
    let json: niwcast_feature::Value = body.parse().ok()?;
    let steps = json["properties"]["timeseries"].as_array()?;
    let hour = |step: &niwcast_feature::Value| {
        Some(Hour {
            at: step["time"].as_str()?.parse().ok()?,
            celsius: step["data"]["instant"]["details"]["air_temperature"].as_f64()?,
            condition: step["data"]["next_1_hours"]["summary"]["symbol_code"].as_str()?.into(),
        })
    };
    Some(steps.iter().filter_map(hour).collect())
}

pub fn cached(file: &Path, place: &Place) -> Option<Forecast> {
    let text = std::fs::read_to_string(file).ok()?;
    let forecast = Forecast::deserialize(text.parse::<niwcast_feature::Value>().ok()?).ok()?;
    (forecast.place == *place).then_some(forecast)
}

pub fn refresh(agent: &ureq::Agent, url: &str, place: &Place, old: Option<&Forecast>, file: &Path) -> Result<Forecast, String> {
    if !place.valid() {
        return Err("Choose a city for the weather again.".into());
    }
    let old = old.filter(|f| f.place == *place);
    let mut request = agent.get(url).query("lat", place.lat.to_string()).query("lon", place.lon.to_string());
    if let Some(modified) = old.and_then(|f| f.modified.as_deref()) {
        request = request.header("If-Modified-Since", modified);
    }
    let mut answer = request.call().map_err(|e| offline("the weather service", &e))?;
    let now = Utc::now();
    let header = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let expires = header("expires").and_then(|v| DateTime::parse_from_rfc2822(&v).ok()).map(|t| t.to_utc());
    let modified = header("last-modified");
    let hours = match (answer.status().as_u16(), old) {
        (304, Some(old)) => old.hours.clone(),
        (200..=203, _) => {
            answer.body_mut().read_to_string().ok().and_then(|b| parse(&b)).ok_or("The weather service sent something unreadable.")?
        }
        (code, _) => return Err(format!("The weather service answered with an error ({code}).")),
    };
    let forecast = Forecast {
        place: place.clone(),
        hours,
        fetched: now,
        // The service asks for restraint: at most every three hours, and never before it expires.
        next: (now + TimeDelta::hours(3)).max(expires.unwrap_or(now)),
        modified: modified.or_else(|| old.and_then(|f| f.modified.clone())),
    };
    if forecast.remaining(now).is_empty() {
        return Err("The weather service has no forecast for that city.".into());
    }
    let part = file.with_extension("part");
    // Only a cache: if it can't be written, the next start fetches again.
    let _ = std::fs::write(&part, niwcast_feature::json!(forecast).to_string()).and_then(|_| std::fs::rename(&part, file));
    Ok(forecast)
}

/// For trying the card without a connection.
pub fn sample(now: Time) -> Forecast {
    let place = Place { city: "Lisbon".into(), lat: 38.717, lon: -9.133, zone: "Europe/Lisbon".into() };
    let sky = ["partlycloudy_day", "clearsky_day", "cloudy", "rain", "heavyrainandthunder", "fog", "partlycloudy_night", "clearsky_night"];
    let first = now - TimeDelta::minutes(now.timestamp() / 60 % 60);
    let hours = (0..24)
        .map(|i| Hour {
            at: first + TimeDelta::hours(i),
            celsius: 14.0 + (i as f64 / 3.0).sin() * 4.0,
            condition: sky[i as usize % sky.len()].into(),
        })
        .collect();
    Forecast { place, hours, fetched: now, next: now + TimeDelta::hours(3), modified: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_service_format() {
        let body = r#"{"properties":{"timeseries":[
            {"time":"2026-12-30T20:00:00Z","data":{"instant":{"details":{"air_temperature":-1.5}},"next_1_hours":{"summary":{"symbol_code":"snow"}}}},
            {"time":"2027-01-02T00:00:00Z","data":{"instant":{"details":{"air_temperature":3}},"next_6_hours":{"summary":{"symbol_code":"rain"}}}}]}}"#;
        let hours = parse(body).unwrap();
        assert_eq!(hours.len(), 1);
        assert_eq!((hours[0].celsius, hours[0].condition.as_str()), (-1.5, "snow"));
        assert!(parse("{}").is_none() && parse("<html>").is_none());
    }

    #[test]
    fn hours_pass_and_readings_expire() {
        let now: Time = "2026-12-30T20:30:00Z".parse().unwrap();
        let f = sample(now);
        assert_eq!(f.remaining(now).len(), 24);
        assert_eq!(f.remaining(now + TimeDelta::minutes(31)).len(), 23);
        assert!(f.remaining(now + TimeDelta::hours(6)).is_empty());
        assert!(f.remaining(now - TimeDelta::hours(1)).is_empty());
    }
}
