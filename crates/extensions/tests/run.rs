//! Runs real extensions, built by Raycast's own tool, in the engine. `NIWCAST_BUILT` names their folder.
use niwcast_extensions::{engine::*, node::*, permissions::Permission};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::{atomic::AtomicBool, mpsc::*, Arc, Mutex}, time::Duration};

/// What the network would have said.
fn page(url: &str) -> Result<Value, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let body = match url {
        "https://lucide.dev/api/icon-nodes" => json!({"anchor": [["path", {"d": "M12 22V8"}]], "bird": [["path", {"d": "M16 7h.01"}]]}).to_string(),
        "https://lucide.dev/api/tags" => json!({"anchor": ["ship"], "bird": ["fly"]}).to_string(),
        "https://lucide.dev/api/categories" => json!({"anchor": ["transportation"], "bird": ["animals"]}).to_string(),
        u if u.contains("hnrss.org") => "<?xml version=\"1.0\"?><rss version=\"2.0\"><channel><title>HN</title><item><title>A story from the test</title><link>https://example.com/a</link><guid>https://news.ycombinator.com/item?id=1</guid><pubDate>Tue, 29 Dec 2026 10:00:00 +0000</pubDate><description>Points: 12 # Comments: 3</description><comments>https://news.ycombinator.com/item?id=1</comments></item></channel></rss>".into(),
        _ => return Err(format!("no canned page for {url}")),
    };
    Ok(json!({"status":200,"statusText":"OK","headers":{"content-type": if url.contains("rss") {"application/rss+xml"} else {"application/json"}},"url":url,"bodyBase64":STANDARD.encode(body)}))
}

struct Yes;
impl Gate for Yes {
    fn need(&self, _: Permission, _: &str) -> Result<(), NodeError> { Ok(()) }
}
struct Probe { tx: Mutex<Sender<(String, String)>>, node: Node }
impl Probe { fn say(&self, a: &str, b: String) { let _ = self.tx.lock().unwrap().send((a.into(), b)); } }
impl EngineHost for Probe {
    fn log(&self, level: &str, message: &str) { self.say("log", format!("{level}: {message}")) }
    fn render(&self, tree: String) { self.say("render", tree) }
    fn failed(&self, message: String) { self.say("failed", message) }
    fn depth(&self, d: usize) { self.say("depth", d.to_string()) }
    fn invoke(&self, api: &str, method: &str, args: Vec<Value>, settle: Settle) {
        self.say("invoke", format!("{api}.{method} {}", json!(args)));
        settle.done(match (api, method) { ("fetch", _) => page(args[0]["url"].as_str().unwrap()), ("storage", "all") => Ok(json!({})), _ => Ok(Value::Null) });
    }
    fn invoke_sync(&self, api: &str, method: &str, args: Vec<Value>) -> Result<Value, NodeError> { self.node.perform(api, method, &args) }
    fn ended(&self) { self.say("ended", String::new()) }
}

fn built() -> Option<PathBuf> { std::env::var_os("NIWCAST_BUILT").map(PathBuf::from) }

fn start(name: &str, command: &str, mode: &'static str, arguments: Value, preferences: Value) -> Option<(Engine, Receiver<(String, String)>)> {
    let dir = built()?.join(name);
    let support = std::env::temp_dir().join(format!("niwcast-test-{name}"));
    std::fs::create_dir_all(&support).unwrap();
    let file = dir.join(format!("{command}.js"));
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let node = Node::new(Arc::new(Yes), Folders { installed: dir.clone(), support: support.clone() }, cancel.clone());
    // This one only knows macOS and Windows, and Windows paths can't be tested on Linux. Its Windows
    // half is therefore on the list of checks for the PC.
    let platform = if name.starts_with("visual-studio") { "darwin" } else { "linux" };
    let boot = json!({"node":{"platform":platform,"arch":"x64","release":"6","hostname":"pc","username":"u","shell":"/bin/sh","homedir":support,"tmpdir":support,"cwd":support,"totalmem":1,"uid":1,"gid":1,"euid":1,"egid":1,"groups":[1],"env":{"PATH":"/usr/bin:/bin","APPDATA":"C:\\Users\\u\\AppData\\Roaming","LOCALAPPDATA":"C:\\Users\\u\\AppData\\Local","USERPROFILE":"C:\\Users\\u"},"execPath":"/x/node"},"timeZone":"Europe/Lisbon"});
    let context = json!({"environment":{"extensionName":name,"commandName":command,"commandMode":mode,"assetsPath":dir.join("assets"),"supportPath":support,"isDevelopment":false,"raycastVersion":"2.0.3","textSize":"medium","appearance":"dark","launchType":"userInitiated","canAccess":false,"ownerOrAuthorName":"a"},"preferences":preferences,"caches":{},"formValues":{},"launchProps":{"launchType":"userInitiated","arguments":arguments}});
    let engine = Engine::start(Start { boot: boot.to_string(), code: std::fs::read_to_string(&file).unwrap(), file: file.to_string_lossy().into(), dir: dir.to_string_lossy().into(), mode, context: context.to_string() }, Arc::new(Probe { tx: Mutex::new(tx), node }), cancel).unwrap();
    Some((engine, rx))
}

