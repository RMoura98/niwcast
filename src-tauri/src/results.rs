//! Turns what was typed into rows, and runs the row that was picked.
use crate::{
    features::Features,
    log::Log,
    clips, panel, paths,
    region,
    settings::{save, Settings},
    App,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{Datelike, Local, Timelike};
use niwcast_core::{
    calc::{calculate, Answer, CalcResult, Feed, NumberFormat, RateStatus},
    color::Color,
    quicklinks::{Destination, Quicklink, QuicklinkLibrary},
    Context, Engine, Hit, Item, LocalTime,
};
use niwcast_feature::{Action, Outcome, Row, Value};
use niwcast_settings::shell::InstalledApp;
use niwcast_notes_snippets::text::{connect_clipboard, ClipboardLink};
use niwcast_windows::{self as windows, AppKind, ClipFilter, ClipItem, ClipKind, ClipboardHistory, ClipboardWatcher};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicIsize, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

const SUGGESTIONS: usize = 6;
const RESULTS: usize = 30;
const RESCAN_AFTER: Duration = Duration::from_secs(300);
/// Programs without an icon this large give a smaller one, which the panel centres.
const ICON_SIZE: u32 = 64;
/// Clipboard entries listed at once. Searching reaches the older ones.
const CLIPS: usize = 300;

pub fn act(id: &str) -> Action {
    let (label, keys) = match id {
        "launch" => return Action::new("open", "Open Application", "Enter"),
        "command" => return Action::new("open", "Run Command", "Enter"),
        "link" => return Action::new("open", "Open Quicklink", "Enter"),
        "answer" => return Action::new("copy", "Copy Answer", "Enter"),
        "unpin" => return Action::new("pin", "Unpin Entry", "Ctrl+."),
        "favorite" => ("Add to Favorites", "Ctrl+."),
        "unfavorite" => return Action::new("favorite", "Remove from Favorites", "Ctrl+."),
        "pin-emoji" => return Action::new("pin", "Pin Emoji", "Ctrl+."),
        "unpin-emoji" => return Action::new("pin", "Unpin Emoji", "Ctrl+."),
        "admin" => ("Run as Administrator", "Ctrl+Shift+Enter"),
        "copy-path" => ("Copy Path", "Ctrl+Shift+C"),
        "folder" => ("Show in File Explorer", "Ctrl+Enter"),
        "plain" => ("Paste as Plain Text", "Ctrl+Shift+V"),
        "reveal" => return Action::new("folder", "Show in File Explorer", "Ctrl+F"),
        "open-file" => ("Open", ""),
        "copy-text" => ("Copy Text", "Ctrl+Shift+T"),
        "paste" => ("Paste to Active App", "Enter"),
        "copy" => ("Copy to Clipboard", "Ctrl+Enter"),
        "pin" => ("Pin Entry", "Ctrl+."),
        "delete" => ("Delete Entry", "Ctrl+X"),
        _ => ("Open", "Enter"),
    };
    Action::new(id, label, keys)
}

struct Command {
    id: &'static str,
    title: &'static str,
    keywords: &'static [&'static str],
}

const COMMANDS: &[Command] = &[
    Command { id: "cmd:clipboard", title: "Clipboard History", keywords: &["paste", "copied"] },
    Command { id: "cmd:paste-next", title: "Paste Sequentially", keywords: &["clipboard", "queue"] },
    Command { id: "cmd:emoji", title: "Search Emoji & Symbols", keywords: &["symbols", "smileys"] },
    Command { id: "cmd:quicklinks", title: "Edit Quicklinks", keywords: &["links", "bookmarks"] },
    Command { id: "cmd:log", title: "Show Log", keywords: &["debug"] },
    Command { id: "cmd:quit", title: "Quit Niwcast", keywords: &["exit"] },
];

fn symbol(command: &str) -> &'static str {
    match command {
        "cmd:clipboard" | "cmd:paste-next" => "clipboard",
        "cmd:emoji" => "emoji",
        "cmd:quicklinks" => "link",
        "cmd:log" => "log",
        _ => "quit",
    }
}

pub struct Results(Arc<Shared>);

