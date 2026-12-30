//! Ported from Tinycast: CalculatorEngine/Dates/{CalcDateTime,CalcDateFacts,CalcTimestamp}.swift.
//! Weekdays count from 1 for Sunday.

use super::clock::{
    add, days_between, month_name, seconds_between, set_clock, short, weekday_name, weekday_number, Calendar,
    Unit,
};
use super::format::{grouped, timespan};
use super::units::{self, Category};
use super::{holidays, zones, Answer, CalcResult};
use jiff::{Timestamp, ZonedDateTime as Zoned};

/// Which occurrence of a day that comes round again is meant.
#[derive(Clone, Copy, PartialEq)]
enum Bias {
    Future,
    Past,
    Nearest,
}

#[derive(Clone)]
struct Moment {
    date: Zoned,
    /// The phrase named a clock time ("9am", "now").
    has_time: bool,
}

impl Moment {
    fn day(date: Zoned) -> Self {
        Self { date, has_time: false }
    }

    fn time(date: Zoned) -> Self {
        Self { date, has_time: true }
    }

    /// `Friday, 24 July at 9:00 AM`.
    fn badge(&self, calendar: &Calendar) -> String {
        let day = calendar.dated(&self.date);
        if self.has_time { format!("{day} at {}", calendar.clock(&self.date)) } else { day }
    }

    /// The weekday moves to the badge, so an answered moment leads with the date itself.
    fn answer(&self, calendar: &Calendar) -> Answer {
        let day = calendar.date(&self.date);
        Answer::text(&if self.has_time { format!("{day} at {}", calendar.clock(&self.date)) } else { day })
    }

    fn card(&self, echo: &str, source: &str, calendar: &Calendar) -> CalcResult {
        CalcResult::new(echo, self.answer(calendar)).badges(source, weekday_name(&self.date))
    }
}

pub fn evaluate(raw: &str, calendar: &Calendar) -> Option<CalcResult> {
    let echo = raw.trim();
    let mut query = from_now(without_apostrophes(&echo.to_lowercase()));
    let signals = Signals::of(&query);
    if signals.synonym {
        query = canonical_words(&query);
    }
    let query = query.split_whitespace().collect::<Vec<_>>().join(" ");
    // A named moment needs a qualifier: a lone `tomorrow` is an app search.
    let is_bare = signals.at
        || signals.next_or_last
        || (signals.digit && signals.moment && holiday_year(&query).is_some())
        || (signals.digit && signals.day_name && names_a_day(&query))
        || looks_like_iso(&query)
        || boundary(&query).is_some();
    let asked = [
        (signals.timestamp || (query.ends_with(" to date") && looks_like_iso(&query)), timestamp as Grammar),
        (signals.until, until),
        (signals.since, since),
        (signals.arithmetic && signals.moment, arithmetic),
        (signals.span && signals.moment, span),
        (signals.from_ago, offset),
        (signals.in_word, weekday_in),
        (is_bare, bare_moment),
    ];
    asked.iter().filter(|(is_asked, _)| *is_asked).find_map(|(_, solve)| solve(&query, echo, calendar))
}

/// The query, how it was typed, and when it is asked.
type Grammar = fn(&str, &str, &Calendar) -> Option<CalcResult>;

/// The only lone words that answer: each names one moment, where `monday` or `july` recurs.
pub fn named_moment(word: &str, calendar: &Calendar) -> Option<CalcResult> {
    match word.to_lowercase().as_str() {
        lowered @ ("now" | "today" | "tomorrow" | "yesterday") => bare_moment(lowered, word, calendar),
        "time" => Some(
            CalcResult::new(word, Answer::text(&calendar.clock(&calendar.now)))
                .badges(&calendar.dated(&calendar.now), &zones::label(calendar.zone())),
        ),
        _ => None,
    }
}

// ---- What a query could be ----

#[derive(Default)]
struct Signals {
    digit: bool,
    until: bool,
    since: bool,
    arithmetic: bool,
    from_ago: bool,
    in_word: bool,
    at: bool,
    next_or_last: bool,
    timestamp: bool,
    moment: bool,
    day_name: bool,
    span: bool,
    synonym: bool,
}

impl Signals {
    /// One pass over the words, since an app search pays this on every keystroke.
    fn of(query: &str) -> Self {
        let mut signals = Self::default();
        let words: Vec<&str> = query.split_whitespace().collect();
        for (index, word) in words.iter().enumerate() {
            let is_first = index == 0;
            let is_last = index + 1 == words.len();
            let is_inner = !is_first && !is_last;
            match *word {
                "till" | "until" | "til" => signals.until |= is_inner,
                "since" => signals.since |= is_inner,
                "+" | "-" => signals.arithmetic |= is_inner,
                "from" | "after" | "before" => signals.from_ago |= is_inner,
                "to" | "through" | "between" => signals.span |= !is_last,
                "ago" => signals.from_ago |= !is_first,
                "in" => signals.in_word |= is_inner,
                "at" => signals.at |= is_inner,
                "new" => signals.moment |= words.get(index + 1).is_some_and(|w| w.starts_with("year")),
                "next" | "last" | "this" => signals.next_or_last |= is_first,
                "previous" => {
                    signals.synonym = true;
                    signals.next_or_last |= is_first;
                }
                "midday" => (signals.synonym, signals.moment) = (true, true),
                "unix" | "timestamp" => (signals.timestamp, signals.moment) = (true, true),
                "date" | "iso" | "iso8601" => signals.timestamp |= is_last && !is_first && words[index - 1] == "to",
                _ => {}
            }
            signals.digit |= word.contains(|c: char| c.is_ascii_digit());
            signals.moment |= word.contains([':', '/']) || word.matches('-').count() >= 2;
            if word.matches('.').count() >= 2 {
                (signals.day_name, signals.moment) = (true, true);
                signals.synonym |= word.ends_with(".m.");
            }
            for name in word.split(|c: char| !c.is_ascii_lowercase()).filter(|n| !n.is_empty()) {
                signals.day_name |= month(name).is_some();
                signals.moment |= month(name).is_some()
                    || weekday(name).is_some()
                    || matches!(name, "now" | "today" | "tomorrow" | "yesterday" | "noon" | "midnight" | "am" | "pm")
                    || holidays::SIGNAL_WORDS.contains(&name);
            }
        }
        signals
    }
}

