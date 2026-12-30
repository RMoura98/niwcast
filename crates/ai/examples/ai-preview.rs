//! Shows the pages in an ordinary browser, with the real feature behind them and a pretend model. For looking at the design.
//! `cargo run --example ai-preview -- <folder with the app's style.css, icons.js>`, then open the address it prints.
//! It listens on this PC only, keeps everything in a temporary folder and calls no provider.
use niwcast_ai::{quick::Text, Ai};
use niwcast_feature::*;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock},
    thread,
    time::Duration,
};

struct Browser {
    dir: PathBuf,
    secrets: Mutex<HashMap<String, String>>,
    pages: Mutex<Vec<TcpStream>>,
    ai: OnceLock<Arc<Ai>>,
}
impl Browser {
    fn tell(&self, v: Value) {
        self.pages.lock().unwrap().retain_mut(|p| write!(p, "data: {v}\n\n").is_ok());
    }
    fn app(&self, what: &str, value: &str) {
        self.tell(json!({ "app": what, "value": value }));
    }
}
impl Host for Browser {
    fn data_dir(&self) -> PathBuf {
        self.dir.clone()
    }
    fn settings(&self) -> Value {
        json!({})
    }
    fn save_settings(&self, s: Value) -> Result {
        self.ai.get().unwrap().settings_changed(&s);
        Ok(())
    }
    fn secret(&self, n: &str) -> Option<String> {
        self.secrets.lock().unwrap().get(n).cloned()
    }
    fn set_secret(&self, n: &str, v: Option<&str>) -> Result {
        let mut s = self.secrets.lock().unwrap();
        s.remove(n);
        v.map(|v| s.insert(n.into(), v.into()));
        Ok(())
    }
    fn emit(&self, event: &str, payload: Value) {
        self.tell(json!({ "event": event, "payload": payload }));
    }
    fn commands_changed(&self) {}
    fn log(&self, _: &str) {}
    fn toast(&self, m: &str) {
        self.app("toast", m);
    }
    fn ask(&self, _: &str, _: &str, _: Value) -> Result<Value> {
        Err("That feature is not here.".into())
    }
    fn show_view(&self, v: &str) {
        self.app("view", v);
    }
    fn hide_panel(&self) {
        self.app("hide", "");
    }
    fn open_window(&self, w: Window) -> Result {
        self.app("window", &w.page);
        Ok(())
    }
    fn close_window(&self, n: &str) {
        self.app("closed", n);
    }
    fn target_window(&self) -> isize {
        0
    }
    fn paste_text(&self, _: &str) -> Result {
        Ok(())
    }
    fn copy_text(&self, t: &str) -> Result {
        self.app("copied", t);
        Ok(())
    }
    fn open_url(&self, u: &str) -> Result {
        self.app("url", u);
        Ok(())
    }
}

struct Selected;
impl Text for Selected {
    fn read(&self, _: isize) -> Result<Option<String>> {
        Ok(Some("Me and him has went to the shop yesterday.".into()))
    }
    fn replace(&self, _: isize, _: &str) -> Result {
        Ok(())
    }
}

const ANSWER: &str = "Here is **what I found**, with `code` and a [link](https://example.com/page).\n\n## A heading\n\n1. First thing\n2. Second thing\n   - nested *item*\n   - [x] done\n\n| Name | Size |\n|:--|--:|\n| One | 12 |\n| Two | 3,400 |\n\n```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n> A quote.\n\nIt costs $5 or $10. Inline $x^2 + \\alpha_i$ and\n\n$$x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}, \\quad \\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}$$\n\n<img src=x onerror=\"document.title='broken'\"> [bad](javascript:alert(1))\n\n```choices\nTell me more\nShow an example\n```";

const SOURCES: &str = "Lisbon has [seven hills](https://example.com/hills), by legend. Trams climb them, see https://example.org/trams for times. Both [guides](https://example.com/hills) agree.\n\n- The [castle](https://example.net/castle) opens at nine\n- Bring water";

