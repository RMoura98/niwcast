// Niwcast, a launcher for Windows. Copyright (C) 2026 the Niwcast authors. AGPL-3.0-only.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod log;
mod panel;
mod results;
mod settings;

use crate::{
    log::Log,
    results::{Outcome, Results, Row},
    settings::Settings,
};
use serde::Serialize;
use std::{path::PathBuf, sync::atomic::AtomicBool};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub struct App {
    pub log: Log,
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub visible: AtomicBool,
    pub results: Results,
    /// Shown in the panel, such as a hotkey another app holds.
    pub problems: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Info {
    version: &'static str,
    hotkey: String,
    problems: Vec<String>,
}

#[tauri::command]
fn info(state: State<App>) -> Info {
    Info {
        version: env!("CARGO_PKG_VERSION"),
        hotkey: state.settings.hotkey.clone(),
        problems: state.problems.clone(),
    }
}

#[tauri::command(async)]
fn search(state: State<App>, view: String, query: String) -> Vec<Row> {
    let start = std::time::Instant::now();
    let rows = state.results.search(&view, &query);
    // Length only: what was typed stays out of the log.
    state.log.write(format!(
        "search view={view} chars={} rows={} ms={:.1}",
        query.chars().count(),
        rows.len(),
        start.elapsed().as_secs_f64() * 1000.0
    ));
    rows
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
    state.results.icon(&id)
}

#[tauri::command]
fn hide(app: AppHandle) {
    panel::hide(&app, "Esc");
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
        .invoke_handler(tauri::generate_handler![info, search, icon, run, hide, ui_ready])
        .setup(|app| {
            let handle = app.handle().clone();
            let log = Log::open(&app.path().app_log_dir()?);
            let settings_path = app.path().app_config_dir()?.join("settings.json");
            let (settings, problem) = Settings::load(&settings_path);
            let mut problems: Vec<String> = problem.into_iter().collect();
            log.write(format!("start version={} pid={}", env!("CARGO_PKG_VERSION"), std::process::id()));

            let hotkey = settings.hotkey.clone();
            match app.global_shortcut().on_shortcut(hotkey.as_str(), |app, _, event| {
                if event.state == ShortcutState::Pressed {
                    panel::toggle(app, "hotkey");
                }
            }) {
                Ok(()) => log.write(format!("hotkey {hotkey} registered")),
                Err(e) => {
                    log.write(format!("hotkey {hotkey} failed: {e}"));
                    problems.push(format!("{hotkey} is not available. Choose another shortcut in Settings."));
                }
            }

            let open = MenuItem::with_id(app, "open", "Open Niwcast", true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open, &quit])?;
            let mut tray = TrayIconBuilder::with_id("tray")
                .tooltip("Niwcast")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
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
            let show_now = !problems.is_empty() || std::env::args().any(|a| a == "--show");
            app.manage(App { log, settings, settings_path, visible: AtomicBool::new(false), results, problems });
            app.state::<App>().results.scan(&handle);
            if show_now {
                panel::show(&handle, "startup");
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(false) => {
                if window.state::<App>().settings.hide_on_blur {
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
        .run(tauri::generate_context!())
        .expect("Niwcast could not start");
}