struct Shared {
    app: AppHandle,
    engine: Mutex<Engine>,
    apps: RwLock<HashMap<String, windows::App>>,
    scanned: Mutex<Option<Instant>>,
    app_items: Mutex<Vec<Item>>,
    /// Pages of the Windows Settings app.
    pages: Vec<windows::SettingsPage>,
    /// None while the history is off. Recording stops when the watcher is dropped.
    clipboard: Mutex<Option<(ClipboardHistory, ClipboardWatcher)>>,
    /// The window to paste into.
    before: AtomicIsize,
    memory_path: PathBuf,
    quicklinks_path: PathBuf,
    quicklinks_read: Mutex<Option<SystemTime>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Unix seconds.
fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Shared {
    fn save_memory(&self) {
        let memory = lock(&self.engine).memory();
        if let Err(e) = save(&self.memory_path, memory.as_bytes()) {
            self.app.state::<App>().log.write(format!("memory not saved: {e}"));
        }
    }

    fn history(&self) -> Option<ClipboardHistory> {
        lock(&self.clipboard).as_ref().map(|(history, _)| history.clone())
    }

    fn refresh_items(&self, features: &Features) {
        let mut items = command_items(&self.app.state::<App>().settings(), &features.commands());
        items.extend(lock(&self.app_items).iter().cloned());
        items.extend(self.pages.iter().map(|p| Item {
            id: format!("win:{}", p.id),
            title: p.name.clone(),
            keywords: p.keywords.clone(),
            priority: 2,
            ..Item::default()
        }));
        if let Some(window) = features.settings_window() {
            items.retain(|item| !window.is_hidden(&command_key(&item.id)));
            for item in &mut items {
                let key = command_key(&item.id);
                item.alias = window.alias(&key);
                item.has_hot_key = window.shortcut(&key).is_some();
            }
        }
        lock(&self.engine).set_items(items);
    }
}

impl Results {
    /// A feature's commands changed.
    pub fn refresh_items(&self, features: &Features) {
        self.0.refresh_items(features);
    }

    /// The window to paste into while the panel is open.
    pub fn before(&self) -> isize {
        self.0.before.load(Ordering::SeqCst)
    }

    /// `follow` comes next, once `App` is in place.
    pub fn start(app: &AppHandle, log: &Log, problems: &mut Vec<String>) -> Self {
        let dir = paths::data(app);
        let config = paths::config(app);
        let memory_path = dir.join("memory.json");
        let quicklinks_path = config.join("quicklinks.json");

        let language = sys_locale::get_locale().unwrap_or_default();
        let mut engine = Engine::new(&[language.as_str()]);
        if let Ok(saved) = fs::read_to_string(&memory_path) {
            if let Err(e) = engine.restore(&saved, now()) {
                log.write(format!("memory.json is damaged, starting fresh: {e}"));
                let _ = fs::rename(&memory_path, memory_path.with_extension("damaged.json"));
            }
        }
        if let Err(e) = load_quicklinks(&mut engine, &quicklinks_path) {
            log.write(format!("quicklinks: {e}"));
            problems.push(format!("Quicklinks: {e}"));
        }
        Self(Arc::new(Shared {
            app: app.clone(),
            engine: Mutex::new(engine),
            apps: RwLock::default(),
            scanned: Mutex::new(None),
            app_items: Mutex::default(),
            pages: windows::settings_pages(),
            clipboard: Mutex::default(),
            before: AtomicIsize::new(0),
            memory_path,
            quicklinks_path,
            quicklinks_read: Mutex::default(),
        }))
    }

    /// Takes over the settings, at start and after each change. Returns what went wrong, for the panel.
    pub fn follow(&self, settings: &Settings) -> Option<String> {
        {
            let mut engine = lock(&self.0.engine);
            engine.sensitivity = settings.search_sensitivity;
            engine.skin_tone = settings.emoji_skin_tone;
        }
        let log = &self.0.app.state::<App>().log;
        let mut clipboard = lock(&self.0.clipboard);
        if !settings.clipboard_history {
            if clipboard.take().is_some() {
                log.write("clipboard history off");
            }
            return None;
        }
        if clipboard.is_none() {
            let events = self.0.app.clone();
            let opened = ClipboardHistory::open(paths::data(&self.0.app).join("clipboard")).and_then(|history| {
                let watching = history.watch(move || drop(events.emit("results-changed", "clipboard")))?;
                Ok((history, watching))
            });
            match opened {
                Ok(opened) => {
                    log.write("clipboard history on");
                    *clipboard = Some(opened);
                }
                Err(e) => {
                    log.write(format!("clipboard history failed: {e}"));
                    return Some("Clipboard history could not start. See the log.".into());
                }
            }
        }
        let (history, _) = clipboard.as_ref()?;
        let days = u32::try_from(settings.clip_days).ok();
        for (what, done) in [
            ("keeping copies", history.set_retention_days(days)),
            ("reading text in pictures", history.set_text_search(settings.clip_text_search)),
        ] {
            if let Err(e) = done {
                log.write(format!("{what} failed: {e}"));
            }
        }
        None
    }

    pub fn forget_ranking(&self) {
        lock(&self.0.engine).usage.reset_all();
        self.0.save_memory();
    }

    /// Without the ones the person turned off.
    pub fn own_commands(&self) -> Vec<niwcast_feature::Command> {
        let own = |c: &Command| niwcast_feature::Command::new(&c.id[4..], c.title, symbol(c.id)).keywords(c.keywords.iter().copied());
        available(&self.0.app.state::<App>().settings()).map(own).collect()
    }

