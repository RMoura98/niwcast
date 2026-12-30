use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const DEFAULT_HOTKEY: &str = "Alt+Shift+Space";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// For example `Alt+Shift+Space`. Alt+Space works once no other app holds it.
    pub hotkey: String,
    /// Close the panel when another window is clicked.
    pub hide_on_blur: bool,
    pub clipboard_history: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { hotkey: DEFAULT_HOTKEY.into(), hide_on_blur: true, clipboard_history: true }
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
                let saved = path
                    .parent()
                    .map_or(Ok(()), fs::create_dir_all)
                    .and_then(|_| fs::write(path, serde_json::to_string_pretty(&settings)?));
                (settings, saved.err().map(|e| format!("cannot create settings.json: {e}")))
            }
            Err(e) => (Self::default(), Some(format!("cannot read settings.json: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_keys_use_defaults() {
        let s: Settings = serde_json::from_str(r#"{"hotkey":"Alt+Space"}"#).unwrap();
        assert_eq!(s.hotkey, "Alt+Space");
        assert!(s.hide_on_blur && s.clipboard_history);
    }
}
