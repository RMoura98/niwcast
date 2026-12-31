//! Loads the feature crates and gives each one its own `Host`.
use crate::{
    panel,
    settings::{merge, save},
    App,
};
use niwcast_feature::{Command, Feature, Host, HostRef, LinkInput, Outcome, Result, Row, Tone, Value, Values, Window};
use niwcast_windows as windows;
use serde_json::json;
use std::{
    fs,
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, OnceLock, RwLock,
    },
    time::Duration,
};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

type Create = fn(HostRef) -> Result<Box<dyn Feature>>;

/// Every area that is joined. Add one line for each.
const AREAS: &[(&str, Create)] = &[
    ("files-system", niwcast_files_system::create),
    ("navigation", niwcast_navigation::create),
    ("notes-snippets", niwcast_notes_snippets::create),
    ("quicklinks", niwcast_quicklinks::create),
    ("dictation", niwcast_dictation::create),
    // Not in the first version. With this line back the area runs again, and Settings needs its old page: see crates/extensions/README.md.
    // ("extensions", niwcast_extensions::create),
    ("ai", niwcast_ai::create),
    ("calendar-widgets", niwcast_calendar_widgets::create),
];

struct Loaded {
    id: &'static str,
    feature: std::result::Result<Box<dyn Feature>, String>,
}

#[derive(Default)]
pub struct Features {
    loaded: OnceLock<Vec<Loaded>>,
    commands: RwLock<Vec<(String, Command)>>,
    settings_window: OnceLock<niwcast_settings::Settings>,
}

impl Features {
    /// Runs once, after `App` is in place, because a feature may use its host straight away.
    pub fn load(&self, app: &AppHandle) {
        let state = app.state::<App>();
        let links = AppHost { app: app.clone(), area: "quicklinks" }.data_dir();
        if let Err(e) = niwcast_quicklinks::adopt(&crate::paths::config(app).join("quicklinks.json"), &links) {
            state.log.write(format!("earlier quicklinks not taken over: {e}"));
        }
        let loaded = AREAS.iter().map(|&(id, create)| {
            let host = Arc::new(AppHost { app: app.clone(), area: id });
            let feature = fs::create_dir_all(host.data_dir()).map_err(|e| e.to_string()).and_then(|_| create(host));
            match &feature {
                Ok(_) => state.log.write(format!("feature {id} loaded")),
                Err(e) => state.log.write(format!("feature {id} failed: {e}")),
            }
            Loaded { id, feature }
        });
        let mut loaded: Vec<Loaded> = loaded.collect();
        loaded.push(self.load_settings_window(app));
        let _ = self.loaded.set(loaded);
        for (id, feature) in self.each() {
            feature.settings_changed(&self.settings(app, id));
        }
        self.read_commands();
    }

    /// It holds every hotkey and shows the other areas, so it needs more than a `Host`.
    fn load_settings_window(&self, app: &AppHandle) -> Loaded {
        const ID: &str = "settings";
        let host = Arc::new(AppHost { app: app.clone(), area: ID });
        let shell = Arc::new(crate::shell::AppShell(app.clone()));
        let made = fs::create_dir_all(host.data_dir()).map_err(|e| e.to_string());
        let feature = made.and_then(|_| niwcast_settings::create(host, shell)).map(|window| {
            let _ = self.settings_window.set(window.clone());
            Box::new(window) as Box<dyn Feature>
        });
        if let Err(e) = &feature {
            app.state::<App>().log.write(format!("feature {ID} failed: {e}"));
        }
        Loaded { id: ID, feature }
    }

    pub fn settings_window(&self) -> Option<&niwcast_settings::Settings> {
        self.settings_window.get()
    }

    /// Commands, apps or settings changed outside the settings window. On its own thread, because it asks
    /// every feature for its settings and the caller may hold a lock that needs.
    pub fn refresh_settings_window(&self, app: &AppHandle) {
        let app = app.clone();
        std::thread::spawn(move || {
            if let Some(window) = app.state::<App>().features.settings_window() {
                window.refresh();
            }
        });
    }

