//! The running state: what was read from the calendars, and the one thread that keeps it fresh.
//! Follows Tinycast (AGPL-3.0): Tinycast/Features/Calendar/UI/CalendarCoordinator.swift
use crate::{
    calendar::{self, google::{self, Failure, Token}, ics::Calendar, model, model::Meeting, model::Time, Feed, Fetched, Source},
    settings::Config,
    sys::{self, icon, MenuItem, Picture, Sign, Tray, TrayHandler},
    widgets::{
        flight::{self, Tracker},
        layout::Card,
        metrics::Counters,
        weather::Forecast,
    },
};
use chrono::{TimeDelta, Utc};
use chrono_tz::Tz;
use niwcast_feature::{json, lang, tr, HostRef, Outcome, Result, Value, Window};
use std::{
    collections::HashSet,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

const REFRESH_MINUTES: i64 = 10;
/// Opening the panel reads the calendars again if the last time is longer ago than this.
const STALE_MINUTES: i64 = 2;
const SOURCES: &str = "calendars";
/// The name of the secret, and the id of its calendar.
const GOOGLE: &str = "google";
const SIGNED_OUT: &str = "Google ended the sign-in. Sign in to Google Calendar again.";

/// Whether the person is signed in to Google. `Missing` when this build has no Google app to sign in to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Google {
    Missing,
    Out,
    In,
}

/// A panic elsewhere must not take the feature down with it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A meeting waiting for a yes in the camera window.
#[derive(Clone)]
pub struct Ask {
    pub meeting: Meeting,
    pub camera: bool,
}

#[derive(Default)]
struct Wake {
    refresh: bool,
    /// Something changed, so look again without waiting.
    look: bool,
    stop: bool,
}

/// Locks are held briefly and one at a time, and never while calling the host or the network.
pub struct Inner {
    pub host: HostRef,
    pub agent: ureq::Agent,
    pub tz: Tz,
    config: Mutex<Config>,
    pub feeds: Mutex<Vec<Feed>>,
    pub events: Mutex<Vec<Meeting>>,
    refreshed: Mutex<Option<Time>>,
    armed: Mutex<Time>,
    joined: Mutex<HashSet<String>>,
    dismissed: Mutex<HashSet<String>>,
    /// The meeting on the details page.
    pub shown: Mutex<Option<String>>,
    pub ask: Mutex<Option<Ask>>,
    pub forecast: Mutex<Option<Forecast>>,
    /// Held while fetching, so two pages asking at once make one request.
    pub weather_turn: Mutex<Option<(Time, String)>>,
    pub flights: Tracker,
    pub counters: Mutex<Option<(Counters, Instant)>>,
    /// The cards before and after the last change, to take it back.
    pub changed: Mutex<Option<(Vec<Card>, Vec<Card>)>>,
    client: Option<google::Client>,
    token: Mutex<Option<Token>>,
    /// Set to true to give up on the sign-in that is waiting for the browser.
    signing_in: Mutex<Option<Arc<AtomicBool>>>,
    /// The event whose adding failed, and the id it was sent with.
    unsure: Mutex<Option<(String, String)>>,
    tray: Mutex<Option<Tray>>,
    me: std::sync::Weak<Self>,
    wake: Mutex<Wake>,
    bell: Condvar,
}

