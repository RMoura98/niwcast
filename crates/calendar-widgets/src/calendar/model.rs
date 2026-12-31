//! Which meetings count, which one is due, and the words for it. Every clock read is passed in.
//! Ported from Tinycast (AGPL-3.0), Tinycast/Features/Calendar/Model: UpcomingWindow, AutoJoinPolicy,
//! MenuBarSummary, MeetingDay, MeetingSpan, EventDraft and MeetingDetails.
use super::link::MeetingLink;
use chrono::{DateTime, Datelike, Days, NaiveTime, TimeDelta, TimeZone, Utc};
use chrono_tz::Tz;
use niwcast_feature::{lang, tr};
use serde::Serialize;
use std::collections::HashSet;

pub type Time = DateTime<Utc>;

/// One occurrence of an event.
#[derive(Clone, Debug, PartialEq)]
pub struct Meeting {
    /// Unique per occurrence: every occurrence of a series has the same UID.
    pub id: String,
    pub title: String,
    pub start: Time,
    pub end: Time,
    pub all_day: bool,
    pub declined: bool,
    pub calendar_id: String,
    pub calendar_name: String,
    pub color: String,
    pub link: Option<MeetingLink>,
}

impl Meeting {
    pub fn in_progress(&self, now: Time) -> bool {
        self.start <= now && now < self.end
    }
}

fn minutes(n: i64) -> TimeDelta {
    TimeDelta::try_minutes(n).unwrap_or_default()
}

/// The one place that says which events count, so no two surfaces can disagree.
pub fn agenda(events: &[Meeting], now: Time) -> Vec<&Meeting> {
    let mut list: Vec<_> = events.iter().filter(|e| !e.all_day && !e.declined && e.end > now).collect();
    list.sort_by_key(|e| e.start);
    list
}

/// The meeting to put on the card. The grace period never outlives the meeting.
pub fn carded(events: &[Meeting], now: Time, lead: i64) -> Option<&Meeting> {
    let lead = minutes(lead);
    agenda(events, now)
        .into_iter()
        .find(|e| e.link.is_some() && now >= e.start - lead && now < (e.start + lead).min(e.end))
}

/// The card first, so the hotkey joins what is on screen. Then a running one, then the next.
pub fn joinable(events: &[Meeting], now: Time, lead: i64) -> Option<&Meeting> {
    carded(events, now, lead).or_else(|| {
        let linked: Vec<_> = agenda(events, now).into_iter().filter(|e| e.link.is_some()).collect();
        let running = linked.iter().find(|e| e.in_progress(now));
        running.or_else(|| linked.iter().find(|e| e.start > now)).copied()
    })
}

/// Which meeting should open by itself. `armed` is when auto join was switched on, so turning it on
/// during a call doesn't pull the person into that call.
pub fn auto_join<'a>(
    events: &'a [Meeting],
    now: Time,
    lead: i64,
    armed: Time,
    named_only: bool,
    joined: &HashSet<String>,
) -> Option<&'a Meeting> {
    use super::link::Provider::Generic;
    // Filtered before the pick, so a bare link can't hide a call that starts beside it.
    let bare = |e: &Meeting| e.link.as_ref().is_some_and(|l| l.provider == Generic);
    let lead_time = minutes(lead);
    let pick = agenda(events, now).into_iter().find(|e| {
        e.link.is_some() && !(named_only && bare(e)) && now >= e.start - lead_time && now < (e.start + lead_time).min(e.end)
    })?;
    (pick.start >= armed && now >= pick.start && !joined.contains(&pick.id)).then_some(pick)
}

/// What the tray icon carries.
#[derive(Clone, Copy, Debug)]
pub struct TrayRule {
    /// `None` keeps the next event up for the rest of today.
    pub lead: Option<i64>,
    pub linked_only: bool,
    /// Minutes after the start. `None` keeps a running event until it ends.
    pub hide_after: Option<i64>,
}

/// A meeting just after midnight shows as it nears, but doesn't hold today's icon for hours.
const NEXT_DAY_GRACE: i64 = 30;

pub fn tray_event<'a>(
    events: &'a [Meeting],
    now: Time,
    tz: Tz,
    rule: TrayRule,
    dismissed: &HashSet<String>,
) -> Option<&'a Meeting> {
    agenda(events, now).into_iter().find(|e| {
        let near = match rule.lead {
            Some(lead) => now >= e.start - minutes(lead),
            None => same_day(e.start, now, tz) || e.start <= now + minutes(NEXT_DAY_GRACE),
        };
        let hides = rule.hide_after.map_or(e.end, |m| (e.start + minutes(m)).min(e.end));
        !dismissed.contains(&e.id) && (!rule.linked_only || e.link.is_some()) && near && now < hides
    })
}