    /// Every area but the settings window, for that window.
    pub fn areas(&self, app: &AppHandle) -> Vec<niwcast_settings::shell::Area> {
        let all = self.commands();
        let area = |(id, feature): (&'static str, &dyn Feature)| {
            let prefix = format!("f:{id}/");
            let mine = all.iter().filter(|(full, _)| full.starts_with(&prefix)).map(|(_, c)| c.clone());
            niwcast_settings::shell::Area {
                id: id.into(),
                title: title(id),
                commands: mine.collect(),
                schema: feature.settings_schema(),
                settings: self.settings(app, id),
                collections: feature.collections(),
            }
        };
        self.each().filter(|(id, _)| *id != "settings").map(area).collect()
    }

    pub fn export(&self, area: &str, collection: &str) -> Result<std::collections::BTreeMap<String, Value>> {
        self.get(area)?.export(collection)
    }

    pub fn import(&self, area: &str, collection: &str, key: &str, value: Option<&Value>) -> Result {
        self.get(area)?.import(collection, key, value)
    }

    pub fn restore(&self, area: &str, collection: &str, key: &str, value: &Value) -> Result {
        self.get(area)?.restore(collection, key, value)
    }

    fn each(&self) -> impl Iterator<Item = (&'static str, &dyn Feature)> {
        self.loaded.get().into_iter().flatten().filter_map(|l| Some((l.id, l.feature.as_deref().ok()?)))
    }

    fn get(&self, area: &str) -> Result<&dyn Feature> {
        match self.loaded.get().into_iter().flatten().find(|l| l.id == area).map(|l| &l.feature) {
            Some(Ok(feature)) => Ok(feature.as_ref()),
            Some(Err(e)) => Err(e.clone()),
            None => Err("That feature is not part of this version.".into()),
        }
    }

    /// `area/rest` to the feature and `rest`.
    fn route<'a>(&self, path: &'a str) -> Result<(&dyn Feature, &'a str)> {
        let (area, rest) = path.split_once('/').ok_or("Unknown result.")?;
        Ok((self.get(area)?, rest))
    }

    fn read_commands(&self) {
        let all = self
            .each()
            .flat_map(|(area, f)| f.commands().into_iter().map(move |c| (format!("f:{area}/{}", c.id), c)))
            .collect();
        *self.commands.write().unwrap_or_else(|e| e.into_inner()) = all;
    }

    /// Full ids, such as `f:notes/search`.
    pub fn commands(&self) -> Vec<(String, Command)> {
        self.commands.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        self.each().flat_map(|(area, f)| f.search(query).into_iter().map(move |r| own(area, r))).collect()
    }

    pub fn home_rows(&self) -> Vec<Row> {
        self.each().flat_map(|(area, f)| f.home_rows().into_iter().map(move |r| own(area, r))).collect()
    }

    pub fn rows(&self, view: &str, query: &str) -> Result<Vec<Row>> {
        let (feature, name) = self.route(view)?;
        let area = feature.id();
        Ok(feature.rows(name, query)?.into_iter().map(|r| own(area, r)).collect())
    }

    pub fn run(&self, path: &str, action: &str, query: &str) -> Result<Outcome> {
        self.run_with(path, action, query, &Values::new())
    }

    pub fn run_with(&self, path: &str, action: &str, query: &str, values: &Values) -> Result<Outcome> {
        let (feature, id) = self.route(path)?;
        let done = if values.is_empty() { feature.run(id, action, query) } else { feature.run_with(id, action, query, values) };
        Ok(outside(feature.id(), done?))
    }

    /// Whether a link may give this command that input.
    pub fn takes(&self, path: &str, input: &LinkInput) -> bool {
        self.route(path).is_ok_and(|(feature, id)| feature.takes(id, input))
    }

    /// `None` when the feature has nothing of its own to do with it.
    pub fn run_from_link(&self, path: &str, input: &LinkInput) -> Result<Option<Outcome>> {
        let (feature, id) = self.route(path)?;
        Ok(feature.run_from_link(id, input)?.map(|done| outside(feature.id(), done)))
    }

    pub fn icon(&self, path: &str) -> Option<Vec<u8>> {
        let (feature, id) = self.route(path).ok()?;
        feature.icon(id)
    }

    pub fn call(&self, area: &str, method: &str, args: Value) -> Result<Value> {
        self.get(area)?.call(method, args)
    }

    pub fn settings(&self, app: &AppHandle, area: &str) -> Value {
        let defaults = self.get(area).map_or_else(|_| json!({}), |f| f.default_settings());
        merge(defaults, app.state::<App>().settings().features.get(area))
    }

    pub fn save_settings(&self, app: &AppHandle, area: &str, settings: Value) -> Result {
        if !settings.is_object() {
            return Err("Settings must be an object.".into());
        }
        app.state::<App>().change_settings(|s| {
            s.features.insert(area.into(), settings);
        })?;
        if let Ok(feature) = self.get(area) {
            feature.settings_changed(&self.settings(app, area));
        }
        Ok(())
    }

    /// Which areas ship `view.js` and `style.css`.
    /// Tells the areas whose settings a person changed in the file.
    pub fn tell_changes(&self, app: &AppHandle, old: &crate::settings::Settings, new: &crate::settings::Settings) {
        for (id, feature) in self.each() {
            if old.features.get(id) != new.features.get(id) {
                feature.settings_changed(&self.settings(app, id));
            }
        }
    }

    pub fn pages(&self, app: &AppHandle) -> Vec<Value> {
        let has = |id: &str, file: &str| app.asset_resolver().get(format!("features/{id}/{file}")).is_some();
        self.each()
            .map(|(id, _)| json!({ "id": id, "view": has(id, "view.js"), "style": has(id, "style.css") }))
            .collect()
    }

    pub fn stop(&self) {
        self.each().for_each(|(_, f)| f.stop());
    }
}

