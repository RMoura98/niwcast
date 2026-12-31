//! The app's own settings as the settings window shows them. Titles, options and defaults follow
//! Tinycast (AGPL-3.0): Features/Settings/AppSettings.swift and Features/Settings/Panes/GeneralSettingsView.swift
use crate::settings::Settings;
use niwcast_feature::{Control, Field, Value};
use serde_json::Number;

const TONES: &[(&str, &str)] = &[
    ("none", "👋"),
    ("light", "👋🏻"),
    ("mediumLight", "👋🏼"),
    ("medium", "👋🏽"),
    ("mediumDark", "👋🏾"),
    ("dark", "👋🏿"),
];

/// What the compact bar's buttons can open, in Tinycast's order (AGPL-3.0): Tinycast/Features/Launcher/Model/CommandID.swift
const BAR: &[(&str, &str)] = &[
    ("", "None"),
    ("cmd:clipboard", "Clipboard History"),
    ("cmd:emoji", "Search Emoji & Symbols"),
    ("f:files-system/search-files", "Search Files"),
    ("f:quicklinks/search", "Search Quicklinks"),
    ("f:notes-snippets/snippets.search", "Search Snippets"),
    ("f:notes-snippets/notes.show", "Show Notes"),
    ("f:calendar-widgets/my-schedule", "My Schedule"),
    ("f:ai/quick-ai", "Quick AI"),
];

/// Each key is a key of settings.json.
pub fn schema() -> Vec<Field> {
    let choice = |options: &[(&str, &str)]| Control::Choice {
        options: options.iter().map(|(value, label)| (value.to_string(), label.to_string())).collect(),
    };
    let on = || Control::Toggle;
    let layouts = std::iter::once((String::new(), "None".to_string())).chain(niwcast_windows::input_layouts()).collect();
    let all = [
        ("hotkey", "Show Launcher", "", Control::Text),
        ("trayIcon", "Show in system tray", "", on()),
        ("popToRoot", "Pop to Root Search", "", choice(&[
            ("0", "Immediately"), ("5", "After 5 seconds"), ("15", "After 15 seconds"), ("30", "After 30 seconds"),
            ("60", "After 60 seconds"), ("90", "After 90 seconds"),
        ])),
        ("escapeKey", "Escape Key Behavior", "", choice(&[
            ("navigateBackOrClose", "Navigate back or close window"), ("closeAndPopToRoot", "Close window and pop to root"),
        ])),
        ("inputLayout", "Auto-switch input source", "", Control::Choice { options: layouts }),
        ("hideOnBlur", "Close when another window is clicked", "", on()),
        ("appearance", "Appearance", "", choice(&[("system", "System"), ("light", "Light"), ("dark", "Dark")])),
        ("glass", "Glass background", "Lets the desktop show through the launcher, blurred.", on()),
        ("iconStyle", "Icon style", "", choice(&[("system", "System"), ("colorful", "Colorful")])),
        ("animations", "Show animations", "", on()),
        ("interfaceSize", "Interface size", "", choice(&[("1.0", "Default"), ("1.1", "Large"), ("1.2", "Larger")])),
        ("windowMode", "Window mode", "", choice(&[("expanded", "Expanded"), ("compact", "Compact")])),
        ("compactWidgets", "Show Widgets in Compact Mode", "", on()),
        ("barButton1", "Compact bar, first button", "", choice(BAR)),
        ("barButton2", "Compact bar, second button", "", choice(BAR)),
        ("barButton3", "Compact bar, third button", "", choice(BAR)),
        ("barButton4", "Compact bar, fourth button", "", choice(BAR)),
        ("followCursor", "Follow the cursor across displays", "", on()),
        ("dragToMove", "Drag to move the launcher", "", on()),
        ("numberFormat", "Number format", "", choice(&[("system", "System"), ("english", "English")])),
        ("showSuggestions", "Show suggestions", "", on()),
        ("searchSensitivity", "Search sensitivity", "", choice(&[("low", "Low"), ("medium", "Medium"), ("high", "High")])),
        ("clipboardHistory", "Enable Clipboard History", "", on()),
        ("clipDays", "Keep history for", "", choice(&[
            ("1", "1 Day"), ("7", "1 Week"), ("30", "1 Month"), ("90", "3 Months"), ("180", "6 Months"),
            ("365", "1 Year"), ("-1", "Forever"),
        ])),
        ("clipTextSearch", "Search text in images and PDFs", "", on()),
        ("clipExcluded", "Excluded Applications", "", Control::Text),
        ("clipAction", "Default action", "", choice(&[
            ("paste", "Paste"), ("copy", "Copy to Clipboard"), ("plain", "Paste as Plain Text"),
        ])),
        ("appFolders", "Folders", "", Control::Text),
        ("appsEnabled", "Enable Applications", "", on()),
        ("windowsSettingsEnabled", "Enable Windows Settings", "", on()),
        ("commandsEnabled", "Enable Commands", "", on()),
        ("emojiSearch", "Enable Emoji Search", "", on()),
        ("emojiSkinTone", "Emoji Skin Tone", "", choice(TONES)),
        ("emojiColumns", "Column Count", "", choice(&[("6", "6"), ("7", "7"), ("8", "8"), ("9", "9"), ("10", "10")])),
    ];
    let field = |(key, label, help, control): (&str, &str, &str, Control)| Field {
        key: key.into(), label: label.into(), help: help.into(), control,
    };
    all.into_iter().map(field).collect()
}