/// A hard limit is the only thing that bounds a tooltip or a menu.
pub fn short_title(title: &str) -> String {
    const CAP: usize = 24;
    if title.chars().count() <= CAP {
        return title.into();
    }
    let cut: String = title.chars().take(CAP - 1).collect();
    format!("{}…", cut.trim_end())
}

pub fn same_day(a: Time, b: Time, tz: Tz) -> bool {
    a.with_timezone(&tz).date_naive() == b.with_timezone(&tz).date_naive()
}

fn duration(delta: TimeDelta, up: bool) -> String {
    let seconds = delta.num_milliseconds() as f64 / 60_000.0;
    let minutes = (if up { seconds.ceil() } else { seconds.floor() }).max(1.0);
    if minutes > 60.0 {
        tr!("{0} hr", (minutes / 60.0).round().max(1.0))
    } else {
        tr!("{0} min", minutes)
    }
}

pub fn countdown(start: Time, now: Time) -> String {
    if start > now {
        tr!("in {0}", duration(start - now, true))
    } else {
        tr!("Now")
    }
}

/// Names the time left once a meeting has run for five minutes.
pub fn tray_countdown(e: &Meeting, now: Time) -> String {
    if now >= e.start + minutes(5) && now < e.end {
        tr!("{0} left", duration(e.end - now, false))
    } else {
        countdown(e.start, now)
    }
}

/// A countdown until midnight, then the date, so tomorrow never passes for today.
pub fn row_pill(e: &Meeting, now: Time, tz: Tz) -> Option<String> {
    if e.in_progress(now) {
        return Some(tr!("Now"));
    }
    if e.start <= now {
        return None;
    }
    if e.start - now <= minutes(60) || same_day(e.start, now, tz) {
        return Some(countdown(e.start, now));
    }
    let day = e.start.with_timezone(&tz);
    Some(format!("{}, {}", lang::weekday(day.weekday().num_days_from_monday(), false), lang::date(day.month(), day.day())))
}

/// `Today, Oct 2`, `Tomorrow, Oct 3`, then `Monday, Oct 5`. Still running from yesterday is today.
pub fn day_title(start: Time, now: Time, tz: Tz) -> String {
    let today = now.with_timezone(&tz).date_naive();
    let day = start.with_timezone(&tz).date_naive().max(today);
    let date = lang::date(day.month(), day.day());
    match (day - today).num_days() {
        0 => format!("{}, {date}", tr!("Today")),
        1 => format!("{}, {date}", tr!("Tomorrow")),
        _ => format!("{}, {date}", lang::weekday(day.weekday().num_days_from_monday(), true)),
    }
}

pub fn midnight(tz: Tz, day: chrono::NaiveDate) -> Time {
    let start = day.and_time(NaiveTime::MIN);
    // Some zones skip midnight when the clocks change.
    (0..4)
        .find_map(|h| tz.from_local_datetime(&(start + TimeDelta::try_hours(h)?)).earliest())
        .map_or_else(|| start.and_utc(), |t| t.to_utc())
}

/// Midnight today to midnight after `days` days.
pub fn span(now: Time, days: u64, tz: Tz) -> (Time, Time) {
    let today = now.with_timezone(&tz).date_naive();
    (midnight(tz, today), midnight(tz, today.checked_add_days(Days::new(days)).unwrap_or(today)))
}

pub fn nothing_scheduled(days: u64) -> &'static str {
    match days {
        1 => "Nothing scheduled today",
        2 => "Nothing scheduled today or tomorrow",
        _ => "Nothing scheduled in the next 7 days",
    }
}

pub fn clock(time: Time, tz: Tz, h24: bool) -> String {
    time.with_timezone(&tz).format(if h24 { "%H:%M" } else { "%-I:%M %p" }).to_string()
}

pub fn time_range(e: &Meeting, tz: Tz, h24: bool) -> String {
    format!("{} – {}", clock(e.start, tz, h24), clock(e.end, tz, h24))
}

/// The title, start and end of a new event, or what is still missing.
pub fn new_event(title: &str, now: Time, offset: i64, length: i64) -> Result<(&str, Time, Time), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("Type a title for the event first.".into());
    }
    if ![0, 15, 30, 60].contains(&offset) || ![15, 30, 45, 60].contains(&length) {
        return Err("Pick a start and a length from the list.".into());
    }
    let start = now + minutes(offset);
    Ok((title, start, start + minutes(length)))
}