/// On its own thread: a feature may call this while it holds a lock that `commands()` needs.
pub fn commands_changed(app: &AppHandle, area: &str) {
    let (app, area) = (app.clone(), area.to_string());
    std::thread::spawn(move || {
        let state = app.state::<App>();
        state.features.read_commands();
        if area == "quicklinks" {
            state.results.take_quicklinks(&state.features);
        }
        state.features.refresh_settings_window(&app);
        state.results.refresh_items(&state.features);
        state.log.write(format!("feature {area} changed its commands"));
        let _ = app.emit("look-changed", ());
    });
}

/// `notes-snippets` as `Notes and Snippets`.
fn title(id: &str) -> String {
    let word = |w: &str| if w == "ai" { "AI".into() } else { w[..1].to_uppercase() + &w[1..] };
    id.split('-').map(word).collect::<Vec<_>>().join(" and ")
}

/// What a feature says of its own views and rows, as the app names them.
fn outside(area: &str, done: Outcome) -> Outcome {
    match done {
        // The main search has quicklinks as rows of their own.
        Outcome::Ask { id, values } if area == "quicklinks" => Outcome::Ask { id: format!("link:{id}"), values },
        Outcome::Ask { id, values } => Outcome::Ask { id: format!("f:{area}/{id}"), values },
        Outcome::View(view) => Outcome::View(format!("{area}/{view}")),
        other => other,
    }
}

fn own(area: &str, mut row: Row) -> Row {
    row.id = format!("f:{area}/{}", row.id);
    if row.actions.is_empty() {
        row.actions.push(niwcast_feature::Action::new("open", "Open", "Enter"));
    }
    row
}

struct AppHost {
    app: AppHandle,
    area: &'static str,
}

impl AppHost {
    fn secrets_path(&self) -> PathBuf {
        secrets_path(&self.app, self.area)
    }
}

fn secrets_path(app: &AppHandle, area: &str) -> PathBuf {
    crate::paths::data(app).join("secrets").join(format!("{area}.bin"))
}

type Secrets = std::collections::BTreeMap<String, String>;

