//! The person's calendars: links to iCalendar feeds, kept as secrets because anyone with a link can read it,
//! and the main calendar of a Google account.
pub mod google;
pub mod ics;
pub mod link;
pub mod model;

use chrono::TimeDelta;
use chrono_tz::Tz;
use ics::Calendar;
use model::{Meeting, Time};
use serde::{Deserialize, Serialize};
use std::{io::Read, time::Duration};

const COLORS: &[&str] = &["#60a5fa", "#f87171", "#4ade80", "#fbbf24", "#c084fc", "#2dd4bf", "#fb923c", "#f472b6"];
const MAX_BYTES: u64 = 30 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub color: String,
    /// Never shown, logged or put in an error.
    pub url: String,
}

impl Source {
    /// Whose calendar it is, when the feed says so. Used to pick the Google account and to see declined events.
    pub fn account(&self) -> Option<String> {
        let url = url::Url::parse(&self.url).ok()?;
        let from_url = (url.host_str() == Some("calendar.google.com"))
            .then(|| url.path().split('/').find(|s| s.contains("%40") || s.contains('@')))
            .flatten()
            .map(link::percent_decode);
        from_url
            .or_else(|| Some(self.name.clone()))
            .filter(|a| a.contains('@') && !a.contains(' ') && !a.ends_with("calendar.google.com"))
    }

    /// The site it comes from, which is safe to show.
    pub fn host(&self) -> String {
        url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(Into::into)).unwrap_or_else(|| "This PC".into())
    }
}

/// A feed with what was last read from it.
pub struct Feed {
    pub source: Source,
    pub calendar: Option<Calendar>,
    pub error: Option<String>,
    pub etag: Option<String>,
}

/// Turns what was pasted into an address: `webcal://` is how many sites hand out feeds.
pub fn feed_url(text: &str) -> Result<String, String> {
    const HELP: &str = "Paste a calendar's iCal link. It starts with https:// or webcal://.";
    let text = text.trim();
    let text = match text.get(..9) {
        Some(p) if p.eq_ignore_ascii_case("webcal://") => format!("https://{}", &text[9..]),
        _ => text.to_string(),
    };
    let url = url::Url::parse(&text).map_err(|_| HELP)?;
    if !["http", "https"].contains(&url.scheme()) || url.host_str().is_none() {
        return Err(HELP.into());
    }
    if url.host_str() == Some("calendar.google.com") && !url.path().ends_with(".ics") {
        return Err("That's the calendar's web page. Copy \"Secret address in iCal format\" from its settings.".into());
    }
    Ok(url.into())
}

pub fn new_source(url: String, calendar: &Calendar, existing: &[Source]) -> Source {
    let mut n = existing.len();
    while existing.iter().any(|s| s.id == format!("c{n}")) {
        n += 1;
    }
    let mut source = Source {
        id: format!("c{n}"),
        name: calendar.name.clone().unwrap_or_default(),
        color: calendar.color.clone().unwrap_or_else(|| COLORS[n % COLORS.len()].into()),
        url,
    };
    if source.name.is_empty() {
        source.name = source.account().unwrap_or_else(|| source.host());
    }
    source
}

pub enum Fetched {
    Unchanged,
    New { text: String, etag: Option<String> },
}

/// Errors never contain the address, since the address is the key to the calendar.
pub fn fetch(agent: &ureq::Agent, url: &str, etag: Option<&str>) -> Result<Fetched, String> {
    let mut request = agent.get(url).header("Accept", "text/calendar");
    if let Some(etag) = etag {
        request = request.header("If-None-Match", etag);
    }
    let mut answer = request.call().map_err(|e| offline("the calendar", &e))?;
    match answer.status().as_u16() {
        304 => return Ok(Fetched::Unchanged),
        200..=299 => {}
        401 | 403 | 404 | 410 => {
            return Err("The calendar refused the link. It may have been reset: remove it and add the new one.".into())
        }
        code => return Err(format!("The calendar's site answered with an error ({code}).")),
    }
    let etag = answer.headers().get("etag").and_then(|v| v.to_str().ok()).map(Into::into);
    let mut bytes = vec![];
    let read = answer.body_mut().as_reader().take(MAX_BYTES + 1).read_to_end(&mut bytes);
    read.map_err(|_| "The calendar stopped answering halfway.")?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("That calendar is too large to read.".into());
    }
    Ok(Fetched::New { text: String::from_utf8_lossy(&bytes).into_owned(), etag })
}

