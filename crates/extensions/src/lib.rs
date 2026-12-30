//! Finds, installs and runs Raycast-format extensions in Niwcast. See README.md.
//! The runtime is a port of the one Tinycast had until commit c5328552 (AGPL-3.0).

mod app;
pub mod crypto;
pub mod engine;
pub mod manifest;
pub mod net;
pub mod node;
pub mod permissions;
mod session;
mod sqlite;
pub mod storage;
pub mod store;
pub mod tray;
pub mod win;

use niwcast_feature::{json, Command, Control, Feature, Field, HostRef, Input, Outcome, Result, Value, Values};
use std::sync::Arc;

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    let app = app::App::new(host)?;
    Ok(Box::new(Extensions { app }))
}

struct Extensions {
    app: Arc<app::App>,
}

impl Extensions {
    /// `cmd.<extension>.<command>`; both names may hold dots, so it is matched against what is installed.
    fn launch(&self, id: &str) -> Option<app::Launch> {
        let rest = id.strip_prefix("cmd.")?;
        self.app.list().iter().find_map(|e| {
            let command = rest.strip_prefix(e.manifest.name.as_str())?.strip_prefix('.')?;
            self.app.find(&e.manifest.name, command).ok()
        })
    }
}

impl Feature for Extensions {
    fn id(&self) -> &'static str {
        "extensions"
    }

    fn commands(&self) -> Vec<Command> {
        let mut list = vec![
            Command::new("store", "Search Extensions", "puzzle").keywords(["store", "install", "add", "plugins"]),
            Command::new("manage", "Manage Extensions", "puzzle").keywords(["extension settings", "uninstall", "permissions", "plugins"]),
        ];
        if self.app.enabled() {
            for extension in self.app.list().into_iter().filter(|e| self.app.on(&e.manifest.name)) {
                let m = &extension.manifest;
                for c in m.commands.iter().filter(|c| self.app.shown(&m.name, c)) {
                    let mut command = Command::new(format!("cmd.{}.{}", m.name, c.name), &c.title, "puzzle").keywords(c.keywords.iter().chain([&m.title]));
                    command.inputs = c.arguments.iter().map(|a| Input {
                        options: a.options.clone(),
                        is_optional: !a.required,
                        is_secret: a.kind == "password",
                        ..Input::new(&a.name, &a.placeholder)
                    }).collect();
                    command.has_icon = self.app.icon_file(&extension, c).is_some();
                    if let Some(emoji) = c.icon.as_ref().or(m.icon.as_ref()).filter(|i| !command.has_icon && !i.is_ascii()) {
                        command.symbol = emoji.clone();
                    }
                    let stored = self.app.storage.get(&m.name, "subtitles", &c.name);
                    let subtitle = stored.as_ref().and_then(Value::as_str).unwrap_or(&c.subtitle);
                    command.subtitle = if subtitle.is_empty() { m.title.clone() } else { subtitle.into() };
                    list.push(command);
                }
            }
        }
        list
    }

    fn run(&self, id: &str, _action: &str, _query: &str) -> Result<Outcome> {
        if matches!(id, "store" | "manage") {
            return Ok(Outcome::View(id.into()));
        }
        let launch = self.launch(id).ok_or("That extension isn't installed any more.")?;
        // From a hotkey, nothing is typed yet.
        if self.app.on(&launch.extension.manifest.name) && launch.command.arguments.iter().any(|a| a.required) {
            return Ok(Outcome::Ask { id: id.into(), values: Values::new() });
        }
        self.app.open(launch.filled(&Values::new()))?;
        Ok(Outcome::View("command".into()))
    }

    fn run_with(&self, id: &str, action: &str, query: &str, values: &Values) -> Result<Outcome> {
        let Some(launch) = self.launch(id).filter(|l| !l.command.arguments.is_empty()) else { return self.run(id, action, query) };
        if let Some(argument) = launch.command.arguments.iter().find(|a| a.required && values.get(&a.name).is_none_or(String::is_empty)) {
            return Err(format!("{} is required.", argument.placeholder));
        }
        self.app.open(launch.filled(values))?;
        Ok(Outcome::View("command".into()))
    }

    fn icon(&self, id: &str) -> Option<Vec<u8>> {
        let launch = self.launch(id)?;
        std::fs::read(self.app.icon_file(&launch.extension, &launch.command)?).ok()
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        self.app.call(method, args)
    }

    fn default_settings(&self) -> Value {
        json!({ "enabled": false, "packageManager": "automatic", "searchPaths": "" })
    }

    fn settings_schema(&self) -> Vec<Field> {
        let field = |key: &str, label: &str, help: &str, control| Field { key: key.into(), label: label.into(), help: help.into(), control };
        vec![
            field("enabled", "Enable Extensions", "Extensions are programs written by other people. Each one asks before it reaches the network, your files, the clipboard or other programs.", Control::Toggle),
            field(
                "packageManager",
                "Package manager",
                "Installs what an extension needs before it is built.",
                Control::Choice { options: store::MANAGERS.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() },
            ),
            field("searchPaths", "Custom search paths", "Folders to look in first for Node.js and the package manager, separated by semicolons.", Control::Text),
        ]
    }

    fn settings_changed(&self, settings: &Value) {
        self.app.settings_changed(settings);
    }

    fn stop(&self) {
        self.app.stop();
    }
}