fn read_secrets(path: &Path) -> Secrets {
    fs::read(path)
        .ok()
        .and_then(|b| windows::unprotect(&b).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// One at a time, so two saves cannot lose each other's change.
static SECRETS: Mutex<()> = Mutex::new(());

impl Host for AppHost {
    fn data_dir(&self) -> PathBuf {
        crate::paths::data(&self.app).join("features").join(self.area)
    }

    fn settings(&self) -> Value {
        self.app.state::<App>().features.settings(&self.app, self.area)
    }

    fn save_settings(&self, settings: Value) -> Result {
        let features = &self.app.state::<App>().features;
        features.save_settings(&self.app, self.area, settings)?;
        if self.area != "settings" {
            features.refresh_settings_window(&self.app);
        }
        Ok(())
    }

    fn secret(&self, name: &str) -> Option<String> {
        let _guard = SECRETS.lock();
        read_secrets(&self.secrets_path()).remove(name)
    }

    fn set_secret(&self, name: &str, value: Option<&str>) -> Result {
        set_secret(&self.app, self.area, name, value)
    }

    fn emit(&self, event: &str, payload: Value) {
        let _ = self.app.emit("feature", json!({ "area": self.area, "event": event, "payload": &payload }));
        if event == "home" {
            let _ = self.app.emit("results-changed", "root");
        }
        if event == "app-uninstalled" {
            self.app.state::<App>().results.after_uninstall(&self.app);
        }
        if let ("command-gone", Some(id)) = (event, payload.as_str()) {
            if let Some(window) = self.app.state::<App>().features.settings_window() {
                window.forget(&format!("{}:{id}", self.area));
            }
        }
    }

    fn commands_changed(&self) {
        commands_changed(&self.app, self.area);
    }

    fn log(&self, message: &str) {
        self.app.state::<App>().log.write(format!("[{}] {message}", self.area));
    }

    fn ask(&self, area: &str, method: &str, args: Value) -> Result<Value> {
        self.app.state::<App>().features.call(area, method, args)
    }

    fn toast(&self, message: &str) {
        toast(&self.app, message);
    }

    fn toast_as(&self, tone: Tone, message: &str) {
        toast_as(&self.app, tone, message);
    }

    fn show_view(&self, view: &str) {
        panel::show_view(&self.app, &format!("{}/{view}", self.area), self.area);
    }

    fn hide_panel(&self) {
        panel::hide(&self.app, self.area);
    }

    fn open_window(&self, window: Window) -> Result {
        let label = self.label(&window.name)?;
        if let Some(open) = self.app.get_webview_window(&label) {
            // One that is still being fitted shows itself.
            if window.height <= 0.0 && !open.is_visible().unwrap_or(true) {
                return Ok(());
            }
            return open.show().and_then(|_| open.set_focus()).map_err(|e| e.to_string());
        }
        let fits = window.height <= 0.0;
        let page = Path::new(&window.page);
        if !page.components().all(|c| matches!(c, Component::Normal(_))) {
            return Err("That page is outside the feature's folder.".into());
        }
        let url = WebviewUrl::App(format!("features/{}/{}", self.area, window.page).into());
        let zoom = zoom_of(&self.app, &label);
        // One that can be resized may come back with the size it had, so only its contents grow.
        let grow = if window.resizable && !fits { 1.0 } else { zoom };
        let glass = panel::glass(&self.app).filter(|_| !window.transparent);
        let place = window.remember.then(|| self.data_dir().join(format!("window-{}.json", window.name)));
        let left = place.as_deref().and_then(Left::read);
        let (width, height) = left.as_ref().map_or((window.width, window.height), |l| (l.width, l.height));
        let mut builder = WebviewWindowBuilder::new(&self.app, label, url)
            .title(&window.title)
            .inner_size(width * grow, if fits { 200.0 } else { height * grow })
            .resizable(window.resizable)
            .always_on_top(window.always_on_top)
            .focused(window.focus)
            .focusable(window.focus)
            .transparent(window.transparent || glass.is_some())
            .shadow(!window.transparent)
            .decorations(false)
            .skip_taskbar(!window.decorations)
            .visible(false);
        if glass.is_some() {
            builder = builder.initialization_script("window.niwcastGlass = true;");
        } else if !window.transparent {
            // Before the page has drawn, the window would flash white.
            let state = self.app.state::<App>();
            let light = match state.settings().appearance.as_str() {
                "system" => self.app.get_webview_window("panel").and_then(|w| w.theme().ok()) == Some(tauri::Theme::Light),
                chosen => chosen == "light",
            };
            let shade = if light { 0xf7 } else { 0x1f };
            builder = builder.background_color(tauri::window::Color(shade, shade, shade, 255));
        }
        if window.decorations {
            let bar = json!({ "title": window.title, "resizable": window.resizable });
            builder = builder.initialization_script(format!("window.niwcastBar = {bar};"));
        }
        if let Some((w, h)) = window.minimum {
            builder = builder.min_inner_size(w, h);
        }
        if window.position.is_none() {
            builder = builder.center();
        }
        let built = builder.build().map_err(|e| e.to_string())?;
        let (app, area, name) = (self.app.clone(), self.area, window.name.clone());
        built.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let (app, name) = (app.clone(), name.clone());
                std::thread::spawn(move || {
                    if let Ok(feature) = app.state::<App>().features.get(area) {
                        feature.window_closed(&name);
                    }
                });
            }
        });
        let _ = built.set_zoom(zoom);
        if let Some(Err(e)) = glass.map(|glass| built.set_effects(glass)) {
            self.log(&format!("glass look failed: {e}"));
        }
        if let Some((x, y)) = window.position {
            let _ = built.set_position(PhysicalPosition::new(x, y));
        }
        if let Some(l) = left {
            l.apply(&built);
        }
        if let Some(path) = place {
            Left::follow(&built, path);
        }
        #[cfg(windows)]
        if !window.transparent {
            if let Ok(handle) = built.hwnd() {
                windows::round_corners(handle.0 as isize);
                windows::set_large_icon(handle.0 as isize);
            }
        }
        if window.decorations && window.resizable {
            follow_bar(&built);
        }
        if fits {
            // A page that never calls `fit()` must not leave an invisible window behind.
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(3));
                if !built.is_visible().unwrap_or(true) {
                    let _ = built.show();
                }
            });
            return Ok(());
        }
        built.show().map_err(|e| e.to_string())?;
        // One that opens after the panel has closed is not in front by itself, and would miss the keyboard.
        if window.focus {
            let _ = built.set_focus();
        }
        Ok(())
    }

    fn close_window(&self, name: &str) {
        if let Some(open) = self.label(name).ok().and_then(|l| self.app.get_webview_window(&l)) {
            let _ = open.close();
        }
    }

    fn target_window(&self) -> isize {
        let state = self.app.state::<App>();
        if state.visible.load(Ordering::SeqCst) {
            state.results.before()
        } else {
            windows::focused_window()
        }
    }

    fn paste_text(&self, text: &str) -> Result {
        let target = self.target_window();
        windows::set_clipboard_text(text)?;
        panel::hide(&self.app, self.area);
        windows::paste_into(target)
    }

    fn copy_text(&self, text: &str) -> Result {
        windows::set_clipboard_text(text)
    }

    fn open_url(&self, url: &str) -> Result {
        windows::open_url(url)
    }

    fn file_url(&self, path: &str) -> Result<String> {
        self.app.asset_protocol_scope().allow_file(path).map_err(|e| e.to_string())?;
        // What convertFileSrc makes in the page.
        let name: String = path
            .bytes()
            .map(|b| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("%{b:02X}") })
            .collect();
        Ok(format!("http://asset.localhost/{name}"))
    }

    fn on_main_thread(&self, work: Box<dyn FnOnce() + Send>) {
        let _ = self.app.run_on_main_thread(work);
    }
}