impl Inner {
    pub fn new(host: HostRef, client: Option<google::Client>) -> Arc<Self> {
        let config = Config::read(&host.settings());
        let tz = iana_time_zone::get_timezone().ok().and_then(|z| z.parse().ok()).unwrap_or(Tz::UTC);
        let sources = read_sources(&host);
        let mut feeds: Vec<Feed> = sources.into_iter().map(|source| Feed { source, calendar: None, error: None, etag: None }).collect();
        let token = client.as_ref().and_then(|_| read_token(&host));
        feeds.extend(token.as_ref().map(|_| google_feed()));
        Arc::new_cyclic(|me| Self {
            host,
            agent: calendar::agent(),
            tz,
            config: Mutex::new(config),
            feeds: Mutex::new(feeds),
            events: Mutex::default(),
            refreshed: Mutex::default(),
            armed: Mutex::new(Utc::now()),
            joined: Mutex::default(),
            dismissed: Mutex::default(),
            shown: Mutex::default(),
            ask: Mutex::default(),
            forecast: Mutex::default(),
            weather_turn: Mutex::default(),
            flights: Tracker::default(),
            counters: Mutex::default(),
            changed: Mutex::default(),
            client,
            token: Mutex::new(token),
            signing_in: Mutex::default(),
            unsure: Mutex::default(),
            tray: Mutex::default(),
            me: me.clone(),
            wake: Mutex::new(Wake { refresh: true, ..Wake::default() }),
            bell: Condvar::new(),
        })
    }

    /// A copy, so that no caller holds the lock.
    pub fn config(&self) -> Config {
        lock(&self.config).clone()
    }

    pub fn has_calendars(&self) -> bool {
        self.config().sample_data || !lock(&self.feeds).is_empty()
    }

    pub fn h24(&self) -> bool {
        match self.config().clock.as_str() {
            "24" => true,
            "12" => false,
            _ => sys::uses_24h(),
        }
    }

    // The thread.

    pub fn stop(&self) {
        lock(&self.wake).stop = true;
        self.stop_signing_in();
        self.bell.notify_all();
        // Takes the icon away, and ends the circle of references through its handler.
        drop(lock(&self.tray).take());
    }

    pub fn refresh_soon(&self) {
        lock(&self.wake).refresh = true;
        self.bell.notify_all();
    }

    fn look_again(&self) {
        lock(&self.wake).look = true;
        self.bell.notify_all();
    }

