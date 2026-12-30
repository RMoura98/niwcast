//! HTTP to providers and MCP servers. Nothing is cached, and no cookie is kept.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Service/HTTPAIProvider.swift
use crate::{
    body,
    connection::{is_loopback, Endpoint, Kind, Shape},
    failure,
    stream::Decoder,
    types::*,
};
use std::{
    io::Read,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

/// How long a provider may stay silent.
const IDLE: Duration = Duration::from_secs(120);
const POLL: Duration = Duration::from_millis(50);

fn agent(url: &str) -> ureq::Agent {
    let mut config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        // A redirect would carry the key somewhere it was never meant to go.
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(concat!("niwcast/", env!("CARGO_PKG_VERSION")));
    if is_loopback(url) {
        config = config.proxy(None);
    }
    config.build().new_agent()
}

fn network_message(e: ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "The server took too long to respond.",
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => "The server could not be reached. Check the connection.",
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => "The secure connection to the server failed.",
        ureq::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => "Nothing is answering at that address.",
        ureq::Error::Io(_) => "The network connection was lost.",
        _ => "The network request failed.",
    }
    .into()
}

pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

pub type Headers = Vec<(String, String)>;

fn open(url: &str, headers: &Headers, body: Option<&[u8]>) -> Result<ureq::http::Response<ureq::Body>, String> {
    let agent = agent(url);
    let bad = |_| "A request header is not valid.".to_string();
    match body {
        Some(body) => {
            let mut r = agent.post(url);
            for (n, v) in headers {
                set(r.headers_mut(), n, v).map_err(bad)?;
            }
            r.send(body)
        }
        None => {
            let mut r = agent.get(url);
            for (n, v) in headers {
                set(r.headers_mut(), n, v).map_err(bad)?;
            }
            r.call()
        }
    }
    .map_err(network_message)
}

/// Replaces rather than repeats, so a person's own header can stand in for a default one.
fn set(map: Option<&mut ureq::http::HeaderMap>, name: &str, value: &str) -> Result<(), ()> {
    let name = ureq::http::HeaderName::from_bytes(name.as_bytes()).map_err(drop)?;
    let value = ureq::http::HeaderValue::from_str(value).map_err(drop)?;
    map.ok_or(())?.insert(name, value);
    Ok(())
}

enum Part {
    Head(u16, Headers),
    Chunk(Vec<u8>),
    End,
    Failed(String),
}

/// Reads on its own thread, so a stop takes effect at once even while the network is silent.
/// The thread ends at the next byte, or when the connection does.
fn start(url: String, headers: Headers, body: Option<Vec<u8>>) -> mpsc::Receiver<Part> {
    let (tx, rx) = mpsc::sync_channel(64);
    thread::spawn(move || {
        let response = match open(&url, &headers, body.as_deref()) {
            Ok(r) => r,
            Err(e) => return drop(tx.send(Part::Failed(e))),
        };
        let head = response
            .headers()
            .iter()
            .filter_map(|(n, v)| Some((n.to_string(), v.to_str().ok()?.to_string())))
            .collect();
        if tx.send(Part::Head(response.status().as_u16(), head)).is_err() {
            return;
        }
        let mut reader = response.into_body().into_reader();
        let mut buffer = [0; 8192];
        loop {
            let part = match reader.read(&mut buffer) {
                Ok(0) => Part::End,
                Ok(n) => Part::Chunk(buffer[..n].to_vec()),
                Err(_) => Part::Failed("The network connection was lost.".into()),
            };
            let last = !matches!(part, Part::Chunk(_));
            if tx.send(part).is_err() || last {
                return;
            }
        }
    });
    rx
}

fn next(rx: &mpsc::Receiver<Part>, wait: Duration, cancel: &Cancel) -> Result<Part, String> {
    let until = Instant::now() + wait;
    loop {
        cancel.check()?;
        match rx.recv_timeout(POLL) {
            Ok(Part::Failed(e)) => return Err(e),
            Ok(part) => return Ok(part),
            Err(RecvTimeoutError::Timeout) if Instant::now() < until => {}
            Err(RecvTimeoutError::Timeout) => return Err("The server took too long to respond.".into()),
            Err(RecvTimeoutError::Disconnected) => return Err("The network connection was lost.".into()),
        }
    }
}