fn without_apostrophes(text: &str) -> String {
    text.replace(['\'', '’'], "")
}

/// `in 3 days` is `3 days from now`; an `in` that leads anything but a duration is left alone.
fn from_now(query: String) -> String {
    match query.strip_prefix("in ") {
        Some(rest) if durations(rest).is_some() => format!("{rest} from now"),
        _ => query,
    }
}

fn canonical_words(query: &str) -> String {
    let query = query.replace("a.m.", "am").replace("p.m.", "pm");
    let words = query.split_whitespace().map(|word| match word {
        "previous" => "last",
        "midday" => "noon",
        word => word,
    });
    words.collect::<Vec<_>>().join(" ")
}

struct Boundary {
    at_end: bool,
    offset: i64,
    unit: Unit,
}

/// `end of month`, `start of next year`: a period's edge names one day, so it needs no other signal.
fn boundary(query: &str) -> Option<Boundary> {
    let words: Vec<&str> = query.split(' ').filter(|w| !w.is_empty() && *w != "the").collect();
    let [head, "of", rest @ ..] = &words[..] else { return None };
    let at_end = match *head {
        "end" => true,
        "start" | "beginning" => false,
        _ => return None,
    };
    let (offset, period) = match rest {
        ["next", period] => (1, period),
        ["last", period] => (-1, period),
        ["this", period] | [period] => (0, period),
        _ => return None,
    };
    let unit = match *period {
        "month" => Unit::Month,
        "year" => Unit::Year,
        _ => return None,
    };
    Some(Boundary { at_end, offset, unit })
}

impl Boundary {
    fn date(&self, calendar: &Calendar) -> Option<Zoned> {
        let anchor = add(&calendar.today()?, self.unit, self.offset)?;
        let start = period_start(&anchor, self.unit, calendar)?;
        if self.at_end { add(&add(&start, self.unit, 1)?, Unit::Day, -1) } else { Some(start) }
    }
}

fn period_start(date: &Zoned, unit: Unit, calendar: &Calendar) -> Option<Zoned> {
    match unit {
        Unit::Year => calendar.day(date.year().into(), 1, 1),
        Unit::Month => calendar.day(date.year().into(), date.month().into(), 1),
        _ => date.start_of_day().ok(),
    }
}

/// A day number beside a month, which no app search looks like: `25. aug`, `aug 25`.
fn names_a_day(query: &str) -> bool {
    let atoms = atomize(query);
    match atoms.len() {
        1 => is_dotted_date(&atoms),
        count @ (2 | 3) => {
            let months = atoms.iter().filter(|a| month(a).is_some()).count();
            let days = atoms.iter().filter(|a| ordinal_day(a).is_some()).count();
            months == 1 && days == count - 1
        }
        _ => false,
    }
}

/// `25.8.27` on its own: three dotted parts, which cannot be read as one number.
fn is_dotted_date(atoms: &[String]) -> bool {
    let Some(only) = atoms.first() else { return false };
    let parts: Vec<&str> = only.split('.').collect();
    parts.len() == 3 && matches!(parts[2].len(), 2 | 4) && parts.iter().all(|p| p.parse::<i64>().is_ok())
}

// ---- Grammars ----

/// `next monday`, `tomorrow at 9am`: a moment named without any arithmetic.
fn bare_moment(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    Some(parse_moment(query, calendar, Bias::Nearest)?.card(echo, &calendar.dated(&calendar.now), calendar))
}

/// `monday in 3 weeks`: that weekday, in the week the duration lands in.
fn weekday_in(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let (head, tail) = query.split_once(" in ")?;
    let wanted = weekday(head.trim())?;
    let [duration] = durations(tail)?[..] else { return None };
    if duration.unit == Unit::Second || duration.is_business {
        return None;
    }
    let landing = add(&calendar.today()?, duration.unit, duration.count)?;
    let day = Moment::day(calendar.weekday_in_week(&landing, wanted)?);
    Some(day.card(echo, &calendar.dated(&calendar.now), calendar))
}

/// `5 weekdays from now`, `2 weeks ago`: the duration leads.
fn offset(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let connectors = [(" from ", '+'), (" after ", '+'), (" before ", '-')];
    let split = connectors.iter().find_map(|(word, op)| {
        let (duration, anchor) = query.split_once(word)?;
        Some((duration, anchor, *op))
    });
    let (duration, anchor, op) = split.or_else(|| Some((query.strip_suffix(" ago")?, "", '-')))?;
    let is_sub_day = durations(duration)?.iter().any(|d| d.unit == Unit::Second);
    let anchor = match (anchor, is_sub_day) {
        ("", true) => "now",
        ("", false) => "today",
        _ => anchor,
    };
    let mut start = parse_moment(anchor, calendar, Bias::Future)?;
    let mut end = shift(&start, duration, op)?;
    end.has_time &= is_sub_day || anchor != "now";
    start.has_time = end.has_time;
    Some(end.card(echo, &start.badge(calendar), calendar))
}

fn until(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let connector = [" until ", " till ", " til "].into_iter().find(|c| query.contains(c))?;
    interval(query, connector, Bias::Future, echo, calendar)
}

fn since(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    interval(query, " since ", Bias::Past, echo, calendar)
}

fn halves<'a>(text: &'a str, separator: &str) -> Option<(&'a str, &'a str)> {
    text.split_once(separator).filter(|(_, tail)| !tail.contains(separator))
}

fn interval(query: &str, connector: &str, bias: Bias, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let (unit, moment) = halves(query, connector)?;
    let unit = duration_unit(unit)?;
    let moment = parse_moment(moment, calendar, bias).or_else(|| day_and_month(moment, calendar, bias))?.date;
    let now = calendar.now.clone();
    let (start, end) = if bias == Bias::Past { (moment, now) } else { (now, moment) };
    let badge = |date| if unit.is_sub_day() { calendar.clock(date) } else { calendar.dated(date) };
    let answer = unit.answer(unit.measure(&start, &end));
    Some(CalcResult::new(echo, answer).badges(&badge(&start), &badge(&end)))
}

