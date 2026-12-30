//! Ported from Tinycast: CalculatorEngine/Dates/CalcHolidays.swift. Named days on one date
//! everywhere, fixed or derived; country-specific ones stay out, as in workdays.

use super::clock::{add, Calendar, Unit};
use icu_calendar::cal::{ChineseTraditional, Hebrew, Hijri};
use icu_calendar::types::Month;
use icu_calendar::{Date, Iso};
use jiff::ZonedDateTime as Zoned;

/// The words that mark a holiday, so the date grammar notices one without trying every name.
pub const SIGNAL_WORDS: [&str; 20] = [
    "christmas", "xmas", "boxing", "nye", "halloween", "valentines", "orthodox", "easter", "pascha",
    "chinese", "lunar", "spring", "ramadan", "eid", "fitr", "adha", "azha", "hanukkah", "chanukah",
    "hanukah",
];

enum Holiday {
    Fixed(i64, i64),
    Easter(i64),
    OrthodoxEaster(i64),
    ChineseNewYear(i64),
    /// Month and day of the Islamic year, and an offset in days.
    Islamic(u8, u8, i64),
    Hanukkah(i64),
}

fn named(phrase: &str) -> Option<Holiday> {
    use Holiday::*;
    Some(match phrase {
        "christmas" | "christmas day" | "xmas" => Fixed(12, 25),
        "christmas eve" => Fixed(12, 24),
        "boxing day" => Fixed(12, 26),
        "new year" | "new years" | "new years day" => Fixed(1, 1),
        "new years eve" | "nye" => Fixed(12, 31),
        "halloween" => Fixed(10, 31),
        "valentines" | "valentines day" | "saint valentines day" => Fixed(2, 14),
        "orthodox christmas" | "orthodox christmas day" => Fixed(1, 7),
        "easter" | "easter sunday" => Easter(0),
        "good friday" | "holy friday" => Easter(-2),
        "holy saturday" | "easter saturday" | "easter eve" => Easter(-1),
        "easter monday" => Easter(1),
        "orthodox easter" | "orthodox easter sunday" | "orthodox pascha" => OrthodoxEaster(0),
        "orthodox good friday" => OrthodoxEaster(-2),
        "chinese new year" | "lunar new year" | "spring festival" => ChineseNewYear(0),
        "chinese new years eve" | "lunar new years eve" => ChineseNewYear(-1),
        "ramadan" | "ramadan start" | "start of ramadan" => Islamic(9, 1, 0),
        "ramadan end" | "end of ramadan" => Islamic(10, 1, -1),
        "eid al fitr" | "eid al-fitr" | "eid ul fitr" | "eid ul-fitr" | "eid-ul-fitr" => Islamic(10, 1, 0),
        "eid al adha" | "eid al-adha" | "eid ul adha" | "eid ul-adha" | "eid-ul-adha" | "eid ul azha"
        | "eid ul-azha" | "eid-ul-azha" => Islamic(12, 10, 0),
        "hanukkah" | "chanukah" | "hanukah" | "start of hanukkah" | "hanukkah start" => Hanukkah(0),
        "end of hanukkah" | "hanukkah end" => Hanukkah(8),
        _ => return None,
    })
}

pub fn is_holiday(phrase: &str) -> bool {
    named(phrase).is_some()
}

/// Islamic months begin at a sighted crescent, so the computed day can be a day off locally.
pub fn mentions_sighted_day(query: &str) -> bool {
    query
        .to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .any(|word| matches!(word, "ramadan" | "eid" | "fitr" | "adha" | "azha"))
}

/// The holiday's day in Gregorian `year`; the first if it recurs.
pub fn date(phrase: &str, year: i64, calendar: &Calendar) -> Option<Zoned> {
    let holiday = named(phrase).filter(|_| (1583..=9999).contains(&year))?;
    let (date, offset) = match holiday {
        Holiday::Fixed(month, day) => (calendar.day(year, month, day)?, 0),
        Holiday::Easter(offset) => {
            let (month, day) = gregorian_easter(year);
            (calendar.day(year, month, day)?, offset)
        }
        Holiday::OrthodoxEaster(offset) => {
            let (month, day) = julian_easter(year);
            // The Julian calendar runs this many days behind the Gregorian in that century.
            (calendar.day(year, month, day)?, offset + year / 100 - year / 400 - 2)
        }
        Holiday::ChineseNewYear(offset) => {
            let chinese = ChineseTraditional::new();
            let march = Date::try_new_iso(year as i32, 3, 1).ok()?.to_calendar(chinese);
            let start = Date::try_new(march.year().extended_year().into(), Month::new(1), 1, chinese);
            (gregorian(start.ok()?.to_calendar(Iso), calendar)?, offset)
        }
        Holiday::Islamic(month, day, offset) => {
            let islamic = Hijri::new_umm_al_qura();
            let opening = Date::try_new_iso(year as i32, 1, 1).ok()?.to_calendar(islamic).year().extended_year();
            return (opening..=opening + 1).find_map(|islamic_year| {
                let start = Date::try_new(islamic_year.into(), Month::new(month), day, islamic).ok()?;
                let date = add(&gregorian(start.to_calendar(Iso), calendar)?, Unit::Day, offset)?;
                (i64::from(date.year()) == year).then_some(date)
            });
        }
        Holiday::Hanukkah(offset) => {
            // The first candle is lit on the evening of 24 Kislev, the third month from Tishri.
            let eve = Date::try_new((year as i32 + 3761).into(), Month::new(3), 24, Hebrew::new()).ok()?;
            (gregorian(eve.to_calendar(Iso), calendar)?, offset)
        }
    };
    add(&date, Unit::Day, offset)
}

fn gregorian(date: Date<Iso>, calendar: &Calendar) -> Option<Zoned> {
    calendar.day(date.year().extended_year().into(), date.month().ordinal.into(), date.day_of_month().0.into())
}

/// The Anonymous Gregorian algorithm (Meeus/Jones/Butcher).
fn gregorian_easter(year: i64) -> (i64, i64) {
    let a = year % 19;
    let (b, c) = (year / 100, year % 100);
    let (d, e) = (b / 4, b % 4);
    let g = (b - (b + 8) / 25 + 1) / 3;
    let h = (19 * a + b - d - g + 15) % 30;
    let (i, k) = (c / 4, c % 4);
    let l = (32 + 2 * e + 2 * i - h - k) % 7;
    let m = (a + 11 * h + 22 * l) / 451;
    let f = h + l - 7 * m + 114;
    (f / 31, f % 31 + 1)
}

/// Meeus's Julian algorithm: the Orthodox Easter date, still written in the Julian calendar.
fn julian_easter(year: i64) -> (i64, i64) {
    let d = (19 * (year % 19) + 15) % 30;
    let e = (2 * (year % 4) + 4 * (year % 7) - d + 34) % 7;
    let f = d + e + 114;
    (f / 31, f % 31 + 1)
}
