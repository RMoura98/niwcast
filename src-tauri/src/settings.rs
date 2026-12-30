use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::Path};

pub const DEFAULT_HOTKEY: &str = "Alt+Shift+Space";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// For example `Alt+Shift+Space`. Alt+Space works once no other app holds it.
    pub hotkey: String,
    /// Close the panel when another window is clicked.
    pub hide_on_blur: bool,
    pub clipboard_history: bool,
    /// `dark`, `light` or `system`.
    pub appearance: String,
    /// Lets the desktop show through, blurred.
    pub glass: bool,
    /// `expanded` or `compact`, a slim bar that grows while typing.
    pub window_mode: String,
    /// 1.0, 1.1 or 1.2.
    pub interface_size: f64,
    /// Opens on the display the cursor is on, not always on the main one.
    pub follow_cursor: bool,
    /// Command id to keys, such as `"cmd:clipboard": "Alt+Shift+V"`.
    pub shortcuts: BTreeMap<String, String>,
    /// Each area's own settings.
    pub features: BTreeMap<String, Value>,
    /// Keys a newer version wrote, kept when saving.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { hotkey: DEFAULT_HOTKEY.into(), hide_on_blur: true, clipboard_history: true,
            appearance: "dark".into(), glass: false, window_mode: "expanded".into(),
            interface_size: 1.0, follow_cursor: true,
            shortcuts: BTreeMap::new(), features: BTreeMap::new(), other: Map::new() }
    }
}

impl Settings {
    /// Reads the file, creating it on first run. A broken file is left alone and defaults are used.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
                Ok(settings) => (settings, None),
                Err(e) => (Self::default(), Some(format!("settings.json is not valid: {e}"))),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let settings = Self::default();
                let saved = settings.save(path);
                (settings, saved.err().map(|e| format!("cannot create settings.json: {e}")))
            }
            Err(e) => (Self::default(), Some(format!("cannot read settings.json: {e}"))),
        }
    }

    /// The panel's size in logical pixels.
    pub fn panel_size(&self, slim: bool) -> (f64, f64) {
        let scale = self.interface_size.clamp(1.0, 1.2);
        (750.0 * scale, if slim { 64.0 } else { 475.0 } * scale)
    }

    pub fn is_compact(&self) -> bool {
        self.window_mode == "compact"
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        save(path, &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?)
    }
}

/// Writes beside the file and swaps it in, so a crash cannot leave half a file.
pub fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let part = path.with_extension("part");
    path.parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|_| fs::write(&part, bytes))
        .and_then(|_| fs::rename(&part, path))
        .map_err(|e| e.to_string())
}

/// `saved` over `defaults`, key by key.
pub fn merge(defaults: Value, saved: Option<&Value>) -> Value {
    match (defaults, saved) {
        (Value::Object(mut all), Some(Value::Object(saved))) => {
            all.extend(saved.clone());
            Value::Object(all)
        }
        (defaults, _) => defaults,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn missing_keys_use_defaults() {
        let s: Settings = serde_json::from_str(r#"{"hotkey":"Alt+Space"}"#).unwrap();
        assert_eq!(s.hotkey, "Alt+Space");
        assert!(s.hide_on_blur && s.clipboard_history);
    }

    #[test]
    fn unknown_keys_survive() {
        let s: Settings = serde_json::from_str(r#"{"later":1}"#).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap()["later"], 1);
    }

    #[test]
    fn merging() {
        let saved = json!({ "b": 3, "old": true });
        assert_eq!(merge(json!({ "a": 1, "b": 2 }), Some(&saved)), json!({ "a": 1, "b": 3, "old": true }));
        assert_eq!(merge(json!({ "a": 1 }), Some(&json!("damaged"))), json!({ "a": 1 }));
    }
}
