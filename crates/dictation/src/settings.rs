//! The settings, with Tinycast's names, choices and defaults.
// Ported from Tinycast: Tinycast/Features/Dictation/Settings/DictationSettingsView.swift and the types in
// Tinycast/Features/Dictation/Model.
use crate::models::{Model, MODELS};
use crate::wire::Engine;
use niwcast_feature::{json, Control, Field, Value};
use serde::Deserialize;
use std::time::Duration;

/// Tinycast's language list. The value is the name the model is prompted with.
const LANGUAGES: [&str; 30] = [
    "Arabic", "Cantonese", "Chinese", "Czech", "Danish", "Dutch", "English", "Filipino", "Finnish", "French", "German",
    "Greek", "Hindi", "Hungarian", "Indonesian", "Italian", "Japanese", "Korean", "Macedonian", "Malay", "Persian",
    "Polish", "Portuguese", "Romanian", "Russian", "Spanish", "Swedish", "Thai", "Turkish", "Vietnamese",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    PushToTalk,
    Toggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Destination {
    Paste,
    Copy,
    Both,
}

impl Destination {
    pub fn pastes(self) -> bool {
        self != Self::Copy
    }
    pub fn copies(self) -> bool {
        self != Self::Paste
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub mode: Mode,
    pub hold_key: String,
    pub play_sounds: bool,
    pub engine: Engine,
    model: String,
    language: String,
    idle_release: u64,
    /// Empty for the system default.
    pub microphone: String,
    pub destination: Destination,
    pub live_insertion: bool,
    pub adapt_capitalization: bool,
}

pub fn defaults() -> Value {
    json!({
        "enabled": false, "mode": "toggle", "holdKey": "", "playSounds": true,
        "engine": "parakeet", "model": "redux", "language": "", "idleRelease": "1",
        "microphone": "", "destination": "paste", "liveInsertion": false, "adaptCapitalization": true,
    })
}

impl Settings {
    /// A value that makes no sense counts as its default, so a hand-edited file can't break dictation.
    pub fn read(value: &Value) -> Self {
        let defaults = defaults();
        fn get<T: for<'a> Deserialize<'a>>(value: &Value, defaults: &Value, key: &str) -> T {
            T::deserialize(&value[key])
                .or_else(|_| T::deserialize(&defaults[key]))
                .unwrap_or_else(|e| unreachable!("the default of {key} does not fit: {e}"))
        }
        macro_rules! get {
            ($key:literal) => {
                get(value, &defaults, $key)
            };
        }
        let idle: String = get!("idleRelease");
        Self {
            enabled: get!("enabled"),
            mode: get!("mode"),
            hold_key: get!("holdKey"),
            play_sounds: get!("playSounds"),
            engine: get!("engine"),
            model: get!("model"),
            language: get!("language"),
            idle_release: idle.parse().unwrap_or(1),
            microphone: get!("microphone"),
            destination: get!("destination"),
            live_insertion: get!("liveInsertion"),
            adapt_capitalization: get!("adaptCapitalization"),
        }
    }

    /// The chosen model, or the engine's first one if the choice belongs to the other engine.
    pub fn model(&self) -> &'static Model {
        let of_engine = || MODELS.iter().filter(|m| m.engine == self.engine);
        of_engine().find(|m| m.id == self.model).or_else(|| of_engine().next()).unwrap_or(&MODELS[0])
    }

    pub fn language(&self) -> Option<String> {
        (self.engine == Engine::Qwen && LANGUAGES.contains(&self.language.as_str())).then(|| self.language.clone())
    }

    /// `None` keeps the model in memory.
    pub fn idle_release(&self) -> Option<Duration> {
        (self.idle_release > 0).then(|| Duration::from_secs(self.idle_release.min(24 * 60) * 60))
    }

    /// The key to hold, if hold to talk uses a single key.
    pub fn hold_key(&self) -> Option<&str> {
        (self.enabled && self.mode == Mode::PushToTalk && !self.hold_key.is_empty()).then_some(self.hold_key.as_str())
    }
}

/// `microphones` are pairs of id and name.
pub fn schema(settings: &Settings, microphones: Vec<(String, String)>) -> Vec<Field> {
    let field = |key: &str, label: &str, help: &str, control| Field {
        key: key.into(),
        label: label.into(),
        help: help.into(),
        control,
    };
    let choice = |options: &[(&str, &str)]| Control::Choice {
        options: options.iter().map(|(value, label)| (value.to_string(), label.to_string())).collect(),
    };
    let model = settings.model();
    let models: Vec<_> = MODELS.iter().filter(|m| m.engine == settings.engine).map(|m| (m.id, m.title)).collect();
    let engine = match settings.engine {
        Engine::Parakeet => "Fast and memory-efficient · 25 languages",
        Engine::Qwen => "More languages, but slower · 30 languages and 22 Chinese dialects",
    };
    let mut inputs =
        vec![(String::new(), if microphones.is_empty() { "No microphone available" } else { "System default" }.into())];
    if !settings.microphone.is_empty() && !microphones.iter().any(|(id, _)| *id == settings.microphone) {
        inputs.push((settings.microphone.clone(), "Chosen microphone (not connected)".into()));
    }
    inputs.extend(microphones);

    let mut fields = vec![
        field("enabled", "Enable Dictation", "Transcribe speech on your PC with a local model.", Control::Toggle),
        field(
            "mode",
            "Shortcut behavior",
            "Hold the shortcut and release it to transcribe, or press it to start and again to stop.",
            choice(&[("pushToTalk", "Hold to talk"), ("toggle", "Press to start or stop")]),
        ),
        field(
            "holdKey",
            "Hold a single key",
            "For hold to talk without a shortcut. Pressing another key with it cancels, so Ctrl+C still works.",
            choice(&[("", "Off"), ("rightCtrl", "Right Ctrl"), ("leftCtrl", "Left Ctrl")]),
        ),
        field("playSounds", "Play sounds", "Play a sound when recording starts and stops.", Control::Toggle),
        field("engine", "Engine", engine, choice(&[("parakeet", "Parakeet"), ("qwen", "Qwen")])),
        field("model", "Model", model.summary, choice(&models)),
    ];
    if settings.engine == Engine::Qwen {
        let mut languages = vec![("", "Auto")];
        languages.extend(LANGUAGES.iter().map(|l| (*l, *l)));
        fields.push(field("language", "Language", "", choice(&languages)));
    }
    fields.extend([
        field(
            "idleRelease",
            "Release model from memory",
            "Releasing it when idle frees memory. The next dictation takes a moment longer.",
            choice(&[
                ("0", "Never"),
                ("1", "1 minute"),
                ("2", "2 minutes"),
                ("5", "5 minutes"),
                ("10", "10 minutes"),
                ("15", "15 minutes"),
                ("20", "20 minutes"),
                ("30", "30 minutes"),
                ("60", "1 hour"),
            ]),
        ),
        field("microphone", "Microphone", "", Control::Choice { options: inputs }),
        field(
            "destination",
            "When finished",
            "",
            choice(&[("paste", "Paste in active app"), ("copy", "Copy to clipboard"), ("both", "Paste and copy")]),
        ),
        field(
            "liveInsertion",
            "Insert while recording",
            "Paste each chunk as you speak, instead of only when finished.",
            Control::Toggle,
        ),
        field(
            "adaptCapitalization",
            "Adapt capitalization",
            "Match the first letter to the text before the cursor. Press Enter to finish dictating or Esc to cancel.",
            Control::Toggle,
        ),
    ]);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_is_offered() {
        for engine in ["parakeet", "qwen"] {
            let mut value = defaults();
            value["engine"] = json!(engine);
            let settings = Settings::read(&value);
            value["model"] = json!(settings.model().id);
            for field in schema(&settings, vec![]) {
                if let Control::Choice { options } = &field.control {
                    let chosen = value[&field.key].as_str().unwrap();
                    assert!(options.iter().any(|(v, _)| v == chosen), "{} = {chosen:?}", field.key);
                }
            }
        }
        assert!(!Settings::read(&defaults()).enabled, "nothing may record before the person turns it on");
    }

    #[test]
    fn odd_values_fall_back() {
        let s = Settings::read(&json!({ "mode": 3, "engine": "qwen", "model": "redux", "language": "Klingon" }));
        assert_eq!((s.mode, s.model().id, s.language()), (Mode::Toggle, "qwen-0.6b", None));
        assert_eq!(Settings::read(&Value::Null), Settings::read(&defaults()));
        assert_eq!(Settings::read(&json!({ "idleRelease": "0" })).idle_release(), None);
    }

    #[test]
    fn only_qwen_gets_a_language() {
        let read = |engine: &str| Settings::read(&json!({ "engine": engine, "language": "French" })).language();
        assert_eq!((read("qwen"), read("parakeet")), (Some("French".into()), None));
    }
}
