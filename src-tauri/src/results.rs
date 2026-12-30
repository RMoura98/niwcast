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
use chrono::Local;
use niwcast_core::{
    calc::{calculate, Answer, CalcResult, Feed, NumberFormat, RateStatus},
    color::Color,
    quicklinks::QuicklinkLibrary,
    Engine, Hit, Item,
};
use niwcast_feature::{Action, Outcome, Row, Value};
use niwcast_settings::shell::InstalledApp;
use niwcast_notes_snippets::text::{connect_clipboard, ClipboardLink};
use niwcast_windows::{self as windows, AppKind, ClipFilter, ClipItem, ClipKind, ClipboardHistory, ClipboardWatcher};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicIsize, AtomicUsize, Ordering},
        Arc, Mutex, MutexGuard, RwLock,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};

const RESULTS: usize = 30;
const RESCAN_AFTER: Duration = Duration::from_secs(300);
/// Programs without an icon this large give a smaller one, which the panel centres.
const ICON_SIZE: u32 = 64;
/// Clipboard entries listed at once. Searching reaches the older ones.
const CLIPS: usize = 300;
/// Commands for one quicklink each, there for their hotkeys. Search finds the quicklinks themselves.
const SINGLE_LINK: &str = "f:quicklinks/link.";

pub fn act(id: &str) -> Action {
    let (label, keys) = match id {
        "launch" => return Action::new("open", "Open Application", "Enter"),
        "setting" => return Action::new("open", "Open Windows Setting", "Enter"),
        "web" => return Action::new("open", "Open in Browser", "Enter"),
        "command" => return Action::new("open", "Run Command", "Enter"),
        "link" => return Action::new("open", "Open Quicklink", "Enter"),
        "edit-link" => return Action::new("edit", "Edit Quicklink", "Ctrl+E"),
        "copy-link" => return Action::new("copy", "Copy Link", "Ctrl+Shift+C"),
        "answer" => return Action::new("copy", "Copy Answer", "Enter"),
        "unpin" => return Action::new("pin", "Unpin Entry", "Ctrl+."),
        "favorite" => ("Add to Favorites", "Ctrl+."),
        "unfavorite" => return Action::new("favorite", "Remove from Favorites", "Ctrl+."),
        "pin-emoji" => return Action::new("pin", "Pin Emoji", "Ctrl+."),
        "unpin-emoji" => return Action::new("pin", "Unpin Emoji", "Ctrl+."),
        "admin" => ("Run as Administrator", "Ctrl+Shift+Enter"),
        "copy-path" => ("Copy Path", "Ctrl+Shift+C"),
        // No keys, as in Tinycast, so nobody starts it by accident.
        "uninstall" => ("Uninstall Application", ""),
        "folder" => ("Show in File Explorer", "Ctrl+Enter"),
        "plain" => ("Paste as Plain Text", "Ctrl+Shift+V"),
        "reveal" => return Action::new("folder", "Show in File Explorer", "Ctrl+F"),
        "open-file" => ("Open", ""),
        "copy-text" => ("Copy Text", "Ctrl+Shift+T"),
        "paste" => ("Paste to Active App", "Enter"),
        "copy" => ("Copy to Clipboard", "Ctrl+Enter"),
        "pin" => ("Pin Entry", "Ctrl+."),
        "delete" => ("Delete Entry", "Ctrl+X"),
        "delete-all" => ("Delete All Entries", "Ctrl+Shift+X"),
        "paste-keep" => ("Paste and Keep Window Open", "Alt+Enter"),
        "edit-clip" => return Action::new("edit", "Edit Entry", "Ctrl+E"),
        "quick-look" => ("Quick Look", "Ctrl+Y"),
        "move-up" => ("Move Up in Pinned", "Ctrl+Alt+ArrowUp"),
        "move-down" => ("Move Down in Pinned", "Ctrl+Alt+ArrowDown"),
        "copy-deeplink" => ("Copy Deeplink", "Ctrl+Shift+C"),
        "reset-ranking" => ("Reset Ranking", ""),
        "hide" => ("Hide from Search", "Ctrl+Shift+H"),
        "restart-app" => ("Restart Application", "Ctrl+R"),
        "quit-app" => ("Quit Application", "Ctrl+Shift+Q"),
        "force-quit-app" => ("Force Quit Application", "Ctrl+Alt+Shift+Q"),
        "uninstall" => ("Uninstall Application", ""),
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
    Command { id: "cmd:log", title: "Show Log", keywords: &["debug"] },
    Command { id: "cmd:quit", title: "Quit Niwcast", keywords: &["exit"] },
];

fn symbol(command: &str) -> &'static str {
    match command {
        "cmd:clipboard" | "cmd:paste-next" => "clipboard",
        "cmd:emoji" => "emoji",
        "cmd:log" => "log",
        _ => "quit",
    }
}

