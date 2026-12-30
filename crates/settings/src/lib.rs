//! Settings, shortcuts, aliases, onboarding, backup, folder sync, Raycast import, links and updates.
//! See README.md. `create` gives the app a [`Settings`], which is also the `Feature`.
pub mod backup;
mod calls;
pub mod chord;
mod library;
pub mod links;
pub mod prefs;
pub mod raycast;
pub mod shell;
pub mod sync;
pub mod system;
pub mod tap;
pub mod updates;
#[cfg(windows)]
pub mod win;

use chord::Binding;
use links::Link;
use niwcast_feature::{json, Command, Feature, HostRef, Outcome, Result, Value, Window};
use prefs::{Local, Prefs};
use shell::ShellRef;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard, Weak,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use system::{Plan, System};

/// The command key of the panel itself. Its shortcut is the app's own `general.hotkey`.
pub const PANEL: &str = "niwcast:panel";
const SYNC_EVERY: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
/// If the settings window disappears while recording, shortcuts come back by themselves.
const RECORDING_LIMIT: Duration = Duration::from_secs(30);

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Clone it freely: every clone is the same settings.
#[derive(Clone)]
pub struct Settings(Arc<Inner>);

pub(crate) struct Inner {
    host: HostRef,
    shell: ShellRef,
    system: Arc<dyn System>,
    prefs: Mutex<Prefs>,
    local: Mutex<Local>,
    /// One change at a time, so two never save over each other.
    changing: Mutex<()>,
    plan: Mutex<Plan>,
    /// Command key to why its shortcut doesn't work.
    failures: Mutex<BTreeMap<String, String>>,
    recording: AtomicU64,
    page: Mutex<Page>,
    sync: Mutex<SyncState>,
    /// Holds off a second sync while one runs.
    syncing: Mutex<()>,
    wake: Condvar,
    tick: Mutex<Tick>,
    /// `None` while there is no public place for releases.
    source: Option<updates::Source>,
    update: Mutex<Update>,
    update_turn: AtomicU64,
}

