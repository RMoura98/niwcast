//! What the settings window asks of the app.
use crate::{clip_backup, features, general, panel, results, App};
use niwcast_feature::{Outcome, Result, Value};
use niwcast_settings::shell::{Area, InstalledApp, Shell};
use niwcast_windows::ClipboardHistory;
use serde_json::json;
use std::{collections::BTreeMap, sync::atomic::Ordering};
use tauri::{AppHandle, Emitter, Manager, State};

/// The app's own settings, its own commands, and the pages of Windows' Settings app.
const GENERAL: &str = "general";
const OWN: &str = "niwcast";

pub struct AppShell(pub AppHandle);

impl AppShell {
    fn state(&self) -> State<'_, App> {
        self.0.state()
    }

    fn clipboard(&self) -> Result<ClipboardHistory> {
        self.state().results.clipboard().ok_or_else(|| "Clipboard history is off.".into())
    }
}

impl Shell for AppShell {
    fn areas(&self) -> Vec<Area> {
        let state = self.state();
        let area = |id: &str, title: &str| Area { id: id.into(), title: title.into(), settings: json!({}), ..Area::default() };
        let mut all = vec![
            Area { schema: general::schema(), settings: general::values(&state.settings()), ..area(GENERAL, "General") },
            Area {
                commands: state.results.own_commands(),
                collections: if state.results.clipboard().is_some() { clip_backup::collections() } else { vec![] },
                ..area(OWN, "Niwcast")
            },
            Area { commands: state.results.windows_settings(), ..area("windows-settings", "Windows Settings") },
        ];
        all.extend(state.features.areas(&self.0));
        all
    }

    fn apps(&self) -> Vec<InstalledApp> {
        self.state().results.installed_apps()
    }

    fn save_settings(&self, area: &str, settings: Value) -> Result {
        let state = self.state();
        if area != GENERAL {
            return state.features.save_settings(&self.0, area, settings);
        }
        let next = general::with(&state.settings(), &settings)?;
        state.change_settings(|s| *s = next)?;
        crate::follow_settings(&self.0);
        Ok(())
    }

    fn has_secret(&self, area: &str, name: &str) -> bool {
        features::has_secret(&self.0, area, name)
    }

    fn set_secret(&self, area: &str, name: &str, value: Option<&str>) -> Result {
        features::set_secret(&self.0, area, name, value)
    }

    fn export(&self, area: &str, collection: &str) -> Result<BTreeMap<String, Value>> {
        if area == OWN {
            return clip_backup::export(&self.clipboard()?, collection);
        }
        self.state().features.export(area, collection)
    }

    fn import(&self, area: &str, collection: &str, key: &str, value: Option<&Value>) -> Result {
        if area == OWN {
            clip_backup::import(&self.clipboard()?, collection, key, value)?;
            let _ = self.0.emit("results-changed", "clipboard");
            return Ok(());
        }
        self.state().features.import(area, collection, key, value)
    }

    fn run(&self, command: &str, query: &str) -> Result {
        let state = self.state();
        let row = results::row_of(command);
        if state.results.put_away(&row) {
            return Ok(());
        }
        match state.results.run(&self.0, &row, "open", query) {
            Ok(Outcome::View(view)) => panel::show_view(&self.0, &view, "command hotkey"),
            Ok(Outcome::Fill(text)) => panel::show_with(&self.0, &text, "command hotkey"),
            Ok(Outcome::Status(text)) => features::toast(&self.0, &text),
            Ok(Outcome::Close) if state.visible.load(Ordering::SeqCst) => panel::hide(&self.0, "action"),
            Ok(Outcome::Close | Outcome::Refresh) => {}
            Err(e) => {
                state.log.write(format!("a command's hotkey did not work: {e}"));
                return Err(e);
            }
        }
        Ok(())
    }

    fn toggle_panel(&self) {
        panel::toggle(&self.0, "hotkey");
    }

    fn show_panel(&self, query: &str) {
        panel::show_with(&self.0, query, "settings");
    }

    fn reset_ranking(&self) -> Result {
        self.state().results.forget_ranking();
        Ok(())
    }

    fn search_changed(&self) {
        let state = self.state();
        state.results.refresh_items(&state.features);
        let _ = self.0.emit("results-changed", "root");
    }
}
