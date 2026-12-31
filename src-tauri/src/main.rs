// Niwcast, a launcher for Windows. Copyright (C) 2026 the Niwcast authors. AGPL-3.0-only.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod calculations;
mod clip_backup;
mod clips;
mod features;
mod general;
mod log;
mod panel;
mod paths;
mod placement;
mod region;
mod results;
mod row_actions;
mod settings;
mod shell;

use crate::{features::Features, log::Log, results::Results, settings::Settings};
use niwcast_feature::{lang, Outcome, Row, Values};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Mutex},
    time::{Duration, Instant},
};
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, State, WindowEvent,
};

pub struct App {
    pub log: Log,
    settings: Mutex<Settings>,
    pub settings_path: PathBuf,
    pub visible: AtomicBool,
    pub results: Results,
    pub features: Features,
    pub opened_at: Mutex<Option<Instant>>,
    pub closed_at: Mutex<Option<Instant>>,
    pub screen: Mutex<panel::Screen>,
    problems: Mutex<Vec<String>>,
}

impl App {
    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Changes the settings and saves them. Nothing changes if saving fails.
    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut current = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = current.clone();
        change(&mut next);
        // A hand edit with a mistake in it would be lost here.
        if std::fs::read_to_string(&self.settings_path).is_ok_and(|text| Settings::parse(&text).is_err()) {
            let _ = std::fs::copy(&self.settings_path, self.settings_path.with_extension("broken.json"));
        }
        next.save(&self.settings_path)?;
        *current = next;
        Ok(())
    }

    /// Takes over settings.json after a person edited it. Returns the settings before and now, or `None` when nothing is new.
    fn read_edit(&self) -> Result<Option<(Settings, Settings)>, String> {
        // Held while reading, so a change made in the app meanwhile isn't mistaken for an edit.
        let mut current = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(text) = std::fs::read_to_string(&self.settings_path) else { return Ok(None) };
        let next = Settings::parse(&text)?;
        if next == *current {
            return Ok(None);
        }
        let old = std::mem::replace(&mut *current, next.clone());
        Ok(Some((old, next)))
    }

    fn add_problem(&self, problem: String) {
        self.problems.lock().unwrap_or_else(|e| e.into_inner()).push(problem);
    }

    /// What the panel shows: problems from starting, and hotkeys that don't work now.
    fn problems(&self) -> Vec<String> {
        let mut all = self.problems.lock().unwrap_or_else(|e| e.into_inner()).clone();
        all.extend(self.features.settings_window().map(|w| w.problems()).unwrap_or_default());
        all
    }

    /// The panel then opens on the main search, however soon that is.
    pub fn forget_closing(&self) {
        *self.closed_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

#[tauri::command]
fn info(app: AppHandle, state: State<App>) -> Value {
    let settings = state.settings();
    let known: Vec<_> = state.results.own_commands().into_iter().map(|c| (format!("cmd:{}", c.id), c)).chain(state.features.commands()).collect();
    let bar = [&settings.bar_button1, &settings.bar_button2, &settings.bar_button3, &settings.bar_button4];
    let bar = bar.into_iter().filter_map(|wanted| known.iter().find(|(id, _)| id == wanted));
    let bar: Vec<Value> = bar.map(|(id, c)| json!({ "id": id, "title": results::shown_names(id, c).0, "symbol": c.symbol })).collect();
    json!({
        "language": lang::code(),
        "appearance": settings.appearance,
        "compact": settings.is_compact(),
        "compactWidgets": settings.compact_widgets,
        "dragToMove": settings.drag_to_move,
        "iconStyle": settings.icon_style,
        "bar": bar,
        "animations": settings.animations,
        "version": env!("CARGO_PKG_VERSION"),
        "hotkey": settings.hotkey,
        "clipboardHistory": settings.clipboard_history,
        "emojiSearch": settings.emoji_search,
        "emojiColumns": state.results.columns(),
        "escapeCloses": settings.escape_key == "closeAndPopToRoot",
        // Its other commands only exist while AI is on.
        "asksAi": state.features.commands().iter().any(|(id, _)| id == "f:ai/quick-ai"),
        "problems": state.problems(),
        "features": state.features.pages(&app),
    })
}

/// A row with the name and the key caps the person gave it.
#[derive(serde::Serialize)]
struct Shown {
    #[serde(flatten)]
    row: Row,
    alias: Option<String>,
    hotkey: Option<Vec<String>>,
}

#[tauri::command(async)]
fn search(state: State<App>, view: String, query: String, filter: Option<String>) -> Result<Vec<Shown>, String> {
    let start = std::time::Instant::now();
    let rows = state.results.search(&state.features, &view, &query, filter.as_deref().unwrap_or("all"))?;
    // Length only: what was typed stays out of the log.
    state.log.write(format!(
        "search view={view} chars={} rows={} ms={:.1}",
        query.chars().count(),
        rows.len(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    let named = view == "root";
    Ok(rows.into_iter().map(|row| shown(&state, row, named)).collect())
}

fn shown(state: &App, row: Row, named: bool) -> Shown {
    let key = results::command_key(&row.id);
    let window = state.features.settings_window().filter(|_| named);
    let (alias, hotkey) = window.map_or((None, None), |w| (w.alias(&key), w.shortcut(&key)));
    Shown { row, alias, hotkey }
}

/// The one row that `Outcome::Ask` is about.
#[tauri::command(async)]
fn row(state: State<App>, id: String) -> Option<Shown> {
    state.results.row_by_id(&state.features, &id).map(|row| shown(&state, row, true))
}

#[tauri::command(async)]
fn run(
    app: AppHandle,
    state: State<App>,
    id: String,
    action: String,
    query: String,
    // Never logged: a field can hold a password.
    values: Option<Values>,
) -> Result<Outcome, String> {
    let kind = id.split(':').next().unwrap_or_default().to_string();
    let done = state.results.run(&app, &id, &action, &query, &values.unwrap_or_default(), true);
    if let Ok(Outcome::View(view)) = &done {
        panel::opened_by(&state, &id, view);
    }
    match &done {
        Ok(_) => state.log.write(format!("run kind={kind} action={action} ok")),
        Err(e) => state.log.write(format!("run kind={kind} action={action} failed: {e}")),
    }
    if matches!(done, Ok(Outcome::Close)) {
        panel::hide(&app, "action");
    }
    done
}

#[tauri::command(async)]
fn icon(state: State<App>, id: String) -> Option<String> {
    state.results.icon(&state.features, &id)
}

/// What the clipboard page shows beside the list for the selected entry.
#[tauri::command(async)]
fn clip_detail(state: State<App>, id: String) -> Option<Value> {
    state.results.clip_detail(&id)
}

/// What the clipboard page does with an entry. See `Results::clip_tool`.
#[tauri::command(async)]
fn clip_tool(app: AppHandle, state: State<App>, id: String, tool: String, value: Value) -> Result<Value, String> {
    let done = state.results.clip_tool(&app, &id, &tool, value);
    state.log.write(format!("clip {tool} {}", if done.is_ok() { "ok" } else { "failed" }));
    done
}

/// From a feature's own page.
#[tauri::command(async)]
fn feature_call(state: State<App>, area: String, method: String, args: Value) -> Result<Value, String> {
    let opened = (area == "quicklinks" && method == "open").then(|| args["id"].as_str().map(String::from)).flatten();
    let done = state.features.call(&area, &method, args)?;
    if let Some(id) = opened.filter(|_| done["kind"] == "close") {
        // Opening one from its own list counts for the ranking too.
        state.results.used("", &id, true);
    }
    Ok(done)
}

/// Puts the app's own settings to work, at start and after each change.
pub fn follow_settings(app: &AppHandle) {
    let state = app.state::<App>();
    let settings = state.settings();
    if let Some(problem) = state.results.follow(&settings) {
        state.add_problem(problem);
    }
    state.results.refresh_items(&state.features);
    if let Some(tray) = app.tray_by_id("tray") {
        let _ = tray.set_visible(settings.tray_icon);
        if let Ok(menu) = tray_menu(app, settings.clipboard_history) {
            let _ = tray.set_menu(Some(menu));
        }
    }
    panel::apply_look(app);
}

/// Follows edits of settings.json while Niwcast runs.
fn watch_settings(app: AppHandle) {
    let read = move || {
        let state = app.state::<App>();
        let stamp = || std::fs::metadata(&state.settings_path).and_then(|m| Ok((m.modified()?, m.len()))).ok();
        let mut seen = stamp();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = stamp();
            if now == seen {
                continue;
            }
            // Some editors empty the file first and write it a moment later.
            std::thread::sleep(Duration::from_millis(100));
            seen = stamp();
            match state.read_edit() {
                Ok(None) => {}
                Ok(Some((old, new))) => {
                    state.log.write("settings.json was edited");
                    if let Some(unknown) = new.unknown_since(&old) {
                        features::toast(&app, &unknown);
                    }
                    if old.app_folders != new.app_folders {
                        state.results.rescan(&app);
                    }
                    state.features.tell_changes(&app, &old, &new);
                    follow_settings(&app);
                    state.features.refresh_settings_window(&app);
                }
                Err(e) => {
                    state.log.write("settings.json was edited and can't be read");
                    features::toast(&app, &e);
                }
            }
        }
    };
    std::thread::spawn(read);
}

/// Tinycast (AGPL-3.0): App/MenuBarItem.swift
fn tray_menu(app: &AppHandle, clipboard: bool) -> tauri::Result<Menu<tauri::Wry>> {
    let updates = app.state::<App>().features.settings_window().is_some_and(|w| w.has_updates());
    let menu = Menu::new(app)?;
    for (id, title, shown) in [
        ("open", "Open Niwcast", true),
        ("clipboard", "Clipboard History", clipboard),
        ("", "", true),
        ("updates", "Check for Updates…", updates),
        ("sponsor", "Support Niwcast…", true),
        ("settings", "Settings…", true),
        ("", "", true),
        ("quit", "Quit", true),
    ] {
        match (shown, id) {
            (false, _) => {}
            (_, "") => menu.append(&PredefinedMenuItem::separator(app)?)?,
            _ => menu.append(&MenuItem::with_id(app, id, lang::tr(title), true, None::<&str>)?)?,
        }
    }
    Ok(menu)
}

fn tray_pressed(app: &AppHandle, id: &str) {
    if id == "quit" {
        return app.exit(0);
    }
    if id == "open" {
        return panel::show(app, "tray");
    }
    if id == "clipboard" {
        return panel::show_view(app, "clipboard", "tray");
    }
    let Some(window) = app.state::<App>().features.settings_window().cloned() else { return };
    let updates = id == "updates";
    let page = if id == "settings" { "general" } else { "about" };
    std::thread::spawn(move || if updates { window.look_for_updates() } else { window.show(page) });
}

/// A `niwcast://` address among a launch's arguments. Everything else there is ignored.
fn link_in(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().skip(1).find(|a| a.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("niwcast:")))
}

fn launched_again(app: &AppHandle, args: Vec<String>) {
    let app = app.clone();
    std::thread::spawn(move || match (link_in(args), app.state::<App>().features.settings_window()) {
        (Some(link), Some(window)) => window.open_link(&link),
        _ => panel::show(&app, "second launch"),
    });
}

#[tauri::command]
fn hide(app: AppHandle, state: State<App>, start_over: Option<bool>) {
    panel::hide(&app, "Esc");
    if start_over == Some(true) {
        state.forget_closing();
    }
}

/// The page shows this screen now.
#[tauri::command]
fn viewing(state: State<App>, view: String) {
    panel::lock_screen(&state).now = view;
}

/// The slim bar grew or shrank. `widgets` is the height of what it shows under the search field.
#[tauri::command]
fn slim(app: AppHandle, on: bool, widgets: Option<f64>) {
    panel::resize(&app, on, widgets);
}

/// The person drags the panel by its search bar: `start`, `move` and `end`. `by` is how far the pointer went before `start`.
#[tauri::command]
fn drag(app: AppHandle, phase: String, by: Option<(f64, f64)>) {
    let _ = panel::drag(&app, &phase, by.unwrap_or_default());
}

#[tauri::command]
fn panel_drawn(app: AppHandle) {
    panel::unveil(&app);
}

#[tauri::command]
fn panel_rested(app: AppHandle) {
    panel::rested(&app);
}

#[tauri::command]
fn ui_ready(state: State<App>) {
    state.log.write("ui ready");
}

fn main() {
    let mut context = tauri::generate_context!();
    if paths::is_test() {
        // Runs beside the person's own copy, with its own browser folder: a second launch reaches the copy of its kind.
        context.config_mut().identifier.push_str(".test");
    }
    tauri::Builder::default()
        // First, so a second launch opens the running panel and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, _| launched_again(app, args)))
        .invoke_handler(tauri::generate_handler![info, search, icon, clip_detail, clip_tool, run, row, hide, viewing, slim, drag, ui_ready, panel_drawn, panel_rested, feature_call, features::fit_window])
        .setup(|app| {
            let handle = app.handle().clone();
            let log = Log::open(&paths::logs(&handle));
            let settings_path = paths::config(&handle).join("settings.json");
            let (settings, problem) = Settings::load(&settings_path);
            let problems: Vec<String> = problem.into_iter().collect();
            log.write(format!("start version={} pid={}", env!("CARGO_PKG_VERSION"), std::process::id()));

            // Its menu comes with the settings, in `follow_settings`.
            let mut tray = TrayIconBuilder::with_id("tray")
                .tooltip("Niwcast")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| tray_pressed(app, event.id.as_ref()))
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        panel::show(tray.app_handle(), "tray");
                    }
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;

            let results = Results::start(app.handle(), &log);
            app.manage(App {
                log,
                settings: Mutex::new(settings),
                settings_path,
                visible: AtomicBool::new(false),
                results,
                features: Features::default(),
                problems: Mutex::new(problems),
                opened_at: Mutex::default(),
                closed_at: Mutex::default(),
                screen: Mutex::default(),
            });
            let state = app.state::<App>();
            state.results.lend_clipboard(&handle);
            state.features.load(&handle);
            state.results.take_quicklinks(&state.features);
            follow_settings(&handle);
            state.results.scan(&handle);
            watch_settings(handle.clone());
            std::thread::spawn(move || {
                let state = handle.state::<App>();
                let window = state.features.settings_window();
                // Before it runs: afterwards the welcome guide counts as shown.
                let welcomes = window.is_some_and(|w| !w.is_onboarded());
                if let Some(window) = window {
                    window.started();
                }
                // Someone who starts Niwcast wants to see it. At login it stays out of the way, even while another
                // program holds its shortcut: the panel says so when it is opened.
                let at_login = std::env::args().any(|a| a == niwcast_settings::AT_LOGIN);
                let wanted = !welcomes || !state.problems().is_empty() || std::env::args().any(|a| a == "--show");
                match (link_in(std::env::args()), window) {
                    (Some(link), Some(window)) => window.open_link(&link),
                    _ if wanted && !at_login => {
                        panel::show(&handle, "startup");
                    }
                    _ => {}
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // A feature's own window closes and loses focus like any other.
            _ if window.label() != "panel" => {}
            WindowEvent::Focused(false) => panel::lost_focus(window.app_handle()),
            // Alt+F4 closes the panel, not the launcher.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                panel::hide(window.app_handle(), "close request");
            }
            _ => {}
        })
        .build(context)
        .expect("Niwcast could not start")
        .run(|app, event| match event {
            // Closing a feature's window must not quit the launcher. Only `app.exit` does.
            RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            RunEvent::Exit => app.state::<App>().features.stop(),
            _ => {}
        });
}
