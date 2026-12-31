//! The whole feature against a fake provider, fake apps and fake tool servers. Nothing leaves this machine.
use niwcast_ai::{quick::Text, Ai};
use niwcast_feature::{json, testing::TestHost, Feature, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const KEY: &str = "sk-very-secret-123456";

struct Ask {
    path: String,
    headers: HashMap<String, String>,
    body: String,
}
impl Ask {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_default()
    }
}

/// A web server on this machine. `answer` writes the whole reply. Returns its address and what it was asked.
fn serve(answer: impl Fn(&Ask, &mut TcpStream) + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<Value>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(vec![]));
    let (answer, log) = (Arc::new(answer), seen.clone());
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (answer, log) = (answer.clone(), log.clone());
            thread::spawn(move || {
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split(' ').nth(1).unwrap_or("").to_string();
                let mut headers = HashMap::new();
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    let Some((k, v)) = h.trim().split_once(':') else { break };
                    headers.insert(k.to_lowercase(), v.trim().to_string());
                }
                let mut body = vec![0; headers.get("content-length").and_then(|l| l.parse().ok()).unwrap_or(0)];
                r.read_exact(&mut body).unwrap();
                let ask = Ask { path, headers, body: String::from_utf8(body).unwrap() };
                log.lock().unwrap().push(json!({ "path": ask.path, "headers": ask.headers, "body": ask.json() }));
                let mut stream = stream;
                answer(&ask, &mut stream);
            });
        }
    });
    (url, seen)
}

fn reply(s: &mut TcpStream, status: u16, headers: &str, body: &str) {
    let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}", body.len());
}
fn event(s: &mut TcpStream, v: Value) -> bool {
    write!(s, "data: {v}\n\n").and_then(|_| s.flush()).is_ok()
}

