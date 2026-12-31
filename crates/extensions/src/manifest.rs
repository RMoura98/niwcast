//! An extension's `package.json`, reduced to what Niwcast uses.
//! Ported from Tinycast's `Features/Extensions/Model/Catalog/ExtensionManifest.swift` and
//! `Model/ExtensionRefreshPolicy.swift` (AGPL-3.0, commit c5328552^). Platform-keyed values read `Windows`.

use niwcast_feature::{Arguments, LinkInput};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    View,
    NoView,
    MenuBar,
}

impl Mode {
    pub fn id(self) -> &'static str {
        match self {
            Mode::View => "view",
            Mode::NoView => "no-view",
            Mode::MenuBar => "menu-bar",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Preference {
    pub name: String,
    pub title: String,
    pub label: String,
    pub description: String,
    pub placeholder: String,
    /// textfield, password, checkbox, dropdown, appPicker, file or directory.
    pub kind: String,
    pub required: bool,
    /// Pairs of value and title.
    pub options: Vec<(String, String)>,
    pub default: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Argument {
    pub name: String,
    /// text, password or dropdown.
    pub kind: String,
    pub placeholder: String,
    pub required: bool,
    pub options: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Command {
    pub name: String,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub mode: Mode,
    #[serde(skip)]
    pub interval: Option<Duration>,
    pub keywords: Vec<String>,
    pub icon: Option<String>,
    pub disabled_by_default: bool,
    pub preferences: Vec<Preference>,
    pub arguments: Vec<Argument>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Manifest {
    pub name: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub icon: Option<String>,
    pub platforms: Option<Vec<String>>,
    pub commands: Vec<Command>,
    pub preferences: Vec<Preference>,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}
fn list<T>(v: &Value, key: &str, read: impl Fn(&Value) -> Option<T>) -> Vec<T> {
    v[key].as_array().map(|a| a.iter().filter_map(read).collect()).unwrap_or_default()
}
fn strings(v: &Value, key: &str) -> Vec<String> {
    list(v, key, |s| s.as_str().map(String::from))
}
fn options(v: &Value) -> Vec<(String, String)> {
    list(v, "data", |o| {
        let value = o["value"].as_str()?.to_owned();
        Some((value.clone(), o["title"].as_str().unwrap_or(&value).to_owned()))
    })
}

/// Names become file names and ids, so only what npm and Raycast allow.
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && !name.ends_with('.')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        && !is_device(name)
}

/// `CON`, `nul.js` and the like mean a device on Windows, in any folder.
pub fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()))
}

fn on_windows(platforms: Option<&Vec<String>>) -> bool {
    platforms.is_none_or(|p| p.iter().any(|p| p.eq_ignore_ascii_case("Windows")))
}
fn platforms(v: &Value) -> Option<Vec<String>> {
    v["platforms"].is_array().then(|| strings(v, "platforms"))
}

impl Preference {
    fn read(v: &Value) -> Option<Self> {
        let name = v["name"].as_str()?.to_owned();
        let default = match &v["default"] {
            // One value for each system.
            Value::Object(keyed) => keyed.get("Windows").cloned().unwrap_or(Value::Null),
            other => other.clone(),
        };
        Some(Self {
            title: v["title"].as_str().or(v["label"].as_str()).unwrap_or(&name).to_owned(),
            label: text(v, "label"),
            description: text(v, "description"),
            placeholder: text(v, "placeholder"),
            kind: v["type"].as_str().unwrap_or("textfield").to_owned(),
            required: v["required"].as_bool().unwrap_or(false),
            options: options(v),
            default,
            name,
        })
    }

    pub fn secret(&self) -> bool {
        self.kind == "password"
    }