    /// Every page of the Windows Settings app, as commands.
    pub fn windows_settings(&self) -> Vec<niwcast_feature::Command> {
        let command = |p: &windows::SettingsPage| niwcast_feature::Command {
            subtitle: p.section.clone(),
            ..niwcast_feature::Command::new(&p.id, &p.name, "settings").keywords(p.keywords.iter().cloned())
        };
        self.0.pages.iter().map(command).collect()
    }

    pub fn installed_apps(&self) -> Vec<InstalledApp> {
        let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<InstalledApp> = apps
            .values()
            .map(|a| InstalledApp { id: a.id.clone(), name: a.name.clone(), path: a.path.clone() })
            .collect();
        all.sort_by_key(|a| a.name.to_lowercase());
        all
    }

    /// Quicklinks for backup and sync, by id.
    pub fn quicklinks(&self) -> Result<BTreeMap<String, Value>, String> {
        let engine = lock(&self.0.engine);
        engine.quicklinks.links().iter().map(|l| Ok((l.id.clone(), serde_json::to_value(l).map_err(|e| e.to_string())?))).collect()
    }

    /// Adds, replaces or deletes one quicklink. An unknown id adds a new one.
    pub fn import_quicklink(&self, id: &str, value: Option<&Value>) -> Result<(), String> {
        let mut engine = lock(&self.0.engine);
        let before = engine.quicklinks.clone();
        match value {
            None => engine.quicklinks.remove(id),
            Some(value) => {
                let mut link = value.clone();
                let fields = link.as_object_mut().ok_or("That quicklink can't be read.")?;
                fields.insert("id".into(), id.into());
                let link: Quicklink = serde_json::from_value(link).map_err(|_| "That quicklink can't be read.")?;
                if engine.quicklinks.get(id).is_some() {
                    engine.quicklinks.update(link).map_err(|e| e.to_string())?;
                } else {
                    // Its own id is new, so the same link coming twice is only added once.
                    engine.quicklinks.merge(vec![link]);
                }
            }
        }
        let json = serde_json::to_vec_pretty(&engine.quicklinks).map_err(|e| e.to_string())?;
        save(&self.0.quicklinks_path, &json).inspect_err(|_| engine.quicklinks = before)
    }

    /// Call just before the panel takes focus.
    pub fn opening(&self, app: &AppHandle) {
        self.0.before.store(windows::focused_window(), Ordering::SeqCst);
        let region = region::read();
        {
            let settings = &mut lock(&self.0.engine).settings;
            let english = app.state::<App>().settings().number_format == "english";
            let format = if english { NumberFormat::ENGLISH } else { region.format };
            (settings.clock, settings.format, settings.region) = (region.clock, format, region.currency);
        }
        self.reload_quicklinks(app);
        self.scan(app);
    }

    /// Picks up changes made to quicklinks.json in an editor.
    fn reload_quicklinks(&self, app: &AppHandle) {
        let changed = fs::metadata(&self.0.quicklinks_path).and_then(|m| m.modified()).ok();
        let mut seen = lock(&self.0.quicklinks_read);
        if changed.is_none() || *seen == changed {
            return;
        }
        *seen = changed;
        if let Err(e) = load_quicklinks(&mut lock(&self.0.engine), &self.0.quicklinks_path) {
            app.state::<App>().log.write(format!("quicklinks: {e}"));
        }
    }

