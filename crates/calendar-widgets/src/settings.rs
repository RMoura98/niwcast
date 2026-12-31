//! This area's settings. The labels are Tinycast's own titles, since the settings page places fields by them.
use crate::{
    calendar::model::TrayRule,
    widgets::{layout::Card, places::Place},
};
use niwcast_feature::{json, lang, Control, Field, Value};
use serde::{Deserialize, Serialize};

/// Choices are kept as text because that is what the settings page stores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    pub calendar_enabled: bool,
    pub show_in_launcher: bool,
    pub launcher_limit: String,
    pub join_window: String,
    pub auto_join: bool,
    pub auto_join_named_only: bool,
    pub auto_join_confirms: bool,
    pub camera_preview: bool,
    pub meeting_browser: String,
    pub create_in: String,
    pub tray: String,
    pub days: String,
    pub tray_events: String,
    pub tray_linked_only: bool,
    pub tray_hides_when_empty: bool,
    pub hide_current: String,
    pub show_widgets: bool,
    pub hide_titles: bool,
    pub flight_number: String,
    pub clock: String,
    pub temperature: String,
    pub sample_data: bool,
    // Edited in the feature's own views, not on the settings page.
    pub cards: Vec<Card>,
    pub clocks: Vec<Clock>,
    pub weather_place: Option<Place>,
    pub hidden_calendars: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    pub label: String,
    pub zone: String,
}

/// There from the start, so the app names them and not the person.
const FIRST: [(&str, &str); 3] = [("London", "Europe/London"), ("Tokyo", "Asia/Tokyo"), ("New York", "America/New_York")];

impl Clock {
    /// Its name in the language in use.
    pub fn name(&self) -> String {
        if FIRST.contains(&(&self.label, &self.zone)) { lang::tr(&self.label) } else { self.label.clone() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            calendar_enabled: true,
            show_in_launcher: true,
            launcher_limit: "5".into(),
            join_window: "5".into(),
            auto_join: false,
            auto_join_named_only: false,
            auto_join_confirms: true,
            camera_preview: false,
            meeting_browser: String::new(),
            create_in: "google".into(),
            tray: "0".into(),
            days: "2".into(),
            tray_events: "0".into(),
            tray_linked_only: true,
            tray_hides_when_empty: false,
            hide_current: "0".into(),
            show_widgets: true,
            hide_titles: false,
            flight_number: String::new(),
            clock: "auto".into(),
            temperature: "auto".into(),
            sample_data: false,
            cards: vec![],
            clocks: FIRST.map(|(label, zone)| Clock { label: label.into(), zone: zone.into() }).into(),
            weather_place: None,
            hidden_calendars: vec![],
        }
    }
}

impl Config {
    /// One bad value in the file falls back to its own default and leaves the rest alone.
    pub fn read(settings: &Value) -> Self {
        let mut good = json!(Self::default());
        for (key, value) in settings.as_object().into_iter().flatten() {
            if good.get(key).is_none() {
                continue;
            }
            let mut next = good.clone();
            next[key] = value.clone();
            if Self::deserialize(&next).is_ok() {
                good = next;
            }
        }
        Self::deserialize(&good).unwrap_or_default()
    }

    /// Keeps keys this version doesn't know.
    pub fn write(&self, settings: &mut Value) {
        if !settings.is_object() {
            *settings = json!({});
        }
        for (key, value) in json!(self).as_object().into_iter().flatten() {
            settings[key] = value.clone();
        }
    }

    pub fn days(&self) -> u64 {
        self.days.parse().ok().filter(|d| [1, 2, 7].contains(d)).unwrap_or(2)
    }

    pub fn lead(&self) -> i64 {
        self.join_window.parse::<i64>().map_or(5, |m| m.clamp(1, 60))
    }

    /// `All` is stored as 0.
    pub fn limit(&self) -> usize {
        self.launcher_limit.parse().ok().filter(|n| *n > 0).unwrap_or(usize::MAX)
    }

    pub fn tray_rule(&self) -> TrayRule {
        let number = |s: &str| s.parse::<i64>().unwrap_or(0).clamp(-1, 600);
        TrayRule {
            lead: Some(number(&self.tray_events)).filter(|m| *m > 0),
            linked_only: self.tray_linked_only,
            hide_after: Some(number(&self.hide_current)).filter(|m| *m >= 0),
        }
    }
}

