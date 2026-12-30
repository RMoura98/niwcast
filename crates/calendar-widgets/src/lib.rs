//! Calendar and meeting joining, the widget strip, and the camera, as one Niwcast feature.
//! Behaviour follows Tinycast (AGPL-3.0): Tinycast/Features/{Calendar,Widgets,Camera}.
pub mod calendar;
pub mod settings;
pub mod sys;
pub mod widgets;

mod live;
mod views;

use live::Inner;
use niwcast_feature::{json, Command, Feature, Field, HostRef, Outcome, Result, Row, Value};
use std::sync::Arc;

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    let inner = Inner::new(host);
    let worker = inner.clone();
    std::thread::Builder::new()
        .name("calendar".into())
        .spawn(move || worker.work())
        .map_err(|e| format!("Couldn't start the calendar: {e}"))?;
    Ok(Box::new(CalendarWidgets(inner)))
}

struct CalendarWidgets(Arc<Inner>);

impl Drop for CalendarWidgets {
    fn drop(&mut self) {
        self.0.stop();
    }
}

impl Feature for CalendarWidgets {
    fn id(&self) -> &'static str {
        "calendar-widgets"
    }

    fn commands(&self) -> Vec<Command> {
        let mut all = vec![
            Command::new("open-camera", "Open Camera", "camera").keywords(["webcam", "photo", "mirror", "selfie"]),
            Command::new("manage-widgets", "Manage Widgets", "chart").keywords(["weather", "clock", "cpu", "music", "flight"]),
            Command::new("weather-city", "Set Weather City", "star").keywords(["forecast", "temperature"]),
            Command::new("world-clocks", "World Clocks", "clock").keywords(["time zone", "city"]),
            Command::new("track-flight", "Track Flight", "search").keywords(["plane", "airport"]),
            Command::new("flight-details", "Flight Details", "image").keywords(["plane", "map"]),
        ];
        if !self.0.config().calendar_enabled {
            return all;
        }
        all.extend([
            Command::new("my-schedule", "My Schedule", "calendar").keywords(["agenda", "meetings", "today"]),
            Command::new("create-event", "Create Event", "plus").keywords(["new meeting", "appointment"]),
            Command::new("add-calendar", "Add Calendar", "plus").keywords(["ical", "ics", "google", "outlook", "icloud"]),
        ]);
        if self.0.has_calendars() {
            all.extend([
                Command::new("join-next-meeting", "Join Next Meeting", "camera").keywords(["call", "zoom", "meet", "teams"]),
                Command::new("copy-meeting-link", "Copy Meeting Link", "link"),
                Command::new("open-in-calendar", "Open in Calendar", "calendar"),
                Command::new("manage-calendars", "Manage Calendars", "calendar").keywords(["hide", "remove", "refresh"]),
            ]);
        }
        all
    }

    fn search(&self, query: &str) -> Vec<Row> {
        self.0.search(query)
    }

    fn home_rows(&self) -> Vec<Row> {
        self.0.home_rows()
    }

    fn rows(&self, view: &str, query: &str) -> Result<Vec<Row>> {
        self.0.rows(view, query)
    }

    fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        self.0.run(id, action, query)
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.0.call(method, &args)
    }

    fn default_settings(&self) -> Value {
        json!(settings::Config::default())
    }

    fn settings_schema(&self) -> Vec<Field> {
        settings::schema(&sys::browsers())
    }

    fn settings_changed(&self, settings: &Value) {
        self.0.settings_changed(settings);
    }

    fn stop(&self) {
        self.0.stop();
    }
}
