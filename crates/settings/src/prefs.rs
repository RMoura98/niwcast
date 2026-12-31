//! What this crate keeps: preferences in settings.json, and what must stay on this PC in its own folder.
use crate::{chord::{Binding, Mods}, tap::{Hyper, QuickPress}};
use niwcast_feature::{json, Result, Value};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, path::Path};

/// Saved under `features.settings` in settings.json, so it can also be edited by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Prefs {
    /// Command key to shortcut, such as `notes:create` to `Ctrl+Alt+N`.
    #[serde(deserialize_with = "lenient")]
    pub shortcuts: BTreeMap<String, String>,
    #[serde(deserialize_with = "lenient")]
    pub aliases: BTreeMap<String, String>,
    /// Commands left out of search. Their shortcuts still work.
    #[serde(deserialize_with = "lenient")]
    pub hidden: BTreeSet<String>,
    /// `none`, `capsLock`, `rightControl`, `rightShift` or `menu`.
    #[serde(deserialize_with = "lenient")]
    pub hyper_key: String,
    /// `none`, `escape` or `original`.
    #[serde(deserialize_with = "lenient")]
    pub hyper_quick_press: String,
    #[serde(deserialize_with = "yes")]
    pub hyper_includes_shift: bool,
    /// One of [`LANGUAGES`], or `system`.
    #[serde(deserialize_with = "lenient")]
    pub language: String,
    #[serde(deserialize_with = "yes")]
    pub checks_for_updates: bool,
}

/// Tinycast's nine: Features/Settings/AppLanguage.swift.
pub const LANGUAGES: &[&str] = &["en", "de", "es", "fr", "ja", "ko", "pt", "ru", "zh-Hans"];

impl Default for Prefs {
    fn default() -> Self {
        Self {
            shortcuts: BTreeMap::new(),
            aliases: BTreeMap::new(),
            hidden: BTreeSet::new(),
            hyper_key: "none".into(),
            hyper_quick_press: "none".into(),
            hyper_includes_shift: true,
            language: "system".into(),
            checks_for_updates: true,
        }
    }
}

/// A hand edit of the wrong type costs that one setting, not all of them.
fn lenient<'de, D: serde::Deserializer<'de>, T: DeserializeOwned + Default>(d: D) -> Result<T, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).unwrap_or_default())
}
fn yes<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(d)?.as_bool().unwrap_or(true))
}

impl Prefs {
    pub fn read(value: &Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }

    pub fn hyper_mods(&self) -> Mods {
        Mods::hyper(self.hyper_includes_shift)
    }

    pub fn hyper(&self) -> Option<Hyper> {
        let vk = match self.hyper_key.as_str() {
            "capsLock" => 0x14,
            "rightControl" => 0xA3,
            "rightShift" => 0xA1,
            "menu" => 0x5D,
            _ => return None,
        };
        let quick_press = match self.hyper_quick_press.as_str() {
            "escape" => QuickPress::Escape,
            "original" => QuickPress::Original,
            _ => QuickPress::Nothing,
        };
        Some(Hyper { vk, mods: self.hyper_mods(), quick_press })
    }

    /// The readable shortcuts, and the keys of those that can't be read.
    pub fn bindings(&self) -> (Vec<(String, Binding)>, Vec<(String, String)>) {
        let (mut good, mut bad) = (vec![], vec![]);
        for (command, text) in &self.shortcuts {
            match Binding::parse(text, self.hyper_mods()) {
                Ok(binding) => good.push((command.clone(), binding)),
                Err(why) => bad.push((command.clone(), why)),
            }
        }
        (good, bad)
    }
}

/// Never in settings.json, a backup or the sync folder: consent, and what is only true on this PC.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Local {
    pub onboarded: bool,
    /// The panel shortcut the person was told is held by another program.
    pub told_stand_in: String,
    /// Links the person chose Always Allow for.
    pub allowed_links: BTreeSet<String>,
    pub sync: SyncChoice,
    /// When a look for updates last ended, in milliseconds since 1970, and whether it failed.
    pub update_checked: u64,
    pub update_failed: bool,
    /// The version that ran last.
    pub version: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyncChoice {
    pub enabled: bool,
    pub folder: String,
    /// What the other PCs call this one. Empty for its name in Windows.
    pub name: String,
    /// Categories turned off here, and private ones turned on here.
    pub off: BTreeSet<String>,
    pub opted_in: BTreeSet<String>,
}

/// Reads JSON, setting a damaged file aside rather than losing it.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = fs::read(path) else { return T::default() };
    serde_json::from_slice(&bytes).unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("damaged.json"));
        T::default()
    })
}

/// Reads JSON and leaves the file alone whatever it holds. For files other PCs also write.
pub fn load_quiet<T: DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes next to the file, then renames, so a crash never leaves half a file.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result {
    let text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_file(path, &text)
}

pub fn write_file(path: &Path, bytes: &[u8]) -> Result {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let temporary = path.with_file_name(format!("{name}.{}.tmp", std::process::id()));
    fs::write(&temporary, bytes).and_then(|_| fs::rename(&temporary, path)).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        format!("Couldn't write {name}: {e}")
    })
}

pub fn defaults() -> Value {
    serde_json::to_value(Prefs::default()).unwrap_or_else(|_| json!({}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_edit_costs_only_itself() {
        let prefs = Prefs::read(&json!({
            "shortcuts": { "a:b": "Ctrl+Alt+K", "a:c": "nonsense" }, "aliases": 5, "hyperKey": "capsLock",
            "hyperIncludesShift": "maybe"
        }));
        assert_eq!(prefs.shortcuts.len(), 2);
        assert!(prefs.aliases.is_empty() && prefs.hyper_includes_shift);
        let (good, bad) = prefs.bindings();
        assert_eq!((good.len(), bad.len()), (1, 1));
        assert_eq!(prefs.hyper().unwrap().vk, 0x14);
        assert_eq!(Prefs::read(&json!([])), Prefs::default());
    }
}
