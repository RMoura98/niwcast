//! Reads an iCalendar feed (RFC 5545) and lists its occurrences between two times.
//! New for Niwcast: Tinycast gets expanded occurrences from macOS.
use super::{
    link::{mail_address, MeetingLink},
    model::{midnight, non_blank, plain_text, Attendee, Details, Meeting, Time},
};
use chrono::{NaiveDate, NaiveDateTime, TimeDelta, TimeZone};
use chrono_tz::Tz;
use rrule::{RRule, RRuleSet, Unvalidated};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq)]
struct When {
    at: Time,
    zone: Tz,
    all_day: bool,
}

#[derive(Clone, Debug, Default)]
struct Event {
    uid: String,
    start: Option<When>,
    end: Option<Time>,
    rules: Vec<String>,
    extra: Vec<Time>,
    skipped: Vec<When>,
    /// Set on an entry that replaces one occurrence of a series.
    replaces: Option<Time>,
    cancelled: bool,
    title: String,
    location: Option<String>,
    notes: Option<String>,
    url: Option<String>,
    conference: Option<String>,
    people: Vec<Person>,
}

#[derive(Clone, Debug)]
struct Person {
    address: Option<String>,
    name: String,
    response: &'static str,
    organizer: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Calendar {
    pub name: Option<String>,
    pub color: Option<String>,
    events: Vec<Event>,
}

struct Line<'a> {
    name: String,
    params: Vec<(String, &'a str)>,
    value: &'a str,
}

impl<'a> Line<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        // Colons and semicolons inside double quotes don't count.
        let mut quoted = false;
        let mut cuts = vec![];
        let mut colon = None;
        for (i, c) in line.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ';' if !quoted => cuts.push(i),
                ':' if !quoted => {
                    colon = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let colon = colon?;
        cuts.push(colon);
        let name = line[..cuts[0]].to_ascii_uppercase();
        let params = cuts
            .windows(2)
            .filter_map(|w| line[w[0] + 1..w[1]].split_once('='))
            .map(|(k, v)| (k.to_ascii_uppercase(), v.trim_matches('"')))
            .collect();
        Some(Self { name, params, value: &line[colon + 1..] })
    }

    fn param(&self, name: &str) -> Option<&'a str> {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| *v)
    }

    fn text(&self) -> Option<String> {
        let mut out = String::new();
        let mut chars = self.value.chars();
        while let Some(c) = chars.next() {
            match (c, c == '\\') {
                (_, true) => match chars.next() {
                    Some('n' | 'N') => out.push('\n'),
                    Some(c) => out.push(c),
                    None => {}
                },
                (c, _) => out.push(c),
            }
        }
        non_blank(&out)
    }

    fn when(&self, zones: &Zones) -> Option<When> {
        self.times(zones).next()
    }

    fn times<'b>(&'b self, zones: &'b Zones) -> impl Iterator<Item = When> + 'b {
        let zone = self.param("TZID").map_or(zones.local, |id| zones.find(id));
        // A period's start is enough here: `start/end` or `start/duration`.
        self.value.split(',').filter_map(move |v| {
            let v = v.split('/').next()?.trim();
            if let Ok(day) = NaiveDate::parse_from_str(v, "%Y%m%d") {
                return Some(When { at: midnight(zones.local, day), zone: zones.local, all_day: true });
            }
            let utc = v.ends_with('Z');
            let naive = NaiveDateTime::parse_from_str(v.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
            let zone = if utc { Tz::UTC } else { zone };
            Some(When { at: resolve(zone, naive), zone, all_day: false })
        })
    }
}

/// A time the clocks skip counts from before the change, as RFC 5545 asks.
fn resolve(zone: Tz, naive: NaiveDateTime) -> Time {
    let hour = TimeDelta::hours(1);
    zone.from_local_datetime(&naive)
        .earliest()
        .map(|t| t.to_utc())
        .or_else(|| Some(zone.from_local_datetime(&(naive - hour)).earliest()?.to_utc() + hour))
        .unwrap_or_else(|| naive.and_utc())
}

struct Zones {
    local: Tz,
    /// Names the file defines itself, with the well-known name they stand for.
    named: HashMap<String, Tz>,
}