impl AppHost {
    fn label(&self, name: &str) -> Result<String> {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err("A window name can only have letters, digits, - and _.".into());
        }
        Ok(format!("f-{}-{name}", self.area))
    }
}

pub fn has_secret(app: &AppHandle, area: &str, name: &str) -> bool {
    let _guard = SECRETS.lock();
    read_secrets(&secrets_path(app, area)).contains_key(name)
}

pub fn set_secret(app: &AppHandle, area: &str, name: &str, value: Option<&str>) -> Result {
    let _guard = SECRETS.lock();
    let path = secrets_path(app, area);
    let mut all = read_secrets(&path);
    match value {
        Some(v) => all.insert(name.into(), v.into()),
        None => all.remove(name),
    };
    let json = serde_json::to_vec(&all).map_err(|e| e.to_string())?;
    save(&path, &windows::protect(&json)?)
}

static TOAST: AtomicU64 = AtomicU64::new(0);
static TOAST_WINDOW: Mutex<()> = Mutex::new(());

/// How much larger a window's contents are. Settings keep their size, and the dictation strip has its own.
fn zoom_of(app: &AppHandle, label: &str) -> f64 {
    let own = ["f-settings", "f-dictation"].iter().any(|area| label.starts_with(area));
    if own { 1.0 } else { panel::zoom(app) }
}