/// `29.10` and `29/10` after `until`: no decimal follows that word, so a lone pair is a date.
fn day_and_month(phrase: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    let text = phrase.strip_suffix('.').unwrap_or(phrase);
    let (day, month) = halves(text, if text.contains('/') { "/" } else { "." })?;
    if !(1..=2).contains(&day.len()) || !(1..=2).contains(&month.len()) {
        return None;
    }
    month_day(month.parse().ok()?, day.parse().ok()?, calendar, bias)
}

/// A moment plus or minus a duration, or one moment minus another.
fn arithmetic(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let target = [" to ", " in "].iter().find_map(|connector| {
        let (rest, name) = query.rsplit_once(connector)?;
        Some((rest, units::get(name).filter(|u| u.category == Category::Time)?))
    });
    let (expression, unit) = target.map_or((query, None), |(rest, unit)| (rest, Some(unit)));
    let (left, tail) = split_term(expression);
    let (op, right) = tail?;
    let (first, trailing) = split_term(right);
    let shifts = durations(first).is_some() || first.parse::<f64>().is_ok();
    let mut base = parse_moment(left, calendar, if shifts { Bias::Nearest } else { Bias::Future })?;
    if !shifts && base.has_time {
        base = parse_moment(left, calendar, Bias::Nearest)?;
    }
    if unit.is_none() {
        if let Some(shifted) = apply_shifts(op, right, &base) {
            return Some(shifted.card(echo, &base.badge(calendar), calendar));
        }
    }
    // Two operands without letters, `5/2 - 1/2`, belong to the calculator.
    let has_letters = |text: &str| text.contains(char::is_alphabetic);
    let is_date = unit.is_some()
        || base.has_time
        || has_letters(left)
        || has_letters(right)
        || left.contains('-')
        || is_dotted_date(&atomize(left));
    if op != '-' || !is_date {
        return None;
    }
    let other = parse_moment(first, calendar, if base.has_time { Bias::Nearest } else { Bias::Future })?;
    let end = match trailing {
        Some((op, rest)) => apply_shifts(op, rest, &base)?,
        None => base.clone(),
    };
    let (answer, badge) = match unit {
        Some(unit) => {
            let amount = seconds_between(&other.date, &end.date) / unit.factor;
            (Answer::measurement(amount, unit), unit.name.clone())
        }
        None => (difference(&other, &end), other.badge(calendar)),
    };
    Some(CalcResult::new(echo, answer).badges(&base.badge(calendar), &badge))
}

#[derive(Clone, Copy)]
enum SpanUnit {
    Duration(DurationUnit),
    Workdays,
}

/// The stretch between two moments: `may 1 to may 31`, `hours from 8am to 6pm`.
fn span(query: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let midpoint = query.strip_prefix("halfway ").or_else(|| query.strip_prefix("midpoint "));
    let whole = query.strip_prefix("whole ");
    let mut phrase = midpoint.or(whole).unwrap_or(query);
    let mut unit = phrase.rsplit_once(" in ").and_then(|(rest, name)| Some((rest, span_unit(name)?)));
    let mut is_led = false;
    if unit.is_none() {
        unit = phrase.split_once(' ').and_then(|(name, rest)| Some((rest, span_unit(name)?)));
        is_led = unit.is_some();
    }
    let unit = unit.map(|(rest, unit)| {
        phrase = rest;
        unit
    });
    let (from, to, is_inclusive) = span_ends(phrase, is_led)?;
    let mut start = parse_moment(from, calendar, Bias::Nearest)?;
    let mut end = parse_moment(to, calendar, Bias::Nearest)?;
    let is_written = |text: &str| text.contains(|c: char| c.is_alphabetic() || c == '-');
    if unit.is_none()
        && !(start.has_time || end.has_time || is_written(from) || is_written(to) || is_dotted_date(&atomize(from)))
    {
        return None;
    }
    if is_bare_clock(from) && is_bare_clock(to) {
        // Read on today, so `4pm to 3am` runs forward into tomorrow whatever the bias picked.
        let today = |date: &Zoned| set_clock(&calendar.now, (date.hour().into(), date.minute().into()));
        (start.date, end.date) = (today(&start.date)?, today(&end.date)?);
        if end.date <= start.date {
            end.date = add(&end.date, Unit::Day, 1)?;
        }
    }
    let badges = (start.badge(calendar), end.badge(calendar));
    if midpoint.is_some() {
        if unit.is_some() || is_inclusive {
            return None;
        }
        return Some(halfway(&start, &end)?.card(echo, "Midpoint", calendar));
    }
    if is_inclusive && !start.has_time && !end.has_time {
        end.date = add(&end.date, Unit::Day, 1)?;
    }
    let answer = match unit {
        None if whole.is_some() => return None,
        None => difference(&start, &end),
        Some(SpanUnit::Workdays) => {
            let count = business_days(&start.date, &end.date)?;
            Answer::number(count as f64, if count.abs() == 1 { " workday" } else { " workdays" })
        }
        Some(SpanUnit::Duration(unit)) => {
            let value = unit.measure(&start.date, &end.date);
            unit.answer(if whole.is_some() { value.trunc() } else { value })
        }
    };
    Some(CalcResult::new(echo, answer).badges(&badges.0, &badges.1))
}

/// The moment halfway along a span; between two days, the day nearest the middle.
fn halfway(start: &Moment, end: &Moment) -> Option<Moment> {
    if start.has_time || end.has_time {
        let half = seconds_between(&start.date, &end.date) / 2.0;
        return add(&start.date, Unit::Second, half as i64).map(Moment::time);
    }
    let days = days_between(&start.date, &end.date) as f64;
    add(&start.date, Unit::Day, (days / 2.0).round() as i64).map(Moment::day)
}

fn span_unit(name: &str) -> Option<SpanUnit> {
    if is_business_day(&name.replace(' ', "")) {
        return Some(SpanUnit::Workdays);
    }
    if name.contains(' ') { None } else { duration_unit(name).map(SpanUnit::Duration) }
}

/// The two ends, and whether the last day counts. A leading unit needs `between` or `from`, so
/// `days march 5` is not read as a span.
fn span_ends(phrase: &str, is_led: bool) -> Option<(&str, &str, bool)> {
    let split = |text, separator, inclusive| {
        halves(text, separator).map(|(start, end)| (start, end, inclusive))
    };
    if let Some(ends) = phrase.strip_prefix("between ").and_then(|rest| split(rest, " and ", false)) {
        return Some(ends);
    }
    if let Some(rest) = phrase.strip_prefix("from ") {
        if let Some(ends) = split(rest, " to ", false).or_else(|| split(rest, " through ", true)) {
            return Some(ends);
        }
    }
    if is_led { None } else { split(phrase, " through ", true).or_else(|| split(phrase, " to ", false)) }
}