impl Zones {
    fn find(&self, id: &str) -> Tz {
        known_zone(id).or_else(|| self.named.get(id).copied()).unwrap_or(self.local)
    }
}

/// `Europe/London`, `/vendor/20050126_1/Europe/London`, or Outlook's `GMT Standard Time`.
fn known_zone(id: &str) -> Option<Tz> {
    if let Ok(zone) = id.parse() {
        return Some(zone);
    }
    let parts: Vec<_> = id.split('/').collect();
    let tail = |n: usize| parts.len().checked_sub(n).and_then(|i| parts[i..].join("/").parse().ok());
    tail(3).or_else(|| tail(2)).or_else(|| {
        let zone: windows_timezones::WindowsTimezone = id.parse().ok()?;
        Some(zone.into())
    })
}

/// `P1DT2H30M`, `PT15M`, `P2W`.
fn duration(text: &str) -> Option<TimeDelta> {
    let mut total = 0i64;
    let mut number = 0i64;
    for c in text.trim_start_matches(['+', 'P']).chars() {
        let unit = match c {
            '0'..='9' => {
                number = number.checked_mul(10)?.checked_add(c as i64 - '0' as i64)?;
                continue;
            }
            'T' => continue,
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        number = 0;
    }
    TimeDelta::try_seconds(total)
}

impl Calendar {
    pub fn parse(text: &str, local: Tz) -> Result<Self, String> {
        let text = text.trim_start_matches('\u{feff}');
        if !text.trim_start().get(..15).is_some_and(|s| s.eq_ignore_ascii_case("BEGIN:VCALENDAR")) {
            return Err("That link doesn't lead to a calendar. Copy the link that ends in .ics.".into());
        }
        // Long lines are folded: a line that starts with a space continues the one before.
        let mut lines: Vec<String> = vec![];
        for line in text.lines() {
            match (line.strip_prefix([' ', '\t']), lines.last_mut()) {
                (Some(rest), Some(last)) => last.push_str(rest),
                _ => lines.push(line.into()),
            }
        }
        let mut zones = Zones { local, named: HashMap::new() };
        let mut zone_id = None;
        for line in lines.iter().filter_map(|l| Line::parse(l)) {
            match line.name.as_str() {
                "TZID" => zone_id = Some(line.value.to_string()),
                "X-LIC-LOCATION" => {
                    if let (Some(id), Some(zone)) = (zone_id.take(), known_zone(line.value)) {
                        zones.named.insert(id, zone);
                    }
                }
                _ => {}
            }
        }

        let mut calendar = Self::default();
        let mut current: Option<(Event, Option<TimeDelta>)> = None;
        // Alarms sit inside events and have their own DESCRIPTION.
        let mut nested = 0;
        for line in lines.iter().filter_map(|l| Line::parse(l)) {
            let kind = line.value.trim().to_ascii_uppercase();
            match line.name.as_str() {
                "BEGIN" if kind == "VEVENT" && current.is_none() => {
                    current = Some(Default::default());
                    nested = 0;
                    continue;
                }
                "BEGIN" if current.is_some() => nested += 1,
                "END" if nested > 0 => nested -= 1,
                "END" if kind == "VEVENT" => {
                    if let Some((mut event, length)) = current.take() {
                        if let Some(start) = event.start {
                            let whole_day = TimeDelta::days(if start.all_day { 1 } else { 0 });
                            event.end = event.end.or(start.at.checked_add_signed(length.unwrap_or(whole_day)));
                            calendar.events.push(event);
                        }
                    }
                    continue;
                }
                _ => {}
            }
            let Some((event, length)) = &mut current else {
                match line.name.as_str() {
                    "X-WR-CALNAME" => calendar.name = line.text(),
                    "X-APPLE-CALENDAR-COLOR" | "COLOR" => calendar.color = hex_color(line.value),
                    _ => {}
                }
                continue;
            };
            if nested > 0 {
                continue;
            }
            match line.name.as_str() {
                "UID" => event.uid = line.value.trim().into(),
                "DTSTART" => event.start = line.when(&zones),
                "DTEND" => event.end = line.when(&zones).map(|w| w.at),
                "DURATION" => *length = duration(line.value.trim()),
                "RRULE" => event.rules.push(line.value.trim().into()),
                "RDATE" => event.extra.extend(line.times(&zones).map(|w| w.at)),
                "EXDATE" => event.skipped.extend(line.times(&zones)),
                "RECURRENCE-ID" => event.replaces = line.when(&zones).map(|w| w.at),
                "STATUS" => event.cancelled = kind == "CANCELLED",
                "SUMMARY" => event.title = line.text().unwrap_or_default(),
                "LOCATION" => event.location = line.text(),
                "DESCRIPTION" => event.notes = line.text(),
                "URL" => event.url = line.text(),
                "X-GOOGLE-CONFERENCE" | "CONFERENCE" | "X-MICROSOFT-SKYPETEAMSMEETINGURL" => {
                    event.conference = event.conference.take().or(line.text());
                }
                "ORGANIZER" | "ATTENDEE" => event.add_person(&line),
                _ => {}
            }
        }
        Ok(calendar)
    }

    /// The occurrences that touch `from..to`. `account` is the address of the person whose calendar it is.
    pub fn meetings(&self, id: &str, name: &str, color: &str, account: Option<&str>, from: Time, to: Time) -> Vec<Meeting> {
        self.occurrences(from, to)
            .into_iter()
            .map(|(event, start, end)| Meeting {
                id: occurrence_id(id, event, start),
                title: if event.title.is_empty() { "Untitled event".into() } else { event.title.clone() },
                start,
                end,
                all_day: event.start.is_some_and(|s| s.all_day),
                declined: account.is_some_and(|me| event.people.iter().any(|p| p.is(me) && p.response == "declined")),
                calendar_id: id.into(),
                calendar_name: name.into(),
                color: color.into(),
                link: event.link(account),
            })
            .collect()
    }

    pub fn details(&self, id: &str, meeting: &Meeting) -> Option<Details> {
        let (event, ..) = self
            .occurrences(meeting.start, meeting.end.max(meeting.start + TimeDelta::seconds(1)))
            .into_iter()
            .find(|(e, start, _)| occurrence_id(id, e, *start) == meeting.id)?;
        let mut people: Vec<&Person> = vec![];
        // The organizer is often listed as an attendee too, and only that entry has the reply.
        for p in &event.people {
            let same = |q: &&Person| q.address.is_some() && q.address == p.address;
            if p.organizer && event.people.iter().any(|q| !q.organizer && same(&q)) {
                continue;
            }
            people.push(p);
        }
        let host = event.people.iter().find(|p| p.organizer).and_then(|p| p.address.clone());
        let mut attendees: Vec<Attendee> = people
            .into_iter()
            .map(|p| Attendee {
                name: p.name.clone(),
                response: p.response,
                organizer: p.organizer || (host.is_some() && p.address == host),
            })
            .collect();
        attendees.sort_by_key(|a| !a.organizer);
        Some(Details {
            location: event.location.clone(),
            notes: event.notes.as_deref().and_then(plain_text),
            attendees,
        })
    }

    fn occurrences(&self, from: Time, to: Time) -> Vec<(&Event, Time, Time)> {
        // Replaced occurrences leave their series and are listed by the entry that replaces them.
        let replaced: HashSet<(&str, Time)> =
            self.events.iter().filter_map(|e| Some((e.uid.as_str(), e.replaces?))).collect();
        let mut out = vec![];
        for event in self.events.iter().filter(|e| !e.cancelled) {
            let (Some(start), Some(end)) = (event.start, event.end) else { continue };
            let length = (end - start.at).max(TimeDelta::zero());
            for at in event.starts(start, from - length, to) {
                let gone = event.replaces.is_none() && replaced.contains(&(event.uid.as_str(), at));
                let until = at + length;
                // An event without a length still counts while it starts inside the window.
                if !gone && at < to && (until > from || at >= from) {
                    out.push((event, at, until));
                }
            }
        }
        out
    }
}

fn occurrence_id(calendar: &str, event: &Event, start: Time) -> String {
    format!("{calendar}/{}@{}", event.uid, start.timestamp())
}

fn hex_color(text: &str) -> Option<String> {
    let hex = text.trim().strip_prefix('#')?.get(..6)?;
    hex.chars().all(|c| c.is_ascii_hexdigit()).then(|| format!("#{hex}"))
}

impl Event {
    fn starts(&self, start: When, from: Time, to: Time) -> Vec<Time> {
        let mut out = vec![start.at];
        if self.replaces.is_none() {
            out.extend(&self.extra);
            for rule in &self.rules {
                out.extend(repeat(rule, start, from, to).unwrap_or_default());
            }
        }
        let day = |t: Time, zone: Tz| t.with_timezone(&zone).date_naive();
        out.retain(|t| {
            !self.skipped.iter().any(|s| {
                s.at == *t || (s.all_day && day(s.at, s.zone) == day(*t, if start.all_day { s.zone } else { start.zone }))
            })
        });
        out.sort();
        out.dedup();
        out
    }

    fn link(&self, account: Option<&str>) -> Option<MeetingLink> {
        let fields =
            [self.conference.as_deref(), self.url.as_deref(), self.location.as_deref(), self.notes.as_deref()];
        MeetingLink::detect(&fields, account)
    }

    fn add_person(&mut self, line: &Line) {
        let address = mail_address(line.value.trim());
        let name = line.param("CN").and_then(non_blank).or_else(|| address.clone());
        let Some(name) = name else { return };
        if line.param("CUTYPE").is_some_and(|t| t.eq_ignore_ascii_case("RESOURCE") || t.eq_ignore_ascii_case("ROOM")) {
            return;
        }
        let response = match line.param("PARTSTAT").unwrap_or_default().to_ascii_uppercase().as_str() {
            "ACCEPTED" => "accepted",
            "TENTATIVE" => "tentative",
            "DECLINED" => "declined",
            _ => "pending",
        };
        self.people.push(Person { address, name, response, organizer: line.name == "ORGANIZER" });
    }
}

impl Person {
    fn is(&self, address: &str) -> bool {
        self.address.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(address))
    }
}

