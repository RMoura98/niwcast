//! Ported from Tinycast: CalculatorEngine/Dates/{CalcTimeZone,CalcZoneSchedule}.swift. The names
//! of places are in `data/zones.txt`; the zones themselves come with `jiff`.

use super::clock::{add, days_between, set_clock, weekday_name, day_and_month, Calendar, Unit};
use super::{dates, Answer, CalcResult};
use jiff::tz::{Offset, TimeZone};
use jiff::ZonedDateTime as Zoned;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

struct Places {
    zones: HashMap<String, &'static str>,
    /// The final word of every name of several words, so `in new york` still reaches it.
    tails: HashSet<String>,
}

static PLACES: LazyLock<Places> = LazyLock::new(|| {
    let mut sections: HashMap<&str, HashMap<String, &'static str>> = HashMap::new();
    let mut section = "";
    for line in include_str!("../../data/zones.txt").lines() {
        if let Some((zone, names)) = line.split_once('|') {
            sections.entry(section).or_default().extend(names.split(',').map(|n| (n.to_owned(), zone)));
        } else if let Some((_, city)) = line.rsplit_once('/') {
            sections.entry(section).or_default().insert(city.replace('_', " ").to_lowercase(), line);
        } else {
            section = line;
        }
    }
    // A curated alias outranks a city, and a city outranks a country sharing its spelling.
    let mut zones = HashMap::new();
    for section in ["countries", "cities", "aliases"] {
        zones.extend(sections.remove(section).unwrap_or_default());
    }
    let tails = zones.keys().filter_map(|name| Some(name.rsplit_once(' ')?.1.to_owned())).collect();
    Places { zones, tails }
});

/// `são paulo` and `zürich` are how the cities are spelled; the zone names carry no accents.
fn folded(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).collect()
}

fn zone<S: AsRef<str>>(words: &[S]) -> Option<TimeZone> {
    let phrase = folded(&words.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(" "));
    match PLACES.zones.get(&phrase) {
        Some(name) => TimeZone::get(name).ok(),
        None => offset_zone(&phrase),
    }
}

/// `utc+5`, `gmt-5`, `utc+5:30`: attached, since a spaced `+` is a shift.
fn offset_zone(phrase: &str) -> Option<TimeZone> {
    let body = phrase.strip_prefix("utc").or_else(|| phrase.strip_prefix("gmt"))?;
    let (sign, body) = match body.strip_prefix('+') {
        Some(body) => (1, body),
        None => (-1, body.strip_prefix('-')?),
    };
    let (hours, minutes) = body.split_once(':').unwrap_or((body, "00"));
    let number = |text: &str| text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse::<i32>().ok())?;
    if hours.len() > 2 || minutes.len() != 2 {
        return None;
    }
    let hours = number(hours).filter(|h| *h <= 14)?;
    let minutes = number(minutes).filter(|m| *m < 60)?;
    match (hours * 60 + minutes) * 60 * sign {
        0 => Some(TimeZone::UTC),
        seconds => Some(TimeZone::fixed(Offset::from_seconds(seconds).ok()?)),
    }
}

/// `Los Angeles`, `UTC`, `UTC+5:30`.
pub fn label(zone: &TimeZone) -> String {
    match zone.iana_name() {
        Some("GMT" | "UTC") => "UTC".to_owned(),
        Some(name) => name.rsplit('/').next().unwrap_or(name).replace('_', " "),
        None => {
            let seconds = zone.to_fixed_offset().map_or(0, Offset::seconds);
            let (sign, minutes) = (if seconds < 0 { '-' } else { '+' }, seconds.abs() / 60);
            match minutes % 60 {
                0 => format!("UTC{sign}{}", minutes / 60),
                part => format!("UTC{sign}{}:{part:02}", minutes / 60),
            }
        }
    }
}

fn is_same(a: &TimeZone, b: &TimeZone) -> bool {
    match (a.iana_name(), b.iana_name()) {
        (Some(a), Some(b)) => a == b,
        (None, None) => a == b,
        _ => false,
    }
}

fn clock_in(date: &Zoned, zone: &TimeZone, calendar: &Calendar) -> String {
    calendar.clock(&date.with_time_zone(zone.clone()))
}

