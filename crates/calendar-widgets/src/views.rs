//! What the person sees and picks: rows, commands and the calls from this feature's own pages.
use crate::{
    calendar::{feed_url, model, model::Meeting},
    live::{lock, Google, Inner},
    settings::Clock,
    sys::{self, MediaCommand, Track},
    widgets::{
        flight::{self, Answer},
        layout::{Card, Layout, CLOCK_LIMIT, KINDS},
        metrics, places, weather,
    },
};
use base64::Engine;
use chrono::{TimeDelta, Utc};
use niwcast_feature::{json, lang, tr, Action, Outcome, Result, Row, Value};
use std::time::Instant;

fn row(id: impl Into<String>, title: impl Into<String>, symbol: &str) -> Row {
    Row { id: id.into(), title: title.into(), symbol: symbol.into(), ..Row::default() }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().filter(|t| t.len() <= 2000).ok_or_else(|| format!("The page left out {key}."))
}

impl Inner {
    // Rows.

    fn meeting_row(&self, m: &Meeting, h24: bool) -> Row {
        let mut actions = vec![];
        if m.link.is_some() {
            actions.push(Action::new("join", "Join Meeting", "Enter"));
            actions.push(Action::new("copy", "Copy Meeting Link", "Ctrl+Enter"));
        }
        let main = |other| if m.link.is_none() { "Enter" } else { other };
        // Without a page of its own, "Open in Calendar" would only show the details.
        if self.day_page(m).is_some() {
            actions.push(Action::new("calendar", "Open in Calendar", main("Ctrl+O")));
            actions.push(Action::new("details", "Show Details", "Ctrl+I"));
        } else {
            actions.push(Action::new("details", "Show Details", main("Ctrl+I")));
        }
        let provider = m.link.as_ref().map(|l| lang::tr(l.provider.title()));
        let subtitle = [Some(model::time_range(m, self.tz, h24)), provider, Some(m.calendar_name.clone())];
        Row {
            subtitle: subtitle.into_iter().flatten().collect::<Vec<_>>().join(" · "),
            accessory: model::row_pill(m, Utc::now(), self.tz).unwrap_or_default(),
            actions,
            color: m.color.clone(),
            ..row(format!("meeting:{}", m.id), &m.title, if m.link.is_some() { "camera" } else { "calendar" })
        }
    }

    pub fn home_rows(&self) -> Vec<Row> {
        self.refresh_if_stale();
        let (now, config, h24) = (Utc::now(), self.config(), self.h24());
        let (due, next): (Option<Meeting>, Vec<Meeting>) = {
            let events = lock(&self.events);
            let due = model::carded(&events, now, config.lead()).cloned();
            let limit = if config.show_in_launcher { config.limit() } else { 0 };
            let next = model::agenda(&events, now).into_iter().take(limit).filter(|m| due.as_ref().is_none_or(|d| d.id != m.id));
            let next = next.cloned().collect();
            (due, next)
        };
        // The app puts the due one first and draws it as a large card, which its id tells it to do.
        let card = due.map(|m| Row {
            id: format!("meeting-card:{}", m.id),
            section: "Next Meeting".into(),
            subtitle: format!("{} · {}", model::time_range(&m, self.tz, h24), m.link.as_ref().map_or(String::new(), |l| lang::tr(l.provider.title()))),
            accessory: model::countdown(m.start, now),
            ..self.meeting_row(&m, h24)
        });
        let next = next.iter().map(|m| Row { section: "Meetings".into(), ..self.meeting_row(m, h24) });
        card.into_iter().chain(next).collect()
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        let config = self.config();
        if !config.show_in_launcher {
            return vec![];
        }
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(Into::into).collect();
        let hit = |m: &Meeting| {
            let all = format!("{} {}", m.title, m.calendar_name).to_lowercase();
            !words.is_empty() && words.iter().all(|w| all.split_whitespace().any(|t| t.starts_with(w.as_str())))
        };
        let found: Vec<Meeting> = {
            let events = lock(&self.events);
            let upcoming = model::agenda(&events, Utc::now()).into_iter().take(config.limit());
            upcoming.filter(|m| hit(m)).take(10).cloned().collect()
        };
        let h24 = if found.is_empty() { true } else { self.h24() };
        found.iter().map(|m| Row { section: "Meetings".into(), ..self.meeting_row(m, h24) }).collect()
    }