/// The starts that a repeat rule gives in `from..=to`. `None` for a rule that can't be read.
fn repeat(rule: &str, start: When, from: Time, to: Time) -> Option<Vec<Time>> {
    let upper = rule.to_ascii_uppercase();
    // No meeting repeats every second, and a hostile feed could use it to keep the app busy.
    if upper.contains("FREQ=SECONDLY") || upper.contains("FREQ=MINUTELY") {
        return None;
    }
    // Feeds often write UNTIL as a date or in local time, which the rule parser refuses.
    let parts: Vec<String> = upper
        .split(';')
        .filter(|p| !p.is_empty())
        .map(|part| match part.strip_prefix("UNTIL=") {
            Some(until) => {
                let day = NaiveDate::parse_from_str(until, "%Y%m%d").ok().and_then(|d| d.and_hms_opt(23, 59, 59));
                let time = day.or_else(|| NaiveDateTime::parse_from_str(until, "%Y%m%dT%H%M%S").ok());
                match time {
                    Some(t) => format!("UNTIL={}", resolve(start.zone, t).format("%Y%m%dT%H%M%SZ")),
                    None => part.into(),
                }
            }
            None => part.into(),
        })
        .collect();
    let first = start.at.with_timezone(&rrule::Tz::Tz(start.zone));
    let rule: RRule<Unvalidated> = parts.join(";").parse().ok()?;
    let tz = rrule::Tz::Tz(Tz::UTC);
    let set = RRuleSet::new(first)
        .rrule(rule.validate(first).ok()?)
        .after(from.with_timezone(&tz))
        .before(to.with_timezone(&tz));
    Some(set.all(2000).dates.into_iter().map(|d| d.to_utc()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(text: &str) -> Time {
        text.parse().unwrap()
    }
    fn wrap(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nX-WR-CALNAME:Work\r\n{}\r\nEND:VCALENDAR\r\n", body.trim().replace('\n', "\r\n"))
    }
    fn list(body: &str, from: &str, to: &str) -> Vec<(String, String)> {
        let cal = Calendar::parse(&wrap(body), Tz::Europe__Lisbon).unwrap();
        let mut all = cal.meetings("c", "Work", "", Some("me@x.com"), t(from), t(to));
        all.sort_by_key(|m| m.start);
        all.iter().map(|m| (m.title.clone(), m.start.format("%m-%dT%H:%M").to_string())).collect()
    }
    fn starts(body: &str, from: &str, to: &str) -> Vec<String> {
        list(body, from, to).into_iter().map(|(_, s)| s).collect()
    }

    #[test]
    fn a_series_keeps_its_local_time_when_the_clocks_change() {
        let body = "BEGIN:VEVENT\nUID:a\nSUMMARY:Standup\nDTSTART;TZID=Europe/London:20261019T090000\nDTEND;TZID=Europe/London:20261019T091500\nRRULE:FREQ=WEEKLY;BYDAY=MO\nEND:VEVENT";
        assert_eq!(starts(body, "2026-10-19T00:00:00Z", "2026-11-03T00:00:00Z"), ["10-19T08:00", "10-26T09:00", "11-02T09:00"]);
    }

    #[test]
    fn moved_cancelled_and_skipped_occurrences() {
        let body = "BEGIN:VEVENT\nUID:a\nSUMMARY:Daily\nDTSTART:20260601T100000Z\nDURATION:PT30M\nRRULE:FREQ=DAILY;UNTIL=20260606\nEXDATE:20260602T100000Z\nEXDATE;VALUE=DATE:20260603\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20260604T100000Z\nSUMMARY:Moved\nDTSTART:20260604T150000Z\nDTEND:20260604T153000Z\nEND:VEVENT\n\
            BEGIN:VEVENT\nUID:a\nRECURRENCE-ID:20260605T100000Z\nSTATUS:CANCELLED\nDTSTART:20260605T100000Z\nEND:VEVENT";
        let got = list(body, "2026-06-01T00:00:00Z", "2026-06-10T00:00:00Z");
        let want = [("Daily", "06-01T10:00"), ("Moved", "06-04T15:00"), ("Daily", "06-06T10:00")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        // An occurrence moved into the window from outside it still shows.
        assert_eq!(list(body, "2026-06-04T14:00:00Z", "2026-06-04T16:00:00Z").len(), 1);
    }

    #[test]
    fn zones_by_every_name() {
        for id in ["Europe/Paris", "\"/citadel.org/20210210_1/Europe/Paris\"", "Romance Standard Time"] {
            let body = format!("BEGIN:VEVENT\nUID:a\nDTSTART;TZID={id}:20260115T100000\nDTEND;TZID={id}:20260115T110000\nEND:VEVENT");
            assert_eq!(starts(&body, "2026-01-15T00:00:00Z", "2026-01-16T00:00:00Z"), ["01-15T09:00"], "{id}");
        }
        let custom = "BEGIN:VTIMEZONE\nTZID:Mine\nX-LIC-LOCATION:Asia/Tokyo\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:a\nDTSTART;TZID=Mine:20260115T100000\nEND:VEVENT";
        assert_eq!(starts(custom, "2026-01-15T00:00:00Z", "2026-01-16T00:00:00Z"), ["01-15T01:00"]);
        // No zone at all means the PC's own.
        let floating = "BEGIN:VEVENT\nUID:a\nDTSTART:20260715T100000\nEND:VEVENT";
        assert_eq!(starts(floating, "2026-07-15T00:00:00Z", "2026-07-16T00:00:00Z"), ["07-15T09:00"]);
    }

    #[test]
    fn until_in_local_time_and_counts() {
        let body = |rule: &str| format!("BEGIN:VEVENT\nUID:a\nDTSTART;TZID=Europe/Paris:20260601T100000\nDURATION:PT1H\nRRULE:{rule}\nEND:VEVENT");
        let n = |rule: &str| starts(&body(rule), "2026-06-01T00:00:00Z", "2026-07-01T00:00:00Z").len();
        assert_eq!(n("FREQ=DAILY;UNTIL=20260603T100000"), 3);
        assert_eq!(n("FREQ=DAILY;UNTIL=20260603T080000Z"), 3);
        assert_eq!(n("FREQ=DAILY;COUNT=4"), 4);
        // A rule that can't be read still leaves the event itself.
        assert_eq!(n("FREQ=SOMETIMES"), 1);
        assert_eq!(n("FREQ=SECONDLY"), 1);
    }

    #[test]
    fn an_old_daily_series_is_quick() {
        let body = "BEGIN:VEVENT\nUID:a\nDTSTART:20000101T100000Z\nDURATION:PT1H\nRRULE:FREQ=DAILY\nEND:VEVENT";
        let begun = std::time::Instant::now();
        assert_eq!(starts(body, "2026-06-01T00:00:00Z", "2026-06-03T00:00:00Z").len(), 2);
        assert!(begun.elapsed().as_secs() < 2, "{:?}", begun.elapsed());
    }

    #[test]
    fn all_day_running_and_folded() {
        let body = "BEGIN:VEVENT\nUID:a\nSUMMARY:Holi\n day\\, really\nDTSTART;VALUE=DATE:20260601\nEND:VEVENT\nBEGIN:VEVENT\nUID:b\nSUMMARY:Night\nDTSTART:20260531T220000Z\nDTEND:20260601T020000Z\nBEGIN:VALARM\nDESCRIPTION:no\nEND:VALARM\nEND:VEVENT";
        let cal = Calendar::parse(&wrap(body), Tz::UTC).unwrap();
        let all = cal.meetings("c", "Work", "", None, t("2026-06-01T00:00:00Z"), t("2026-06-02T00:00:00Z"));
        assert_eq!(all[0].title, "Holiday, really");
        assert!(all[0].all_day && all[0].end == t("2026-06-02T00:00:00Z"));
        assert_eq!(all[1].title, "Night");
        assert_eq!(cal.details("c", &all[1]).unwrap().notes, None);
        assert_eq!(cal.name.as_deref(), Some("Work"));
    }

    #[test]
    fn people_and_links() {
        let body = "BEGIN:VEVENT\nUID:a\nSUMMARY:Review\nDTSTART:20260601T100000Z\nDTEND:20260601T110000Z\n\
            ORGANIZER;CN=\"Ana; Boss\":mailto:ana@x.com\nATTENDEE;CN=Ben;PARTSTAT=TENTATIVE:mailto:ben@x.com\n\
            ATTENDEE;CN=Me;PARTSTAT=DECLINED:mailto:ME@x.com\nATTENDEE;PARTSTAT=ACCEPTED;CN=Ana:mailto:ana@x.com\n\
            DESCRIPTION:<p>Bring numbers</p>\nLOCATION:Room 4\nX-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\nEND:VEVENT";
        let cal = Calendar::parse(&wrap(body), Tz::UTC).unwrap();
        let m = &cal.meetings("c", "Work", "", Some("me@x.com"), t("2026-06-01T00:00:00Z"), t("2026-06-02T00:00:00Z"))[0];
        assert!(m.declined);
        assert_eq!(m.link.as_ref().unwrap().text, "https://meet.google.com/abc-defg-hij");
        let d = cal.details("c", m).unwrap();
        assert_eq!((d.location.as_deref(), d.notes.as_deref()), (Some("Room 4"), Some("Bring numbers")));
        let people: Vec<_> = d.attendees.iter().map(|a| (a.name.as_str(), a.response, a.organizer)).collect();
        assert_eq!(people, [("Ana", "accepted", true), ("Ben", "tentative", false), ("Me", "declined", false)]);
    }

    #[test]
    fn bad_input_never_panics() {
        assert!(Calendar::parse("<!doctype html><title>Sign in</title>", Tz::UTC).is_err());
        assert!(Calendar::parse("", Tz::UTC).is_err());
        assert!(Calendar::parse("ééééééééé", Tz::UTC).is_err());
        let odd = "BEGIN:VEVENT\nDTSTART:99999999T999999Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:x\nDTSTART:20260601T100000Z\nDURATION:P999999999999W\nRRULE:\nATTENDEE:\n;:\n\"\nEND:VEVENT\nEND:VEVENT\nBEGIN:VEVENT";
        let cal = Calendar::parse(&wrap(odd), Tz::UTC).unwrap();
        cal.meetings("c", "", "", None, t("2026-06-01T00:00:00Z"), t("2026-06-02T00:00:00Z"));
    }
}
