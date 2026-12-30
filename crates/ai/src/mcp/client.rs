//! One connection to a server, over HTTP or over a program's input and output.
//! Ported from Tinycast (AGPL-3.0): Features/MCP/Service/{MCPHTTPTransport,MCPStdioTransport,MCPServerConnection}.swift
use super::{
    oauth,
    server::{Secrets, Server, ServerTool, Transport, PROTOCOL},
};
use crate::{
    http,
    process::{self, Proc, Spec},
    stream::Sse,
    types::*,
};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};
use url::Url;

const MAX_BODY: usize = 8 << 20;

#[derive(Debug, PartialEq)]
pub enum Fail {
    SignIn,
    Message(String),
}
impl From<String> for Fail {
    fn from(s: String) -> Self {
        Fail::Message(s)
    }
}
impl From<&str> for Fail {
    fn from(s: &str) -> Self {
        Fail::Message(s.into())
    }
}
impl std::fmt::Display for Fail {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Fail::SignIn => f.write_str("Sign-in required. Open this MCP server in AI Settings to sign in."),
            Fail::Message(m) => f.write_str(m),
        }
    }
}

/// Gives the access token. The argument is one the server just refused.
pub type Authorize = Arc<dyn Fn(Option<&str>) -> Result<String, Fail> + Send + Sync>;

pub struct Client {
    wire: Wire,
    next: AtomicU64,
    /// The server said its tools changed.
    pub stale: Arc<AtomicBool>,
}

enum Wire {
    Http { url: Url, header: Option<(String, String)>, authorize: Option<Authorize>, session: Mutex<Option<String>> },
    Stdio(Arc<Stdio>),
}

type Pending = HashMap<u64, mpsc::Sender<Result<Value, Fail>>>;

struct Stdio {
    proc: Arc<Proc>,
    /// `None` once the program ended.
    pending: Mutex<Option<Pending>>,
}

fn parse_reply(v: &Value) -> Result<Value, Fail> {
    if v["error"].is_object() {
        return Err(clip(v["error"]["message"].as_str().unwrap_or("The server failed."), 500).into());
    }
    v.get("result").cloned().ok_or_else(|| "The server sent a response Niwcast could not read.".into())
}

impl Client {
    pub fn open(server: &Server, secrets: &Secrets, authorize: Option<Authorize>) -> Result<Self, Fail> {
        let stale = Arc::new(AtomicBool::new(false));
        let wire = match &server.transport {
            Transport::Http { url, header_name } => {
                let has = !server.oauth && !header_name.is_empty() && !secrets.header_value.is_empty();
                Wire::Http {
                    url: crate::connection::validate_url(url)?,
                    header: has.then(|| (header_name.clone(), secrets.header_value.clone())),
                    authorize: authorize.filter(|_| server.oauth),
                    session: Mutex::new(None),
                }
            }
            Transport::Command { command, arguments, environment } => {
                let program = process::locate(command).ok_or_else(|| format!("“{command}” was not found on this PC."))?;
                let env = secrets.environment.iter().filter(|(k, _)| environment.contains(k));
                let spec = Spec {
                    program,
                    args: arguments.clone(),
                    env: env.map(|(k, v)| (k.clone(), v.clone())).collect(),
                    ..Default::default()
                };
                Wire::Stdio(Stdio::start(&spec, stale.clone())?)
            }
        };
        Ok(Self { wire, next: AtomicU64::new(1), stale })
    }

    /// The handshake. Returns the server's tools.
    pub fn start(&self, server: &Server, cancel: &Cancel) -> Result<Vec<ServerTool>, Fail> {
        self.request("initialize", handshake(), cancel)?;
        self.notify("notifications/initialized", cancel)?;
        self.list(server, cancel)
    }

    pub fn list(&self, server: &Server, cancel: &Cancel) -> Result<Vec<ServerTool>, Fail> {
        self.stale.store(false, Ordering::SeqCst);
        let mut tools = vec![];
        let mut params = json!({});
        // Long lists come in pages.
        for _ in 0..20 {
            let page = self.request("tools/list", params, cancel)?;
            tools.extend(server.tools(&page));
            match page["nextCursor"].as_str() {
                Some(cursor) => params = json!({ "cursor": cursor }),
                None => break,
            }
        }
        Ok(tools)
    }

