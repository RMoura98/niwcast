//! Web requests, web sockets and name lookups for extensions.
//! Follows Tinycast's `ExtensionFetcher.swift`, `ExtensionWebSocketBridge.swift` and
//! `ExtensionNameResolver.swift` (AGPL-3.0, commit c5328552^), on ureq and tungstenite.

use crate::node::{bytes, encoded};
use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    io::{ErrorKind, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};
use tungstenite::{
    client::IntoClientRequest,
    protocol::{frame::coding::CloseCode, CloseFrame, WebSocketConfig},
    Message, WebSocket,
};

const BODY_LIMIT: u64 = 64 << 20;
const TIMEOUT: Duration = Duration::from_secs(60);

static AGENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .allow_non_standard_methods(true)
        .timeout_global(Some(TIMEOUT))
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into()
});

/// For Niwcast's own downloads: https only, and an error for anything but success.
pub fn download(url: &str, accept: &str, limit: u64) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("Only https addresses can be downloaded.".into());
    }
    let mut answer = AGENT
        .get(url)
        .config()
        .https_only(true)
        .build()
        .header("User-Agent", "niwcast")
        .header("Accept", accept)
        .call()
        .map_err(|e| format!("Couldn't connect: {e}"))?;
    match answer.status().as_u16() {
        200..=299 => {}
        403 | 429 if url.contains("api.github.com") => return Err("GitHub allows only 60 of these requests an hour. Try again later.".into()),
        404 => return Err("That address doesn't exist.".into()),
        code => return Err(format!("The server answered with error {code}.")),
    }
    let mut data = Vec::new();
    answer.body_mut().as_reader().take(limit + 1).read_to_end(&mut data).map_err(|e| format!("The download broke off: {e}"))?;
    if data.len() as u64 > limit {
        return Err("The file is too large.".into());
    }
    Ok(data)
}

/// One `fetch`. Any status is an answer; only a failed connection is an error.
pub fn fetch(spec: &Value) -> Result<Value, String> {
    if spec["socketPath"].as_str().is_some_and(|p| !p.is_empty()) {
        return Err("Requests through a local socket or pipe are not supported in Niwcast.".into());
    }
    let url = spec["url"].as_str().unwrap_or("");
    let lower = url.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return Err(format!("fetch failed: unsupported address '{}'", url.chars().take(80).collect::<String>()));
    }
    let mut request = ureq::http::Request::builder().method(spec["method"].as_str().unwrap_or("GET")).uri(url);
    let mut asks_encoding = false;
    for (name, value) in spec["headers"].as_object().into_iter().flatten() {
        // The connection's own business.
        if ["host", "content-length", "connection", "transfer-encoding"].iter().any(|h| name.eq_ignore_ascii_case(h)) {
            continue;
        }
        asks_encoding |= name.eq_ignore_ascii_case("accept-encoding");
        if let Some(value) = value.as_str() {
            request = request.header(name, value);
        }
    }
    let body = bytes(spec.get("bodyBase64"));
    let fail = |e: String| format!("fetch failed: {e}");
    let answer = if body.is_empty() {
        AGENT.run(request.body(()).map_err(|e| fail(e.to_string()))?)
    } else {
        AGENT.run(request.body(body).map_err(|e| fail(e.to_string()))?)
    };
    let mut answer = answer.map_err(|e| fail(e.to_string()))?;
    let mut headers = Map::new();
    for (name, value) in answer.headers() {
        // ureq already unpacked the body, so these two no longer describe it.
        if !asks_encoding && matches!(name.as_str(), "content-encoding" | "content-length") {
            continue;
        }
        let value = String::from_utf8_lossy(value.as_bytes());
        match headers.get_mut(name.as_str()) {
            Some(Value::String(before)) => {
                before.push_str(", ");
                before.push_str(&value);
            }
            _ => {
                headers.insert(name.as_str().into(), json!(value));
            }
        }
    }
    let status = answer.status();
    let last = ureq::ResponseExt::get_uri(&answer).to_string();
    let mut data = Vec::new();
    answer.body_mut().as_reader().take(BODY_LIMIT + 1).read_to_end(&mut data).map_err(|e| fail(e.to_string()))?;
    if data.len() as u64 > BODY_LIMIT {
        return Err(fail("the answer is too large".into()));
    }
    Ok(json!({
        "status": status.as_u16(),
        "statusText": status.canonical_reason().unwrap_or(""),
        "headers": headers,
        "url": last,
        "bodyBase64": encoded(data),
    }))
}

