//! Turns what was typed into rows, and runs the row that was picked.
use crate::{
    features::Features,
    log::Log,
    panel,
    settings::{save, Settings},
    App,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use chrono::{Datelike, Local, Timelike};
use niwcast_core::{
    calc::Answer,
    quicklinks::{Destination, QuicklinkLibrary},
    Context, Engine, Hit, Item, LocalTime,
};
use niwcast_feature::{Action, Outcome, Row};
use niwcast_windows::{self as windows, AppKind, ClipFilter, ClipItem, ClipKind, ClipboardHistory, ClipboardWatcher};
use std::{
    collections::HashMap,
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
/// Larger sizes come back framed and small for programs that only have small icons.
const ICON_SIZE: u32 = 32;
/// A copied picture larger than this keeps its drawing instead of a preview.
const PREVIEW_BYTES: usize = 3 * 1024 * 1024;

fn act(id: &str) -> Action {
    let (label, keys) = match id {
        "launch" => return Action::new("open", "Open Application", "Enter"),
        "answer" => return Action::new("copy", "Copy Answer", "Enter"),
        "unpin" => return Action::new("pin", "Unpin Entry", "Ctrl+Shift+P"),
        "admin" => ("Run as Administrator", "Ctrl+Shift+Enter"),
        "copy-path" => ("Copy Path", "Ctrl+Shift+C"),
        "paste" => ("Paste to Active App", "Enter"),
        "copy" => ("Copy to Clipboard", "Ctrl+Enter"),
        "pin" => ("Pin Entry", "Ctrl+Shift+P"),
        "delete" => ("Delete Entry", "Ctrl+Shift+X"),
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
    Command { id: "cmd:emoji", title: "Search Emoji", keywords: &["symbols", "smileys"] },
    Command { id: "cmd:quicklinks", title: "Edit Quicklinks", keywords: &["links", "bookmarks"] },
    Command { id: "cmd:settings", title: "Niwcast Settings", keywords: &["preferences", "hotkey", "shortcut"] },
    Command { id: "cmd:log", title: "Show Log", keywords: &["debug"] },
    Command { id: "cmd:quit", title: "Quit Niwcast", keywords: &["exit"] },
];

fn symbol(command: &str) -> &'static str {
    match command {
        "cmd:clipboard" => "clipboard",
        "cmd:emoji" => "emoji",
        "cmd:quicklinks" => "link",
        "cmd:settings" => "settings",
        "cmd:log" => "log",
        _ => "quit",
    }
}

pub struct Results(Arc<Shared>);

struct Shared {
    engine: Mutex<Engine>,
    apps: RwLock<HashMap<String, windows::App>>,
    scanned: Mutex<Option<Instant>>,
    app_items: Mutex<Vec<Item>>,
    clipboard: Option<ClipboardHistory>,
    /// Recording stops when this is dropped.
    _watcher: Option<ClipboardWatcher>,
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
    fn refresh_items(&self, features: &Features) {
        let mut items = command_items(&features.commands());
        items.extend(lock(&self.app_items).iter().cloned());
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

    pub fn start(app: &AppHandle, settings: &Settings, log: &Log, problems: &mut Vec<String>) -> Self {
        let dir = app.path().app_local_data_dir().unwrap_or_default();
        let config = app.path().app_config_dir().unwrap_or_default();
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
        engine.set_items(command_items(&[]));

        let (mut clipboard, mut watcher) = (None, None);
        if settings.clipboard_history {
            let events = app.clone();
            let opened = ClipboardHistory::open(dir.join("clipboard")).and_then(|history| {
                let watching = history.watch(move || drop(events.emit("results-changed", "clipboard")))?;
                Ok((history, watching))
            });
            match opened {
                Ok((history, watching)) => {
                    log.write("clipboard history on");
                    (clipboard, watcher) = (Some(history), Some(watching));
                }
                Err(e) => {
                    log.write(format!("clipboard history failed: {e}"));
                    problems.push("Clipboard history could not start. See the log.".into());
                }
            }
        }
        Self(Arc::new(Shared {
            engine: Mutex::new(engine),
            apps: RwLock::default(),
            scanned: Mutex::new(None),
            app_items: Mutex::default(),
            clipboard,
            _watcher: watcher,
            before: AtomicIsize::new(0),
            memory_path,
            quicklinks_path,
            quicklinks_read: Mutex::default(),
        }))
    }

    /// Call just before the panel takes focus.
    pub fn opening(&self, app: &AppHandle) {
        self.0.before.store(windows::focused_window(), Ordering::SeqCst);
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
            let found = windows::installed_apps();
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
            shared.refresh_items(&app.state::<App>().features);
            app.state::<App>()
                .log
                .write(format!("apps found={count} store={store} ms={}", start.elapsed().as_millis()));
            let _ = app.emit("results-changed", "root");
        });
    }

    pub fn search(&self, features: &Features, view: &str, query: &str) -> Result<Vec<Row>, String> {
        Ok(match view {
            "clipboard" => self.clipboard_rows(query),
            "emoji" => self.emoji_rows(query),
            "root" => self.root_rows(features, query),
            _ => features.rows(view, query)?,
        })
    }

    fn root_rows(&self, features: &Features, query: &str) -> Vec<Row> {
        let blank = query.trim().is_empty();
        let hits = {
            let engine = lock(&self.0.engine);
            if blank {
                // Until there is some history, the first apps fill the list.
                let mut hits = engine.suggestions(now());
                hits.extend(engine.query("", now(), usize::MAX));
                hits
            } else {
                engine.query(query, now(), RESULTS)
            }
        };
        // Only quicklinks means nothing matched, or a keyword such as `g` was used.
        let only_links = hits.iter().all(|h| matches!(h, Hit::Quicklink { .. }));
        let commands = features.commands();
        let mut rows: Vec<Row> =
            hits.into_iter().filter_map(|h| self.row(h, only_links, &commands)).collect();
        if blank {
            let mut seen = std::collections::HashSet::new();
            rows.retain(|r| r.id.starts_with("app:") && seen.insert(r.id.clone()));
            rows.truncate(SUGGESTIONS);
            rows.iter_mut().for_each(|r| r.section = "Suggestions".into());
            rows.splice(0..0, features.home_rows());
            rows.extend(COMMANDS.iter().map(|c| command_row(c.id, c.title, "Commands")));
            rows.extend(commands.iter().map(|(id, c)| feature_row(id, c, "Commands")));
        } else {
            rows.extend(features.search(query));
        }
        rows
    }

    fn row(&self, hit: Hit, only_links: bool, commands: &[(String, niwcast_feature::Command)]) -> Option<Row> {
        Some(match hit {
            Hit::Calculation { result } => {
                let row = Row { subtitle: result.expression, section: "Calculator".into(), ..Row::default() };
                match result.answer {
                    Answer::Value { display, copy_text } => Row {
                        id: format!("calc:{copy_text}"),
                        title: display,
                        accessory: result.target_badge.unwrap_or_default(),
                        actions: vec![act("answer")],
                        ..row
                    },
                    Answer::Error { message } => Row { id: "calc-error:".into(), title: message, ..row },
                }
            }
            Hit::Item { id, title, .. } if id.starts_with("cmd:") => command_row(&id, &title, "Results"),
            Hit::Item { id, .. } if id.starts_with("f:") => {
                let (_, command) = commands.iter().find(|(known, _)| *known == id)?;
                feature_row(&id, command, "Results")
            }
            Hit::Item { id, title, .. } => {
                let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
                let app = apps.get(&id)?;
                let mut actions = vec![act("launch")];
                if app.kind == AppKind::Desktop {
                    actions.push(act("admin"));
                }
                if app.path.is_some() {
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
                section: if only_links { "Quicklinks" } else { "Results" }.into(),
                symbol: "link".into(),
                actions: vec![act("open")],
                ..Row::default()
            },
            Hit::Emoji { glyph, name } => emoji_row(&glyph, &name, "Emoji"),
        })
    }

    fn clipboard_rows(&self, query: &str) -> Vec<Row> {
        let Some(history) = &self.0.clipboard else { return vec![] };
        let now = (now() * 1000.0) as u64;
        history.search(query, ClipFilter::All).into_iter().take(200).map(|item| clip_row(item, now)).collect()
    }

    /// A data URL for the row's picture. Slow, so the panel asks for each visible row on its own.
    pub fn icon(&self, features: &Features, id: &str) -> Option<String> {
        let png = if let Some(rest) = id.strip_prefix("f:") {
            features.icon(rest)?
        } else if let Some(clip) = id.strip_prefix("clip:") {
            self.0.clipboard.as_ref()?.image_png(clip).filter(|p| p.len() <= PREVIEW_BYTES)?
        } else {
            let app = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id)?.clone();
            windows::icon_png(&app, ICON_SIZE)?
        };
        Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }

    pub fn run(&self, app: &AppHandle, id: &str, action: &str, query: &str) -> Result<Outcome, String> {
        let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
        match (kind, action) {
            ("cmd", _) => self.command(app, rest),
            ("f", _) => {
                let done = app.state::<App>().features.run(rest, action, query)?;
                if action == "open" {
                    self.used(app, query, id);
                }
                Ok(done)
            }
            ("app", _) => {
                let gone = "That app is no longer installed.";
                let found = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id).cloned().ok_or(gone)?;
                match action {
                    "copy-path" => windows::set_clipboard_text(found.path.as_deref().ok_or("This app has no path.")?)?,
                    "admin" => windows::launch_as_admin(&found)?,
                    _ => windows::launch(&found)?,
                }
                if action != "copy-path" {
                    self.used(app, query, id);
                }
                Ok(Outcome::Close)
            }
            ("link", _) => self.open_quicklink(app, rest, query),
            ("calc", _) => windows::set_clipboard_text(rest).map(|_| Outcome::Close),
            ("emoji", _) => {
                windows::set_clipboard_text(rest)?;
                self.used(app, "", rest);
                if action == "copy" {
                    Ok(Outcome::Close)
                } else {
                    self.paste(app)
                }
            }
            ("clip", _) => {
                let history = self.0.clipboard.as_ref().ok_or("Clipboard history is off.")?;
                match action {
                    "pin" => history.toggle_pin(rest).map(|_| Outcome::Refresh),
                    "delete" => history.remove(rest).map(|_| Outcome::Refresh),
                    "copy" => history.copy(rest).map(|_| Outcome::Close),
                    _ => {
                        history.copy(rest)?;
                        self.paste(app)
                    }
                }
            }
            _ => Err("That result is no longer available.".into()),
        }
    }

    fn open_quicklink(&self, app: &AppHandle, id: &str, query: &str) -> Result<Outcome, String> {
        let destination = {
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
            let context = Context { clipboard: self.recent_text(), now: local_time(), ..Context::default() };
            let home = std::env::var("USERPROFILE").unwrap_or_default();
            engine.open_quicklink(id, &text, &context, &home).map_err(|e| e.to_string())?
        };
        match destination {
            Destination::Web(url) => windows::open_url(&url)?,
            Destination::Network(t) | Destination::Deeplink(t) | Destination::Path(t) => windows::open_target(&t)?,
        }
        self.used(app, query, id);
        Ok(Outcome::Close)
    }

    /// For `{clipboard}` in a quicklink, newest first.
    fn recent_text(&self) -> Vec<String> {
        let Some(history) = &self.0.clipboard else { return vec![] };
        let mut items = history.search("", ClipFilter::All);
        items.retain(|i| i.kind == ClipKind::Text);
        items.sort_by_key(|i| std::cmp::Reverse(i.created_at));
        items.into_iter().take(10).map(|i| i.text).collect()
    }

    fn emoji_rows(&self, query: &str) -> Vec<Row> {
        let engine = lock(&self.0.engine);
        let found = |hits: Vec<Hit>, section: &str| -> Vec<Row> {
            hits.into_iter()
                .filter_map(|h| match h {
                    Hit::Emoji { glyph, name } => Some(emoji_row(&glyph, &name, section)),
                    _ => None,
                })
                .collect()
        };
        if !query.trim().is_empty() {
            return found(engine.search_emoji(query, 200), "Results");
        }
        let mut rows = found(engine.search_emoji("", 20), "Frequently Used");
        rows.extend(engine.emoji().all().map(|e| emoji_row(&e.glyph, &e.name, e.category)));
        rows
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

    fn used(&self, app: &AppHandle, query: &str, id: &str) {
        let mut engine = lock(&self.0.engine);
        engine.record_use(query, id, now());
        if let Err(e) = save(&self.0.memory_path, engine.memory().as_bytes()) {
            app.state::<App>().log.write(format!("usage not saved: {e}"));
        }
    }

    fn command(&self, app: &AppHandle, name: &str) -> Result<Outcome, String> {
        let state = app.state::<App>();
        match name {
            "clipboard" | "emoji" => Ok(Outcome::View(name.into())),
            "settings" => open_file(&state.settings_path),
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

fn command_items(features: &[(String, niwcast_feature::Command)]) -> Vec<Item> {
    let item = |id: &str, title: &str, keywords: Vec<String>| Item {
        id: id.into(),
        title: title.into(),
        keywords,
        priority: 3,
        ..Item::default()
    };
    let own = COMMANDS.iter().map(|c| item(c.id, c.title, c.keywords.iter().map(|k| k.to_string()).collect()));
    let added = features.iter().map(|(id, c)| item(id, &c.title, c.keywords.clone()));
    own.chain(added).collect()
}

/// Every command a hotkey can be given to: id, title and suggested keys.
pub fn commands(features: &Features) -> Vec<(String, String, Option<String>)> {
    let own = COMMANDS.iter().map(|c| (c.id.to_string(), c.title.to_string(), None));
    own.chain(features.commands().into_iter().map(|(id, c)| (id, c.title, c.suggested_hotkey))).collect()
}

fn feature_row(id: &str, c: &niwcast_feature::Command, section: &str) -> Row {
    Row { subtitle: c.subtitle.clone(), symbol: c.symbol.clone(), ..command_row(id, &c.title, section) }
}

fn command_row(id: &str, title: &str, section: &str) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        accessory: "Command".into(),
        section: section.into(),
        symbol: symbol(id).into(),
        actions: vec![act("open")],
        ..Row::default()
    }
}

fn emoji_row(glyph: &str, name: &str, section: &str) -> Row {
    Row {
        id: format!("emoji:{glyph}"),
        title: name.into(),
        section: section.into(),
        symbol: glyph.into(),
        actions: vec![act("paste"), act("copy")],
        ..Row::default()
    }
}

fn clip_row(item: ClipItem, now: u64) -> Row {
    let pinned = item.pinned_at.is_some();
    let text = item.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (title, symbol) = match item.kind {
        ClipKind::Image => (item.size.map_or("Image".into(), |(w, h)| format!("Image ({w} × {h})")), "image"),
        ClipKind::File => (text, "folder"),
        ClipKind::Text => (text, "text"),
    };
    Row {
        id: format!("clip:{}", item.id),
        title: title.chars().take(160).collect(),
        accessory: age(now.saturating_sub(item.created_at)),
        section: if pinned { "Pinned" } else { "Recent" }.into(),
        has_icon: item.kind == ClipKind::Image,
        symbol: symbol.into(),
        actions: vec![act("paste"), act("copy"), if pinned { act("unpin") } else { act("pin") }, act("delete")],
        ..Row::default()
    }
}

fn age(ms: u64) -> String {
    match ms / 60_000 {
        0 => "Just now".into(),
        m @ 1..=59 => format!("{m} min ago"),
        m @ 60..=1439 => format!("{} h ago", m / 60),
        m => format!("{} d ago", m / 1440),
    }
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
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(age(59_000), "Just now");
        assert_eq!(age(3 * 3_600_000), "3 h ago");
    }
}
