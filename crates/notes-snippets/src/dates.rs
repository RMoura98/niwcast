//! Dates for snippets. Patterns follow Unicode's (`yyyy-MM-dd`), as Tinycast's do through DateFormatter.
//! Month and day names and the default formats come from Windows, so they match the person's own settings.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    Date,
    Time,
    DateTime,
    Weekday,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Minute,
    Hour,
    Day,
    Month,
    Year,
}

/// Local wall-clock time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// Days since 1970-01-01, and back. Howard Hinnant's algorithms (public domain).
fn days(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from((m + 9) % 12);
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + doe - 719_468
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

fn month_length(y: i64, m: u32) -> u32 {
    let next = if m == 12 { days(y + 1, 1, 1) } else { days(y, m + 1, 1) };
    (next - days(y, m, 1)) as u32
}

impl Moment {
    pub fn from_unix(seconds: i64) -> Self {
        let (year, month, day) = civil(seconds.div_euclid(86_400));
        let s = seconds.rem_euclid(86_400) as u32;
        Self { year, month, day, hour: s / 3600, minute: s / 60 % 60, second: s % 60 }
    }

    /// 0 is Sunday.
    pub fn weekday(&self) -> u32 {
        (days(self.year, self.month, self.day) + 4).rem_euclid(7) as u32
    }

    /// None when the result leaves the years 1601 to 9999, which is what Windows can format.
    pub fn plus(&self, unit: Unit, amount: i64) -> Option<Self> {
        let moved = match unit {
            Unit::Month | Unit::Year => {
                let months = amount.checked_mul(if unit == Unit::Year { 12 } else { 1 })?;
                let total = (self.year * 12 + i64::from(self.month) - 1).checked_add(months)?;
                let (year, month) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
                if !(1601..=9999).contains(&year) {
                    return None;
                }
                // 31 January plus a month is the last day of February.
                Self { year, month, day: self.day.min(month_length(year, month)), ..*self }
            }
            _ => {
                let size = match unit {
                    Unit::Minute => 60,
                    Unit::Hour => 3600,
                    _ => 86_400,
                };
                let now = days(self.year, self.month, self.day) * 86_400
                    + i64::from(self.hour * 3600 + self.minute * 60 + self.second);
                Self::from_unix(now.checked_add(amount.checked_mul(size)?).filter(|s| s.abs() < 1 << 40)?)
            }
        };
        (1601..=9999).contains(&moved.year).then_some(moved)
    }
}

/// Where names and default formats come from. `locale` is a tag such as `fr-FR`, or None for the person's own.
pub trait Locales {
    fn style(&self, at: &Moment, style: Style, locale: Option<&str>) -> String;
    /// `month` is 1 to 12.
    fn month(&self, month: u32, short: bool) -> String;
    /// `day` is 0 to 6 from Sunday.
    fn weekday(&self, day: u32, short: bool) -> String;
    fn half(&self, afternoon: bool) -> String;
}

/// American English, for tests and for systems other than Windows.
pub struct English;

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];
const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

fn cut(name: &str, short: bool) -> String {
    if short { name[..3].into() } else { name.into() }
}

impl Locales for English {
    fn style(&self, at: &Moment, style: Style, _: Option<&str>) -> String {
        let pattern = match style {
            Style::Date => "MMM d, yyyy",
            Style::Time => "h:mm a",
            Style::DateTime => "MMM d, yyyy 'at' h:mm a",
            Style::Weekday => "EEEE",
        };
        format(at, pattern, self)
    }
    fn month(&self, month: u32, short: bool) -> String {
        cut(MONTHS[(month as usize + 11) % 12], short)
    }
    fn weekday(&self, day: u32, short: bool) -> String {
        cut(DAYS[day as usize % 7], short)
    }
    fn half(&self, afternoon: bool) -> String {
        if afternoon { "PM" } else { "AM" }.into()
    }
}

pub fn format(at: &Moment, pattern: &str, names: &dyn Locales) -> String {
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            // 'text' is literal, and '' is one quote.
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' {
                    if chars.get(i + 1) != Some(&'\'') {
                        break;
                    }
                    i += 1;
                }
                out.push(chars[i]);
                i += 1;
            }
            i += 1;
            continue;
        }
        let n = chars[i..].iter().take_while(|x| **x == c).count();
        i += n;
        // Wide enough for anyone, and no way to ask for a gigabyte of zeros.
        let pad = |value: i64| format!("{value:0width$}", width = n.min(9));
        match c {
            'y' | 'Y' | 'u' if n == 2 => out += &format!("{:02}", at.year.rem_euclid(100)),
            'y' | 'Y' | 'u' => out += &pad(at.year),
            'Q' | 'q' => out += &pad(i64::from((at.month - 1) / 3 + 1)),
            'M' | 'L' if n >= 3 => out += &names.month(at.month, n == 3),
            'M' | 'L' => out += &pad(at.month.into()),
            'd' => out += &pad(at.day.into()),
            'D' => out += &pad(days(at.year, at.month, at.day) - days(at.year, 1, 1) + 1),
            'E' | 'e' | 'c' => out += &names.weekday(at.weekday(), n <= 3),
            'a' => out += &names.half(at.hour >= 12),
            'H' => out += &pad(at.hour.into()),
            'k' => out += &pad(if at.hour == 0 { 24 } else { at.hour.into() }),
            'K' => out += &pad((at.hour % 12).into()),
            'h' => out += &pad(if at.hour % 12 == 0 { 12 } else { (at.hour % 12).into() }),
            'm' => out += &pad(at.minute.into()),
            's' => out += &pad(at.second.into()),
            _ => out.extend(std::iter::repeat_n(c, n)),
        }
    }
    out
}