    /// Reads the installed apps in the background, unless that was done moments ago.
    pub fn scan(&self, app: &AppHandle) {
        {
            let mut scanned = lock(&self.0.scanned);
            if scanned.is_some_and(|at| at.elapsed() < RESCAN_AFTER) {
                return;
            }
            *scanned = Some(Instant::now());
        }
        let (shared, app) = (self.0.clone(), app.clone());
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut found = windows::installed_apps();
            if let Some(names) = paths::sample_apps() {
                found.retain(|a| names.contains(&a.name.to_lowercase()));
            }
            let store = found.iter().filter(|a| a.kind == AppKind::Store).count();
            let mut items: Vec<Item> = vec![];
            items.extend(found.iter().map(|a| Item {
                id: format!("app:{}", a.id),
                title: a.name.clone(),
                subtitle: a.subtitle.clone(),
                keywords: a.keywords.clone(),
                priority: 4,
                ..Item::default()
            }));
            let count = found.len();
            *shared.apps.write().unwrap_or_else(|e| e.into_inner()) =
                found.into_iter().map(|a| (format!("app:{}", a.id), a)).collect();
            *lock(&shared.app_items) = items;
            app.state::<App>().features.refresh_settings_window(&app);
            shared.refresh_items(&app.state::<App>().features);
            app.state::<App>()
                .log
                .write(format!("apps found={count} store={store} ms={}", start.elapsed().as_millis()));
            let _ = app.emit("results-changed", "root");
        });
    }

    pub fn search(&self, features: &Features, view: &str, query: &str, filter: &str) -> Result<Vec<Row>, String> {
        Ok(match view {
            "clipboard" => self.clipboard_rows(query, filter),
            "emoji" => self.emoji_rows(query, filter),
            "root" => self.root_rows(features, query),
            _ => features.rows(view, query)?,
        })
    }

    fn root_rows(&self, features: &Features, query: &str) -> Vec<Row> {
        let settings = self.0.app.state::<App>().settings();
        let blank = query.trim().is_empty();
        let (favorites, hits, fallbacks) = {
            let engine = lock(&self.0.engine);
            if blank {
                // Until there is some history, the first apps fill the list.
                let mut hits = engine.suggestions(now());
                hits.extend(engine.query("", now(), usize::MAX));
                (engine.favorite_rows(), hits, None)
            } else {
                (vec![], engine.query(query, now(), RESULTS), engine.fallbacks(query))
            }
        };
        let commands = features.commands();
        let mut rows: Vec<Row> = hits.into_iter().filter_map(|h| self.row(h, &commands)).collect();
        if blank {
            let mut seen = HashSet::new();
            rows.retain(|r| r.id.starts_with("app:") && seen.insert(r.id.clone()));
            rows.truncate(if settings.show_suggestions { SUGGESTIONS } else { 0 });
            rows.iter_mut().for_each(|r| r.section = "Suggestions".into());
            let favorites = favorites.into_iter().filter_map(|f| self.row(f.hit, &commands));
            let mut favorites: Vec<Row> = favorites.collect();
            favorites.iter_mut().for_each(|r| r.section = "Favorites".into());
            let pinned: HashSet<String> = favorites.iter().map(|r| r.id.clone()).collect();
            rows.splice(0..0, favorites.into_iter().chain(features.home_rows()));
            let hidden = |id: &str| features.settings_window().is_some_and(|w| w.is_hidden(&command_key(id)));
            let own = available(&settings).map(|c| command_row(c.id, c.title, "Commands"));
            let added = commands.iter().map(|(id, c)| feature_row(id, c, "Commands"));
            rows.extend(own.chain(added).filter(|r| !pinned.contains(&r.id) && !hidden(&r.id)));
        } else {
            rows.retain(|r| settings.emoji_search || !r.id.starts_with("emoji:"));
            rows.extend(features.search(query));
        }
        {
            let engine = lock(&self.0.engine);
            for row in &mut rows {
                if let Some(key) = favorite_key(&row.id) {
                    row.actions.push(act(if engine.favorites.contains(key) { "unfavorite" } else { "favorite" }));
                }
            }
        }
        if let Some((heading, links)) = fallbacks {
            rows.extend(links.into_iter().map(|f| Row {
                id: format!("fallback:{}", f.id),
                title: f.title,
                accessory: "Quicklink".into(),
                section: heading.clone(),
                symbol: "link".into(),
                actions: vec![act("link")],
                ..Row::default()
            }));
        }
        rows
    }

    fn row(&self, hit: Hit, commands: &[(String, niwcast_feature::Command)]) -> Option<Row> {
        Some(match hit {
            Hit::Calculation { result } => self.calc_row(result),
            Hit::Item { id, title, .. } if id.starts_with("cmd:") => command_row(&id, &title, "Results"),
            Hit::Item { id, .. } if id.starts_with("f:") => {
                let (_, command) = commands.iter().find(|(known, _)| *known == id)?;
                feature_row(&id, command, "Results")
            }
            Hit::Item { id, title, .. } if id.starts_with("win:") => {
                let page = self.0.pages.iter().find(|p| id[4..] == p.id)?;
                Row {
                    subtitle: page.section.clone(),
                    accessory: "Windows Setting".into(),
                    section: "Results".into(),
                    symbol: "settings".into(),
                    actions: vec![act("open")],
                    id,
                    title,
                    ..Row::default()
                }
            }
            Hit::Item { id, title, .. } => {
                let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
                let app = apps.get(&id)?;
                let mut actions = vec![act("launch")];
                if app.kind == AppKind::Desktop {
                    actions.push(act("admin"));
                }
                if app.path.is_some() {
                    actions.insert(1, act("folder"));
                    actions.push(act("copy-path"));
                }
                Row {
                    subtitle: app.subtitle.clone().unwrap_or_default(),
                    accessory: "Application".into(),
                    section: "Results".into(),
                    has_icon: true,
                    symbol: "app".into(),
                    actions,
                    id,
                    title,
                    ..Row::default()
                }
            }
            Hit::Quicklink { id, name, text, .. } => Row {
                id: format!("link:{id}"),
                title: name,
                subtitle: text,
                accessory: "Quicklink".into(),
                section: "Results".into(),
                symbol: "link".into(),
                actions: vec![act("link")],
                ..Row::default()
            },
            hit @ Hit::Emoji { .. } => emoji_row(hit, "Emoji", false)?,
            Hit::OpenInBrowser { url } => Row {
                id: format!("web:{url}"),
                title: url,
                accessory: "Open in Browser".into(),
                section: "Results".into(),
                symbol: "globe".into(),
                actions: vec![act("open")],
                ..Row::default()
            },
            Hit::Color { css, formats } => Row {
                id: format!("color:{css}"),
                title: formats.first()?.text.clone(),
                section: "Color".into(),
                symbol: format!("color:{css}"),
                actions: formats
                    .iter()
                    .enumerate()
                    .map(|(i, f)| Action::new(f.title, &format!("Copy {}", f.title), if i == 0 { "Enter" } else { "" }))
                    .collect(),
                ..Row::default()
            },
            // Only among the favorites, and nothing adds files to those yet.
            Hit::File { .. } => return None,
        })
    }

    fn calc_row(&self, result: CalcResult) -> Row {
        let mut section = "Calculator".to_string();
        let mut waiting = None;
        let feeds = &result.rate_feeds;
        if !feeds.is_empty() {
            self.refresh_rates(feeds);
            // Named wherever the rates are used: both sources ask for it.
            section = format!("Calculator · {}", feeds.iter().map(|f| f.credit()).collect::<Vec<_>>().join(" · "));
            waiting = match lock(&self.0.engine).rate_status(feeds, now()) {
                RateStatus::Loading => Some("Getting exchange rates…"),
                RateStatus::Unavailable if feeds.contains(&Feed::Crypto) => Some("Crypto prices aren't available yet."),
                RateStatus::Unavailable => Some("Couldn't get exchange rates. Trying again soon."),
                RateStatus::Updated { .. } | RateStatus::Saved { .. } => None,
            };
        }
        let badges = [result.source_badge, result.target_badge];
        let badges = if badges.iter().any(Option::is_some) { badges.map(Option::unwrap_or_default).to_vec() } else { vec![] };
        let row = Row { subtitle: result.expression, section, symbol: "chart".into(), badges, ..Row::default() };
        match result.answer {
            Answer::Value { display, copy_text } => {
                Row { id: format!("calc:{copy_text}"), title: display, actions: vec![act("answer")], ..row }
            }
            Answer::Error { message } => {
                Row { id: "calc-error:".into(), title: waiting.map_or(message, String::from), ..row }
            }
        }
    }

    /// Downloads rates in the background when the engine wants newer ones, then redraws the answer.
    fn refresh_rates(&self, feeds: &[Feed]) {
        let wanted = lock(&self.0.engine).rate_downloads(feeds, now(), false);
        if wanted.is_empty() {
            return;
        }
        let shared = self.0.clone();
        std::thread::spawn(move || {
            let log = &shared.app.state::<App>().log;
            for item in wanted {
                let answer = download(&item.url);
                let mut engine = lock(&shared.engine);
                match answer {
                    Ok(body) => {
                        let read = engine.rates_received(item.feed, &body, now());
                        log.write(format!("rates feed={:?} bytes={} read={read}", item.feed, body.len()));
                    }
                    Err((offline, e)) => {
                        engine.rates_failed(item.feed, offline, now());
                        log.write(format!("rates feed={:?} offline={offline} failed: {e}", item.feed));
                    }
                }
            }
            shared.save_memory();
            let _ = shared.app.emit("results-changed", "root");
        });
    }

    fn clipboard_rows(&self, query: &str, filter: &str) -> Vec<Row> {
        let Some(history) = self.0.history() else { return vec![] };
        let filter = serde_json::from_value(filter.into()).unwrap_or(ClipFilter::All);
        let today = Local::now().date_naive();
        let action = self.0.app.state::<App>().settings().clip_action;
        history.search(query, filter).into_iter().take(CLIPS).map(|item| clips::row(item, today, &action)).collect()
    }

    fn clip(&self, id: &str) -> Option<ClipItem> {
        let history = self.0.history()?;
        history.search("", ClipFilter::All).into_iter().find(|c| c.id == id)
    }

    pub fn clip_detail(&self, id: &str) -> Option<serde_json::Value> {
        let id = id.strip_prefix("clip:")?;
        let item = self.clip(id)?;
        let png = self.0.history()?.image_png(id);
        let source = item.source_app.as_deref().map(|exe| {
            let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
            let known = apps.iter().find(|(_, app)| {
                app.path.as_deref().and_then(|p| p.rsplit(['\\', '/']).next()).is_some_and(|n| n.eq_ignore_ascii_case(exe))
            });
            match known {
                Some((id, app)) => (app.name.clone(), Some(id.clone())),
                None => (exe.strip_suffix(".exe").unwrap_or(exe).to_string(), None),
            }
        });
        Some(clips::detail(&item, png, source))
    }

    /// A data URL for the row's picture. Slow, so the panel asks for each visible row on its own.
    pub fn icon(&self, features: &Features, id: &str) -> Option<String> {
        let png = if let Some(rest) = id.strip_prefix("f:") {
            features.icon(rest)?
        } else if let Some(clip) = id.strip_prefix("clip:") {
            let item = self.clip(clip)?;
            return clips::picture(&item, self.0.history()?.image_png(clip));
        } else {
            let app = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id)?.clone();
            windows::icon_png(&app, ICON_SIZE)?
        };
        Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }

    pub fn run(&self, app: &AppHandle, id: &str, action: &str, query: &str) -> Result<Outcome, String> {
        let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
        if let ("favorite", Some(key)) = (action, favorite_key(id)) {
            lock(&self.0.engine).favorites.toggle(key);
            self.0.save_memory();
            return Ok(Outcome::Refresh);
        }
        match (kind, action) {
            ("cmd", _) => {
                let done = self.command(app, rest)?;
                self.used(query, id);
                Ok(done)
            }
            ("f", _) => {
                let done = app.state::<App>().features.run(rest, action, query)?;
                if action == "open" {
                    self.used(query, id);
                }
                Ok(done)
            }
            ("app", _) => {
                let gone = "That app is no longer installed.";
                let found = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or(gone)?;
                match action {
                    "folder" => show_in_folder(found.path.as_deref().ok_or("This app has no folder.")?)?,
                    "copy-path" => windows::set_clipboard_text(found.path.as_deref().ok_or("This app has no path.")?)?,
                    "admin" => windows::launch_as_admin(&found)?,
                    _ => windows::launch(&found)?,
                }
                if matches!(action, "open" | "admin") {
                    self.used(query, id);
                }
                Ok(Outcome::Close)
            }
            ("win", _) => {
                windows::open_settings_page(rest)?;
                self.used(query, id);
                Ok(Outcome::Close)
            }
            ("link", _) => self.open_quicklink(rest, query),
            ("fallback", _) => self.open_link(rest, query, query),
            ("web", _) => windows::open_url(rest).map(|_| Outcome::Close),
            ("color", _) => {
                let formats = Color::parse(rest).ok_or("That colour is no longer available.")?.formats();
                let wanted = formats.iter().find(|f| f.title == action).or(formats.first()).ok_or("No colour.")?;
                windows::set_clipboard_text(&wanted.text).map(|_| Outcome::Close)
            }
            ("calc", _) => {
                windows::set_clipboard_text(rest)?;
                let mut engine = lock(&self.0.engine);
                if let Some(result) = calculate(query.trim(), &engine.settings, now()) {
                    engine.calculations.record(&result, now());
                }
                drop(engine);
                self.0.save_memory();
                Ok(Outcome::Close)
            }
            ("emoji", "pin") => {
                lock(&self.0.engine).emoji_pins.toggle(rest);
                self.0.save_memory();
                Ok(Outcome::Refresh)
            }
            ("emoji", _) => {
                let text = {
                    let engine = lock(&self.0.engine);
                    engine.emoji().get(rest).map(|e| e.with_tone(engine.skin_tone)).ok_or("That emoji is not known.")?
                };
                windows::set_clipboard_text(&text)?;
                self.used("", rest);
                if action == "copy" {
                    Ok(Outcome::Close)
                } else {
                    self.paste(app)
                }
            }
            ("clip", _) => {
                let history = self.0.history().ok_or("Clipboard history is off.")?;
                match action {
                    "pin" => history.toggle_pin(rest).map(|_| Outcome::Refresh),
                    "delete" => history.remove(rest).map(|_| Outcome::Refresh),
                    "copy" => history.copy(rest).map(|_| Outcome::Close),
                    "open-file" => {
                        windows::open_target(&self.clip(rest).ok_or("That entry is gone.")?.text)?;
                        Ok(Outcome::Close)
                    }
                    "copy-path" => history.copy_plain(rest).map(|_| Outcome::Close),
                    "folder" => {
                        show_in_folder(&self.clip(rest).ok_or("That entry is gone.")?.text)?;
                        Ok(Outcome::Close)
                    }
                    "copy-text" => match history.text_inside(rest)? {
                        text if text.trim().is_empty() => Ok(Outcome::Status("No text found".into())),
                        text => windows::set_clipboard_text(&text).map(|_| Outcome::Close),
                    },
                    "plain" => {
                        history.copy_plain(rest)?;
                        self.paste(app)
                    }
                    _ => {
                        history.copy(rest)?;
                        self.paste(app)
                    }
                }
            }
            _ => Err("That result is no longer available.".into()),
        }
    }

    fn open_quicklink(&self, id: &str, query: &str) -> Result<Outcome, String> {
        let text = {
            let engine = lock(&self.0.engine);
            let link = engine.quicklinks.get(id).ok_or("That quicklink is no longer available.")?;
            let text = engine
                .query(query, now(), RESULTS)
                .into_iter()
                .find_map(|h| match h {
                    Hit::Quicklink { id: found, text, .. } if found == id => Some(text),
                    _ => None,
                })
                .unwrap_or_default();
            if text.is_empty() && link.arguments().iter().any(|a| !a.is_optional) {
                return Ok(match &link.alias {
                    Some(alias) => Outcome::Fill(format!("{alias} ")),
                    None => Outcome::Status(format!("Add an alias to {} to type text after it.", link.name)),
                });
            }
            text
        };
        self.open_link(id, &text, query)
    }

    fn open_link(&self, id: &str, text: &str, query: &str) -> Result<Outcome, String> {
        let destination = {
            let engine = lock(&self.0.engine);
            let context = Context { clipboard: self.recent_text(), now: local_time(), ..Context::default() };
            let home = std::env::var("USERPROFILE").unwrap_or_default();
            engine.open_quicklink(id, text, &context, &home).map_err(|e| e.to_string())?
        };
        match destination {
            Destination::Web(url) => windows::open_url(&url)?,
            Destination::Network(t) | Destination::Deeplink(t) | Destination::Path(t) => windows::open_target(&t)?,
        }
        self.used(query, id);
        Ok(Outcome::Close)
    }

    /// Snippets borrow the clipboard to paste, and what they put there is kept out of the history.
    pub fn lend_clipboard(&self, app: &AppHandle) {
        let (pausing, reading) = (app.clone(), app.clone());
        connect_clipboard(ClipboardLink {
            borrowing: Box::new(move |on| {
                if let Some(history) = &pausing.state::<App>().results.0.history() {
                    history.set_paused(on);
                }
            }),
            recent: Box::new(move |count| {
                let mut texts = reading.state::<App>().results.recent_text();
                texts.truncate(count);
                texts
            }),
        });
    }

    /// For `{clipboard}` in a quicklink or a snippet, newest first.
    fn recent_text(&self) -> Vec<String> {
        let Some(history) = self.0.history() else { return vec![] };
        let mut items = history.search("", ClipFilter::All);
        items.retain(|i| i.kind == ClipKind::Text);
        items.sort_by_key(|i| std::cmp::Reverse(i.created_at));
        items.into_iter().take(10).map(|i| i.text).collect()
    }

    /// `filter` is `all` or the title of a section, such as `Pinned` or `Food & Drink`.
    fn emoji_rows(&self, query: &str, filter: &str) -> Vec<Row> {
        let columns = self.0.app.state::<App>().settings().emoji_columns;
        let engine = lock(&self.0.engine);
        let row = |hit: Hit, section: &str| {
            let pinned = matches!(&hit, Hit::Emoji { glyph, .. } if engine.emoji_pins.contains(glyph));
            emoji_row(hit, section, pinned)
        };
        let blank = query.trim().is_empty();
        if !blank && filter == "all" {
            return engine.search_emoji(query, 200).into_iter().filter_map(|h| row(h, "Results")).collect();
        }
        let sections = engine.emoji_sections(columns).into_iter().filter(|s| filter == "all" || s.title == filter);
        let listed = sections.flat_map(|s| s.emoji.into_iter().filter_map(move |h| row(h, s.title)));
        if blank {
            return listed.collect();
        }
        let wanted: HashSet<String> = listed.map(|r| r.id).collect();
        let found = engine.search_emoji(query, usize::MAX).into_iter().filter_map(|h| row(h, "Results"));
        found.filter(|r| wanted.contains(&r.id)).collect()
    }

    /// Hides the panel first, so the paste reaches the window that was used before it.
    fn paste(&self, app: &AppHandle) -> Result<Outcome, String> {
        panel::hide(app, "paste");
        if let Err(e) = windows::paste_into(self.0.before.load(Ordering::SeqCst)) {
            // The text is on the clipboard, so Ctrl+V still works.
            app.state::<App>().log.write(format!("paste failed: {e}"));
        }
        Ok(Outcome::Close)
    }

    fn used(&self, query: &str, id: &str) {
        lock(&self.0.engine).record_use(query, id, now());
        self.0.save_memory();
    }

    fn command(&self, app: &AppHandle, name: &str) -> Result<Outcome, String> {
        let state = app.state::<App>();
        match name {
            "clipboard" | "emoji" => Ok(Outcome::View(name.into())),
            "paste-next" => {
                let history = self.0.history().ok_or("Clipboard history is off.")?;
                let open = state.visible.load(Ordering::SeqCst);
                let target = if open { self.before() } else { windows::focused_window() };
                panel::hide(app, "paste");
                let pasted = history.paste_next(target)?;
                Ok(if pasted { Outcome::Close } else { Outcome::Status("Nothing left to paste".into()) })
            }
            "quicklinks" => open_file(&self.0.quicklinks_path),
            "log" => open_file(state.log.path()),
            "quit" => {
                app.exit(0);
                Ok(Outcome::Close)
            }
            _ => Err("Unknown command.".into()),
        }
    }
}

