//! The clock and calendar the person chose in Windows Settings, for dates in the calculator.
use niwcast_core::calc::Clock;

#[cfg(windows)]
pub fn clock() -> Clock {
    let usual = Clock::default();
    let Ok(key) = windows_registry::CURRENT_USER.open(r"Control Panel\International") else { return usual };
    let read = |name: &str| key.get_string(name).ok().and_then(|v| v.trim().parse::<u8>().ok());
    from_windows(read("iTime"), read("iFirstDayOfWeek"), read("iFirstWeekOfYear"))
}

#[cfg(not(windows))]
pub fn clock() -> Clock {
    Clock::default()
}

/// Windows counts weekdays from Monday as 0, and names three rules for week 1:
/// the one with January 1, the first full one, and the first with four days.
#[cfg_attr(not(windows), allow(dead_code))]
fn from_windows(hour24: Option<u8>, first_day: Option<u8>, first_week: Option<u8>) -> Clock {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_windows_numbers() {
        let norway = from_windows(Some(1), Some(0), Some(2));
        assert_eq!((norway.hour24, norway.first_weekday, norway.min_days_in_first_week), (true, 2, 4));
        let us = from_windows(Some(0), Some(6), Some(0));
        assert_eq!((us.hour24, us.first_weekday, us.min_days_in_first_week), (false, 1, 1));
    }
}