#[cfg(windows)]
pub use win::{now, System};
#[cfg(not(windows))]
pub use English as System;

/// UTC, since this branch only runs in tests.
#[cfg(not(windows))]
pub fn now() -> Moment {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    Moment::from_unix(since.as_secs() as i64)
}

#[cfg(windows)]
mod win {
    use super::{Locales, Moment, Style};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::SYSTEMTIME;
    use windows::Win32::Globalization::{
        GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, DATE_SHORTDATE, LOCALE_SABBREVDAYNAME1,
        LOCALE_SABBREVMONTHNAME1, LOCALE_SAM, LOCALE_SDAYNAME1, LOCALE_SMONTHNAME1, LOCALE_SPM, TIME_NOSECONDS,
    };
    use windows::Win32::System::SystemInformation::GetLocalTime;

    pub fn now() -> Moment {
        // SAFETY: no arguments.
        let t = unsafe { GetLocalTime() };
        Moment {
            year: t.wYear.into(),
            month: t.wMonth.into(),
            day: t.wDay.into(),
            hour: t.wHour.into(),
            minute: t.wMinute.into(),
            second: t.wSecond.into(),
        }
    }

    pub struct System;

    fn text(buffer: &[u16], len: i32) -> String {
        // `len` counts the closing NUL, and is 0 on failure.
        String::from_utf16_lossy(&buffer[..(len.max(1) - 1) as usize])
    }

    fn info(kind: u32) -> String {
        let mut buffer = [0u16; 128];
        // SAFETY: Windows is given the buffer's true length. A null name means the person's own locale.
        let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
        text(&buffer, len)
    }

    impl Locales for System {
        fn style(&self, at: &Moment, style: Style, locale: Option<&str>) -> String {
            let name = locale.map(|l| l.encode_utf16().chain([0]).collect::<Vec<u16>>());
            let name = name.as_ref().map_or(PCWSTR::null(), |n| PCWSTR(n.as_ptr()));
            let time = SYSTEMTIME {
                wYear: at.year as u16,
                wMonth: at.month as u16,
                wDayOfWeek: at.weekday() as u16,
                wDay: at.day as u16,
                wHour: at.hour as u16,
                wMinute: at.minute as u16,
                wSecond: at.second as u16,
                wMilliseconds: 0,
            };
            let date = |format: PCWSTR| {
                let mut buffer = [0u16; 128];
                let flags = if format.is_null() { DATE_SHORTDATE } else { Default::default() };
                // SAFETY: every pointer is null or a NUL-terminated string that outlives the call.
                let len =
                    unsafe { GetDateFormatEx(name, flags, Some(&time), format, Some(&mut buffer), PCWSTR::null()) };
                text(&buffer, len)
            };
            let clock = || {
                let mut buffer = [0u16; 128];
                // SAFETY: as above.
                let len =
                    unsafe { GetTimeFormatEx(name, TIME_NOSECONDS, Some(&time), PCWSTR::null(), Some(&mut buffer)) };
                text(&buffer, len)
            };
            match style {
                Style::Date => date(PCWSTR::null()),
                Style::Time => clock(),
                Style::DateTime => format!("{} {}", date(PCWSTR::null()), clock()),
                Style::Weekday => date(windows::core::w!("dddd")),
            }
        }
        fn month(&self, month: u32, short: bool) -> String {
            info(if short { LOCALE_SABBREVMONTHNAME1 } else { LOCALE_SMONTHNAME1 } + month - 1)
        }
        fn weekday(&self, day: u32, short: bool) -> String {
            // Windows counts from Monday.
            info(if short { LOCALE_SABBREVDAYNAME1 } else { LOCALE_SDAYNAME1 } + (day + 6) % 7)
        }
        fn half(&self, afternoon: bool) -> String {
            info(if afternoon { LOCALE_SPM } else { LOCALE_SAM })
        }
    }

    #[test]
    fn windows_formats() {
        let at = Moment { year: 2026, month: 7, day: 24, hour: 13, minute: 5, second: 0 };
        assert_eq!(System.style(&at, Style::Date, Some("fr-FR")), "24/07/2026");
        assert_eq!(System.style(&at, Style::Weekday, Some("en-US")), "Friday");
        assert!(!System.month(12, false).is_empty() && !System.weekday(0, true).is_empty());
        assert!(now().year >= 2024);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Moment = Moment { year: 2026, month: 7, day: 24, hour: 13, minute: 5, second: 9 };

    #[test]
    fn arithmetic() {
        assert_eq!(AT.weekday(), 5);
        let end = Moment { month: 1, day: 31, ..AT };
        assert_eq!((end.plus(Unit::Month, 1).unwrap().month, end.plus(Unit::Month, 1).unwrap().day), (2, 28));
        assert_eq!(AT.plus(Unit::Hour, 11).unwrap().day, 25);
        assert_eq!(AT.plus(Unit::Day, -205).unwrap(), Moment { year: 2025, month: 12, day: 31, ..AT });
        assert_eq!(AT.plus(Unit::Year, i64::MAX), None);
        assert_eq!(AT.plus(Unit::Day, i64::MAX), None);
        for day in [-800_000, -1, 0, 59, 11_016, 20_000] {
            let (y, m, d) = civil(day);
            assert_eq!(days(y, m, d), day);
        }
    }

    #[test]
    fn patterns() {
        let f = |p| format(&AT, p, &English);
        assert_eq!(f("yyyy-MM-dd HH:mm:ss"), "2026-07-24 13:05:09");
        assert_eq!(f("EEEE d MMMM yy, h a"), "Friday 24 July 26, 1 PM");
        assert_eq!(f("'day' d 'o''clock' ''"), "day 24 o'clock '");
        assert_eq!(f("D Q"), "205 3");
    }
}