/// With the chosen keyboard layout in its menu, also when it is no longer on this PC.
pub fn schema_for(settings: &Settings) -> Vec<Field> {
    let mut all = schema();
    let chosen = &settings.input_layout;
    if let Some(Control::Choice { options }) = all.iter_mut().find(|f| f.key == "inputLayout").map(|f| &mut f.control) {
        if !options.iter().any(|(id, _)| id == chosen) {
            options.push((chosen.clone(), "Not on this PC".into()));
        }
    }
    all
}

/// A menu's values are text, so numbers with a menu are written as text here.
pub fn values(settings: &Settings) -> Value {
    let saved = serde_json::to_value(settings).unwrap_or_default();
    let shown = schema().into_iter().map(|f| {
        let value = saved[&f.key].clone();
        let value = match (&f.control, &value) {
            (Control::Choice { .. }, Value::Number(n)) => n.to_string().into(),
            _ => value,
        };
        (f.key, value)
    });
    Value::Object(shown.collect())
}

/// `settings` with these values. Keys the settings window doesn't know are left alone.
pub fn with(settings: &Settings, values: &Value) -> Result<Settings, String> {
    let mut next = serde_json::to_value(settings).map_err(|e| e.to_string())?;
    for field in schema() {
        let Some(value) = values.get(&field.key) else { continue };
        next[&field.key] = match (&next[&field.key], value) {
            (Value::Number(_), Value::String(text)) => {
                text.parse::<Number>().map_err(|_| format!("\"{}\" can't be set to that.", field.label))?.into()
            }
            _ => value.clone(),
        };
    }
    serde_json::from_value(next).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_field_has_a_value_it_can_take() {
        let shown = values(&Settings::default());
        for field in schema() {
            let value = &shown[&field.key];
            let ok = match &field.control {
                Control::Toggle => value.is_boolean(),
                Control::Choice { options } => options.iter().any(|(v, _)| Some(v.as_str()) == value.as_str()),
                _ => value.is_string(),
            };
            assert!(ok, "{} is {value}", field.key);
        }
    }

    #[test]
    fn values_come_back_the_same() {
        let settings = Settings { clip_days: -1, interface_size: 1.1, ..Settings::default() };
        assert_eq!(with(&Settings::default(), &values(&settings)).unwrap(), settings);
        assert!(with(&settings, &json!({ "clipDays": "soon" })).is_err());
        assert!(with(&settings, &json!({ "unknown": 1 })).unwrap() == settings);
    }

    #[test]
    fn every_menu_option_is_accepted() {
        for field in schema() {
            let Control::Choice { options } = field.control else { continue };
            for (value, _) in options {
                let set = with(&Settings::default(), &json!({ &field.key: value })).unwrap();
                assert_eq!(values(&set)[&field.key], json!(value), "{}", field.key);
            }
        }
    }
}
