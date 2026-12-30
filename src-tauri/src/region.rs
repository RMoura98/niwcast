//! The clock, calendar, number format and currency the person chose in Windows Settings, for the calculator.
use niwcast_core::calc::{Clock, NumberFormat};

pub struct Region {
    pub clock: Clock,
    pub format: NumberFormat,
    /// Such as `NOK`: what a lone `20 usd` converts to.
    pub currency: Option<String>,
}

#[cfg(windows)]
pub fn read() -> Region {
    let key = windows_registry::CURRENT_USER.open(r"Control Panel\International").ok();
    let text = |name: &str| key.as_ref().and_then(|k| k.get_string(name).ok());
    let number = |name: &str| text(name).and_then(|v| v.trim().parse::<u8>().ok());
    Region {
        clock: clock(number("iTime"), number("iFirstDayOfWeek"), number("iFirstWeekOfYear")),
        format: format(text("sDecimal").as_deref(), text("sThousand").as_deref()),
        currency: text("sIntlSymbol").and_then(|v| currency(&v)),
    }
}

#[cfg(not(windows))]
pub fn read() -> Region {
    Region { clock: clock(None, None, None), format: format(None, None), currency: None }
}

/// Whether transparency effects are on in Windows. Without them there is no blur, only a flat grey.
#[cfg(windows)]
pub fn see_through() -> bool {
    let key = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    key.and_then(|k| k.get_u32("EnableTransparency")).map_or(true, |on| on != 0)
}

#[cfg(not(windows))]
pub fn see_through() -> bool {
    true
}

/// Windows counts weekdays from Monday as 0, and names three rules for week 1:
/// the one with January 1, the first full one, and the first with four days.
fn clock(hour24: Option<u8>, first_day: Option<u8>, first_week: Option<u8>) -> Clock {
    let usual = Clock::default();
    Clock {
        hour24: hour24.map_or(usual.hour24, |v| v == 1),
        first_weekday: first_day.filter(|d| *d < 7).map_or(usual.first_weekday, |d| (d + 1) % 7 + 1),
        min_days_in_first_week: match first_week {
            Some(1) => 7,
            Some(2) => 4,
            _ => 1,
        },
        ..usual
    }
}

fn format(decimal: Option<&str>, thousands: Option<&str>) -> NumberFormat {
    let first = |text: Option<&str>| text.and_then(|t| t.chars().next());
    // A plain space between thousands would read as two numbers, so it is written as Windows' other one.
    let thousands = first(thousands).map(|c| if c == ' ' { '\u{a0}' } else { c });
    first(decimal).and_then(|d| NumberFormat::new(d, thousands, 3, None)).unwrap_or(NumberFormat::ENGLISH)
}

/// The setting holds the code and a separator, such as `NOK `.
#[cfg_attr(not(windows), allow(dead_code))]
fn currency(setting: &str) -> Option<String> {
    let code: String = setting.chars().take(3).collect();
    (code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_windows_numbers() {
        let norway = clock(Some(1), Some(0), Some(2));
        assert_eq!((norway.hour24, norway.first_weekday, norway.min_days_in_first_week), (true, 2, 4));
        let us = clock(Some(0), Some(6), Some(0));
        assert_eq!((us.hour24, us.first_weekday, us.min_days_in_first_week), (false, 1, 1));
    }

    #[test]
    fn reads_a_decimal_comma_and_a_currency() {
        let mut settings = niwcast_core::calc::Settings { format: format(Some(","), Some(" ")), ..Default::default() };
        settings.region = currency("NOK ");
        assert_eq!(settings.region.as_deref(), Some("NOK"));
        let answer = niwcast_core::calc::calculate("1,5 + 1", &settings, 0.0).unwrap().answer;
        assert!(format!("{answer:?}").contains("2,5"), "{answer:?}");
        assert_eq!(currency("kr"), None);
    }
}