    pub fn work(self: Arc<Self>) {
        let mut before = String::new();
        loop {
            {
                let mut wake = lock(&self.wake);
                if wake.stop {
                    return;
                }
                let asked = std::mem::take(&mut wake.refresh);
                wake.look = false;
                drop(wake);
                if asked || self.age().is_none_or(|a| a >= TimeDelta::minutes(REFRESH_MINUTES)) {
                    self.refresh();
                }
            }
            let now = Utc::now();
            self.rebuild(now);
            self.auto_join(now);
            self.update_tray(now);
            let after = self.fingerprint(now);
            if after != before {
                before = after;
                self.host.emit("home", json!({}));
                self.host.emit("agenda", json!({}));
            }
            let wait = (self.next_look(now) - Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(30);
            let wake = lock(&self.wake);
            if !(wake.stop || wake.look || wake.refresh) {
                drop(self.bell.wait_timeout(wake, wait));
            }
        }
    }

    fn age(&self) -> Option<TimeDelta> {
        lock(&self.refreshed).map(|t| (Utc::now() - t).abs())
    }

    pub fn refresh_if_stale(&self) {
        if self.has_calendars() && self.age().is_some_and(|a| a >= TimeDelta::minutes(STALE_MINUTES)) {
            self.refresh_soon();
        }
    }

    /// Reads every calendar once. Slow, so no lock is held meanwhile.
    fn refresh(&self) {
        *lock(&self.refreshed) = Some(Utc::now());
        let config = self.config();
        if !config.calendar_enabled || config.sample_data {
            return;
        }
        let todo: Vec<(Source, Option<String>)> = lock(&self.feeds).iter().map(|f| (f.source.clone(), f.etag.clone())).collect();
        for (source, etag) in todo {
            if source.id == GOOGLE {
                self.refresh_google();
                continue;
            }
            let read = calendar::fetch(&self.agent, &source.url, etag.as_deref()).and_then(|f| match f {
                Fetched::Unchanged => Ok(None),
                Fetched::New { text, etag } => Ok(Some((Calendar::parse(&text, self.tz)?, etag))),
            });
            if let Some(feed) = lock(&self.feeds).iter_mut().find(|f| f.source.id == source.id) {
                match read {
                    // What was read before stays up while the calendar can't be reached.
                    Err(e) => feed.error = Some(e),
                    Ok(new) => {
                        feed.error = None;
                        if let Some((calendar, etag)) = new {
                            feed.calendar = Some(calendar);
                            feed.etag = etag;
                        }
                    }
                }
            }
        }
    }

    pub fn rebuild(&self, now: Time) {
        let config = self.config();
        let (from, to) = model::span(now, config.days(), self.tz);
        let events: Vec<Meeting> = {
            let mut feeds = lock(&self.feeds);
            let has_sample = feeds.iter().any(|f| f.source.id == "sample");
            if config.sample_data && !has_sample {
                feeds.push(calendar::sample(now, self.tz));
            } else if !config.sample_data && has_sample {
                feeds.retain(|f| f.source.id != "sample");
            }
            let shown = |f: &&Feed| (f.source.id == "sample") == config.sample_data && !config.hidden_calendars.contains(&f.source.id);
            if config.calendar_enabled {
                let mut all: Vec<Meeting> = feeds.iter().filter(shown).flat_map(|f| calendar::read_feed(f, from, to)).collect();
                // The same calendar may also be here by its link.
                let both: HashSet<String> = all.iter().filter_map(|m| m.id.strip_prefix("google/").map(Into::into)).collect();
                all.retain(|m| m.calendar_id == GOOGLE || m.id.split_once('/').is_none_or(|(_, event)| !both.contains(event)));
                all
            } else {
                vec![]
            }
        };
        let alive: HashSet<String> = events.iter().map(|e| e.id.clone()).collect();
        lock(&self.dismissed).retain(|id| alive.contains(id));
        *lock(&self.events) = events;
    }

    /// Changes when a page showing meetings has to be drawn again.
    fn fingerprint(&self, now: Time) -> String {
        let lead = self.config().lead();
        let events = lock(&self.events);
        let due = model::carded(&events, now, lead).map(|m| (m.id.clone(), model::countdown(m.start, now)));
        let list: Vec<_> = model::agenda(&events, now).iter().map(|m| (&m.id, &m.title, m.end, &m.link)).collect();
        format!("{due:?}{list:?}")
    }

    /// The next moment anything can change. With no meetings near, that is the next refresh.
    fn next_look(&self, now: Time) -> Time {
        let config = self.config();
        let mut next = now + TimeDelta::minutes(REFRESH_MINUTES);
        let events = lock(&self.events);
        let tray = config.tray != "0";
        let counting = model::carded(&events, now, config.lead()).is_some()
            || tray && model::tray_event(&events, now, self.tz, config.tray_rule(), &lock(&self.dismissed)).is_some();
        if counting {
            next = now + TimeDelta::milliseconds(60_000 - now.timestamp_millis().rem_euclid(60_000));
        }
        let early = [config.lead(), config.tray_rule().lead.unwrap_or(0)];
        for e in model::agenda(&events, now) {
            let times = early.map(|m| e.start - TimeDelta::minutes(m)).into_iter().chain([e.start, e.end]);
            next = times.filter(|t| *t > now).fold(next, Time::min);
        }
        next
    }

    fn auto_join(&self, now: Time) {
        let config = self.config();
        if !config.auto_join || lock(&self.ask).is_some() {
            return;
        }
        let armed = *lock(&self.armed);
        let due = {
            let (events, joined) = (lock(&self.events), lock(&self.joined));
            model::auto_join(&events, now, config.lead(), armed, config.auto_join_named_only, &joined).cloned()
        };
        let Some(meeting) = due else { return };
        // Marked before asking, so saying no isn't followed by the same question a minute later.
        lock(&self.joined).insert(meeting.id.clone());
        if let Err(e) = self.join(&meeting, true) {
            self.host.toast(&e);
        }
    }

    // Acting on a meeting.

    pub fn meeting(&self, id: &str) -> Result<Meeting> {
        lock(&self.events).iter().find(|m| m.id == id).cloned().ok_or_else(|| "This meeting is no longer available.".into())
    }

    /// `uninvited` marks auto join, the only case that may have to ask first.
    pub fn join(&self, meeting: &Meeting, uninvited: bool) -> Result<Outcome> {
        let Some(link) = &meeting.link else { return self.open_in_calendar(meeting) };
        let config = self.config();
        // The preview is itself a question, so there is never a second one.
        if config.camera_preview || uninvited && config.auto_join_confirms {
            *lock(&self.ask) = Some(Ask { meeting: meeting.clone(), camera: config.camera_preview });
            return self.open_camera_window(config.camera_preview);
        }
        self.launch(link)?;
        Ok(Outcome::Close)
    }

    pub fn launch(&self, link: &calendar::link::MeetingLink) -> Result {
        if link.app_url().is_some_and(|url| sys::open_in_app(&url)) {
            return Ok(());
        }
        let (url, browser) = (link.web_url(), self.config().meeting_browser);
        if !browser.is_empty() && sys::open_in_browser(&browser, &url) {
            return Ok(());
        }
        self.host.open_url(&url)
    }

    pub fn open_camera_window(&self, camera: bool) -> Result<Outcome> {
        self.host.open_window(Window {
            name: "camera".into(),
            page: "camera.html".into(),
            title: "Camera".into(),
            width: 640.0,
            // The page shows it, at its own height, once the camera is ready.
            height: if camera { 0.0 } else { 150.0 },
            resizable: false,
            always_on_top: true,
            ..Window::default()
        })?;
        Ok(Outcome::Close)
    }

    pub fn copy_link(&self, meeting: &Meeting) -> Result<Outcome> {
        let link = meeting.link.as_ref().ok_or("This meeting has no link.")?;
        self.host.copy_text(&link.text)?;
        self.host.toast("Meeting link copied");
        Ok(Outcome::Close)
    }

    /// Opens a page of the settings window.
    pub fn open_settings(&self, tab: &str) -> Result {
        self.host.ask("settings", "showSettings", json!({ "tab": tab })).map(drop)
    }

    pub fn day_page(&self, meeting: &Meeting) -> Option<String> {
        let feeds = lock(&self.feeds);
        let source = &feeds.iter().find(|f| f.source.id == meeting.calendar_id)?.source;
        model::day_url(&source.url, source.account().as_deref(), meeting.start, self.tz)
    }

    /// A calendar without a web page of its own shows the details here instead.
    pub fn open_in_calendar(&self, meeting: &Meeting) -> Result<Outcome> {
        match self.day_page(meeting) {
            Some(url) => {
                self.host.open_url(&url)?;
                Ok(Outcome::Close)
            }
            None => self.show_details(meeting),
        }
    }

    pub fn show_details(&self, meeting: &Meeting) -> Result<Outcome> {
        *lock(&self.shown) = Some(meeting.id.clone());
        Ok(Outcome::View("details".into()))
    }

    pub fn next_joinable(&self, now: Time) -> Option<Meeting> {
        let lead = self.config().lead();
        model::joinable(&lock(&self.events), now, lead).cloned()
    }

    // Settings and calendars.

    pub fn settings_changed(&self, settings: &Value) {
        let mut new = Config::read(settings);
        let (typed, before) = (new.flight_number.trim().to_string(), self.config().flight_number);
        // The settings page takes any text, so a wrong number is refused here and the old one stays.
        new.flight_number = match flight::number(&typed) {
            Some(number) => number,
            None if typed.is_empty() => typed,
            None => {
                if typed != before {
                    self.host.toast("Enter a flight number, such as BA282.");
                }
                flight::number(&before).unwrap_or_default()
            }
        };
        let fixed = settings["flightNumber"].as_str().is_some_and(|t| t != new.flight_number);
        let old = std::mem::replace(&mut *lock(&self.config), new.clone());
        if fixed {
            // The app reports this back at once. By then it is what this feature already has.
            let mut all = settings.clone();
            all["flightNumber"] = json!(new.flight_number);
            if let Err(e) = self.host.save_settings(all) {
                self.host.log(&e);
            }
        }
        if old == new {
            return;
        }
        if new.auto_join && !old.auto_join {
            *lock(&self.armed) = Utc::now();
        }
        if new.flight_number != old.flight_number {
            self.flights.forget();
        }
        self.rebuild(Utc::now());
        self.host.emit("layout", json!({}));
        self.host.commands_changed();
        if new.calendar_enabled && (!old.calendar_enabled || old.sample_data && !new.sample_data) {
            self.refresh_soon();
        }
        self.look_again();
    }

    /// Changes settings from one of the feature's own views.
    pub fn edit(&self, change: impl FnOnce(&mut Config)) -> Result {
        let mut new = self.config();
        change(&mut new);
        let mut all = self.host.settings();
        new.write(&mut all);
        self.host.save_settings(all.clone())?;
        // The app reports the change too. This one is for a host that doesn't, and is harmless twice.
        self.settings_changed(&all);
        Ok(())
    }

    fn save_sources(&self) -> Result {
        let sources: Vec<Source> = lock(&self.feeds).iter().filter(|f| !["sample", GOOGLE].contains(&f.source.id.as_str())).map(|f| f.source.clone()).collect();
        let text = json!(sources).to_string();
        self.host.set_secret(SOURCES, (!sources.is_empty()).then_some(text.as_str()))
    }

    pub fn add_calendar(&self, text: &str) -> Result {
        let url = calendar::feed_url(text)?;
        let known: Vec<Source> = lock(&self.feeds).iter().map(|f| f.source.clone()).collect();
        if known.iter().any(|s| s.url == url) {
            return Err("That calendar is already here.".into());
        }
        let Fetched::New { text, etag } = calendar::fetch(&self.agent, &url, None)? else {
            return Err("The calendar's site sent nothing.".into());
        };
        let read = Calendar::parse(&text, self.tz)?;
        let source = calendar::new_source(url, &read, &known);
        let id = source.id.clone();
        lock(&self.feeds).push(Feed { source, calendar: Some(read), error: None, etag });
        if let Err(e) = self.save_sources() {
            lock(&self.feeds).retain(|f| f.source.id != id);
            return Err(e);
        }
        self.host.log("calendar added");
        self.rebuild(Utc::now());
        self.host.commands_changed();
        self.look_again();
        Ok(())
    }

    pub fn remove_calendar(&self, id: &str) -> Result {
        if id == GOOGLE {
            return self.sign_out();
        }
        lock(&self.feeds).retain(|f| f.source.id != id);
        self.save_sources()?;
        if self.config().hidden_calendars.iter().any(|h| h == id) {
            self.edit(|c| c.hidden_calendars.retain(|h| h != id))?;
        }
        self.host.log("calendar removed");
        self.rebuild(Utc::now());
        self.host.commands_changed();
        self.look_again();
        Ok(())
    }

    // Google.

    pub fn google(&self) -> Google {
        match (&self.client, &*lock(&self.token)) {
            (None, _) => Google::Missing,
            (_, None) => Google::Out,
            _ => Google::In,
        }
    }

    /// Whether Create Event adds the event itself. Trying things out with sample data never touches a real calendar.
    pub fn adds_events(&self) -> bool {
        let config = self.config();
        self.google() == Google::In && config.create_in == "google" && !config.sample_data
    }

    fn stop_signing_in(&self) {
        if let Some(old) = lock(&self.signing_in).take() {
            old.store(true, Ordering::SeqCst);
        }
    }

    /// Opens the browser and returns. A thread of its own waits for the person, who may take minutes or never come back.
    pub fn sign_in(&self) -> Result<Outcome> {
        let client = self.client.clone().ok_or("This copy of Niwcast can't sign in to Google.")?;
        let me = self.me.upgrade().ok_or("Niwcast is closing.")?;
        self.stop_signing_in();
        let (attempt, page) = google::SignIn::begin(client)?;
        let stop = Arc::new(AtomicBool::new(false));
        *lock(&self.signing_in) = Some(stop.clone());
        self.host.open_url(&page)?;
        let wait = move || match attempt.finish(&me.agent, &stop) {
            Ok(Some(token)) if !stop.load(Ordering::SeqCst) => match me.signed_in(token) {
                Ok(()) => me.host.toast("Signed in to Google Calendar"),
                Err(e) => me.host.toast(&e),
            },
            Ok(_) => {}
            Err(e) => me.host.toast(&e),
        };
        std::thread::Builder::new().name("google-sign-in".into()).spawn(wait).map_err(|e| e.to_string())?;
        self.host.toast("Finish signing in in your browser.");
        Ok(Outcome::Close)
    }

    fn signed_in(&self, token: Token) -> Result {
        self.host.set_secret(GOOGLE, Some(&json!(token).to_string()))?;
        *lock(&self.token) = Some(token);
        {
            let mut feeds = lock(&self.feeds);
            feeds.retain(|f| f.source.id != GOOGLE);
            feeds.push(google_feed());
        }
        self.host.log("signed in to google");
        self.edit(|c| {
            c.create_in = "google".into();
            c.hidden_calendars.retain(|h| h != GOOGLE);
        })?;
        self.host.commands_changed();
        self.refresh_soon();
        Ok(())
    }

    /// Forgets the sign-in on this PC.
    fn forget_google(&self) -> Result {
        *lock(&self.token) = None;
        lock(&self.feeds).retain(|f| f.source.id != GOOGLE);
        self.host.set_secret(GOOGLE, None)?;
        self.host.log("signed out of google");
        self.rebuild(Utc::now());
        self.host.commands_changed();
        self.look_again();
        Ok(())
    }

    pub fn sign_out(&self) -> Result {
        self.stop_signing_in();
        let token = lock(&self.token).clone();
        self.forget_google()?;
        let told = matches!((&self.client, token), (Some(client), Some(token)) if client.sign_out(&self.agent, &token));
        self.host.toast(if told { "Signed out of Google Calendar" } else { "Signed out on this PC. Google couldn't be told, so remove Niwcast in your Google Account too." });
        Ok(())
    }

    /// Runs a request with a token that works, renewing it when it is about to end or was refused.
    fn with_google<T>(&self, ask: impl Fn(&google::Client, &str) -> std::result::Result<T, Failure>) -> Result<T> {
        let client = self.client.as_ref().ok_or(SIGNED_OUT)?;
        let mut token = lock(&self.token).clone().ok_or(SIGNED_OUT)?;
        let mut renewed = false;
        loop {
            if renewed || token.expires - Utc::now() > TimeDelta::minutes(1) {
                match ask(client, &token.access) {
                    Ok(answer) => return Ok(answer),
                    Err(Failure::Say(e)) => return Err(e),
                    Err(Failure::Refused) if renewed => return Err("Google Calendar refused the request. Try again later.".into()),
                    Err(Failure::Refused) => {}
                }
            }
            renewed = true;
            match client.renew(&self.agent, &token) {
                Ok(new) => {
                    let mut kept = lock(&self.token);
                    // Signed out, or in again, while Google was answering.
                    if kept.as_ref().is_none_or(|t| t.refresh != token.refresh) {
                        return Err(SIGNED_OUT.into());
                    }
                    *kept = Some(new.clone());
                    drop(kept);
                    self.host.set_secret(GOOGLE, Some(&json!(new).to_string()))?;
                    if self.google() == Google::Out {
                        // Signed out between those two lines, so what was just written goes again.
                        self.host.set_secret(GOOGLE, None)?;
                        return Err(SIGNED_OUT.into());
                    }
                    token = new;
                }
                Err(Failure::Say(e)) => return Err(e),
                Err(Failure::Refused) => {
                    if lock(&self.token).as_ref().is_some_and(|t| t.refresh == token.refresh) {
                        self.forget_google()?;
                        // This is often found out in the background, where nothing else would say so.
                        self.host.toast(SIGNED_OUT);
                    }
                    return Err(SIGNED_OUT.into());
                }
            }
        }
    }

    fn refresh_google(&self) {
        let now = Utc::now();
        // A little more than the longest choice in Days to Show, so that changing it needs no new request.
        let (from, to) = (now - TimeDelta::days(1), now + TimeDelta::days(8));
        let read = self.with_google(|client, access| client.read(&self.agent, access, from, to));
        let read = read.and_then(|(name, text)| Ok((name, Calendar::parse(&text, self.tz)?)));
        if let Some(feed) = lock(&self.feeds).iter_mut().find(|f| f.source.id == GOOGLE) {
            match read {
                Err(e) => feed.error = Some(e),
                Ok((name, calendar)) => {
                    feed.error = None;
                    feed.calendar = Some(calendar);
                    // The main calendar is named after the account's address.
                    feed.source.name = name.unwrap_or_else(|| feed.source.name.clone());
                }
            }
        }
    }

    pub fn add_event(&self, title: &str, offset: i64, length: i64) -> Result {
        let (title, start, end) = model::new_event(title, Utc::now(), offset, length)?;
        // Trying again after an answer got lost must not make a second event.
        let what = format!("{offset} {length} {title}");
        let id = lock(&self.unsure).take().filter(|(w, _)| *w == what).map_or_else(google::new_id, |(_, id)| id);
        let added = self.with_google(|client, access| client.add(&self.agent, access, &id, title, start, end));
        if added.is_err() {
            *lock(&self.unsure) = Some((what, id));
        } else {
            self.host.log("event created");
            self.host.toast("Event created");
            self.refresh_soon();
        }
        added
    }

    // The icon next to the clock.

    fn update_tray(&self, now: Time) {
        let config = self.config();
        let on = config.calendar_enabled && config.tray != "0" && self.has_calendars() && !lock(&self.wake).stop;
        if !on {
            drop(lock(&self.tray).take());
            return;
        }
        let event = {
            let (events, dismissed) = (lock(&self.events), lock(&self.dismissed));
            model::tray_event(&events, now, self.tz, config.tray_rule(), &dismissed).cloned()
        };
        let tip = match &event {
            Some(e) => Some(format!("{} • {}", model::short_title(&e.title), model::tray_countdown(e, now))),
            None if config.tray_hides_when_empty => None,
            None if self.nothing_left_today(now) => Some(tr!("No upcoming events")),
            None => Some(tr!("Niwcast calendar")),
        };
        // Windows shows no text next to an icon, so Meeting Title puts the minutes on the icon itself.
        let left = event.filter(|e| config.tray == "2" && e.start > now).map(|e| (e.start - now).num_seconds());
        let minutes = left.and_then(|s| u32::try_from((s + 59) / 60).ok()).filter(|m| *m < 100);
        let mut tray = lock(&self.tray);
        if tray.is_none() {
            let Some(me) = self.me.upgrade() else { return };
            match Tray::start("Niwcast calendar", me) {
                Ok(t) => *tray = Some(t),
                Err(e) => {
                    drop(tray);
                    self.host.log(&e);
                    return;
                }
            }
        }
        if let Some(tray) = tray.as_ref() {
            tray.show(tip.as_deref().map(|t| (t, Picture::both(icon::draw(minutes)))));
        }
    }

    fn nothing_left_today(&self, now: Time) -> bool {
        let linked_only = self.config().tray_linked_only;
        let events = lock(&self.events);
        !model::agenda(&events, now).iter().any(|e| (e.link.is_some() || !linked_only) && model::same_day(e.start.max(now), now, self.tz))
    }

    fn tray_meeting(&self, now: Time) -> Option<Meeting> {
        let rule = self.config().tray_rule();
        let (events, dismissed) = (lock(&self.events), lock(&self.dismissed));
        model::tray_event(&events, now, self.tz, rule, &dismissed).cloned()
    }
}

impl TrayHandler for Inner {
    fn menu(&self) -> Vec<MenuItem> {
        let (now, h24) = (Utc::now(), self.h24());
        let pick = |id: String, label: &str| MenuItem::pick(id, lang::tr(label));
        let signed = |id, label, sign, color: &str| MenuItem::Signed { id, label, sign, color: rgb(color) };
        let mut items = vec![];
        if let Some(m) = self.tray_meeting(now) {
            if m.link.is_some() {
                items.push(signed(format!("join:{}", m.id), tr!("Join {0}", model::short_title(&m.title)), Sign::Camera, &m.color));
            }
            items.push(pick(format!("calendar:{}", m.id), "Open in Calendar"));
            items.push(pick(format!("dismiss:{}", m.id), "Dismiss Event"));
            items.push(MenuItem::Line);
        }
        let events = lock(&self.events);
        let mut day = String::new();
        for m in model::agenda(&events, now).into_iter().take(20) {
            let title = model::day_title(m.start, now, self.tz);
            if title != day {
                items.push(MenuItem::Heading(title.clone()));
                day = title;
            }
            let label = format!("{}  {}", model::time_range(m, self.tz, h24), m.title);
            let sign = if m.in_progress(now) { Sign::Dot } else { Sign::Ring };
            items.push(signed(format!("join:{}", m.id), label, sign, &m.color));
        }
        if !day.is_empty() {
            items.push(MenuItem::Line);
        }
        items.push(pick("schedule:".into(), "My Schedule"));
        items.push(pick("settings:".into(), "Calendar Settings…"));
        items
    }

