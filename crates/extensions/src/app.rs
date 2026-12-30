//! What is installed, what is running, and what the person decided.
//! Launching and background refresh follow Tinycast's `Service/ExtensionManager.swift` and
//! `Model/ExtensionRefreshPolicy.swift` (AGPL-3.0, commit c5328552^).

use crate::{
    engine::{Engine, Start},
    manifest::{self, Command, Manifest, Mode},
    net,
    node::{plain, Folders},
    permissions::{Choice, Permission},
    session::Session,
    storage::Storage,
    store::{self, Source, Tools},
    win,
};
use niwcast_feature::HostRef;
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc, Mutex, RwLock, Weak,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// A command without a view that the person started may run this long.
const FOREGROUND_LIMIT: Duration = Duration::from_secs(600);

#[derive(Debug)]
pub struct Installed {
    pub manifest: Manifest,
    pub folder: PathBuf,
}

/// A command and what it is started with.
#[derive(Clone, Debug)]
pub struct Launch {
    pub extension: Arc<Installed>,
    pub command: Command,
    pub arguments: Map<String, Value>,
    pub fallback: Option<String>,
    pub context: Option<Value>,
    pub background: bool,
}

impl Launch {
    /// The first required argument that has no value yet.
    fn blank(&self) -> Option<&manifest::Argument> {
        let empty = |a: &manifest::Argument| self.arguments.get(&a.name).is_none_or(|v| v.as_str().is_none_or(str::is_empty));
        self.command.arguments.iter().find(|a| a.required && empty(a))
    }

    /// Adds what `launchCommand` was given.
    pub fn with(mut self, options: &Value) -> Self {
        self.arguments = options["arguments"].as_object().cloned().unwrap_or_default();
        self.fallback = options["fallbackText"].as_str().map(String::from);
        self.context = options.get("context").filter(|c| c.is_object()).cloned();
        self
    }
}

pub struct App {
    pub host: HostRef,
    pub storage: Storage,
    me: Weak<App>,
    root: PathBuf,
    support: PathBuf,
    scratch: PathBuf,
    enabled: AtomicBool,
    installed: RwLock<Vec<Arc<Installed>>>,
    current: Mutex<Option<Arc<Session>>>,
    background: Mutex<Option<Arc<Session>>>,
    /// Waiting for preferences or arguments.
    setup: Mutex<Option<Launch>>,
    /// Refused until Niwcast restarts.
    denied: Mutex<HashSet<(String, Permission)>>,
    job: Mutex<Option<Job>>,
    /// The extension whose page to open next.
    details: Mutex<Option<String>>,
    next: AtomicU64,
    stopping: AtomicBool,
}

struct Job {
    title: String,
    message: String,
    cancel: Arc<AtomicBool>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Only what programs need to run. Keys and tokens people keep in variables stay out of reach.
const VARIABLES: [&str; 32] = [
    "ALLUSERSPROFILE", "APPDATA", "CommonProgramFiles", "CommonProgramFiles(x86)", "CommonProgramW6432", "COMPUTERNAME", "ComSpec",
    "HOMEDRIVE", "HOMEPATH", "LANG", "HOME", "LOCALAPPDATA", "NUMBER_OF_PROCESSORS", "OS", "PATH", "PATHEXT", "PROCESSOR_ARCHITECTURE",
    "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "PUBLIC", "SESSIONNAME", "SystemDrive", "SystemRoot", "USER",
    "USERDOMAIN", "USERNAME", "USERPROFILE", "windir", "SHELL", "TZ",
];

impl App {
    pub fn new(host: HostRef) -> Result<Arc<Self>, String> {
        let data = host.data_dir();
        let (root, support, scratch) = (data.join("installed"), data.join("support"), data.join("build"));
        for folder in [&root, &support] {
            fs::create_dir_all(folder).map_err(|e| format!("Couldn't make the extensions folder: {e}"))?;
        }
        // Left over from an install that was cut off.
        let _ = fs::remove_dir_all(&scratch);
        let app = Arc::new_cyclic(|me| Self {
            storage: Storage::new(data.join("data")),
            me: me.clone(),
            host,
            root,
            support,
            scratch,
            enabled: AtomicBool::new(false),
            installed: RwLock::default(),
            current: Mutex::default(),
            background: Mutex::default(),
            setup: Mutex::default(),
            denied: Mutex::default(),
            job: Mutex::default(),
            details: Mutex::default(),
            next: AtomicU64::new(1),
            stopping: AtomicBool::new(false),
        });
        app.scan();
        app.schedule();
        Ok(app)
    }