fn is_bare_clock(phrase: &str) -> bool {
    match &atomize(phrase)[..] {
        [only] => matches!(only.as_str(), "noon" | "midnight") || (only.contains(':') && clock(only).is_some()),
        [time, half] => matches!(half.as_str(), "am" | "pm") && clock(time).is_some(),
        _ => false,
    }
}

/// A clock on either side measures elapsed time; two dates count calendar days.
fn difference(start: &Moment, end: &Moment) -> Answer {
    if start.has_time || end.has_time {
        return Answer::text(&timespan(seconds_between(&start.date, &end.date)));
    }
    let days = days_between(&start.date, &end.date);
    Answer::text(&format!("{days} {}", if days.abs() == 1 { "day" } else { "days" }))
}

/// Nothing unless every term is a duration, so a trailing moment is still seen as one.
fn apply_shifts(op: char, tail: &str, base: &Moment) -> Option<Moment> {
    let (term, rest) = split_term(tail);
    let shifted = shift(base, term, op)?;
    match rest {
        Some((op, rest)) => apply_shifts(op, rest, &shifted),
        None => Some(shifted),
    }
}

/// The text up to the next spaced `+` or `-`, then that operator and whatever follows it.
fn split_term(text: &str) -> (&str, Option<(char, &str)>) {
    let next = [(" + ", '+'), (" - ", '-')]
        .into_iter()
        .filter_map(|(separator, op)| Some((text.find(separator)?, op)))
        .min();
    match next {
        Some((index, op)) => (&text[..index], Some((op, &text[index + 3..]))),
        None => (text, None),
    }
}

/// One term against a moment: a spelled duration, or a bare number in the moment's own unit.
fn shift(moment: &Moment, term: &str, op: char) -> Option<Moment> {
    let term = term.trim();
    let durations = match term.parse::<f64>() {
        Ok(_) => durations(&format!("{term} {}", if moment.has_time { "hours" } else { "days" }))?,
        Err(_) => durations(term)?,
    };
    let mut result = moment.clone();
    for duration in durations {
        let count = if op == '-' { -duration.count } else { duration.count };
        result.date = if duration.is_business {
            add_business_days(&result.date, count)?
        } else {
            add(&result.date, duration.unit, count)?
        };
        result.has_time |= duration.unit == Unit::Second;
        if !(1..=9999).contains(&result.date.year()) {
            return None;
        }
    }
    Some(result)
}

fn shifted_moment(source: &str, calendar: &Calendar) -> Option<Moment> {
    let (term, rest) = split_term(source);
    let moment = parse_moment(term, calendar, Bias::Nearest)?;
    match rest {
        Some((op, tail)) => apply_shifts(op, tail, &moment),
        None => Some(moment),
    }
}

// ---- Timestamps ----

fn timestamp(phrase: &str, echo: &str, calendar: &Calendar) -> Option<CalcResult> {
    let is_current = matches!(phrase, "current timestamp" | "current unix timestamp" | "new timestamp");
    let query = if is_current { "now to unix" } else { phrase };
    if let Some((source, target)) = query.rsplit_once(" to ") {
        if matches!(target, "iso" | "iso8601") {
            let text = shifted_moment(source, calendar)?.date.strftime("%Y-%m-%dT%H:%M:%S%:z").to_string();
            return Some(CalcResult::new(echo, Answer::text(&text)).badges("Date", "ISO 8601"));
        }
        let scale = match target {
            "unix" | "timestamp" | "unix timestamp" | "unix s" | "unix seconds" => Some((1e9 as i128, "Unix Seconds")),
            "unix ms" | "unix milliseconds" | "timestamp ms" | "timestamp milliseconds" => {
                Some((1_000_000, "Unix Milliseconds"))
            }
            _ => None,
        };
        if let Some((nanoseconds, badge)) = scale {
            let moment = shifted_moment(source, calendar)?;
            let text = moment.date.timestamp().as_nanosecond().div_euclid(nanoseconds).to_string();
            let answer = Answer::Value { display: grouped(&text), copy_text: text };
            return Some(CalcResult::new(echo, answer).badges("Date", badge));
        }
    }
    let source = match query.strip_suffix(" to date") {
        Some(source) => match source.parse::<f64>() {
            // Past year 5138 in seconds, so a thirteen-digit stamp is milliseconds.
            Ok(seconds) if seconds.abs() >= 1e11 => format!("unix {source} ms"),
            Ok(_) => format!("unix {source}"),
            Err(_) => source.to_owned(),
        },
        None => query.to_owned(),
    };
    iso_date(&source).or_else(|| epoch_date(&source))?;
    bare_moment(&source, echo, calendar)
}

fn looks_like_iso(text: &str) -> bool {
    text.len() >= 20 && matches!(text.as_bytes()[10], b'T' | b't')
}

/// `2026-07-24T07:30:00.5+02:00`, and nothing looser.
fn iso_date(text: &str) -> Option<Timestamp> {
    if !looks_like_iso(text) || !text.is_ascii() {
        return None;
    }
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let is_shaped = |text: &str, shape: &str| {
        text.len() == shape.len()
            && text.bytes().zip(shape.bytes()).all(|(b, s)| if s == b'0' { b.is_ascii_digit() } else { b == s })
    };
    let (time, mut rest) = text[11..].split_at(8);
    if !is_shaped(&text[..10], "0000-00-00") || !is_shaped(time, "00:00:00") || &time[6..] == "60" {
        return None;
    }
    if let Some(fraction) = rest.strip_prefix('.') {
        let end = fraction.find(|c: char| !c.is_ascii_digit())?;
        if !(1..=9).contains(&end) || !digits(&fraction[..end]) {
            return None;
        }
        rest = &fraction[end..];
    }
    let is_offset = rest == "z" || is_shaped(rest, "+00:00") || is_shaped(rest, "-00:00");
    let is_year = &text[..4] != "0000";
    if is_offset && is_year { text.to_uppercase().parse().ok() } else { None }
}

