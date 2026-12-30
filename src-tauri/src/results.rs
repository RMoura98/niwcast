//! Turns what was typed into rows, and runs the row that was picked.
use crate::{log::Log, panel, settings::Settings, App};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use niwcast_core::{emoji, quicklinks::Quicklink, Engine, Hit, Item};
use niwcast_windows::{self as windows, AppKind, ClipFilter, ClipItem, ClipKind, ClipboardHistory, ClipboardWatcher};
use serde::Serialize;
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
const ICON_SIZE: u32 = 48;
/// A copied picture larger than this keeps its drawing instead of a preview.
const PREVIEW_BYTES: usize = 3 * 1024 * 1024;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    /// Key caps, such as `["Ctrl", "Enter"]`.
    pub keys: &'static [&'static str],
}

const fn action(id: &'static str, label: &'static str, keys: &'static [&'static str]) -> Action {
    Action { id, label, keys }
}

const OPEN: Action = action("open", "Open", &["Enter"]);
const LAUNCH: Action = action("open", "Open Application", &["Enter"]);
const ADMIN: Action = action("admin", "Run as Administrator", &["Ctrl", "Shift", "Enter"]);
const COPY_PATH: Action = action("copy-path", "Copy Path", &["Ctrl", "Shift", "C"]);
const COPY_ANSWER: Action = action("copy", "Copy Answer", &["Enter"]);
const PASTE: Action = action("paste", "Paste to Active App", &["Enter"]);
const COPY: Action = action("copy", "Copy to Clipboard", &["Ctrl", "Enter"]);
const PIN: Action = action("pin", "Pin Entry", &["Ctrl", "Shift", "P"]);
const UNPIN: Action = action("pin", "Unpin Entry", &["Ctrl", "Shift", "P"]);
const DELETE: Action = action("delete", "Delete Entry", &["Ctrl", "Shift", "X"]);

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub accessory: String,
    pub section: String,
    /// The panel asks for the picture with `icon`, once per id.
    pub has_icon: bool,
    /// A drawing the panel ships, or an emoji.
    pub symbol: String,
    /// `[start, end)` in UTF-16 units.
    pub highlights: Vec<(usize, usize)>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Outcome {
    Close,
    View(String),
    Fill(String),
    Refresh,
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
    clipboard: Option<ClipboardHistory>,
    /// Recording stops when this is dropped.
    _watcher: Option<ClipboardWatcher>,
    /// The window to paste into.
    before: AtomicIsize,
    usage_path: PathBuf,
    quicklinks_path: PathBuf,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Results {
    pub fn start(app: &AppHandle, settings: &Settings, log: &Log, problems: &mut Vec<String>) -> Self {
        let dir = app.path().app_local_data_dir().unwrap_or_default();
        let config = app.path().app_config_dir().unwrap_or_default();
        let usage_path = dir.join("usage.json");
        let quicklinks_path = config.join("quicklinks.json");

        let mut engine = Engine::default();
        if let Some(usage) = fs::read(&usage_path).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            engine.usage = usage;
        }
        if let Err(e) = load_quicklinks(&mut engine, &quicklinks_path) {
            log.write(format!("quicklinks: {e}"));
            problems.push(format!("Quicklinks: {e}"));
        }
        engine.set_items(command_items());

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
            clipboard,
            _watcher: watcher,
            before: AtomicIsize::new(0),
            usage_path,
            quicklinks_path,
        }))
    }

    /// Call just before the panel takes focus.
    pub fn opening(&self, app: &AppHandle) {
        self.0.before.store(windows::focused_window(), Ordering::SeqCst);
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
            let found = windows::installed_apps();
            let store = found.iter().filter(|a| a.kind == AppKind::Store).count();
            let mut items = command_items();
            items.extend(found.iter().map(|a| {
                Item::new(format!("app:{}", a.id), &a.name).keywords(a.keywords.iter().map(String::as_str))
            }));
            let count = found.len();
            *shared.apps.write().unwrap_or_else(|e| e.into_inner()) =
                found.into_iter().map(|a| (format!("app:{}", a.id), a)).collect();
            lock(&shared.engine).set_items(items);
            app.state::<App>()
                .log
                .write(format!("apps found={count} store={store} ms={}", start.elapsed().as_millis()));
            let _ = app.emit("results-changed", "root");
        });
    }

    pub fn search(&self, view: &str, query: &str) -> Vec<Row> {
        match view {
            "clipboard" => self.clipboard_rows(query),
            "emoji" => emoji_rows(query),
            _ => self.root_rows(query),
        }
    }

    fn root_rows(&self, query: &str) -> Vec<Row> {
        let blank = query.trim().is_empty();
        let hits = lock(&self.0.engine).query(query, now(), RESULTS);
        // Only quicklinks means nothing matched, or a keyword such as `g` was used.
        let only_links = hits.iter().all(|h| matches!(h, Hit::Quicklink { .. }));
        let mut rows: Vec<Row> = hits.into_iter().filter_map(|h| self.row(h, only_links)).collect();
        if blank {
            rows.retain(|r| r.id.starts_with("app:"));
            rows.truncate(SUGGESTIONS);
            rows.iter_mut().for_each(|r| r.section = "Suggestions".into());
            rows.extend(COMMANDS.iter().map(|c| command_row(c.id, c.title, "Commands")));
        }
        rows
    }

    fn row(&self, hit: Hit, only_links: bool) -> Option<Row> {
        Some(match hit {
            Hit::Calculation { expression, display, copy, .. } => Row {
                id: format!("calc:{copy}"),
                title: display,
                subtitle: expression,
                section: "Calculator".into(),
                actions: vec![COPY_ANSWER],
                ..Row::default()
            },
            Hit::Item { id, title, highlights, .. } if id.starts_with("cmd:") => {
                Row { highlights: spans(highlights), ..command_row(&id, &title, "Results") }
            }
            Hit::Item { id, title, highlights, .. } => {
                let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
                let app = apps.get(&id)?;
                let mut actions = vec![LAUNCH];
                if app.kind == AppKind::Desktop {
                    actions.push(ADMIN);
                }
                if app.path.is_some() {
                    actions.push(COPY_PATH);
                }
                Row {
                    subtitle: app.subtitle.clone().unwrap_or_default(),
                    accessory: "Application".into(),
                    section: "Results".into(),
                    has_icon: true,
                    symbol: "app".into(),
                    highlights: spans(highlights),
                    actions,
                    id,
                    title,
                }
            }
            Hit::Quicklink { id, title, url, .. } => Row {
                id: format!("link:{id}"),
                title,
                subtitle: url.as_deref().map(host).unwrap_or_default(),
                accessory: "Quicklink".into(),
                section: if only_links { "Quicklinks" } else { "Results" }.into(),
                symbol: "link".into(),
                actions: vec![OPEN],
                ..Row::default()
            },
            Hit::Emoji { char, name, .. } => emoji_row(&char, &name, "Emoji"),
        })
    }

    fn clipboard_rows(&self, query: &str) -> Vec<Row> {
        let Some(history) = &self.0.clipboard else { return vec![] };
        let now = now() as u64 * 1000;
        history.search(query, ClipFilter::All).into_iter().take(200).map(|item| clip_row(item, now)).collect()
    }

    /// A data URL for the row's picture. Slow, so the panel asks for each visible row on its own.
    pub fn icon(&self, id: &str) -> Option<String> {
        let png = if let Some(clip) = id.strip_prefix("clip:") {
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
            ("link", _) => {
                let mut engine = lock(&self.0.engine);
                let url = engine.query(query, now(), RESULTS).into_iter().find_map(|h| match h {
                    Hit::Quicklink { id, url, .. } if id == rest => Some(url),
                    _ => None,
                });
                let keyword = engine.quicklinks().iter().find(|l| l.id == rest).map(|l| l.keyword.clone());
                drop(engine);
                match url.ok_or("That quicklink is no longer available.")? {
                    Some(url) => {
                        windows::open_url(&url)?;
                        self.used(app, query, rest);
                        Ok(Outcome::Close)
                    }
                    None => Ok(Outcome::Fill(format!("{} ", keyword.unwrap_or_default()))),
                }
            }
            ("calc", _) => windows::set_clipboard_text(rest).map(|_| Outcome::Close),
            ("emoji", "copy") => windows::set_clipboard_text(rest).map(|_| Outcome::Close),
            ("emoji", _) => {
                windows::set_clipboard_text(rest)?;
                self.paste(app)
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
        let saved = serde_json::to_vec(&engine.usage).map_err(|e| e.to_string());
        if let Err(e) = saved.and_then(|json| save(&self.0.usage_path, &json)) {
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

fn command_items() -> Vec<Item> {
    COMMANDS.iter().map(|c| Item::new(c.id, c.title).keywords(c.keywords.iter().copied())).collect()
}

fn command_row(id: &str, title: &str, section: &str) -> Row {
    Row {
        id: id.into(),
        title: title.into(),
        accessory: "Command".into(),
        section: section.into(),
        symbol: symbol(id).into(),
        actions: vec![OPEN],
        ..Row::default()
    }
}

fn emoji_row(char: &str, name: &str, section: &str) -> Row {
    Row {
        id: format!("emoji:{char}"),
        title: name.into(),
        section: section.into(),
        symbol: char.into(),
        actions: vec![PASTE, COPY],
        ..Row::default()
    }
}

fn emoji_rows(query: &str) -> Vec<Row> {
    let blank = query.trim().is_empty();
    emoji::search(query, if blank { usize::MAX } else { 200 })
        .into_iter()
        .map(|e| emoji_row(&e.char, &e.name, if blank { &e.group } else { "Results" }))
        .collect()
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
        actions: vec![PASTE, COPY, if pinned { UNPIN } else { PIN }, DELETE],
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

fn host(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or_default().trim_start_matches("www.").into()
}

fn spans<T: Into<(usize, usize)>>(spans: Vec<T>) -> Vec<(usize, usize)> {
    spans.into_iter().map(Into::into).collect()
}

/// Writes beside the file and swaps it in, so a crash cannot leave half a file.
fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(&part, bytes))
        .and_then(|_| fs::rename(&part, path))
        .map_err(|e| e.to_string())
}

fn load_quicklinks(engine: &mut Engine, path: &Path) -> Result<(), String> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let links: Vec<Quicklink> =
                serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
            engine.set_quicklinks(links).map_err(|e| e.to_string())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let json = serde_json::to_vec_pretty(engine.quicklinks()).map_err(|e| e.to_string())?;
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
        assert_eq!(host("https://www.google.com/search?q=a"), "google.com");
        assert_eq!(host("https://example.org"), "example.org");
    }
}