/// The address of a calendar site's own new-event page, filled in. Nothing is saved until the person does so there.
pub fn new_event_url(service: &str, title: &str, now: Time, offset: i64, length: i64) -> Result<String, String> {
    let (title, start, end) = new_event(title, now, offset, length)?;
    let page = match service {
        "outlook" => "https://outlook.live.com/calendar/0/deeplink/compose",
        "office" => "https://outlook.office.com/calendar/0/deeplink/compose",
        _ => "https://calendar.google.com/calendar/render",
    };
    let mut url = url::Url::parse(page).map_err(|e| e.to_string())?;
    if service == "outlook" || service == "office" {
        let iso = "%Y-%m-%dT%H:%M:%SZ";
        url.query_pairs_mut()
            .append_pair("path", "/calendar/action/compose")
            .append_pair("rru", "addevent")
            .append_pair("subject", title)
            .append_pair("startdt", &start.format(iso).to_string())
            .append_pair("enddt", &end.format(iso).to_string());
    } else {
        let iso = "%Y%m%dT%H%M%SZ";
        url.query_pairs_mut()
            .append_pair("action", "TEMPLATE")
            .append_pair("text", title)
            .append_pair("dates", &format!("{}/{}", start.format(iso), end.format(iso)));
    }
    Ok(url.into())
}