    fn myself(&self) -> Arc<Self> {
        self.me.upgrade().expect("the app outlives its calls")
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    pub fn settings_changed(&self, settings: &Value) {
        let on = settings["enabled"].as_bool().unwrap_or(false);
        if self.enabled.swap(on, Ordering::Relaxed) != on {
            if !on {
                self.stop_sessions();
            }
            self.host.commands_changed();
        }
    }

    fn stop_sessions(&self) {
        for slot in [&self.current, &self.background] {
            if let Some(session) = slot.lock().unwrap().take() {
                session.stop();
            }
        }
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        if let Some(job) = self.job.lock().unwrap().as_ref() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.stop_sessions();
    }

    // ── Installed ──

    fn scan(&self) {
        let folders = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let mut found: Vec<Arc<Installed>> = folders
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
            // A folder that can't be read is skipped, not a reason to lose the rest.
            .filter_map(|e| Some(Arc::new(Installed { manifest: Manifest::load(&e.path()).ok()?, folder: e.path() })))
            // The name is the key for data and permissions, so it must be the folder's.
            .filter(|i| i.folder.file_name().is_some_and(|n| n.to_string_lossy() == i.manifest.name))
            .collect();
        found.sort_by_key(|i| i.manifest.title.to_lowercase());
        *self.installed.write().unwrap() = found;
    }

    pub fn list(&self) -> Vec<Arc<Installed>> {
        self.installed.read().unwrap().clone()
    }
    fn get(&self, extension: &str) -> Result<Arc<Installed>, String> {
        let list = self.installed.read().unwrap();
        list.iter().find(|i| i.manifest.name == extension).cloned().ok_or_else(|| "That extension isn't installed.".into())
    }

    pub fn find(&self, extension: &str, command: &str) -> Result<Launch, String> {
        let extension = self.get(extension)?;
        let command = extension.manifest.command(command).ok_or("That command isn't part of the extension.")?.clone();
        Ok(Launch { extension, command, arguments: Map::new(), fallback: None, context: None, background: false })
    }

    pub fn shown(&self, extension: &str, command: &Command) -> bool {
        let stored = self.storage.get(extension, "shown", &command.name).and_then(|v| v.as_bool());
        command.mode != Mode::MenuBar && stored.unwrap_or(!command.disabled_by_default)
    }

    fn folders(&self, extension: &Installed) -> Folders {
        Folders { installed: extension.folder.clone(), support: self.support.join(&extension.manifest.name) }
    }

    // ── Preferences ──

    pub fn token_key(&self, extension: &str, provider: &str) -> String {
        format!("oauth.{extension}.{provider}")
    }

    /// Command preferences live under `command/name`, the extension's own under `name`.
    fn preference(&self, extension: &str, scope: &str, p: &manifest::Preference) -> Option<Value> {
        let key = if scope.is_empty() { p.name.clone() } else { format!("{scope}/{}", p.name) };
        if p.secret() {
            return self.host.secret(&format!("preference.{extension}.{key}")).map(Value::String);
        }
        self.storage.get(extension, "preferences", &key)
    }

    fn set_preference(&self, extension: &str, scope: &str, p: &manifest::Preference, value: Value) -> Result<(), String> {
        let key = if scope.is_empty() { p.name.clone() } else { format!("{scope}/{}", p.name) };
        let value = Some(value).filter(|v| v.is_string() || v.is_boolean() || v.is_number());
        if p.secret() {
            let value = value.as_ref().and_then(Value::as_str).filter(|v| !v.is_empty());
            return self.host.set_secret(&format!("preference.{extension}.{key}"), value);
        }
        self.storage.set(extension, "preferences", &key, value)
    }

    /// Every preference a command sees, its own last, with where it belongs.
    fn preferences<'a>(&self, extension: &'a Manifest, command: &'a Command) -> Vec<(&'a str, &'a manifest::Preference)> {
        let shared = extension.preferences.iter().map(|p| ("", p));
        shared.chain(command.preferences.iter().map(|p| (command.name.as_str(), p))).collect()
    }

    /// For the page: what to fill in. A stored password is only reported as set.
    fn fields(&self, extension: &str, list: &[(&str, &manifest::Preference)]) -> Vec<Value> {
        let field = |(scope, p): &(&str, &manifest::Preference)| {
            let stored = self.preference(extension, scope, p);
            let mut v = json!(p);
            v["scope"] = json!(scope);
            v["missing"] = json!(p.missing(stored.as_ref()));
            v["set"] = json!(stored.is_some());
            v["value"] = if p.secret() { json!("") } else { stored.unwrap_or_else(|| p.default.clone()) };
            v
        };
        list.iter().map(field).collect()
    }

    fn missing(&self, launch: &Launch) -> bool {
        let m = &launch.extension.manifest;
        self.preferences(m, &launch.command).iter().any(|(scope, p)| p.missing(self.preference(&m.name, scope, p).as_ref()))
    }

    // ── Permissions ──

