//! What the settings window asks of the app.
use crate::{features, general, panel, results, App};
use niwcast_feature::{Collection, LinkInput, Outcome, Result, Row, Value, Values};
use niwcast_settings::shell::{Area, Fallback, InstalledApp, Shell};
use serde_json::json;
use std::{collections::BTreeMap, sync::atomic::Ordering};
use tauri::{AppHandle, Emitter, Manager, State};

/// The app's own settings, its own commands, and the pages of Windows' Settings app.
const GENERAL: &str = "general";
const OWN: &str = "niwcast";
/// The screens a link's text is typed into, as in Tinycast's docs/features/deeplinks.md. Nothing is sent or run by it.
const TYPES_INTO: &[&str] = &[
    "niwcast:clipboard",
    "niwcast:emoji",
    "niwcast:calculator",
    "quicklinks:search",
    "files-system:search-files",
    "files-system:search-commands",
    "notes-snippets:define",
    "notes-snippets:snippets.search",
    "navigation:switch-windows",
    "navigation:search-menu-items",
    "ai:quick-ai",
];

pub struct AppShell(pub AppHandle);

impl AppShell {
    fn state(&self) -> State<'_, App> {
        self.0.state()
    }

    /// Does for a hotkey or a link what the page does after Enter. `typed` goes into the view it opens.
    fn finish(&self, done: Result<Outcome>, row: &str, typed: &str) -> Result {
        let state = self.state();
        match done {
            Ok(Outcome::View(view)) => {
                panel::show_view_with(&self.0, &view, typed, "command hotkey");
                panel::opened_by(&state, row, &view);
            }
            Ok(Outcome::Fill(text)) => panel::show_with(&self.0, &text, "command hotkey"),
            Ok(Outcome::Ask { id, values }) => panel::show_ask(&self.0, &id, &values, "command hotkey"),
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
}

impl Shell for AppShell {
    fn areas(&self) -> Vec<Area> {
        let state = self.state();
        let area = |id: &str, title: &str| Area { id: id.into(), title: title.into(), settings: json!({}), ..Area::default() };
        let mut all = vec![
            Area { schema: general::schema(), settings: general::values(&state.settings()), ..area(GENERAL, "General") },
            Area {
                commands: state.results.own_commands(),
                collections: own_collections(state.results.clipboard().is_some()),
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
        let old = state.settings();
        let next = general::with(&old, &settings)?;
        let folders = next.app_folders != old.app_folders;
        state.change_settings(|s| *s = next)?;
        if folders {
            state.results.rescan(&self.0);
        }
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
            return self.export_own(collection);
        }
        self.state().features.export(area, collection)
    }

    fn import(&self, area: &str, collection: &str, key: &str, value: Option<&Value>) -> Result {
        if area == OWN {
            return self.import_own(collection, key, value);
        }
        self.state().features.import(area, collection, key, value)
    }

    fn restore(&self, area: &str, collection: &str, key: &str, value: &Value) -> Result {
        if area == OWN {
            return self.import_own(collection, key, Some(value));
        }
        self.state().features.restore(area, collection, key, value)
    }

    fn run(&self, command: &str, query: &str) -> Result {
        let row = results::row_of(command);
        if query.is_empty() && panel::again(&self.0, &row) {
            return Ok(());
        }
        // Only what is picked from the list teaches the ranking.
        self.finish(self.state().results.run(&self.0, &row, "open", query, &Values::new(), false), &row, "")
    }

    fn takes(&self, command: &str, input: &LinkInput) -> bool {
        results::row_of(command).strip_prefix("f:").is_none_or(|path| self.state().features.takes(path, input))
    }

    fn run_from_link(&self, command: &str, input: &LinkInput) -> Result {
        let state = self.state();
        let row = results::row_of(command);
        let own = row.strip_prefix("f:").and_then(|path| state.features.run_from_link(path, input).transpose());
        let typed = input.text.as_deref().filter(|_| TYPES_INTO.contains(&command)).unwrap_or_default();
        self.finish(own.unwrap_or_else(|| state.results.run(&self.0, &row, "open", "", &Values::new(), false)), &row, typed)
    }

    fn rows(&self, area: &str, view: &str) -> Result<Vec<Row>> {
        let mut rows = self.state().features.rows(&format!("{area}/{view}"), "")?;
        let prefix = format!("f:{area}/");
        for row in &mut rows {
            row.id = row.id.strip_prefix(&prefix).unwrap_or(&row.id).into();
        }
        Ok(rows)
    }

    fn act(&self, area: &str, id: &str, action: &str) -> Result {
        match self.state().features.run(&format!("{area}/{id}"), action, "")? {
            Outcome::View(view) => panel::show_view(&self.0, &view, "settings"),
            Outcome::Status(text) => features::toast(&self.0, &text),
            _ => {}
        }
        Ok(())
    }

    fn show_view(&self, area: &str, view: &str) {
        panel::show_view(&self.0, &format!("{area}/{view}"), "settings");
    }

    fn items_changed(&self, area: &str) {
        features::commands_changed(&self.0, area);
    }

    fn fallbacks(&self) -> Vec<Fallback> {
        let state = self.state();
        state.results.all_fallbacks(&state.features)
    }

    fn set_fallbacks(&self, order: Vec<String>, off: Vec<String>) -> Result {
        self.state().results.set_fallbacks(order, off);
        Ok(())
    }

    fn clear_clipboard(&self) -> Result {
        self.state().results.clipboard().ok_or("Clipboard history is off.")?.clear()?;
        let _ = self.0.emit("results-changed", "clipboard");
        Ok(())
    }

    fn toggle_panel(&self) {
        panel::toggle(&self.0, "hotkey");
    }

    fn show_panel(&self, query: &str) {
        panel::show_with(&self.0, query, "settings");
    }

    fn has_ranking(&self) -> bool {
        self.state().results.has_ranking()
    }

    fn is_off(&self, command: &str) -> bool {
        self.state().settings().is_off(command)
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

const CLIPBOARD: &str = "clipboard";
const FAVORITES: &str = "favorites";
/// Only in a backup, and unticked there, since it holds what was typed.
const LEARNING: &str = "learning";
/// Only in sync.
const FALLBACKS: &str = "fallbacks";

fn own_collections(clipboard: bool) -> Vec<Collection> {
    let own = |id: &str, title: &str, sensitive| Collection { id: id.into(), title: title.into(), sensitive };
    let mut all = vec![
        own(FAVORITES, "Favorites and Pinned Emoji", false),
        own(FALLBACKS, "Fallback Order", false),
        own(LEARNING, "Launcher Learning", true),
    ];
    if clipboard {
        all.push(own(CLIPBOARD, "Clipboard History", true));
    }
    all
}

/// What the app keeps itself, for backup and sync.
impl AppShell {
    fn export_own(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        let results = &self.state().results;
        match collection {
            FAVORITES => Ok(results.arranged().into_iter().map(|(which, ids)| (which.into(), json!(ids))).collect()),
            FALLBACKS => Ok(BTreeMap::from([(FALLBACKS.into(), json!(results.fallback_settings()))])),
            LEARNING => Ok(results.learned().into_iter().map(|(which, value)| (which.into(), value)).collect()),
            CLIPBOARD => {
                let items = results.clipboard().ok_or("Clipboard history is off.")?.texts();
                Ok(items.into_iter().map(|i| (i.id, json!({ "text": i.text, "createdAt": i.created_at, "pinnedAt": i.pinned_at }))).collect())
            }
            _ => Err("This has nothing to export.".into()),
        }
    }

    fn import_own(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        let results = &self.state().results;
        match (collection, value) {
            (FAVORITES, None) => results.arrange(key, vec![]),
            (FAVORITES, Some(ids)) => {
                let ids: Vec<String> = serde_json::from_value(ids.clone()).map_err(|_| "Those favorites can't be read.")?;
                results.arrange(key, ids)
            }
            (FALLBACKS, value) => {
                let new = value.map(|v| serde_json::from_value(v.clone())).transpose().map_err(|_| "That order can't be read.")?;
                results.take_fallbacks(new.unwrap_or_default());
                Ok(())
            }
            (LEARNING, Some(value)) => results.learn(key, value),
            (CLIPBOARD, None) => results.clipboard().ok_or("Clipboard history is off.")?.remove(key),
            (CLIPBOARD, Some(item)) => {
                let text = item["text"].as_str().ok_or("That entry can't be read.")?;
                let created = item["createdAt"].as_u64().ok_or("That entry has no date.")?;
                results.clipboard().ok_or("Clipboard history is off.")?.restore(key, text.into(), created, item["pinnedAt"].as_u64())
            }
            _ => Err("This has nothing to import.".into()),
        }
    }
}
