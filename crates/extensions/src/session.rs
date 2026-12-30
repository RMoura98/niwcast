//! A running command: answers its calls, asks the person before it reaches anything, and tells the view what
//! to draw. Ported from Tinycast's `Features/Extensions/Service/Runtime/ExtensionHostBridge.swift` and
//! `Service/ExtensionManager.swift` (AGPL-3.0, commit c5328552^).

use crate::{
    app::{App, Launch},
    engine::{Engine, EngineHost, Settle},
    manifest::Mode,
    net,
    node::{plain, Folders, Gate, Node, NodeError},
    permissions::{Choice, Permission},
    win,
};
use niwcast_notes_snippets::text::TextBridge;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc::{channel, RecvTimeoutError, Sender},
        Arc, Mutex, OnceLock, Weak,
    },
    time::{Duration, Instant},
};

/// Calls at work at the same time. More than this fails, or an extension could use up every thread.
const CALL_LIMIT: usize = 128;

pub struct Session {
    pub id: String,
    pub launch: Launch,
    pub engine: OnceLock<Engine>,
    pub cancel: Arc<AtomicBool>,
    /// Ended from outside. `cancel` is also set by an engine that came to its own end.
    stopped: AtomicBool,
    app: Arc<App>,
    me: Weak<Session>,
    node: Node,
    folders: Folders,
    sockets: net::Sockets,
    calls: AtomicUsize,
    /// One question at a time.
    asking: Mutex<()>,
    dialog: Mutex<Option<(Value, Sender<bool>)>>,
    pub view: Mutex<View>,
    /// Someone chose something in its menu by the clock, so it acts for a person and not for a timer.
    clicked: AtomicBool,
    /// Above zero while another window is expected to have the keyboard: a browser, a file window, or the app whose
    /// text is read. The page closing then doesn't end the command.
    away: AtomicUsize,
    /// The page closed meanwhile.
    left: AtomicBool,
    /// The page that shows this command now. An earlier one may still be saying goodbye.
    page: Mutex<Option<String>>,
    /// The `state` the browser has to come back with, and who waits for it.
    sign_in: Mutex<Option<(String, Sender<String>)>>,
    next: AtomicU64,
}

/// What the page needs to draw the command, also after it was closed and opened again.
#[derive(Default)]
pub struct View {
    pub tree: String,
    pub depth: usize,
    pub toasts: Vec<Value>,
    pub error: Option<String>,
    pub ended: bool,
}

/// How a question ended.
enum Answer {
    Person(bool),
    Found(String),
    Late,
}

