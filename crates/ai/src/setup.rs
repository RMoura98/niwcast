//! What the AI Settings page reads and changes. A stored secret never goes back to the page.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Settings/{AIConnectionEditorPanel,InstalledAIEditorPanel,ChatPresetEditorPanel}.swift,
//! Features/MCP/Settings/MCPServerEditorPanel.swift
use crate::{
    cli::{is_name, App},
    config::*,
    connection::*,
    discovery::{self, Model},
    engine::{effort_title, Engine},
    mcp::{
        oauth::{self, Credentials},
        server::{Secrets, Server, Transport},
    },
    quick,
    types::*,
};
use serde::{de::DeserializeOwned, Deserialize};
use niwcast_feature::tr;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{Arc, Mutex},
};

pub struct Setup {
    engine: Arc<Engine>,
    /// The last model list that was fetched, and from where. Saving takes what it knows about the chosen models.
    catalog: Mutex<Option<(Kind, String, Vec<Model>)>>,
}

fn part<T: DeserializeOwned>(v: &Value) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|_| "The page sent something Niwcast doesn't understand.".into())
}

/// Name and value. No value means the stored one stays.
type Rows = Vec<(String, Option<String>)>;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ConnectionDraft {
    connection: Connection,
    key: String,
    headers: Rows,
    /// Effort levels the person ticked, by model.
    levels: BTreeMap<String, Vec<String>>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ServerDraft {
    server: Server,
    header_value: Option<String>,
    environment: Rows,
    client_id: String,
    client_secret: Option<String>,
}

impl Setup {
    pub fn new(engine: Arc<Engine>) -> Self {
        Self { engine, catalog: Mutex::new(None) }
    }

    fn changed(&self) {
        self.engine.host.emit("setup", json!({}));
        self.engine.host.commands_changed();
    }

    /// Such as `Claude, 2 API connections`, or empty.
    pub fn summary(&self) -> String {
        let config = lock(&self.engine.config).now.clone();
        let mut on: Vec<String> = App::ALL.iter().filter(|a| config.is_on(a.id())).map(|a| a.title().into()).collect();
        match config.connections.iter().filter(|c| !c.off).count() {
            0 => {}
            1 => on.push(tr!("1 API connection")),
            n => on.push(tr!("{0} API connections", n)),
        }
        on.join(", ")
    }

    pub fn view(&self) -> Value {
        let e = &self.engine;
        let config = lock(&e.config).now.clone();
        let prefs = e.prefs();
        let levels = |l: &[&str]| l.iter().map(|l| json!({ "id": l, "title": effort_title(l) })).collect::<Vec<_>>();
        json!({
            "prefs": prefs,
            "textFiles": crate::chat::TEXT_FILES.split_whitespace().collect::<Vec<_>>(),
            "models": e.models(),
            "kinds": Kind::ALL.iter().map(|k| {
                let c = Connection { provider: *k, base_url: k.default_url().into(), ..Default::default() };
                json!({ "id": k, "title": k.title(), "url": k.default_url(), "levels": levels(&c.declarable()) })
            }).collect::<Vec<_>>(),
            "gatewayLevels": levels(&LADDER),
            "connections": config.connections.iter().map(|c| json!({
                "connection": c, "title": c.title(), "kind": c.provider.title(), "gateway": c.takes_thinking_field(),
                "hasKey": e.host.secret(&format!("key.{}", c.id)).is_some(),
                "headers": e.map_secret(&format!("headers.{}", c.id)).into_keys().collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "apps": App::ALL.iter().map(|a| {
                let i = config.installed.get(a.id()).cloned().unwrap_or_default();
                json!({
                    "id": a.id(), "title": a.title(), "enabled": i.enabled, "path": i.path, "shown": i.shown, "status": e.status(*a),
                    "signIn": a.sign_in(), "install": a.install_url(),
                    "environment": e.map_secret(&format!("env.{}", a.id())).into_keys().collect::<Vec<_>>(),
                })
            }).collect::<Vec<_>>(),
            "servers": e.mcp.view(),
            "redirect": format!("http://127.0.0.1:{}/callback", oauth::PORT),
            "presets": config.presets,
            "actions": config.actions,
            "builtIn": quick::actions(&config, &prefs.target_language).iter().filter(|a| !a.id.starts_with("custom-")).map(|a| {
                let choice = config.built_in.get(&a.id).cloned().unwrap_or_default();
                json!({
                    "id": a.id, "title": a.title, "symbol": a.symbol, "preview": a.preview, "alwaysPreviews": a.always_previews, "model": choice.model,
                    "instructions": choice.instructions, "defaultInstructions": quick::default_instructions(&a.id),
                    "editable": a.id != "translate",
                })
            }).collect::<Vec<_>>(),
            "languages": quick::LANGUAGES,
        })
    }

    pub fn call(&self, method: &str, args: &Value) -> Result<Value, String> {
        let id = || args["id"].as_str().filter(|s| !s.is_empty()).ok_or("The page sent no id.");
        let e = &self.engine;
        let mut answer = Value::Null;
        match method {
            "fetchModels" => return self.fetch(part(args)?),
            "saveConnection" => answer = self.save_connection(part(args)?)?,
            "removeConnection" => {
                let id = id()?;
                e.host.set_secret(&format!("key.{id}"), None)?;
                e.host.set_secret(&format!("headers.{id}"), None)?;
                self.edit(|c| Ok(c.connections.retain(|c| c.id != id)))?;
            }
            "saveApp" => {
                let app = App::from_id(id()?).ok_or("Niwcast doesn't know that app.")?;
                let installed: Installed = part(&args["installed"])?;
                if let Some(rows) = args.get("environment").filter(|r| !r.is_null()) {
                    self.save_rows(&format!("env.{}", app.id()), part(rows)?, |rows| {
                        if rows.iter().all(|r| is_name(&r.0)) {
                            return Ok(rows.into_iter().collect());
                        }
                        Err("A variable name has only letters, digits and “_”.".into())
                    })?;
                }
                let on = installed.enabled;
                self.edit(|c| {
                    c.installed.insert(app.id().into(), Installed { path: installed.path.trim().into(), ..installed });
                    Ok(())
                })?;
                e.check(app, true);
                if on {
                    e.watch_plans();
                }
            }
            "checkApp" => e.check(App::from_id(id()?).ok_or("Niwcast doesn't know that app.")?, true),
            "saveServer" => {
                let (server, secrets) = self.server(part(args)?)?;
                answer = json!(e.mcp.save(server, secrets)?);
            }
            "testServer" => {
                let (server, secrets) = self.server(part(args)?)?;
                let n = e.mcp.test(&server.checked(&e.mcp.servers())?, &secrets)?;
                return Ok(json!(if n == 1 { "Connected. 1 tool.".into() } else { format!("Connected. {n} tools.") }));
            }
            "removeServer" => e.mcp.remove(id()?)?,
            "restartServer" => e.mcp.restart(id()?),
            "signIn" => e.mcp.sign_in(id()?)?,
            "cancelSignIn" => e.mcp.cancel_sign_in(id()?),
            "signOut" => e.mcp.sign_out(id()?)?,
            "savePreset" => {
                let mut p: Preset = part(args)?;
                (p.name, p.instructions) = named(&p.name, &p.instructions, "preset")?;
                p.symbol = symbol(&p.symbol);
                answer = json!(self.put(|c| &mut c.presets, p, |p| &mut p.id)?);
            }
            "removePreset" => {
                let id = id()?;
                self.edit(|c| Ok(c.presets.retain(|p| p.id != id)))?;
            }
            "saveAction" => {
                let mut a: CustomAction = part(args)?;
                (a.name, a.instructions) = named(&a.name, &a.instructions, "action")?;
                a.symbol = symbol(&a.symbol);
                answer = json!(self.put(|c| &mut c.actions, a, |a| &mut a.id)?);
            }
            "removeAction" => {
                let id = id()?;
                self.edit(|c| Ok(c.actions.retain(|a| a.id != id)))?;
                // Its hotkey and alias go with it.
                e.host.emit("command-gone", json!(format!("act.custom-{id}")));
            }
            "saveBuiltIn" => {
                let id = quick::BUILT_IN.iter().map(|b| b.0).find(|b| args["id"] == *b).ok_or("Niwcast doesn't know that action.")?;
                let mut choice: ActionChoice = part(&args["choice"])?;
                choice.instructions = choice.instructions.filter(|i| !i.trim().is_empty() && *i != quick::default_instructions(id));
                self.edit(|c| {
                    c.built_in.insert(id.into(), choice);
                    Ok(())
                })?;
            }
            _ => return Err(format!("Unknown call {method}.")),
        }
        self.changed();
        Ok(answer)
    }

    fn edit<T>(&self, change: impl FnOnce(&mut Config) -> Result<T, String>) -> Result<T, String> {
        lock(&self.engine.config).change(change)
    }

    /// Replaces the item with the same id, or adds it under a new one.
    fn put<T: Clone>(&self, list: fn(&mut Config) -> &mut Vec<T>, mut item: T, id: fn(&mut T) -> &mut String) -> Result<T, String> {
        if id(&mut item).is_empty() {
            *id(&mut item) = new_id();
        }
        self.edit(|c| {
            let key = id(&mut item).clone();
            match list(c).iter_mut().find_map(|x| (*id(x) == key).then_some(x)) {
                Some(old) => *old = item.clone(),
                None => list(c).push(item.clone()),
            }
            Ok(item)
        })
    }

    /// Fills in the stored values the page left out.
    fn rows(&self, name: &str, rows: Rows) -> Result<Vec<(String, String)>, String> {
        let stored = self.engine.map_secret(name);
        rows.into_iter()
            .filter(|(n, v)| !(n.trim().is_empty() && v.as_deref().unwrap_or("").is_empty()))
            .map(|(n, v)| match v.or_else(|| stored.get(n.trim()).cloned()) {
                Some(v) => Ok((n.trim().to_string(), v)),
                None => Err(format!("Enter a value for “{}”.", n.trim())),
            })
            .collect()
    }
    fn save_rows(
        &self,
        name: &str,
        rows: Rows,
        check: impl FnOnce(Vec<(String, String)>) -> Result<BTreeMap<String, String>, String>,
    ) -> Result<(), String> {
        let map = check(self.rows(name, rows)?)?;
        let text = serde_json::to_string(&map).map_err(|e| e.to_string())?;
        self.engine.host.set_secret(name, (!map.is_empty()).then_some(&text))
    }

    /// Checks a draft, and works out the key and headers it would use.
    fn connection(&self, d: &ConnectionDraft) -> Result<(Connection, KeyAction, BTreeMap<String, String>), String> {
        let mut c = d.connection.clone();
        c.name = c.name.trim().into();
        c.base_url = c.base_url.trim().into();
        validate_url(&c.base_url)?;
        let mut seen = HashSet::new();
        c.models = c.models.iter().filter_map(|m| non_empty(m)).filter(|m| seen.insert(m.to_string())).map(Into::into).collect();
        let saved = lock(&self.engine.config).now.connection(&c.id).cloned();
        let moved = saved.as_ref().is_some_and(|s| !s.same_destination(&c));
        if moved && d.headers.iter().any(|h| h.1.is_none() && !h.0.trim().is_empty()) {
            return Err("Enter the header values again for this address. The saved ones stay with the old one.".into());
        }
        // What was learned from a catalog is the backend's, not the page's.
        let kept = saved.clone().filter(|_| !moved).unwrap_or_default();
        c.vision_models = kept.vision_models;
        c.output_limits = kept.output_limits;
        c.efforts = kept.efforts;
        let headers = validate_headers(&self.rows(&format!("headers.{}", c.id), d.headers.clone())?)?;
        let has_key = saved.is_some() && self.engine.host.secret(&format!("key.{}", c.id)).is_some();
        let key = key_action(&d.key, &c, saved.as_ref(), has_key, !headers.is_empty())?;
        Ok((c, key, headers))
    }

    fn fetch(&self, d: ConnectionDraft) -> Result<Value, String> {
        let (c, key, headers) = self.connection(&d)?;
        let key = match key {
            KeyAction::Store(k) => k,
            KeyAction::Keep => self.engine.host.secret(&format!("key.{}", c.id)).unwrap_or_default(),
            KeyAction::Remove => String::new(),
        };
        let models = discovery::models(&c, &key, &headers)?;
        let list = json!(models.iter().map(|m| json!({ "id": m.id, "name": m.name })).collect::<Vec<_>>());
        *lock(&self.catalog) = Some((c.provider, c.base_url, models));
        Ok(list)
    }

    fn save_connection(&self, d: ConnectionDraft) -> Result<Value, String> {
        let (mut c, key, headers) = self.connection(&d)?;
        if c.models.is_empty() {
            return Err("Add at least one model.".into());
        }
        if c.id.is_empty() {
            c.id = new_id();
        }
        for (model, levels) in &d.levels {
            c.declare(model, levels);
        }
        if let Some((_, _, models)) = lock(&self.catalog).as_ref().filter(|k| k.0 == c.provider && k.1 == c.base_url) {
            discovery::adopt(&mut c, models);
        }
        let (host, slot) = (&self.engine.host, format!("key.{}", c.id));
        match key {
            KeyAction::Store(k) => host.set_secret(&slot, Some(&k))?,
            KeyAction::Remove => host.set_secret(&slot, None)?,
            KeyAction::Keep => {}
        }
        let text = serde_json::to_string(&headers).map_err(|e| e.to_string())?;
        host.set_secret(&format!("headers.{}", c.id), (!headers.is_empty()).then_some(&text))?;
        Ok(json!(self.put(|c| &mut c.connections, c, |c| &mut c.id)?))
    }

    fn server(&self, d: ServerDraft) -> Result<(Server, Secrets), String> {
        let saved = self.engine.mcp.servers().into_iter().find(|s| s.id == d.server.id);
        let mut server = d.server;
        if server.id.is_empty() {
            server.id = new_id();
        }
        let old = self.engine.mcp.secrets(&server.id);
        // A secret goes only where it was entered for.
        let same = saved.as_ref().is_some_and(|s| match (&s.transport, &server.transport) {
            (Transport::Http { url: a, .. }, Transport::Http { url: b, .. }) => match (validate_url(a), validate_url(b)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            },
            (Transport::Command { command: a, arguments: x, .. }, Transport::Command { command: b, arguments: y, .. }) => a.trim() == b.trim() && x == y,
            _ => false,
        });
        let mut secrets = Secrets::default();
        match &mut server.transport {
            Transport::Http { .. } if server.oauth => {
                let before = old.oauth.filter(|_| same).unwrap_or_default();
                let client_secret = match d.client_secret {
                    Some(s) => s.trim().to_string(),
                    None => before.client_secret.clone(),
                };
                let unchanged = before.client_id == d.client_id.trim() && before.client_secret == client_secret;
                secrets.oauth = Some(if unchanged {
                    before
                } else {
                    Credentials { client_id: d.client_id.trim().into(), client_secret, ..Default::default() }
                });
            }
            Transport::Http { header_name, .. } => {
                let value = d.header_value.map(|v| v.trim().to_string());
                if value.is_none() && !same && !old.header_value.is_empty() {
                    return Err("Enter the header value again for this address. The saved one stays with the old one.".into());
                }
                secrets.header_value = value.unwrap_or(old.header_value);
                if !secrets.header_value.is_empty() {
                    validate_headers(&[(header_name.clone(), secrets.header_value.clone())])?;
                }
            }
            Transport::Command { environment, .. } => {
                environment.clear();
                for (name, value) in d.environment {
                    let name = name.trim().to_string();
                    if name.is_empty() && value.as_deref().unwrap_or("").is_empty() {
                        continue;
                    }
                    let value = value.or_else(|| old.environment.get(&name).filter(|_| same).cloned());
                    secrets.environment.insert(name.clone(), value.ok_or(format!("Enter a value for “{name}”."))?);
                    environment.push(name);
                }
            }
        }
        Ok((server, secrets))
    }
}