    /// What JavaScript sees. An app picker without a value is no key at all.
    pub fn runtime(&self, stored: Option<&Value>) -> Option<Value> {
        let value = stored.filter(|v| !v.is_null()).unwrap_or(&self.default);
        match self.kind.as_str() {
            "checkbox" => Some(json!(value.as_bool().unwrap_or_else(|| value.as_str() == Some("true")))),
            "appPicker" => {
                let path = value.as_str().filter(|p| !p.is_empty())?;
                let name = Path::new(path).file_stem().map_or(path.into(), |n| n.to_string_lossy());
                Some(json!({ "name": name, "localizedName": name, "path": path }))
            }
            _ if value.is_null() => Some(json!("")),
            _ => Some(value.clone()),
        }
    }

    pub fn missing(&self, stored: Option<&Value>) -> bool {
        self.required && self.kind != "checkbox" && self.runtime(stored).is_none_or(|v| v.as_str() == Some(""))
    }
}

impl Command {
    fn read(v: &Value) -> Option<Self> {
        let name = v["name"].as_str().filter(|n| plain_name(n))?.to_owned();
        if !on_windows(platforms(v).as_ref()) {
            return None;
        }
        let mode = match v["mode"].as_str() {
            Some("no-view") => Mode::NoView,
            Some("menu-bar") => Mode::MenuBar,
            _ => Mode::View,
        };
        Some(Self {
            title: v["title"].as_str()?.to_owned(),
            subtitle: text(v, "subtitle"),
            description: text(v, "description"),
            mode,
            interval: v["interval"].as_str().filter(|_| mode == Mode::NoView).and_then(interval),
            keywords: strings(v, "keywords"),
            icon: v["icon"].as_str().map(String::from),
            disabled_by_default: v["disabledByDefault"].as_bool().unwrap_or(false),
            preferences: list(v, "preferences", Preference::read),
            arguments: list(v, "arguments", |a| {
                let name = a["name"].as_str()?.to_owned();
                Some(Argument {
                    kind: a["type"].as_str().unwrap_or("text").to_owned(),
                    placeholder: a["placeholder"].as_str().unwrap_or(&name).to_owned(),
                    required: a["required"].as_bool().unwrap_or(false),
                    options: options(a),
                    name,
                })
            }),
            name,
        })
    }

    /// The arguments a link gives. `None` for an unknown name, a choice that isn't offered, a password, or
    /// anything else than names with values or the text for a single text field, as in Tinycast.
    pub fn from_link(&self, input: &LinkInput) -> Option<Map<String, Value>> {
        let given = match (&input.context, &input.arguments, &input.text) {
            (None, Some(Arguments::Named(given)), None) => given.clone(),
            (None, None, Some(text)) => {
                let mut texts = self.arguments.iter().filter(|a| a.kind == "text");
                let only = texts.next().filter(|_| texts.next().is_none())?;
                [(only.name.clone(), text.clone())].into()
            }
            (None, None, None) => Default::default(),
            _ => return None,
        };
        let fits = |(name, value): (&String, &String)| {
            self.arguments.iter().find(|a| a.name == *name).is_some_and(|a| match a.kind.as_str() {
                "password" => false,
                "dropdown" => value.is_empty() || a.options.iter().any(|(option, _)| option == value),
                _ => true,
            })
        };
        given.iter().all(fits).then(|| given.into_iter().map(|(name, value)| (name, json!(value))).collect())
    }

    /// Raycast's contract: a blank argument arrives as empty text.
    pub fn complete(&self, given: &Map<String, Value>) -> Value {
        let known = self.arguments.iter().map(|a| (a.name.clone(), given.get(&a.name).cloned().unwrap_or(json!(""))));
        Value::Object(known.collect())
    }
}

impl Manifest {
    pub fn load(folder: &Path) -> Result<Self, String> {
        let name = folder.file_name().map_or_else(|| "The folder".into(), |n| n.to_string_lossy());
        let bytes = std::fs::read(folder.join("package.json")).map_err(|_| format!("{name} has no package.json."))?;
        let json: Value = serde_json::from_slice(&bytes).map_err(|_| format!("Couldn't read package.json in {name}."))?;
        Self::read(&json).ok_or_else(|| format!("{name} doesn't contain an extension with commands for Windows."))
    }

