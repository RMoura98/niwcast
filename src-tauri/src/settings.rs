use niwcast_core::{emoji::SkinTone, text::Sensitivity};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeMap, fs, path::Path};

pub const DEFAULT_HOTKEY: &str = "Alt+Space";
/// The default until 30 Dec 2026. Every settings.json from before holds it, chosen or not.
const FIRST_HOTKEY: &str = "Alt+Shift+Space";
/// Written to settings.json, so that a file is moved to new defaults only once.
const DEFAULTS: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// For example `Alt+Space`. While another app holds it, the settings crate uses Alt+Shift+Space.
    pub hotkey: String,
    /// Close the panel when another window is clicked.
    pub hide_on_blur: bool,
    pub clipboard_history: bool,
    /// `dark`, `light` or `system`.
    pub appearance: String,
    /// Lets the desktop show through, blurred.
    pub animations: bool,
    /// `expanded` or `compact`, a slim bar that grows while typing.
    pub window_mode: String,
    /// Widgets under the compact bar, in place of its buttons.
    pub compact_widgets: bool,
    /// The buttons beside the compact bar, each a row's id or empty.
    pub bar_button1: String,
    pub bar_button2: String,
    pub bar_button3: String,
    pub bar_button4: String,
    /// 1.0, 1.1 or 1.2.
    pub interface_size: f64,
    /// Opens on the display the cursor is on, not always on the main one.
    pub follow_cursor: bool,
    /// Dragging the search bar moves the panel.
    pub drag_to_move: bool,
    /// `system` follows the appearance, `colorful` paints every tile in its colour.
    pub icon_style: String,
    /// The keyboard layout while the panel is open, as `input_layouts` names it. Empty leaves it alone.
    pub input_layout: String,
    pub tray_icon: bool,
    /// Seconds after closing in which the panel opens where it was left. 0 always starts over.
    pub pop_to_root: u64,
    /// `navigateBackOrClose` or `closeAndPopToRoot`.
    pub escape_key: String,
    /// `system` or `english`, for the calculator.
    pub number_format: String,
    pub show_suggestions: bool,
    pub search_sensitivity: Sensitivity,
    /// Days to keep copies that aren't pinned. -1 keeps them.
    pub clip_days: i32,
    /// Reads the text in copied pictures and PDFs while the PC is idle.
    pub clip_text_search: bool,
    /// What Enter does on the clipboard page: `paste`, `copy` or `plain`.
    pub clip_action: String,
    /// Programs whose copies aren't kept, with `;` between them.
    pub clip_excluded: String,
    /// More folders to look for apps in, or single programs, with `;` between them.
    pub app_folders: String,
    /// Whole kinds of result, with their hotkeys.
    pub apps_enabled: bool,
    pub windows_settings_enabled: bool,
    pub commands_enabled: bool,
    pub emoji_search: bool,
    pub emoji_skin_tone: SkinTone,
    pub emoji_columns: usize,
    /// Which defaults the file was written with. A file without it is from before the first change.
    #[serde(default)]
    pub defaults: u32,
    /// Each area's own settings.
    pub features: BTreeMap<String, Value>,
    /// Keys a newer version wrote, kept when saving.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { hotkey: DEFAULT_HOTKEY.into(), hide_on_blur: true, clipboard_history: true,
            appearance: "dark".into(), animations: true, window_mode: "expanded".into(), compact_widgets: false,
            bar_button1: "cmd:clipboard".into(), bar_button2: "cmd:emoji".into(),
            bar_button3: "f:files-system/search-files".into(), bar_button4: "f:quicklinks/search".into(),
            interface_size: 1.0, follow_cursor: true, drag_to_move: false, icon_style: "system".into(), input_layout: String::new(),
            tray_icon: true, pop_to_root: 0, escape_key: "navigateBackOrClose".into(),
            number_format: "system".into(), show_suggestions: true, search_sensitivity: Sensitivity::default(),
            clip_days: 90, clip_text_search: false, clip_action: "paste".into(),
            clip_excluded: niwcast_windows::DEFAULT_IGNORED_APPS.join(";"),
            app_folders: String::new(), apps_enabled: true, windows_settings_enabled: true, commands_enabled: true,
            emoji_search: true, emoji_skin_tone: SkinTone::default(), emoji_columns: 8,
            defaults: DEFAULTS, features: BTreeMap::new(), other: Map::new() }
    }
}