/// Shows a message near the bottom of the screen for about two seconds, without taking focus.
pub fn toast(app: &AppHandle, message: &str) {
    toast_as(app, Tone::of(message), message);
}

pub fn toast_as(app: &AppHandle, tone: Tone, message: &str) {
    let mine = TOAST.fetch_add(1, Ordering::SeqCst) + 1;
    let (app, message) = (app.clone(), message.to_string());
    std::thread::spawn(move || {
        let Some(window) = toast_window(&app) else { return };
        let zoom = panel::zoom(&app);
        let _ = window.set_zoom(zoom);
        let _ = window.set_size(LogicalSize::new(460.0 * zoom, 56.0 * zoom));
        let monitor = app
            .cursor_position()
            .ok()
            .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
            .or_else(|| app.primary_monitor().ok().flatten());
        if let (Some(m), Ok(size)) = (monitor, window.outer_size()) {
            let area = m.work_area();
            let _ = window.set_position(PhysicalPosition::new(
                area.position.x + (area.size.width as i32 - size.width as i32) / 2,
                area.position.y + area.size.height as i32 - size.height as i32 - (40.0 * m.scale_factor()) as i32,
            ));
        }
        let _ = window.emit("toast", json!({ "message": message, "tone": tone }));
        let _ = window.show();
        std::thread::sleep(Duration::from_millis(2400));
        if TOAST.load(Ordering::SeqCst) != mine {
            return;
        }
        let _ = window.emit("toast", ());
        std::thread::sleep(Duration::from_millis(200));
        if TOAST.load(Ordering::SeqCst) == mine {
            let _ = window.hide();
        }
    });
}

fn toast_window(app: &AppHandle) -> Option<WebviewWindow> {
    let _guard = TOAST_WINDOW.lock();
    if let Some(window) = app.get_webview_window("toast") {
        return Some(window);
    }
    let (ready, loaded) = std::sync::mpsc::channel();
    let window = WebviewWindowBuilder::new(app, "toast", WebviewUrl::App("toast.html".into()))
        .title("Niwcast message")
        .inner_size(460.0, 56.0)
        .resizable(false)
        .always_on_top(true)
        .focused(false)
        .focusable(false)
        .transparent(true)
        .shadow(false)
        .decorations(false)
        .skip_taskbar(true)
        .visible(false)
        .on_page_load(move |_, load| {
            if load.event() == tauri::webview::PageLoadEvent::Finished {
                let _ = ready.send(());
            }
        })
        .build()
        .ok()?;
    // Linux, where the tests run, stops the whole app when a window that was never shown is asked this.
    #[cfg(windows)]
    let _ = window.set_ignore_cursor_events(true);
    let _ = window.set_size(LogicalSize::new(460.0, 56.0));
    let _ = loaded.recv_timeout(Duration::from_secs(5));
    Some(window)
}

/// How the person left a window: its place in physical pixels, and its size before scaling.
#[derive(serde::Serialize, serde::Deserialize)]
struct Left {
    x: i32,
    y: i32,
    width: f64,
    height: f64,
}
impl Left {
    fn read(path: &Path) -> Option<Self> {
        let left: Self = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
        ((100.0..20_000.0).contains(&left.width) && (100.0..20_000.0).contains(&left.height)).then_some(left)
    }
    /// Only where a screen still is: one that was unplugged would leave the window out of reach.
    fn apply(&self, window: &WebviewWindow) {
        let on = |m: &tauri::Monitor| {
            let (at, size) = (m.position(), m.size());
            let (x, y) = (self.x + 60, self.y + 10);
            (at.x..at.x + size.width as i32).contains(&x) && (at.y..at.y + size.height as i32).contains(&y)
        };
        if window.available_monitors().is_ok_and(|all| all.iter().any(on)) {
            let _ = window.set_position(PhysicalPosition::new(self.x, self.y));
            // The screen it moved to may have another scale.
            let _ = window.set_size(LogicalSize::new(self.width, self.height));
        }
    }
    fn follow(window: &WebviewWindow, path: PathBuf) {
        let own = window.clone();
        window.on_window_event(move |event| {
            if !matches!(event, tauri::WindowEvent::CloseRequested { .. }) || own.is_maximized().unwrap_or(true) || own.is_minimized().unwrap_or(true) {
                return;
            }
            if let (Ok(at), Ok(size), Ok(scale)) = (own.outer_position(), own.inner_size(), own.scale_factor()) {
                let size = size.to_logical::<f64>(scale);
                let left = Left { x: at.x, y: at.y, width: size.width, height: size.height };
                let _ = fs::write(&path, json!(left).to_string());
            }
        });
    }
}