/// Asked for sources it names some, and asked to break off it does.
fn model(body: &Value, s: &mut TcpStream) {
    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
    let mut say = |d: Value| {
        let sent = write!(s, "data: {}\n\n", json!({ "choices": [{ "delta": d }] })).is_ok();
        thread::sleep(Duration::from_millis(12));
        sent
    };
    let system = body["messages"][0]["content"].as_str().unwrap_or("");
    let last = body["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or("");
    let text = if system.starts_with("Name this") {
        "Finding things out"
    } else if system.contains("spelling") || system.contains("clearly") {
        "He and I went to the shop yesterday."
    } else if system.contains("summarize") {
        ANSWER
    } else if system.contains("Translate") {
        "Lui et moi sommes allés au magasin hier."
    } else if last.contains("sources") {
        SOURCES
    } else if last.contains("break off") {
        "This answer stops in the **middle of"
    } else {
        say(json!({ "reasoning_content": "The person wants an answer.\nI should show every kind of text." }));
        ANSWER
    };
    let all: Vec<char> = text.chars().collect();
    for piece in all.chunks(9) {
        if !say(json!({ "content": piece.iter().collect::<String>() })) {
            return;
        }
    }
    if last.contains("break off") {
        let _ = write!(s, "data: {}\n\n", json!({ "error": { "message": "The provider ran out of steam." } }));
        return;
    }
    let _ = write!(s, "data: {}\n\ndata: [DONE]\n\n", json!({ "choices": [], "usage": { "prompt_tokens": 1240, "completion_tokens": 310 } }));
}

fn main() {
    let app = PathBuf::from(std::env::args().nth(1).expect("the folder with the app's style.css and icons.js"));
    let ui = app.join("features/ai");
    let dir = std::env::temp_dir().join(format!("niwcast-ai-preview-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let host = Arc::new(Browser { dir, secrets: Default::default(), pages: Default::default(), ai: OnceLock::new() });
    let ai = Arc::new(Ai::new(host.clone(), Box::new(Selected), 42_399));
    let _ = host.ai.set(ai.clone());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut settings = ai.default_settings();
    settings["enabled"] = json!(true);
    settings["quickEnabled"] = json!(true);
    settings["mcpEnabled"] = json!(true);
    ai.settings_changed(&settings);
    let made = json!({ "connection": { "name": "Pretend", "provider": "compatible", "baseUrl": format!("{url}/v1"), "models": ["pretend-large", "pretend-small"] }, "key": "none" });
    ai.call("saveConnection", made).unwrap();
    println!("{url}/features/ai/panel.html");
    for mut s in listener.incoming().flatten() {
        let (ai, host, app, ui) = (ai.clone(), host.clone(), app.clone(), ui.clone());
        thread::spawn(move || {
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut line = String::new();
            let _ = r.read_line(&mut line);
            let path = line.split(' ').nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
            let mut length = 0;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                    break;
                }
                if let Some((_, v)) = h.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = r.read_exact(&mut body);
            let body: Value = serde_json::from_slice(&body).unwrap_or_default();
            let answer = |s: &mut TcpStream, kind: &str, bytes: &[u8]| {
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len());
                let _ = s.write_all(bytes);
            };
            if path == "/v1/models" {
                return answer(&mut s, "application/json", br#"{"data":[{"id":"pretend-large"},{"id":"pretend-huge"}]}"#);
            }
            if path.starts_with("/v1/") {
                return model(&body, &mut s);
            }
            if path == "/events" {
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n");
                host.pages.lock().unwrap().push(s);
                return;
            }
            let done = match path.as_str() {
                "/call" => Some(ai.call(body["method"].as_str().unwrap_or(""), body["args"].clone())),
                "/run" => Some(ai.run(body["id"].as_str().unwrap_or(""), body["action"].as_str().unwrap_or("open"), "").map(|o| json!(o))),
                _ => None,
            };
            if let Some(d) = done {
                let v = d.map_or_else(|e| json!({ "error": e }), |v| json!({ "value": v }));
                return answer(&mut s, "application/json", v.to_string().as_bytes());
            }
            let name = path.rsplit('/').next().unwrap_or("");
            let file = match (path.starts_with("/features/ai/"), name) {
                (_, "bridge.js" | "panel.html") => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples").join(name),
                (true, _) => ui.join(name),
                _ => app.join(name),
            };
            let kind = match file.extension().and_then(|e| e.to_str()) {
                Some("js") => "text/javascript",
                Some("css") => "text/css",
                _ => "text/html",
            };
            answer(&mut s, kind, &std::fs::read(file).unwrap_or_default());
        });
    }
}
