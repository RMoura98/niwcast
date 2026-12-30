//! Lends a chat's tools to an installed app. The app gets one address on this PC and a password that lasts one turn;
//! the servers, their keys and the question to the person all stay in Niwcast.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Installed/Service/OpenCodeMCPBridge.swift
use super::Tools;
use crate::{tool_loop, types::*};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

pub enum Said {
    Event(Event),
    /// The turn must end, with this as the reason.
    Fail(String),
}

pub struct Bridge {
    pub url: String,
    pub bearer: String,
    names: Vec<String>,
    stop: Arc<AtomicBool>,
}

struct State {
    tools: Tools,
    names: Vec<String>,
    bearer: String,
    cancel: Cancel,
    stop: Arc<AtomicBool>,
    said: Mutex<mpsc::Sender<Said>>,
    /// Calls so far and the bytes they returned. Held during a call, so they run one at a time.
    spent: Mutex<(u32, usize)>,
}

impl Bridge {
    pub fn start(tools: Tools, cancel: &Cancel, said: mpsc::Sender<Said>) -> Result<Self, String> {
        let failed = |_| "Niwcast could not lend its tools to this app.".to_string();
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        // Short enough for every app once it has put its own prefix in front.
        let names: Vec<String> = tools
            .list
            .iter()
            .enumerate()
            .map(|(i, t)| format!("t{i}_{}", t.name.rsplit("__").next().unwrap_or("").get(..32).unwrap_or(t.name.rsplit("__").next().unwrap_or(""))))
            .collect();
        let stop = Arc::new(AtomicBool::new(false));
        let bearer = new_id() + &new_id();
        let state = Arc::new(State {
            tools,
            names: names.clone(),
            bearer: bearer.clone(),
            cancel: cancel.clone(),
            stop: stop.clone(),
            said: Mutex::new(said),
            spent: Mutex::new((0, 0)),
        });
        thread::spawn(move || {
            while !state.over() {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let state = state.clone();
                        thread::spawn(move || state.serve(stream));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        Ok(Self { url: format!("http://127.0.0.1:{port}/mcp"), bearer, names, stop })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

impl State {
    fn over(&self) -> bool {
        self.stop.load(Ordering::SeqCst) || self.cancel.is_cancelled()
    }

    fn serve(&self, mut stream: TcpStream) {
        let (status, body) = match self.read(&mut stream) {
            Ok(request) => match self.respond(&request) {
                Some(Ok(v)) => ("200 OK", v.to_string()),
                Some(Err(status)) => (status, String::new()),
                None => ("202 Accepted", String::new()),
            },
            Err(status) => (status, String::new()),
        };
        if self.over() {
            return;
        }
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
    }

    fn read(&self, stream: &mut TcpStream) -> Result<Value, &'static str> {
        const BAD: &str = "400 Bad Request";
        stream.set_nonblocking(false).map_err(|_| BAD)?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).map_err(|_| BAD)?;
        let until = Instant::now() + Duration::from_secs(5);
        let mut bytes = vec![];
        let mut more = |bytes: &mut Vec<u8>| {
            let mut chunk = [0; 8192];
            let n = stream.read(&mut chunk).map_err(|_| BAD)?;
            bytes.extend(&chunk[..n]);
            if n == 0 || Instant::now() > until {
                return Err(BAD);
            }
            Ok(())
        };
        let head = loop {
            if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            if bytes.len() > 16_384 {
                return Err("431 Request Header Fields Too Large");
            }
            more(&mut bytes)?;
        };
        let text = std::str::from_utf8(&bytes[..head]).map_err(|_| BAD)?;
        let mut lines = text.split("\r\n");
        let first = lines.next().unwrap_or("").to_string();
        let mut headers = HashMap::new();
        for line in lines {
            let (k, v) = line.split_once(':').ok_or(BAD)?;
            if headers.insert(k.to_lowercase(), v.trim().to_string()).is_some() {
                return Err(BAD);
            }
        }
        // A web page always sends its origin, and none has any business here.
        if headers.get("authorization") != Some(&format!("Bearer {}", self.bearer)) || headers.contains_key("origin") {
            return Err("403 Forbidden");
        }
        if first != "POST /mcp HTTP/1.1" {
            return Err("405 Method Not Allowed");
        }
        let length = headers.get("content-length").and_then(|l| l.parse().ok()).filter(|l| (1..=1 << 20).contains(l));
        let length: usize = length.ok_or("413 Content Too Large")?;
        while bytes.len() < head + 4 + length {
            more(&mut bytes)?;
        }
        serde_json::from_slice(&bytes[head + 4..head + 4 + length]).map_err(|_| BAD)
    }

    fn respond(&self, r: &Value) -> Option<Result<Value, &'static str>> {
        let Some(method) = r["method"].as_str() else { return Some(Err("400 Bad Request")) };
        let id = r.get("id")?;
        let params = &r["params"];
        let result = match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or("");
                let known = ["2024-11-05", "2025-03-26", "2025-06-18"];
                json!({
                    "protocolVersion": if known.contains(&asked) { asked } else { "2025-06-18" },
                    "capabilities": { "tools": {} }, "serverInfo": { "name": "Niwcast", "version": "1" },
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": self.names.iter().zip(&self.tools.list).map(|(name, t)| json!({
                "name": name, "description": format!("{}: {}\n{}", t.origin, t.title, t.description), "inputSchema": t.parameters,
            })).collect::<Vec<_>>() }),
            "tools/call" => self.call(params)?,
            _ => return Some(Ok(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "Method not found" } }))),
        };
        Some(Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result })))
    }

    /// `None` when the turn is over: nobody is left to answer.
    fn call(&self, params: &Value) -> Option<Value> {
        let answer = |r: ToolResult| json!({ "content": [{ "type": "text", "text": r.content }], "isError": r.is_error });
        let tool = self.names.iter().position(|n| params["name"] == n.as_str()).map(|i| &self.tools.list[i]);
        let arguments = &params["arguments"];
        let Some(tool) = tool.filter(|_| arguments.is_null() || arguments.is_object()) else {
            return Some(answer(ToolResult::failure("", "Unknown tool or invalid arguments.")));
        };
        let mut spent = lock(&self.spent);
        if self.over() {
            return None;
        }
        let stop = |why: String| {
            let _ = lock(&self.said).send(Said::Fail(why));
            None
        };
        if self.tools.rounds.is_some_and(|max| spent.0 >= max) {
            return stop(format!("Stopped after {} rounds of tool calls.", spent.0));
        }
        if spent.1 >= tool_loop::MAX_TURN_RESULTS {
            return stop("Stopped because this turn's tool results are too large.".into());
        }
        spent.0 += 1;
        let call = ToolCall {
            id: new_id(),
            name: tool.name.clone(),
            arguments: if arguments.is_null() { "{}".into() } else { arguments.to_string() },
            thought_signature: None,
        };
        let say = |e: Event| drop(lock(&self.said).send(Said::Event(e)));
        say(Event::ToolCall { id: call.id.clone(), origin: tool.origin.clone(), title: tool.title.clone() });
        let result = tool_loop::bounded((self.tools.invoke)(&call, &self.cancel), &mut spent.1);
        if self.over() {
            return None;
        }
        say(Event::ToolResult { id: call.id, is_error: result.is_error });
        Some(answer(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http;

    #[test]
    fn lends_tools_to_whoever_knows_the_password() {
        let tool = Tool { name: "s__go".into(), description: "d".into(), parameters: json!({}), origin: "S".into(), title: "go".into() };
        let invoke = Arc::new(|c: &ToolCall, _: &Cancel| ToolResult { call_id: c.id.clone(), content: format!("{} {}", c.name, c.arguments), is_error: false });
        let (tx, rx) = mpsc::channel();
        let cancel = Cancel::default();
        let b = Bridge::start(Tools { list: vec![tool], rounds: Some(1), invoke }, &cancel, tx).unwrap();
        let post = |bearer: &str, extra: Vec<(String, String)>, body: Value| {
            let mut headers = vec![("Authorization".to_string(), format!("Bearer {bearer}"))];
            headers.extend(extra);
            http::fetch(&b.url, headers, Some(body.to_string().into_bytes()), Duration::from_secs(5), 1 << 20, &Cancel::default())
        };
        let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
        assert_eq!(post("wrong", vec![], list.clone()).unwrap().status, 403);
        assert_eq!(post(&b.bearer, vec![("Origin".into(), "https://evil.example".into())], list.clone()).unwrap().status, 403);
        let r: Value = serde_json::from_slice(&post(&b.bearer, vec![], list).unwrap().body).unwrap();
        assert_eq!(r["result"]["tools"][0]["name"], "t0_go");
        let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "t0_go", "arguments": { "a": 1 } } });
        let r: Value = serde_json::from_slice(&post(&b.bearer, vec![], call.clone()).unwrap().body).unwrap();
        assert_eq!(r["result"]["content"][0]["text"], r#"s__go {"a":1}"#);
        assert!(matches!(rx.recv().unwrap(), Said::Event(Event::ToolCall { .. })));
        assert!(matches!(rx.recv().unwrap(), Said::Event(Event::ToolResult { is_error: false, .. })));
        let _ = post(&b.bearer, vec![], call);
        assert!(matches!(rx.recv().unwrap(), Said::Fail(why) if why.contains("after 1 rounds")));
    }
}
