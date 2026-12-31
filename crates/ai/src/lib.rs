//! AI chat, its providers, plan usage, MCP servers and quick actions on selected text, for Niwcast.
//! Ported from Tinycast (AGPL-3.0, github.com/abue-ammar/tinycast). Each file names the ones it comes from.
pub mod body;
pub mod chat;
pub mod cli;
pub mod config;
pub mod connection;
pub mod discovery;
pub mod engine;
pub mod failure;
pub mod history;
pub mod http;
pub mod mcp;
pub mod place;
pub mod prefs;
pub mod process;
pub mod quick;
pub mod runner;
pub mod setup;
pub mod stream;
pub mod tool_loop;
pub mod tray;
pub mod types;
pub mod usage;

use config::{ConfigFile, CustomAction, Preset, Scope};
use engine::Engine;
use mcp::manager::{Answer, Manager};
use niwcast_feature::*;
use niwcast_notes_snippets::text::TextBridge;
use prefs::Prefs;
use runner::Runner;
use setup::Setup;
use tray::UsageTray;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use types::{lock, Blob};

pub struct Ai {
    engine: Arc<Engine>,
    runner: Arc<Runner>,
    setup: Setup,
    /// The chat whose Delete was pressed once.
    deleting: Mutex<Option<(String, Instant)>>,
    /// What AI Settings opens on: a tab, or a tab and what to edit, such as `actions/new`.
    goto: Goto,
    tray: Arc<UsageTray>,
}

pub type Goto = Arc<Mutex<Option<String>>>;

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    Ok(Box::new(Ai::new(host, Box::new(TextBridge::new()), mcp::oauth::PORT)))
}

impl Ai {
    pub fn new(host: HostRef, text: Box<dyn quick::Text>, oauth_port: u16) -> Self {
        let (config, problem) = ConfigFile::open(&host.data_dir());
        if let Some(p) = problem {
            host.toast(&p);
        }
        let config = Arc::new(Mutex::new(config));
        let mcp = Manager::new(host.clone(), config.clone(), oauth_port);
        let engine = Engine::new(host, config, mcp);
        let goto = Goto::default();
        let tray = UsageTray::new(engine.clone(), goto.clone());
        Self { runner: Runner::new(engine.clone(), text), setup: Setup::new(engine.clone()), engine, deleting: Mutex::new(None), goto, tray }
    }

    fn window(&self) -> Result {
        self.engine.require_on()?;
        self.engine.host.open_window(Window {
            name: "chat".into(),
            page: "chat.html".into(),
            title: "AI Chat".into(),
            width: 920.0,
            height: 640.0,
            decorations: true,
            ..Default::default()
        })
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args[key].as_str().ok_or_else(|| format!("The page left out {key}."))
}

impl Feature for Ai {
    fn id(&self) -> &'static str {
        "ai"
    }

    fn commands(&self) -> Vec<Command> {
        // The settings window's own buttons find these by their titles.
        let mut out = vec![
            Command::new("settings", "AI Settings", "settings").keywords(["provider", "api key", "mcp", "model", "claude", "chatgpt"]),
            Command { subtitle: self.setup.summary(), ..Command::new("goto.providers", "Manage Providers", "key").keywords(["ai", "api key", "connection", "ollama"]) },
        ];
        let prefs = self.engine.prefs();
        if prefs.enabled {
            out.extend([
            Command::new("quick-ai", "Quick AI", "chat").keywords(["ask", "chat", "assistant"]),
            Command::new("ai-chat", "AI Chat", "chat").keywords(["window", "assistant", "conversation"]),
            Command::new("history", "Chat History", "clock").keywords(["ai", "conversations"]),
            Command::new("usage", "Plan Usage", "chart").keywords(["claude", "chatgpt", "codex", "limits"]),
            Command::new("goto.presets.new", "Create Chat Preset", "chat").keywords(["ai", "persona", "instructions"]),
            Command::new("goto.servers", "MCP Servers", "puzzle").keywords(["ai", "tools", "model context protocol"]),
            ]);
        }
        if prefs.quick_enabled {
            out.push(Command::new("goto.actions.new", "Create Quick Action", "wand").keywords(["custom", "prompt", "selected text"]));
        }
        out.extend(self.runner.actions().into_iter().map(|a| Command {
            actions: vec![niwcast_feature::Action::new("open", &a.title, ""), niwcast_feature::Action::new("edit", "Customize…", "")],
            ..Command::new(format!("act.{}", a.id), a.title, a.symbol).keywords(["quick action", "selected text"])
        }));
        out
    }