    pub fn rows(&self, view: &str, query: &str) -> Result<Vec<Row>> {
        Ok(match view {
            "schedule" => self.schedule(query),
            "calendars" => self.calendars(query),
            "add-calendar" => {
                let mut rows = add_calendar(query);
                if self.google() == Google::Out && query.trim().is_empty() {
                    let actions = vec![Action::new("open", "Sign In", "Enter")];
                    let subtitle = tr!("Shows your main calendar, and lets Create Event add to it");
                    rows.insert(0, Row { section: "Google".into(), subtitle, actions, ..row("google-sign-in", tr!("Sign In to Google Calendar"), "calendar") });
                }
                rows
            }
            "weather-city" => {
                let mut rows = cities("city", query, "Use This City");
                let place = self.config().weather_place;
                if let (true, Some(place)) = (query.trim().is_empty(), place) {
                    let actions = vec![Action::new("remove", "Remove", "Enter")];
                    rows.insert(0, Row { subtitle: tr!("The weather city now"), actions, ..row("city:now", place.city, "check") });
                }
                rows
            }
            "add-clock" => cities("addclock", query, "Add Clock"),
            "clocks" => self.clocks(query),
            "flight-number" => self.flight_number(query),
            _ => return Err("That page doesn't exist.".into()),
        })
    }

    fn schedule(&self, query: &str) -> Vec<Row> {
        self.refresh_if_stale();
        let (now, h24, days) = (Utc::now(), self.h24(), self.config().days());
        let query = query.trim().to_lowercase();
        let agenda: Vec<Meeting> = model::agenda(&lock(&self.events), now).into_iter().cloned().collect();
        let mut rows: Vec<Row> = agenda
            .iter()
            .filter(|m| [&m.title, &m.calendar_name].iter().any(|t| t.to_lowercase().contains(&query)))
            .map(|m| Row { section: model::day_title(m.start, now, self.tz), ..self.meeting_row(m, h24) })
            .collect();
        if rows.is_empty() && query.is_empty() {
            rows.push(if self.has_calendars() {
                Row { actions: vec![Action::new("open", "Create Event", "Enter")], ..row("create-event", lang::tr(model::nothing_scheduled(days)), "calendar") }
            } else {
                Row { subtitle: tr!("No sign-in needed"), ..row("add-calendar", tr!("Add a calendar to see your schedule"), "plus") }
            });
        }
        let broken: Vec<(String, String)> =
            lock(&self.feeds).iter().filter_map(|f| Some((f.source.name.clone(), f.error.clone()?))).collect();
        rows.extend(broken.into_iter().map(|(name, error)| Row {
            section: "Couldn't Update".into(),
            subtitle: lang::tr(&error),
            ..row("manage-calendars", name, "refresh")
        }));
        rows
    }

    fn calendars(&self, query: &str) -> Vec<Row> {
        let hidden = self.config().hidden_calendars;
        let query = query.trim().to_lowercase();
        let mut rows: Vec<Row> = lock(&self.feeds)
            .iter()
            .filter(|f| f.source.name.to_lowercase().contains(&query))
            .map(|f| {
                let off = hidden.contains(&f.source.id);
                let mut actions = vec![
                    Action::new("toggle", if off { "Show in Niwcast" } else { "Hide in Niwcast" }, "Enter"),
                    Action::new("refresh", "Refresh", "Ctrl+R"),
                ];
                if f.source.id != "sample" {
                    actions.push(Action::new("remove", if f.source.id == "google" { "Sign Out" } else { "Remove Calendar" }, "Ctrl+Delete"));
                }
                Row {
                    subtitle: f.error.as_deref().map_or_else(|| f.source.host(), lang::tr),
                    accessory: if off { "Hidden" } else { "" }.into(),
                    section: "Calendars".into(),
                    actions,
                    ..row(format!("calendar:{}", f.source.id), &f.source.name, if off { "calendar" } else { "check" })
                }
            })
            .collect();
        if query.is_empty() {
            rows.push(Row { section: "More".into(), ..row("add-calendar", tr!("Add Calendar"), "plus") });
        }
        rows
    }

