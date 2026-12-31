//! What backup and sync carry: the settings, the shortcuts, and what each feature offers.
//! What is left out follows Tinycast (AGPL-3.0): Features/Backup/Model/SettingsBackupCoverage.swift and
//! Features/CloudSync/Model/{SyncCategory,SyncSettingScope}.swift
use crate::{backup::{Source, Store}, lock, prefs::{Prefs, SyncChoice, LANGUAGES}, Inner, AREA, PANEL};
use niwcast_feature::{json, Control, Field, Result, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const SETTINGS: &str = "settings";
pub const SHORTCUTS: &str = "shortcuts";

/// Belongs to one PC, so sync leaves it alone. A backup is often the same PC again, or its successor.
const OF_ONE_PC: &[(&str, &str)] = &[("general", "appFolders"), ("files-system", "fileSearchScopes")];
/// Belongs to one PC, and Tinycast leaves it out of a backup too.
const NEVER: &[(&str, &str)] =
    &[("calendar-widgets", "flightNumber"), ("extensions", "searchPaths"), ("general", "inputLayout")];
/// Feature switches a backup may set, because none of them is a consent. The rest, such as snippets (which
/// watch typing), AI, extensions, dictation and the calendar, are only ever turned on by the person.
const SWITCHES: &[(&str, &str)] = &[
    ("general", "clipboardHistory"), ("general", "appsEnabled"), ("general", "windowsSettingsEnabled"), ("general", "commandsEnabled"), ("notes-snippets", "notesEnabled"), ("quicklinks", "quicklinksEnabled"),
    ("files-system", "fileSearchEnabled"), ("files-system", "systemActionsEnabled"),
    ("files-system", "customCommandsEnabled"), ("navigation", "navigationEnabled"),
];
/// A few values of this crate's own, only in a backup.
const OWN: [&str; 3] = ["launchAtLogin", "language", "checksForUpdates"];
/// Replaces what is here, so it only comes from a backup: two PCs' habits don't mix.
const ONLY_BACKUP: &[&str] = &["niwcast/learning"];
/// Changes what AI is told or does with text, holds conversations, or runs what is typed.
const ONLY_SYNC: &[&str] = &["ai/chats", "ai/presets", "ai/actions", "niwcast/fallbacks"];

fn syncs(area: &str, field: &Field) -> bool {
    let is = |list: &[(&str, &str)]| list.contains(&(area, &field.key));
    travels(field) && !is(OF_ONE_PC) && !is(NEVER)
}

fn backs_up(area: &str, field: &Field) -> bool {
    let is = |list: &[(&str, &str)]| list.contains(&(area, &field.key));
    let kept_here = ["ai", "dictation"].contains(&area) || is(NEVER) || is(&[("calendar-widgets", "meetingBrowser")]);
    is(SWITCHES) || travels(field) && !kept_here
}

/// Whether a value may travel to another PC at all. A file must never switch a feature on, since that can be
/// consent, such as reading keystrokes or the calendar. Folders and microphones belong to one PC.
fn travels(field: &Field) -> bool {
    const STAYS: &[&str] = &[
        "auto join meetings", "camera preview", "join meetings from niwcast", "search text in images and pdfs",
        "microphone", "model", "engine", "language", "insert while recording", "command path",
        "default model", "reasoning effort", "quick action model", "quick action reasoning effort", "send a system prompt", "system prompt",
        "run bundles from the developer folder", "web search",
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

    /// The values of the settings that `may` go, as `area/key`.
    fn fields(&self, may: fn(&str, &Field) -> bool) -> BTreeMap<String, Value> {
        let mut all = BTreeMap::new();
        for area in self.shell.areas() {
            // The launcher's own hotkey goes with the shortcuts.
            for field in area.schema.iter().filter(|f| f.key != "hotkey" && may(&area.id, f)) {
                if let Some(value) = area.settings.get(&field.key) {
                    all.insert(format!("{}/{}", area.id, field.key), value.clone());
                }
            }
        }
        all
    }

    pub(crate) fn synced_sources(&self, choice: &SyncChoice) -> BTreeSet<String> {
        self.sources()
            .into_iter()
            .filter(|s| s.sync)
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
        let named = |id: &str, title: &str| Source { id: id.into(), title: title.into(), backup: true, sync: true, ..Source::default() };
        let mut all = vec![named(SHORTCUTS, "Hotkeys & Aliases"), named(SETTINGS, "Settings")];
        for area in self.shell.areas() {
            for c in area.collections {
                let runs = ["command", "script", "mcp", "extension"].iter().any(|w| c.id.to_lowercase().contains(w));
                let id = format!("{}/{}", area.id, c.id);
                let (backup, sync) = (!ONLY_SYNC.contains(&id.as_str()), !runs && !ONLY_BACKUP.contains(&id.as_str()));
                all.push(Source { id, title: c.title, sensitive: c.sensitive, executable: runs, backup, sync });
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
            SETTINGS => Ok(self.fields(syncs)),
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
            let field = known.and_then(|a| a.schema.into_iter().find(|f| f.key == name && syncs(area, f)));
            // A setting is never deleted, only changed.
            let Some(value) = value else { return Ok(()) };
            field.ok_or("Some settings don't exist here.")?;
            return self.save_field(area, name, value);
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

    fn save(&self, source: &str) -> Result<BTreeMap<String, Value>> {
        if source != SETTINGS {
            return self.export(source);
        }
        let mut all = self.fields(backs_up);
        let prefs = lock(&self.prefs).clone();
        let own = [json!(self.system.launch_at_login()), json!(prefs.language), json!(prefs.checks_for_updates)];
        all.extend(OWN.iter().zip(own).map(|(key, value)| (format!("{AREA}/{key}"), value)));
        Ok(all)
    }

    fn restore(&self, source: &str, key: &str, value: &Value) -> Result {
        if source == SHORTCUTS {
            return self.import(source, key, Some(value));
        }
        let (area, name) = key_of(source, key)?;
        if source != SETTINGS {
            return self.shell.restore(area, name, key, value);
        }
        let _one = lock(&self.changing);
        let bad = "That setting can't be read.";
        if area != AREA {
            let known = self.shell.areas().into_iter().find(|a| a.id == area);
            let field = known.and_then(|a| a.schema.into_iter().find(|f| f.key == name && backs_up(area, f)));
            field.ok_or("Some settings don't exist here.")?;
            return self.save_field(area, name, value);
        }
        match name {
            "launchAtLogin" => {
                let on = value.as_bool().ok_or(bad)?;
                if on == self.system.launch_at_login() { Ok(()) } else { self.system.set_launch_at_login(on) }
            }
            "language" => {
                let language = value.as_str().filter(|l| *l == "system" || LANGUAGES.contains(l)).ok_or(bad)?;
                self.change_prefs(|p| p.language = language.into())
            }
            "checksForUpdates" => {
                let on = value.as_bool().ok_or(bad)?;
                self.change_prefs(|p| p.checks_for_updates = on)
            }
            _ => Err("Some settings don't exist here.".into()),
        }
    }
}

/// The area and collection of a source, or the area and field of a setting.
fn key_of<'a>(source: &'a str, key: &'a str) -> Result<(&'a str, &'a str)> {
    let path = if source == SETTINGS { key } else { source };
    path.split_once('/').ok_or_else(|| "That entry can't be read.".into())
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

    #[test]
    fn a_backup_holds_more_than_sync_but_no_consent() {
        let field = |key: &str, control| Field { key: key.into(), label: format!("Enable {key}"), help: String::new(), control };
        let goes = |area: &str, f: &Field| (backs_up(area, f), syncs(area, f));
        for (area, key) in SWITCHES {
            assert_eq!(goes(area, &field(key, Control::Toggle)), (true, false), "{key}");
        }
        for (area, key) in [("notes-snippets", "snippetsEnabled"), ("ai", "enabled"), ("extensions", "enabled"), ("dictation", "enabled")] {
            assert_eq!(goes(area, &field(key, Control::Toggle)), (false, false), "{area}/{key}");
        }
        assert_eq!(goes("files-system", &field("fileSearchScopes", Control::Text)), (true, false));
        assert_eq!(goes("calendar-widgets", &field("flightNumber", Control::Text)), (false, false));
        assert_eq!(goes("ai", &field("choices", Control::Text)), (false, true));
    }
}