/// How the date there differs from the date here: ` (tomorrow)`, ` (2 days ago)`.
fn day_note(date: &Zoned, from: &TimeZone, to: &TimeZone) -> String {
    let in_zone = |zone: &TimeZone| date.with_time_zone(zone.clone());
    match days_between(&in_zone(from), &in_zone(to)) {
        0 => String::new(),
        1 => " (tomorrow)".to_owned(),
        -1 => " (yesterday)".to_owned(),
        days if days > 0 => format!(" (in {days} days)"),
        days => format!(" ({} days ago)", -days),
    }
}

/// `9am`, `5:30pm`, `14:00`. A bare number is a search, so only a written clock qualifies.
pub fn parse_clock(word: &str) -> Option<(i64, i64)> {
    let (text, half) = match (word.strip_suffix("am"), word.strip_suffix("pm")) {
        (Some(text), _) => (text, Some(0)),
        (_, Some(text)) => (text, Some(12)),
        _ => (word, None),
    };
    let (hour, minute) = text.split_once(':').unwrap_or((text, ""));
    let hour: i64 = hour.parse().ok()?;
    let minute: i64 = if minute.is_empty() { 0 } else { minute.parse().ok()? };
    if !(0..60).contains(&minute) {
        return None;
    }
    match half {
        Some(half) => (1..=12).contains(&hour).then_some((hour % 12 + half, minute)),
        None => (text.contains(':') && (0..24).contains(&hour)).then_some((hour, minute)),
    }
}

const TIME_UNITS: [(&str, i64); 14] = [
    ("h", 3600), ("hr", 3600), ("hrs", 3600), ("hour", 3600), ("hours", 3600), ("m", 60), ("min", 60),
    ("mins", 60), ("minute", 60), ("minutes", 60), ("s", 1), ("sec", 1), ("secs", 1), ("second", 1),
];

fn unit_seconds(name: &str) -> Option<i64> {
    if name == "seconds" {
        return Some(1);
    }
    TIME_UNITS.iter().find(|(unit, _)| *unit == name).map(|(_, seconds)| *seconds)
}

/// `2h`, `90 min` in seconds: under a day only, since a zone answer is a clock time.
fn parse_duration(text: &str, implies_hours: bool) -> Option<i64> {
    let compact = text.replace(' ', "");
    let name = compact.trim_start_matches(|c: char| c.is_ascii_digit());
    let count: i64 = compact[..compact.len() - name.len()].parse().ok().filter(|c| *c < 100_000)?;
    // A clock answer makes hours the only sensible unit for a bare `+ 5`.
    let seconds = if name.is_empty() && implies_hours { Some(3600) } else { unit_seconds(name) };
    Some(count * seconds?)
}

/// Splits a trailing `+ 2h` or `- 30 min` off the zone phrase it shifts.
fn split_offset(query: &str) -> (&str, i64) {
    for (separator, sign) in [(" + ", 1), (" - ", -1)] {
        if let Some((rest, tail)) = query.rsplit_once(separator) {
            if let Some(seconds) = parse_duration(tail, true) {
                return (rest, seconds * sign);
            }
        }
    }
    (query, 0)
}

fn words(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}

fn is_any(word: &str, options: &[&str]) -> bool {
    options.contains(&word)
}

pub fn evaluate(raw: &str, calendar: &Calendar) -> Option<CalcResult> {
    if raw.chars().count() > 128 || !raw.contains(char::is_whitespace) {
        return None;
    }
    let query = words(&raw.to_lowercase());
    let query = without_fillers(&query);
    let query = when_query(&query).or_else(|| current_time_query(&query)).unwrap_or(query);
    if let Some(date) = current_date(&query, calendar) {
        return Some(date);
    }
    let text = query.join(" ");
    if text.contains(',') {
        if let Some(list) = world_clock(&text, calendar) {
            return Some(list);
        }
    }
    if hints_at_clock(&text) {
        if let Some(found) = clock_range(&text, calendar).or_else(|| dated_moment(&text, calendar)) {
            return Some(found);
        }
    }
    let [first, .., last] = &query[..] else { return None };
    let connects = query.iter().any(|w| is_any(w, &["in", "to", "at", "diff", "difference"]))
        || parse_clock(first).is_some()
        || parse_clock(&query[..2].concat()).is_some();
    // The last word decides: `10 km to mi` carries a connector too.
    if !connects || !ends_in_zone_or_duration(last) {
        return None;
    }
    offset_between(&query, calendar).or_else(|| clock_at_place(&text, calendar))
}