/// IPv4 addresses of a name.
pub fn resolve(name: &str) -> Result<Value, String> {
    let failed = || format!("getaddrinfo ENOTFOUND {name}");
    let found = (name, 0).to_socket_addrs().map_err(|_| failed())?;
    let mut list: Vec<String> = found.filter(|a| a.is_ipv4()).map(|a| a.ip().to_string()).collect();
    list.dedup();
    if list.is_empty() { Err(failed()) } else { Ok(json!(list)) }
}

// ── Web sockets ──

trait Wire: Read + Write + Send {}
impl<T: Read + Write + Send> Wire for T {}

struct Socket {
    /// Held only while bytes move: the read side gives up often, so that sending gets its turn.
    socket: Mutex<WebSocket<Box<dyn Wire>>>,
}

#[derive(Default)]
pub struct Sockets {
    next: AtomicU64,
    open: Mutex<HashMap<String, Arc<Socket>>>,
}

const SOCKET_LIMIT: usize = 32;

impl Sockets {
    pub fn close_all(&self) {
        self.open.lock().unwrap().clear();
    }

    fn find(&self, id: &Value) -> Result<(String, Arc<Socket>), String> {
        let id = id.as_str().unwrap_or("");
        self.open.lock().unwrap().get(id).map(|s| (id.to_owned(), s.clone())).ok_or_else(|| "The web socket is closed.".into())
    }

    pub fn perform(&self, method: &str, args: &[Value]) -> Result<Value, String> {
        let spec = args.first().unwrap_or(&Value::Null);
        match method {
            "open" => self.connect(spec),
            "receive" => self.receive(spec),
            "send" => {
                let message = match spec["text"].as_str() {
                    Some(text) => Message::text(text),
                    None => Message::binary(bytes(spec.get("base64"))),
                };
                self.push(&spec["id"], message)
            }
            "ping" => self.push(&spec["id"], Message::Ping(Default::default())),
            "close" => {
                let Ok((_, socket)) = self.find(&spec["id"]) else { return Ok(Value::Null) };
                let frame = spec["code"].as_u64().map(|code| CloseFrame {
                    code: CloseCode::from(code as u16),
                    reason: spec["reason"].as_str().unwrap_or("").into(),
                });
                let mut socket = socket.socket.lock().unwrap();
                let _ = socket.close(frame);
                let _ = socket.flush();
                Ok(Value::Null)
            }
            _ => Err(format!("websocket.{method} is not supported.")),
        }
    }

    fn push(&self, id: &Value, message: Message) -> Result<Value, String> {
        let (_, socket) = self.find(id)?;
        let mut socket = socket.socket.lock().unwrap();
        let mut sent = socket.send(message);
        // A full buffer: the message is queued, only flushing it has to be tried again.
        for _ in 0..600 {
            match sent {
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => sent = socket.flush(),
                _ => break,
            }
        }
        sent.map(|_| Value::Null).map_err(|e| e.to_string())
    }

