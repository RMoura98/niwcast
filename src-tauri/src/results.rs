//! Turns what was typed into rows, and runs the row that was picked.
use crate::{
    features::{toast, Features},
    log::Log,
    calculations, clips, panel, paths,
    region,
    settings::{save, Settings},
    App,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::Local;
use niwcast_core::{
    calc::{calculate, CalcResult, Feed, NumberFormat},
    color::Color,
    lists::{Builtin, FallbackSettings},
    order::{match_kind, KindMatch},
    text::fold,
    quicklinks::QuicklinkLibrary,
    Engine, Fallback, Hit, Item,
};
use niwcast_feature::{json, lang, Action, Input, Outcome, Row, Value, Values};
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
/// Apps are read each time the panel opens, but not twice in a row.
const RESCAN_AFTER: Duration = Duration::from_secs(3);
/// Some uninstallers remove their shortcuts a little after they say they are done.
const RESCAN_LATE: Duration = Duration::from_secs(15);
/// An app that went longer ago than this didn't go because of the uninstaller that just ended.
const GONE_FOR: Duration = Duration::from_secs(1800);
/// Programs without an icon this large give a smaller one, which the panel centres.
const ICON_SIZE: u32 = 64;
/// Also the preview of a picture the panel can't draw itself, such as a photo from an iPhone.
const CLIP_ICON_SIZE: u32 = 256;
/// Clipboard entries listed at once. Searching reaches the older ones.
const CLIPS: usize = 1000;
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
        "shell" => return Action::new("open", "Run Shell Command", "Enter"),
        "ask-ai" => return Action::new("open", "Ask Quick AI", "Enter"),
        "find-files" => return Action::new("open", "Search Files", "Enter"),
        "define" => return Action::new("open", "Define Word", "Enter"),
        "configure" => ("Configure Fallbacks…", ""),
        "pin-up" => return Action::new("move-up", "Move Up in Pinned", "Ctrl+Alt+ArrowUp"),
        "pin-down" => return Action::new("move-down", "Move Down in Pinned", "Ctrl+Alt+ArrowDown"),
        "move-up" => ("Move Favorite Up", "Alt+ArrowUp"),
        "move-down" => ("Move Favorite Down", "Alt+ArrowDown"),
        "unpin" => return Action::new("pin", "Unpin Entry", "Ctrl+."),
        "favorite" => ("Add to Favorites", "Ctrl+Shift+F"),
        "unfavorite" => return Action::new("favorite", "Remove from Favorites", "Ctrl+Shift+F"),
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
        "copy-deeplink" => ("Copy Deeplink", "Ctrl+Shift+C"),
        "reset-ranking" => ("Reset Ranking", ""),
        "hide" => ("Hide from Search", "Ctrl+Shift+H"),
        "new-window" => ("Open New Window", "Ctrl+N"),
        "restart-app" => ("Restart Application", "Ctrl+R"),
        "quit-app" => ("Quit Application", "Ctrl+Shift+Q"),
        "force-quit-app" => ("Force Quit Application", "Ctrl+Alt+Shift+Q"),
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
    Command { id: "cmd:calculator", title: "Calculator History", keywords: &["calculations", "math"] },
    Command { id: "cmd:fallbacks", title: "Configure Fallbacks", keywords: &["use with", "search order"] },
    Command { id: "cmd:log", title: "Show Log", keywords: &["debug"] },
    Command { id: "cmd:quit", title: "Quit Niwcast", keywords: &["exit"] },
];

fn symbol(command: &str) -> &'static str {
    match command {
        "cmd:clipboard" | "cmd:paste-next" => "clipboard",
        "cmd:emoji" => "emoji",
        "cmd:calculator" => "calculator",
        "cmd:fallbacks" => "settings",
        "cmd:log" => "log",
        _ => "quit",
    }
}

pub struct Results(pub(crate) Arc<Shared>);

pub(crate) struct Shared {
    pub app: AppHandle,
    pub engine: Mutex<Engine>,
    pub apps: RwLock<HashMap<String, windows::App>>,
    /// When the last scan ended. The lock is held during one, so there is one at a time.
    scanned: Mutex<Option<Instant>>,
    /// Apps that a scan no longer found, since when, and their program.
    gone: Mutex<HashMap<String, (Instant, Option<String>)>>,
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
    /// When "Delete All Entries" was pressed. It deletes only when pressed again.
    clearing: Mutex<Option<Instant>>,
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

    /// However short ago the last time was, and after one that is still going.
    fn read_apps_now(&self, app: &AppHandle) {
        let mut scanned = lock(&self.scanned);
        self.read_apps(app, scanned.is_none());
        *scanned = Some(Instant::now());
    }