fn clock_at_place(text: &str, calendar: &Calendar) -> Option<CalcResult> {
    // A trailing `± <n> <unit>` shifts the answer, so `5pm ldn in sf + 2h` is still one query.
    let (text, mut offset) = split_offset(text);
    let mut words = words(text);
    if words.len() < 2 {
        return None;
    }
    let mut target = calendar.zone().clone();
    let mut is_ahead = false;
    if let Some(connector) = words.iter().rposition(|w| is_any(w, &["in", "to", "at"])) {
        let place = &words[connector + 1..];
        if place.is_empty() {
            return None;
        }
        // `time in 4 hours` names a duration where a zone would go, so the home zone answers.
        match zone(place) {
            Some(zone) => target = zone,
            None => {
                offset += parse_duration(&place.join(" "), false)?;
                is_ahead = true;
            }
        }
        words.truncate(connector);
    } else {
        if is_any(&words[1], &["am", "pm"]) {
            let half = words.remove(1);
            words[0] += &half;
        }
        parse_clock(&words[0])?;
        zone(&words[1..])?;
    }
    let source = source_moment(&words, !is_ahead, calendar)?;
    let date = add(&source, Unit::Second, offset)?;
    let time = clock_in(&date, &target, calendar);
    let answer =
        Answer::Value { display: time.clone() + &day_note(&date, source.time_zone(), &target), copy_text: time };
    let result = CalcResult::new(&clock_in(&date, source.time_zone(), calendar), answer);
    Some(result.badges(&label(source.time_zone()), &label(&target)))
}

/// The moment the words before the target name, in the zone they name it in.
fn source_moment(words: &[String], allow_connector: bool, calendar: &Calendar) -> Option<Zoned> {
    let fillers = ["what", "whats", "the", "is", "it", "current"];
    let mut words: Vec<&str> = words.iter().map(String::as_str).filter(|w| !fillers.contains(w)).collect();
    // `time in 4 hours in sf`: the leading half carries its own `in <duration>`.
    let mut ahead = 0;
    if let Some(connector) = words.iter().rposition(|w| is_any(w, &["in", "at"])) {
        if let Some(seconds) = parse_duration(&words[connector + 1..].join(" "), false) {
            ahead = seconds;
            words.truncate(connector);
        }
    }
    let (head, mut rest) = words.split_first()?;
    let mut head = (*head).to_owned();
    if let [half @ ("am" | "pm"), tail @ ..] = rest {
        if head.ends_with("am") || head.ends_with("pm") {
            return None;
        }
        head += half;
        rest = tail;
    }
    let is_now = is_any(&head, &["time", "now", "clock"]);
    let clock = parse_clock(&head);
    if !is_now && clock.is_none() {
        return None;
    }
    if let (true, ["in" | "at", tail @ ..]) = (allow_connector, rest) {
        if tail.is_empty() {
            return None;
        }
        rest = tail;
    }
    let zone = if rest.is_empty() { calendar.zone().clone() } else { zone(rest)? };
    let now = calendar.now.with_time_zone(zone);
    let date = if is_now { now } else { set_clock(&now, clock?)? };
    add(&date, Unit::Second, ahead)
}

/// A written clock has a colon or an am/pm after a digit; anything else skips the dated forms.
fn hints_at_clock(text: &str) -> bool {
    text.contains(':')
        || text
            .as_bytes()
            .windows(3)
            .any(|w| (w[0].is_ascii_digit() || w[0] == b' ') && matches!(w[1], b'a' | b'p') && w[2] == b'm')
}

fn ends_in_zone_or_duration(tail: &str) -> bool {
    let tail = folded(tail);
    zone(&[&tail]).is_some()
        || unit_seconds(&tail).is_some()
        || parse_duration(&tail, true).is_some()
        || PLACES.tails.contains(&tail)
}

