//! Calendar and meeting joining, the widget strip, and the camera, as one Niwcast feature.
//! Behaviour follows Tinycast (AGPL-3.0): Tinycast/Features/{Calendar,Widgets,Camera}.
pub mod calendar;
pub mod settings;
pub mod sys;
pub mod widgets;

mod live;
mod views;

use calendar::google;
use live::Inner;
use niwcast_feature::{json, Collection, Command, Feature, Field, HostRef, Outcome, Result, Row, Value};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};

const WIDGETS: &str = "widgets";

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    create_with(host, google::Client::built_in())
}

/// With another Google, for tests.
#[doc(hidden)]
pub fn create_with(host: HostRef, client: Option<google::Client>) -> Result<Box<dyn Feature>> {
    let inner = Inner::new(host, client);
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
        match self.0.google() {
            live::Google::Out => all.push(Command::new("google-sign-in", "Sign In to Google Calendar", "calendar").keywords(["account", "connect"])),
            live::Google::In => all.push(Command::new("google-sign-out", "Sign Out of Google Calendar", "calendar").keywords(["account", "disconnect"])),
            live::Google::Missing => {}
        }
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
        settings::schema(&sys::browsers(), self.0.google() != live::Google::Missing)
    }

    fn settings_changed(&self, settings: &Value) {
        self.0.settings_changed(settings);
    }

    /// The cards and clocks, which are arranged in this feature's own views. The weather city stays on this
    /// PC, as in Tinycast, because it is sent to the weather service.
    fn collections(&self) -> Vec<Collection> {
        vec![Collection { id: WIDGETS.into(), title: "Widgets".into(), sensitive: false }]
    }

    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        if collection != WIDGETS {
            return Err("This has nothing to export.".into());
        }
        let config = self.0.config();
        Ok(BTreeMap::from([("cards".into(), json!(config.cards)), ("clocks".into(), json!(config.clocks))]))
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        // Neither can be deleted, only changed.
        let Some(value) = value else { return Ok(()) };
        let bad = |_| "Those widgets can't be read.".to_string();
        match (collection, key) {
            (WIDGETS, "cards") => {
                let cards = Vec::deserialize(value).map_err(bad)?;
                self.0.edit(|c| c.cards = cards)
            }
            (WIDGETS, "clocks") => {
                let mut clocks = Vec::deserialize(value).map_err(bad)?;
                clocks.truncate(widgets::layout::CLOCK_LIMIT);
                self.0.edit(|c| c.clocks = clocks)
            }
            _ => Err("This has nothing to import.".into()),
        }
    }

    fn stop(&self) {
        self.0.stop();
    }
}