impl Settings {
    /// Reads the file, creating it on first run. A broken file is left alone and defaults are used.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        match fs::read_to_string(path) {
            Ok(text) => match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
                Ok(settings) => {
                    let mut settings: Self = settings;
                    let saved = if settings.update_defaults() { settings.save(path) } else { Ok(()) };
                    (settings, saved.err().map(|e| format!("cannot update settings.json: {e}")))
                }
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

    /// Moves a file with the old default hotkey to the new one. A person who then picks the old one keeps it.
    fn update_defaults(&mut self) -> bool {
        if self.defaults >= DEFAULTS {
            return false;
        }
        if self.hotkey == FIRST_HOTKEY {
            self.hotkey = DEFAULT_HOTKEY.into();
        }
        self.defaults = DEFAULTS;
        true
    }

    /// Reads a file that was edited by hand while Niwcast runs.
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("settings.json can't be used: {e}"))
    }

    /// Names in this file that mean nothing to Niwcast and weren't in it before.
    pub fn unknown_since(&self, before: &Self) -> Option<String> {
        let mut new = self.other.keys().filter(|k| !before.other.contains_key(*k));
        let first = new.next()?;
        let more = new.count();
        Some(match more {
            0 => format!("settings.json has an unknown setting “{first}”."),
            _ => format!("settings.json has an unknown setting “{first}” (+{more} more)."),
        })
    }

    /// Whether this kind of command is switched off. Commands on another page's own feature follow that feature.
    pub fn is_off(&self, command: &str) -> bool {
        const ELSEWHERE: &[&str] = &["niwcast:clipboard", "niwcast:paste-next", "niwcast:emoji"];
        match command.split_once(':').map(|(area, _)| area) {
            Some("app") => !self.apps_enabled,
            Some("windows-settings") => !self.windows_settings_enabled,
            Some("niwcast" | "settings") => !self.commands_enabled && !ELSEWHERE.contains(&command),
            _ => false,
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
    fn the_old_default_hotkey_moves_once() {
        let read = |text: &str| serde_json::from_str::<Settings>(text).unwrap();
        let mut old = read(r#"{"hotkey":"Alt+Shift+Space"}"#);
        assert!(old.update_defaults());
        assert_eq!(old.hotkey, "Alt+Space");
        old.hotkey = FIRST_HOTKEY.into();
        let mut chosen = read(&serde_json::to_string(&old).unwrap());
        assert!(!chosen.update_defaults());
        assert_eq!(chosen.hotkey, FIRST_HOTKEY);
        let mut own = read(r#"{"hotkey":"Ctrl+Space"}"#);
        assert!(own.update_defaults());
        assert_eq!(own.hotkey, "Ctrl+Space");
    }

    #[test]
    fn hand_edits() {
        let before = Settings::parse(r#"{"later":1}"#).unwrap();
        let after = Settings::parse(r#"{"later":1,"trayicon":false,"zzz":1}"#).unwrap();
        assert!(after.unknown_since(&before).unwrap().contains("trayicon\u{201d} (+1 more)"));
        assert_eq!(before.unknown_since(&after), None);
        assert!(Settings::parse("{\n\"trayIcon\": false,\n}").unwrap_err().contains("line 3"));
        assert!(Settings::parse(r#"{"trayIcon":"no"}"#).is_err());
    }

    #[test]
    fn kinds_that_are_off() {
        let off = Settings { apps_enabled: false, commands_enabled: false, ..Settings::default() };
        for (command, is_off) in [("app:x", true), ("niwcast:quit", true), ("settings:open", true), ("niwcast:emoji", false), ("windows-settings:x", false), ("ai:ask", false)] {
            assert_eq!(off.is_off(command), is_off, "{command}");
        }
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