    fn connect(&self, spec: &Value) -> Result<Value, String> {
        if self.open.lock().unwrap().len() >= SOCKET_LIMIT {
            return Err("Too many open web sockets.".into());
        }
        let mut request = spec["url"].as_str().unwrap_or("").into_client_request().map_err(|e| e.to_string())?;
        let secure = request.uri().scheme_str() == Some("wss");
        let host = request.uri().host().unwrap_or("").trim_matches(['[', ']']).to_owned();
        let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
        for (name, value) in spec["headers"].as_object().into_iter().flatten() {
            let name = tungstenite::http::HeaderName::from_bytes(name.as_bytes()).map_err(|e| e.to_string())?;
            // The handshake's own headers stay as they are.
            if name.as_str().starts_with("sec-websocket-") || matches!(name.as_str(), "host" | "connection" | "upgrade") {
                continue;
            }
            let value = value.as_str().unwrap_or("").parse().map_err(|_| "A header has characters that are not allowed.")?;
            request.headers_mut().insert(name, value);
        }
        let protocols: Vec<&str> = spec["protocols"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if !protocols.is_empty() {
            let value = protocols.join(", ").parse().map_err(|_| "The protocol name is not allowed.")?;
            request.headers_mut().insert("sec-websocket-protocol", value);
        }

        let addresses = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?;
        let mut tcp = Err("The server has no address.".to_owned());
        for address in addresses {
            tcp = TcpStream::connect_timeout(&address, Duration::from_secs(15)).map_err(|e| e.to_string());
            if tcp.is_ok() {
                break;
            }
        }
        let tcp = tcp?;
        let clock = tcp.try_clone().map_err(|e| e.to_string())?;
        let wait = |ms| clock.set_read_timeout(Some(Duration::from_millis(ms))).and_then(|_| clock.set_write_timeout(Some(Duration::from_millis(ms))));
        wait(15_000).map_err(|e| e.to_string())?;
        let wire: Box<dyn Wire> = if secure {
            use rustls_platform_verifier::ConfigVerifierExt;
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
            let config = rustls::ClientConfig::with_platform_verifier().map_err(|e| e.to_string())?;
            let name = rustls::pki_types::ServerName::try_from(host).map_err(|e| e.to_string())?;
            let tls = rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
            Box::new(rustls::StreamOwned::new(tls, tcp))
        } else {
            Box::new(tcp)
        };
        let limits = WebSocketConfig::default().max_message_size(Some(BODY_LIMIT as usize));
        let (socket, answer) = tungstenite::client::client_with_config(request, wire, Some(limits)).map_err(|e| e.to_string())?;
        wait(50).map_err(|e| e.to_string())?;
        let id = format!("ws{}", self.next.fetch_add(1, Ordering::Relaxed));
        let protocol = answer.headers().get("sec-websocket-protocol").and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
        self.open.lock().unwrap().insert(id.clone(), Arc::new(Socket { socket: Mutex::new(socket) }));
        Ok(json!({ "id": id, "protocol": protocol }))
    }

    /// Blocks until a message, or the end of the connection.
    fn receive(&self, id: &Value) -> Result<Value, String> {
        loop {
            // Looked up each time, so that ending the session ends this too.
            let (id, socket) = self.find(id)?;
            let message = socket.socket.lock().unwrap().read();
            let ended = |code: u16, reason: &str, abnormal: bool| {
                self.open.lock().unwrap().remove(&id);
                Ok(json!({ "type": "close", "code": code, "reason": reason, "abnormal": abnormal }))
            };
            match message {
                Ok(Message::Text(text)) => return Ok(json!({ "type": "text", "text": text.as_str() })),
                Ok(Message::Binary(data)) => return Ok(json!({ "type": "binary", "base64": encoded(&data) })),
                Ok(Message::Close(frame)) => {
                    let _ = socket.socket.lock().unwrap().flush();
                    return match frame {
                        Some(f) => ended(f.code.into(), f.reason.as_str(), false),
                        None => ended(1005, "", false),
                    };
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(tungstenite::Error::ConnectionClosed) => return ended(1000, "", false),
                Err(_) => return ended(1006, "", true),
            }
        }
    }
}