/// `unix 1800000000`, `1800000000000 unix ms`.
fn epoch_date(text: &str) -> Option<Timestamp> {
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let (number, unit) = match words[..] {
        ["unix" | "timestamp", number, ref unit @ ..] | [number, "unix" | "timestamp", ref unit @ ..] => {
            (number, unit)
        }
        _ => return None,
    };
    let scale = match unit {
        [] | ["s" | "seconds"] => 1.0,
        ["ms" | "milliseconds"] => 1000.0,
        _ => return None,
    };
    let seconds = number.parse::<f64>().ok()? / scale;
    if !(-62_135_596_800.0..253_402_300_800.0).contains(&seconds) {
        return None;
    }
    Timestamp::from_microsecond((seconds * 1e6).round() as i64).ok()
}

// ---- Moments ----

/// The day a phrase names, nearest occurrence first.
fn day(phrase: &str, calendar: &Calendar) -> Option<Zoned> {
    Some(parse_moment(phrase, calendar, Bias::Nearest)?.date)
}

/// A day and a clock read in `calendar`'s own zone, for a caller that converts the instant.
pub fn wall_moment(phrase: &str, calendar: &Calendar) -> Option<Zoned> {
    parse_moment(phrase, calendar, Bias::Nearest).filter(|m| m.has_time).map(|m| m.date)
}

/// `easter 2027`: a holiday read in the year written.
fn holiday_year(phrase: &str) -> Option<(&str, i64)> {
    let (name, year) = phrase.rsplit_once(' ')?;
    let year = year.parse().ok().filter(|y| (1000..=9999).contains(y))?;
    holidays::is_holiday(name).then_some((name, year))
}

/// The occurrence `bias` asks for of a day that comes round every year.
fn yearly(calendar: &Calendar, bias: Bias, date: impl Fn(i64) -> Option<Zoned>) -> Option<Moment> {
    let year = calendar.now.year().into();
    let this_year = date(year)?;
    let today = calendar.today()?;
    let date = match bias {
        Bias::Future if this_year < today => date(year + 1)?,
        Bias::Past if this_year > today => date(year - 1)?,
        // A date days behind is likelier the one meant than the same date a year out.
        _ => this_year,
    };
    Some(Moment::day(date))
}

fn month_day(month: i64, day: i64, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    yearly(calendar, bias, |year| calendar.day(year, month, day))
}

fn parse_moment(phrase: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    if let Some(timestamp) = iso_date(phrase).or_else(|| epoch_date(phrase)) {
        return Some(Moment::time(calendar.moment(timestamp)));
    }
    if let Some(edge) = boundary(phrase) {
        return edge.date(calendar).map(Moment::day);
    }
    let name = without_apostrophes(phrase);
    if holidays::is_holiday(&name) {
        return yearly(calendar, bias, |year| holidays::date(&name, year, calendar));
    }
    if let Some((holiday, year)) = holiday_year(&name) {
        return holidays::date(holiday, year, calendar).map(Moment::day);
    }
    if let Some((day, clock)) = phrase.split_once(" at ") {
        return day_at(day, clock, calendar, bias);
    }
    match &atomize(phrase)[..] {
        [only] => parse_single(only, calendar, bias),
        [a, b] => parse_pair(a, b, calendar, bias),
        // A month name with both a day and a year.
        [a, b, year] => {
            let year = full_year(year.parse().ok()?);
            let (month, day) = named_day(a, b)?;
            calendar.day(year, month, day).map(Moment::day)
        }
        _ => None,
    }
}

/// `august 26` or `26 august`, as month and day.
fn named_day(a: &str, b: &str) -> Option<(i64, i64)> {
    let read = |name, day| Some((month(name)?, ordinal_day(day)?));
    read(b, a).or_else(|| read(a, b))
}

fn day_at(day: &str, clock: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    let atoms = atomize(day);
    let is_recurring = weekday(day).is_some()
        || month(day).is_some()
        || holidays::is_holiday(&without_apostrophes(day))
        || (atoms.len() == 2 && names_a_day(day))
        || (atoms.len() == 1 && halves(day, "/").is_some());
    let clock = meridiem_clock(clock)?;
    let is_biased = is_recurring && bias != Bias::Nearest;
    let mut anchor = parse_moment(day, calendar, if is_biased { Bias::Future } else { bias })?.date;
    if is_biased {
        let is_wrong_side = set_clock(&anchor, clock).is_some_and(|candidate| match bias {
            Bias::Future => candidate <= calendar.now,
            _ => candidate > calendar.now,
        });
        if is_wrong_side {
            let reference = add(&calendar.now, Unit::Day, if bias == Bias::Future { 1 } else { -1 })?;
            anchor = parse_moment(day, &calendar.at(reference), bias)?.date;
        }
    }
    set_clock(&anchor, clock).map(Moment::time)
}

fn parse_single(atom: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    let today = calendar.today()?;
    let shifted = |days| add(&today, Unit::Day, days).map(Moment::day);
    match atom {
        "now" => return Some(Moment::time(calendar.now.clone())),
        "today" => return Some(Moment::day(today)),
        "tomorrow" => return shifted(1),
        "yesterday" => return shifted(-1),
        "noon" => return clock_moment((12, 0), calendar, bias),
        "midnight" => return clock_moment((0, 0), calendar, bias),
        _ => {}
    }
    if let Some(weekday) = weekday(atom) {
        return near_weekday(weekday, if bias == Bias::Past { "last" } else { "this" }, calendar);
    }
    if let Some(month) = month(atom) {
        return month_day(month, 1, calendar, bias);
    }
    date_atom(atom, calendar, bias)
}

fn parse_pair(a: &str, b: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    if let Some((month, day)) = named_day(a, b) {
        return month_day(month, day, calendar, bias);
    }
    if matches!(b, "am" | "pm") {
        if let Some((hour, minute)) = clock(a) {
            let hour = (1..=12).contains(&hour).then_some(hour % 12 + if b == "pm" { 12 } else { 0 })?;
            return clock_moment((hour, minute), calendar, bias);
        }
    }
    if !matches!(a, "this" | "next" | "last") {
        return None;
    }
    if let Some(weekday) = weekday(b) {
        return near_weekday(weekday, a, calendar);
    }
    if let Some(month) = month(b) {
        let bias = match a {
            "this" => Bias::Nearest,
            "last" => Bias::Past,
            _ => Bias::Future,
        };
        return month_day(month, 1, calendar, bias);
    }
    let (unit, count) = match b {
        _ if a == "this" => return None,
        "week" => (Unit::Day, 7),
        "month" => (Unit::Month, 1),
        "year" => (Unit::Year, 1),
        _ => return None,
    };
    add(&calendar.today()?, unit, if a == "next" { count } else { -count }).map(Moment::day)
}

