//! One flight, followed by its number.
//! Ported from Tinycast (AGPL-3.0), Tinycast/Features/Widgets: Model/Flight*.swift and Service/FlightTracker.swift.
//! Tinycast asks its own server. This asks AeroDataBox directly with the person's own key.
use crate::calendar::{model::Time, offline};
use chrono::{Datelike, NaiveDateTime, TimeDelta, Utc};
use chrono_tz::Tz;
use niwcast_feature::{lang, tr, Value};
use serde::Serialize;
use std::{collections::HashMap, sync::Mutex};

pub const URL: &str = "https://prod.api.market/api/v1/aedbx/aerodatabox/flights/number";

/// `ba 282` becomes `BA282`. `None` if it can't be a flight number.
pub fn number(text: &str) -> Option<String> {
    if text.len() > 40 {
        return None;
    }
    let n: String = text.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
    let b = n.as_bytes();
    let tail = |from: usize| {
        let rest = b.get(from..)?;
        let digits = rest.iter().take_while(|c| c.is_ascii_digit()).count();
        let end = &rest[digits..];
        ((1..=4).contains(&digits) && (end.is_empty() || end.len() == 1 && end[0].is_ascii_uppercase())).then_some(())
    };
    let two = b.len() > 2 && b[..2].iter().all(u8::is_ascii_alphanumeric) && tail(2).is_some();
    let three = b.len() > 3 && b[..3].iter().all(u8::is_ascii_uppercase) && tail(3).is_some();
    (two || three).then_some(n)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Scheduled,
    Boarding,
    GateClosed,
    Delayed,
    InFlight,
    Landed,
    Cancelled,
    Unknown,
}