/// Everything until `stop` says enough, or 8 quiet seconds.
fn collect(rx: &Receiver<(String, String)>, stop: impl Fn(&str, &str) -> bool) -> Vec<(String, String)> {
    let mut all = vec![];
    while let Ok(event) = rx.recv_timeout(Duration::from_secs(8)) {
        eprintln!("{}: {}", event.0, event.1.chars().take(400).collect::<String>());
        let done = stop(&event.0, &event.1);
        all.push(event);
        if done { break }
    }
    all
}

/// Runs a view until its tree holds `wanted`.
fn view_shows(name: &str, command: &str, preferences: Value, wanted: &[&str]) {
    if built().is_none() { return }
    let (engine, rx) = start(name, command, "view", json!({}), preferences).unwrap();
    let shown = |kind: &str, text: &str| kind == "render" && wanted.iter().all(|w| text.contains(w));
    let events = collect(&rx, |kind, text| kind == "failed" || kind == "ended" || shown(kind, text));
    assert!(events.last().is_some_and(|(k, t)| shown(k, t)), "{name}/{command} never showed {wanted:?}");
    engine.stop();
}

/// The same for a list that waits for its dropdown's first value, which the view sends.
fn list_shows(name: &str, command: &str, preferences: Value, wanted: &str) {
    if built().is_none() { return }
    let (engine, rx) = start(name, command, "view", json!({}), preferences).unwrap();
    let first = collect(&rx, |kind, _| kind == "render" || kind == "failed");
    let tree: Value = serde_json::from_str(&first.last().unwrap().1).unwrap();
    let dropdown = &tree["children"][0]["children"][0]["props"]["searchBarAccessory"]["props"];
    engine.dispatch(dropdown["onChange"]["$fn"].as_str().unwrap(), &json!([dropdown["defaultValue"]]));
    let shown = |kind: &str, text: &str| kind == "render" && text.contains(wanted);
    let events = collect(&rx, |kind, text| kind == "failed" || shown(kind, text));
    assert!(events.last().is_some_and(|(k, t)| shown(k, t)), "{name}/{command} never showed {wanted}");
    engine.stop();
}

/// Runs a command without a view until it ends, and returns the host calls it made.
fn background_calls(name: &str, command: &str, arguments: Value, preferences: Value) -> Vec<String> {
    let (_engine, rx) = start(name, command, "no-view", arguments, preferences).unwrap();
    let events = collect(&rx, |kind, _| kind == "ended");
    assert!(events.iter().all(|e| e.0 != "failed"), "{name}/{command} failed: {events:?}");
    assert_eq!(events.last().unwrap().0, "ended", "{name}/{command} never ended");
    events.into_iter().filter(|e| e.0 == "invoke").map(|e| e.1).collect()
}

#[test]
fn lucide_lists_icons() {
    view_shows("lucide-icons", "index", json!({"primaryAction":"copy-svg"}), &["Grid.Item", "anchor", "bird"]);
}
#[test]
fn hacker_news_lists_stories() {
    list_shows("hacker-news", "frontpage", json!({}), "A story from the test");
}
#[test]
fn password_generator_shows_its_form() {
    view_shows("password-generator", "generate-random-password", json!({}), &["Form"]);
}
#[test]
fn uuid_generator_shows_history() {
    view_shows("uuid-generator", "viewHistory", json!({}), &["List"]);
}
#[test]
fn vscode_lists_recent_projects() {
    if built().is_none() { return }
    // VS Code's own database, as it is on a Mac: this test runs the extension's Mac half.
    let home = std::env::temp_dir().join("niwcast-test-visual-studio-code-recent-projects");
    let (project, state) = (home.join("My Test Project"), home.join("Library/Application Support/Code/User/globalStorage"));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let _ = std::fs::remove_file(state.join("state.vscdb"));
    let db = rusqlite::Connection::open(state.join("state.vscdb")).unwrap();
    db.execute_batch("create table ItemTable (key text unique, value blob)").unwrap();
    let recent = json!({"entries":[{"folderUri": format!("file://{}", project.display()).replace(' ', "%20")}]}).to_string();
    db.execute("insert into ItemTable values ('history.recentlyOpenedPathsList', ?)", [recent]).unwrap();
    drop(db);
    list_shows("visual-studio-code-recent-projects", "index", json!({"build":"Code"}), "My Test Project");
}
#[test]
fn lorem_ipsum_copies_words() {
    if built().is_none() { return }
    let calls = background_calls("lorem-ipsum", "words", json!({"numberOfWords":"5"}), json!({"action":"clipboard"}));
    assert!(calls.iter().any(|c| c.starts_with("clipboard.copy") || c.starts_with("clipboard.paste")), "{calls:?}");
}