/// A lone atom carrying its own separators: `14:00`, `2027-04-09`, `9/4`, `9/4/2027`, `9.4.27`.
fn date_atom(atom: &str, calendar: &Calendar, bias: Bias) -> Option<Moment> {
    if atom.contains(':') {
        return clock_moment(clock(atom)?, calendar, bias);
    }
    let separator = ['-', '/'].into_iter().find(|s| atom.contains(*s)).unwrap_or('.');
    let parts: Vec<&str> = atom.split(separator).filter(|p| !p.is_empty()).collect();
    let numbers = parts.iter().map(|p| p.parse::<i64>().ok()).collect::<Option<Vec<_>>>()?;
    let (year, month, day) = match (separator, &numbers[..]) {
        ('/', [month, day]) => return month_day(*month, *day, calendar, bias),
        ('/', [month, day, year]) => (full_year(*year), *month, *day),
        ('-', [year, month, day]) if *year > 31 => (*year, *month, *day),
        ('.', [day, month, year]) if matches!(parts[2].len(), 2 | 4) => (full_year(*year), *month, *day),
        _ => return None,
    };
    calendar.day(year, month, day).map(Moment::day)
}

fn clock_moment(clock: (i64, i64), calendar: &Calendar, bias: Bias) -> Option<Moment> {
    if !(0..24).contains(&clock.0) {
        return None;
    }
    let date = set_clock(&calendar.now, clock)?;
    let days = match bias {
        Bias::Future if date <= calendar.now => 1,
        Bias::Past if date > calendar.now => -1,
        _ => 0,
    };
    add(&date, Unit::Day, days).map(Moment::time)
}

/// `this` weekday may be today; `next` and `last` never are.
fn near_weekday(weekday: i64, which: &str, calendar: &Calendar) -> Option<Moment> {
    let today = calendar.today()?;
    let ahead = (weekday - weekday_number(&today)).rem_euclid(7);
    let days = match which {
        "last" => ahead - 7,
        "next" if ahead == 0 => 7,
        _ => ahead,
    };
    add(&today, Unit::Day, days).map(Moment::day)
}

// ---- Durations ----

#[derive(Clone, Copy)]
struct DurationUnit {
    seconds: f64,
    singular: &'static str,
}

impl DurationUnit {
    fn is_sub_day(self) -> bool {
        self.seconds < 86400.0
    }

    /// Whole calendar days for days and weeks, and elapsed time for anything shorter.
    fn measure(self, start: &Zoned, end: &Zoned) -> f64 {
        if self.is_sub_day() {
            return seconds_between(start, end) / self.seconds;
        }
        days_between(start, end) as f64 * 86400.0 / self.seconds
    }

    fn answer(self, value: f64) -> Answer {
        Answer::number(value, &format!(" {}{}", self.singular, if value.abs() == 1.0 { "" } else { "s" }))
    }
}

fn duration_unit(phrase: &str) -> Option<DurationUnit> {
    let (seconds, singular) = match phrase.split(' ').rfind(|w| !w.is_empty())? {
        "s" | "sec" | "secs" | "second" | "seconds" => (1.0, "second"),
        "min" | "mins" | "minute" | "minutes" => (60.0, "minute"),
        "h" | "hr" | "hrs" | "hour" | "hours" => (3600.0, "hour"),
        "d" | "day" | "days" => (86400.0, "day"),
        "wk" | "week" | "weeks" => (604_800.0, "week"),
        _ => return None,
    };
    Some(DurationUnit { seconds, singular })
}

#[derive(Clone, Copy)]
struct Duration {
    count: i64,
    unit: Unit,
    /// Weekend days are skipped rather than counted, so the result lands Monday to Friday.
    is_business: bool,
}

/// `1 year 2 months`, `1h 30min`, `100 week days`.
fn durations(phrase: &str) -> Option<Vec<Duration>> {
    let atoms = atomize(phrase);
    let mut rest = &atoms[..];
    let mut found = vec![];
    while let [amount, name, tail @ ..] = rest {
        rest = tail;
        let amount: f64 = amount.parse().ok()?;
        let mut is_business = is_business_day(name);
        if let Some(next) = tail.first().filter(|next| is_business_day(&format!("{name}{next}"))) {
            is_business = !next.is_empty();
            rest = &tail[1..];
        }
        let (unit, count) = match name.as_str() {
            _ if is_business => (Unit::Day, amount),
            "mo" | "month" | "months" => (Unit::Month, amount),
            "yr" | "year" | "years" => (Unit::Year, amount),
            name => {
                let unit = duration_unit(name)?;
                match unit.is_sub_day() {
                    true => (Unit::Second, amount * unit.seconds),
                    false if amount.fract() == 0.0 => (Unit::Day, amount * unit.seconds / 86400.0),
                    false => return None,
                }
            }
        };
        if count.fract() != 0.0 || count.abs() >= 9e15 {
            return None;
        }
        found.push(Duration { count: count as i64, unit, is_business });
    }
    (rest.is_empty() && !found.is_empty()).then_some(found)
}

fn is_business_day(name: &str) -> bool {
    matches!(name.strip_suffix('s').unwrap_or(name), "businessday" | "workday" | "workingday" | "weekday")
}

fn is_weekend(date: &Zoned) -> bool {
    matches!(weekday_number(date), 1 | 7)
}

/// Whole weeks jump at once; only the weekend alignment and remainder walk individual days.
fn add_business_days(date: &Zoned, count: i64) -> Option<Zoned> {
    if count.abs() > 10_000 {
        return None;
    }
    let step = if count < 0 { -1 } else { 1 };
    let mut left = count.abs();
    let mut cursor = date.clone();
    while left > 0 && is_weekend(&cursor) {
        cursor = add(&cursor, Unit::Day, step)?;
        left -= i64::from(!is_weekend(&cursor));
    }
    cursor = add(&cursor, Unit::Day, left / 5 * 7 * step)?;
    left %= 5;
    while left > 0 {
        cursor = add(&cursor, Unit::Day, step)?;
        left -= i64::from(!is_weekend(&cursor));
    }
    Some(cursor)
}