impl Phase {
    fn title(self) -> &'static str {
        match self {
            Self::Scheduled => "Scheduled",
            Self::Boarding => "Boarding",
            Self::GateClosed => "Gate Closed",
            Self::Delayed => "Delayed",
            Self::InFlight => "In Flight",
            Self::Landed => "Landed",
            Self::Cancelled => "Cancelled",
            Self::Unknown => "Status unavailable",
        }
    }

    fn of(status: &str) -> Self {
        match status {
            "Expected" | "CheckIn" => Self::Scheduled,
            "Boarding" => Self::Boarding,
            "GateClosed" => Self::GateClosed,
            "Delayed" => Self::Delayed,
            "Departed" | "EnRoute" | "Approaching" => Self::InFlight,
            "Arrived" => Self::Landed,
            "Canceled" | "CanceledUncertain" => Self::Cancelled,
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stop {
    pub code: String,
    pub name: Option<String>,
    pub zone: Option<Tz>,
    pub terminal: Option<String>,
    pub gate: Option<String>,
    pub at: Option<Point>,
    pub scheduled: Option<Time>,
    pub revised: Option<Time>,
}

impl Stop {
    fn time(&self) -> Option<Time> {
        self.revised.or(self.scheduled)
    }

    fn facilities(&self) -> Option<String> {
        let parts: Vec<String> = [self.gate.as_ref().map(|g| tr!("Gate {0}", g)), self.terminal.as_ref().map(|t| tr!("Terminal {0}", t))]
            .into_iter()
            .flatten()
            .collect();
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// On the airport's own clock. UTC is marked when the zone isn't known.
    fn clock(&self, time: Time, now: Time, h24: bool) -> String {
        let zone = self.zone.unwrap_or(Tz::UTC);
        let (local, today) = (time.with_timezone(&zone), now.with_timezone(&zone));
        let day = if local.date_naive() == today.date_naive() { String::new() } else { format!("{} ", weekday(local)) };
        let mark = if self.zone.is_none() { " UTC" } else { "" };
        format!("{day}{}{mark}", crate::calendar::model::clock(time, zone, h24))
    }

    fn stamp(&self, time: Time, h24: bool) -> String {
        let local = time.with_timezone(&self.zone.unwrap_or(Tz::UTC));
        let rest = local.format(if h24 { "%Y, %H:%M %Z" } else { "%Y, %-I:%M %p %Z" });
        format!("{}, {} {rest}", weekday(local), lang::date(local.month(), local.day()))
    }
}

fn weekday(day: impl Datelike) -> &'static str {
    lang::weekday(day.weekday().num_days_from_monday(), false)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub number: Option<String>,
    pub phase: Phase,
    pub from: Stop,
    pub to: Stop,
    pub aircraft: String,
    pub km: Option<f64>,
    /// Where the plane reported itself, and its heading in degrees.
    pub position: Option<(Point, Option<f64>)>,
    pub updated: Option<Time>,
}

impl Route {
    fn duration(&self) -> Option<TimeDelta> {
        let d = self.to.time()? - self.from.time()?;
        (d > TimeDelta::zero()).then_some(d)
    }

    fn progress(&self, now: Time) -> Option<f64> {
        let total = self.duration().filter(|_| self.phase == Phase::InFlight)?;
        let done = now - self.from.time()?;
        Some((done.num_seconds() as f64 / total.num_seconds() as f64).clamp(0.0, 1.0))
    }

    fn delay(&self) -> Option<TimeDelta> {
        let late = |s: &Stop| Some(s.revised? - s.scheduled?);
        let delay = match self.phase {
            Phase::Landed => late(&self.to).or_else(|| late(&self.from)),
            Phase::InFlight | Phase::Delayed => late(&self.from),
            _ => None,
        };
        delay.filter(|d| d.num_seconds() >= 60)
    }

    /// How long an answer stays good. The free plan allows few lookups, so a flight that leaves
    /// tomorrow is asked about once an hour and one that is moving every five minutes.
    fn lifetime(&self, now: Time) -> TimeDelta {
        let active = match self.phase {
            Phase::Landed | Phase::Cancelled => false,
            Phase::Boarding | Phase::GateClosed | Phase::Delayed | Phase::InFlight => true,
            _ => self.from.time().is_none_or(|t| (t - now).abs() < TimeDelta::hours(3)),
        };
        TimeDelta::minutes(if active { 5 } else { 60 })
    }
}

fn time(v: &Value) -> Option<Time> {
    let text = v["utc"].as_str()?;
    text.parse().ok().or_else(|| {
        let t = text.trim_end_matches('Z').replace('T', " ");
        ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"].iter().find_map(|f| Some(NaiveDateTime::parse_from_str(&t, f).ok()?.and_utc()))
    })
}

fn point(v: &Value) -> Option<Point> {
    let p = Point { lat: v["lat"].as_f64()?, lon: v["lon"].as_f64()? };
    ((-90.0..=90.0).contains(&p.lat) && (-180.0..=180.0).contains(&p.lon)).then_some(p)
}

fn text(v: &Value) -> Option<String> {
    v.as_str().and_then(crate::calendar::model::non_blank)
}

fn stop(v: &Value) -> Stop {
    let a = &v["airport"];
    Stop {
        code: text(&a["iata"]).or_else(|| text(&a["icao"])).unwrap_or_default(),
        name: text(&a["name"]).or_else(|| text(&a["shortName"])),
        zone: a["timeZone"].as_str().and_then(|z| z.parse().ok()),
        terminal: text(&v["terminal"]),
        gate: text(&v["gate"]),
        at: point(&a["location"]),
        scheduled: time(&v["scheduledTime"]),
        revised: time(&v["runwayTime"]).or_else(|| time(&v["revisedTime"])).or_else(|| time(&v["predictedTime"])),
    }
}

fn route(v: &Value) -> Option<Route> {
    let (from, to) = (stop(&v["departure"]), stop(&v["arrival"]));
    if from.code.is_empty() || to.code.is_empty() || from.code == to.code {
        return None;
    }
    let craft = &v["aircraft"];
    Some(Route {
        number: v["number"].as_str().and_then(number),
        phase: Phase::of(v["status"].as_str().unwrap_or_default()),
        from,
        to,
        aircraft: [text(&craft["model"]), text(&craft["reg"])].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        km: v["greatCircleDistance"]["km"].as_f64().filter(|k| *k >= 0.0),
        position: point(&v["location"]).map(|p| (p, v["location"]["trueTrack"]["deg"].as_f64())),
        updated: time(&niwcast_feature::json!({ "utc": v["lastUpdatedUtc"] })),
    })
}

/// The flight nearest to now: one in the air wins, then the closest departure or arrival.
fn nearest(list: &Value, now: Time) -> Option<Route> {
    let distance = |r: &Route| {
        let near = [r.from.time(), r.to.time()].into_iter().flatten().map(|t| (t - now).abs()).min();
        (r.phase != Phase::InFlight, near.unwrap_or(TimeDelta::MAX))
    };
    list.as_array()?.iter().filter_map(route).min_by_key(distance)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    Found(Box<Route>),
    NotFound,
    /// Wait this many seconds.
    Limited(i64),
    /// With the reason.
    Unavailable(String),
}

pub fn lookup(agent: &ureq::Agent, url: &str, key: &str, number: &str, today: &str) -> Answer {
    let call = agent.get(format!("{url}/{number}/{today}")).header("x-api-market-key", key).header("Accept", "application/json");
    let mut answer = match call.call() {
        Ok(a) => a,
        Err(e) => return Answer::Unavailable(offline("the flight service", &e)),
    };
    let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.parse().ok());
    let body = answer.body_mut().read_to_string().unwrap_or_default();
    decode(answer.status().as_u16(), wait, &body, Utc::now())
}

fn decode(status: u16, wait: Option<i64>, body: &str, now: Time) -> Answer {
    match status {
        200 => match body.parse::<Value>() {
            Ok(Value::Array(list)) if list.is_empty() => Answer::NotFound,
            Ok(list) => nearest(&list, now)
                .map_or_else(|| Answer::Unavailable("The flight service sent no route.".into()), |r| Answer::Found(Box::new(r))),
            Err(_) => Answer::Unavailable("The flight service sent something unreadable.".into()),
        },
        204 | 404 => Answer::NotFound,
        401 | 403 => Answer::Unavailable("The flight service refused the key. Check it in Settings.".into()),
        429 => Answer::Limited(wait.unwrap_or(60).clamp(1, 86_400)),
        code => Answer::Unavailable(format!("The flight service answered with an error ({code}).")),
    }
}

#[derive(Default)]
struct Kept {
    answers: HashMap<String, (Answer, Time)>,
    paused_until: Option<Time>,
}

/// Remembers answers so that the card, the details page and reopening the panel share one lookup.
#[derive(Default)]
pub struct Tracker(Mutex<Kept>);

impl Tracker {
    pub fn get(&self, number: &str, refresh: bool, now: Time, ask: impl FnOnce() -> Answer) -> Answer {
        {
            let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(until) = kept.paused_until.filter(|t| *t > now) {
                return Answer::Limited((until - now).num_seconds().max(1));
            }
            kept.answers.retain(|n, (_, expires)| *expires > now && !(refresh && n == number));
            if let Some((answer, _)) = kept.answers.get(number) {
                return answer.clone();
            }
        }
        let answer = ask();
        let mut kept = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let life = match &answer {
            Answer::Found(route) => route.lifetime(now),
            Answer::NotFound => TimeDelta::hours(24),
            Answer::Limited(s) => {
                kept.paused_until = Some(now + TimeDelta::seconds(*s));
                return answer;
            }
            // An error is never remembered as an answer, but it isn't asked again at once either.
            Answer::Unavailable(_) => TimeDelta::minutes(1),
        };
        kept.answers.insert(number.into(), (answer.clone(), now + life));
        answer
    }

    /// The key or the number changed.
    pub fn forget(&self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Kept::default();
    }
}

fn length(d: TimeDelta) -> String {
    let m = d.num_minutes().max(1);
    match (m / 60, m % 60) {
        (0, m) => tr!("{0}m", m),
        (h, 0) => tr!("{0}h", h),
        (h, m) => tr!("{0}h {1}m", h, m),
    }
}

/// Everything the card and the details page show, as text.
pub fn view(r: &Route, asked: &str, now: Time, h24: bool) -> Value {
    let dep = r.from.time().map(|t| r.from.clock(t, now, h24));
    let arr = r.to.time().map(|t| r.to.clock(t, now, h24));
    let departure = dep.as_ref().map(|t| tr!("Dep {0}", t));
    let arrival = arr.as_ref().map(|t| if r.phase == Phase::InFlight { tr!("ETA {0}", t) } else { tr!("Arr {0}", t) });
    let arriving = matches!(r.phase, Phase::InFlight | Phase::Landed);
    let location = if arriving { &r.to } else { &r.from }.facilities();
    let title = lang::tr(r.phase.title());
    // `extra` is for a card with room for a third part.
    let mut extra = None;
    let (status, detail) = match r.phase {
        Phase::Scheduled => (dep.as_ref().map_or(title, |t| tr!("Departs {0}", t)), location.clone()),
        Phase::Boarding => {
            extra = location.as_ref().and(departure.clone());
            (title, location.clone().or(departure.clone()))
        }
        Phase::GateClosed => {
            extra = departure.clone();
            let status = r.from.gate.as_ref().map_or(title, |g| tr!("Gate {0} closed", g));
            (status, r.from.terminal.as_ref().map(|t| tr!("Terminal {0}", t)))
        }
        Phase::Delayed => {
            extra = location.clone();
            (title, departure.clone())
        }
        Phase::InFlight => {
            extra = location.clone();
            (title, arrival.clone())
        }
        Phase::Landed => match (&arr, r.to.revised) {
            (Some(t), Some(_)) => {
                extra = location.clone();
                (tr!("Landed {0}", t), None)
            }
            _ => (title, location.clone()),
        },
        Phase::Cancelled => (title, Some(tr!("Check airline"))),
        Phase::Unknown => match dep.as_ref() {
            Some(t) => (tr!("Departure {0}", t), arrival.clone().or(location.clone())),
            None => (arrival.clone().unwrap_or(title), location.clone()),
        },
    };
    let gate = r.from.gate.as_ref().filter(|_| matches!(r.phase, Phase::Boarding | Phase::Scheduled)).map(|g| tr!("Gate {0}", g));
    let progress = r.progress(now);
    let remaining = r.to.time().filter(|t| progress.is_some() && *t > now).map(|t| tr!("{0} left", length(t - now)));
    let end = |s: &Stop| {
        niwcast_feature::json!({
            "code": s.code, "name": s.name, "facilities": s.facilities(), "stamp": s.time().map(|t| s.stamp(t, h24)),
        })
    };
    niwcast_feature::json!({
        "number": r.number.as_deref().unwrap_or(asked), "phase": r.phase, "phaseTitle": lang::tr(r.phase.title()),
        "status": status, "detail": detail, "extra": extra, "gate": gate, "delay": r.delay().map(|d| format!("+{}", length(d))),
        "departure": departure, "arrival": arrival, "location": location, "progress": progress, "remaining": remaining,
        "from": end(&r.from), "to": end(&r.to), "duration": r.duration().map(length),
        "distance": r.km.map(|k| format!("{k:.0} km")), "aircraft": r.aircraft,
        "updated": r.updated.map(|t| t.timestamp_millis()), "path": path(r, now),
    })
}

type Vec3 = [f64; 3];

fn to_vec(p: Point) -> Vec3 {
    let (lat, lon) = (p.lat.to_radians(), p.lon.to_radians());
    [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
}

/// A point on the globe's short arc, so a Pacific crossing doesn't go the long way round.
fn between(a: Point, b: Point, f: f64) -> Point {
    let (u, v) = (to_vec(a), to_vec(b));
    let angle = (u[0] * v[0] + u[1] * v[1] + u[2] * v[2]).clamp(-1.0, 1.0).acos();
    if angle < 1e-9 {
        return a;
    }
    let (s, t) = (((1.0 - f) * angle).sin() / angle.sin(), (f * angle).sin() / angle.sin());
    let p = [s * u[0] + t * v[0], s * u[1] + t * v[1], s * u[2] + t * v[2]];
    Point { lat: p[2].atan2(p[0].hypot(p[1])).to_degrees(), lon: p[1].atan2(p[0]).to_degrees() }
}

fn heading(from: Point, to: Point) -> f64 {
    let (a, b, d) = (from.lat.to_radians(), to.lat.to_radians(), (to.lon - from.lon).to_radians());
    (d.sin() * b.cos()).atan2(a.cos() * b.sin() - a.sin() * b.cos() * d.cos()).to_degrees()
}

fn path(r: &Route, now: Time) -> Option<Value> {
    let (from, to) = (r.from.at?, r.to.at?);
    let reported = r.position.filter(|_| r.phase == Phase::InFlight);
    let guessed = r.progress(now).map(|f| (between(from, to, f), None));
    let plane = reported.or(guessed).map(|(p, track)| {
        let turn = track.filter(|t| (0.0..=360.0).contains(t)).unwrap_or_else(|| heading(p, to));
        niwcast_feature::json!({ "lat": p.lat, "lon": p.lon, "heading": turn })
    });
    let arc: Vec<Point> = (0..=48).map(|i| between(from, to, f64::from(i) / 48.0)).collect();
    Some(niwcast_feature::json!({ "arc": arc, "plane": plane, "estimated": reported.is_none() }))
}

/// For trying the card and the details page without a key.
pub fn sample(now: Time) -> Route {
    let t = |m: i64| Some(now + TimeDelta::minutes(m));
    Route {
        number: Some("TP1234".into()),
        phase: Phase::InFlight,
        from: Stop {
            code: "LIS".into(),
            name: Some("Lisbon".into()),
            zone: Some(Tz::Europe__Lisbon),
            terminal: Some("1".into()),
            gate: Some("42".into()),
            at: Some(Point { lat: 38.774, lon: -9.134 }),
            scheduled: t(-190),
            revised: t(-178),
        },
        to: Stop {
            code: "JFK".into(),
            name: Some("New York John F Kennedy".into()),
            zone: Some(Tz::America__New_York),
            terminal: Some("8".into()),
            gate: None,
            at: Some(Point { lat: 40.64, lon: -73.779 }),
            scheduled: t(290),
            revised: t(302),
        },
        aircraft: "Airbus A330-900 · CS-SMP".into(),
        km: Some(5415.0),
        position: None,
        updated: Some(now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niwcast_feature::json;

    fn now() -> Time {
        "2026-12-16T05:00:00Z".parse().unwrap()
    }

    #[test]
    fn numbers() {
        for (text, want) in [
            (" ba 282 ", "BA282"), ("6e1", "6E1"), ("BAW282", "BAW282"), ("BA1234a", "BA1234A"),
            ("abc1234z", "ABC1234Z"), ("123", "123"), ("A9 1", "A91"),
        ] {
            assert_eq!(number(text).as_deref(), Some(want));
        }
        for bad in ["", "   ", "A1", "BA", "BAA", "BA-1", "BA12345", "BAW1AB", "AB2?date=x", "ß1", "BA١", "../../x1"] {
            assert_eq!(number(bad), None, "{bad}");
        }
    }

    fn body() -> String {
        json!([
            { "number": "BA 282", "status": "Expected",
              "departure": { "airport": { "iata": "LAX" }, "scheduledTime": { "utc": "2026-12-16 23:30Z" } },
              "arrival": { "airport": { "iata": "LHR" } } },
            { "number": "BA 282", "status": "EnRoute", "greatCircleDistance": { "km": 8780.65 },
              "departure": { "airport": { "iata": "LAX", "timeZone": "America/Los_Angeles", "location": { "lat": 33.94, "lon": -118.4 } },
                             "scheduledTime": { "utc": "2026-12-15 23:30Z" }, "revisedTime": { "utc": "2026-12-15 23:45Z" }, "gate": "154" },
              "arrival": { "airport": { "icao": "EGLL", "timeZone": "Europe/London", "location": { "lat": 51.47, "lon": -0.45 } },
                           "scheduledTime": { "utc": "2026-12-16 10:00Z" }, "revisedTime": { "utc": "2026-12-16 10:15Z" }, "terminal": "5" },
              "aircraft": { "model": "Boeing 777-300", "reg": "G-TEST" }, "lastUpdatedUtc": "2026-12-16 02:00Z" },
        ])
        .to_string()
    }

    #[test]
    fn the_nearest_flight_on_each_airports_clock() {
        let Answer::Found(r) = decode(200, None, &body(), now()) else { panic!() };
        assert_eq!(r.progress(now()), Some(0.5));
        let v = view(&r, "BA282", now(), true);
        assert_eq!(v["departure"], "Dep 15:45");
        assert_eq!(v["arrival"], "ETA 10:15");
        assert_eq!((&v["delay"], &v["remaining"], &v["duration"]), (&json!("+15m"), &json!("5h 15m left"), &json!("10h 30m")));
        assert_eq!((&v["location"], &v["aircraft"]), (&json!("Terminal 5"), &json!("Boeing 777-300 · G-TEST")));
        assert_eq!(v["to"]["stamp"], "Wed, Dec 16 2026, 10:15 GMT");
        assert_eq!(v["path"]["estimated"], true);
    }

    #[test]
    fn errors_are_not_misses() {
        assert_eq!(decode(204, None, "", now()), Answer::NotFound);
        assert_eq!(decode(200, None, "[]", now()), Answer::NotFound);
        assert_eq!(decode(429, Some(90), "", now()), Answer::Limited(90));
        for (status, body) in [(500, "[]"), (200, "nonsense"), (200, "{}"), (200, r#"[{"status":"EnRoute"}]"#), (401, "")] {
            assert!(matches!(decode(status, None, body, now()), Answer::Unavailable(_)), "{status} {body}");
        }
    }

    #[test]
    fn a_pacific_route_takes_the_short_arc() {
        let (a, b) = (Point { lat: 0.0, lon: 170.0 }, Point { lat: 0.0, lon: -170.0 });
        assert!((between(a, b, 0.5).lon.abs() - 180.0).abs() < 1e-3);
        assert!((heading(a, b) - 90.0).abs() < 1e-3);
    }

    #[test]
    fn every_phase_has_words() {
        use Phase::*;
        for (phase, status) in [
            (Boarding, "Boarding"), (GateClosed, "Gate 42 closed"), (Delayed, "Delayed"),
            (Cancelled, "Cancelled"), (InFlight, "In Flight"),
        ] {
            let r = Route { phase, ..sample(now()) };
            assert_eq!(view(&r, "X", now(), true)["status"], status);
        }
        let landed = Route { phase: Landed, ..sample(now()) };
        assert!(view(&landed, "X", now(), true)["status"].as_str().unwrap().starts_with("Landed "));
    }

    #[test]
    fn each_phase_has_its_third_part() {
        let mut r = sample(now());
        let shown = |r: &Route| {
            let v = view(r, "X", now(), true);
            ["detail", "extra", "gate"].map(|k| v[k].as_str().unwrap_or("-").to_string())
        };
        r.phase = Phase::Scheduled;
        assert_eq!(shown(&r), ["Gate 42 · Terminal 1", "-", "Gate 42"]);
        r.phase = Phase::GateClosed;
        let [detail, extra, gate] = shown(&r);
        assert!(detail == "Terminal 1" && extra.starts_with("Dep ") && gate == "-");
        r.phase = Phase::InFlight;
        let [detail, extra, _] = shown(&r);
        assert!(detail.starts_with("ETA ") && extra == "Terminal 8");
    }

    #[test]
    fn answers_are_reused() {
        let tracker = Tracker::default();
        let calls = std::cell::Cell::new(0);
        let get = |refresh, minutes: i64, answer: Answer| {
            tracker.get("BA282", refresh, now() + TimeDelta::minutes(minutes), || {
                calls.set(calls.get() + 1);
                answer
            })
        };
        let found = || Answer::Found(Box::new(sample(now())));
        get(false, 0, found());
        get(false, 4, found());
        assert_eq!(calls.get(), 1);
        get(false, 5, found());
        get(true, 6, found());
        assert_eq!(calls.get(), 3);
        get(true, 7, Answer::Limited(120));
        assert_eq!(get(true, 8, found()), Answer::Limited(60));
        assert_eq!(calls.get(), 4);
        get(false, 10, Answer::NotFound);
        assert_eq!(get(false, 60, found()), Answer::NotFound);
    }
}