/// One whole request. A body over `limit` bytes is an error.
pub fn fetch(
    url: &str,
    headers: Headers,
    body: Option<Vec<u8>>,
    timeout: Duration,
    limit: usize,
    cancel: &Cancel,
) -> Result<Reply, String> {
    fetch_until(url, headers, body, timeout, limit, cancel, &mut |_| false)
}

/// Like `fetch`, but ends as soon as `enough` says so: an event stream may stay open after its answer.
pub fn fetch_until(
    url: &str,
    headers: Headers,
    body: Option<Vec<u8>>,
    timeout: Duration,
    limit: usize,
    cancel: &Cancel,
    enough: &mut dyn FnMut(&Reply) -> bool,
) -> Result<Reply, String> {
    let until = Instant::now() + timeout;
    let rx = start(url.into(), headers, body);
    let left = || until.saturating_duration_since(Instant::now());
    let Part::Head(status, headers) = next(&rx, left(), cancel)? else { return Err("The network request failed.".into()) };
    let mut reply = Reply { status, headers, body: vec![] };
    loop {
        match next(&rx, left(), cancel)? {
            Part::Chunk(c) => reply.body.extend(c),
            _ => return Ok(reply),
        }
        if reply.body.len() > limit {
            return Err("The server's answer is too large.".into());
        }
        if enough(&reply) {
            return Ok(reply);
        }
    }
}

pub struct HttpProvider(pub Endpoint);

impl HttpProvider {
    fn headers(&self) -> Headers {
        let e = &self.0;
        let mut h: Headers = vec![
            ("Content-Type".into(), "application/json".into()),
            ("Accept".into(), "text/event-stream".into()),
        ];
        h.extend(auth_headers(e.provider, e.shape(), &e.key));
        h.extend(e.headers.clone());
        h
    }
}

pub fn auth_headers(provider: Kind, shape: Shape, key: &str) -> Headers {
    let mut h: Headers = vec![];
    if shape == Shape::Anthropic {
        if !key.is_empty() {
            h.push(("x-api-key".into(), key.into()));
        }
        h.push(("anthropic-version".into(), "2023-06-01".into()));
    } else if !key.is_empty() {
        h.push(("Authorization".into(), format!("Bearer {key}")));
    }
    if provider == Kind::OpenRouter {
        h.push(("X-OpenRouter-Title".into(), "Niwcast".into()));
    }
    h
}

impl Provider for HttpProvider {
    fn stream(&self, request: &Request, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
        let secrets = self.0.secrets();
        let body = body::make(request, &self.0).to_string().into_bytes();
        let rx = start(self.0.url(), self.headers(), Some(body));
        let Part::Head(status, headers) = next(&rx, IDLE, cancel)? else { return Err("The network request failed.".into()) };
        if status != 200 {
            let mut body = vec![];
            while body.len() < failure::BODY_LIMIT {
                match next(&rx, Duration::from_secs(5), cancel) {
                    Ok(Part::Chunk(c)) => body.extend(c),
                    _ => break,
                }
            }
            cancel.check()?;
            let retry = headers.iter().find(|(n, _)| n == "retry-after").map(|(_, v)| v.as_str());
            return Err(failure::describe(status, &body, retry, &secrets));
        }
        let mut decoder = Decoder::new(self.0.shape(), secrets);
        while !decoder.done {
            match next(&rx, IDLE, cancel)? {
                Part::Chunk(c) => decoder.feed(&c)?.into_iter().for_each(&mut *on),
                _ => {
                    decoder.finish()?.into_iter().for_each(&mut *on);
                    if !decoder.done {
                        return Err("The connection closed before the response completed.".into());
                    }
                }
            }
        }
        Ok(())
    }
}