/// Weekdays from `start` up to `end`, whole weeks jumped so a long span stays cheap.
fn business_days(start: &Zoned, end: &Zoned) -> Option<i64> {
    let (first, last, sign) = if start <= end { (start, end, 1) } else { (end, start, -1) };
    let length = days_between(first, last);
    if length > 10_000 {
        return None;
    }
    let weekday = weekday_number(first);
    let rest = (0..length % 7).filter(|day| !matches!((weekday + day - 1) % 7 + 1, 1 | 7)).count();
    Some((length / 7 * 5 + rest as i64) * sign)
}

// ---- Words and numbers ----

/// Runs of letters and runs of numbers; `:`, `/`, `-` and `.` stay inside a number.
fn atomize(text: &str) -> Vec<String> {
    let mut atoms: Vec<String> = vec![];
    let mut current = String::new();
    let mut is_number = false;
    for c in text.chars() {
        let is_letter = c.is_alphabetic();
        let is_numeric = !is_letter && (c.is_numeric() || matches!(c, ':' | '/' | '-' | '.'));
        let breaks = (is_letter && is_number) || (is_numeric && !is_number);
        if (c == ' ' || breaks) && !current.is_empty() {
            atoms.push(std::mem::take(&mut current));
        }
        if c == ' ' {
            continue;
        }
        if current.is_empty() {
            is_number = is_numeric;
        }
        current.push(c);
    }
    if !current.is_empty() {
        atoms.push(current);
    }
    fold_ordinals(&atoms)
}

/// `the 29th of october` reads as `29 october`: the suffix, the `the` and the `of` say nothing.
fn fold_ordinals(atoms: &[String]) -> Vec<String> {
    let mut folded: Vec<String> = vec![];
    for (index, atom) in atoms.iter().enumerate() {
        let next = atoms.get(index + 1);
        let is_after_day = folded.last().is_some_and(|a| a.chars().all(char::is_numeric));
        let is_silent = match atom.as_str() {
            "st" | "nd" | "rd" | "th" => is_after_day,
            "of" => is_after_day && next.is_some_and(|n| month(n).is_some()),
            "the" => next.is_some_and(|n| n.starts_with(char::is_numeric)),
            _ => false,
        };
        if !is_silent {
            folded.push(atom.clone());
        }
    }
    folded
}

/// A day number, with the ordinal dot German and Austrian dates write: `28. aug`.
fn ordinal_day(atom: &str) -> Option<i64> {
    atom.strip_suffix('.').unwrap_or(atom).parse().ok()
}

fn clock(atom: &str) -> Option<(i64, i64)> {
    let (hour, minute) = atom.split_once(':').unwrap_or((atom, "0"));
    let minute = minute.parse().ok().filter(|m| (0..60).contains(m))?;
    Some((hour.parse().ok()?, minute))
}

/// `9am`, `5:30pm`, `14:00` as a wall clock.
fn meridiem_clock(text: &str) -> Option<(i64, i64)> {
    match text {
        "noon" => return Some((12, 0)),
        "midnight" => return Some((0, 0)),
        _ => {}
    }
    for (half, hours) in [("am", 0), ("pm", 12)] {
        if let Some(body) = text.strip_suffix(half) {
            let (hour, minute) = clock(body.trim())?;
            return (1..=12).contains(&hour).then_some((hour % 12 + hours, minute));
        }
    }
    clock(text.trim()).filter(|(hour, _)| (0..24).contains(hour))
}

/// A two-digit year the way date pickers expand it; longer years pass through.
fn full_year(year: i64) -> i64 {
    match year {
        100.. => year,
        ..=68 => 2000 + year,
        _ => 1900 + year,
    }
}

fn month(name: &str) -> Option<i64> {
    Some(match name {
        "january" | "jan" => 1,
        "february" | "feb" => 2,
        "march" | "mar" => 3,
        "april" | "apr" => 4,
        "may" => 5,
        "june" | "jun" => 6,
        "july" | "jul" => 7,
        "august" | "aug" => 8,
        "september" | "sep" | "sept" => 9,
        "october" | "oct" => 10,
        "november" | "nov" => 11,
        "december" | "dec" => 12,
        _ => return None,
    })
}

fn weekday(name: &str) -> Option<i64> {
    Some(match name {
        "sunday" | "sun" => 1,
        "monday" | "mon" => 2,
        "tuesday" | "tue" | "tues" => 3,
        "wednesday" | "wed" => 4,
        "thursday" | "thu" | "thurs" => 5,
        "friday" | "fri" => 6,
        "saturday" | "sat" => 7,
        _ => return None,
    })
}

// ---- Facts about a date ----

#[derive(Clone, Copy, PartialEq)]
enum Fact {
    Week,
    DayOfYear,
    Age,
    Weekday,
    WeekOfMonth,
    DayOfMonth,
}

/// Longest first, so `what week number is it` is not read as `what week`.
const FACTS: [(&str, Fact); 22] = [
    ("what day of the year is it", Fact::DayOfYear), ("what day of year is it", Fact::DayOfYear),
    ("what week number is it", Fact::Week), ("what week of the year is it", Fact::Week),
    ("what week is it", Fact::Week), ("current week number", Fact::Week), ("week of the year", Fact::Week),
    ("week of year", Fact::Week), ("week of the month", Fact::WeekOfMonth),
    ("week of month", Fact::WeekOfMonth), ("day of the month", Fact::DayOfMonth),
    ("day of month", Fact::DayOfMonth), ("day of the year", Fact::DayOfYear),
    ("day of the week", Fact::Weekday), ("week number", Fact::Week), ("day of year", Fact::DayOfYear),
    ("day number", Fact::DayOfYear), ("weekday", Fact::Weekday), ("born on", Fact::Age), ("born", Fact::Age),
    ("age of", Fact::Age), ("age", Fact::Age),
];