pub fn offline(what: &str, error: &ureq::Error) -> String {
    match error {
        ureq::Error::Timeout(_) => format!("Couldn't reach {what}: it took too long to answer."),
        ureq::Error::HostNotFound => format!("Couldn't reach {what}. Check the internet connection."),
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => format!("Couldn't reach {what}: the connection isn't secure."),
        _ => format!("Couldn't reach {what}."),
    }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(concat!("Niwcast/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

pub fn read_feed(feed: &Feed, from: Time, to: Time) -> Vec<Meeting> {
    let s = &feed.source;
    feed.calendar
        .as_ref()
        .map(|c| c.meetings(&s.id, &s.name, &s.color, s.account().as_deref(), from, to))
        .unwrap_or_default()
}

/// Made-up events around `now`, for trying everything without a real calendar.
pub fn sample(now: Time, tz: Tz) -> Feed {
    let at = |minutes: i64| (now + TimeDelta::minutes(minutes)).format("%Y%m%dT%H%M00Z");
    let event = |uid: &str, title: &str, start: i64, length: i64, more: &str| {
        format!(
            "BEGIN:VEVENT\nUID:{uid}\nSUMMARY:{title}\nDTSTART:{}\nDTEND:{}\n{more}\nEND:VEVENT\n",
            at(start),
            at(start + length)
        )
    };
    // example.com is reserved for examples, so joining opens a harmless page.
    let text = [
        "BEGIN:VCALENDAR\n".into(),
        event("s1", "Weekly planning", 4, 30, "LOCATION:https://example.com/sample-meeting\nDESCRIPTION:<p>Agenda</p><ul><li>Last week</li><li>This week</li></ul>\nORGANIZER;CN=Ana:mailto:ana@example.com\nATTENDEE;CN=Ana;PARTSTAT=ACCEPTED:mailto:ana@example.com\nATTENDEE;CN=Ben;PARTSTAT=TENTATIVE:mailto:ben@example.com\nATTENDEE;CN=Cy;PARTSTAT=DECLINED:mailto:cy@example.com"),
        event("s2", "Design review", 95, 45, "DESCRIPTION:Join https://example.com/design"),
        event("s3", "Dentist", 60 * 20, 60, "LOCATION:12 Example Street"),
        event("s4", "Lunch with Dee", 60 * 26, 60, ""),
        "END:VCALENDAR\n".into(),
    ]
    .concat();
    Feed {
        source: Source { id: "sample".into(), name: "Sample calendar".into(), color: COLORS[0].into(), url: String::new() },
        calendar: Calendar::parse(&text, tz).ok(),
        error: None,
        etag: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_addresses() {
        assert_eq!(feed_url(" WEBCAL://x.com/a.ics ").unwrap(), "https://x.com/a.ics");
        for bad in ["", "hello", "file:///c:/a.ics", "javascript:1", "https://calendar.google.com/calendar/u/0/r"] {
            assert!(feed_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn accounts() {
        let source = |url: &str, name: &str| Source { id: String::new(), name: name.into(), color: String::new(), url: url.into() };
        let google = "https://calendar.google.com/calendar/ical/a%40b.com/private-1/basic.ics";
        assert_eq!(source(google, "Me").account().as_deref(), Some("a@b.com"));
        let group = "https://calendar.google.com/calendar/ical/x%40group.calendar.google.com/private-1/basic.ics";
        assert_eq!(source(group, "Team").account(), None);
        assert_eq!(source("https://p1-caldav.icloud.com/published/2/x", "Home").account(), None);
    }

    #[test]
    fn sample_reads_like_a_real_one() {
        let now: Time = "2026-12-30T20:00:00Z".parse().unwrap();
        let (from, to) = model::span(now, 2, Tz::UTC);
        let all = read_feed(&sample(now, Tz::UTC), from, to);
        assert_eq!(all.len(), 4);
        assert_eq!(model::carded(&all, now, 5).unwrap().title, "Weekly planning");
    }
}
