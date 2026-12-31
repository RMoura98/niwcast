//! Which servers run, what they offer, and whether a call may go ahead.
//! Ported from Tinycast (AGPL-3.0): Features/MCP/Service/{MCPServerManager,MCPOAuthManager,MCPSecretStore}.swift, Features/MCP/UI/MCPCoordinator.swift
use super::{
    client::{Authorize, Client, Fail},
    oauth::{self, Credentials, Grant},
    server::{flatten, Secrets, Server, ServerTool, Trust},
};
use crate::{
    config::{ConfigFile, Scope},
    types::*,
};
use niwcast_feature::HostRef;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant},
};

/// Servers outlast one chat, but not an afternoon.
const IDLE: Duration = Duration::from_secs(600);
const START: Duration = Duration::from_secs(20);

enum State {
    Connecting,
    Ready(Arc<Client>, Vec<ServerTool>),
    SignIn,
    Failed(String),
}

struct Live {
    server: Server,
    state: Mutex<State>,
    cancel: Cancel,
}

/// A call that waits for the person.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub id: String,
    pub chat: String,
    pub server: String,
    pub tool: String,
    pub arguments: String,
    #[serde(skip)]
    answer: Option<Answer>,
    #[serde(skip)]
    seen: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Always,
    Chat,
    No,
}

pub struct Manager {
    me: Weak<Manager>,
    host: HostRef,
    config: Arc<Mutex<ConfigFile>>,
    pub on: AtomicBool,
    live: Mutex<HashMap<String, Arc<Live>>>,
    /// Chat and server pairs the person allowed.
    grants: Mutex<HashSet<(String, String)>>,
    /// Held while a question is open, so a second call waits and then sees the first one's answer.
    asking: Mutex<()>,
    question: Mutex<Option<Question>>,
    /// Brings up a page that shows the question.
    pub on_unseen: OnceLock<Box<dyn Fn() -> Result<(), String> + Send + Sync>>,
    used: Mutex<Instant>,
    watching: AtomicBool,
    refreshing: Mutex<()>,
    signing_in: Mutex<Option<(String, Cancel)>>,
    /// What went wrong with the last sign-in, by server.
    trouble: Mutex<HashMap<String, String>>,
    pub oauth_port: u16,
}