/// `diff paris` runs from the computer's own zone; `diff london and tokyo` from the first place named.
fn offset_between(words: &[String], calendar: &Calendar) -> Option<CalcResult> {
    let words = if words[0] == "time" { &words[1..] } else { words };
    let [first, words @ ..] = words else { return None };
    if !is_any(first, &["diff", "difference"]) {
        return None;
    }
    let words = if words.first().is_some_and(|w| w == "between") { &words[1..] } else { words };
    let (home, target) =
        zone_pair(words).or_else(|| Some((calendar.zone().clone(), zone(words).filter(|_| !words.is_empty())?)))?;
    let offset = |zone: &TimeZone| zone.to_offset(calendar.now.timestamp()).seconds();
    let minutes = (offset(&target) - offset(&home)) / 60;
    let sign = if minutes < 0 { '-' } else { '+' };
    let text = match (minutes.abs() / 60, minutes.abs() % 60) {
        (hours, 0) => format!("{sign}{hours}h"),
        (hours, part) => format!("{sign}{hours}h {part}m"),
    };
    let display = format!("{} ({text})", clock_in(&calendar.now, &target, calendar));
    let answer = Answer::Value { display, copy_text: text };
    Some(CalcResult::new(&clock_in(&calendar.now, &home, calendar), answer).badges(&label(&home), &label(&target)))
}

/// Two places, split at `and` or `&` or, failing that, wherever both halves name a zone.
fn zone_pair(words: &[String]) -> Option<(TimeZone, TimeZone)> {
    if let Some(joiner) = words.iter().position(|w| is_any(w, &["and", "&"])) {
        return Some((zone(&words[..joiner])?, zone(&words[joiner + 1..])?));
    }
    (1..words.len()).find_map(|split| Some((zone(&words[..split])?, zone(&words[split..])?)))
}

// ---- Worded questions ----

fn without_fillers(words: &[String]) -> Vec<String> {
    let mut words = words.to_vec();
    let count = words.len();
    if count <= 2 {
        return words;
    }
    if words[0] == "local" && words[1] == "time" {
        words.remove(0);
    } else if words[count - 2] == "local" && words[count - 1] == "time" {
        words.remove(count - 2);
    }
    if words[0] == "time" && words.len() > 2 {
        if words[1] == "now" {
            words.remove(1);
        } else if words[words.len() - 1] == "now" {
            words.pop();
        }
    }
    words
}

/// `time in tokyo when it's 5pm in london` asks what `5pm london in tokyo` answers.
fn when_query(words: &[String]) -> Option<Vec<String>> {
    let when = words.iter().position(|w| w == "when")?;
    let spoken = |words: &[String], extra: &[&str]| -> Vec<String> {
        let fillers = ["what", "whats", "is", "it", "its", "it's", "it’s"];
        words.iter().filter(|w| !is_any(w, &fillers) && !is_any(w, extra)).cloned().collect()
    };
    let asked = spoken(&words[..when], &[]);
    let place = asked.strip_prefix(&["time".to_owned()])?;
    let place = if place.first().is_some_and(|w| is_any(w, &["in", "at"])) { &place[1..] } else { place };
    let given = spoken(&words[when + 1..], &["in", "at"]);
    if place.is_empty() || given.len() < 2 {
        return None;
    }
    zone(place)?;
    Some([&given[..], &["in".to_owned()], place].concat())
}

fn time_in(place: &[String]) -> Vec<String> {
    [&["time".to_owned(), "in".to_owned()], place].concat()
}

/// `SF time`, `timezone in tokyo` and `canada time to china`, as the plain forms of each.
fn current_time_query(words: &[String]) -> Option<Vec<String>> {
    if let Some(lead) = words.first().filter(|w| is_any(w, &["time", "timezone"])) {
        let place = &words[1..];
        let is_in = lead == "timezone" && place.first().is_some_and(|w| w == "in");
        let place = if is_in { &place[1..] } else { place };
        if zone(place).is_some() {
            return Some(time_in(place));
        }
    }
    let to = words.iter().position(|w| w == "to");
    let place = match &words[..to.unwrap_or(words.len())] {
        [place @ .., time, zone] if time == "time" && zone == "zone" => place,
        [place @ .., last] if is_any(last, &["time", "timezone"]) => place,
        _ => return None,
    };
    zone(place)?;
    let Some(to) = to else { return Some(time_in(place)) };
    let target = &words[to + 1..];
    zone(target)?;
    Some([&["time".to_owned()], place, &["to".to_owned()], target].concat())
}