    fn pick(&self, id: &str) {
        let (what, id) = id.split_once(':').unwrap_or((id, ""));
        let done = match what {
            "schedule" => Ok(Outcome::View("schedule".into())),
            "settings" => self.open_settings("calendar").map(|_| Outcome::Close),
            "dismiss" => {
                lock(&self.dismissed).insert(id.into());
                self.look_again();
                return;
            }
            "join" => self.meeting(id).and_then(|m| self.join(&m, false)),
            _ => self.meeting(id).and_then(|m| self.open_in_calendar(&m)),
        };
        match done {
            Ok(Outcome::View(view)) => self.host.show_view(&view),
            Ok(_) => {}
            Err(e) => self.host.toast(&e),
        }
    }
}

/// `#0b8043`. Anything else becomes grey.
fn rgb(color: &str) -> [u8; 3] {
    let hex = color.strip_prefix('#').filter(|h| h.len() == 6).and_then(|h| u32::from_str_radix(h, 16).ok());
    let [_, r, g, b] = hex.unwrap_or(0x808080).to_be_bytes();
    [r, g, b]
}

fn google_feed() -> Feed {
    let source = Source { id: GOOGLE.into(), name: "Google Calendar".into(), color: "#60a5fa".into(), url: "https://calendar.google.com/calendar/".into() };
    Feed { source, calendar: None, error: None, etag: None }
}

fn read_token(host: &HostRef) -> Option<Token> {
    use serde::Deserialize;
    Token::deserialize(host.secret(GOOGLE)?.parse::<Value>().ok()?).ok()
}

fn read_sources(host: &HostRef) -> Vec<Source> {
    use serde::Deserialize;
    let Some(text) = host.secret(SOURCES) else { return vec![] };
    let read = text.parse::<Value>().ok().and_then(|v| Vec::<Source>::deserialize(v).ok());
    read.unwrap_or_else(|| {
        host.log("the list of calendars could not be read");
        vec![]
    })
}