    /// Call with `scanned` locked.
    fn read_apps(&self, app: &AppHandle, first: bool) {
        let start = Instant::now();
        let folders = app.state::<App>().settings().app_folders;
        let folders: Vec<String> = folders.split(';').map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
        let mut found = windows::installed_apps_and(&folders);
        if let Some(names) = paths::sample_apps() {
            found.retain(|a| names.contains(&a.name.to_lowercase()));
        }
        let before = self.apps.read().unwrap_or_else(|e| e.into_inner()).clone();
        // Windows didn't answer. The apps can't all have gone.
        let none = |kind: AppKind| before.values().any(|a| a.kind == kind) && !found.iter().any(|a| a.kind == kind);
        if none(AppKind::Store) || none(AppKind::Desktop) {
            return;
        }
        date_new_apps(&mut found, (!first).then_some(&before), now() as u64);
        let store = found.iter().filter(|a| a.kind == AppKind::Store).count();
        let items: Vec<Item> = found
            .iter()
            .map(|a| Item {
                id: format!("app:{}", a.id),
                title: a.name.clone(),
                subtitle: a.subtitle.clone(),
                alternate_titles: a.other_names.clone(),
                keywords: a.keywords.clone(),
                installed_at: a.installed_at.map(|at| at as f64),
                priority: 4,
                ..Item::default()
            })
            .collect();
        let count = found.len();
        let found: HashMap<String, windows::App> = found.into_iter().map(|a| (format!("app:{}", a.id), a)).collect();
        if !first && found == before {
            return;
        }
        {
            let mut gone = lock(&self.gone);
            gone.retain(|id, _| !found.contains_key(id));
            gone.extend(before.into_iter().filter(|(id, _)| !found.contains_key(id)).map(|(id, a)| (id, (Instant::now(), a.path))));
        }
        *self.apps.write().unwrap_or_else(|e| e.into_inner()) = found;
        *lock(&self.app_items) = items;
        let state = app.state::<App>();
        state.features.refresh_settings_window(app);
        self.refresh_items(&state.features);
        state.log.write(format!("apps found={count} store={store} ms={}", start.elapsed().as_millis()));
        let _ = app.emit("results-changed", "root");
    }

    fn forget_gone(&self, features: &Features) {
        let mut gone = std::mem::take(&mut *lock(&self.gone));
        // One whose program is still there has only lost its shortcut.
        gone.retain(|_, (at, path)| at.elapsed() < GONE_FOR && !path.as_ref().is_some_and(|p| Path::new(p).exists()));
        if gone.is_empty() {
            return;
        }
        {
            let mut engine = lock(&self.engine);
            for id in gone.keys() {
                engine.usage.reset(id);
                if engine.favorites.contains(id) {
                    engine.favorites.toggle(id);
                }
            }
        }
        self.save_memory();
        if let Some(window) = features.settings_window() {
            gone.keys().for_each(|id| window.forget(&command_key(id)));
        }
        self.refresh_items(features);
        let _ = self.app.emit("results-changed", "root");
    }