    fn search(&self, query: &str) -> Vec<Row> {
        let q = query.trim();
        if q.is_empty() || !self.engine.prefs().enabled {
            return vec![];
        }
        vec![Row {
            id: "ask".into(),
            title: format!("Ask AI “{}”", types::clip(q, 200)),
            symbol: "chat".into(),
            actions: vec![Action::new("open", "Ask AI", "")],
            ..Default::default()
        }]
    }

    fn rows(&self, view: &str, query: &str) -> Result<Vec<Row>> {
        if view != "history" {
            return Ok(vec![]);
        }
        let items = self.engine.list(query)?;
        Ok(items
            .as_array()
            .into_iter()
            .flatten()
            .map(|i| {
                let pinned = i["pinned"] == true;
                Row {
                    id: format!("chat.{}", i["id"].as_str().unwrap_or("")),
                    title: i["title"].as_str().unwrap_or("").into(),
                    subtitle: i["preview"].as_str().unwrap_or("").into(),
                    accessory: if i["streaming"] == true { "Answering…".into() } else { ago(types::now_ms() - i["updated"].as_i64().unwrap_or(0)) },
                    section: if pinned { "Pinned".into() } else { "Chats".into() },
                    symbol: if pinned { "pin".into() } else { "chat".into() },
                    actions: vec![
                        Action::new("open", "Open in Quick AI", ""),
                        Action::new("window", "Open in AI Chat", "Ctrl+J"),
                        Action::new("copy", "Copy Chat", "Ctrl+Shift+C"),
                        Action::new("pin", if pinned { "Unpin" } else { "Pin" }, "Ctrl+Shift+P"),
                        Action::new("delete", "Delete", "Ctrl+Shift+X"),
                    ],
                    ..Default::default()
                }
            })
            .collect())
    }

    fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        let settings = |at: String| {
            *lock(&self.goto) = Some(at);
            Ok(Outcome::View("settings".into()))
        };
        if let Some(at) = id.strip_prefix("goto.") {
            return settings(at.replace('.', "/"));
        }
        if let Some(a) = id.strip_prefix("act.") {
            if action == "edit" {
                return settings(format!("actions/{a}"));
            }
            self.runner.start(a)?;
            return Ok(Outcome::Close);
        }
        if let Some(chat) = id.strip_prefix("chat.") {
            let pressed = lock(&self.deleting).take();
            match action {
                "window" => {
                    self.engine.to_window(chat, "");
                    self.window()?;
                    return Ok(Outcome::Close);
                }
                "copy" => {
                    self.engine.copy(chat)?;
                    return Ok(Outcome::Status("Chat copied".into()));
                }
                "pin" => {
                    self.engine.change_saved(|h| {
                        let pinned = h.item(chat).is_some_and(|i| i.pinned);
                        h.set_pinned(chat, !pinned)
                    })?;
                    return Ok(Outcome::Refresh);
                }
                "delete" if pressed.is_some_and(|(p, at)| p == chat && at.elapsed() < Duration::from_secs(5)) => {
                    self.engine.delete(chat)?;
                    return Ok(Outcome::Refresh);
                }
                "delete" => {
                    *lock(&self.deleting) = Some((chat.into(), Instant::now()));
                    return Ok(Outcome::Status("Press again to delete this chat. It can't be undone.".into()));
                }
                _ => {
                    self.engine.next("quick", chat, "");
                    return Ok(Outcome::View("quick".into()));
                }
            }
        }
        Ok(match id {
            "ask" => {
                // A failure shows in the chat view, with the question still there to send.
                if let Err(e) = self.engine.ask(query) {
                    self.engine.host.toast(&e);
                }
                Outcome::View("quick".into())
            }
            "quick-ai" => Outcome::View("quick".into()),
            "ai-chat" => {
                self.window()?;
                Outcome::Close
            }
            "history" | "usage" | "settings" => Outcome::View(id.into()),
            _ => return Err("That command is gone.".into()),
        })
    }

    fn run_from_link(&self, id: &str, input: &LinkInput) -> Result<Option<Outcome>> {
        let Some(text) = input.text.as_deref().filter(|_| id == "ai-chat") else { return Ok(None) };
        self.engine.draft_for_window(text);
        self.window()?;
        Ok(Some(Outcome::Close))
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let (e, r) = (&self.engine, &self.runner);
        let id = || text(&args, "id");
        match method {
            "open" => e.open(text(&args, "surface")?, args["id"].as_str(), args["new"] == true),
            "leave" => {
                e.leave(text(&args, "surface")?);
                Ok(Value::Null)
            }
            "chat" => e.show(id()?),
            "send" => {
                let files: Vec<Blob> = match args.get("files") {
                    Some(f) => serde_json::from_value(f.clone()).map_err(|_| "Those files could not be read.")?,
                    None => vec![],
                };
                e.send(id()?, text(&args, "text")?, files)
            }
            "stop" => {
                e.stop(id()?);
                Ok(Value::Null)
            }
            "regenerate" => e.regenerate(id()?),
            "toWindow" => {
                e.to_window(id()?, args["draft"].as_str().unwrap_or(""));
                self.window()?;
                e.host.hide_panel();
                Ok(Value::Null)
            }
            "takeDraft" => Ok(json!(e.take_draft("window"))),
            // From a `niwcast://chat/<id>` link.
            "openChat" => {
                if !e.has(id()?) {
                    return Err("That chat no longer exists.".into());
                }
                e.to_window(id()?, "");
                self.window()?;
                e.host.hide_panel();
                Ok(Value::Null)
            }
            "copyLink" => {
                e.host.copy_text(&format!("niwcast://chat/{}", id()?))?;
                e.host.toast("Deeplink copied");
                Ok(Value::Null)
            }
            "chats" => e.list(args["query"].as_str().unwrap_or("")),
            "rename" => e.change_saved(|h| h.rename(id()?, types::clip(text(&args, "name")?, 200))),
            "pin" => e.change_saved(|h| h.set_pinned(id()?, args["pinned"] == true)),
            "delete" => e.delete(id()?),
            "deleteAll" => e.delete_all(),
            "copy" => e.copy(id()?),
            "copyText" => e.host.copy_text(text(&args, "text")?).map(|_| Value::Null),
            "export" => e.export(id()?, &downloads()?),
            "models" => Ok(json!(e.models())),
            "setModel" => e.set_model(id()?, text(&args, "key")?, args["effort"].as_str().unwrap_or("")),
            "setPreset" => e.set_preset(id()?, args["preset"].as_str()),
            "setScope" => {
                e.set_scope(id()?, serde_json::from_value::<Scope>(args["scope"].clone()).map_err(|_| "The page sent no tool choice.")?)
            }
            "openLink" => e.host.open_url(text(&args, "url")?).map(|_| Value::Null),
            "openSettings" => {
                e.host.show_view("settings");
                Ok(Value::Null)
            }
            "canDictate" => Ok(json!(e.host.ask("dictation", "state", json!({})).is_ok())),
            // Waits until the person has finished speaking.
            "dictate" => e.host.ask("dictation", "listen", json!({})),
            "dictateEnd" => e.host.ask("dictation", if args["drop"] == true { "cancel" } else { "finish" }, json!({})),
            "question" => Ok(json!(e.mcp.question())),
            "answer" => {
                let answer = match args["answer"].as_str() {
                    Some("always") => Answer::Always,
                    Some("chat") => Answer::Chat,
                    _ => Answer::No,
                };
                e.mcp.answer(id()?, answer);
                Ok(Value::Null)
            }
            "usage" => Ok(e.usage()),
            // For the widgets, which belong to another area. Only what a card shows.
            "widget.plans" => {
                let on = e.prefs().enabled;
                Ok(json!({ "on": on, "items": if on { e.usage() } else { json!([]) } }))
            }
            "widget.chats" if e.prefs().enabled => {
                let mut chats = e.list("")?.as_array().cloned().unwrap_or_default();
                // The list has pinned ones first; the card goes by time alone.
                chats.sort_by_key(|c| -c["updated"].as_i64().unwrap_or(0));
                let card = |c: &Value| json!({ "id": c["id"], "title": c["title"], "at": c["updated"], "busy": c["streaming"] });
                Ok(json!({ "on": true, "items": chats.iter().take(32).map(card).collect::<Vec<_>>() }))
            }
            "widget.chats" => Ok(json!({ "on": false, "items": [] })),
            "widget.chat" => {
                e.to_window(id()?, "");
                self.window()?;
                e.host.hide_panel();
                Ok(Value::Null)
            }
            "widget.open" => {
                let view = Some(text(&args, "view")?).filter(|v| ["history", "settings"].contains(v)).ok_or("There is no such page.")?;
                e.host.show_view(view);
                Ok(Value::Null)
            }
            "useReset" if args["confirmed"] == true => e.use_reset(),
            "useReset" => Err("Confirm the reset first.".into()),
            "quick" => Ok(r.view()),
            "quickReplace" => r.replace(),
            "quickCopy" => r.copy(),
            "quickRetry" => r.retry(args["language"].as_str()),
            "quickStop" => {
                r.stop();
                Ok(Value::Null)
            }
            // The switches the AI Settings view repeats from the settings page.
            "setPref" => {
                let key = Some(text(&args, "key")?).filter(|k| ["enabled", "mcpEnabled", "quickEnabled"].contains(k));
                let mut all = json!(e.prefs());
                all[key.ok_or("The page can't change that setting.")?] = json!(args["value"] == true);
                e.host.save_settings(all).map(|_| Value::Null)
            }
            "setup" => {
                e.check_apps();
                e.mcp.warm_up();
                let mut view = self.setup.view();
                if args["first"] == true {
                    view["goto"] = json!(lock(&self.goto).take());
                }
                Ok(view)
            }
            _ => self.setup.call(method, &args),
        }
    }

    fn default_settings(&self) -> Value {
        json!(Prefs::default())
    }

    fn settings_schema(&self) -> Vec<Field> {
        let named = |g: &Value| -> Vec<(String, String)> {
            let title = g["title"].as_str().unwrap_or("");
            let models = g["models"].as_array().into_iter().flatten();
            models.map(|m| (m["key"].as_str().unwrap_or("").into(), format!("{} · {title}", m["name"].as_str().unwrap_or("")))).collect()
        };
        let mut models: Vec<_> = self.engine.models().iter().flat_map(named).collect();
        // An app that hasn't reported yet must not make the chosen model vanish from the list.
        let p = self.engine.prefs();
        for key in [p.default_model, p.quick_model] {
            if !key.is_empty() && !models.iter().any(|m| m.0 == key) {
                let name = key.split_once('/').map_or(key.clone(), |k| k.1.to_string());
                models.push((key, name));
            }
        }
        prefs::schema(models)
    }

    fn settings_changed(&self, settings: &Value) {
        let new = Prefs::read(settings);
        if !new.quick_enabled {
            self.runner.stop();
        }
        self.engine.apply(new);
        self.tray.update();
        self.engine.host.commands_changed();
    }

    fn collections(&self) -> Vec<Collection> {
        [("chats", "AI Chats", true), ("presets", "Chat Presets", false), ("actions", "Custom Quick Actions", false)]
            .map(|(id, title, sensitive)| Collection { id: id.into(), title: title.into(), sensitive })
            .into()
    }

    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        let config = lock(&self.engine.config).now.clone();
        match collection {
            "chats" => self.engine.export_chats(),
            "presets" => Ok(config.presets.into_iter().map(|p| (p.id.clone(), json!(p))).collect()),
            "actions" => Ok(config.actions.into_iter().map(|a| (a.id.clone(), json!(a))).collect()),
            _ => Err("This has nothing to export.".into()),
        }
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        fn put<T>(list: &mut Vec<T>, key: &str, id: fn(&T) -> &str, new: Option<T>) {
            match (list.iter().position(|x| id(x) == key), new) {
                (Some(i), Some(n)) => list[i] = n,
                (Some(i), None) => drop(list.remove(i)),
                (None, Some(n)) => list.push(n),
                (None, None) => {}
            }
        }
        let bad = |_| "That is not something Niwcast can read.".to_string();
        match collection {
            "chats" => return self.engine.import_chat(key, value),
            "presets" => {
                let new = value.map(|v| serde_json::from_value::<Preset>(v.clone())).transpose().map_err(bad)?;
                let new = new.map(|p| Preset { id: key.into(), ..p });
                lock(&self.engine.config).change(|c| Ok(put(&mut c.presets, key, |p| &p.id, new)))?;
            }
            "actions" => {
                let new = value.map(|v| serde_json::from_value::<CustomAction>(v.clone())).transpose().map_err(bad)?;
                let new = new.map(|a| CustomAction { id: key.into(), ..a });
                lock(&self.engine.config).change(|c| Ok(put(&mut c.actions, key, |a| &a.id, new)))?;
            }
            _ => return Err("This has nothing to import.".into()),
        }
        self.engine.host.emit("setup", json!({}));
        self.engine.host.commands_changed();
        Ok(())
    }

    fn stop(&self) {
        self.runner.stop();
        self.engine.close();
        self.tray.stop();
    }
}

fn downloads() -> Result<PathBuf> {
    let folder = process::home().join("Downloads");
    folder.is_dir().then_some(folder).ok_or("Niwcast couldn't find your Downloads folder.".into())
}

fn ago(ms: i64) -> String {
    match ms / 60_000 {
        m if m < 1 => "now".into(),
        m if m < 60 => format!("{m} min ago"),
        m if m < 1440 => format!("{} h ago", m / 60),
        m => format!("{} d ago", m / 1440),
    }
}

#[cfg(test)]
mod testing {
    /// A new, empty folder.
    pub fn dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("niwcast-ai-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    use std::path::PathBuf;
}