fn available(settings: &Settings) -> impl Iterator<Item = &'static Command> {
    let (clips, emoji) = (settings.clipboard_history, settings.emoji_search);
    COMMANDS.iter().filter(move |c| match c.id {
        "cmd:clipboard" | "cmd:paste-next" => clips,
        "cmd:emoji" => emoji,
        _ => true,
    })
}

fn command_items(settings: &Settings, features: &[(String, niwcast_feature::Command)]) -> Vec<Item> {
    let item = |id: &str, title: &str, keywords: Vec<String>| Item {
        id: id.into(),
        title: title.into(),
        keywords,
        priority: 3,
        ..Item::default()
    };
    let own = available(settings).map(|c| item(c.id, c.title, c.keywords.iter().map(|k| k.to_string()).collect()));
    let added = features.iter().map(|(id, c)| item(id, &c.title, c.keywords.clone()));
    own.chain(added).collect()
}

/// The settings window's name for a row: `f:notes/search` is `notes:search` there.
pub fn command_key(row: &str) -> String {
    match row.split_once(':') {
        Some(("cmd", id)) => format!("niwcast:{id}"),
        Some(("win", id)) => format!("windows-settings:{id}"),
        Some(("f", path)) => path.replacen('/', ":", 1),
        _ => row.into(),
    }
}