/// Tinycast's `UpdateCoordinator.Stage`.
#[derive(Clone, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase", tag = "stage")]
pub(crate) enum Update {
    #[default]
    Idle,
    Checking,
    /// The newest version is this one.
    Newest,
    Available { version: String, #[serde(skip)] release: updates::Release },
    Downloading { version: String, received: u64, total: u64, #[serde(skip)] turn: u64, #[serde(skip)] release: updates::Release },
    /// Downloaded and checked. Installing it restarts Niwcast.
    Ready { version: String, #[serde(skip)] setup: PathBuf },
    Failed { message: String },
}

/// What the open pages work on. Paths stay here, so a page never names a file.
#[derive(Default)]
struct Page {
    tab: Option<String>,
    backup: Option<PathBuf>,
    raycast: Option<PathBuf>,
    link: Option<PendingLink>,
    links_seen: u64,
}

#[derive(Clone)]
struct PendingLink {
    id: u64,
    key: String,
    text: String,
}

#[derive(Default)]
struct SyncState {
    last: Option<u64>,
    outcome: sync::Outcome,
    error: Option<String>,
}

#[derive(Default)]
struct Tick {
    asked: bool,
    stopped: bool,
}

pub fn create(host: HostRef, shell: ShellRef) -> Result<Settings> {
    #[cfg(windows)]
    let system = Arc::new(win::Native::new());
    #[cfg(not(windows))]
    let system = Arc::new(system::Native::new());
    create_with(host, shell, system, updates::Source::official())
}

/// For tests and the preview, which bring their own [`System`].
pub fn create_with(host: HostRef, shell: ShellRef, system: Arc<dyn System>, source: Option<updates::Source>) -> Result<Settings> {
    let prefs = Prefs::read(&host.settings());
    let local = prefs::load(&host.data_dir().join("local.json"));
    let inner = Arc::new(Inner {
        host,
        shell,
        system,
        prefs: Mutex::new(prefs),
        local: Mutex::new(local),
        changing: Mutex::default(),
        plan: Mutex::default(),
        failures: Mutex::default(),
        recording: AtomicU64::new(0),
        page: Mutex::default(),
        sync: Mutex::default(),
        syncing: Mutex::default(),
        wake: Condvar::new(),
        tick: Mutex::default(),
        source,
        update: Mutex::default(),
        update_turn: AtomicU64::new(0),
    });
    let weak = Arc::downgrade(&inner);
    inner.system.start(Box::new(move |command| {
        if let Some(inner) = weak.upgrade() {
            inner.shortcut(command);
        }
    }))?;
    let weak = Arc::downgrade(&inner);
    std::thread::Builder::new().name("niwcast-sync".into()).spawn(move || sync_loop(weak)).map_err(|e| e.to_string())?;
    // A setup file from an earlier update.
    let _ = std::fs::remove_dir_all(inner.updates_folder());
    Ok(Settings(inner))
}

fn sync_loop(weak: Weak<Inner>) {
    let mut checked: Option<std::time::Instant> = None;
    loop {
        let Some(inner) = weak.upgrade() else { return };
        let tick = lock(&inner.tick);
        // Wakes every so often to notice that the app has gone.
        let (mut tick, _) = inner
            .wake
            .wait_timeout_while(tick, SYNC_EVERY, |t| !t.asked && !t.stopped)
            .unwrap_or_else(|e| e.into_inner());
        if tick.stopped {
            return;
        }
        tick.asked = false;
        drop(tick);
        if lock(&inner.local).sync.enabled {
            inner.sync_now();
        }
        if checked.is_none_or(|at| at.elapsed() > CHECK_EVERY) && inner.source.is_some() && lock(&inner.prefs).checks_for_updates {
            checked = Some(std::time::Instant::now());
            inner.check_updates(true);
        }
    }
}

impl Settings {
    /// Call once every feature is in place: it turns the shortcuts on and shows the welcome guide the first time.
    pub fn started(&self) {
        self.0.apply();
        if let Err(e) = self.0.system.register_links() {
            self.0.host.log(&format!("links: {e}"));
        }
        if !lock(&self.0.local).onboarded {
            self.0.show_welcome();
        }
        self.0.ask_for_sync();
    }

    /// Call when commands, installed apps or the app's own settings changed.
    pub fn refresh(&self) {
        self.0.apply();
        self.0.host.emit("changed", json!({}));
    }

    /// The other name the person gave a command.
    pub fn alias(&self, command: &str) -> Option<String> {
        lock(&self.0.prefs).aliases.get(command).cloned()
    }

    /// Whether to leave a command out of search.
    pub fn is_hidden(&self, command: &str) -> bool {
        lock(&self.0.prefs).hidden.contains(command)
    }

    /// Key caps for a command's row, such as `["Ctrl", "Alt", "N"]`.
    pub fn shortcut(&self, command: &str) -> Option<Vec<String>> {
        let prefs = lock(&self.0.prefs).clone();
        let text = if command == PANEL { self.0.panel_shortcut() } else { prefs.shortcuts.get(command).cloned() };
        Some(Binding::parse(&text?, prefs.hyper_mods()).ok()?.caps(prefs.hyper().map(|h| h.mods)))
    }

    /// Shortcuts that don't work, as sentences for the panel.
    pub fn problems(&self) -> Vec<String> {
        lock(&self.0.failures).values().cloned().collect()
    }

    /// The language the person chose, such as `de`, or `system`. `ui/language.js` turns the app's English into it.
    pub fn language(&self) -> String {
        self.0.language()
    }

    /// A newer version that is waiting to be installed, for a hint in the panel.
    pub fn update(&self) -> Option<String> {
        match &*lock(&self.0.update) {
            Update::Available { version, .. } | Update::Ready { version, .. } => Some(version.clone()),
            _ => None,
        }
    }

    /// The command is gone for good, such as a deleted quicklink, so its hotkey and alias go too.
    pub fn forget(&self, command: &str) {
        let known = |p: &Prefs| p.shortcuts.contains_key(command) || p.aliases.contains_key(command) || p.hidden.contains(command);
        if !known(&lock(&self.0.prefs)) {
            return;
        }
        let _one = lock(&self.0.changing);
        let done = self.0.change_prefs(|p| {
            p.shortcuts.remove(command);
            p.aliases.remove(command);
            p.hidden.remove(command);
        });
        if let Err(e) = done {
            self.0.host.log(&format!("a deleted command keeps its shortcut: {e}"));
        }
    }

    /// Opens Settings on a page, such as `general` or `backup`.
    pub fn show(&self, tab: &str) {
        self.0.show_settings(tab);
    }

    /// A `niwcast://` address, from the program's arguments or from a second launch. May block: not on the UI thread.
    pub fn open_link(&self, address: &str) {
        self.0.open_link(address);
    }

    pub fn copy_link(&self, command: &str) -> Result {
        let link = links::url_for(command).ok_or("That command can't be opened from a link.")?;
        self.0.host.copy_text(&link)
    }
}

impl Inner {
    fn shortcut(&self, command: &str) {
        if command == PANEL {
            return self.shell.toggle_panel();
        }
        if let Err(e) = self.shell.run(command, "") {
            self.host.toast(&e);
        }
    }

    fn general(&self) -> Option<shell::Area> {
        self.shell.areas().into_iter().find(|a| a.id == "general")
    }

    fn panel_shortcut(&self) -> Option<String> {
        self.general()?.settings["hotkey"].as_str().filter(|t| !t.trim().is_empty()).map(String::from)
    }

    /// Every shortcut, the panel's included.
    fn all_shortcuts(&self) -> BTreeMap<String, String> {
        let mut all = lock(&self.prefs).shortcuts.clone();
        all.remove(PANEL);
        all.extend(self.panel_shortcut().map(|text| (PANEL.to_string(), text)));
        all
    }

    /// The command's title, or `None` when nothing provides it now.
    fn title(&self, command: &str) -> Option<String> {
        if command == PANEL {
            return Some("Show Launcher".into());
        }
        let (area, id) = command.split_once(':')?;
        if area == "app" {
            return self.shell.apps().into_iter().find(|a| a.id == id).map(|a| a.name);
        }
        if area == AREA {
            return commands().into_iter().find(|c| c.id == id).map(|c| c.title);
        }
        let area = self.shell.areas().into_iter().find(|a| a.id == area)?;
        area.commands.into_iter().find(|c| c.id == id).map(|c| c.title)
    }

    /// Listens for what should be listened for now. A shortcut whose feature is off is let go,
    /// so the keys reach other programs.
    fn apply(&self) {
        let prefs = lock(&self.prefs).clone();
        let known: std::collections::BTreeSet<String> = self
            .shell
            .areas()
            .iter()
            .flat_map(|a| a.commands.iter().map(|c| format!("{}:{}", a.id, c.id)))
            .chain(commands().iter().map(|c| format!("{AREA}:{}", c.id)))
            .collect();
        let mut failures = BTreeMap::new();
        let mut bindings: Vec<(String, Binding)> = Vec::new();
        // The panel first, so it wins if a hand edit gives two commands the same keys.
        let mut all: Vec<(String, String)> = self.all_shortcuts().into_iter().collect();
        all.sort_by_key(|(command, _)| command != PANEL);
        for (command, text) in all {
            if command != PANEL && !command.starts_with("app:") && !known.contains(&command) {
                continue;
            }
            match Binding::parse(&text, prefs.hyper_mods()) {
                Err(e) => drop(failures.insert(command, e)),
                Ok(binding) => match bindings.iter().find(|(_, b)| b.overlaps(&binding)) {
                    Some((owner, _)) => {
                        let owner = self.title(owner).unwrap_or_else(|| owner.clone());
                        failures.insert(command, format!("{binding} is already used by {owner}."));
                    }
                    None => bindings.push((command, binding)),
                },
            }
        }
        let plan = Plan { bindings, hyper: prefs.hyper() };
        let mut current = lock(&self.plan);
        let retry = lock(&self.failures).iter().any(|(c, _)| plan.bindings.iter().any(|(b, _)| b == c));
        if *current != plan || retry {
            for command in self.system.apply(plan.clone()) {
                if let Some((_, binding)) = plan.bindings.iter().find(|(c, _)| *c == command) {
                    let what = self.title(&command).unwrap_or_else(|| "a command".into());
                    let why = format!("{binding} is held by another program, so it can't open {what}. Choose another shortcut.");
                    failures.insert(command, why);
                }
            }
            self.host.log(&format!("shortcuts: {} set, {} not working", plan.bindings.len(), failures.len()));
            *current = plan;
        }
        *lock(&self.failures) = failures;
    }

    fn change_prefs(&self, change: impl FnOnce(&mut Prefs)) -> Result {
        let mut next = lock(&self.prefs).clone();
        change(&mut next);
        let value = serde_json::to_value(&next).map_err(|e| e.to_string())?;
        // Not holding a lock: the app answers with `settings_changed`, which takes it.
        self.host.save_settings(value)?;
        self.set_prefs(next);
        Ok(())
    }

    fn set_prefs(&self, next: Prefs) {
        let before = std::mem::replace(&mut *lock(&self.prefs), next.clone());
        self.apply();
        if before.aliases != next.aliases || before.hidden != next.hidden {
            self.shell.search_changed();
        }
        if before != next {
            self.host.emit("changed", json!({}));
        }
    }

    fn change_local(&self, change: impl FnOnce(&mut Local)) -> Result {
        let mut local = lock(&self.local);
        let mut next = local.clone();
        change(&mut next);
        prefs::save(&self.host.data_dir().join("local.json"), &next)?;
        *local = next;
        Ok(())
    }

    /// The command that already uses these keys.
    fn owner(&self, binding: &Binding, except: &str) -> Option<String> {
        let mods = lock(&self.prefs).hyper_mods();
        self.all_shortcuts()
            .into_iter()
            .filter(|(command, _)| command != except)
            .find(|(_, text)| Binding::parse(text, mods).is_ok_and(|b| b.overlaps(binding)))
            .map(|(command, _)| command)
    }

    /// Saves a shortcut after checking it. It doesn't try whether another program holds the keys.
    fn store_shortcut(&self, command: &str, text: Option<&str>) -> Result {
        let mods = lock(&self.prefs).hyper_mods();
        let binding = text.map(|t| Binding::parse(t, mods)).transpose()?;
        if let Some(binding) = &binding {
            if let Some(owner) = self.owner(binding, command) {
                let owner = self.title(&owner).unwrap_or_else(|| "a command that isn't available now".into());
                return Err(format!("{binding} is already used by {owner}."));
            }
        }
        let text = binding.map(|b| b.to_string());
        if command == PANEL {
            let mut general = self.general().ok_or("The app's settings aren't available.")?.settings;
            general["hotkey"] = json!(text.unwrap_or_default());
            self.shell.save_settings("general", general)?;
            self.apply();
            return Ok(());
        }
        self.change_prefs(|p| match text {
            Some(text) => drop(p.shortcuts.insert(command.into(), text)),
            None => drop(p.shortcuts.remove(command)),
        })
    }

    fn show_settings(&self, tab: &str) {
        lock(&self.page).tab = Some(tab.into());
        let window = Window {
            name: "settings".into(),
            page: "settings.html".into(),
            title: "Niwcast Settings".into(),
            width: 900.0,
            height: 700.0,
            decorations: true,
            ..Window::default()
        };
        self.host.hide_panel();
        match self.host.open_window(window) {
            // Already open: tell it. A new window asks for its tab when it has loaded.
            Ok(()) => self.host.emit("show", json!({ "tab": tab })),
            Err(e) => self.host.toast(&e),
        }
    }

    fn show_welcome(&self) {
        let window = Window {
            name: "welcome".into(),
            page: "welcome.html".into(),
            title: "Welcome to Niwcast".into(),
            width: 750.0,
            height: 500.0,
            resizable: false,
            decorations: true,
            ..Window::default()
        };
        if let Err(e) = self.host.open_window(window) {
            self.host.log(&format!("welcome: {e}"));
        }
    }

    fn open_link(&self, address: &str) {
        match links::parse(address) {
            None => self.host.toast("Niwcast doesn't know that link."),
            Some(Link::Panel(text)) => self.shell.show_panel(&text),
            Some(Link::Settings(tab)) => self.show_settings(&tab),
            Some(Link::Command { key, text }) => {
                if links::may_never_run(&key) || self.title(&key).is_none() {
                    return self.host.toast("Niwcast doesn't know that link.");
                }
                if lock(&self.local).allowed_links.contains(&links::consent_key(&key, &text)) {
                    return self.run_link(&key, &text);
                }
                {
                    // The newest link takes over. An answer names the link it is for, so a late click can't hit this one.
                    let mut page = lock(&self.page);
                    page.links_seen += 1;
                    page.link = Some(PendingLink { id: page.links_seen, key, text });
                }
                let window = Window {
                    name: "link".into(),
                    page: "link.html".into(),
                    title: "Open a link in Niwcast".into(),
                    width: 440.0,
                    height: 250.0,
                    resizable: false,
                    always_on_top: true,
                    decorations: true,
                    ..Window::default()
                };
                match self.host.open_window(window) {
                    Ok(()) => self.host.emit("link", json!({})),
                    Err(e) => {
                        lock(&self.page).link = None;
                        self.host.toast(&e);
                    }
                }
            }
        }
    }

    fn run_link(&self, key: &str, text: &str) {
        if let Err(e) = self.shell.run(key, text) {
            self.host.toast(&e);
        }
    }

    /// Pauses every shortcut while one is being recorded.
    fn record(self: &Arc<Self>, on: bool) {
        let turn = self.recording.fetch_add(1, Ordering::SeqCst) + 1;
        self.system.pause(on);
        if on {
            let weak = Arc::downgrade(self);
            std::thread::spawn(move || {
                std::thread::sleep(RECORDING_LIMIT);
                if let Some(inner) = weak.upgrade().filter(|i| i.recording.load(Ordering::SeqCst) == turn) {
                    inner.system.pause(false);
                }
            });
        }
    }

    pub(crate) fn language(&self) -> String {
        let language = lock(&self.prefs).language.clone();
        if language == "system" || prefs::LANGUAGES.contains(&language.as_str()) { language } else { "en".into() }
    }

    fn updates_folder(&self) -> PathBuf {
        self.host.data_dir().join("update")
    }

    fn set_update(&self, next: Update) {
        *lock(&self.update) = next;
        self.host.emit("changed", json!({}));
    }

    /// Looks for a newer version. `quietly` is the daily look, which says nothing unless there is one.
    pub(crate) fn check_updates(&self, quietly: bool) {
        let Some(source) = &self.source else { return };
        let before = {
            let mut update = lock(&self.update);
            if matches!(*update, Update::Checking | Update::Downloading { .. } | Update::Ready { .. }) {
                return;
            }
            std::mem::replace(&mut *update, Update::Checking)
        };
        self.host.emit("changed", json!({}));
        let next = match updates::check(source, env!("CARGO_PKG_VERSION")) {
            Ok(Some(release)) => {
                let version = release.version.to_string();
                if quietly && !matches!(&before, Update::Available { version: v, .. } if *v == version) {
                    self.host.toast(&format!("Niwcast {version} is available"));
                }
                Update::Available { version, release }
            }
            Ok(None) => Update::Newest,
            Err(_) if quietly => before,
            Err(message) => Update::Failed { message },
        };
        self.set_update(next);
    }

    pub(crate) fn download_update(self: &Arc<Self>) -> Result {
        let source = self.source.clone().ok_or(NO_UPDATES)?;
        if !self.system.is_installed() {
            return Err("This copy wasn't installed with the setup file, so it can't update itself.".into());
        }
        let turn = self.update_turn.fetch_add(1, Ordering::SeqCst);
        let release = {
            let mut update = lock(&self.update);
            let Update::Available { version, release } = update.clone() else { return Err("Check for updates first.".into()) };
            *update = Update::Downloading { version, received: 0, total: release.size, turn, release: release.clone() };
            release
        };
        self.host.emit("changed", json!({}));
        let inner = self.clone();
        let work = move || {
            let version = release.version.to_string();
            let mut told = std::time::Instant::now();
            let result = updates::download(&source, &release, &inner.updates_folder().join(turn.to_string()), |received, total| {
                {
                    let mut update = lock(&inner.update);
                    // Cancelling puts it back to `Available`, and trying again has a turn of its own.
                    let Update::Downloading { received: r, total: t, turn: now, .. } = &mut *update else { return false };
                    if *now != turn {
                        return false;
                    }
                    (*r, *t) = (received, total);
                }
                if told.elapsed() > Duration::from_millis(250) {
                    told = std::time::Instant::now();
                    inner.host.emit("changed", json!({}));
                }
                true
            });
            match result {
                Ok(setup) => inner.set_update(Update::Ready { version, setup }),
                Err(e) if e == updates::CANCELLED => {}
                Err(message) => inner.set_update(Update::Failed { message }),
            }
        };
        std::thread::Builder::new().name("niwcast-update".into()).spawn(work).map(drop).map_err(|e| e.to_string())
    }

    pub(crate) fn cancel_update(&self) {
        let next = match &*lock(&self.update) {
            Update::Downloading { version, release, .. } => Update::Available { version: version.clone(), release: release.clone() },
            _ => return,
        };
        self.set_update(next);
    }

    /// The setup file closes Niwcast itself; asking it to quit first lets every feature save.
    pub(crate) fn install_update(&self) -> Result {
        let Update::Ready { setup, .. } = lock(&self.update).clone() else { return Err("Download the update first.".into()) };
        self.system.run_setup(&setup)?;
        self.host.log("update: setup started");
        let _ = self.shell.run("niwcast:quit", "");
        Ok(())
    }

    fn ask_for_sync(&self) {
        lock(&self.tick).asked = true;
        self.wake.notify_all();
    }

    fn sync_now(&self) {
        let _one = lock(&self.syncing);
        let choice = lock(&self.local).sync.clone();
        let chosen = self.synced_sources(&choice);
        let sync = self.syncer(&choice);
        let result = sync.run(&chosen);
        let mut state = lock(&self.sync);
        match result {
            Ok(outcome) => {
                if outcome.sent + outcome.received > 0 || !outcome.problems.is_empty() {
                    let (sent, received, problems) = (outcome.sent, outcome.received, outcome.problems.len());
                    self.host.log(&format!("sync: {sent} sent, {received} received, {problems} problems"));
                }
                state.last = Some(now_ms());
                state.error = None;
                state.outcome = outcome;
            }
            Err(e) => state.error = Some(e),
        }
        drop(state);
        self.host.emit("synced", json!({}));
    }

    fn syncer(&self, choice: &prefs::SyncChoice) -> sync::Sync<'_> {
        sync::Sync {
            store: self,
            root: PathBuf::from(&choice.folder),
            local: self.host.data_dir(),
            device_name: self.system.device_name(),
            now: now_ms(),
        }
    }
}

pub(crate) const AREA: &str = "settings";
pub(crate) const NO_UPDATES: &str = "Updates aren't set up yet, because Niwcast has no published versions.";

fn commands() -> Vec<Command> {
    let words = |c: Command, w: &[&str]| c.keywords(w.iter().copied());
    vec![
        words(Command::new("open", "Settings", "settings"), &["preferences", "options", "hotkey", "shortcut", "niwcast"]),
        words(Command::new("about", "About Niwcast", "about"), &["version", "licence", "credits"]),
        words(Command::new("export", "Export Settings & Data", "file"), &["backup", "save"]),
        words(Command::new("import", "Import Settings & Data", "file"), &["backup", "restore"]),
        words(Command::new("raycast", "Import from Raycast", "file"), &["migrate", "rayconfig"]),
        words(Command::new("sync", "Sync Now", "refresh"), &["onedrive", "cloud"]),
        words(Command::new("updates", "Check for Updates", "refresh"), &["version", "upgrade"]),
        words(Command::new("welcome", "Show Welcome Guide", "star"), &["onboarding", "setup", "tour"]),
    ]
}

impl Feature for Settings {
    fn id(&self) -> &'static str {
        AREA
    }

    fn commands(&self) -> Vec<Command> {
        commands()
    }

    fn run(&self, id: &str, _action: &str, _query: &str) -> Result<Outcome> {
        match id {
            "open" => self.0.show_settings("general"),
            "about" => self.0.show_settings("about"),
            "updates" => {
                self.0.show_settings("about");
                self.0.check_updates(false);
            }
            "export" | "import" | "raycast" => self.0.show_settings("backup"),
            "welcome" => {
                self.0.host.hide_panel();
                self.0.show_welcome();
            }
            "sync" if lock(&self.0.local).sync.enabled => {
                self.0.ask_for_sync();
                self.0.host.toast("Syncing…");
            }
            "sync" => self.0.show_settings("sync"),
            _ => return Err("That command is gone.".into()),
        }
        Ok(Outcome::Close)
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.0.call(method, &args)
    }

    fn default_settings(&self) -> Value {
        prefs::defaults()
    }

    fn settings_changed(&self, settings: &Value) {
        self.0.set_prefs(Prefs::read(settings));
    }

    fn stop(&self) {
        lock(&self.0.tick).stopped = true;
        self.0.wake.notify_all();
        self.0.system.stop();
    }
}