/// The calendar site's page for that day, for a feed from a service that has one.
pub fn day_url(feed: &str, account: Option<&str>, start: Time, tz: Tz) -> Option<String> {
    let host = url::Url::parse(feed).ok()?.host_str()?.to_lowercase();
    let day = start.with_timezone(&tz);
    let date = format!("{}/{}/{}", day.year(), day.month(), day.day());
    if host == "calendar.google.com" {
        let mut url = url::Url::parse(&format!("https://calendar.google.com/calendar/r/day/{date}")).ok()?;
        if let Some(account) = account {
            url.query_pairs_mut().append_pair("authuser", account);
        }
        Some(url.into())
    } else if host == "outlook.live.com" {
        Some(format!("https://outlook.live.com/calendar/0/view/day/{date}"))
    } else if host.ends_with("office365.com") || host.ends_with("office.com") {
        Some(format!("https://outlook.office.com/calendar/view/day/{date}"))
    } else if host.ends_with("icloud.com") {
        Some("https://www.icloud.com/calendar/".into())
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attendee {
    pub name: String,
    /// `accepted`, `tentative`, `declined` or `pending`.
    pub response: &'static str,
    pub organizer: bool,
}

/// Read only when the details page opens.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub location: Option<String>,
    pub notes: Option<String>,
    pub attendees: Vec<Attendee>,
}

/// Some servers store a description as HTML. This gives its text, and leaves plain text untouched.
pub fn plain_text(notes: &str) -> Option<String> {
    let mut out = String::new();
    let mut html = false;
    let mut rest = notes;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let tag = rest.find('>').map(|close| &rest[..=close]);
        let name: String = tag
            .unwrap_or_default()
            .trim_start_matches(['<', '/'])
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase();
        const KNOWN: &[&str] = &["a", "b", "i", "u", "p", "br", "div", "span", "strong", "em", "ul", "ol", "li"];
        let after = tag.and_then(|t| t.trim_start_matches(['<', '/']).chars().nth(name.len()));
        match tag {
            Some(tag) if KNOWN.contains(&name.as_str()) && after.is_some_and(|c| " >/\n\t".contains(c)) => {
                html = true;
                let closing = tag.starts_with("</");
                match name.as_str() {
                    "br" => out.push('\n'),
                    "p" | "div" | "li" if closing => out.push('\n'),
                    "li" => out.push_str("• "),
                    _ => {}
                }
                rest = &rest[tag.len()..];
            }
            _ => {
                out.push('<');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    if html {
        for (from, to) in
            [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")]
        {
            out = out.replace(from, to);
        }
        while out.contains("\n\n\n") {
            out = out.replace("\n\n\n", "\n\n");
        }
    }
    non_blank(&out)
}

pub fn non_blank(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: i64) -> Time {
        DateTime::from_timestamp(978_307_200 + minute * 60, 0).unwrap()
    }
    fn date(text: &str) -> Time {
        text.parse().unwrap()
    }
    fn secs(n: i64) -> TimeDelta {
        TimeDelta::try_seconds(n).unwrap()
    }
    fn starting(id: &str, start: Time, length: i64) -> Meeting {
        Meeting {
            id: id.into(),
            title: id.into(),
            start,
            end: start + minutes(length),
            all_day: false,
            declined: false,
            calendar_id: "c".into(),
            calendar_name: "Work".into(),
            color: String::new(),
            link: MeetingLink::detect(&[Some("https://example.com/x")], None),
        }
    }
    fn event(id: &str, start: i64, length: i64) -> Meeting {
        starting(id, at(start), length)
    }
    fn id(e: Option<&Meeting>) -> Option<&str> {
        e.map(|e| e.id.as_str())
    }
    fn set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_agenda_is_timed_accepted_and_in_order() {
        let mut events = [event("late", 60, 30), event("early", 0, 30), event("all", 30, 30), event("no", 30, 30)];
        events[2].all_day = true;
        events[3].declined = true;
        let ids = |now| agenda(&events, now).iter().map(|e| e.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(at(0)), ["early", "late"]);
        assert_eq!(ids(at(30)), ["late"]);
    }

    #[test]
    fn the_card_window() {
        let long = [event("m", 60, 30)];
        let brief = [event("m", 60, 3)];
        for (offset, shown) in [(-300, true), (-301, false), (299, true), (300, false)] {
            assert_eq!(carded(&long, at(60) + secs(offset), 5).is_some(), shown, "{offset}");
        }
        for (offset, shown) in [(179, true), (180, false)] {
            assert_eq!(carded(&brief, at(60) + secs(offset), 5).is_some(), shown, "{offset}");
        }
        let mut bare = event("m", 60, 30);
        bare.link = None;
        assert!(carded(&[bare], at(60), 5).is_none());
    }

    #[test]
    fn the_hotkey_joins_wider_than_the_card() {
        let (running, next) = (event("running", 0, 60), event("next", 120, 30));
        let now = at(30);
        assert_eq!(id(joinable(&[running.clone()], now, 5)), Some("running"));
        assert_eq!(id(joinable(&[next.clone()], now, 5)), Some("next"));
        assert_eq!(id(joinable(&[running, next], at(118), 5)), Some("next"));
        assert_eq!(id(joinable(&[event("past", -120, 30)], now, 5)), None);
    }

    #[test]
    fn auto_join_fires_once_and_only_after_arming() {
        let events = [event("m", 60, 30)];
        for (offset, joined, fired) in
            [(-60, vec![], false), (0, vec![], true), (0, vec!["m"], false), (299, vec![], true), (300, vec![], false)]
        {
            let hit = auto_join(&events, at(60) + secs(offset), 5, at(0), false, &set(&joined));
            assert_eq!(hit.is_some(), fired, "{offset}");
        }
        assert!(auto_join(&events, at(61), 5, at(61), false, &set(&[])).is_none());
        let mut call = event("call", 60, 30);
        call.link = MeetingLink::detect(&[Some("https://zoom.us/j/8901234567")], None);
        let both = [event("earlier", 58, 30), call];
        assert_eq!(id(auto_join(&both, at(60), 5, at(0), true, &set(&[]))), Some("call"));
    }

    #[test]
    fn the_tray_event() {
        let tz = Tz::UTC;
        let rule = TrayRule { lead: Some(5), linked_only: false, hide_after: Some(0) };
        let one = [event("m", 60, 30)];
        for (offset, shown) in [(-300, true), (-301, false), (-1, true), (0, false)] {
            assert_eq!(tray_event(&one, at(60) + secs(offset), tz, rule, &set(&[])).is_some(), shown, "{offset}");
        }
        let two = [event("m", 60, 30), event("next", 62, 30)];
        assert_eq!(id(tray_event(&two, at(60), tz, rule, &set(&[]))), Some("next"));
        assert_eq!(id(tray_event(&two, at(59), tz, rule, &set(&["m"]))), Some("next"));
        assert_eq!(id(tray_event(&one, at(60), tz, TrayRule { hide_after: None, ..rule }, &set(&[]))), Some("m"));
        let today = TrayRule { lead: None, ..rule };
        let midnight = [starting("m", date("2026-08-24T00:00:00Z"), 30)];
        assert!(tray_event(&midnight, date("2026-08-23T23:30:00Z"), tz, today, &set(&[])).is_some());
        assert!(tray_event(&midnight, date("2026-08-23T23:29:00Z"), tz, today, &set(&[])).is_none());
    }

    #[test]
    fn countdowns() {
        let start = at(600);
        for (offset, text) in
            [(-240, "in 4 min"), (-60, "in 1 min"), (-1, "in 1 min"), (0, "Now"), (301, "Now"), (-619 * 60, "in 10 hr")]
        {
            assert_eq!(countdown(start, start + secs(offset)), text);
        }
        let e = event("m", 60, 30);
        assert_eq!(tray_countdown(&e, at(60) + secs(299)), "Now");
        assert_eq!(tray_countdown(&e, at(60) + secs(301)), "24 min left");
    }

    #[test]
    fn row_pills() {
        let start = date("2026-09-23T17:00:00Z");
        let e = starting("m", start, 30);
        for (offset, text) in [
            (-60, Some("in 60 min")),
            (-180, Some("in 3 hr")),
            (-18 * 60, Some("Wed, Sep 23")),
            (29, Some("Now")),
            (30, None),
        ] {
            assert_eq!(row_pill(&e, start + minutes(offset), Tz::UTC).as_deref(), text);
        }
        let late = date("2026-09-23T23:30:00Z");
        assert_eq!(row_pill(&starting("m", late + minutes(40), 30), late, Tz::UTC).unwrap(), "in 40 min");
    }

    #[test]
    fn days() {
        let now = date("2026-08-23T22:00:00Z");
        for (hours, title) in
            [(1, "Today, Aug 23"), (-24, "Today, Aug 23"), (2, "Tomorrow, Aug 24"), (48, "Tuesday, Aug 25")]
        {
            assert_eq!(day_title(now + minutes(hours * 60), now, Tz::UTC), title);
        }
        assert_eq!(span(now, 7, Tz::UTC), (date("2026-08-23T00:00:00Z"), date("2026-08-30T00:00:00Z")));
        // The clocks go back that night, so the day is 25 hours long.
        let (start, end) = span(date("2026-10-25T12:00:00Z"), 1, Tz::Europe__Lisbon);
        assert_eq!((end - start).num_hours(), 25);
        // Midnight doesn't exist here on this date.
        assert_eq!(midnight(Tz::Africa__Cairo, "2026-04-24".parse().unwrap()), date("2026-04-23T22:00:00Z"));
    }

    #[test]
    fn titles_are_capped() {
        assert_eq!(short_title("Standup"), "Standup");
        assert_eq!(short_title(&"é".repeat(30)).chars().count(), 24);
    }

    #[test]
    fn notes_read_as_text() {
        for (notes, text) in [
            ("  Agenda\n\nBring numbers  ", Some("Agenda\n\nBring numbers")),
            (" \n ", None),
            ("Join <https://teams.microsoft.com/l/x/1> now", Some("Join <https://teams.microsoft.com/l/x/1> now")),
            ("a < b and c > d", Some("a < b and c > d")),
            ("<b>Agenda</b><br>Q&amp;A<br/><br><br>Wrap&nbsp;up", Some("Agenda\nQ&A\n\nWrap up")),
            ("<ul><li>One</li><li>Two</li></ul>", Some("• One\n• Two")),
            ("<p>See <a href=\"https://example.com\">https://example.com</a></p>", Some("See https://example.com")),
            ("&amp;lt;b&amp;gt; <br>", Some("&lt;b&gt;")),
        ] {
            assert_eq!(plain_text(notes).as_deref(), text, "{notes}");
        }
    }

    #[test]
    fn new_events() {
        let now = date("2026-12-30T20:00:00Z");
        assert_eq!(
            new_event_url("google", "  Réunion & co ", now, 15, 45).unwrap(),
            "https://calendar.google.com/calendar/render?action=TEMPLATE&text=R%C3%A9union+%26+co&dates=20261230T201500Z%2F20261230T210000Z"
        );
        assert!(new_event_url("outlook", "A", now, 0, 30).unwrap().contains("startdt=2026-12-30T20%3A00%3A00Z"));
        assert!(new_event_url("google", " ", now, 0, 30).is_err());
        assert!(new_event_url("google", "A", now, 7, 30).is_err());
    }

    #[test]
    fn day_pages() {
        let start = date("2026-12-30T23:30:00Z");
        let google = "https://calendar.google.com/calendar/ical/a%40b.c/private-x/basic.ics";
        assert_eq!(
            day_url(google, Some("a@b.c"), start, Tz::Europe__Paris).unwrap(),
            "https://calendar.google.com/calendar/r/day/2026/12/31?authuser=a%40b.c"
        );
        assert_eq!(day_url("https://example.com/a.ics", None, start, Tz::UTC), None);
    }
}