/// `command_key` the other way round.
pub fn row_of(key: &str) -> String {
    match key.split_once(':') {
        Some(("app", _)) | None => key.into(),
        Some(("niwcast", id)) => format!("cmd:{id}"),
        Some(("windows-settings", id)) => format!("win:{id}"),
        Some((area, id)) => format!("f:{area}/{id}"),
    }
}

fn feature_row(id: &str, c: &niwcast_feature::Command, section: &str) -> Row {
    let mut row = Row { subtitle: c.subtitle.clone(), symbol: c.symbol.clone(), ..command_row(id, &c.title, section) };
    if !c.kind.is_empty() {
        row.accessory = c.kind.clone();
    }
    if !c.actions.is_empty() {
        row.actions = c.actions.clone();
    }
    row
}

fn command_row(id: &str, title: &str, section: &str) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        accessory: "Command".into(),
        section: section.into(),
        symbol: symbol(id).into(),
        actions: vec![act("command")],
        ..Row::default()
    }
}

fn emoji_row(hit: Hit, section: &str, pinned: bool) -> Option<Row> {
    let Hit::Emoji { glyph, text, name } = hit else { return None };
    Some(Row {
        id: format!("emoji:{glyph}"),
        title: name,
        section: section.into(),
        symbol: text,
        actions: vec![act("paste"), act("copy"), act(if pinned { "unpin-emoji" } else { "pin-emoji" })],
        ..Row::default()
    })
}