    fn clocks(&self, query: &str) -> Vec<Row> {
        let (now, h24, clocks) = (Utc::now(), self.h24(), self.config().clocks);
        let query = query.trim().to_lowercase();
        let mut rows: Vec<Row> = clocks
            .iter()
            .enumerate()
            .filter(|(_, c)| c.label.to_lowercase().contains(&query))
            .filter_map(|(i, c)| {
                let zone: chrono_tz::Tz = c.zone.parse().ok()?;
                let days = (now.with_timezone(&zone).date_naive() - now.with_timezone(&self.tz).date_naive()).num_days();
                let day = ["Yesterday", "", "Tomorrow"].get((days + 1) as usize).copied().unwrap_or_default();
                Some(Row {
                    subtitle: c.zone.replace('_', " "),
                    accessory: format!("{} {}", lang::tr(day), model::clock(now, zone, h24)).trim().into(),
                    section: "World Clocks".into(),
                    actions: vec![
                        Action::new("copy", "Copy Time", "Enter"),
                        Action::new("up", "Move Up", "Ctrl+Shift+ArrowUp"),
                        Action::new("down", "Move Down", "Ctrl+Shift+ArrowDown"),
                        Action::new("remove", "Remove", "Ctrl+Delete"),
                    ],
                    ..row(format!("clock:{i}"), &c.label, "clock")
                })
            })
            .collect();
        if query.is_empty() && clocks.len() < CLOCK_LIMIT {
            rows.push(Row { section: "More".into(), ..row("add-clock", tr!("Add Clock"), "plus") });
        }
        rows
    }

    fn flight_number(&self, query: &str) -> Vec<Row> {
        let now = self.config().flight_number;
        let mut rows = vec![];
        if let Some(n) = flight::number(query) {
            rows.push(Row { actions: vec![Action::new("set", "Track Flight", "Enter")], ..row("flight", tr!("Track {0}", n), "search") });
        } else if !query.trim().is_empty() {
            rows.push(row("none", tr!("Enter a flight number, such as BA282"), "search"));
        }
        if !now.is_empty() {
            rows.push(Row { section: "Tracking".into(), actions: vec![Action::new("open", "Show Details", "Enter")], ..row("flight-details", &now, "check") });
            rows.push(Row { section: "Tracking".into(), actions: vec![Action::new("clear", "Stop Tracking", "Enter")], ..row("flight", tr!("Stop Tracking"), "close") });
        } else if rows.is_empty() {
            rows.push(row("none", tr!("Type a flight number, such as BA282"), "search"));
        }
        if self.host.secret("flightKey").is_none() {
            rows.push(Row {
                section: "Setup".into(),
                subtitle: tr!("Add your AeroDataBox key in Settings"),
                actions: vec![Action::new("open", "Open Settings", "Enter")],
                ..row("settings:widgets", tr!("Flight data needs a key"), "settings")
            });
        }
        rows
    }

    // Picking.