fn current_date(words: &[String], calendar: &Calendar) -> Option<CalcResult> {
    let place = match words {
        [first, joiner, place @ ..] if first == "date" && is_any(joiner, &["in", "at"]) => place,
        [first, place @ ..] if first == "date" => place,
        [place @ .., last] if last == "date" => place,
        _ => return None,
    };
    let zone = zone(place)?;
    let there = calendar.now.with_time_zone(zone.clone());
    let text = format!("{}, {}", weekday_name(&there), day_and_month(&there));
    Some(CalcResult::new(&words.join(" "), Answer::text(&text)).badges("Date", &label(&zone)))
}

// ---- A day, a span or several places ----

/// `oct 28 at 1pm et`, `tomorrow 3pm pst in tokyo`: a day and a clock in one zone.
fn dated_moment(query: &str, calendar: &Calendar) -> Option<CalcResult> {
    let (query, offset) = split_offset(query);
    let words = words(query);
    if words.len() < 3 {
        return None;
    }
    let (head, target) = split_target(&words, calendar);
    let tokens = clock_tokens(head);
    if tokens.len() < 3 || !tokens.iter().any(|t| parse_clock(t).is_some()) {
        return None;
    }
    extract_zone(&tokens, 2, |source, rest| {
        let there = calendar.in_zone(source);
        let instant = add(&dates::wall_moment(&day_and_clock(rest)?, &there)?, Unit::Second, offset)?;
        let text = |zone: &TimeZone| {
            let local = calendar.in_zone(zone);
            let date = local.moment(instant.timestamp());
            format!("{} at {}", local.dated(&date), local.clock(&date))
        };
        Some(CalcResult::new(&text(source), Answer::text(&text(&target))).badges(&label(source), &label(&target)))
    })
}

/// `9am-5pm et in cet`, `9am to 5pm london in tokyo`: a span, with the day as spoken or today.
fn clock_range(query: &str, calendar: &Calendar) -> Option<CalcResult> {
    let words: Vec<String> = query.split_whitespace().flat_map(split_hyphen).collect();
    if words.len() < 3 {
        return None;
    }
    let (head, target) = split_target(&words, calendar);
    let mut tokens = clock_tokens(head);
    let start = tokens.windows(3).position(|w| {
        parse_clock(&w[0]).is_some() && is_any(&w[1], &["-", "to", "until"]) && parse_clock(&w[2]).is_some()
    })?;
    let clocks: Vec<String> = tokens.drain(start..start + 3).collect();
    let span = |source: &TimeZone, day: &[String]| {
        if is_same(source, &target) {
            return None;
        }
        let there = calendar.in_zone(source);
        let phrase = if day.is_empty() { "today".to_owned() } else { day.join(" ") };
        let begin = dates::wall_moment(&format!("{phrase} at {}", clocks[0]), &there)?;
        let mut end = dates::wall_moment(&format!("{phrase} at {}", clocks[2]), &there)?;
        if end <= begin {
            // A day added across a clock change must not end at a time never written.
            end = set_clock(&add(&end, Unit::Day, 1)?, parse_clock(&clocks[2])?)?;
        }
        let text = |zone: &TimeZone| {
            let local = calendar.in_zone(zone);
            let lead = match day {
                [] => String::new(),
                _ => local.dated(&local.moment(begin.timestamp())) + ", ",
            };
            format!("{lead}{} – {}", clock_in(&begin, zone, calendar), clock_in(&end, zone, calendar))
        };
        let answer = text(&target);
        let note = if day.is_empty() { day_note(&begin, source, &target) } else { String::new() };
        let answer = Answer::Value { display: answer.clone() + &note, copy_text: answer };
        Some(CalcResult::new(&text(source), answer).badges(&label(source), &label(&target)))
    };
    extract_zone(&tokens, 0, span).or_else(|| span(calendar.zone(), &tokens))
}

