//! Turns what was typed into rows, and runs the row that was picked.
use crate::{log::Log, settings::Settings, App};
use serde::Serialize;
use tauri::{AppHandle, Manager};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: &'static str,
    pub label: &'static str,
    /// Key caps, such as `["Ctrl", "Enter"]`.
    pub keys: &'static [&'static str],
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub accessory: String,
    pub section: String,
    /// A data URL.
    pub icon: Option<String>,
    /// A drawing the UI ships, or an emoji.
    pub symbol: Option<String>,
    pub highlights: Vec<(usize, usize)>,
    pub actions: Vec<Action>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Outcome {
    Close,
    View(String),
    Fill(String),
    Refresh,
}

struct Command {
    id: &'static str,
    title: &'static str,
    symbol: &'static str,
}

const COMMANDS: &[Command] = &[
    Command { id: "cmd:clipboard", title: "Clipboard History", symbol: "clipboard" },
    Command { id: "cmd:emoji", title: "Search Emoji", symbol: "emoji" },
    Command { id: "cmd:settings", title: "Settings", symbol: "settings" },
    Command { id: "cmd:log", title: "Show Log", symbol: "log" },
    Command { id: "cmd:quit", title: "Quit Niwcast", symbol: "quit" },
];

const OPEN: Action = Action { id: "open", label: "Open", keys: &["Enter"] };

pub struct Results {}

impl Results {
    pub fn start(_app: &AppHandle, _settings: &Settings, _log: &Log) -> Self {
        Self {}
    }

    pub fn search(&self, _view: &str, query: &str) -> Vec<Row> {
        let q = query.trim().to_lowercase();
        COMMANDS
            .iter()
            .filter(|c| c.title.to_lowercase().contains(&q))
            .map(|c| Row {
                id: c.id.into(),
                title: c.title.into(),
                accessory: "Command".into(),
                section: "Commands".into(),
                symbol: Some(c.symbol.into()),
                actions: vec![OPEN],
                ..Row::default()
            })
            .collect()
    }

    pub fn run(&self, app: &AppHandle, id: &str, _action: &str, _query: &str) -> Result<Outcome, String> {
        let state = app.state::<App>();
        match id {
            "cmd:quit" => {
                app.exit(0);
                Ok(Outcome::Close)
            }
            "cmd:settings" => open_file(&state.settings_path),
            "cmd:log" => open_file(state.log.path()),
            "cmd:clipboard" => Ok(Outcome::View("clipboard".into())),
            "cmd:emoji" => Ok(Outcome::View("emoji".into())),
            _ => Err("That result is no longer available.".into()),
        }
    }
}

/// Opens one of Niwcast's own text files in Notepad.
fn open_file(path: &std::path::Path) -> Result<Outcome, String> {
    std::process::Command::new("notepad.exe")
        .arg(path)
        .spawn()
        .map(|_| Outcome::Close)
        .map_err(|e| format!("Couldn't open the file: {e}"))
}