/// What a row goes by among the favorites. None for rows that can't be one.
fn favorite_key(row: &str) -> Option<&str> {
    match row.split_once(':')? {
        ("app" | "cmd" | "win", _) => Some(row),
        // Only commands. A feature's other rows, such as files, come from the feature, which keeps its own favorites.
        ("f", id) if !id.contains(':') => Some(row),
        ("link", id) => Some(id),
        _ => None,
    }
}

/// The error comes with whether the PC seems to be offline, which is tried again sooner.
fn download(url: &str) -> Result<String, (bool, String)> {
    let config = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(10))).build();
    let failed = |e: ureq::Error| {
        let offline = matches!(e, ureq::Error::Io(_) | ureq::Error::HostNotFound | ureq::Error::ConnectionFailed);
        (offline, e.to_string())
    };
    let mut answer = ureq::Agent::from(config).get(url).call().map_err(failed)?;
    answer.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(failed)
}

fn local_time() -> LocalTime {
    let t = Local::now();
    LocalTime {
        year: t.year(),
        month: t.month(),
        day: t.day(),
        hour: t.hour(),
        minute: t.minute(),
        second: t.second(),
    }
}

fn load_quicklinks(engine: &mut Engine, path: &Path) -> Result<(), String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            engine.quicklinks =
                QuicklinkLibrary::from_json(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let json = serde_json::to_vec_pretty(&engine.quicklinks).map_err(|e| e.to_string())?;
            save(path, &json)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn show_in_folder(path: &str) -> Result<(), String> {
    let mut explorer = std::process::Command::new("explorer.exe");
    // Explorer reads this its own way, so the usual quoting of arguments would break it.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut explorer, format!("/select,\"{path}\""));
    #[cfg(not(windows))]
    explorer.arg(path);
    explorer.spawn().map(drop).map_err(|e| format!("Couldn't open the folder: {e}"))
}

/// Opens one of Niwcast's own text files in Notepad.
fn open_file(path: &Path) -> Result<Outcome, String> {
    std::process::Command::new("notepad.exe")
        .arg(path)
        .spawn()
        .map(|_| Outcome::Close)
        .map_err(|e| format!("Couldn't open the file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{command_key, row_of};

    #[test]
    fn command_names_go_both_ways() {
        for (row, key) in [
            ("cmd:clipboard", "niwcast:clipboard"),
            ("win:ms-settings:display", "windows-settings:ms-settings:display"),
            ("f:files-system/cmd.a/b", "files-system:cmd.a/b"),
            ("app:Notepad.lnk", "app:Notepad.lnk"),
        ] {
            assert_eq!((command_key(row).as_str(), row_of(key).as_str()), (key, row));
        }
    }
}
