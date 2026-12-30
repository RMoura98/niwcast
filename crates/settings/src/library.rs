//! What backup and sync carry: the settings, the shortcuts, and what each feature offers.
//! What is left out follows Tinycast (AGPL-3.0): Features/Backup/Model/SettingsBackupCoverage.swift and
//! Features/CloudSync/Model/{SyncCategory,SyncSettingScope}.swift
use crate::{backup::{Source, Store}, lock, prefs::{Prefs, SyncChoice}, Inner, PANEL};
use niwcast_feature::{json, Control, Field, Result, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const SETTINGS: &str = "settings";
pub const SHORTCUTS: &str = "shortcuts";

/// Whether a value may travel to another PC. A file must never switch a feature on, since that can be
/// consent, such as reading keystrokes or the calendar. Folders and microphones belong to one PC.
pub fn travels(field: &Field) -> bool {
    const STAYS: &[&str] = &[
        "auto join meetings", "camera preview", "join meetings from niwcast", "search text in images and pdfs",
        "microphone", "model", "engine", "language", "insert while recording", "command path",
        "default model", "reasoning effort", "quick action model", "quick action reasoning effort", "send a system prompt", "system prompt",
        "include file results in the launcher", "run bundles from the developer folder", "web search",
    ];
    let label = field.label.to_lowercase();
    let key = field.key.to_lowercase();
    !matches!(field.control, Control::Folder | Control::Secret)
        && !(matches!(field.control, Control::Toggle) && (label.starts_with("enable") || key.starts_with("enable")))
        && !(field.key == "clipboardHistory")
        && !STAYS.contains(&label.as_str())
}

/// Checks a value from a page, a file or another PC against what the feature says it takes.
pub fn valid(field: &Field, value: &Value) -> Result {
    let ok = match &field.control {
        Control::Toggle => value.is_boolean(),
        Control::Text | Control::Folder => value.as_str().is_some_and(|t| t.len() <= 64 * 1024),
        Control::Number { min, max } => value.as_f64().is_some_and(|n| (*min..=*max).contains(&n)),
        Control::Choice { options } => value.as_str().is_some_and(|v| options.iter().any(|(o, _)| o == v)),
        Control::Secret => false,
    };
    if ok { Ok(()) } else { Err(format!("\"{}\" can't be set to that.", field.label)) }
}

impl Inner {
    pub(crate) fn save_field(&self, area: &str, key: &str, value: &Value) -> Result {
        let area = self.shell.areas().into_iter().find(|a| a.id == area).ok_or("That setting isn't available.")?;
        let field = area.schema.iter().find(|f| f.key == key).ok_or("That setting isn't available.")?;
        valid(field, value)?;
        let mut settings = area.settings;
        if settings[key] == *value {
            return Ok(());
        }
        settings.as_object_mut().ok_or("Those settings can't be changed.")?.insert(key.into(), value.clone());
        self.shell.save_settings(&area.id, settings)
    }

    pub(crate) fn synced_sources(&self, choice: &SyncChoice) -> BTreeSet<String> {
        self.sources()
            .into_iter()
            .filter(|s| !s.executable)
            .filter(|s| if s.sensitive { choice.opted_in.contains(&s.id) } else { !choice.off.contains(&s.id) })
            .map(|s| s.id)
            .collect()
    }
}

/// Shortcuts, aliases and hidden rows as separate items, so two PCs can each change a different one.
fn shortcut_items(prefs: &Prefs, all: BTreeMap<String, String>) -> BTreeMap<String, Value> {
    let mut items: BTreeMap<String, Value> =
        all.into_iter().map(|(command, text)| (format!("shortcut/{command}"), json!(text))).collect();
    items.extend(prefs.aliases.iter().map(|(command, alias)| (format!("alias/{command}"), json!(alias))));
    items.extend(prefs.hidden.iter().map(|command| (format!("hidden/{command}"), json!(true))));
    let hyper = json!({
        "key": prefs.hyper_key, "quickPress": prefs.hyper_quick_press, "includesShift": prefs.hyper_includes_shift
    });
    items.insert("hyper".into(), hyper);
    items
}

impl Store for Inner {
    fn sources(&self) -> Vec<Source> {
        let named = |id: &str, title: &str| Source { id: id.into(), title: title.into(), ..Source::default() };
        let mut all = vec![named(SHORTCUTS, "Hotkeys & Aliases"), named(SETTINGS, "Settings")];
        for area in self.shell.areas() {
            for c in area.collections {
                let runs = ["command", "script", "mcp", "extension"].iter().any(|w| c.id.to_lowercase().contains(w));
                all.push(Source {
                    id: format!("{}/{}", area.id, c.id), title: c.title, sensitive: c.sensitive, executable: runs,
                });
            }
        }
        all
    }

    fn export(&self, source: &str) -> Result<BTreeMap<String, Value>> {
        match source {
            SHORTCUTS => {
                let prefs = lock(&self.prefs).clone();
                Ok(shortcut_items(&prefs, self.all_shortcuts()))
            }
            SETTINGS => Ok(self
                .shell
                .areas()
                .into_iter()
                .flat_map(|area| {
                    let fields = area.schema.into_iter().filter(|f| travels(f) && f.key != "hotkey");
                    fields.filter_map(move |f| Some((format!("{}/{}", area.id, f.key), area.settings.get(&f.key)?.clone())))
                })
                .collect()),
            _ => {
                let (area, collection) = source.split_once('/').ok_or("Unknown category.")?;
                self.shell.export(area, collection)
            }
        }
    }

    fn import(&self, source: &str, key: &str, value: Option<&Value>) -> Result {
        if source != SHORTCUTS && source != SETTINGS {
            let (area, collection) = source.split_once('/').ok_or("Unknown category.")?;
            return self.shell.import(area, collection, key, value);
        }
        let _one = lock(&self.changing);
        let bad = || "That entry can't be read.".to_string();
        if source == SETTINGS {
            let (area, name) = key.split_once('/').ok_or_else(bad)?;
            let known = self.shell.areas().into_iter().find(|a| a.id == area);
            let field = known.and_then(|a| a.schema.into_iter().find(|f| f.key == name && travels(f)));
            field.ok_or("Some settings don't exist here.")?;
            // A setting is never deleted, only changed.
            return value.map_or(Ok(()), |v| self.save_field(area, name, v));
        }
        if key == "hyper" {
            let Some(v) = value else { return Ok(()) };
            let known = |v: &Value, all: &[&str]| v.as_str().filter(|t| all.contains(t)).map(String::from);
            let physical = known(&v["key"], &["none", "capsLock", "rightControl", "rightShift", "menu"]).ok_or_else(bad)?;
            let quick = known(&v["quickPress"], &["none", "escape", "original"]).ok_or_else(bad)?;
            let shift = v["includesShift"].as_bool().ok_or_else(bad)?;
            return self.change_prefs(|p| {
                p.hyper_key = physical;
                p.hyper_quick_press = quick;
                p.hyper_includes_shift = shift;
            });
        }
        let (kind, command) = key.split_once('/').ok_or_else(bad)?;
        if command != PANEL && !command.contains(':') {
            return Err(bad());
        }
        let text = value.map(|v| v.as_str().ok_or_else(bad)).transpose();
        match kind {
            // A clash keeps this PC's own choice and says so.
            "shortcut" => self.store_shortcut(command, text?),
            "alias" => {
                let text = text?.map(|t| t.trim().chars().take(60).collect::<String>()).filter(|t| !t.is_empty());
                self.change_prefs(|p| match text {
                    Some(alias) => drop(p.aliases.insert(command.into(), alias)),
                    None => drop(p.aliases.remove(command)),
                })
            }
            "hidden" => self.change_prefs(|p| {
                if value.is_some_and(|v| *v == json!(true)) {
                    p.hidden.insert(command.into());
                } else {
                    p.hidden.remove(command);
                }
            }),
            _ => Err(bad()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_never_changes_what_ai_does() {
        let field = |label: &str, control| Field { key: "k".into(), label: label.into(), help: String::new(), control };
        for label in ["Default model", "System prompt", "Quick Action model"] {
            assert!(!travels(&field(label, Control::Text)), "{label}");
        }
        assert!(!travels(&field("Enable Quick Actions", Control::Toggle)));
        assert!(travels(&field("Suggested replies", Control::Toggle)));
    }
}