/// `1pm et in london, tokyo, sydney`: one card, the times in order and the places in the badge.
fn world_clock(query: &str, calendar: &Calendar) -> Option<CalcResult> {
    let connector = query.rfind(" in ").max(query.rfind(" to "))?;
    let (head, places) = (&query[..connector], query[connector + 4..].replace(" and ", ","));
    let places: Vec<&str> = places.split(',').map(str::trim).filter(|p| !p.is_empty()).collect();
    if !(2..=6).contains(&places.len()) {
        return None;
    }
    let answers =
        places.iter().map(|place| evaluate(&format!("{head} in {place}"), calendar)).collect::<Option<Vec<_>>>()?;
    let (mut labels, mut shown, mut copied) = (vec![], vec![], vec![]);
    for answer in &answers {
        let Answer::Value { display, copy_text } = &answer.answer else { return None };
        let label = answer.target_badge.clone().unwrap_or_default();
        shown.push(display.clone());
        copied.push(format!("{label} {copy_text}"));
        labels.push(label);
    }
    let answer = Answer::Value { display: shown.join(" · "), copy_text: copied.join(", ") };
    let source = answers[0].source_badge.clone().unwrap_or_default();
    Some(CalcResult::new(&answers[0].expression, answer).badges(&source, &labels.join(" · ")))
}

/// A trailing `in <zone>` or `to <zone>` names the destination; the home zone stands in otherwise.
fn split_target<'a>(words: &'a [String], calendar: &Calendar) -> (&'a [String], TimeZone) {
    let connector = words.iter().rposition(|w| is_any(w, &["in", "to"])).filter(|c| *c > 0);
    connector
        .and_then(|c| Some((&words[..c], zone(&words[c + 1..])?)))
        .unwrap_or_else(|| (words, calendar.zone().clone()))
}

/// `1 pm` becomes `1pm`, and the `at` and `on` that only join a day to a clock are dropped.
fn clock_tokens(words: &[String]) -> Vec<String> {
    let mut tokens: Vec<String> = vec![];
    for word in words.iter().filter(|w| !is_any(w, &["at", "on"])) {
        if let Some(last) = tokens.last_mut().filter(|_| is_any(word, &["am", "pm"])) {
            let joined = format!("{last}{word}");
            // `9` is no clock alone, unlike `9:30`, so `9 am` stays two words, as in Tinycast.
            if parse_clock(last).is_some() && parse_clock(&joined).is_some() {
                *last = joined;
                continue;
            }
        }
        tokens.push(word.clone());
    }
    tokens
}

/// `9am-5pm` is three words, but `2026-10-28` stays one.
fn split_hyphen(word: &str) -> Vec<String> {
    let parts: Vec<&str> = word.split(['-', '–']).filter(|p| !p.is_empty()).collect();
    match parts[..] {
        [a, b] if parse_clock(a).is_some() && parse_clock(b).is_some() => {
            vec![a.to_owned(), "-".to_owned(), b.to_owned()]
        }
        _ => vec![word.to_owned()],
    }
}

/// Tries each run of words that names a zone, longest and last first, with the words around it.
fn extract_zone(
    tokens: &[String],
    minimum_rest: usize,
    accept: impl Fn(&TimeZone, &[String]) -> Option<CalcResult>,
) -> Option<CalcResult> {
    let longest = tokens.len().checked_sub(minimum_rest)?.min(3);
    (1..=longest).rev().find_map(|length| {
        (0..=tokens.len() - length).rev().find_map(|start| {
            let zone = zone(&tokens[start..start + length])?;
            accept(&zone, &[&tokens[..start], &tokens[start + length..]].concat())
        })
    })
}

fn day_and_clock(words: &[String]) -> Option<String> {
    let (clock, day) = match words {
        [day @ .., last] if parse_clock(last).is_some() => (last, day),
        [first, day @ ..] if parse_clock(first).is_some() => (first, day),
        _ => return None,
    };
    (!day.is_empty()).then(|| format!("{} at {clock}", day.join(" ")))
}
