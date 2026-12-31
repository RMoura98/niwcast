//! What the person set up: providers, installed apps, MCP servers, presets and quick actions.
//! It is kept apart from the app's settings so that a restored backup can never add a server or a provider,
//! and it never holds a key.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Settings/AISettingsStore.swift, Features/AI/Chat/Model/ChatPreset.swift,
//! Features/AI/Tools/Model/ChatToolScope.swift, Features/QuickActions/Model/CustomQuickAction.swift
use crate::{connection::Connection, mcp::server::Server, types::non_empty};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

/// A model on a route: `api:<connection>`, or the name of an installed app such as `claude`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Selection {
    pub route: String,
    pub model: String,
    pub effort: Option<String>,
}

impl Selection {
    pub fn key(&self) -> String {
        format!("{}/{}", self.route, self.model)
    }
    /// The form settings keep. A route never has a slash; a model may.
    pub fn parse(key: &str, effort: &str) -> Option<Self> {
        let (route, model) = key.split_once('/')?;
        Some(Self { route: route.into(), model: non_empty(model)?.into(), effort: non_empty(effort).map(Into::into) })
    }
    pub fn connection(&self) -> Option<&str> {
        self.route.strip_prefix("api:")
    }
}

/// Which MCP servers a chat may call. One added later starts switched on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Scope {
    pub enabled: bool,
    pub excluded: BTreeSet<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Self { enabled: true, excluded: BTreeSet::new() }
    }
}

impl Scope {
    pub fn allows(&self, slug: &str) -> bool {
        self.enabled && !self.excluded.contains(slug)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preset {
    pub id: String,
    pub name: String,
    /// A name from the app's icon list. Empty is the usual one.
    pub symbol: String,
    pub instructions: String,
    pub model: Option<Selection>,
    pub scope: Scope,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomAction {
    pub id: String,
    pub name: String,
    pub symbol: String,
    pub instructions: String,
    pub preview: bool,
    pub model: Option<Selection>,
}

impl Default for CustomAction {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), symbol: String::new(), instructions: String::new(), preview: true, model: None }
    }
}

/// What a person changed about a built-in quick action. An absent choice follows the default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ActionChoice {
    pub preview: Option<bool>,
    pub instructions: Option<String>,
    pub model: Option<Selection>,
}

/// An installed command. Off until switched on; nothing is started before that.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Installed {
    pub enabled: bool,
    /// Where it is, when it can't be found by itself.
    pub path: String,
    /// The models a picker lists. None is all of them, also ones the app offers later.
    pub shown: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub connections: Vec<Connection>,
    pub installed: BTreeMap<String, Installed>,
    pub servers: Vec<Server>,
    pub presets: Vec<Preset>,
    pub actions: Vec<CustomAction>,
    pub built_in: BTreeMap<String, ActionChoice>,
}

impl Config {
    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }
    pub fn is_on(&self, tool: &str) -> bool {
        self.installed.get(tool).is_some_and(|t| t.enabled)
    }
    /// A route or model that was removed falls back to the default instead of failing the chat.
    pub fn reaches(&self, s: &Selection) -> bool {
        match s.connection() {
            Some(id) => self.connection(id).is_some_and(|c| !c.off && c.models.contains(&s.model)),
            None => self.is_on(&s.route),
        }
    }
}

/// An icon's name, or nothing where the page sent something else.
pub fn symbol(name: &str) -> String {
    let fits = name.len() <= 24 && name.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    if fits { name.into() } else { String::new() }
}

/// Checks a name and instructions the way both presets and quick actions need.
pub fn named(name: &str, instructions: &str, what: &str) -> Result<(String, String), String> {
    let name = non_empty(name).ok_or(match what {
        "preset" => "Give the preset a name.",
        _ => "Give the action a name.",
    })?;
    if name.chars().any(char::is_control) {
        return Err("The name contains a character Niwcast can't store.".into());
    }
    let text = non_empty(instructions).ok_or_else(|| match what {
        "preset" => "Tell the model what these chats are for.",
        _ => "Tell the model what the action should do.",
    })?;
    Ok((name.into(), text.into()))
}

pub struct ConfigFile {
    path: PathBuf,
    pub now: Config,
}

impl ConfigFile {
    /// A damaged file is set aside under another name, and the message says so.
    pub fn open(dir: &Path) -> (Self, Option<String>) {
        let path = dir.join("config.json");
        let mut problem = None;
        let now = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Value>(&bytes).and_then(serde_json::from_value).unwrap_or_else(|_| {
                let aside = path.with_extension("damaged.json");
                let _ = fs::rename(&path, &aside);
                problem = Some("Your AI setup file was damaged. It was set aside, and AI starts empty.".into());
                Config::default()
            }),
            Err(_) => Config::default(),
        };
        (Self { path, now }, problem)
    }

    /// Saved before it takes effect, so what a person was told is saved is on disk.
    pub fn change<T>(&mut self, edit: impl FnOnce(&mut Config) -> Result<T, String>) -> Result<T, String> {
        let mut next = self.now.clone();
        let out = edit(&mut next)?;
        if next != self.now {
            let bytes = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
            write_atomic(&self.path, &bytes).map_err(|_| "Niwcast couldn't save the AI setup file.".to_string())?;
            self.now = next;
        }
        Ok(out)
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let temporary = path.with_extension(format!("{}.tmp", crate::types::new_id()));
    fs::write(&temporary, bytes).and_then(|_| fs::rename(&temporary, path)).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_survives_damage() {
        let dir = crate::testing::dir();
        let (mut f, problem) = ConfigFile::open(&dir);
        assert!(problem.is_none());
        f.change(|c| Ok(c.presets.push(Preset { name: "Pirate".into(), ..Default::default() }))).unwrap();
        assert!(f.change(|c| { c.presets.clear(); Err::<(), _>("no".into()) }).is_err());
        assert_eq!(ConfigFile::open(&dir).0.now.presets.len(), 1);
        fs::write(dir.join("config.json"), "{\"presets\": 4}").unwrap();
        let (f, problem) = ConfigFile::open(&dir);
        assert!(problem.is_some() && f.now == Config::default());
        assert!(dir.join("config.damaged.json").exists());
    }

    #[test]
    fn selections() {
        let s = Selection::parse("api:1/openai/gpt", "").unwrap();
        assert_eq!((s.connection(), s.model.as_str(), s.key().as_str()), (Some("1"), "openai/gpt", "api:1/openai/gpt"));
        assert!(Selection::parse("", "").is_none());
        assert!(!Config::default().reaches(&s));
    }
}
