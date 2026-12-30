// Niwcast, a launcher for Windows. Copyright (C) 2026 the Niwcast authors. AGPL-3.0-only.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clips;
mod features;
mod hotkeys;
mod log;
mod panel;
mod paths;
mod region;
mod results;
mod settings;
mod startup;

use crate::{features::Features, log::Log, results::Results, settings::Settings};
use niwcast_feature::{Outcome, Row};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Mutex},
};
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem},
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
    /// Shown in the panel, such as a hotkey another app holds.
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
        next.save(&self.settings_path)?;
        *current = next;
        Ok(())
    }

    fn set_problems(&self, problems: Vec<String>) {
        *self.problems.lock().unwrap_or_else(|e| e.into_inner()) = problems;
    }
}

#[tauri::command]
fn info(app: AppHandle, state: State<App>) -> Value {
    let settings = state.settings();
    json!({
        "appearance": settings.appearance,
        "glass": settings.glass,
        "compact": settings.is_compact(),
        "version": env!("CARGO_PKG_VERSION"),
        "hotkey": settings.hotkey,
        "problems": *state.problems.lock().unwrap_or_else(|e| e.into_inner()),
        "features": state.features.pages(&app),
    })
}

#[tauri::command(async)]
fn search(state: State<App>, view: String, query: String, filter: Option<String>) -> Result<Vec<Row>, String> {
    let start = std::time::Instant::now();
    let rows = state.results.search(&state.features, &view, &query, filter.as_deref().unwrap_or("all"))?;
    // Length only: what was typed stays out of the log.
    state.log.write(format!(
        "search view={view} chars={} rows={} ms={:.1}",
        query.chars().count(),
        rows.len(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    Ok(rows)
}

#[tauri::command(async)]
fn run(
    app: AppHandle,
    state: State<App>,
    id: String,
    action: String,
    query: String,
) -> Result<Outcome, String> {
    let kind = id.split(':').next().unwrap_or_default().to_string();
    let done = state.results.run(&app, &id, &action, &query);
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

/// From a feature's own page.
#[tauri::command(async)]
fn feature_call(state: State<App>, area: String, method: String, args: Value) -> Result<Value, String> {
    state.features.call(&area, &method, args)
}

/// Everything the settings page shows. Secrets are never included.
#[tauri::command(async)]
fn settings_get(app: AppHandle, state: State<App>) -> Value {
    let settings = state.settings();
    let commands: Vec<Value> = results::commands(&state.features)
        .into_iter()
        .map(|(id, title, suggested)| json!({ "keys": settings.shortcuts.get(&id), "id": id, "title": title, "suggested": suggested }))
        .collect();
    json!({
        "general": {
            "hotkey": settings.hotkey,
            "hideOnBlur": settings.hide_on_blur,
            "clipboardHistory": settings.clipboard_history,
            "appearance": settings.appearance,
            "glass": settings.glass,
            "windowMode": settings.window_mode,
            "interfaceSize": settings.interface_size,
            "followCursor": settings.follow_cursor,
            "startWithWindows": startup::is_on(),
        },
        "commands": commands,
        "features": state.features.describe(&app),
    })
}

/// `area` is `general` or a feature. Returns problems to show, such as a hotkey in use.
#[tauri::command(async)]
fn settings_set(app: AppHandle, state: State<App>, area: String, values: Value) -> Result<Vec<String>, String> {
    if area != "general" {
        return state.features.save_settings(&app, &area, values).map(|_| vec![]);
    }
    let text = |key: &str| values.get(key).and_then(Value::as_str).map(str::to_string);
    let flag = |key: &str| values.get(key).and_then(Value::as_bool);
    if let Some(on) = flag("startWithWindows") {
        startup::set(on)?;
    }
    state.change_settings(|s| {
        s.hotkey = text("hotkey").unwrap_or_else(|| s.hotkey.clone());
        s.hide_on_blur = flag("hideOnBlur").unwrap_or(s.hide_on_blur);
        s.clipboard_history = flag("clipboardHistory").unwrap_or(s.clipboard_history);
        s.appearance = text("appearance").unwrap_or_else(|| s.appearance.clone());
        s.glass = flag("glass").unwrap_or(s.glass);
        s.window_mode = text("windowMode").unwrap_or_else(|| s.window_mode.clone());
        s.interface_size = values.get("interfaceSize").and_then(Value::as_f64).unwrap_or(s.interface_size);
        s.follow_cursor = flag("followCursor").unwrap_or(s.follow_cursor);
    })?;
    panel::apply_look(&app);
    Ok(apply_hotkeys(&app, vec![]))
}

/// `keys: null` takes the hotkey away.
#[tauri::command(async)]
fn shortcut_set(app: AppHandle, state: State<App>, id: String, keys: Option<String>) -> Result<Vec<String>, String> {
    state.change_settings(|s| {
        match keys {
            Some(keys) => s.shortcuts.insert(id, keys),
            None => s.shortcuts.remove(&id),
        };
    })?;
    Ok(apply_hotkeys(&app, vec![]))
}

#[tauri::command(async)]
fn secret_set(app: AppHandle, area: String, name: String, value: Option<String>) -> Result<(), String> {
    if area.is_empty() || !area.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Unknown area.".into());
    }
    features::set_secret(&app, &area, &name, value.as_deref())
}

fn apply_hotkeys(app: &AppHandle, mut problems: Vec<String>) -> Vec<String> {
    problems.extend(hotkeys::apply(app));
    app.state::<App>().set_problems(problems.clone());
    problems
}

#[tauri::command]
fn hide(app: AppHandle) {
    panel::hide(&app, "Esc");
}

/// The slim bar grew or shrank.
#[tauri::command]
fn slim(app: AppHandle, on: bool) {
    panel::resize(&app, on);
}

#[tauri::command]
fn ui_ready(state: State<App>) {
    state.log.write("ui ready");
}

fn main() {
    tauri::Builder::default()
        // First, so a second launch opens the running panel and exits.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| panel::show(app, "second launch")))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![info, search, icon, clip_detail, run, hide, slim, ui_ready, feature_call, settings_get, settings_set, shortcut_set, secret_set])
        .setup(|app| {
            let handle = app.handle().clone();
            let log = Log::open(&paths::logs(&handle));
            let settings_path = paths::config(&handle).join("settings.json");
            let (settings, problem) = Settings::load(&settings_path);
            let mut problems: Vec<String> = problem.into_iter().collect();
            log.write(format!("start version={} pid={}", env!("CARGO_PKG_VERSION"), std::process::id()));

            let open = MenuItem::with_id(app, "open", "Open Niwcast", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let startup = CheckMenuItem::with_id(app, "startup", "Start with Windows", true, startup::is_on(), None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &startup, &quit])?;
            let mut tray = TrayIconBuilder::with_id("tray")
                .tooltip("Niwcast")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(move |app, event| match event.id.as_ref() {
                    "startup" => {
                        if let Err(e) = startup::set(!startup::is_on()) {
                            app.state::<App>().log.write(format!("start with Windows failed: {e}"));
                        }
                        let _ = startup.set_checked(startup::is_on());
                    }
                    "open" => panel::show(app, "tray"),
                    "quit" => app.exit(0),
                    _ => {}
                })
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

            let results = Results::start(app.handle(), &settings, &log, &mut problems);
            app.manage(App {
                log,
                settings: Mutex::new(settings),
                settings_path,
                visible: AtomicBool::new(false),
                results,
                features: Features::default(),
                problems: Mutex::default(),
            });
            let state = app.state::<App>();
            state.results.lend_clipboard(&handle);
            state.features.load(&handle);
            state.results.refresh_items(&state.features);
            let problems = apply_hotkeys(&handle, problems);
            state.results.scan(&handle);
            panel::apply_look(&handle);
            let show_now = !problems.is_empty() || std::env::args().any(|a| a == "--show");
            if show_now {
                panel::show(&handle, "startup");
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            // A feature's own window closes and loses focus like any other.
            _ if window.label() != "panel" => {}
            WindowEvent::Focused(false) => {
                if window.state::<App>().settings().hide_on_blur {
                    panel::hide(window.app_handle(), "focus loss");
                }
            }
            // Alt+F4 closes the panel, not the launcher.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                panel::hide(window.app_handle(), "close request");
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("Niwcast could not start")
        .run(|app, event| match event {
            // Closing a feature's window must not quit the launcher. Only `app.exit` does.
            RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            RunEvent::Exit => app.state::<App>().features.stop(),
            _ => {}
        });
}