    pub fn request(&self, method: &str, params: Value, cancel: &Cancel) -> Result<Value, Fail> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let timeout = Duration::from_secs(if method == "tools/call" { 60 } else { 15 });
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        match &self.wire {
            Wire::Stdio(s) => s.request(id, &body, timeout, cancel),
            Wire::Http { session, .. } => {
                let reply = self.post(&body, Some(id), timeout, cancel)?;
                match reply.status {
                    200..=299 => {}
                    401 | 403 => return Err("The server rejected Niwcast's credentials.".into()),
                    404 if lock(session).take().is_some() => return Err("The server ended the session.".into()),
                    s => return Err(format!("The server answered HTTP {s}.").into()),
                }
                // The session id arrives on whichever answer opens the session.
                if let Some(s) = reply.header("mcp-session-id") {
                    *lock(session) = Some(s.into());
                }
                let mut messages = messages(&reply);
                if messages.iter().any(|m| m["method"] == "notifications/tools/list_changed") {
                    self.stale.store(true, Ordering::SeqCst);
                }
                match messages.iter().position(|m| m["id"] == id && m["method"].is_null()) {
                    Some(i) => parse_reply(&messages.swap_remove(i)),
                    None => Err("The server sent a response Niwcast could not read.".into()),
                }
            }
        }
    }

    fn notify(&self, method: &str, cancel: &Cancel) -> Result<(), Fail> {
        let body = json!({ "jsonrpc": "2.0", "method": method });
        match &self.wire {
            Wire::Stdio(s) => Ok(s.proc.write(&body.to_string())?),
            Wire::Http { .. } => self.post(&body, None, Duration::from_secs(15), cancel).map(drop),
        }
    }

    fn post(&self, body: &Value, id: Option<u64>, timeout: Duration, cancel: &Cancel) -> Result<http::Reply, Fail> {
        let Wire::Http { url, header, authorize, session } = &self.wire else { unreachable!("only for HTTP") };
        let bytes = body.to_string().into_bytes();
        let mut refused: Option<String> = None;
        let (mut target, mut hops) = (url.clone(), 0);
        loop {
            let mut headers = vec![
                ("Content-Type".to_string(), "application/json".to_string()),
                ("Accept".into(), "application/json, text/event-stream".into()),
                ("MCP-Protocol-Version".into(), PROTOCOL.into()),
            ];
            if let Some(s) = &*lock(session) {
                headers.push(("Mcp-Session-Id".into(), s.clone()));
            }
            let token = authorize.as_ref().map(|a| a(refused.as_deref())).transpose()?;
            if let Some(t) = &token {
                headers.push(("Authorization".into(), format!("Bearer {t}")));
            }
            headers.extend(header.clone());
            let mut enough = |r: &http::Reply| {
                // An event stream may stay open after the answer has arrived.
                r.body.ends_with(b"\n") && is_events(r) && messages(r).iter().any(|m| id.is_some_and(|id| m["id"] == id))
            };
            let reply = http::fetch_until(target.as_str(), headers, Some(bytes.clone()), timeout, MAX_BODY, cancel, &mut enough)?;
            match reply.status {
                401 if token.is_some() && refused.is_none() => refused = token,
                401 if token.is_some() => return Err(Fail::SignIn),
                307 | 308 if hops < 5 => {
                    let next = reply.header("location").and_then(|l| target.join(l).ok());
                    // Credentials may follow a redirect only within the same address.
                    match next.filter(|n| n.origin() == url.origin()) {
                        Some(n) => target = n,
                        None => return Err("The server tried to send Niwcast to another address.".into()),
                    }
                    hops += 1;
                }
                _ => return Ok(reply),
            }
        }
    }

    pub fn is_alive(&self) -> bool {
        match &self.wire {
            Wire::Http { .. } => true,
            Wire::Stdio(s) => lock(&s.pending).is_some(),
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if let Wire::Stdio(s) = &self.wire {
            // Closing its input is the clean way out. The kill is for one that stays.
            s.proc.close_input();
            let proc = s.proc.clone();
            std::thread::spawn(move || {
                proc.wait(Duration::from_secs(1));
                proc.kill();
            });
        }
    }
}