    fn refresh_items(&self, features: &Features) {
        let mut items = command_items(&self.app.state::<App>().settings(), &features.commands());
        items.extend(lock(&self.app_items).iter().cloned());
        items.extend(self.pages.iter().map(|p| Item {
            id: format!("win:{}", p.id),
            title: page_name(p),
            // Also its English name, once that isn't the title.
            alternate_titles: p.other_names.iter().chain([&p.name]).cloned().collect(),
            keywords: p.keywords.clone(),
            priority: 2,
            ..Item::default()
        }));
        let settings = self.app.state::<App>().settings();
        items.retain(|item| !settings.is_off(&command_key(&item.id)));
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
        lang::set_system(&language);
        lang::set("system"); // Until the settings are read.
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
            scanned: Mutex::default(),
            gone: Mutex::default(),
            app_items: Mutex::default(),
            pages: windows::settings_pages(&language),
            clipboard: Mutex::default(),
            before: AtomicIsize::new(0),
            target: Mutex::default(),
            zoom: AtomicUsize::new(0),
            open: Mutex::default(),
            memory_path,
            clearing: Mutex::default(),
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

    /// Favorites and pinned emoji, each in the person's order.
    pub fn arranged(&self) -> [(&'static str, Vec<String>); 2] {
        let engine = lock(&self.0.engine);
        [("launcher", engine.favorites.ids().to_vec()), ("emoji", engine.emoji_pins.ids().to_vec())]
    }

    pub fn arrange(&self, which: &str, ids: Vec<String>) -> Result<(), String> {
        {
            let mut engine = lock(&self.0.engine);
            match which {
                "launcher" => engine.favorites = ids.into(),
                "emoji" => engine.emoji_pins = ids.into(),
                _ => return Err("That list isn't known.".into()),
            }
        }
        self.0.save_memory();
        Ok(())
    }

    /// What the launcher learned: which results, emoji and calculations were used.
    pub fn learned(&self) -> [(&'static str, Value); 3] {
        let engine = lock(&self.0.engine);
        [("ranking", json!(engine.usage)), ("emoji", json!(engine.emoji_history)), ("calculator", json!(engine.calculations))]
    }

    /// Replaces it, since two PCs' habits mixed would describe neither.
    pub fn learn(&self, which: &str, value: &Value) -> Result<(), String> {
        fn read<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
            T::deserialize(value).map_err(|_| "That entry can't be read.".into())
        }
        {
            let mut engine = lock(&self.0.engine);
            match which {
                "ranking" => {
                    engine.usage = read(value)?;
                    engine.usage.prune(now());
                }
                "emoji" => engine.emoji_history = read(value)?,
                "calculator" => engine.calculations = read(value)?,
                _ => return Err("That list isn't known.".into()),
            }
        }
        self.0.save_memory();
        Ok(())
    }

    /// The order and the switched-off ones, also those that can't be offered right now.
    pub fn fallback_settings(&self) -> FallbackSettings {
        lock(&self.0.engine).fallback_settings.clone()
    }

    /// From another PC. That may switch off what runs the typed text, never on.
    pub fn take_fallbacks(&self, mut new: FallbackSettings) {
        {
            let settings = &mut lock(&self.0.engine).fallback_settings;
            let shell = Builtin::RunShellCommand.id();
            if !settings.is_enabled(shell) {
                new.disabled.insert(shell.into());
            }
            *settings = new;
        }
        self.0.save_memory();
    }

    /// What "Use … with" can offer, in the person's order.
    pub fn all_fallbacks(&self, features: &Features) -> Vec<niwcast_settings::shell::Fallback> {
        let row = |f: Fallback| {
            let (id, on) = (f.id.clone(), f.is_enabled);
            let shown = fallback_row(f, "");
            niwcast_settings::shell::Fallback { id, title: shown.title, kind: shown.accessory, symbol: shown.symbol, on }
        };
        let mut engine = lock(&self.0.engine);
        engine.builtin_fallbacks = builtins(features);
        engine.all_fallbacks().into_iter().map(row).collect()
    }

    pub fn set_fallbacks(&self, order: Vec<String>, off: Vec<String>) {
        {
            let settings = &mut lock(&self.0.engine).fallback_settings;
            // One that can't be offered right now keeps its choice.
            settings.disabled.retain(|id| !order.contains(id));
            settings.disabled.extend(off);
            settings.order = order;
        }
        self.0.save_memory();
    }

    /// None while the history is off.
    pub fn clipboard(&self) -> Option<ClipboardHistory> {
        self.0.history()
    }

    /// The folders to look for apps in changed.
    pub fn rescan(&self, app: &AppHandle) {
        let (shared, app) = (self.0.clone(), app.clone());
        std::thread::spawn(move || shared.read_apps_now(&app));
    }

    pub fn has_ranking(&self) -> bool {
        !lock(&self.0.engine).usage.is_empty()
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
        let (shared, app) = (self.0.clone(), app.clone());
        std::thread::spawn(move || {
            // Another one is at it.
            let Ok(mut scanned) = shared.scanned.try_lock() else { return };
            if scanned.is_none_or(|at| at.elapsed() >= RESCAN_AFTER) {
                shared.read_apps(&app, scanned.is_none());
                *scanned = Some(Instant::now());
            }
        });
    }

    /// Whatever Niwcast's own uninstaller removed takes its shortcut, alias, ranking and place among the favorites along.
    /// An app that went any other way keeps them, since it may only be updating.
    /// Ported from Tinycast (AGPL-3.0): Tinycast/Features/Uninstall/UI/UninstallCoordinator.swift
    pub fn after_uninstall(&self, app: &AppHandle) {
        let (shared, app) = (self.0.clone(), app.clone());
        std::thread::spawn(move || {
            for wait in [Duration::ZERO, RESCAN_LATE] {
                std::thread::sleep(wait);
                shared.read_apps_now(&app);
                shared.forget_gone(&app.state::<App>().features);
            }
        });
    }

    pub fn search(&self, features: &Features, view: &str, query: &str, filter: &str) -> Result<Vec<Row>, String> {
        let mut rows = match view {
            "clipboard" => self.clipboard_rows(query, filter),
            "emoji" => self.emoji_rows(query, filter),
            "root" => self.root_rows(features, query),
            "calculator" => self.calculator_rows(query),
            "fallbacks" => self.fallback_choices(features, query),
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
                let mut engine = lock(&self.0.engine);
                engine.builtin_fallbacks = builtins(features);
                (engine.query(query, now(), RESULTS), engine.fallbacks(query))
            };
            let ranked = hits.into_iter().filter_map(|h| self.row(h, &commands)).collect();
            let mut rows = self.with_kinds(query, ranked, &commands);
            rows.retain(|r| settings.emoji_search || !r.id.starts_with("emoji:"));
            rows.extend(features.search(query));
            // Quick AI is already offered below every search.
            let asks = fallbacks.iter().any(|(_, all)| all.iter().any(|f| f.builtin == Some(Builtin::QuickAi)));
            rows.retain(|r| !(asks && r.id == "f:ai/ask"));
            (rows, fallbacks)
        };
        let order: Vec<String> = rows.iter().filter(|r| r.section == "Favorites").map(|r| r.id.clone()).collect();
        {
            let engine = lock(&self.0.engine);
            for row in &mut rows {
                if let Some(key) = favorite_key(&row.id) {
                    row.actions.push(act(if engine.favorites.contains(key) { "unfavorite" } else { "favorite" }));
                }
                if let Some(at) = order.iter().position(|id| *id == row.id) {
                    row.actions.extend((at > 0).then(|| act("move-up")));
                    row.actions.extend((at + 1 < order.len()).then(|| act("move-down")));
                }
            }
        }
        if let Some((heading, links)) = fallbacks {
            // "g rust" already is a search for "rust" with that quicklink, so it isn't offered again below.
            let filled = |f: &Fallback| rows.iter().any(|r| r.id.strip_prefix("link:") == Some(&f.id) && r.inputs.first().is_some_and(|i| !i.value.is_empty()));
            let links: Vec<Fallback> = links.into_iter().filter(|f| !filled(f)).collect();
            rows.extend(links.into_iter().map(|f| fallback_row(f, &heading)));
        }
        rows
    }

    /// With nothing typed: favorites, suggestions, then all there is by kind, the most used first.
    /// Order ported from Tinycast (AGPL-3.0): Tinycast/Features/Launcher/Service/AppIndex.swift
    fn everything(&self, features: &Features, commands: &[(String, niwcast_feature::Command)], suggest: bool) -> Vec<Row> {
        let (mut suggested, hits, links) = {
            let engine = lock(&self.0.engine);
            let suggested = if suggest { engine.suggestions(now()) } else { vec![] };
            (suggested, engine.query("", now(), usize::MAX), engine.quicklink_rows(now()))
        };
        // AI is never pushed.
        suggested.retain(|h| !matches!(h, Hit::Item { id, .. } if id.starts_with("f:ai/")));
        let named = |hits: Vec<Hit>, section: &str| -> Vec<Row> {
            let rows = hits.into_iter().filter_map(|h| self.row(h, commands));
            rows.map(|r| Row { section: section.into(), ..r }).collect()
        };
        // A meeting about to start leads, so Enter joins it. The later ones follow the favorites.
        let (favorites, home) = self.favorites_and_home(features, commands);
        let (mut rows, later): (Vec<Row>, Vec<Row>) = home.into_iter().partition(|r| r.id.contains("/meeting-card:"));
        rows.extend(favorites.into_iter().map(|(_, row)| Row { section: "Favorites".into(), ..row }));
        rows.extend(later);
        rows.extend(named(suggested, "Suggestions"));
        let shown: HashSet<String> = rows.iter().map(|r| r.id.clone()).collect();
        let mut rest = named([hits, links].concat(), "");
        rest.retain(|r| !shown.contains(&r.id));
        for row in &mut rest {
            row.section = kind_section(row).into();
        }
        // Stable, so each section keeps its order.
        rest.sort_by_key(|r| SECTIONS.iter().position(|(s, _)| *s == r.section));
        rows.extend(rest);
        rows
    }

    /// One command's or quicklink's row, also when search would not list it.
    pub fn row_by_id(&self, features: &Features, id: &str) -> Option<Row> {
        let mut rows = vec![match id.strip_prefix("link:") {
            Some(link) => {
                let hit = lock(&self.0.engine).quicklink_row(link)?;
                self.row(hit, &[])?
            }
            None => {
                let commands = features.commands();
                let (_, command) = commands.iter().find(|(known, _)| known == id)?;
                feature_row(id, command, "Results")
            }
        }];
        self.complete(features, "root", &mut rows);
        rows.pop()
    }

    /// Typing a kind's name lists all of that kind. The start of one adds it below what was found.
    /// Ported from Tinycast (AGPL-3.0): Tinycast/Features/Launcher/Service/AppIndex.swift
    fn with_kinds(&self, query: &str, found: Vec<Row>, commands: &[(String, niwcast_feature::Command)]) -> Vec<Row> {
        let (whole, started) = kinds_named(query);
        if whole.is_none() && started.is_empty() {
            return found;
        }
        let all = lock(&self.0.engine).everything(now());
        let all = all.into_iter().filter_map(|h| self.row(h, commands));
        let mut all: Vec<Row> = all.map(|r| Row { section: kind_section(&r).into(), ..r }).collect();
        all.sort_by_key(|r| SECTIONS.iter().position(|(s, _)| *s == r.section));
        if let Some(kind) = whole.filter(|kind| all.iter().any(|r| r.section == *kind)) {
            let typed = fold(query.trim());
            all.retain(|r| r.section == kind || fold(&r.title) == typed);
            return all;
        }
        let known: HashSet<String> = found.iter().map(|r| r.id.clone()).collect();
        all.retain(|r| started.contains(&r.section.as_str()) && !known.contains(&r.id));
        found.into_iter().chain(all).collect()
    }

    /// The favorites in the person's order, each with its key, and what else features show with nothing typed.
    /// Files are kept by their own feature. One that was never moved comes after the others.
    fn favorites_and_home(&self, features: &Features, commands: &[(String, niwcast_feature::Command)]) -> (Vec<(String, Row)>, Vec<Row>) {
        let (files, home): (Vec<Row>, Vec<Row>) = features.home_rows().into_iter().partition(|r| r.section == "Favorites");
        let (own, order) = {
            let engine = lock(&self.0.engine);
            (engine.favorite_rows(), engine.favorites.ids().to_vec())
        };
        let own = own.into_iter().filter_map(|f| Some((f.key, self.row(f.hit, commands)?)));
        let mut all: Vec<(String, Row)> = own.chain(files.into_iter().map(|r| (r.id.clone(), r))).collect();
        all.sort_by_key(|(key, _)| order.iter().position(|k| k == key).unwrap_or(usize::MAX));
        (all, home)
    }

    fn row(&self, hit: Hit, commands: &[(String, niwcast_feature::Command)]) -> Option<Row> {
        Some(match hit {
            Hit::Calculation { result } => self.calc_row(result),
            Hit::Item { id, title, .. } if id.starts_with("cmd:") => command_row(&id, title, "Results"),
            Hit::Item { id, .. } if id.starts_with("f:") => {
                let (_, command) = commands.iter().find(|(known, _)| *known == id)?;
                feature_row(&id, command, "Results")
            }
            Hit::Item { id, title, .. } if id.starts_with("win:") => {
                let page = self.0.pages.iter().find(|p| id[4..] == p.id)?;
                Row {
                    subtitle: lang::tr(&page.section),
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
                subtitle: text.clone(),
                accessory: "Quicklink".into(),
                section: "Results".into(),
                symbol: icon.unwrap_or("link".into()),
                actions: vec![act("link"), act("edit-link"), act("copy-link")],
                inputs: link_inputs(&lock(&self.0.engine).quicklinks, &id, &text),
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
            // The files feature keeps these and gives their rows.
            Hit::File { .. } => return None,
        })
    }

    fn calc_row(&self, result: CalcResult) -> Row {
        self.refresh_rates(&result.rate_feeds, false);
        let engine = lock(&self.0.engine);
        let status = (!result.rate_feeds.is_empty()).then(|| engine.rate_status(&result.rate_feeds, now()));
        calculations::card(result, status, engine.settings.clock.hour24)
    }

    /// Past calculations. A sum typed here shows its answer above them.
    fn calculator_rows(&self, query: &str) -> Vec<Row> {
        let (result, past) = {
            let engine = lock(&self.0.engine);
            let past: Vec<_> = engine.calculations.search(query).into_iter().cloned().collect();
            (calculate(query.trim(), &engine.settings, now()), past)
        };
        let today = Local::now().date_naive();
        result.map(|r| self.calc_row(r)).into_iter().chain(past.iter().map(|c| calculations::row(c, today))).collect()
    }

    /// What a key on the answer does. Every way of taking the answer keeps the calculation.
    fn use_answer(&self, action: &str, query: &str) -> Result<Outcome, String> {
        let result = calculate(query.trim(), &lock(&self.0.engine).settings, now()).ok_or("That is no longer available.")?;
        if action == "refresh-rates" {
            self.refresh_rates(&result.rate_feeds, true);
            return Ok(Outcome::Refresh);
        }
        let kept = lock(&self.0.engine).calculations.record(&result, now()).cloned().ok_or("There is no answer to copy.")?;
        self.0.save_memory();
        match action {
            "put-answer" => Ok(Outcome::Fill(kept.copy_text)),
            "copy-calculation" => windows::set_clipboard_text(&calculations::whole(&kept)).map(|_| Outcome::Close),
            _ => windows::set_clipboard_text(&kept.copy_text).map(|_| Outcome::Close),
        }
    }

    fn use_past(&self, id: &str, action: &str) -> Result<Outcome, String> {
        let id: u64 = id.parse().map_err(|_| "That calculation is gone.")?;
        let first_press = lock(&self.0.clearing).take().is_none_or(|at| at.elapsed() > Duration::from_secs(5));
        let entry = lock(&self.0.engine).calculations.entries().iter().find(|c| c.id == id).cloned();
        let entry = entry.ok_or("That calculation is gone.")?;
        match action {
            "expression" => windows::set_clipboard_text(&entry.expression).map(|_| Outcome::Close),
            "delete" => {
                lock(&self.0.engine).calculations.remove(id);
                self.0.save_memory();
                Ok(Outcome::Refresh)
            }
            "delete-all" if first_press => {
                *lock(&self.0.clearing) = Some(Instant::now());
                Ok(Outcome::Status("Press again to delete all. This can't be undone.".into()))
            }
            "delete-all" => {
                lock(&self.0.engine).calculations.clear();
                self.0.save_memory();
                Ok(Outcome::Refresh)
            }
            _ => windows::set_clipboard_text(&entry.copy_text).map(|_| Outcome::Close),
        }
    }

    /// Past its neighbour on screen, so a favorite that isn't shown keeps its place.
    fn move_favorite(&self, features: &Features, key: &str, up: bool) {
        let shown: Vec<String> = self.favorites_and_home(features, &features.commands()).0.into_iter().map(|(key, _)| key).collect();
        let at = shown.iter().position(|k| k == key);
        let other = at.and_then(|at| if up { at.checked_sub(1) } else { Some(at + 1) }).and_then(|to| shown.get(to));
        if let Some(other) = other {
            let mut engine = lock(&self.0.engine);
            let favorites = &mut engine.favorites;
            // Files get their place in the list once something is moved.
            for key in &shown {
                if !favorites.contains(key) {
                    favorites.toggle(key);
                }
            }
            favorites.swap(key, other);
            drop(engine);
            self.0.save_memory();
        }
    }

    /// Everything "Use … with" can offer, in its order, to switch and move.
    fn fallback_choices(&self, features: &Features, query: &str) -> Vec<Row> {
        let mut engine = lock(&self.0.engine);
        engine.builtin_fallbacks = builtins(features);
        let (all, query) = (engine.all_fallbacks(), query.trim().to_lowercase());
        let last = all.len().saturating_sub(1);
        let row = |(at, f): (usize, Fallback)| {
            let on = f.is_enabled;
            let mut actions = vec![Action::new("toggle", if on { "Turn Off" } else { "Turn On" }, "Enter")];
            actions.extend((at > 0).then(|| Action::new("move-up", "Move Up", "Alt+ArrowUp")));
            actions.extend((at < last).then(|| Action::new("move-down", "Move Down", "Alt+ArrowDown")));
            let shown = fallback_row(f, "Shown below every search as “Use … with”");
            Row { id: format!("choice:{}", &shown.id["fallback:".len()..]), accessory: if on { "On" } else { "Off" }.into(), actions, ..shown }
        };
        all.into_iter().enumerate().filter(|(_, f)| f.title.to_lowercase().contains(&query)).map(row).collect()
    }

    fn change_fallback(&self, id: &str, action: &str) -> Result<Outcome, String> {
        {
            let mut engine = lock(&self.0.engine);
            let all = engine.all_fallbacks();
            let at = all.iter().position(|f| f.id == id).ok_or("That is no longer available.")?;
            let other = if action == "move-up" { at.checked_sub(1) } else { Some(at + 1) };
            match (action, other.and_then(|to| all.get(to))) {
                ("move-up" | "move-down", Some(other)) => engine.swap_fallbacks(id, &other.id),
                ("move-up" | "move-down", None) => {}
                _ => engine.fallback_settings.set_enabled(id, !all[at].is_enabled),
            }
        }
        self.0.save_memory();
        Ok(Outcome::Refresh)
    }

    /// Downloads rates in the background when the engine wants newer ones, then redraws the answer.
    fn refresh_rates(&self, feeds: &[Feed], force: bool) {
        let wanted = lock(&self.0.engine).rate_downloads(feeds, now(), force);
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
            for view in ["root", "calculator"] {
                let _ = shared.app.emit("results-changed", view);
            }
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
        history.get(id)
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
            if let Some(picture) = clips::picture(&item, self.0.history()?.image_png(clip)) {
                return Some(picture);
            }
            if item.kind != ClipKind::File {
                return None;
            }
            windows::file_png(&item.text, CLIP_ICON_SIZE)?
        } else {
            let app = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id)?.clone();
            windows::icon_png(&app, ICON_SIZE)?
        };
        Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }

    /// `learns` counts it towards the ranking.
    pub fn run(&self, app: &AppHandle, id: &str, action: &str, query: &str, values: &Values, learns: bool) -> Result<Outcome, String> {
        let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
        let movable = favorite_key(id).or_else(|| id.starts_with("f:").then_some(id));
        if let ("move-up" | "move-down", Some(key)) = (action, movable) {
            self.move_favorite(&app.state::<App>().features, key, action == "move-up");
            return Ok(Outcome::Refresh);
        }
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
                self.used(query, id, learns);
                Ok(done)
            }
            ("f", _) => {
                let done = app.state::<App>().features.run_with(rest, action, query, values)?;
                if action == "open" && !matches!(done, Outcome::Ask { .. }) {
                    self.used(query, id, learns);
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
                    "new-window" => windows::launch(&found)?,
                    _ if self.bring_forward(id) => {}
                    _ => windows::launch(&found)?,
                }
                if matches!(action, "open" | "new-window" | "admin") {
                    self.used(query, id, learns);
                }
                Ok(Outcome::Close)
            }
            ("win", _) => {
                windows::open_settings_page(rest)?;
                self.used(query, id, learns);
                Ok(Outcome::Close)
            }
            ("link", _) if !values.is_empty() => self.open_link(rest, action, "", query, values, learns),
            ("link", _) => self.open_quicklink(rest, action, query, learns),
            ("fallback", "configure") => Ok(Outcome::View("fallbacks".into())),
            ("fallback", _) if rest.starts_with("fallback:") => {
                let features = &app.state::<App>().features;
                let query = query.trim();
                match Builtin::ALL.into_iter().find(|b| b.id() == rest).ok_or("That is no longer available.")? {
                    Builtin::QuickAi => features.run("ai/ask", "open", query),
                    // The panel puts the text in that view's search field.
                    Builtin::SearchFiles => features.run("files-system/search-files", "open", ""),
                    Builtin::RunShellCommand => features.run("files-system/shell", "open", query),
                    Builtin::Define => features.run(&format!("notes-snippets/define:{query}"), "open", ""),
                }
            }
            ("choice", _) => self.change_fallback(rest, action),
            ("fallback", _) => self.open_link(rest, "open", query, query, values, learns),
            ("web", _) => windows::open_url(rest).map(|_| Outcome::Close),
            ("color", _) => {
                let formats = Color::parse(rest).ok_or("That colour is no longer available.")?.formats();
                let wanted = formats.iter().find(|f| f.title == action).or(formats.first()).ok_or("No colour.")?;
                windows::set_clipboard_text(&wanted.text).map(|_| Outcome::Close)
            }
            ("calc" | "calc-error", _) => self.use_answer(action, query),
            ("past", _) => self.use_past(rest, action),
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
                // As in Tinycast, it doesn't push a copy down the history.
                windows::set_clipboard_text_unrecorded(&text)?;
                self.used("", rest, learns);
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
                    "copy-text" => {
                        copy_text_inside(app, history, rest);
                        Ok(Outcome::Close)
                    }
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

    fn open_quicklink(&self, id: &str, action: &str, query: &str, learns: bool) -> Result<Outcome, String> {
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
        self.open_link(id, action, &text, query, &Values::new(), learns)
    }

    /// The quicklinks feature knows how: which values are missing, which program, and the selected text.
    fn open_link(&self, id: &str, action: &str, text: &str, query: &str, values: &Values, learns: bool) -> Result<Outcome, String> {
        let done = self.0.app.state::<App>().features.run_with(&format!("quicklinks/{id}"), action, text, values)?;
        if action == "open" && done == Outcome::Close {
            self.used(query, id, learns);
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

    pub fn used(&self, query: &str, id: &str, learns: bool) {
        if !learns {
            return;
        }
        lock(&self.0.engine).record_use(query, id, now());
        self.0.save_memory();
    }

    fn command(&self, app: &AppHandle, name: &str) -> Result<Outcome, String> {
        let state = app.state::<App>();
        match name {
            "clipboard" | "emoji" | "calculator" | "fallbacks" => Ok(Outcome::View(name.into())),
            "paste-next" => {
                let history = self.0.history().ok_or("Clipboard history is off.")?;
                let open = state.visible.load(Ordering::SeqCst);
                let target = if open { self.before() } else { windows::focused_window() };
                panel::hide(app, "paste");
                let pasted = history.paste_next(target)?;
                if !pasted {
                    // The panel is closed by now, so its own line at the bottom would go unseen.
                    toast(app, "Nothing left to paste");
                }
                Ok(Outcome::Close)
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

/// The built-in fallbacks whose feature is there and on. Hiding Define Word in Settings hides it here too.
fn builtins(features: &Features) -> Vec<Builtin> {
    let commands = features.commands();
    let has = |id: &str| commands.iter().any(|(known, _)| known == id);
    let hidden = features.settings_window().is_some_and(|w| w.is_hidden("notes-snippets:define"));
    let offered = |b: &Builtin| match b {
        Builtin::QuickAi => has("f:ai/quick-ai"),
        Builtin::SearchFiles => has("f:files-system/search-files"),
        Builtin::RunShellCommand => has("f:files-system/uninstall"),
        Builtin::Define => has("f:notes-snippets/define") && !hidden,
    };
    Builtin::ALL.into_iter().filter(offered).collect()
}

fn fallback_row(f: Fallback, section: &str) -> Row {
    let (symbol, action) = match f.builtin {
        Some(Builtin::QuickAi) => ("chat".into(), "ask-ai"),
        Some(Builtin::SearchFiles) => ("search".into(), "find-files"),
        Some(Builtin::RunShellCommand) => ("code".into(), "shell"),
        Some(Builtin::Define) => ("text".into(), "define"),
        None => (f.icon.unwrap_or("link".into()), "link"),
    };
    Row {
        id: format!("fallback:{}", f.id),
        title: if f.builtin.is_some() { lang::tr(&f.title) } else { f.title },
        accessory: if f.builtin.is_some() { "Command" } else { "Quicklink" }.into(),
        section: section.into(),
        symbol,
        actions: vec![act(action), act("configure")],
        ..Row::default()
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
    let item = |id: &str, english: &str, title: String, subtitle: &str, keywords: Vec<String>| Item {
        id: id.into(),
        // The English name still finds it.
        alternate_titles: if title == english { vec![] } else { vec![english.into()] },
        title,
        subtitle: Some(subtitle.into()).filter(|s: &String| !s.is_empty()),
        // These win their word until something else is opened more often.
        boosted_terms: match id {
            "f:ai/quick-ai" => vec!["ai".into()],
            "f:ai/ai-chat" => vec!["chat".into()],
            _ => vec![],
        },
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
    let own = available(settings).map(|c| item(c.id, c.title, lang::tr(c.title), "", c.keywords.iter().map(|k| k.to_string()).collect()));
    let added = features.iter().filter(|(_, c)| !c.unlisted).map(|(id, c)| {
        let (title, subtitle) = shown_names(id, c);
        item(id, &c.title, title, &subtitle, c.keywords.clone())
    });
    own.chain(added).collect()
}

/// A feature's command as the app shows it. What the person named themselves stays as it is.
pub fn shown_names(id: &str, c: &niwcast_feature::Command) -> (String, String) {
    let words = |text: &str| if is_theirs(id) { text.into() } else { lang::tr(text) };
    (words(&c.title), words(&c.subtitle))
}

fn is_theirs(id: &str) -> bool {
    ["f:quicklinks/link.", "f:files-system/cmd.", "f:notes-snippets/snippet.", "f:extensions/cmd."].iter().any(|t| id.starts_with(t))
}

/// What Windows calls the page, while Niwcast speaks the same language.
fn page_name(p: &windows::SettingsPage) -> String {
    let translated = lang::tr(&p.name);
    match p.other_names.first() {
        Some(own) if lang::is_system() => own.clone(),
        _ => translated,
    }
}

/// The settings window's name for a row: `f:notes/search` is `notes:search` there.
pub fn command_key(row: &str) -> String {
    match row.split_once(':') {
        Some(("cmd", id)) => format!("niwcast:{id}"),
        Some(("win", id)) => format!("windows-settings:{id}"),
        Some(("f", path)) => path.replacen('/', ":", 1),
        Some(("link", id)) => format!("quicklinks:{}", niwcast_quicklinks::command_id(id)),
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

/// In the order they are listed, with the other names that find each.
const SECTIONS: &[(&str, &[&str])] = &[
    ("Applications", &["Application"]),
    ("Commands", &["Command"]),
    ("Extensions", &["Extension Command"]),
    ("Quicklinks", &["Quicklink"]),
    ("Snippets", &["Snippet"]),
    ("Custom Commands", &["Custom Command"]),
    ("System Actions", &["System Action"]),
    ("Windows Settings", &["Windows Setting", "System Settings", "System Setting"]),
];

/// The section whose name was typed, or else those whose name was started.
fn kinds_named(query: &str) -> (Option<&'static str>, Vec<&'static str>) {
    let mut started = vec![];
    for (section, others) in SECTIONS {
        let names: Vec<String> = [&[*section], *others].concat().into_iter().flat_map(|n| [n.to_string(), lang::tr(n)]).collect();
        match match_kind(query, &names.iter().map(String::as_str).collect::<Vec<_>>()) {
            Some(KindMatch::Whole) => return (Some(section), vec![]),
            Some(KindMatch::Start) => started.push(*section),
            None => {}
        }
    }
    (None, started)
}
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

/// `text` was typed behind the alias and goes to the first field.
fn link_inputs(links: &QuicklinkLibrary, id: &str, text: &str) -> Vec<Input> {
    let arguments = links.get(id).map(|l| l.arguments()).unwrap_or_default();
    let input = |(at, a): (usize, niwcast_core::Argument)| Input {
        options: a.options.into_iter().map(|o| (o.clone(), o)).collect(),
        is_optional: a.is_optional,
        value: if at == 0 { text.into() } else { String::new() },
        ..Input::new(a.name.clone(), a.name)
    };
    arguments.into_iter().enumerate().map(input).collect()
}

fn feature_row(id: &str, c: &niwcast_feature::Command, section: &str) -> Row {
    let (title, subtitle) = shown_names(id, c);
    let mut row = Row { inputs: c.inputs.clone(), subtitle, symbol: c.symbol.clone(), ..command_row(id, title, section) };
    if !c.kind.is_empty() {
        row.accessory = c.kind.clone();
    }
    if !c.actions.is_empty() {
        row.actions = c.actions.clone();
    }
    row
}

fn command_row(id: &str, title: String, section: &str) -> Row {
    Row {
        id: id.into(),
        title,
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

/// Copy Text. Reading can take seconds, so the panel makes way and messages say how it goes.
/// Ported from Tinycast (AGPL-3.0): `copyImageText` in Tinycast/Features/Clipboard/UI/ClipboardCoordinator.swift
fn copy_text_inside(app: &AppHandle, history: ClipboardHistory, id: &str) {
    panel::hide(app, "action");
    toast(app, "Reading text…");
    let (app, id, before) = (app.clone(), id.to_owned(), windows::clipboard_change());
    std::thread::spawn(move || {
        let said = match history.text_inside(&id) {
            Ok(text) if text.trim().is_empty() => "No text found",
            // Something copied meanwhile is newer than what was asked for here.
            Ok(_) if windows::clipboard_change() != before => "Clipboard changed, text not copied",
            Ok(text) if windows::set_clipboard_text(&text).is_ok() => "Copied text",
            other => {
                app.state::<App>().log.write(format!("copy text failed: {}", other.err().unwrap_or("the clipboard is busy".into())));
                "Couldn’t read the text"
            }
        };
        toast(&app, said);
    });
}

/// Fills in when apps came that Windows gives no date for. `before` is None at the first scan, which can't tell.
fn date_new_apps(found: &mut [windows::App], before: Option<&HashMap<String, windows::App>>, now: u64) {
    let Some(before) = before else { return };
    let known = |a: &windows::App| before.get(&format!("app:{}", a.id));
    // Many at once were there all along, and Windows left them out the last time.
    let some_new = (1..=3).contains(&found.iter().filter(|a| a.installed_at.is_none() && known(a).is_none()).count());
    for app in found.iter_mut().filter(|a| a.installed_at.is_none()) {
        app.installed_at = known(app).map_or(some_new.then_some(now), |known| known.installed_at);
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
    fn a_quicklink_row_goes_by_its_own_command() {
        assert_eq!(command_key("link:quicklink:a-1"), "quicklinks:link.a-1");
    }

    #[test]
    fn what_the_person_named_is_never_translated() {
        for id in ["f:quicklinks/link.a-1", "f:files-system/cmd.b2", "f:notes-snippets/snippet.c3"] {
            assert!(super::is_theirs(id), "{id}");
        }
        assert!(!super::is_theirs("f:quicklinks/search") && !super::is_theirs("cmd:clipboard"));
    }

    #[test]
    fn a_kind_is_found_by_its_name() {
        assert_eq!(super::kinds_named(" Snippets "), (Some("Snippets"), vec![]));
        assert_eq!(super::kinds_named("system settings"), (Some("Windows Settings"), vec![]));
        assert_eq!(super::kinds_named("command"), (Some("Commands"), vec![]));
        assert_eq!(super::kinds_named("comm"), (None, vec!["Commands", "Extensions", "Custom Commands"]));
        assert_eq!(super::kinds_named("sett"), (None, vec!["Windows Settings"]));
        assert_eq!(super::kinds_named("sn"), (None, vec![]));
        assert_eq!(super::kinds_named("nippets"), (None, vec![]));
    }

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

    #[test]
    fn only_apps_that_just_came_get_a_date() {
        use super::*;
        let app = |id: &str| windows::App { id: id.into(), ..windows::App::default() };
        let list = |apps: &[windows::App]| apps.iter().map(|a| (format!("app:{}", a.id), a.clone())).collect::<HashMap<_, _>>();
        let mut found = [app("a"), app("b")];
        date_new_apps(&mut found, None, 9);
        assert_eq!(found[0].installed_at, None);
        let before = list(&found[..1]);
        date_new_apps(&mut found, Some(&before), 9);
        assert_eq!((found[0].installed_at, found[1].installed_at), (None, Some(9)));
        let before = list(&found);
        let mut again = [app("a"), app("b")];
        date_new_apps(&mut again, Some(&before), 50);
        assert_eq!(again[1].installed_at, Some(9));
        let mut many = ["c", "d", "e", "f"].map(app);
        date_new_apps(&mut many, Some(&before), 50);
        assert!(many.iter().all(|a| a.installed_at.is_none()));
    }
}