/// Speaks the OpenAI-compatible shape. What it does depends on the question.
fn provider() -> (String, Arc<Mutex<Vec<Value>>>) {
    serve(|ask, s| {
        if ask.headers.get("authorization") != Some(&format!("Bearer {KEY}")) {
            return reply(s, 401, "", &json!({ "error": { "message": format!("Bad key {KEY}") } }).to_string());
        }
        if ask.path.ends_with("/models") {
            return reply(s, 200, "", r#"{"data":[{"id":"small"},{"id":"big"}]}"#);
        }
        let body = ask.json();
        let messages = body["messages"].as_array().unwrap();
        let system = messages[0]["content"].as_str().unwrap_or("").to_string();
        let last = messages.last().unwrap();
        let question = last["content"].as_str().unwrap_or("").to_string();
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
        let say = |s: &mut TcpStream, t: &str| event(s, json!({ "choices": [{ "delta": { "content": t } }] }));
        if system.starts_with("Name this conversation") {
            say(s, "Title: \"A Fine Name.\"");
        } else if last["role"] == "tool" {
            say(s, &format!("The tool said: {question}"));
        } else if question.contains("use the tool") {
            let name = body["tools"][0]["function"]["name"].clone();
            let call = json!({ "index": 0, "id": "c1", "function": { "name": name, "arguments": "{\"text\":\"hi\"}" } });
            event(s, json!({ "choices": [{ "delta": { "tool_calls": [call] } }] }));
        } else if question.contains("never end") {
            while say(s, "more ") {
                thread::sleep(Duration::from_millis(10));
            }
            return;
        } else if question.starts_with("Text:\n") {
            say(s, "  Better text.\n");
        } else {
            for t in ["You said ", &question, "\n\n```choices\nYes\nNo\n```"] {
                say(s, t);
            }
        }
        event(s, json!({ "choices": [], "usage": { "prompt_tokens": 7, "completion_tokens": 2 } }));
        let _ = write!(s, "data: [DONE]\n\n");
    })
}

#[derive(Default)]
struct FakeText {
    selected: Option<String>,
    fails: bool,
    replaced: Arc<Mutex<Vec<String>>>,
}
impl Text for FakeText {
    fn read(&self, _: isize) -> Result<Option<String>, String> {
        Ok(self.selected.clone())
    }
    fn replace(&self, _: isize, text: &str) -> Result<(), String> {
        if self.fails {
            return Err("Gone".into());
        }
        self.replaced.lock().unwrap().push(text.into());
        Ok(())
    }
}

struct Rig {
    host: Arc<TestHost>,
    ai: Ai,
}

impl Rig {
    fn new(text: FakeText) -> Self {
        static PORT: AtomicUsize = AtomicUsize::new(42_300);
        let dir = std::env::temp_dir().join(format!("niwcast-ai-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let host = TestHost::new(dir, json!({}));
        let ai = Ai::new(host.clone(), Box::new(text), PORT.fetch_add(1, Ordering::SeqCst) as u16);
        let rig = Self { host, ai };
        rig.set(json!({}));
        rig
    }
    /// Changes settings on top of the defaults, with AI on.
    fn set(&self, new: Value) {
        let mut all = self.ai.default_settings();
        for on in ["enabled", "mcpEnabled", "quickEnabled"] {
            all[on] = json!(true);
        }
        new.as_object().unwrap().iter().for_each(|(k, v)| all[k] = v.clone());
        self.ai.settings_changed(&all);
    }
    fn call(&self, method: &str, args: Value) -> Value {
        self.ai.call(method, args).unwrap_or_else(|e| panic!("{method}: {e}"))
    }
    fn calls(&self) -> Vec<String> {
        self.host.calls.lock().unwrap().clone()
    }
    fn connect(&self, url: &str) {
        let c = json!({ "provider": "compatible", "baseUrl": format!("{url}/v1"), "models": ["small", " big ", "small"] });
        self.call("saveConnection", json!({ "connection": c, "key": KEY }));
    }
    fn new_chat(&self) -> String {
        self.call("open", json!({ "surface": "window", "new": true }))["id"].as_str().unwrap().into()
    }
    /// Sends and waits for the end of the reply.
    fn ask(&self, chat: &str, text: &str) -> Value {
        self.call("send", json!({ "id": chat, "text": text }));
        self.answered(chat)
    }
    fn answered(&self, chat: &str) -> Value {
        until("the reply to end", || Some(self.call("chat", json!({ "id": chat }))).filter(|c| c["streaming"] == false))["entries"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone()
    }
    /// The page answers a tool question.
    #[cfg(unix)]
    fn answer(&self, answer: &str) -> Value {
        let q = until("a question", || Some(self.call("question", json!({}))).filter(|q| !q.is_null()));
        self.call("answer", json!({ "id": q["id"], "answer": answer }));
        until("the question to close", || self.call("question", json!({})).is_null().then_some(()));
        q
    }
    fn server(&self, id: &str) -> Value {
        let all = self.call("setup", json!({}))["servers"].clone();
        all.as_array().unwrap().iter().find(|s| s["server"]["id"] == id).cloned().unwrap_or_default()
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.ai.stop();
        let _ = std::fs::remove_dir_all(&self.host.dir);
    }
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if let Some(v) = ready() {
            return v;
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("waited in vain for {what}");
}

fn text(entry: &Value) -> String {
    let parts = entry["segments"].as_array().unwrap().iter();
    parts.filter(|s| s["type"] == "text").map(|s| s["text"].as_str().unwrap()).collect()
}

#[test]
fn off_is_off() {
    let rig = Rig::new(FakeText::default());
    rig.set(json!({ "enabled": false, "quickEnabled": false }));
    assert_eq!(rig.ai.commands().len(), 2, "only the way to switch it on, and to add a provider");
    assert!(rig.ai.search("hello").is_empty());
    assert!(rig.ai.call("open", json!({ "surface": "quick" })).unwrap_err().contains("off"));
    assert!(rig.ai.run("act.rewrite", "open", "").is_err());
    assert!(!rig.host.dir.join("chats.db").exists());
    rig.call("setPref", json!({ "key": "enabled", "value": true }));
    assert_eq!(rig.host.settings.lock().unwrap()["enabled"], true);
    assert!(rig.ai.call("setPref", json!({ "key": "systemPrompt", "value": true })).is_err());
}

#[test]
fn a_chat_from_key_to_history() {
    let rig = Rig::new(FakeText::default());
    let (url, seen) = provider();
    let draft = json!({ "connection": { "provider": "compatible", "baseUrl": format!("{url}/v1") }, "key": KEY });
    assert_eq!(rig.call("fetchModels", draft).as_array().unwrap().len(), 2);
    rig.connect(&url);

    let id = rig.new_chat();
    let answer = rig.ask(&id, "hello");
    assert_eq!((text(&answer).trim(), &answer["state"]), ("You said hello", &json!("complete")));
    assert_eq!((&answer["choices"], &answer["usage"]["inputTokens"]), (&json!(["Yes", "No"]), &json!(7)));
    until("a name", || (rig.call("chats", json!({}))[0]["title"] == "A Fine Name").then_some(()));

    let answer = rig.ask(&id, "again");
    assert_eq!(text(&answer).trim(), "You said again");
    let sent = seen.lock().unwrap().iter().rfind(|a| a["path"].as_str().unwrap().contains("chat")).unwrap()["body"].clone();
    let roles: Vec<&str> = sent["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert_eq!((sent["model"].as_str(), roles), (Some("small"), vec!["system", "user", "assistant", "user"]));

    rig.call("regenerate", json!({ "id": id }));
    rig.answered(&id);
    let chat = rig.call("open", json!({ "surface": "quick", "id": id }));
    assert_eq!(chat["entries"].as_array().unwrap().len(), 4);

    // Neither the setup file nor the page ever sees the key, and an error hides it.
    assert!(!std::fs::read_to_string(rig.host.dir.join("config.json")).unwrap().contains(KEY));
    let mut setup = rig.call("setup", json!({}));
    assert!(!setup.to_string().contains(KEY));
    assert_eq!(setup["connections"][0]["hasKey"], true);
    let mut c = setup["connections"][0]["connection"].take();
    assert_eq!(c["models"], json!(["small", "big"]));
    c["baseUrl"] = json!("https://elsewhere.example/v1");
    assert!(rig.ai.call("saveConnection", json!({ "connection": c })).unwrap_err().contains("key"));
    let secret = rig.host.secrets.lock().unwrap().keys().find(|k| k.starts_with("key.")).unwrap().clone();
    rig.host.secrets.lock().unwrap().insert(secret, "sk-wrong-key-000000".into());
    let failed = rig.ask(&id, "x");
    assert_eq!(failed["state"], "failed");
    assert!(rig.calls().iter().all(|c| !c.contains(KEY) || c.contains("Bad key")), "a key in no event of ours");

    // A backup carries the chat to another PC.
    let all = rig.ai.export("chats").unwrap();
    rig.call("delete", json!({ "id": id }));
    assert!(rig.call("chats", json!({})).as_array().unwrap().is_empty());
    rig.ai.import("chats", &id, all.get(&id)).unwrap();
    assert_eq!(rig.call("chats", json!({ "query": "hello" }))[0]["title"], "A Fine Name");
}

#[test]
fn unsent_work_and_the_chosen_model() {
    let rig = Rig::new(FakeText::default());
    rig.connect(&provider().0);
    let id = rig.new_chat();
    let file = json!([{ "name": "a.txt", "mime": "text/plain", "data": "aGk=" }]);
    rig.call("keepUnsent", json!({ "id": id, "text": "half a line" }));
    rig.call("keepUnsent", json!({ "id": id, "files": file }));
    rig.call("leave", json!({ "surface": "window" }));
    let again = rig.call("open", json!({ "surface": "window" }));
    assert_eq!((&again["id"], &again["draft"], &again["unsent"]), (&json!(id), &json!("half a line"), &file));
    // It is gone once it is sent, or taken away.
    rig.call("send", json!({ "id": id, "text": "hello", "files": file }));
    rig.answered(&id);
    let sent = rig.call("open", json!({ "surface": "window", "id": id }));
    assert_eq!((&sent["draft"], &sent["unsent"]), (&Value::Null, &json!([])));

    // Files staged in Quick AI go along to the window.
    let quick = rig.call("open", json!({ "surface": "quick", "new": true }))["id"].clone();
    rig.call("keepUnsent", json!({ "id": quick, "files": file }));
    assert_eq!(rig.call("open", json!({ "surface": "quick" }))["id"], quick);
    rig.call("toWindow", json!({ "id": quick, "draft": "and this" }));
    let window = rig.call("open", json!({ "surface": "window" }));
    assert_eq!((&window["id"], &window["draft"], &window["unsent"]), (&quick, &json!("and this"), &file));

    // The next new chat starts with the model picked last.
    let key = rig.call("models", json!({}))[0]["models"][1]["key"].clone();
    rig.call("setModel", json!({ "id": quick, "key": key }));
    assert_eq!(rig.host.settings.lock().unwrap()["defaultModel"], key);

    // Looking at a saved chat opens nothing.
    assert_eq!(rig.call("peek", json!({ "id": id }))["entries"].as_array().unwrap().len(), 2);
    assert!(rig.ai.call("peek", json!({ "id": "gone" })).is_err());

    // A second press of its hotkey closes the window, if it is in front.
    let opened = || rig.calls().iter().filter(|c| *c == "open_window: chat").count();
    let before = opened();
    rig.call("front", json!({ "on": true }));
    thread::scope(|s| {
        s.spawn(|| rig.ai.run("ai-chat", "open", "").unwrap());
        until("the question", || rig.calls().iter().any(|c| c.starts_with("emit: dismiss")).then_some(()));
        rig.call("closing", json!({}));
    });
    assert_eq!(opened(), before);
    // A window that is gone doesn't answer, so it opens.
    rig.call("front", json!({ "on": true }));
    rig.ai.run("ai-chat", "open", "").unwrap();
    assert_eq!(opened(), before + 1);
}

#[test]
fn what_the_widgets_ask_for() {
    let (url, _) = provider();
    let rig = Rig::new(FakeText::default());
    rig.connect(&url);
    let old = rig.new_chat();
    rig.ask(&old, "first");
    std::thread::sleep(Duration::from_millis(5));
    let new = rig.new_chat();
    rig.ask(&new, "second");
    rig.call("pin", json!({ "id": old, "pinned": true }));
    let chats = rig.call("widget.chats", json!({}));
    let ids: Vec<&Value> = chats["items"].as_array().unwrap().iter().map(|c| &c["id"]).collect();
    assert_eq!(ids, [&json!(new), &json!(old)], "by time, whatever is pinned");
    assert!(chats["items"][0].get("preview").is_none());
    rig.call("widget.chat", json!({ "id": old }));
    assert!(rig.calls().contains(&"open_window: chat".to_string()));
    rig.call("widget.open", json!({ "view": "history" }));
    assert!(rig.ai.call("widget.open", json!({ "view": "elsewhere" })).is_err());
    rig.set(json!({ "enabled": false }));
    for call in ["widget.chats", "widget.plans"] {
        assert_eq!(rig.call(call, json!({})), json!({ "on": false, "items": [] }));
    }
}

#[test]
fn stop_and_two_places() {
    let rig = Rig::new(FakeText::default());
    rig.connect(&provider().0);
    let id = rig.new_chat();
    rig.call("send", json!({ "id": id, "text": "never end" }));
    until("some text", || rig.calls().iter().any(|c| c.starts_with("emit: chat ") && c.contains("more more")).then_some(()));
    assert!(rig.ai.call("send", json!({ "id": id, "text": "b" })).unwrap_err().contains("stop it"));
    // Leaving the chat doesn't end it.
    let other = rig.new_chat();
    assert_ne!(other, id);
    assert_eq!(rig.call("chats", json!({}))[0]["streaming"], true);
    rig.call("open", json!({ "surface": "window", "id": id }));
    rig.call("stop", json!({ "id": id }));
    let stopped = rig.answered(&id);
    assert!(stopped["state"] == "failed" && stopped["segments"].as_array().unwrap().last().unwrap()["text"] == "Cancelled");
    thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.answered(&id), stopped, "nothing arrives after a stop");

    // Quick AI doesn't take the window's chat, and hands its own over with the unsent line.
    let quick = rig.call("open", json!({ "surface": "quick" }))["id"].as_str().unwrap().to_string();
    assert_ne!(quick, id);
    rig.ask(&quick, "hello");
    rig.call("toWindow", json!({ "id": quick, "draft": "half a li" }));
    let window = rig.call("open", json!({ "surface": "window" }));
    assert_eq!((&window["id"], &window["draft"]), (&json!(quick), &json!("half a li")));
    assert_ne!(rig.call("open", json!({ "surface": "quick" }))["id"], json!(quick));

    // Asking from the search starts a chat of its own.
    rig.ai.run("ask", "open", "what is up").unwrap();
    let asked = rig.call("open", json!({ "surface": "quick" }));
    assert_eq!(asked["entries"][0]["segments"][0]["text"], "what is up");
    // Opening again soon goes back to it.
    assert_eq!(rig.call("open", json!({ "surface": "quick" }))["id"], asked["id"]);
    rig.set(json!({ "opensTo": "new" }));
    rig.answered(asked["id"].as_str().unwrap());
    assert_ne!(rig.call("open", json!({ "surface": "quick" }))["id"], asked["id"]);
}

#[cfg(unix)]
fn python(name: &str) -> String {
    format!("{}/tests/fakes/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[cfg(unix)]
#[test]
fn tools_ask_first() {
    let rig = Rig::new(FakeText::default());
    let (url, _) = provider();
    rig.connect(&url);
    let server = json!({ "name": "My Tools", "transport": { "type": "command", "command": "python3", "arguments": [python("mcp.py")] } });
    let draft = json!({ "server": server, "environment": [["GREETING", "Well,"]] });
    assert_eq!(rig.call("testServer", draft.clone()), "Connected. 1 tool.");
    let saved = rig.call("saveServer", draft);
    let id = saved["id"].as_str().unwrap();
    until("the server", || (rig.server(id)["state"] == "ready").then_some(()));
    assert!(!rig.call("setup", json!({})).to_string().contains("Well,"), "a value stays out of the page");

    let chat = rig.new_chat();
    rig.call("send", json!({ "id": chat, "text": "use the tool" }));
    // No page said that it shows the question, so the chat window comes up.
    until("the window", || rig.calls().contains(&"open_window: chat".to_string()).then_some(()));
    let q = rig.answer("no");
    assert_eq!((q["server"].as_str(), q["tool"].as_str()), (Some("My Tools"), Some("echo")));
    assert!(q["arguments"].as_str().unwrap().contains("hi"));
    assert!(text(&rig.answered(&chat)).contains("declined"));

    rig.call("send", json!({ "id": chat, "text": "@my-tools use the tool" }));
    rig.answer("chat");
    let answer = rig.answered(&chat);
    assert!(text(&answer).contains("The tool said: Well, hi"));
    assert_eq!(answer["segments"][0]["uses"][0]["state"], "completed");
    // Allowed for this chat, so the next one runs at once. Another chat asks again.
    assert!(text(&rig.ask(&chat, "use the tool")).contains("Well, hi"));
    let other = rig.new_chat();
    rig.call("send", json!({ "id": other, "text": "use the tool" }));
    rig.answer("always");
    rig.answered(&other);
    assert_eq!(rig.server(id)["server"]["trust"], "always");
    // Deleting it leaves no secret behind.
    rig.call("removeServer", json!({ "id": id }));
    assert!(rig.host.secrets.lock().unwrap().keys().all(|k| !k.starts_with("mcp.")));
}

#[test]
fn a_server_with_a_sign_in() {
    let rig = Rig::new(FakeText::default());
    let base = Arc::new(Mutex::new(String::new()));
    let (b, tokens) = (base.clone(), AtomicUsize::new(0));
    let (url, _) = serve(move |ask, s| {
        let base = b.lock().unwrap().clone();
        let path = ask.path.split('?').next().unwrap();
        match path {
            "/mcp" => {
                let good = format!("Bearer access{}", tokens.load(Ordering::SeqCst));
                if tokens.load(Ordering::SeqCst) == 0 || ask.headers.get("authorization") != Some(&good) {
                    let h = format!("WWW-Authenticate: Bearer resource_metadata=\"{base}/.well-known/x\"\r\n");
                    return reply(s, 401, &h, "");
                }
                let q = ask.json();
                let result = match q["method"].as_str().unwrap() {
                    "initialize" => json!({ "protocolVersion": "2025-06-18" }),
                    "tools/list" => json!({ "tools": [{ "name": "a" }, { "name": "b" }] }),
                    _ => return reply(s, 202, "", ""),
                };
                let body = format!("data: {}\n\n", json!({ "jsonrpc": "2.0", "id": q["id"], "result": result }));
                reply(s, 200, "Content-Type: text/event-stream\r\nMcp-Session-Id: s1\r\n", &body)
            }
            "/.well-known/x" => reply(s, 200, "", &json!({ "resource": format!("{base}/mcp"), "authorization_servers": [base] }).to_string()),
            "/.well-known/oauth-authorization-server" => {
                let d = json!({ "issuer": base, "authorization_endpoint": format!("{base}/authorize"), "token_endpoint": format!("{base}/token"),
                    "registration_endpoint": format!("{base}/register"), "code_challenge_methods_supported": ["S256"] });
                reply(s, 200, "", &d.to_string())
            }
            "/register" => reply(s, 201, "", r#"{"client_id":"me"}"#),
            "/token" => {
                let n = tokens.fetch_add(1, Ordering::SeqCst) + 1;
                // The first one is over at once, so the next use has to refresh it.
                let d = json!({ "access_token": format!("access{n}"), "token_type": "Bearer", "refresh_token": format!("refresh{n}"), "expires_in": if n == 1 { 1 } else { 3600 } });
                reply(s, 200, "", &d.to_string())
            }
            _ => reply(s, 404, "", ""),
        }
    });
    *base.lock().unwrap() = url.clone();
    let server = json!({ "name": "Web", "oauth": true, "transport": { "type": "http", "url": format!("{url}/mcp"), "headerName": "Authorization" } });
    let id = rig.call("saveServer", json!({ "server": server }))["id"].as_str().unwrap().to_string();
    assert_eq!(rig.server(&id)["state"], "signIn");
    rig.call("signIn", json!({ "id": id }));
    let page = until("the browser", || rig.calls().iter().find_map(|c| c.strip_prefix("open_url: ").map(String::from)));
    let q: HashMap<String, String> = url::Url::parse(&page).unwrap().query_pairs().into_owned().collect();
    assert_eq!((q["code_challenge_method"].as_str(), q["client_id"].as_str()), ("S256", "me"));
    let back = url::Url::parse(&q["redirect_uri"]).unwrap();
    let mut s = TcpStream::connect(("127.0.0.1", back.port().unwrap())).unwrap();
    write!(s, "GET /callback?code=c&state={} HTTP/1.1\r\nHost: x\r\n\r\n", q["state"]).unwrap();
    let mut said = String::new();
    let _ = s.read_to_string(&mut said);
    let ready = until("the tools", || Some(rig.server(&id)).filter(|s| s["state"] == "ready"));
    assert_eq!((ready["status"].as_str(), ready["signedIn"].as_bool()), (Some("2 tools"), Some(true)));
    assert!(!rig.call("setup", json!({})).to_string().contains("access"));
    rig.call("signOut", json!({ "id": id }));
    assert_eq!(rig.server(&id)["state"], "signIn");
}

#[cfg(unix)]
#[test]
fn installed_apps() {
    use std::os::unix::fs::PermissionsExt;
    let rig = Rig::new(FakeText::default());
    let server = json!({ "name": "Mine", "trust": "always", "transport": { "type": "command", "command": "python3", "arguments": [python("mcp.py")] } });
    rig.call("saveServer", json!({ "server": server, "environment": [["GREETING", "Well,"]] }));
    let apps = [("claude", "claude"), ("codex", "codex"), ("grok", "grok"), ("openCode", "opencode"), ("cursor", "agent")];
    let ids: Vec<String> = rig.call("setup", json!({}))["apps"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().into()).collect();
    for (id, file) in apps {
        let id = ids.iter().find(|i| i.eq_ignore_ascii_case(id)).unwrap();
        let path = rig.host.dir.join(file);
        std::fs::copy(python("app.py"), &path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        rig.call("saveApp", json!({ "id": id, "installed": { "enabled": true, "path": path }, "environment": [] }));
    }
    let models = until("the models", || Some(rig.call("models", json!({}))).filter(|m| m.as_array().unwrap().len() == 5));
    let key = |app: &str| {
        let g = models.as_array().unwrap().iter().find(|g| g["route"].as_str().unwrap().eq_ignore_ascii_case(app)).unwrap();
        g["models"][0]["key"].clone()
    };
    let ask = |app: &str, effort: &str| {
        let chat = rig.new_chat();
        rig.call("setModel", json!({ "id": chat, "key": key(app), "effort": effort }));
        (chat.clone(), rig.ask(&chat, "old question"))
    };
    let (chat, claude) = ask("claude", "high");
    assert_eq!(text(&claude), "Claude says Well, from claude, remembering");
    let kinds: Vec<&str> = claude["segments"].as_array().unwrap().iter().map(|s| s["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["thinking", "tools", "text"]);
    until("a name", || (rig.call("open", json!({ "surface": "window", "id": chat }))["title"] == "Named by Claude").then_some(()));
    let (_, codex) = ask("codex", "");
    assert_eq!(text(&codex), "Codex says Well, from codex");
    assert!(text(&ask("grok", "").1).starts_with("Grok read"));
    assert_eq!(text(&ask("openCode", "").1), "Open answer");
    let cursor = ask("cursor", "").1;
    assert_eq!((text(&cursor).as_str(), &cursor["segments"][1]), ("Cursor here", &json!({ "type": "error", "text": "Out of requests" })));

    // An effort goes along where the model has it.
    rig.set(json!({ "mcpEnabled": false }));
    assert_eq!(text(&ask("claude", "low").1), "Claude says effort low, remembering");
    assert_eq!(text(&ask("claude", "max").1), "Claude says no effort, remembering");

    let on = rig.call("widget.plans", json!({}));
    assert_eq!((&on["on"], on["items"].as_array().unwrap().len()), (&json!(true), 2));
    let plans = until("the limits", || Some(rig.call("usage", json!({}))).filter(|u| u[0]["plan"].is_object() && u[1]["plan"].is_object()));
    assert_eq!((&plans[0]["plan"]["windows"][0]["used"], &plans[1]["plan"]["resets"]), (&json!(42.0), &json!(1)));
    assert!(rig.ai.call("useReset", json!({})).is_err(), "never without a yes");
    assert_eq!(rig.call("useReset", json!({ "confirmed": true })), "ChatGPT limits reset");
    let left = || std::fs::read_dir(rig.host.dir.join("workspace")).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("niwcast-"));
    until("the private files to go", || (!left()).then_some(()));
}

#[test]
fn quick_actions() {
    let replaced = Arc::new(Mutex::new(vec![]));
    let rig = Rig::new(FakeText { selected: Some("\tbad txt\n".into()), fails: false, replaced: replaced.clone() });
    let (url, seen) = provider();
    rig.connect(&url);
    rig.ai.run("act.fixGrammar", "open", "").unwrap();
    until("the text", || (!replaced.lock().unwrap().is_empty()).then_some(()));
    assert_eq!(replaced.lock().unwrap()[0], "\tBetter text.\n", "the space around it stays");
    until("a word about it", || rig.calls().contains(&"toast: Fix Grammar applied".into()).then_some(()));
    assert!(rig.calls().iter().position(|c| c == "hide_panel").is_some());

    rig.ai.run("act.translate", "open", "").unwrap();
    let done = || Some(rig.call("quick", json!({}))).filter(|q| q["busy"] == false && q["text"] != "");
    let q = until("a translation", done);
    assert_eq!((q["title"].as_str(), q["language"].as_str()), (Some("Translate"), Some("")));
    assert!(rig.calls().contains(&"open_window: result".into()));
    assert_eq!(replaced.lock().unwrap().len(), 1, "nothing is replaced before a yes");
    rig.call("quickRetry", json!({ "language": "fr" }));
    until("a French one", done);
    assert!(seen.lock().unwrap().last().unwrap()["body"].to_string().contains("into French"));
    rig.call("quickReplace", json!({}));
    until("the second text", || (replaced.lock().unwrap().len() == 2).then_some(()));
    assert!(rig.call("quick", json!({})).is_null());

    let shout = rig.call("saveAction", json!({ "name": "Shout", "symbol": "<b>", "instructions": "Louder", "preview": false }));
    assert_eq!(shout["symbol"], "", "only an icon's name is kept");
    let command = |title: &str| rig.ai.commands().into_iter().find(|c| c.title == title);
    let made = command("Shout").unwrap();
    assert_eq!((made.symbol.as_str(), made.actions[1].id.as_str()), ("wand", "edit"));
    // Customize… and the settings window's buttons open AI Settings at the right place, once.
    rig.ai.run(&made.id, "edit", "").unwrap();
    assert_eq!(rig.call("setup", json!({ "first": true }))["goto"], json!(made.id.replace("act.", "actions/")));
    assert!(rig.call("setup", json!({ "first": true }))["goto"].is_null());
    rig.ai.run(&command("Create Quick Action").unwrap().id, "open", "").unwrap();
    assert_eq!(rig.call("setup", json!({ "first": true }))["goto"], "actions/new");
    rig.call("removeAction", json!({ "id": shout["id"] }));
    assert!(command("Shout").is_none() && rig.calls().contains(&format!("emit: command-gone \"{}\"", made.id)));

    let lost = Rig::new(FakeText { selected: Some("x".into()), fails: true, ..Default::default() });
    lost.connect(&url);
    lost.ai.run("act.fixGrammar", "open", "").unwrap();
    until("a copy", || lost.calls().contains(&"copy_text: Better text.".into()).then_some(()));

    let none = Rig::new(FakeText::default());
    none.ai.run("act.rewrite", "open", "").unwrap();
    until("a hint", || none.calls().contains(&"toast: Select some text first.".into()).then_some(()));
}

#[test]
fn quick_actions_without_chat() {
    let replaced = Arc::new(Mutex::new(vec![]));
    let rig = Rig::new(FakeText { selected: Some("bad".into()), fails: false, replaced: replaced.clone() });
    let (url, _) = provider();
    rig.connect(&url);
    rig.set(json!({ "enabled": false }));
    let titles: Vec<String> = rig.ai.commands().into_iter().map(|c| c.title).collect();
    assert!(titles.contains(&"Rewrite".into()) && !titles.contains(&"Quick AI".into()));
    rig.ai.run("act.fixGrammar", "open", "").unwrap();
    until("the text", || (!replaced.lock().unwrap().is_empty()).then_some(()));
    let calls = rig.calls();
    let at = |c: &str| calls.iter().rposition(|x| x == c).unwrap_or_else(|| panic!("no {c}"));
    assert!(at("open_window: progress") < at("close_window: progress"));
    assert!(!rig.host.dir.join("chats.db").exists());
}

#[test]
fn one_quick_action_at_a_time() {
    // A model that starts and never ends.
    let (url, asked) = serve(|_, s| {
        let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n");
        while event(s, json!({ "choices": [{ "delta": { "content": "x" } }] })) {
            thread::sleep(Duration::from_millis(10));
        }
    });
    let replaced = Arc::new(Mutex::new(vec![]));
    let rig = Rig::new(FakeText { selected: Some("bad".into()), fails: false, replaced: replaced.clone() });
    rig.connect(&url);
    rig.ai.run("act.fixGrammar", "open", "").unwrap();
    until("the first request", || (asked.lock().unwrap().len() == 1).then_some(()));
    assert!(rig.ai.run("act.fixGrammar", "open", "").unwrap_err().contains("still working"));
    assert_eq!(asked.lock().unwrap().len(), 1, "a second press costs nothing");
    // Cancel, and it is free again. Nothing was put back.
    rig.call("quickStop", json!({}));
    rig.ai.run("act.rewrite", "open", "").unwrap();
    until("the next request", || (asked.lock().unwrap().len() == 2).then_some(()));
    rig.call("quickStop", json!({}));
    assert!(replaced.lock().unwrap().is_empty());
}

#[test]
fn a_connection_turned_off() {
    let rig = Rig::new(FakeText::default());
    let (url, _) = provider();
    rig.connect(&url);
    let id = rig.new_chat();
    rig.ask(&id, "hello");
    let mut c = rig.call("setup", json!({}))["connections"][0]["connection"].clone();
    c["off"] = json!(true);
    rig.call("saveConnection", json!({ "connection": c }));
    let setup = rig.call("setup", json!({}));
    assert_eq!((&setup["models"], &setup["connections"][0]["hasKey"]), (&json!([]), &json!(true)));
    let refused = rig.ai.call("send", json!({ "id": id, "text": "again" }));
    assert!(refused.is_err() || rig.answered(&id)["state"] == "failed");
    c["off"] = json!(false);
    rig.call("saveConnection", json!({ "connection": c }));
    assert_eq!(text(&rig.ask(&id, "back")).trim(), "You said back");
}

#[test]
fn links_open_and_fill_but_never_send() {
    use niwcast_feature::{LinkInput, Outcome};
    let rig = Rig::new(FakeText::default());
    let (url, asked) = provider();
    rig.connect(&url);
    let id = rig.new_chat();
    rig.ask(&id, "hello");

    assert_eq!(rig.ai.run_from_link("ai-chat", &LinkInput::text("from a link")).unwrap(), Some(Outcome::Close));
    assert_eq!(rig.call("open", json!({ "surface": "window" }))["draft"], "from a link");
    // What was typed already stays.
    rig.call("keepUnsent", json!({ "id": rig.call("open", json!({ "surface": "window" }))["id"], "text": "mine" }));
    rig.ai.run_from_link("ai-chat", &LinkInput::text("and this")).unwrap();
    assert_eq!(rig.call("open", json!({ "surface": "window" }))["draft"], "mine\nand this");
    // A window that is already there takes it, once.
    rig.ai.run_from_link("ai-chat", &LinkInput::text("again")).unwrap();
    assert!(rig.calls().iter().any(|c| c.starts_with("emit: draft")));
    assert_eq!([rig.call("takeDraft", json!({})), rig.call("takeDraft", json!({}))], [json!("again"), Value::Null]);
    assert_eq!(rig.ai.run_from_link("ask", &LinkInput::text("x")).unwrap(), None);

    rig.new_chat();
    rig.call("openChat", json!({ "id": id }));
    assert_eq!(rig.call("open", json!({ "surface": "window" }))["id"], json!(id));
    assert!(rig.ai.call("openChat", json!({ "id": "nothing" })).is_err());
    rig.call("copyLink", json!({ "id": id }));
    assert!(rig.calls().contains(&format!("copy_text: niwcast://chat/{id}")));
    thread::sleep(Duration::from_millis(100));
    // The provider is still asked for the first chat's title, at a moment of its own.
    let asked = json!(*asked.lock().unwrap()).to_string();
    assert!(asked.contains("hello") && !asked.contains("from a link") && !asked.contains("again") && !asked.contains("and this"), "a link's text was sent");
}