    pub fn read(v: &Value) -> Option<Self> {
        let commands = list(v, "commands", Command::read);
        // Two that differ only in case would share one file on Windows.
        let name = v["name"].as_str().filter(|n| plain_name(n))?.to_owned();
        (!commands.is_empty()).then(|| Self {
            title: v["title"].as_str().unwrap_or(&name).to_owned(),
            description: text(v, "description"),
            author: v["owner"].as_str().or(v["author"].as_str()).unwrap_or("").to_owned(),
            license: text(v, "license"),
            icon: v["icon"].as_str().map(String::from),
            platforms: platforms(v),
            preferences: list(v, "preferences", Preference::read),
            commands,
            name,
        })
    }

    pub fn for_windows(&self) -> bool {
        on_windows(self.platforms.as_ref())
    }
    pub fn command(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == name)
    }
}

/// `90s`, `1m`, `12h` or `1d`, never faster than once a minute.
pub fn interval(raw: &str) -> Option<Duration> {
    let raw = raw.trim().to_lowercase();
    let unit = match raw.chars().last()? {
        's' => 1.0,
        'm' => 60.0,
        'h' => 3600.0,
        'd' => 86400.0,
        _ => return None,
    };
    let seconds = raw[..raw.len() - 1].parse::<f64>().ok().filter(|n| *n > 0.0)? * unit;
    Duration::try_from_secs_f64(seconds.max(60.0)).ok().filter(|d| d.as_secs() < 10 * 365 * 86400)
}

/// Seconds until the next run after `failures` in a row: doubled each time, a day at most, plus a phase of
/// its own so that commands don't all start at once.
pub fn wait(id: &str, every: Duration, failures: u32) -> u64 {
    let base = every.as_secs_f64();
    let hash = id.bytes().fold(5381u64, |h, b| h.wrapping_mul(33).wrapping_add(b as u64));
    let bound = (base * 0.1).min(300.0) as u64;
    let phase = if bound >= 1 { hash % bound } else { 0 };
    (base * 2f64.powi(failures.min(30) as i32)).min(base.max(86400.0)) as u64 + phase
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_windows_half() {
        let m = Manifest::read(&json!({
            "name": "x", "title": "X", "platforms": ["macOS", "Windows"],
            "preferences": [{ "name": "app", "type": "textfield", "default": { "macOS": "a", "Windows": "b" }, "required": true }],
            "commands": [
                { "name": "one", "title": "One", "mode": "no-view", "interval": "10s" },
                { "name": "mac", "title": "Mac", "mode": "view", "platforms": ["macOS"] },
                { "name": "../up", "title": "Up", "mode": "view" },
                { "name": "nul", "title": "Device", "mode": "view" },
            ],
        }))
        .unwrap();
        assert_eq!(m.commands.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["one"]);
        assert_eq!(m.commands[0].interval, Some(Duration::from_secs(60)));
        assert_eq!(m.preferences[0].runtime(None), Some(json!("b")));
        assert!(!m.preferences[0].missing(None));
        assert!(m.preferences[0].missing(Some(&json!(""))));
        assert!(Manifest::read(&json!({ "name": "..", "commands": [{ "name": "a", "title": "A" }] })).is_none());
    }

    #[test]
    fn intervals_and_backoff() {
        assert_eq!(interval("1.5h"), Some(Duration::from_secs(5400)));
        for bad in ["", "m", "0m", "-1m", "5", "1e999d", "5 weeks", "é"] {
            assert_eq!(interval(bad), None, "{bad}");
        }
        let hour = Duration::from_secs(3600);
        assert!((3600..3900).contains(&wait("a", hour, 0)));
        assert!((14400..14700).contains(&wait("a", hour, 2)));
        assert!(wait("a", hour, 99) <= 86400 + 300);
    }
}
