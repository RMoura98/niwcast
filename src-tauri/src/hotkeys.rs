//! The panel's hotkey and the ones given to commands.
use crate::{features, panel, App};
use niwcast_feature::Outcome;
use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

/// Registers every hotkey again. Returns what could not be registered, in plain words.
pub fn apply(app: &AppHandle) -> Vec<String> {
    let state = app.state::<App>();
    let settings = state.settings();
    let mut problems = vec![];
    let shortcuts = app.global_shortcut();
    if let Err(e) = shortcuts.unregister_all() {
        state.log.write(format!("hotkeys not cleared: {e}"));
    }
    let keys = &settings.hotkey;
    match shortcuts.on_shortcut(keys.as_str(), |app, _, event| {
        if event.state == ShortcutState::Pressed {
            panel::toggle(app, "hotkey");
        }
    }) {
        Ok(()) => state.log.write(format!("hotkey {keys} registered")),
        Err(e) => {
            state.log.write(format!("hotkey {keys} failed: {e}"));
            problems.push(format!("{keys} is not available. Choose another shortcut in Settings."));
        }
    }
    for (id, keys) in &settings.shortcuts {
        let command = id.clone();
        let done = shortcuts.on_shortcut(keys.as_str(), move |app, _, event| {
            if event.state == ShortcutState::Pressed {
                let (app, id) = (app.clone(), command.clone());
                // Off the UI thread, because a command may take a while.
                std::thread::spawn(move || run(&app, &id));
            }
        });
        if let Err(e) = done {
            state.log.write(format!("hotkey for {id} failed: {e}"));
            problems.push(format!("{keys} is not available."));
        }
    }
    problems
}

fn run(app: &AppHandle, id: &str) {
    let state = app.state::<App>();
    match state.results.run(app, id, "open", "") {
        Ok(Outcome::View(view)) => panel::show_view(app, &view, "command hotkey"),
        Ok(Outcome::Status(text)) => features::toast(app, &text),
        Ok(_) => {}
        Err(e) => {
            state.log.write(format!("hotkey for {id} did not work: {e}"));
            features::toast(app, &e);
        }
    }
}