/// Questions about a date rather than arithmetic on it: `week number`, `age 1990-05-03`.
pub fn fact(raw: &str, calendar: &Calendar) -> Option<CalcResult> {
    if raw.len() > 64 || !raw.contains(' ') {
        return None;
    }
    let query = raw.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    if let Some(answer) = period_count(&query, calendar).or_else(|| week_span(&query, calendar)) {
        return Some(answer);
    }
    // The phrase must end the query or be followed by a word, so `ages` and `agent` are not `age`.
    let (rest, fact) = FACTS.iter().find_map(|(phrase, fact)| {
        let rest = query.strip_prefix(phrase)?;
        (rest.is_empty() || rest.starts_with(' ')).then_some((rest.trim(), *fact))
    })?;
    let mut rest = rest;
    if fact != Fact::Age {
        for lead in ["of ", "for ", "on "] {
            rest = rest.strip_prefix(lead).unwrap_or(rest);
        }
    }
    let date = match rest {
        "" if fact == Fact::Age => return None,
        "" => calendar.today()?,
        rest => day(rest, calendar)?,
    };
    let full = format!("{}, {} {}, {}", weekday_name(&date), date.day(), month_name(&date), date.year());
    let card = |badge, value: i64| {
        Some(CalcResult::new(&query, Answer::number(value as f64, "")).badges(&full, badge))
    };
    match fact {
        Fact::Week => card("Week of the Year", calendar.week_of_year(&date)?),
        Fact::DayOfYear => card("Day of the Year", date.day_of_year().into()),
        Fact::WeekOfMonth => card("Week of the Month", calendar.week_of_month(&date)?),
        Fact::DayOfMonth => card("Day of the Month", date.day().into()),
        Fact::Weekday => {
            let name = weekday_name(&date);
            let day = full.split_once(", ").map_or("", |(_, day)| day);
            Some(CalcResult::new(&query, Answer::text(name)).badges(day, "Day of the Week"))
        }
        Fact::Age => {
            // A year has to be written, because a bare `3 may` could be any birth year.
            let writes_year = rest.split(|c: char| !c.is_ascii_digit()).any(|run| run.len() >= 4);
            if !writes_year || date > calendar.now {
                return None;
            }
            let had_birthday = (calendar.now.month(), calendar.now.day()) >= (date.month(), date.day());
            let years = calendar.now.year() - date.year() - i16::from(!had_birthday);
            let answer = Answer::number(years.into(), if years == 1 { " year" } else { " years" });
            Some(CalcResult::new(&query, answer).badges(&full, "Age"))
        }
    }
}

fn week_span(query: &str, calendar: &Calendar) -> Option<CalcResult> {
    let words: Vec<&str> = query.split(' ').collect();
    let (week, year) = match words[..] {
        ["week", week] => (week, week_year(calendar)?),
        ["week", week, year] => (week, year.parse().ok()?),
        _ => return None,
    };
    let week = week.parse().ok().filter(|w| (1..=53).contains(w))?;
    let start = calendar.week(Some(year).filter(|y| (1..=9999).contains(y))?, week)?;
    let end = add(&start, Unit::Day, 6)?;
    let text = format!("{} – {}, {}", short(&start), short(&end), end.year());
    Some(CalcResult::new(query, Answer::text(&text)).badges(&year.to_string(), "Week of the Year"))
}

/// The year the current week counts towards, which can differ around New Year.
fn week_year(calendar: &Calendar) -> Option<i64> {
    let year = i64::from(calendar.now.year());
    let week = calendar.week_of_year(&calendar.now)?;
    Some(match (calendar.now.month(), week) {
        (12, 1) => year + 1,
        (1, 52..) => year - 1,
        _ => year,
    })
}

/// `days left in the year`, `workdays in march`.
fn period_count(query: &str, calendar: &Calendar) -> Option<CalcResult> {
    let (unit, rest) = query.split_once(' ')?;
    let unit = match unit {
        "seconds" | "second" | "minutes" | "minute" | "mins" | "hours" | "hour" | "hrs" | "days" | "day"
        | "weeks" | "week" => SpanUnit::Duration(duration_unit(unit)?),
        "workdays" | "workday" | "weekdays" | "businessdays" => SpanUnit::Workdays,
        _ => return None,
    };
    let left = rest.strip_prefix("left ").or_else(|| rest.strip_prefix("remaining "));
    let (start, end, label) = period(left.unwrap_or(rest).strip_prefix("in ")?, calendar)?;
    let now = &calendar.now;
    let from = match left {
        Some(_) if start < *now => {
            if *now >= end {
                return None;
            }
            // Calendar units count whole days, so what remains of today is never part of them.
            match unit {
                SpanUnit::Duration(unit) if unit.is_sub_day() => now.clone(),
                _ => add(&calendar.today()?, Unit::Day, 1)?,
            }
        }
        _ => start,
    };
    let answer = match unit {
        SpanUnit::Duration(unit) => unit.answer(unit.measure(&from, &end)),
        SpanUnit::Workdays => {
            let count = business_days(&from, &end)?;
            Answer::number(count as f64, if count == 1 { " workday" } else { " workdays" })
        }
    };
    Some(CalcResult::new(query, answer).badges(&label, if left.is_some() { "Remaining" } else { "Total" }))
}

/// Where a named period starts and ends, and what to call it.
fn period(phrase: &str, calendar: &Calendar) -> Option<(Zoned, Zoned, String)> {
    let now = calendar.now.clone();
    let (unit, date) = match phrase {
        "the year" | "this year" | "year" => (Unit::Year, now),
        "the month" | "this month" | "month" => (Unit::Month, now),
        "today" | "the day" => (Unit::Day, now),
        _ => match phrase.parse().ok().filter(|_| phrase.len() == 4) {
            Some(year) => (Unit::Year, calendar.day(year, 1, 1)?),
            // The month's first day names it, so a bare `february` takes the nearest year.
            None => (Unit::Month, day(&format!("1 {phrase}"), calendar)?),
        },
    };
    let start = period_start(&date, unit, calendar)?;
    let end = add(&start, unit, 1)?;
    let label = match unit {
        Unit::Year => start.year().to_string(),
        Unit::Month => format!("{} {}", month_name(&start), start.year()),
        _ => format!("{}, {} {}", weekday_name(&start), start.day(), month_name(&start)),
    };
    Some((start, end, label))
}