impl Manager {
    pub fn new(host: HostRef, config: Arc<Mutex<ConfigFile>>, oauth_port: u16) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            host,
            config,
            on: AtomicBool::new(false),
            live: Default::default(),
            grants: Default::default(),
            asking: Mutex::new(()),
            question: Mutex::new(None),
            on_unseen: OnceLock::new(),
            used: Mutex::new(Instant::now()),
            watching: AtomicBool::new(false),
            refreshing: Mutex::new(()),
            signing_in: Mutex::new(None),
            trouble: Default::default(),
            oauth_port,
        })
    }

    pub fn servers(&self) -> Vec<Server> {
        lock(&self.config).now.servers.clone()
    }
    fn server(&self, id: &str) -> Option<Server> {
        lock(&self.config).now.servers.iter().find(|s| s.id == id).cloned()
    }
    /// What `@name` may mean.
    pub fn slugs(&self) -> Vec<String> {
        if !self.on.load(Ordering::SeqCst) {
            return vec![];
        }
        self.servers().into_iter().filter(|s| s.enabled).map(|s| s.slug).collect()
    }

    pub fn secrets(&self, id: &str) -> Secrets {
        self.host.secret(&format!("mcp.{id}")).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save_secrets(&self, id: &str, secrets: &Secrets) -> Result<(), String> {
        let empty = *secrets == Secrets::default();
        let text = serde_json::to_string(secrets).map_err(|e| e.to_string())?;
        self.host.set_secret(&format!("mcp.{id}"), (!empty).then_some(&text))
    }

    fn changed(&self) {
        self.host.emit("mcp", json!({}));
    }

    /// Starts what should run and isn't, and stops what changed. A failed server is tried again.
    pub fn warm_up(&self) {
        let on = self.on.load(Ordering::SeqCst);
        let wanted: Vec<Server> = self.servers().into_iter().filter(|s| on && s.enabled && s.trust != Trust::Never).collect();
        let mut live = lock(&self.live);
        let before = live.len();
        live.retain(|_, l| {
            let same = wanted.iter().any(|w| Server { trust: l.server.trust, ..w.clone() } == l.server);
            let alive = match &*lock(&l.state) {
                State::Ready(c, _) => c.is_alive(),
                State::Connecting => true,
                State::SignIn | State::Failed(_) => false,
            };
            if !(same && alive) {
                l.cancel.cancel();
            }
            same && alive
        });
        let mut started = live.len() != before;
        for server in wanted {
            if live.contains_key(&server.id) {
                continue;
            }
            started = true;
            let l = Arc::new(Live { server: server.clone(), state: Mutex::new(State::Connecting), cancel: Cancel::default() });
            live.insert(server.id.clone(), l.clone());
            let Some(me) = self.me.upgrade() else { return };
            thread::spawn(move || {
                let state = match me.open(&l.server, &me.secrets(&l.server.id), &l.cancel) {
                    Ok((client, tools)) => State::Ready(Arc::new(client), tools),
                    Err(Fail::SignIn) => State::SignIn,
                    Err(Fail::Message(m)) => State::Failed(m),
                };
                // Stopped meanwhile: the client goes with the state, and its program with the client.
                if !l.cancel.is_cancelled() {
                    *lock(&l.state) = state;
                    me.changed();
                }
            });
        }
        drop(live);
        self.touch();
        if started {
            self.changed();
        }
    }

    fn open(&self, server: &Server, secrets: &Secrets, cancel: &Cancel) -> Result<(Client, Vec<ServerTool>), Fail> {
        let (me, id) = (self.me.clone(), server.id.clone());
        let authorize: Authorize = Arc::new(move |refused| me.upgrade().ok_or(Fail::SignIn)?.token(&id, refused));
        let client = Client::open(server, secrets, Some(authorize))?;
        let tools = client.start(server, cancel)?;
        Ok((client, tools))
    }

    /// Tries a server that is not saved yet. Returns how many tools it has.
    pub fn test(&self, server: &Server, secrets: &Secrets) -> Result<usize, String> {
        self.open(server, secrets, &Cancel::default()).map(|(_, tools)| tools.len()).map_err(|e| e.to_string())
    }

    fn touch(&self) {
        *lock(&self.used) = Instant::now();
        if lock(&self.live).is_empty() || self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.me.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(30));
            let Some(me) = me.upgrade() else { return };
            let idle = lock(&me.used).elapsed() > IDLE;
            if idle {
                me.stop();
            }
            if lock(&me.live).is_empty() {
                me.watching.store(false, Ordering::SeqCst);
                return;
            }
        });
    }

    pub fn stop(&self) {
        for (_, l) in std::mem::take(&mut *lock(&self.live)) {
            l.cancel.cancel();
            *lock(&l.state) = State::Failed(String::new());
        }
        self.changed();
    }

    /// Everything a chat may call now. Waits for servers that are still starting.
    pub fn tools(&self, only: Option<&str>, scope: &Scope, cancel: &Cancel) -> Vec<Tool> {
        if !self.on.load(Ordering::SeqCst) || !scope.enabled {
            return vec![];
        }
        self.warm_up();
        let until = Instant::now() + START;
        let live: Vec<Arc<Live>> = lock(&self.live).values().cloned().collect();
        let mut out = vec![];
        for l in live.iter().filter(|l| scope.allows(&l.server.slug) && only.is_none_or(|o| o == l.server.slug)) {
            while matches!(*lock(&l.state), State::Connecting) && Instant::now() < until && !cancel.is_cancelled() {
                thread::sleep(Duration::from_millis(25));
            }
            let stale = match &*lock(&l.state) {
                State::Ready(c, _) if c.stale.load(Ordering::SeqCst) => Some(c.clone()),
                _ => None,
            };
            if let Some(Ok(new)) = stale.map(|c| c.list(&l.server, cancel)) {
                if let State::Ready(_, tools) = &mut *lock(&l.state) {
                    *tools = new;
                }
            }
            if let State::Ready(_, tools) = &*lock(&l.state) {
                out.extend(tools.iter().map(|t| t.offered.clone()));
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    pub fn invoke(&self, chat: &str, call: &ToolCall, cancel: &Cancel) -> ToolResult {
        let found = lock(&self.live).values().find_map(|l| match &*lock(&l.state) {
            State::Ready(c, tools) => {
                let t = tools.iter().find(|t| t.offered.name == call.name)?;
                Some((c.clone(), l.server.id.clone(), t.name.clone()))
            }
            _ => None,
        });
        let Some((client, server, name)) = found.filter(|_| self.on.load(Ordering::SeqCst)) else {
            return ToolResult::failure(&call.id, "That tool is no longer connected.");
        };
        let arguments = match serde_json::from_str::<Value>(if call.arguments.trim().is_empty() { "{}" } else { &call.arguments }) {
            Ok(v) if v.is_object() => v,
            _ => return ToolResult::failure(&call.id, "The arguments are not a JSON object."),
        };
        if !self.permits(chat, &server, &name, &arguments, cancel) {
            return ToolResult::failure(&call.id, "The user declined this tool call.");
        }
        self.touch();
        let result = client.request("tools/call", json!({ "name": name, "arguments": arguments }), cancel);
        self.touch();
        match result {
            Ok(v) => {
                let (content, is_error) = flatten(&v);
                ToolResult { call_id: call.id.clone(), content, is_error }
            }
            Err(e) => {
                if e == Fail::SignIn {
                    if let Some(l) = lock(&self.live).get(&server) {
                        *lock(&l.state) = State::SignIn;
                    }
                    self.changed();
                }
                ToolResult::failure(&call.id, e.to_string())
            }
        }
    }

    fn permits(&self, chat: &str, server: &str, tool: &str, arguments: &Value, cancel: &Cancel) -> bool {
        let _turn = lock(&self.asking);
        // Read again after the wait: the answer before this one may have settled it.
        let Some(s) = self.server(server) else { return false };
        let key = (chat.to_string(), server.to_string());
        match s.trust {
            Trust::Never => return false,
            Trust::Always => return true,
            Trust::Ask if lock(&self.grants).contains(&key) => return true,
            Trust::Ask => {}
        }
        let id = new_id();
        let shown = serde_json::to_string_pretty(arguments).unwrap_or_default();
        let shown = if shown.chars().count() > 4000 { format!("{}\n…", clip(&shown, 4000)) } else { shown };
        let q = Question { id, chat: chat.into(), server: s.name.clone(), tool: tool.into(), arguments: shown, answer: None, seen: false };
        *lock(&self.question) = Some(q.clone());
        self.host.emit("question", json!(q));
        let asked = Instant::now();
        let mut told = false;
        let answer = loop {
            if !told && asked.elapsed() > Duration::from_millis(1500) {
                told = true;
                // No page shows it, so the chat window comes up with it.
                let seen = lock(&self.question).as_ref().is_none_or(|q| q.seen);
                if !seen && self.on_unseen.get().is_none_or(|show| show().is_err()) {
                    self.host.toast("A chat is waiting for your answer. Open it to allow or refuse a tool.");
                }
            }
            if cancel.is_cancelled() || !self.on.load(Ordering::SeqCst) {
                break Answer::No;
            }
            if let Some(a) = lock(&self.question).as_ref().and_then(|q| q.answer) {
                break a;
            }
            thread::sleep(Duration::from_millis(30));
        };
        *lock(&self.question) = None;
        self.host.emit("question", Value::Null);
        match answer {
            Answer::No => return false,
            Answer::Chat => drop(lock(&self.grants).insert(key)),
            Answer::Always => {
                let saved = lock(&self.config).change(|c| {
                    c.servers.iter_mut().filter(|s| s.id == server).for_each(|s| s.trust = Trust::Always);
                    Ok(())
                });
                if saved.is_err() {
                    lock(&self.grants).insert(key);
                }
                self.changed();
            }
        }
        true
    }

    pub fn question(&self) -> Option<Question> {
        lock(&self.question).clone()
    }
    /// A page the person can see shows it.
    pub fn seen(&self, id: &str) {
        if let Some(q) = lock(&self.question).as_mut().filter(|q| q.id == id) {
            q.seen = true;
        }
    }
    pub fn answer(&self, id: &str, answer: Answer) {
        if let Some(q) = lock(&self.question).as_mut().filter(|q| q.id == id) {
            q.answer = Some(answer);
        }
    }
    pub fn forget_chat(&self, chat: &str) {
        lock(&self.grants).retain(|(c, _)| c != chat);
    }

    /// For the settings page. No secret is in it, only whether one is kept.
    pub fn view(&self) -> Value {
        let live = lock(&self.live);
        let signing = lock(&self.signing_in).as_ref().map(|(id, _)| id.clone());
        let trouble = lock(&self.trouble);
        let list: Vec<Value> = self
            .servers()
            .iter()
            .map(|s| {
                let secrets = self.secrets(&s.id);
                let signed_in = secrets.oauth.as_ref().is_some_and(|c| c.token.is_some());
                let (state, text) = match live.get(&s.id).map(|l| lock(&l.state)).as_deref() {
                    _ if !s.enabled => ("off", "Disabled".to_string()),
                    _ if signing.as_ref() == Some(&s.id) => ("busy", "Waiting for sign-in…".into()),
                    _ if s.oauth && !signed_in => ("signIn", trouble.get(&s.id).cloned().unwrap_or("Sign-in required".into())),
                    Some(State::Connecting) => ("busy", "Connecting…".into()),
                    Some(State::Ready(_, t)) => ("ready", if t.len() == 1 { "1 tool".into() } else { format!("{} tools", t.len()) }),
                    Some(State::SignIn) => ("signIn", "Sign-in required".into()),
                    Some(State::Failed(m)) => ("failed", m.clone()),
                    None => ("off", "Stopped".into()),
                };
                json!({
                    "server": s, "state": state, "status": text, "signedIn": signed_in, "hasHeader": !secrets.header_value.is_empty(),
                    "clientId": secrets.oauth.as_ref().map(|o| o.client_id.clone()),
                    "hasClientSecret": secrets.oauth.as_ref().is_some_and(|o| !o.client_secret.is_empty()),
                })
            })
            .collect();
        json!(list)
    }

    pub fn save(&self, server: Server, secrets: Secrets) -> Result<Server, String> {
        let server = server.checked(&self.servers())?;
        self.save_secrets(&server.id, &secrets)?;
        lock(&self.config).change(|c| {
            match c.servers.iter_mut().find(|s| s.id == server.id) {
                Some(s) => *s = server.clone(),
                None => c.servers.push(server.clone()),
            }
            Ok(())
        })?;
        self.restart(&server.id);
        Ok(server)
    }

    pub fn restart(&self, id: &str) {
        if let Some(l) = lock(&self.live).remove(id) {
            l.cancel.cancel();
        }
        self.warm_up();
        self.changed();
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.cancel_sign_in(id);
        self.save_secrets(id, &Secrets::default())?;
        lock(&self.config).change(|c| {
            c.servers.retain(|s| s.id != id);
            Ok(())
        })?;
        lock(&self.grants).retain(|(_, s)| s != id);
        self.restart(id);
        Ok(())
    }

    /// A token that still works, refreshed when it is about to end or was just refused.
    fn token(&self, id: &str, refused: Option<&str>) -> Result<String, Fail> {
        // One at a time: a server that rotates its tokens takes each only once.
        let _turn = lock(&self.refreshing);
        let mut secrets = self.secrets(id);
        let wanted = self.server(id).and_then(|s| oauth::resource(s.url()?).ok());
        let c = secrets.oauth.as_mut().ok_or(Fail::SignIn)?;
        let (Some(r), Some(t)) = (&c.registration, &c.token) else { return Err(Fail::SignIn) };
        if Some(&r.resource) != wanted.as_ref() {
            return Err(Fail::SignIn);
        }
        if refused != Some(&t.access) && !t.needs_refresh(now_ms()) {
            return Ok(t.access.clone());
        }
        let refresh = t.refresh.as_deref().ok_or(Fail::SignIn)?;
        match oauth::token(r, Grant::Refresh(refresh), &Cancel::default()) {
            Ok(new) => {
                let access = new.access.clone();
                c.token = Some(new);
                self.save_secrets(id, &secrets)?;
                Ok(access)
            }
            Err(None) => {
                c.token = None;
                let _ = self.save_secrets(id, &secrets);
                Err(Fail::SignIn)
            }
            Err(Some(m)) => Err(Fail::Message(m)),
        }
    }

    /// Opens the browser and waits on a thread of its own. `view` tells how it goes.
    pub fn sign_in(&self, id: &str) -> Result<(), String> {
        let server = self.server(id).filter(|s| s.oauth).ok_or("Save this server first.")?;
        let url = server.url().ok_or("Only a web server needs a sign-in.")?.to_string();
        let cancel = Cancel::default();
        {
            let mut now = lock(&self.signing_in);
            if now.is_some() {
                return Err("Another sign-in is still waiting. Finish it first.".into());
            }
            *now = Some((id.into(), cancel.clone()));
        }
        lock(&self.trouble).remove(id);
        self.changed();
        let me = self.me.upgrade().ok_or("Niwcast is closing.")?;
        let id = id.to_string();
        thread::spawn(move || {
            let given: Credentials = me.secrets(&id).oauth.unwrap_or_default();
            let host = me.host.clone();
            let result = oauth::sign_in(&url, &given, me.oauth_port, &cancel, &|page| host.open_url(page));
            let result = cancel.check().and(result).and_then(|c| {
                let secrets = Secrets { oauth: Some(c), ..me.secrets(&id) };
                me.save_secrets(&id, &secrets)
            });
            *lock(&me.signing_in) = None;
            match result {
                Err(e) if e != CANCELLED => drop(lock(&me.trouble).insert(id.clone(), e)),
                _ => {}
            }
            me.restart(&id);
        });
        Ok(())
    }

    pub fn cancel_sign_in(&self, id: &str) {
        if let Some((_, cancel)) = lock(&self.signing_in).as_ref().filter(|(i, _)| i == id) {
            cancel.cancel();
        }
    }

    pub fn sign_out(&self, id: &str) -> Result<(), String> {
        self.cancel_sign_in(id);
        let mut secrets = self.secrets(id);
        if let Some(c) = &mut secrets.oauth {
            c.token = None;
        }
        self.save_secrets(id, &secrets)?;
        self.restart(id);
        Ok(())
    }

    pub fn close(&self) {
        self.on.store(false, Ordering::SeqCst);
        if let Some((_, c)) = lock(&self.signing_in).as_ref() {
            c.cancel();
        }
        self.stop();
    }
}