/// One value from an address, decoded. None if it isn't there exactly once.
fn query(url: &str, name: &str) -> Option<String> {
    let query = url.split('#').next()?.split_once('?')?.1;
    let mut found = query.split('&').filter_map(|p| p.split_once('=')).filter(|(k, _)| *k == name);
    let value = found.next().filter(|_| found.next().is_none())?.1;
    let bytes = value.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let coded = (bytes[i] == b'%').then(|| value.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(coded.unwrap_or(if bytes[i] == b'+' { b' ' } else { bytes[i] }));
        i += if coded.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

/// Passes permission questions on to the session without keeping it alive.
struct Asker(Weak<Session>);
impl Gate for Asker {
    fn need(&self, permission: Permission, detail: &str) -> Result<(), NodeError> {
        match self.0.upgrade() {
            Some(session) => session.need(permission, detail),
            None => Err(refused(permission)),
        }
    }
}

fn refused(permission: Permission) -> NodeError {
    let what = match permission {
        Permission::Network => "connect to the network",
        Permission::ClipboardRead => "read the clipboard",
        Permission::Selection => "read what you selected",
        Permission::FileAccess => "use files outside its own folder",
        Permission::Programs => "run programs",
    };
    NodeError::new("EACCES", format!("EACCES: permission denied. This extension is not allowed to {what}."))
}

impl Session {
    pub fn new(app: Arc<App>, id: String, launch: Launch, folders: Folders) -> Arc<Self> {
        let cancel = Arc::new(AtomicBool::new(false));
        Arc::new_cyclic(|me: &Weak<Session>| Self {
            node: Node::new(Arc::new(Asker(me.clone())), folders.clone(), cancel.clone()),
            me: me.clone(),
            id,
            launch,
            engine: OnceLock::new(),
            cancel,
            stopped: AtomicBool::new(false),
            app,
            folders,
            sockets: net::Sockets::default(),
            calls: AtomicUsize::new(0),
            asking: Mutex::new(()),
            dialog: Mutex::new(None),
            view: Mutex::new(View { depth: 1, ..View::default() }),
            clicked: AtomicBool::new(false),
            away: AtomicUsize::new(0),
            left: AtomicBool::new(false),
            page: Mutex::new(None),
            sign_in: Mutex::new(None),
            next: AtomicU64::new(1),
        })
    }

    fn name(&self) -> &str {
        &self.launch.extension.manifest.name
    }

    /// Whether this runs by itself, without a person having asked for it.
    fn quiet(&self) -> bool {
        self.launch.background && !self.clicked.load(Ordering::Relaxed)
    }

    /// Its icon by the clock, not a page.
    fn is_bar(&self) -> bool {
        self.launch.background && self.launch.command.mode == Mode::MenuBar
    }

    /// Runs what was chosen in its menu by the clock.
    pub fn click(&self, handler: &str) {
        self.clicked.store(true, Ordering::Relaxed);
        if let Some(engine) = self.engine.get() {
            engine.dispatch(handler, &json!([{ "type": "left-click" }]));
        }
    }

    fn emit(&self, kind: &str, more: Value) {
        if !self.launch.background {
            self.app.host.emit("session", json!({ "session": self.id, "kind": kind, "value": more }));
        }
    }

    /// Everything the page needs to draw this command from nothing.
    pub fn state(&self) -> Value {
        let view = self.view.lock().unwrap();
        json!({
            "session": self.id,
            "title": self.launch.command.title,
            "extension": self.name(),
            "extensionTitle": self.launch.extension.manifest.title,
            "mode": self.launch.command.mode,
            "command": self.launch.command.name,
            "depth": view.depth,
            "toasts": view.toasts,
            "error": view.error,
            "ended": view.ended,
            "dialog": self.dialog.lock().unwrap().as_ref().map(|d| d.0.clone()),
            "accessories": self.app.storage.section(self.name(), "accessoryValues"),
        })
    }

    // ── Asking ──

    /// Shows a question and waits for the answer. No when the view closes or the command ends.
    fn ask(&self, question: Value) -> bool {
        matches!(self.ask_until(question, Duration::MAX, || None), Answer::Person(true))
    }

    /// The same, but `other` may answer first, and it ends after `patience`.
    fn ask_until(&self, mut question: Value, patience: Duration, other: impl Fn() -> Option<String>) -> Answer {
        if self.launch.background {
            return Answer::Person(false);
        }
        let started = Instant::now();
        let (tx, rx) = channel();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        question["id"] = json!(id);
        *self.dialog.lock().unwrap() = Some((question.clone(), tx));
        self.emit("dialog", question);
        let answer = loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => break Answer::Person(answer),
                Err(RecvTimeoutError::Timeout) if !self.cancel.load(Ordering::Relaxed) => {}
                Err(_) => break Answer::Person(false),
            }
            if let Some(found) = other() {
                break Answer::Found(found);
            }
            if started.elapsed() > patience {
                break Answer::Late;
            }
        };
        *self.dialog.lock().unwrap() = None;
        self.emit("dialog", Value::Null);
        answer
    }

    pub fn answer(&self, id: u64, yes: bool) {
        if let Some((question, tx)) = self.dialog.lock().unwrap().as_ref() {
            if question["id"] == id {
                let _ = tx.send(yes);
            }
        }
    }

    /// The page is gone, so nobody can answer.
    pub fn leave(&self) {
        if let Some((_, tx)) = self.dialog.lock().unwrap().as_ref() {
            let _ = tx.send(false);
        }
        if let Some(engine) = self.engine.get() {
            engine.leave();
        }
    }

    // ── While another window has the keyboard ──

    pub fn attach(&self, page: &str) {
        *self.page.lock().unwrap() = Some(page.into());
        self.left.store(false, Ordering::Relaxed);
    }

    /// Whether this page closing ends the command.
    pub fn may_leave(&self, page: Option<&str>) -> bool {
        if page.is_some() && self.page.lock().unwrap().as_deref() != page {
            return false;
        }
        let away = self.away.load(Ordering::Relaxed) > 0;
        if away {
            self.left.store(true, Ordering::Relaxed);
        }
        !away
    }

    /// Does `work` without the command ending when the panel hides, and opens the panel again if `back`.
    pub fn away<T>(&self, back: bool, work: impl FnOnce() -> T) -> T {
        self.away.fetch_add(1, Ordering::Relaxed);
        let done = work();
        if let Some(me) = self.me.upgrade() {
            std::thread::spawn(move || {
                // The panel hears a moment later that it lost the keyboard.
                std::thread::sleep(Duration::from_millis(300));
                let going = |s: &Session| !s.cancel.load(Ordering::Relaxed);
                if back && me.left.load(Ordering::Relaxed) && going(&me) {
                    me.app.host.show_view("command");
                }
                std::thread::sleep(Duration::from_secs(2));
                if me.away.fetch_sub(1, Ordering::Relaxed) == 1 && me.left.load(Ordering::Relaxed) {
                    me.leave();
                }
            });
        }
        done
    }

    // ── Signing in ──

    pub fn signing_in(&self) -> bool {
        self.sign_in.lock().unwrap().is_some()
    }

    /// Takes the address the browser came back with, if it answers this command's own sign-in. It is never logged.
    pub fn signed_in(&self, url: &str) -> bool {
        let mut waiting = self.sign_in.lock().unwrap();
        let answers = waiting.as_ref().is_some_and(|(state, _)| query(url, "state").as_deref() == Some(state));
        answers && waiting.take().is_some_and(|(_, tx)| tx.send(url.into()).is_ok())
    }

    /// Asks, opens the browser and waits for its answer. The dialog follows Raycast's sign-in screen.
    fn authorize(&self, args: &[Value]) -> Result<Value, String> {
        const PATIENCE: Duration = Duration::from_secs(300);
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("");
        let (url, scheme, provider) = (text(0), text(1), text(2));
        if self.launch.background {
            return Err("A background refresh can't sign in. Open the command once to sign in.".into());
        }
        if scheme != "niwcast" {
            return Err(format!("{provider} sends its answer straight to Raycast, so this extension can't sign in from Niwcast."));
        }
        if !url.starts_with("https://") {
            return Err("The extension's sign-in address isn't a secure web page.".into());
        }
        let state = query(url, "state").filter(|s| s.len() >= 16).ok_or("The extension's sign-in address has no state, so the answer couldn't be checked.")?;
        let cancelled = || Err(format!("Signing in with {provider} was cancelled."));
        let _one = self.asking.lock().unwrap();
        let title = &self.launch.extension.manifest.title;
        let about = Some(text(3)).filter(|t| !t.is_empty()).map_or_else(|| format!("{title} wants to use your {provider} account."), String::from);
        let start = json!({
            "type": "sign-in", "title": format!("Sign in with {provider}"), "message": format!("{about}\nYour browser opens, and Niwcast comes back when you are done."),
            "detail": url.split(['?', '#']).next(), "primary": "Open Browser", "dismiss": "Cancel",
        });
        if !self.ask(start) {
            return cancelled();
        }
        let (tx, rx) = channel();
        *self.sign_in.lock().unwrap() = Some((state, tx));
        let answer = self.away(true, || loop {
            if let Err(e) = self.app.host.open_url(url) {
                return Err(e);
            }
            let wait = json!({
                "type": "sign-in", "title": format!("Waiting for {provider}"), "message": "Finish signing in in your browser.",
                "primary": "Open Again", "dismiss": "Cancel",
            });
            match self.ask_until(wait, PATIENCE, || rx.try_recv().ok()) {
                Answer::Found(url) => return Ok(json!(url)),
                Answer::Person(true) => {}
                Answer::Person(false) => return cancelled(),
                Answer::Late => return Err(format!("Signing in with {provider} took too long. Try again.")),
            }
        });
        *self.sign_in.lock().unwrap() = None;
        answer
    }

    pub fn cancel_requested(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.cancel.store(true, Ordering::Relaxed);
        self.sockets.close_all();
        if let Some(engine) = self.engine.get() {
            engine.stop();
        }
    }

    fn need(&self, permission: Permission, detail: &str) -> Result<(), NodeError> {
        let decided = || match self.app.choice(self.name(), permission) {
            Choice::Allow => Some(Ok(())),
            Choice::Deny => Some(Err(refused(permission))),
            Choice::Ask => None,
        };
        if let Some(answer) = decided() {
            return answer;
        }
        if self.launch.background {
            if !self.quiet() {
                self.app.host.toast(&format!("{} needs your permission. Open {} in Niwcast once to give it.", self.launch.extension.manifest.title, self.launch.command.title));
            }
            return Err(refused(permission));
        }
        let _one = self.asking.lock().unwrap();
        // Another call may have asked the same while this one waited.
        if let Some(answer) = decided() {
            return answer;
        }
        let manifest = &self.launch.extension.manifest;
        let yes = self.ask(json!({
            "type": "permission",
            "title": permission.question(&manifest.title),
            "message": permission.explanation(),
            "detail": detail.chars().take(300).collect::<String>(),
            "primary": "Allow",
            "dismiss": "Don't allow",
        }));
        // Closing the panel is no answer, so the next run asks again.
        if !self.cancel.load(Ordering::Relaxed) {
            self.app.decide(self.name(), permission, yes);
        }
        if yes { Ok(()) } else { Err(refused(permission)) }
    }

    fn allowed(&self, permission: Permission, detail: &str) -> Result<(), String> {
        self.need(permission, detail).map_err(|e| e.message)
    }

    // ── Calls ──

    /// Quick ones, in the order the extension makes them.
    fn at_once(&self, api: &str, method: &str, args: &[Value]) -> Option<Result<Value, String>> {
        let (app, name) = (&self.app, self.name());
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("");
        let quiet = self.quiet();
        let done = |r: Result<(), String>| Some(r.map(|_| Value::Null));
        match (api, method) {
            ("storage", "get") => Some(Ok(app.storage.get(name, "localStorage", text(0)).unwrap_or(Value::Null))),
            ("storage", "set") => {
                let value = args.get(1).filter(|v| v.is_string() || v.is_number() || v.is_boolean()).cloned();
                done(value.map_or(Ok(()), |v| app.storage.set(name, "localStorage", text(0), Some(v))))
            }
            ("storage", "remove") => done(app.storage.set(name, "localStorage", text(0), None)),
            ("storage", "clear") => done(app.storage.change(name, "localStorage", |s| s.clear())),
            ("storage", "all") => Some(Ok(Value::Object(app.storage.section(name, "localStorage")))),
            ("cache", "set") => done(app.storage.change(name, "caches", |all| {
                let space = all.entry(text(0)).or_insert_with(|| json!({}));
                match (args.get(1).and_then(Value::as_str), args.get(2)) {
                    (Some(key), Some(Value::String(v))) => space[key] = json!(v),
                    (Some(key), _) => {
                        space.as_object_mut().and_then(|s| s.shift_remove(key));
                    }
                    (None, _) => *space = json!({}),
                }
            })),
            ("cache", "clear") => done(app.storage.set(name, "caches", text(0), None)),
            ("form", "store") => {
                let values = args.get(1).and_then(Value::as_object).filter(|v| !v.is_empty());
                done(values.map_or(Ok(()), |values| {
                    app.storage.change(name, "formValues", |all| {
                        let form = all.entry(text(0)).or_insert_with(|| json!({}));
                        values.iter().filter(|(_, v)| v.is_string()).for_each(|(k, v)| form[k] = v.clone());
                    })
                }))
            }
            ("oauth", "getTokens") => {
                let tokens = app.host.secret(&app.token_key(name, text(0)));
                Some(Ok(tokens.map_or(Value::Null, Value::String)))
            }
            ("oauth", "setTokens") => {
                let tokens = args.get(1).and_then(Value::as_str);
                done(app.storage.set(name, "providers", text(0), tokens.map(|_| json!(true))).and_then(|_| app.host.set_secret(&app.token_key(name, text(0)), tokens)))
            }
            ("window" | "feedback", _) if quiet => Some(Ok(Value::Null)),
            ("window", "close") => {
                app.host.hide_panel();
                done(Ok(()))
            }
            ("window", "popToRoot" | "clearSearchBar") => {
                self.emit(method, Value::Null);
                done(Ok(()))
            }
            ("window", "openPreferences") => {
                app.show_details(name);
                done(Ok(()))
            }
            ("feedback", "showToast") => {
                let id = self.next.fetch_add(1, Ordering::Relaxed);
                let mut toast = args.first().cloned().unwrap_or_default();
                if !toast.is_object() {
                    return done(Ok(()));
                }
                toast["id"] = json!(id);
                self.toasts(|all| {
                    // Only the newest matter; a loop of toasts must not fill the memory.
                    if all.len() > 8 {
                        all.remove(0);
                    }
                    all.push(toast);
                });
                Some(Ok(json!(id)))
            }
            ("feedback", "updateToast") => {
                let id = args.first().cloned().unwrap_or_default();
                if let Some(mut new) = args.get(1).filter(|t| t.is_object()).cloned() {
                    self.toasts(|all| {
                        if let Some(toast) = all.iter_mut().find(|t| t["id"] == id) {
                            new["id"] = id;
                            *toast = new;
                        }
                    });
                }
                done(Ok(()))
            }
            ("feedback", "hideToast") => {
                self.hide_toast(args.first().unwrap_or(&Value::Null));
                done(Ok(()))
            }
            ("feedback", "showHUD") => {
                app.host.hide_panel();
                app.host.toast(text(0));
                done(Ok(()))
            }
            ("clipboard", "copy") => {
                let content = args.first().unwrap_or(&Value::Null);
                let secret = ["concealed", "transient"].iter().any(|k| args.get(1).is_some_and(|o| o[*k] == true));
                if let Some(file) = content["file"].as_str().filter(|f| !f.is_empty()) {
                    return done(self.readable(file).and_then(|path| win::copy_file(&path, secret)));
                }
                done(match content["text"].as_str().or(content["html"].as_str()) {
                    Some(text) if secret => win::copy_concealed(text),
                    Some(text) => app.host.copy_text(text),
                    None => Ok(()),
                })
            }
            ("clipboard", "clear") => done(win::clear_clipboard()),
            ("system", "updateCommandMetadata") => {
                let Some(subtitle) = args.first().and_then(|a| a.get("subtitle")) else { return done(Ok(())) };
                let subtitle = subtitle.as_str().map(|s| json!(s.chars().take(200).collect::<String>()));
                let saved = app.storage.set(name, "subtitles", &self.launch.command.name, subtitle);
                app.host.commands_changed();
                done(saved)
            }
            _ => None,
        }
    }

    fn toasts(&self, edit: impl FnOnce(&mut Vec<Value>)) {
        let mut view = self.view.lock().unwrap();
        edit(&mut view.toasts);
        let toasts = json!(view.toasts);
        drop(view);
        self.emit("toasts", toasts);
    }

    pub fn hide_toast(&self, id: &Value) {
        self.toasts(|all| all.retain(|t| t["id"] != *id));
    }

    /// A path the extension may read: its own, or any with the person's permission.
    fn readable(&self, path: &str) -> Result<PathBuf, String> {
        let path = PathBuf::from(path);
        if !self.folders.may_read(&path) {
            self.allowed(Permission::FileAccess, &path.to_string_lossy())?;
        }
        Ok(path)
    }

    /// Slow ones, each on its own thread.
    fn slowly(&self, api: &str, method: &str, args: &[Value]) -> Result<Value, String> {
        let app = &self.app;
        let text = |i: usize| args.get(i).and_then(Value::as_str).unwrap_or("");
        match (api, method) {
            ("fetch", _) => {
                let spec = args.first().unwrap_or(&Value::Null);
                self.allowed(Permission::Network, spec["url"].as_str().unwrap_or(""))?;
                net::fetch(spec)
            }
            ("websocket", _) => {
                if method == "open" {
                    self.allowed(Permission::Network, args.first().and_then(|a| a["url"].as_str()).unwrap_or(""))?;
                }
                self.sockets.perform(method, args)
            }
            ("dns", _) => {
                self.allowed(Permission::Network, text(0))?;
                net::resolve(text(0))
            }
            ("proc", "read") => self.node.read_child(args),
            ("proc", "wait") => self.node.wait_child(args),
            ("feedback", "confirmAlert") => {
                let alert = args.first().unwrap_or(&Value::Null);
                let word = |v: &Value, other: &str| v.as_str().unwrap_or(other).to_owned();
                let _one = self.asking.lock().unwrap();
                Ok(json!(self.ask(json!({
                    "type": "alert",
                    "title": word(&alert["title"], "Are you sure?"),
                    "message": word(&alert["message"], ""),
                    "primary": word(&alert["primaryAction"]["title"], "Confirm"),
                    "dismiss": word(&alert["dismissAction"]["title"], "Cancel"),
                    "destructive": alert["primaryAction"]["style"] == "destructive",
                }))))
            }
            ("clipboard", "paste") => {
                let content = args.first().unwrap_or(&Value::Null);
                if self.launch.background {
                    return Err("A background refresh can't paste.".into());
                }
                if let Some(file) = content["file"].as_str().filter(|f| !f.is_empty()) {
                    win::copy_file(&self.readable(file)?, false)?;
                    let window = app.host.target_window();
                    app.host.hide_panel();
                    return niwcast_windows::paste_into(window).map(|_| Value::Null);
                }
                let words = content["text"].as_str().or(content["html"].as_str());
                words.map_or(Ok(()), |t| app.host.paste_text(t)).map(|_| Value::Null)
            }
            ("clipboard", "readText") => {
                self.allowed(Permission::ClipboardRead, "")?;
                Ok(json!(win::read_clipboard()?.0.unwrap_or_default()))
            }
            ("clipboard", "read") => {
                self.allowed(Permission::ClipboardRead, "")?;
                let (text, file) = win::read_clipboard()?;
                let mut found = serde_json::Map::new();
                text.map(|t| found.insert("text".into(), json!(t)));
                file.map(|f| found.insert("file".into(), json!(f)));
                Ok(Value::Object(found))
            }
            ("system", "open") => self.open(text(0), args.get(1).and_then(Value::as_str)).map(|_| Value::Null),
            ("system", "openWith") => {
                self.allowed(Permission::Programs, text(0))?;
                win::open_with(text(0)).map(|_| Value::Null)
            }
            ("system", "showInFinder") => {
                let path = plain(&self.readable(text(0))?);
                win::show(&path).map(|_| Value::Null)
            }
            ("system", "trash") => {
                let paths: Vec<String> = args.first().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(String::from).collect();
                // `C:` alone or a relative path would mean something else than it says.
                if paths.iter().any(|p| !Path::new(p).is_absolute() || p.contains(['*', '?', '\0'])) {
                    return Err("Only full paths can be moved to the Recycle Bin.".into());
                }
                if paths.is_empty() {
                    return Ok(Value::Null);
                }
                if !paths.iter().all(|p| self.folders.may_write(Path::new(p))) {
                    self.allowed(Permission::FileAccess, &format!("Move to the Recycle Bin: {}", paths.join(", ")))?;
                }
                win::recycle(&paths).map(|_| Value::Null)
            }
            ("system", "applications") => {
                Ok(crate::app::apps())
            }
            ("system", "frontmostApplication") => {
                let path = win::program_of(app.host.target_window()).ok_or("There is no other application in front.")?;
                let name = Path::new(&path).file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                Ok(json!({ "name": name, "localizedName": name, "path": path }))
            }
            ("system", "launchCommand") => self.launch_command(args.first().unwrap_or(&Value::Null)).map(|_| Value::Null),
            ("system", "selectedText") => {
                self.allowed(Permission::Selection, "")?;
                let bridge = TextBridge::new();
                let target = bridge.target_from(app.host.target_window()).ok_or("Select text in another app first.")?;
                // Reading may bring the other app to the front for a moment, which hides the panel.
                let found = self.away(self.launch.command.mode == Mode::View, || bridge.read_selection(&target, true));
                found.map_err(String::from)?.map(Value::String).ok_or_else(|| "No text is selected in the app in front.".into())
            }
            ("system", "selectedFinderItems") => {
                self.allowed(Permission::Selection, "")?;
                let files = win::selected_files(app.host.target_window())?.ok_or("Explorer isn't the app in front.")?;
                Ok(files.into_iter().map(|path| json!({ "path": path })).collect())
            }
            ("system", "defaultApplication") => {
                let (name, path) = win::default_app(text(0)).ok_or("No application opens this kind of file.")?;
                Ok(json!({ "name": name, "localizedName": name, "path": path }))
            }
            ("system", "createSnippet") => {
                let given = args.first().unwrap_or(&Value::Null);
                let words = given["text"].as_str().filter(|t| !t.is_empty()).ok_or("The snippet has no text.")?;
                let line = || words.trim().lines().next().unwrap_or("").chars().take(40).collect::<String>();
                let name = given["name"].as_str().filter(|n| !n.is_empty()).map_or_else(line, String::from);
                self.create("snippet", &name, words)?;
                app.host.ask("notes-snippets", "snippets.save", json!({ "snippet": { "name": name, "text": words, "keyword": given["keyword"].as_str() } }))
            }
            ("system", "createQuicklink") => {
                let given = args.first().unwrap_or(&Value::Null);
                let link = given["link"].as_str().filter(|t| !t.is_empty()).ok_or("The quicklink has no link.")?;
                let name = given["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(link);
                self.create("quicklink", name, link)?;
                // Raycast writes {Query}, Niwcast {query}.
                let link = link.replace("{Query}", "{query}");
                app.host.ask("quicklinks", "save", json!({ "name": name, "link": link, "showsInRootSearch": true, "pinned": false }))
            }
            ("oauth", "authorize") => self.authorize(args),
            _ => Err(format!("{api}.{method} is not supported in Niwcast.")),
        }
    }

    /// Snippets and quicklinks are the person's own lists, so they see first what is added.
    fn create(&self, what: &str, name: &str, content: &str) -> Result<(), String> {
        let _one = self.asking.lock().unwrap();
        let yes = self.ask(json!({
            "type": "alert", "title": format!("Create the {what} “{name}”?"), "message": "",
            "detail": content.chars().take(600).collect::<String>(), "primary": "Create", "dismiss": "Cancel",
        }));
        if yes { Ok(()) } else { Err(format!("The {what} was not created.")) }
    }

    fn open(&self, target: &str, application: Option<&str>) -> Result<(), String> {
        if target.trim().is_empty() || target.contains('\0') {
            return Err("There is nothing to open.".into());
        }
        let lower = target.trim().to_ascii_lowercase();
        // Extensions address their launcher by this scheme; Windows would start Raycast with it.
        if let Some(rest) = lower.strip_prefix("raycast://").and(target.trim().get(10..)) {
            let parts: Vec<&str> = rest.split('?').next().unwrap_or("").split('/').collect();
            return match parts[..] {
                ["extensions", _, extension, command] => {
                    self.launch_command(&json!({ "name": command, "extensionName": extension, "type": "userInitiated" }))
                }
                _ => {
                    self.app.host.show_view("command");
                    Ok(())
                }
            };
        }
        let web = lower.starts_with("https://") || lower.starts_with("http://");
        if web && application.is_none_or(str::is_empty) {
            // An address can carry anything the extension read, so a timer may not open one.
            return if self.quiet() { Err("A background refresh can't open a page.".into()) } else { self.app.host.open_url(target.trim()) };
        }
        let application = application.filter(|a| !a.is_empty());
        self.allowed(Permission::Programs, &application.map_or(target.to_owned(), |a| format!("{a} {target}")))?;
        win::open(target, application)
    }

    fn launch_command(&self, options: &Value) -> Result<(), String> {
        let name = options["name"].as_str().ok_or("launchCommand needs a command name.")?;
        let own = self.name();
        let extension = options["extensionName"].as_str().unwrap_or(own);
        let background = options["type"] == "background";
        let launch = self.app.find(extension, name)?.with(options);
        if background {
            if extension != own {
                return Err("Another extension's command can't be started in the background.".into());
            }
            return self.app.start_background(launch);
        }
        if self.quiet() {
            return Err("A background refresh can't open a command.".into());
        }
        if extension != own && !self.launch.background {
            let _one = self.asking.lock().unwrap();
            let (from, to) = (&self.launch.extension.manifest.title, &launch.extension.manifest.title);
            if !self.ask(json!({
                "type": "alert", "title": format!("Let {from} open {}?", launch.command.title),
                "message": format!("That is a command of {to}."), "primary": "Open", "dismiss": "Cancel",
            })) {
                return Err("The command was not opened.".into());
            }
        }
        self.app.open(launch)?;
        self.app.host.show_view("command");
        Ok(())
    }

    /// Shows a file of the selected item in Niwcast's Quick Look, or closes that again.
    pub fn quick_look(&self, path: &str) -> Result<Value, String> {
        let path = plain(&self.readable(path)?).to_string_lossy().into_owned();
        self.app.host.ask("files-system", "quickLookCopied", json!({ "path": path, "toggle": true }))
    }

    /// An image the extension names, as a `data:` address. The page itself can't load anything.
    pub fn image(&self, source: &str) -> Option<String> {
        self.app.image(self.name(), &self.folders, source)
    }
}

impl EngineHost for Session {
    fn log(&self, level: &str, _message: &str) {
        // What an extension logs can hold anything, so only that it did is noted.
        if level == "error" {
            self.app.host.log(&format!("{} logged an error", self.name()));
        }
    }

    fn render(&self, tree: String) {
        self.view.lock().unwrap().tree = tree;
        if self.is_bar() {
            self.app.bar_drawn(self);
        }
        // The page fetches the tree when it is ready for it, so quick changes don't pile up.
        self.emit("render", Value::Null);
    }

    fn failed(&self, message: String) {
        let shown: String = message.chars().take(4000).collect();
        self.view.lock().unwrap().error = Some(shown.clone());
        self.emit("failed", json!(shown));
    }

    fn depth(&self, depth: usize) {
        self.view.lock().unwrap().depth = depth;
        self.emit("depth", json!(depth));
    }

    fn invoke(&self, api: &str, method: &str, args: Vec<Value>, settle: Settle) {
        if let Some(answer) = self.at_once(api, method, &args) {
            return settle.done(answer);
        }
        if self.calls.fetch_add(1, Ordering::Relaxed) >= CALL_LIMIT {
            self.calls.fetch_sub(1, Ordering::Relaxed);
            return settle.done(Err("The extension has too many requests open.".into()));
        }
        let (Some(me), api, method) = (self.me.upgrade(), api.to_owned(), method.to_owned()) else { return };
        std::thread::spawn(move || {
            let answer = me.slowly(&api, &method, &args);
            me.calls.fetch_sub(1, Ordering::Relaxed);
            settle.done(answer);
        });
    }

    fn invoke_sync(&self, api: &str, method: &str, args: Vec<Value>) -> Result<Value, NodeError> {
        self.node.perform(api, method, &args)
    }

    fn ended(&self) {
        self.sockets.close_all();
        let (error, toast) = {
            let mut view = self.view.lock().unwrap();
            view.ended = true;
            let toast = view.toasts.last().and_then(|t| t["title"].as_str()).map(String::from);
            (view.error.clone(), toast)
        };
        self.emit("ended", Value::Null);
        self.app.ended(self, error, toast);
    }
}