    pub fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        let now = Utc::now();
        let nothing = || {
            self.host.toast("Nothing to join right now");
            Ok(Outcome::Close)
        };
        let view = |name: &str| Ok(Outcome::View(name.into()));
        match id {
            "open-camera" => {
                *lock(&self.ask) = None;
                return self.open_camera_window(true);
            }
            "manage-widgets" => return view("widgets"),
            "weather-city" => return view("weather-city"),
            "world-clocks" => return view("clocks"),
            "add-clock" => return view("add-clock"),
            "track-flight" => return view("flight-number"),
            "flight-details" => return view("flight"),
            "my-schedule" => return view("schedule"),
            "create-event" => return view("create"),
            "add-calendar" => return view("add-calendar"),
            "manage-calendars" => return view("calendars"),
            "google-sign-in" => return self.sign_in(),
            "google-sign-out" => {
                self.sign_out()?;
                return Ok(Outcome::Close);
            }
            "join-next-meeting" => return self.next_joinable(now).map_or_else(nothing, |m| self.join(&m, false)),
            "copy-meeting-link" => return self.next_joinable(now).map_or_else(nothing, |m| self.copy_link(&m)),
            "open-in-calendar" => {
                let first = || model::agenda(&lock(&self.events), now).first().map(|m| (*m).clone());
                let Some(m) = self.next_joinable(now).or_else(first) else {
                    self.host.toast(model::nothing_scheduled(self.config().days()));
                    return Ok(Outcome::Close);
                };
                return self.open_in_calendar(&m);
            }
            "add" => {
                self.add_calendar(query)?;
                return view("calendars");
            }
            "flight" => {
                let number = if action == "clear" { String::new() } else { flight::number(query).ok_or("Enter a flight number, such as BA282.")? };
                let set = !number.is_empty();
                self.edit(|c| c.flight_number = number)?;
                return if set { view("flight") } else { Ok(Outcome::Refresh) };
            }
            "none" => return Ok(Outcome::Refresh),
            _ => {}
        }
        let (kind, key) = id.split_once(':').unwrap_or((id, ""));
        match kind {
            "meeting" | "meeting-card" => self.act_on_meeting(key, action),
            "settings" => {
                self.open_settings(key)?;
                Ok(Outcome::Close)
            }
            "calendar" => {
                match action {
                    "remove" => self.remove_calendar(key)?,
                    "refresh" => {
                        self.refresh_soon();
                        return Ok(Outcome::Status("Reading your calendars again…".into()));
                    }
                    _ => self.edit(|c| {
                        let count = c.hidden_calendars.len();
                        c.hidden_calendars.retain(|h| h != key);
                        if c.hidden_calendars.len() == count {
                            c.hidden_calendars.push(key.into());
                        }
                    })?,
                }
                Ok(Outcome::Refresh)
            }
            "city" if key == "now" => {
                self.edit(|c| c.weather_place = None)?;
                Ok(Outcome::Refresh)
            }
            "city" => {
                let city = picked_city(key)?;
                self.edit(|c| c.weather_place = Some(city.place))?;
                view("widgets")
            }
            "addclock" => {
                let place = picked_city(key)?.place;
                let new = Clock { label: place.city, zone: place.zone };
                let clocks = self.config().clocks;
                if clocks.contains(&new) {
                    return Err("That clock is already here.".into());
                }
                if clocks.len() >= CLOCK_LIMIT {
                    return Err("There is room for twelve clocks. Remove one first.".into());
                }
                self.edit(|c| c.clocks.push(new))?;
                view("clocks")
            }
            "clock" => self.act_on_clock(key.parse().unwrap_or(usize::MAX), action),
            _ => Err("That result is no longer available.".into()),
        }
    }

    fn act_on_meeting(&self, id: &str, action: &str) -> Result<Outcome> {
        let m = self.meeting(id)?;
        match action {
            "copy" => self.copy_link(&m),
            "calendar" => self.open_in_calendar(&m),
            "details" => self.show_details(&m),
            _ => self.join(&m, false),
        }
    }

    fn act_on_clock(&self, i: usize, action: &str) -> Result<Outcome> {
        let clocks = self.config().clocks;
        let clock = clocks.get(i).ok_or("That clock is no longer here.")?;
        let swap = |a: usize, b: usize| self.edit(|c| if a < c.clocks.len() && b < c.clocks.len() { c.clocks.swap(a, b) });
        match action {
            "remove" if clocks.len() == 1 => return Err("Keep at least one clock, or remove the widget.".into()),
            "remove" => self.edit(|c| drop(c.clocks.remove(i)))?,
            "up" => swap(i, i.saturating_sub(1))?,
            "down" => swap(i, i + 1)?,
            _ => {
                let zone = clock.zone.parse().map_err(|_| "That time zone isn't known.")?;
                self.host.copy_text(&model::clock(Utc::now(), zone, self.h24()))?;
                self.host.toast("Time copied");
                return Ok(Outcome::Close);
            }
        }
        Ok(Outcome::Refresh)
    }

    // Calls from the pages.

    pub fn call(&self, method: &str, args: &Value) -> Result<Value> {
        match method {
            "home" => Ok(self.home()),
            "weather" => Ok(self.weather(args["retry"] == true)),
            "flight" => Ok(self.flight(args["refresh"] == true)),
            "other" => self.other_card(text(args, "card")?),
            "openOther" => self.open_other(text(args, "what")?, args["id"].as_str().unwrap_or("")),
            "metrics" => {
                let want = |k: &str| args[k] == true;
                let (now, at) = (sys::counters(want("cpu"), want("memory"), want("network")), Instant::now());
                let before = lock(&self.counters).replace((now.clone(), at));
                Ok(json!(metrics::sample(&now, before.as_ref().map(|(c, t)| (c, at - *t)))))
            }
            "media" => Ok(json!(sys::track())),
            "artwork" => {
                let cover = sys::artwork(&track(args)?);
                Ok(json!(cover.map(|(kind, bytes)| format!("data:{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))))
            }
            "playerIcon" => Ok(json!(sys::player_icon().map(|png| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))))),
            "openPlayer" => {
                sys::open_player()?;
                self.finish(Outcome::Close)
            }
            "settings" => {
                self.open_settings(text(args, "tab")?)?;
                self.finish(Outcome::Close)
            }
            "mediaCommand" => {
                let command = match text(args, "command")? {
                    "toggle" => MediaCommand::Toggle,
                    "next" => MediaCommand::Next,
                    "previous" => MediaCommand::Previous,
                    _ => return Err("That isn't something a player can do.".into()),
                };
                sys::media(command, &track(args)?).map(|_| Value::Null)
            }
            "taskManager" => {
                sys::task_manager()?;
                self.host.hide_panel();
                Ok(Value::Null)
            }
            "copyTime" => {
                let i = args["index"].as_u64().unwrap_or(u64::MAX);
                self.finish(self.act_on_clock(i as usize, "copy")?)
            }
            "copy" => {
                self.host.copy_text(text(args, "text")?)?;
                self.host.toast("Copied to Clipboard");
                self.finish(Outcome::Close)
            }
            "layout" => {
                let id = args["id"].as_str().unwrap_or("");
                let mut layout = Layout::new(self.config().cards);
                let before = layout.0.clone();
                let by = args["by"].as_i64().unwrap_or(0);
                match text(args, "do")? {
                    "undo" => layout.0 = self.undoable(&before).ok_or("There is nothing to undo.")?,
                    "replace" => layout.replace(id, text(args, "with")?)?,
                    "add" => layout.add(id)?,
                    "remove" => layout.remove(id),
                    "move" => layout.shift(id, by),
                    "resize" => layout.resize(id, u8::try_from(by).unwrap_or(0)),
                    _ => return Err("That can't be done to a widget.".into()),
                }
                if layout.0 != before {
                    let undone = args["do"] == "undo";
                    self.edit(|c| c.cards = layout.0.clone())?;
                    *lock(&self.changed) = (!undone).then_some((before, layout.0));
                }
                Ok(self.home())
            }
            "meeting" => self.finish(self.act_on_meeting(text(args, "id")?, text(args, "action")?)?),
            "details" => self.details(),
            "create" => {
                let n = |k: &str| args[k].as_i64().unwrap_or(-1);
                let title = text(args, "title")?;
                if self.adds_events() {
                    self.add_event(title, n("offset"), n("length"))?;
                } else {
                    let service = self.config().create_in;
                    self.host.open_url(&model::new_event_url(&service, title, Utc::now(), n("offset"), n("length"))?)?;
                }
                self.host.hide_panel();
                Ok(Value::Null)
            }
            "createHow" => Ok(json!({ "adds": self.adds_events(), "signIn": self.google() == Google::Out })),
            "signIn" => self.finish(self.sign_in()?),
            "camera" => Ok(self.camera()),
            "cameraDone" => {
                let ask = lock(&self.ask).take();
                self.host.close_window("camera");
                if let (true, Some(link)) = (args["join"] == true, ask.and_then(|a| a.meeting.link)) {
                    if let Err(e) = self.launch(&link) {
                        self.host.toast(&e);
                    }
                }
                Ok(Value::Null)
            }
            "photo" => {
                self.host.toast(if args["ok"] == true { "Photo copied" } else { "Couldn't take the photo" });
                Ok(Value::Null)
            }
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    /// A page can't act on an `Outcome`, so this does it, and tells the page which view to open.
    fn finish(&self, outcome: Outcome) -> Result<Value> {
        Ok(match outcome {
            Outcome::View(view) => json!({ "view": view }),
            Outcome::Close => {
                self.host.hide_panel();
                Value::Null
            }
            _ => Value::Null,
        })
    }

    /// The cards before the last change, unless they were changed elsewhere since.
    fn undoable(&self, now: &[Card]) -> Option<Vec<Card>> {
        lock(&self.changed).as_ref().filter(|(_, after)| after == now).map(|(before, _)| before.clone())
    }

    fn home(&self) -> Value {
        let (now, h24) = (Utc::now(), self.h24());
        let config = self.config();
        let events = lock(&self.events).clone();
        // The one on the card above the results isn't repeated here.
        let due = model::carded(&events, now, config.lead()).map(|m| m.id.clone());
        let agenda: Vec<Value> = model::agenda(&events, now)
            .into_iter()
            .filter(|m| Some(&m.id) != due.as_ref())
            .take(32)
            .map(|m| {
                json!({ "id": m.id, "title": m.title, "color": m.color, "time": model::clock(m.start, self.tz, h24),
                        "pill": model::row_pill(m, now, self.tz), "soon": m.start - now <= TimeDelta::hours(1) })
            })
            .collect();
        let calendar = if !config.calendar_enabled {
            "off"
        } else if !self.has_calendars() {
            "none"
        } else {
            "ready"
        };
        let fahrenheit = match config.temperature.as_str() {
            "f" => true,
            "c" => false,
            _ => sys::uses_fahrenheit(),
        };
        let sample = config.sample_data;
        let cards = Layout::new(config.cards).0;
        json!({
            "undo": self.undoable(&cards).is_some(), "cards": cards, "kinds": KINDS, "shown": config.show_widgets, "hideTitles": config.hide_titles,
            "h24": h24, "fahrenheit": fahrenheit, "clocks": config.clocks,
            "calendar": calendar, "agenda": agenda, "due": due.is_some(),
            // These also tell the page when what it kept belongs to another city or flight.
            "city": if sample { Some("sample".into()) } else { config.weather_place.map(|p| format!("{} {}", p.city, p.zone)) },
            "flightNumber": if sample { "sample".into() } else { config.flight_number },
        })
    }

    fn weather(&self, retry: bool) -> Value {
        let now = Utc::now();
        let config = self.config();
        let show = |f: &weather::Forecast, error: Option<&str>| {
            json!({ "city": f.place.city, "zone": f.place.zone, "hours": f.remaining(now), "fetched": f.fetched.timestamp_millis(), "error": error })
        };
        if config.sample_data {
            return show(&weather::sample(now), None);
        }
        let Some(place) = config.weather_place else { return Value::Null };
        // Held for the whole request: a second page waits for the first one's answer.
        let mut failed = lock(&self.weather_turn);
        let file = self.host.data_dir().join("forecast.json");
        let old = lock(&self.forecast).clone().filter(|f| f.place == place).or_else(|| weather::cached(&file, &place));
        let usable = old.as_ref().filter(|f| !f.remaining(now).is_empty());
        if let Some(f) = usable.filter(|f| f.next > now) {
            let answer = show(f, None);
            *lock(&self.forecast) = old;
            return answer;
        }
        // After a failure, wait five minutes unless the person asks.
        let error = match failed.as_ref().filter(|(at, _)| !retry && now - *at < TimeDelta::minutes(5)) {
            Some((_, error)) => error.clone(),
            None => match weather::refresh(&self.agent, weather::URL, &place, old.as_ref(), &file) {
                Ok(f) => {
                    *failed = None;
                    let answer = show(&f, None);
                    *lock(&self.forecast) = Some(f);
                    return answer;
                }
                Err(e) => {
                    *failed = Some((now, e.clone()));
                    e
                }
            },
        };
        usable.map_or_else(|| json!({ "city": place.city, "hours": [], "error": error }), |f| show(f, Some(&error)))
    }

    fn flight(&self, refresh: bool) -> Value {
        let now = Utc::now();
        let config = self.config();
        if config.sample_data {
            return json!({ "state": "found", "flight": flight::view(&flight::sample(now), "TP1234", now, self.h24()) });
        }
        let Some(number) = flight::number(&config.flight_number) else { return json!({ "state": "none" }) };
        let Some(key) = self.host.secret("flightKey").filter(|k| !k.trim().is_empty()) else {
            return json!({ "state": "key", "number": number });
        };
        let today = now.with_timezone(&self.tz).format("%Y-%m-%d").to_string();
        match self.flights.get(&number, refresh, now, || flight::lookup(&self.agent, flight::URL, key.trim(), &number, &today)) {
            Answer::Found(route) => json!({ "state": "found", "flight": flight::view(&route, &number, now, self.h24()) }),
            Answer::NotFound => json!({ "state": "missing", "number": number }),
            Answer::Limited(seconds) => json!({ "state": "limited", "number": number, "seconds": seconds }),
            Answer::Unavailable(error) => json!({ "state": "error", "number": number, "error": error }),
        }
    }

    fn details(&self) -> Result<Value> {
        const GONE: &str = "This meeting is no longer available.";
        let id = lock(&self.shown).clone().ok_or(GONE)?;
        let m = self.meeting(&id)?;
        let details = {
            let feeds = lock(&self.feeds);
            let feed = feeds.iter().find(|f| f.source.id == m.calendar_id).ok_or(GONE)?;
            feed.calendar.as_ref().and_then(|c| c.details(&feed.source.id, &m)).ok_or(GONE)?
        };
        Ok(json!({
            "id": m.id, "title": m.title, "color": m.color, "calendar": m.calendar_name,
            "when": format!("{} · {}", model::day_title(m.start, Utc::now(), self.tz), model::time_range(&m, self.tz, self.h24())),
            "provider": m.link.as_ref().map(|l| l.provider.title()), "page": self.day_page(&m).is_some(), "details": details,
        }))
    }

    fn camera(&self) -> Value {
        let Some(ask) = lock(&self.ask).clone() else { return json!({ "mode": "photo", "camera": true }) };
        let m = ask.meeting;
        json!({
            "mode": "join", "camera": ask.camera, "title": m.title, "start": m.start.timestamp_millis(),
            "when": model::time_range(&m, self.tz, self.h24()), "provider": m.link.map(|l| l.provider.title()),
        })
    }
}

fn track(args: &Value) -> Result<Track> {
    let get = |k| text(args, k).map(Into::into);
    Ok(Track { app: get("app")?, title: get("title")?, artist: get("artist")?, playing: args["playing"] == true, ..Track::default() })
}

fn picked_city(key: &str) -> Result<places::City> {
    key.parse().ok().and_then(places::city).ok_or_else(|| "That city is no longer in the list.".into())
}

fn cities(kind: &str, query: &str, label: &str) -> Vec<Row> {
    if query.trim().is_empty() {
        return vec![row("none", tr!("Type a city, such as Lisbon or Portland, Oregon"), "search")];
    }
    places::search(query, 20)
        .into_iter()
        .map(|c| Row {
            subtitle: c.region,
            accessory: c.place.zone.replace('_', " "),
            actions: vec![Action::new("open", label, "Enter")],
            ..row(format!("{kind}:{}", c.index), c.place.city, "search")
        })
        .collect()
}

fn add_calendar(query: &str) -> Vec<Row> {
    let help = |title: &str, how: &str| Row { section: "Where to Find the Link".into(), subtitle: lang::tr(how), ..row("none", lang::tr(title), "link") };
    let mut rows = vec![];
    if !query.trim().is_empty() {
        rows.push(match feed_url(query) {
            Ok(url) => {
                let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(Into::into)).unwrap_or_default();
                let actions = vec![Action::new("add", "Add Calendar", "Enter")];
                Row { section: "Calendar".into(), subtitle: host, actions, ..row("add", tr!("Add This Calendar"), "plus") }
            }
            Err(e) => Row { section: "Calendar".into(), ..row("none", lang::tr(&e), "close") },
        });
    }
    rows.extend([
        help("Paste your calendar's private iCal link above", "Niwcast only reads it, and keeps it encrypted on this PC"),
        help("Google Calendar", "Settings, your calendar, Integrate calendar, Secret address in iCal format"),
        help("Outlook", "Settings, Shared calendars, Publish a calendar, ICS link"),
        help("iCloud", "Share the calendar as a Public Calendar and copy its link"),
    ]);
    rows
}