    pub fn choice(&self, extension: &str, permission: Permission) -> Choice {
        if self.denied.lock().unwrap().contains(&(extension.to_owned(), permission)) {
            return Choice::Deny;
        }
        let stored = self.storage.get(extension, "permissions", permission.id());
        stored.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// Yes is remembered. No lasts until Niwcast restarts, unless it is chosen on the extension's page.
    pub fn decide(&self, extension: &str, permission: Permission, yes: bool) {
        if yes {
            let _ = self.set_choice(extension, permission, Choice::Allow);
        } else {
            self.denied.lock().unwrap().insert((extension.into(), permission));
        }
    }

    fn set_choice(&self, extension: &str, permission: Permission, choice: Choice) -> Result<(), String> {
        self.denied.lock().unwrap().remove(&(extension.to_owned(), permission));
        self.storage.set(extension, "permissions", permission.id(), Some(json!(choice)))
    }

    // ── Running ──

    /// Runs a command the person picked, or first asks for what it still needs.
    pub fn open(&self, launch: Launch) -> Result<(), String> {
        if !self.enabled() {
            return Err("Extensions are turned off. Turn on Enable Extensions first.".into());
        }
        if launch.command.mode == Mode::MenuBar {
            return Err("Menu bar commands are not supported in Niwcast.".into());
        }
        // A link may bring only some of them. The form then shows those and asks for the rest.
        let unanswered = !launch.command.arguments.is_empty() && (launch.arguments.is_empty() || launch.blank().is_some());
        if self.missing(&launch) || unanswered {
            self.close_current();
            *self.setup.lock().unwrap() = Some(launch);
            self.host.emit("changed", Value::Null);
            return Ok(());
        }
        self.start(launch)
    }

    fn close_current(&self) {
        *self.setup.lock().unwrap() = None;
        if let Some(old) = self.current.lock().unwrap().take() {
            old.leave();
        }
    }

    fn start(&self, launch: Launch) -> Result<(), String> {
        self.close_current();
        let timed = launch.command.mode == Mode::NoView;
        let session = self.begin(launch)?;
        if timed {
            limit(&session, FOREGROUND_LIMIT);
        }
        *self.current.lock().unwrap() = Some(session);
        self.host.emit("changed", Value::Null);
        Ok(())
    }

    fn begin(&self, launch: Launch) -> Result<Arc<Session>, String> {
        let manifest = &launch.extension.manifest;
        let command = &launch.command;
        let folders = self.folders(&launch.extension);
        let temporary = folders.support.join("tmp");
        fs::create_dir_all(&temporary).map_err(|e| format!("Couldn't make the extension's folder: {e}"))?;
        let file = launch.extension.folder.join(format!("{}.js", command.name));
        let code = fs::read_to_string(&file).map_err(|_| format!("{} wasn't built with this extension.", command.title))?;
        let mut preferences = Map::new();
        for (scope, p) in self.preferences(manifest, command) {
            if let Some(value) = p.runtime(self.preference(&manifest.name, scope, p).as_ref()) {
                preferences.insert(p.name.clone(), value);
            }
        }
        let kind = if launch.background { "background" } else { "userInitiated" };
        let mut props = json!({ "launchType": kind, "arguments": command.complete(&launch.arguments) });
        if let Some(text) = &launch.fallback {
            props["fallbackText"] = json!(text);
        }
        if let Some(context) = &launch.context {
            props["launchContext"] = context.clone();
        }
        let shown = |p: &Path| plain(p).to_string_lossy().into_owned();
        let context = json!({
            "environment": {
                "extensionName": manifest.name,
                "commandName": command.name,
                "commandMode": command.mode,
                "assetsPath": shown(&launch.extension.folder.join("assets")),
                "supportPath": shown(&folders.support),
                "isDevelopment": false,
                "raycastVersion": "2.0.3",
                "textSize": "medium",
                "appearance": "dark",
                "launchType": kind,
                "canAccess": false,
                "ownerOrAuthorName": manifest.author,
            },
            "preferences": preferences,
            "caches": self.storage.section(&manifest.name, "caches"),
            "formValues": self.storage.get(&manifest.name, "formValues", &command.name).unwrap_or(json!({})),
            "launchProps": props,
        });
        let start = Start {
            boot: boot(&folders.support, &temporary).to_string(),
            code,
            file: shown(&file),
            dir: shown(&launch.extension.folder),
            mode: command.mode.id(),
            context: context.to_string(),
        };
        let id = self.next.fetch_add(1, Ordering::Relaxed).to_string();
        self.host.log(&format!("Started {}/{}", manifest.name, command.name));
        let session = Session::new(self.myself(), id, launch.clone(), folders);
        let engine = Engine::start(start, session.clone(), session.cancel.clone())?;
        let _ = session.engine.set(engine);
        Ok(session)
    }

    /// Called by a session on its own thread when its engine is gone.
    pub fn ended(&self, session: &Session, error: Option<String>, toast: Option<String>) {
        let (name, command) = (&session.launch.extension.manifest.name, &session.launch.command);
        self.host.log(&format!("Ended {name}/{}{}", command.name, if error.is_some() { " with an error" } else { "" }));
        if command.interval.is_some() {
            let _ = self.storage.change(name, "refresh", |all| {
                let failures = all.get(&command.name).and_then(|r| r["failures"].as_u64()).unwrap_or(0);
                // Running it once by hand turns its schedule on, as in Tinycast.
                let on = all.get(&command.name).and_then(|r| r["on"].as_bool()).unwrap_or(!session.launch.background);
                let failures = if error.is_some() { failures + 1 } else { 0 };
                let headline = error.as_ref().and_then(|e| e.lines().next()).map(|l| l.chars().take(200).collect::<String>());
                all.insert(command.name.clone(), json!({ "on": on, "last": now(), "failures": failures, "error": headline }));
            });
        }
        if session.launch.background {
            let mut slot = self.background.lock().unwrap();
            if slot.as_ref().is_some_and(|s| s.id == session.id) {
                *slot = None;
            }
            return;
        }
        if command.mode == Mode::NoView && error.is_none() && !session.cancel_requested() {
            self.ran(name);
            self.host.hide_panel();
            if let Some(toast) = toast {
                self.host.toast(&toast);
            }
        }
    }

    /// Proof that this extension works on this PC, which the store shows.
    pub fn ran(&self, extension: &str) {
        if self.storage.get(extension, "install", "ran").is_none() {
            let _ = self.storage.set(extension, "install", "ran", Some(json!(true)));
        }
    }

    pub fn start_background(&self, mut launch: Launch) -> Result<(), String> {
        if launch.command.mode != Mode::NoView {
            return Err("Only commands without a view can run in the background.".into());
        }
        if !self.enabled() || self.missing(&launch) {
            return Err("The command can't run yet.".into());
        }
        let mut slot = self.background.lock().unwrap();
        if slot.is_some() {
            return Err("Another extension command is running. Try again when it finishes.".into());
        }
        launch.background = true;
        // A stuck run ends before the next one is due.
        let time = launch.command.interval.unwrap_or_default().clamp(Duration::from_secs(15), Duration::from_secs(120));
        let session = self.begin(launch)?;
        limit(&session, time);
        // It may be over already; then its end found an empty slot.
        if !session.view.lock().unwrap().ended {
            *slot = Some(session);
        }
        Ok(())
    }

    fn due(&self) -> Option<Launch> {
        for extension in self.list() {
            let m = &extension.manifest;
            for command in m.commands.iter().filter(|c| c.interval.is_some()) {
                let Some(state) = self.storage.get(&m.name, "refresh", &command.name).filter(|s| s["on"] == true) else { continue };
                let wait = manifest::wait(&format!("{}/{}", m.name, command.name), command.interval?, state["failures"].as_u64().unwrap_or(0) as u32);
                if now() >= state["last"].as_u64().unwrap_or(0) + wait {
                    return self.find(&m.name, &command.name).ok();
                }
            }
        }
        None
    }

    fn schedule(&self) {
        let me = self.me.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(20));
            let Some(app) = me.upgrade() else { return };
            if app.stopping.load(Ordering::Relaxed) {
                return;
            }
            if !app.enabled() || app.background.lock().unwrap().is_some() {
                continue;
            }
            if let Some(launch) = app.due() {
                let (name, command) = (launch.extension.manifest.name.clone(), launch.command.name.clone());
                if let Err(e) = app.start_background(launch) {
                    // Counted as a failure, or it would be tried again every 20 seconds.
                    let _ = app.storage.change(&name, "refresh", |all| {
                        let failures = all.get(&command).and_then(|r| r["failures"].as_u64()).unwrap_or(0);
                        all.insert(command.clone(), json!({ "on": true, "last": now(), "failures": failures + 1, "error": e }));
                    });
                }
            }
        });
    }

    // ── Installing ──

    pub fn tools(&self) -> Tools {
        let settings = self.host.settings();
        let folders = settings["searchPaths"].as_str().unwrap_or("").split(';').map(str::trim).filter(|p| !p.is_empty());
        Tools { manager: settings["packageManager"].as_str().unwrap_or("automatic").into(), folders: folders.map(PathBuf::from).collect() }
    }

    fn say(&self, message: String) {
        if let Some(job) = self.job.lock().unwrap().as_mut() {
            job.message = message;
        }
        self.host.emit("job", self.job_state());
    }

    fn job_state(&self) -> Value {
        self.job.lock().unwrap().as_ref().map_or(Value::Null, |j| json!({ "title": j.title, "message": j.message }))
    }

    /// Installs in the background, one at a time. The page hears about it through `job` events.
    fn install(&self, title: String, source: Source) -> Result<(), String> {
        if !self.enabled() {
            return Err("Extensions are turned off. Turn on Enable Extensions first.".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut job = self.job.lock().unwrap();
            if job.is_some() {
                return Err("Another extension is being installed. Wait until it is done.".into());
            }
            *job = Some(Job { title: title.clone(), message: "Installing…".into(), cancel: cancel.clone() });
        }
        let app = self.myself();
        std::thread::spawn(move || {
            app.host.emit("job", app.job_state());
            let result = store::prepare(&source, &app.scratch, &app.tools(), &cancel, &|m| app.say(m)).and_then(|p| {
                app.say("Installing…".into());
                let name = p.manifest.name.clone();
                app.stop_running(&name);
                store::install(&p, &app.root)?;
                let record = json!({ "source": source, "version": p.version, "at": now() });
                app.storage.change(&name, "install", |s| *s = record.as_object().cloned().unwrap_or_default())?;
                Ok(p.manifest)
            });
            *app.job.lock().unwrap() = None;
            app.scan();
            app.host.commands_changed();
            app.host.log(if result.is_ok() { "Installed an extension" } else { "An extension wasn't installed" });
            let answer = match result {
                Ok(m) => json!({ "done": true, "name": m.name, "title": m.title }),
                Err(e) => json!({ "done": true, "title": title, "error": e }),
            };
            app.host.emit("job", answer);
        });
        Ok(())
    }

    fn stop_running(&self, extension: &str) {
        for slot in [&self.current, &self.background] {
            let mut slot = slot.lock().unwrap();
            if let Some(session) = slot.take_if(|s| s.launch.extension.manifest.name == extension) {
                session.stop();
            }
        }
    }

    fn uninstall(&self, extension: &str) -> Result<(), String> {
        let found = self.get(extension)?;
        self.stop_running(extension);
        // Renamed first: a folder with a file in use then stays whole instead of half deleted.
        let old = self.root.join(format!(".old-{extension}"));
        let _ = fs::remove_dir_all(&old);
        fs::rename(&found.folder, &old).map_err(|e| format!("Couldn't remove the extension: {e}"))?;
        let _ = fs::remove_dir_all(&old);
        let _ = fs::remove_dir_all(self.support.join(extension));
        let m = &found.manifest;
        let all = m.preferences.iter().map(|p| ("", p)).chain(m.commands.iter().flat_map(|c| c.preferences.iter().map(|p| (c.name.as_str(), p))));
        for (scope, p) in all.filter(|(_, p)| p.secret()) {
            let _ = self.set_preference(extension, scope, p, Value::Null);
        }
        for provider in self.storage.section(extension, "providers").keys() {
            let _ = self.host.set_secret(&self.token_key(extension, provider), None);
        }
        self.storage.forget(extension);
        self.denied.lock().unwrap().retain(|(name, _)| name != extension);
        self.scan();
        self.host.commands_changed();
        self.host.log("Removed an extension");
        Ok(())
    }

    fn source(&self, extension: &str) -> Option<Source> {
        serde_json::from_value(self.storage.get(extension, "install", "source")?).ok()
    }

    /// Asks GitHub about each extension that came from there.
    fn updates(&self) -> Result<Value, String> {
        let mut found = Vec::new();
        for extension in self.list() {
            let name = &extension.manifest.name;
            let Some(Source::GitHub(place)) = self.source(name) else { continue };
            if Some(json!(place.version()?)) != self.storage.get(name, "install", "version") {
                found.push(json!({ "name": name, "title": extension.manifest.title }));
            }
        }
        Ok(json!(found))
    }

    // ── Pictures ──

    pub fn image(&self, extension: &str, folders: &Folders, source: &str) -> Option<String> {
        const LIMIT: u64 = 10 << 20;
        if source.starts_with("data:image/") {
            return Some(source.into());
        }
        let data = if source.starts_with("https://") {
            // A picture's address can carry data out, so it counts as network use.
            if self.choice(extension, Permission::Network) != Choice::Allow {
                return None;
            }
            net::download(source, "image/*", LIMIT).ok()?
        } else {
            let source = source.strip_prefix("file:///").unwrap_or(source);
            let path = Path::new(source);
            let path = if path.is_absolute() {
                path.to_path_buf()
            } else {
                [folders.installed.join("assets").join(path), folders.installed.join(path)].into_iter().find(|p| p.is_file())?
            };
            if !folders.may_read(&path) && self.choice(extension, Permission::FileAccess) != Choice::Allow {
                return None;
            }
            let size = fs::metadata(&path).ok().filter(|m| m.is_file())?.len();
            if size > LIMIT {
                return None;
            }
            fs::read(path).ok()?
        };
        picture(&data)
    }

    fn icon(&self, extension: &Installed) -> Option<String> {
        self.image(&extension.manifest.name, &self.folders(extension), extension.manifest.icon.as_deref()?)
    }

    pub fn show_details(&self, extension: &str) {
        *self.details.lock().unwrap() = Some(extension.into());
        self.host.show_view("manage");
    }

    // ── The page ──

    fn state(&self) -> Value {
        let mut state = json!({ "enabled": self.enabled(), "phase": "none" });
        if let Some(launch) = self.setup.lock().unwrap().as_ref() {
            let m = &launch.extension.manifest;
            state["phase"] = json!("setup");
            state["title"] = json!(launch.command.title);
            state["extension"] = json!(m.name);
            state["preferences"] = json!(self.fields(&m.name, &self.preferences(m, &launch.command)).into_iter().filter(|f| f["missing"] == true).collect::<Vec<_>>());
            state["arguments"] = json!(launch.command.arguments);
            state["given"] = json!(launch.arguments);
        } else if let Some(session) = self.current.lock().unwrap().as_ref() {
            state["phase"] = json!("running");
            state["running"] = session.state();
        }
        state
    }

    fn details(&self, name: &str) -> Result<Value, String> {
        let extension = self.get(name)?;
        let m = &extension.manifest;
        let commands: Vec<Value> = m.commands.iter().map(|c| {
            json!({
                "name": c.name, "title": c.title, "description": c.description, "mode": c.mode,
                "shown": self.shown(name, c),
                "preferences": self.fields(name, &c.preferences.iter().map(|p| (c.name.as_str(), p)).collect::<Vec<_>>()),
                "interval": c.interval.map(|i| i.as_secs()),
                "refresh": self.storage.get(name, "refresh", &c.name),
            })
        }).collect();
        let permissions: Vec<Value> = Permission::ALL.iter().map(|p| {
            json!({ "id": p.id(), "title": p.title(), "explanation": p.explanation(), "choice": self.choice(name, *p) })
        }).collect();
        Ok(json!({
            "name": name, "title": m.title, "description": m.description, "author": m.author, "license": m.license,
            "icon": self.icon(&extension),
            "source": match self.source(name) {
                Some(Source::GitHub(g)) => json!(g.summary()),
                Some(Source::Folder(f)) => json!(f),
                None => Value::Null,
            },
            "fromGitHub": matches!(self.source(name), Some(Source::GitHub(_))),
            "preferences": self.fields(name, &m.preferences.iter().map(|p| ("", p)).collect::<Vec<_>>()),
            "commands": commands,
            "permissions": permissions,
        }))
    }

    fn running(&self, args: &Value) -> Result<Arc<Session>, String> {
        let current = self.current.lock().unwrap();
        current.as_ref().filter(|s| args["session"] == json!(s.id)).cloned().ok_or_else(|| "That command is no longer running.".into())
    }

    pub fn call(&self, method: &str, args: Value) -> Result<Value, String> {
        let text = |key: &str| args[key].as_str().ok_or_else(|| format!("{method} needs {key}."));
        let engine = |s: &Session| s.engine.get().cloned().ok_or_else(|| "The command is still starting.".to_string());
        match method {
            "state" => return Ok(self.state()),
            // While a command runs.
            "tree" => {
                let session = self.running(&args)?;
                let (tree, fine) = {
                    let view = session.view.lock().unwrap();
                    (view.tree.clone(), view.error.is_none())
                };
                if fine && !tree.is_empty() {
                    self.ran(&session.launch.extension.manifest.name);
                }
                return if tree.is_empty() { Ok(Value::Null) } else { serde_json::from_str(&tree).map_err(|e| e.to_string()) };
            }
            "dispatch" => engine(&*self.running(&args)?)?.dispatch(text("handler")?, &args["args"]),
            "pop" => engine(&*self.running(&args)?)?.pop(),
            "toastAction" => engine(&*self.running(&args)?)?.toast_action(text("token")?),
            "hideToast" => self.running(&args)?.hide_toast(&args["id"]),
            "answer" => self.running(&args)?.answer(args["id"].as_u64().unwrap_or(0), args["yes"] == true),
            // Only a link the person clicked.
            "openLink" => self.host.open_url(text("url")?)?,
            "image" => return Ok(json!(self.running(&args)?.image(text("source")?))),
            "accessory" => {
                let session = self.running(&args)?;
                let name = &session.launch.extension.manifest.name;
                self.storage.set(name, "accessoryValues", text("key")?, args.get("value").filter(|v| v.is_string()).cloned())?;
            }
            "leave" => {
                let mut current = self.current.lock().unwrap();
                if let Some(session) = current.take_if(|s| args["session"] == json!(s.id)) {
                    drop(current);
                    session.leave();
                }
                *self.setup.lock().unwrap() = None;
            }
            "submit" => {
                let mut launch = self.setup.lock().unwrap().clone().ok_or("There is nothing to fill in.")?;
                let m = launch.extension.manifest.clone();
                for (scope, p) in self.preferences(&m, &launch.command) {
                    if let Some(value) = args["preferences"].get(if scope.is_empty() { p.name.clone() } else { format!("{scope}/{}", p.name) }) {
                        self.set_preference(&m.name, scope, p, value.clone())?;
                    }
                }
                launch.arguments = args["arguments"].as_object().cloned().unwrap_or_default();
                if let Some(argument) = launch.blank() {
                    return Err(format!("{} is required.", argument.placeholder));
                }
                if self.missing(&launch) {
                    return Err("Fill in every required field.".into());
                }
                self.start(launch)?;
            }
            // The store.
            "enable" => {
                let mut settings = self.host.settings();
                settings["enabled"] = json!(args["on"] == true);
                self.host.save_settings(settings.clone())?;
                self.settings_changed(&settings);
            }
            "search" => {
                let installed = self.list();
                let rows = store::search(args["query"].as_str().unwrap_or(""), 60).into_iter().map(|l| {
                    let mut row = json!(l);
                    // Only its own source counts: another extension may have the same name.
                    let here = installed.iter().any(|i| i.manifest.name == l.name)
                        && matches!(self.source(&l.name), Some(Source::GitHub(g)) if g == l.source());
                    row["installed"] = json!(here);
                    row["works"] = json!(here && self.storage.get(&l.name, "install", "ran").is_some());
                    row
                });
                return Ok(json!({ "enabled": self.enabled(), "total": store::LISTINGS.extensions.len(), "rows": rows.collect::<Vec<_>>(), "job": self.job_state() }));
            }
            "storeIcon" => {
                let listing = store::LISTINGS.extensions.iter().find(|l| args["folder"] == l.folder).ok_or("That extension isn't in the list.")?;
                let known = |s: &str| !s.contains(['/', '\\', '%', '?', '#']) && !s.is_empty();
                if !known(&listing.icon) {
                    return Ok(Value::Null);
                }
                let url = format!("https://raw.githubusercontent.com/raycast/extensions/{}/extensions/{}/assets/{}", store::LISTINGS.commit, listing.folder, listing.icon.replace(' ', "%20"));
                return Ok(net::download(&url, "image/*", 2 << 20).ok().and_then(|d| picture(&d)).map_or(Value::Null, Value::String));
            }
            "tools" => {
                let tools = self.tools();
                return Ok(json!({ "node": tools.node(), "manager": tools.manager().map(|(path, title)| json!({ "title": title, "path": path })) }));
            }
            "install" => {
                let (title, source) = match text("kind")? {
                    "store" => {
                        let listing = store::LISTINGS.extensions.iter().find(|l| args["value"] == l.folder).ok_or("That extension isn't in the list.")?;
                        (listing.title.clone(), Source::GitHub(listing.source()))
                    }
                    "github" => {
                        let place = store::GitHub::parse(text("value")?).ok_or("That doesn't look like a GitHub repository.")?;
                        (place.summary(), Source::GitHub(place))
                    }
                    "folder" => {
                        let folder = PathBuf::from(text("value")?.trim().trim_matches('"'));
                        let manifest = if store::is_source(&folder) { Manifest::load(&folder)? } else { store::check(&folder)? };
                        (manifest.title, Source::Folder(folder))
                    }
                    "update" => {
                        let extension = self.get(text("value")?)?;
                        (extension.manifest.title.clone(), self.source(&extension.manifest.name).ok_or("It isn't known where this extension came from.")?)
                    }
                    _ => return Err("Unknown kind of install.".into()),
                };
                self.install(title, source)?;
            }
            "cancelInstall" => {
                if let Some(job) = self.job.lock().unwrap().as_ref() {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            "github" => {
                let place = store::GitHub::parse(text("value")?).ok_or("That doesn't look like a GitHub repository.")?;
                return Ok(json!(place.summary()));
            }
            "raycast" => {
                let list = self.list();
                let found = store::from_raycast().into_iter().map(|(folder, m)| {
                    json!({ "folder": folder, "title": m.title, "author": m.author, "installed": list.iter().any(|i| i.manifest.name == m.name) })
                });
                return Ok(Value::Array(found.collect()));
            }
            // Installed extensions.
            "installed" => {
                let rows = self.list().into_iter().map(|i| {
                    let m = &i.manifest;
                    json!({ "name": m.name, "title": m.title, "author": m.author, "commands": m.commands.iter().filter(|c| c.mode != Mode::MenuBar).count(), "icon": self.icon(&i) })
                });
                return Ok(json!({ "enabled": self.enabled(), "rows": rows.collect::<Vec<_>>(), "job": self.job_state(), "open": self.details.lock().unwrap().take() }));
            }
            "details" => return self.details(text("name")?),
            "setPreference" => {
                let extension = self.get(text("name")?)?;
                let (m, scope) = (&extension.manifest, text("scope")?);
                let list = if scope.is_empty() { &m.preferences } else { &m.command(scope).ok_or("That command isn't part of the extension.")?.preferences };
                let preference = list.iter().find(|p| args["key"] == p.name).ok_or("That preference doesn't exist.")?;
                self.set_preference(&m.name, scope, preference, args["value"].clone())?;
            }
            "setPermission" => {
                let extension = self.get(text("name")?)?;
                let permission = Permission::from_id(text("id")?).ok_or("That permission doesn't exist.")?;
                let choice = serde_json::from_value(args["choice"].clone()).map_err(|_| "That choice doesn't exist.")?;
                self.set_choice(&extension.manifest.name, permission, choice)?;
            }
            "setCommand" => {
                let launch = self.find(text("name")?, text("command")?)?;
                let (name, command) = (&launch.extension.manifest.name, &launch.command.name);
                if let Some(shown) = args["shown"].as_bool() {
                    self.storage.set(name, "shown", command, Some(json!(shown)))?;
                    self.host.commands_changed();
                }
                if let Some(on) = args["refresh"].as_bool() {
                    self.storage.change(name, "refresh", |all| {
                        let state = all.entry(command.clone()).or_insert_with(|| json!({ "last": 0, "failures": 0 }));
                        state["on"] = json!(on);
                    })?;
                }
            }
            "refreshNow" => self.start_background(self.find(text("name")?, text("command")?)?)?,
            "uninstall" => self.uninstall(text("name")?)?,
            "updates" => return self.updates(),
            "showFolder" => win::show(&self.get(text("name")?)?.folder)?,
            _ => return Err(format!("Unknown call {method}.")),
        }
        Ok(Value::Null)
    }
}

/// Ends a session that is still going after `time`.
fn limit(session: &Arc<Session>, time: Duration) {
    let session = Arc::downgrade(session);
    std::thread::spawn(move || {
        let end = Instant::now() + time;
        while Instant::now() < end {
            std::thread::sleep(Duration::from_millis(500));
            if session.upgrade().is_none_or(|s| s.view.lock().unwrap().ended) {
                return;
            }
        }
        if let Some(session) = session.upgrade() {
            crate::engine::EngineHost::failed(&*session, "The command took too long and was stopped.".into());
            session.stop();
        }
    });
}

/// What `process` and `os` say.
fn boot(support: &Path, temporary: &Path) -> Value {
    let var = |name: &str| std::env::var(name).ok();
    let mut env = Map::new();
    for name in VARIABLES {
        if let Some(value) = var(name) {
            env.insert(name.into(), json!(value));
        }
    }
    let temporary = plain(temporary);
    for name in ["TEMP", "TMP", "TMPDIR"] {
        env.insert(name.into(), json!(temporary));
    }
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    json!({
        "node": {
            "platform": if cfg!(windows) { "win32" } else { "linux" },
            "arch": if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" },
            "release": "10.0.26100",
            "hostname": var("COMPUTERNAME").unwrap_or_else(|| "pc".into()),
            "username": var("USERNAME").or_else(|| var("USER")).unwrap_or_default(),
            "shell": var(if cfg!(windows) { "ComSpec" } else { "SHELL" }).unwrap_or_default(),
            "homedir": home,
            "tmpdir": temporary,
            "cwd": plain(support),
            "totalmem": win::memory().0,
            "uid": -1, "gid": -1, "euid": -1, "egid": -1, "groups": [],
            "env": env,
            "execPath": "node",
        },
        "timeZone": jiff::tz::TimeZone::system().iana_name().unwrap_or("UTC"),
    })
}

/// A `data:` address, by what the bytes are and not by what the file is called.
fn picture(data: &[u8]) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let kind = match data {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xFF, 0xD8, 0xFF, ..] => "jpeg",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [0, 0, 1, 0, ..] => "x-icon",
        [_, _, _, _, b'f', b't', b'y', b'p', b'a', b'v', b'i', b'f', ..] => "avif",
        _ => {
            let start = String::from_utf8_lossy(&data[..data.len().min(1000)]);
            if !start.contains("<svg") {
                return None;
            }
            "svg+xml"
        }
    };
    Some(format!("data:image/{kind};base64,{}", STANDARD.encode(data)))
}