pub fn schema(browsers: &[(String, String)]) -> Vec<Field> {
    let field = |key: &str, label: &str, help: &str, control| Field { key: key.into(), label: label.into(), help: help.into(), control };
    let toggle = |key, label, help| field(key, label, help, Control::Toggle);
    let choice = |key, label, help, options: &[(&str, &str)]| {
        let options = options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect();
        field(key, label, help, Control::Choice { options })
    };
    let mut installed: Vec<(&str, &str)> = vec![("", "Default Browser")];
    installed.extend(browsers.iter().map(|(id, name)| (id.as_str(), name.as_str())));
    vec![
        toggle("calendarEnabled", "Join meetings from Niwcast", "Reads the calendars you add for events and join links. Add one with the Add Calendar command."),
        toggle("showInLauncher", "Show in launcher", ""),
        choice("launcherLimit", "Upcoming meetings in launcher", "", &[("1", "1 next"), ("3", "3 next"), ("5", "5 next"), ("0", "All")]),
        choice(
            "joinWindow",
            "Show the meeting card",
            "Before and after a meeting starts.",
            &[("1", "1 minute"), ("2", "2 minutes"), ("5", "5 minutes"), ("10", "10 minutes"), ("15", "15 minutes")],
        ),
        toggle("autoJoin", "Auto Join Meetings", "As they start."),
        toggle("autoJoinNamedOnly", "Only join known meeting services", ""),
        toggle("autoJoinConfirms", "Confirm before joining", ""),
        toggle("cameraPreview", "Camera Preview", "Before joining a meeting."),
        choice("meetingBrowser", "Open Meeting Links In", "When no meeting app handles the link.", &installed),
        choice(
            "createIn",
            "Create Events In",
            "Create Event opens a filled-in page there, and you save it.",
            &[("google", "Google Calendar"), ("outlook", "Outlook.com"), ("office", "Outlook for work or school")],
        ),
        choice(
            "tray",
            "Calendar in System Tray",
            "An icon next to the Windows clock, separate from the Niwcast icon.",
            &[("0", "Disabled"), ("1", "Meeting Icon"), ("2", "Meeting Title")],
        ),
        choice(
            "days",
            "Days to Show",
            "In the menu, My Schedule and launcher search.",
            &[("1", "Today"), ("2", "Today and Tomorrow"), ("7", "Next 7 Days")],
        ),
        choice(
            "trayEvents",
            "Show Upcoming Events",
            "When the next event appears.",
            &[
                ("0", "Today"),
                ("2", "2 minutes before"),
                ("5", "5 minutes before"),
                ("10", "10 minutes before"),
                ("30", "30 minutes before"),
            ],
        ),
        toggle("trayLinkedOnly", "Only show events with meetings", ""),
        toggle("trayHidesWhenEmpty", "Hide when there are no upcoming events", ""),
        choice(
            "hideCurrent",
            "Hide Current Event",
            "Once it has started.",
            &[
                ("-1", "Keep visible — show time left"),
                ("0", "Automatically"),
                ("5", "After 5 minutes"),
                ("10", "After 10 minutes"),
                ("30", "After 30 minutes"),
            ],
        ),
        toggle("showWidgets", "Show Widgets", "Up to four cards above the results while the search is empty. Choose them with Manage Widgets."),
        toggle("hideTitles", "Hide note and chat titles", "The Notes and AI Chat Sessions widgets then only show how many there are."),
        field("flightNumber", "Flight Number", "Tracks the nearest flight with this number, such as BA282.", Control::Text),
        field(
            "flightKey",
            "Flight Data Key",
            "Your own AeroDataBox key from api.market. Niwcast sends it the flight number while the widget is visible.",
            Control::Secret,
        ),
        choice("clock", "Clock", "", &[("auto", "Same as Windows"), ("24", "24-hour"), ("12", "12-hour")]),
        choice("temperature", "Temperature", "", &[("auto", "Same as Windows"), ("c", "Celsius"), ("f", "Fahrenheit")]),
        toggle("sampleData", "Use sample data", "Shows made-up meetings, weather, notes, chats and limits, to try things out. Your own are not read."),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_value_leaves_the_rest() {
        let c = Config::read(&json!({ "joinWindow": "10", "autoJoin": "yes", "clocks": 4, "other": 1, "days": "900" }));
        assert_eq!((c.lead(), c.auto_join, c.clocks.len(), c.days()), (10, false, 3, 2));
        assert_eq!(Config::read(&Value::Null), Config::default());
    }

    #[test]
    fn unknown_keys_survive() {
        let mut v = json!({ "later": 1 });
        Config::default().write(&mut v);
        assert_eq!((v["later"].as_i64(), v["days"].as_str()), (Some(1), Some("2")));
    }

    #[test]
    fn every_field_has_a_default_its_control_can_show() {
        let defaults = json!(Config::default());
        for f in schema(&[]) {
            let value = &defaults[&f.key];
            match f.control {
                Control::Toggle => assert!(value.is_boolean(), "{}", f.key),
                Control::Choice { options } => assert!(options.iter().any(|(v, _)| value == v), "{}", f.key),
                Control::Text => assert!(value.is_string(), "{}", f.key),
                _ => assert!(value.is_null(), "{}", f.key),
            }
        }
    }

    #[test]
    fn tray_rules() {
        let c = Config { hide_current: "-1".into(), tray_events: "5".into(), ..Config::default() };
        assert_eq!((c.tray_rule().lead, c.tray_rule().hide_after), (Some(5), None));
        assert_eq!(Config::default().tray_rule().hide_after, Some(0));
    }
}
