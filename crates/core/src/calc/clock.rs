//! Calendar arithmetic for the date and time zone phrases, on top of `jiff`. In Tinycast this is
//! Foundation's `Calendar`; the wording comes from Dates/CalcDateFormatters.swift.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Span, Timestamp, ZonedDateTime as Zoned};
use serde::{Deserialize, Serialize};

/// How this person's clock and calendar read. Windows has a setting for each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Clock {
    /// An IANA name such as "Europe/Lisbon". `None` follows the computer.
    pub zone: Option<String>,
    /// `17:30` rather than `5:30 PM`.
    pub hour24: bool,
    /// 1 is Sunday, 2 is Monday, up to 7 for Saturday.
    pub first_weekday: u8,
    /// How many days of January week 1 needs: 1 in the US, 4 in most of Europe.
    pub min_days_in_first_week: u8,
}

impl Default for Clock {
    fn default() -> Self {
        Self { zone: None, hour24: false, first_weekday: 1, min_days_in_first_week: 1 }
    }
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// The moment a query is asked at, in one zone.
#[derive(Clone)]
pub struct Calendar {
    pub now: Zoned,
    hour24: bool,
    first_weekday: i64,
    min_days: i64,
}

impl Calendar {
    /// `now` is Unix seconds.
    pub fn new(clock: &Clock, now: f64) -> Option<Self> {
        let zone = match &clock.zone {
            Some(name) => TimeZone::get(name).ok()?,
            None => TimeZone::system(),
        };
        let now = Timestamp::from_microsecond((now * 1e6).round() as i64).ok()?;
        Some(Self {
            now: now.to_zoned_datetime(zone),
            hour24: clock.hour24,
            first_weekday: i64::from(clock.first_weekday.clamp(1, 7)),
            min_days: i64::from(clock.min_days_in_first_week.clamp(1, 7)),
        })
    }

    pub fn zone(&self) -> &TimeZone {
        self.now.time_zone()
    }

    pub fn in_zone(&self, zone: &TimeZone) -> Self {
        Self { now: self.now.with_time_zone(zone.clone()), ..self.clone() }
    }

    pub fn at(&self, now: Zoned) -> Self {
        Self { now, ..self.clone() }
    }

    pub fn today(&self) -> Option<Zoned> {
        self.now.start_of_day().ok()
    }

    pub fn moment(&self, timestamp: Timestamp) -> Zoned {
        timestamp.to_zoned_datetime(self.zone().clone())
    }

    /// The start of a day, or `None` when there is no such date.
    pub fn day(&self, year: i64, month: i64, day: i64) -> Option<Zoned> {
        let date = Date::new(year.try_into().ok()?, month.try_into().ok()?, day.try_into().ok()?).ok()?;
        self.start(date)
    }

    fn start(&self, date: Date) -> Option<Zoned> {
        date.to_zoned_datetime(self.zone().clone()).ok()
    }

    fn week_one(&self, first_of_period: Date) -> Option<Date> {
        let lead = (weekday(first_of_period) - self.first_weekday).rem_euclid(7);
        let start = first_of_period.checked_sub(Span::new().days(lead)).ok()?;
        if 7 - lead < self.min_days { start.checked_add(Span::new().days(7)).ok() } else { Some(start) }
    }

    pub fn week_of_year(&self, date: &Zoned) -> Option<i64> {
        let date = date.date();
        let first = |year: i16| self.week_one(Date::new(year, 1, 1).ok()?);
        let start = [date.year() + 1, date.year(), date.year() - 1]
            .into_iter()
            .filter_map(first)
            .find(|start| *start <= date)?;
        Some(days(start, date) / 7 + 1)
    }

    pub fn week_of_month(&self, date: &Zoned) -> Option<i64> {
        let date = date.date();
        Some(days(self.week_one(date.first_of_month())?, date).div_euclid(7) + 1)
    }

    /// The first day of a numbered week, unless the year has no such week.
    pub fn week(&self, year: i64, week: i64) -> Option<Zoned> {
        let first = self.week_one(Date::new(year.try_into().ok()?, 1, 1).ok()?)?;
        let start = self.start(first.checked_add(Span::new().days((week - 1) * 7)).ok()?)?;
        (self.week_of_year(&start)? == week).then_some(start)
    }

    /// The day of a weekday inside the week `date` is in.
    pub fn weekday_in_week(&self, date: &Zoned, wanted: i64) -> Option<Zoned> {
        let back = (weekday(date.date()) - self.first_weekday).rem_euclid(7);
        add(&date.start_of_day().ok()?, Unit::Day, (wanted - self.first_weekday).rem_euclid(7) - back)
    }

    pub fn clock(&self, date: &Zoned) -> String {
        let (hour, minute, second) = (date.hour(), date.minute(), date.second());
        let seconds = if second == 0 { String::new() } else { format!(":{second:02}") };
        if self.hour24 {
            return format!("{hour:02}:{minute:02}{seconds}");
        }
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02}{seconds} {half}", (hour + 11) % 12 + 1)
    }

    /// `24 July`, with the year when it isn't this one.
    pub fn date(&self, date: &Zoned) -> String {
        let text = day_and_month(date);
        if date.year() == self.now.year() { text } else { format!("{text}, {}", date.year()) }
    }

    /// `Friday, 24 July`.
    pub fn dated(&self, date: &Zoned) -> String {
        format!("{}, {}", weekday_name(date), self.date(date))
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Unit {
    Second,
    Day,
    Month,
    Year,
}

/// Days, months and years keep the time on the clock; seconds count real time.
pub fn add(date: &Zoned, unit: Unit, count: i64) -> Option<Zoned> {
    let span = Span::new();
    let span = match unit {
        Unit::Second => span.try_seconds(count),
        Unit::Day => span.try_days(count),
        Unit::Month => span.try_months(count),
        Unit::Year => span.try_years(count),
    };
    date.checked_add(span.ok()?).ok()
}

/// That day at this time, unless the clocks skip it.
pub fn set_clock(date: &Zoned, (hour, minute): (i64, i64)) -> Option<Zoned> {
    let wanted = date.date().at(hour.try_into().ok()?, minute.try_into().ok()?, 0, 0);
    wanted.to_zoned_datetime(date.time_zone().clone()).ok().filter(|found| found.datetime() == wanted)
}

fn days(from: Date, to: Date) -> i64 {
    from.until(to).map_or(0, |span| i64::from(span.get_days()))
}

pub fn days_between(from: &Zoned, to: &Zoned) -> i64 {
    days(from.date(), to.date())
}

pub fn seconds_between(from: &Zoned, to: &Zoned) -> f64 {
    (to.timestamp().as_nanosecond() - from.timestamp().as_nanosecond()) as f64 / 1e9
}

fn weekday(date: Date) -> i64 {
    i64::from(date.weekday().to_sunday_one_offset())
}

/// 1 is Sunday.
pub fn weekday_number(date: &Zoned) -> i64 {
    weekday(date.date())
}

pub fn weekday_name(date: &Zoned) -> &'static str {
    WEEKDAYS[weekday_number(date) as usize - 1]
}

pub fn month_name(date: &Zoned) -> &'static str {
    MONTHS[date.month() as usize - 1]
}

pub fn day_and_month(date: &Zoned) -> String {
    format!("{} {}", date.day(), month_name(date))
}

/// `Sun, 25 Oct`.
pub fn short(date: &Zoned) -> String {
    format!("{}, {} {}", &weekday_name(date)[..3], date.day(), &month_name(date)[..3])
}