/// Keeps the title bar's maximise button right: its picture, and on Windows the part that offers Snap Layouts.
fn follow_bar(window: &tauri::WebviewWindow) {
    let tell = {
        let window = window.clone();
        move |hover: bool| {
            let maximized = window.is_maximized().unwrap_or(false);
            let _ = window.emit_to(window.label(), "window-bar", json!({ "hover": hover, "maximized": maximized }));
        }
    };
    #[cfg(windows)]
    let place = {
        // Style.css: the bar is 36 high, and Close, 44 wide, is to the right of this button.
        let window = window.clone();
        move || {
            if let (Ok(handle), Ok(scale)) = (window.hwnd(), window.scale_factor()) {
                let pixels = |points: f64| (points * scale).round() as i32;
                windows::place_snap_button(handle.0 as isize, pixels(88.0), pixels(44.0), pixels(36.0));
            }
        }
    };
    #[cfg(windows)]
    {
        let (made, place, tell) = (window.clone(), place.clone(), tell.clone());
        // A window belongs to the thread that makes it.
        let _ = window.run_on_main_thread(move || {
            if let Ok(handle) = made.hwnd() {
                windows::add_snap_button(handle.0 as isize, Box::new(tell));
                place();
            }
        });
    }
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }) {
            #[cfg(windows)]
            place();
            tell(false);
        }
    });
}

/// Gives a feature's window the height of its page. The first time, it also places the window and shows it.
#[tauri::command(async)]
pub fn fit_window(window: tauri::WebviewWindow, height: f64) -> Result {
    if !window.label().starts_with("f-") {
        return Err("Only a feature's own window can be fitted.".into());
    }
    let first = !window.is_visible().unwrap_or(true);
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let width = window.inner_size().map_err(|e| e.to_string())?.to_logical::<f64>(scale).width;
    // The page measures itself before it is enlarged.
    let height = (height * zoom_of(window.app_handle(), window.label())).clamp(40.0, 2000.0).ceil();
    window.set_size(tauri::LogicalSize::new(width, height)).map_err(|e| e.to_string())?;
    if !first {
        return Ok(());
    }
    // As Tinycast's dialogs: on the screen with the pointer, a little above the middle.
    let screen = window.cursor_position().ok().and_then(|p| window.monitor_from_point(p.x, p.y).ok().flatten());
    if let Some(screen) = screen {
        let (area, scale) = (screen.work_area(), screen.scale_factor());
        let x = f64::from(area.position.x) + (f64::from(area.size.width) - width * scale) / 2.0;
        let y = f64::from(area.position.y) + (f64::from(area.size.height) - height * scale) / 2.0 - f64::from(area.size.height) * 0.08;
        let _ = window.set_position(PhysicalPosition::new(x as i32, y.max(f64::from(area.position.y)) as i32));
    }
    window.show().and_then(|_| window.set_focus()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_answers_get_the_apps_names() {
        let ask = |id: &str| Outcome::Ask { id: id.into(), values: Values::new() };
        assert_eq!(outside("quicklinks", ask("quicklink:a")), ask("link:quicklink:a"));
        assert_eq!(outside("files-system", ask("cmd.a")), ask("f:files-system/cmd.a"));
        assert_eq!(outside("ai", Outcome::View("quick".into())), Outcome::View("ai/quick".into()));
        assert_eq!(outside("ai", Outcome::Close), Outcome::Close);
    }
}