pub fn handshake() -> Value {
    json!({
        "protocolVersion": PROTOCOL, "capabilities": {},
        "clientInfo": { "name": "niwcast", "version": env!("CARGO_PKG_VERSION") },
    })
}

fn is_events(r: &http::Reply) -> bool {
    r.header("content-type").is_some_and(|t| t.trim_start().starts_with("text/event-stream"))
}

fn messages(r: &http::Reply) -> Vec<Value> {
    if !is_events(r) {
        return serde_json::from_slice(&r.body).into_iter().collect();
    }
    let mut sse = Sse::default();
    let mut found = sse.feed(&r.body);
    found.extend(sse.finish());
    found.iter().filter_map(|m| serde_json::from_str(m).ok()).collect()
}

impl Stdio {
    fn start(spec: &Spec, stale: Arc<AtomicBool>) -> Result<Arc<Self>, Fail> {
        let (proc, lines) = process::spawn(spec)?;
        let me = Arc::new(Self { proc, pending: Mutex::new(Some(HashMap::new())) });
        let reader = me.clone();
        std::thread::spawn(move || {
            for line in lines {
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if v["method"].is_string() {
                    if !v["id"].is_null() {
                        // Niwcast offers a server nothing, so whatever it asks is declined.
                        let error = json!({ "code": -32601, "message": "Niwcast exposes no MCP capabilities." });
                        let _ = reader.proc.write(&json!({ "jsonrpc": "2.0", "id": v["id"], "error": error }).to_string());
                    } else if v["method"] == "notifications/tools/list_changed" {
                        stale.store(true, Ordering::SeqCst);
                    }
                    continue;
                }
                let waiting = v["id"].as_u64().and_then(|id| lock(&reader.pending).as_mut()?.remove(&id));
                if let Some(tx) = waiting {
                    let _ = tx.send(parse_reply(&v));
                }
            }
            let code = reader.proc.wait(Duration::from_millis(500));
            let said = reader.proc.complaint();
            let message = match said.lines().rev().find_map(non_empty) {
                Some(line) => clip(line, 500).to_string(),
                None => format!("The server exited with status {}.", code.unwrap_or(-1)),
            };
            for (_, tx) in lock(&reader.pending).take().into_iter().flatten() {
                let _ = tx.send(Err(message.clone().into()));
            }
            reader.proc.kill();
        });
        Ok(me)
    }

    fn request(&self, id: u64, body: &Value, timeout: Duration, cancel: &Cancel) -> Result<Value, Fail> {
        let (tx, rx) = mpsc::channel();
        lock(&self.pending).as_mut().ok_or("The server is not running.")?.insert(id, tx);
        // A program that already left may have said why; the reader passes that on.
        let written = self.proc.write(&body.to_string());
        let until = Instant::now() + if written.is_ok() { timeout } else { Duration::from_secs(1) };
        loop {
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(r) => return r,
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < until && !cancel.is_cancelled() => {}
                Err(_) => {
                    if let Some(p) = lock(&self.pending).as_mut() {
                        p.remove(&id);
                    }
                    cancel.check()?;
                    written?;
                    return Err("The server did not respond in time.".into());
                }
            }
        }
    }
}

/// Used by `oauth` to find out how a server wants to be signed in to.
pub fn probe(url: &str, cancel: &Cancel) -> Result<http::Reply, String> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": handshake() });
    let headers = vec![
        ("Content-Type".into(), "application/json".into()),
        ("Accept".into(), "application/json, text/event-stream".into()),
    ];
    // The headers are all that matters, so the first bytes of the body are enough.
    let url = oauth::endpoint(url)?;
    http::fetch_until(url.as_str(), headers, Some(body.to_string().into_bytes()), Duration::from_secs(15), MAX_BODY, cancel, &mut |_| true)
}