pub struct Results(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub app: AppHandle,
    pub engine: Mutex<Engine>,
    pub apps: RwLock<HashMap<String, windows::App>>,
    scanned: Mutex<Option<Instant>>,
    app_items: Mutex<Vec<Item>>,
    /// Pages of the Windows Settings app.
    pages: Vec<windows::SettingsPage>,
    /// None while the history is off. Recording stops when the watcher is dropped.
    clipboard: Mutex<Option<(ClipboardHistory, ClipboardWatcher)>>,
    /// The window to paste into.
    before: AtomicIsize,
    /// The name of the app behind it.
    pub target: Mutex<Option<String>>,
    /// The emoji grid's columns after zooming. 0 follows the setting.
    pub zoom: AtomicUsize,
    /// Open windows, and when that was read.
    pub open: Mutex<Option<(Instant, Vec<windows::OpenWindow>)>>,
    memory_path: PathBuf,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Unix seconds.
pub(crate) fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

impl Shared {
    pub fn save_memory(&self) {
        let memory = lock(&self.engine).memory();
        if let Err(e) = save(&self.memory_path, memory.as_bytes()) {
            self.app.state::<App>().log.write(format!("memory not saved: {e}"));
        }
    }

    pub fn history(&self) -> Option<ClipboardHistory> {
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
            items.retain(|item| !item.id.starts_with(SINGLE_LINK) && !window.is_hidden(&command_key(&item.id)));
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
    pub fn start(app: &AppHandle, log: &Log) -> Self {
        let dir = paths::data(app);
        let memory_path = dir.join("memory.json");

        let language = sys_locale::get_locale().unwrap_or_default();
        let mut engine = Engine::new(&[language.as_str()]);
        if let Ok(saved) = fs::read_to_string(&memory_path) {
            if let Err(e) = engine.restore(&saved, now()) {
                log.write(format!("memory.json is damaged, starting fresh: {e}"));
                let _ = fs::rename(&memory_path, memory_path.with_extension("damaged.json"));
            }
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
            target: Mutex::default(),
            zoom: AtomicUsize::new(0),
            open: Mutex::default(),
            memory_path,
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
        let excluded = settings.clip_excluded.split(';').map(str::trim).filter(|a| !a.is_empty());
        history.set_ignored_apps(&excluded.map(String::from).collect::<Vec<_>>());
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

    /// Call just before the panel takes focus.
    pub fn opening(&self, app: &AppHandle) {
        let before = windows::focused_window();
        self.0.before.store(before, Ordering::SeqCst);
        self.opened_from(before);
        let region = region::read();
        {
            let settings = &mut lock(&self.0.engine).settings;
            let english = app.state::<App>().settings().number_format == "english";
            let format = if english { NumberFormat::ENGLISH } else { region.format };
            (settings.clock, settings.format, settings.region) = (region.clock, format, region.currency);
        }
        self.scan(app);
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
        let mut rows = match view {
            "clipboard" => self.clipboard_rows(query, filter),
            "emoji" => self.emoji_rows(query, filter),
            "root" => self.root_rows(features, query),
            _ => return features.rows(view, query),
        };
        self.complete(features, view, &mut rows);
        Ok(rows)
    }

    fn root_rows(&self, features: &Features, query: &str) -> Vec<Row> {
        let settings = self.0.app.state::<App>().settings();
        let commands = features.commands();
        let blank = query.trim().is_empty();
        let (mut rows, fallbacks): (Vec<Row>, _) = if blank {
            (self.everything(features, &commands, settings.show_suggestions), None)
        } else {
            let (hits, fallbacks) = {
                let engine = lock(&self.0.engine);
                (engine.query(query, now(), RESULTS), engine.fallbacks(query))
            };
            let mut rows: Vec<Row> = hits.into_iter().filter_map(|h| self.row(h, &commands)).collect();
            rows.retain(|r| settings.emoji_search || !r.id.starts_with("emoji:"));
            rows.extend(features.search(query));
            (rows, fallbacks)
        };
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

    /// With nothing typed: favorites, suggestions, then all there is by kind, the most used first.
    /// Order ported from Tinycast (AGPL-3.0): Tinycast/Features/Launcher/Service/AppIndex.swift
    fn everything(&self, features: &Features, commands: &[(String, niwcast_feature::Command)], suggest: bool) -> Vec<Row> {
        let (favorites, mut suggested, hits, links) = {
            let engine = lock(&self.0.engine);
            let suggested = if suggest { engine.suggestions(now()) } else { vec![] };
            (engine.favorite_rows(), suggested, engine.query("", now(), usize::MAX), engine.quicklink_rows(now()))
        };
        // AI is never pushed.
        suggested.retain(|h| !matches!(h, Hit::Item { id, .. } if id.starts_with("f:ai/")));
        let named = |hits: Vec<Hit>, section: &str| -> Vec<Row> {
            let rows = hits.into_iter().filter_map(|h| self.row(h, commands));
            rows.map(|r| Row { section: section.into(), ..r }).collect()
        };
        let mut rows = named(favorites.into_iter().map(|f| f.hit).collect(), "Favorites");
        rows.extend(features.home_rows());
        rows.extend(named(suggested, "Suggestions"));
        let shown: HashSet<String> = rows.iter().map(|r| r.id.clone()).collect();
        let mut rest = named([hits, links].concat(), "");
        rest.retain(|r| !shown.contains(&r.id));
        for row in &mut rest {
            row.section = kind_section(row).into();
        }
        // Stable, so each section keeps its order.
        rest.sort_by_key(|r| SECTIONS.iter().position(|s| *s == r.section));
        rows.extend(rest);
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
                    actions: vec![act("setting")],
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
                actions.push(act("uninstall"));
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
            Hit::Quicklink { id, name, icon, text, .. } => Row {
                id: format!("link:{id}"),
                title: name,
                subtitle: text,
                accessory: "Quicklink".into(),
                section: "Results".into(),
                symbol: icon.unwrap_or("link".into()),
                actions: vec![act("link"), act("edit-link"), act("copy-link")],
                ..Row::default()
            },
            hit @ Hit::Emoji { .. } => emoji_row(hit, "Emoji", false)?,
            Hit::OpenInBrowser { url } => Row {
                id: format!("web:{url}"),
                title: url,
                accessory: "Open in Browser".into(),
                section: "Results".into(),
                symbol: "globe".into(),
                actions: vec![act("web")],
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

    pub(crate) fn clip(&self, id: &str) -> Option<ClipItem> {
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
        if let Some(done) = self.run_row_action(app, id, action) {
            return done;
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
                    // It opens a question, and only a yes there starts anything.
                    "uninstall" => {
                        let wanted = serde_json::json!({ "target": found.shell_target, "path": found.path, "name": found.name });
                        app.state::<App>().features.call("files-system", "uninstallApp", wanted)?;
                        return Ok(Outcome::View("files-system/confirm".into()));
                    }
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
            ("link", _) => self.open_quicklink(rest, action, query),
            ("fallback", _) => self.open_link(rest, "open", query, query),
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
                match action {
                    "copy" => Ok(Outcome::Close),
                    "paste-keep" => self.paste_keeping_open(app),
                    _ => self.paste(app),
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
                    "folder" => self.show_clip(rest),
                    "paste-keep" => {
                        history.copy_in_place(rest)?;
                        self.paste_keeping_open(app)
                    }
                    // Its page asks first, or has a window of its own. None of these may end in a paste.
                    "delete-all" | "edit" | "quick-look" => Err("Open Clipboard History for that.".into()),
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

    fn open_quicklink(&self, id: &str, action: &str, query: &str) -> Result<Outcome, String> {
        let text = {
            let engine = lock(&self.0.engine);
            let text = engine
                .query(query, now(), RESULTS)
                .into_iter()
                .find_map(|h| match h {
                    Hit::Quicklink { id: found, text, .. } if found == id => Some(text),
                    _ => None,
                })
                .unwrap_or_default();
            text
        };
        self.open_link(id, action, &text, query)
    }

    /// The quicklinks feature knows how: which values are missing, which program, and the selected text.
    fn open_link(&self, id: &str, action: &str, text: &str, query: &str) -> Result<Outcome, String> {
        let done = self.0.app.state::<App>().features.run(&format!("quicklinks/{id}"), action, text)?;
        if action == "open" && done == Outcome::Close {
            self.used(query, id);
        }
        Ok(done)
    }

    /// The quicklinks feature owns the list. Without it the four starter searches stay.
    pub fn take_quicklinks(&self, features: &Features) {
        let read = features.call("quicklinks", "library", Value::Null);
        let read = read.and_then(|list| QuicklinkLibrary::from_json(&list.to_string()).map_err(|e| e.to_string()));
        let library = match read {
            Ok(library) => library,
            Err(e) => return self.0.app.state::<App>().log.write(format!("quicklinks not read: {e}")),
        };
        let gone: Vec<String> = {
            let mut engine = lock(&self.0.engine);
            let gone = engine.quicklinks.links().iter().filter(|l| library.get(&l.id).is_none()).map(|l| l.id.clone());
            let gone = gone.collect();
            engine.set_quicklinks(library);
            gone
        };
        if let Some(window) = features.settings_window() {
            for id in gone {
                window.forget(&format!("quicklinks:{}", niwcast_quicklinks::command_id(&id)));
            }
        }
    }

    /// Snippets borrow the clipboard to paste, and what they put there is kept out of the history.
    pub fn lend_clipboard(&self, app: &AppHandle) {
        let (pausing, reading) = (app.clone(), app.clone());
        let copied = app.clone();
        niwcast_quicklinks::connect_clipboard(move |count| {
            let mut texts = copied.state::<App>().results.recent_text();
            texts.truncate(count);
            texts
        });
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
        let columns = self.columns();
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
        // Shown until the person's own habits fill the suggestions. Tinycast/Features/Launcher/Model/CommandID.swift
        suggestion_priority: match id {
            "cmd:clipboard" => Some(80),
            "f:files-system/search-files" => Some(70),
            "f:calendar-widgets/my-schedule" => Some(60),
            "cmd:emoji" => Some(50),
            "f:quicklinks/create" | "f:notes-snippets/snippets.create" => Some(30),
            _ => None,
        },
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

const SECTIONS: &[&str] = &[
    "Applications", "Windows Settings", "Extensions", "Quicklinks", "Snippets", "System Actions", "Custom Commands", "Commands",
];
fn kind_section(row: &Row) -> &'static str {
    if row.id.starts_with("f:extensions/cmd.") {
        return "Extensions";
    }
    match (row.id.split(['/', ':']).next(), row.accessory.as_str()) {
        (Some("app"), _) => "Applications",
        (Some("win"), _) => "Windows Settings",
        (Some("link"), _) => "Quicklinks",
        (_, "Snippet") => "Snippets",
        (_, "System Action") => "System Actions",
        (_, "Custom Command") => "Custom Commands",
        _ => "Commands",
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
pub(crate) fn favorite_key(row: &str) -> Option<&str> {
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

pub(crate) fn show_in_folder(path: &str) -> Result<(), String> {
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
