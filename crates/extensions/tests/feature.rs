//! The whole feature through the interface the app uses, with the small extension in `tests/probe`.
use niwcast_extensions::create;
use niwcast_feature::{json, testing::TestHost, Feature, HostRef, Outcome, Value, Values};
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

struct Bench { host: Arc<TestHost>, feature: Box<dyn Feature>, dir: PathBuf }

impl Bench {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("niwcast-extensions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let host = TestHost::new(&dir, json!({ "enabled": true, "packageManager": "automatic", "searchPaths": "" }));
        let feature = create(host.clone() as HostRef).unwrap();
        feature.settings_changed(&host.settings.lock().unwrap().clone());
        Self { host, feature, dir }
    }
    /// With the probe installed and its token filled in.
    fn ready(name: &str) -> Self {
        let bench = Self::new(name);
        bench.call("install", json!({ "kind": "folder", "value": Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe") }));
        bench.until("the install", |b| b.said("\"done\":true"));
        assert!(!b_error(&bench), "{:?}", bench.host.calls.lock().unwrap());
        bench.call("setPreference", json!({ "name": "probe", "scope": "", "key": "token", "value": "abcd" }));
        bench
    }
    fn call(&self, method: &str, args: Value) -> Value { self.feature.call(method, args).unwrap_or_else(|e| panic!("{method}: {e}")) }
    fn said(&self, text: &str) -> bool { self.host.calls.lock().unwrap().iter().any(|c| c.contains(text)) }
    fn until<T>(&self, what: &str, mut found: impl FnMut(&Self) -> T) -> T where T: Truth {
        let end = Instant::now() + Duration::from_secs(25);
        loop {
            let value = found(self);
            if value.holds() { return value }
            assert!(Instant::now() < end, "waited too long for {what}: {:#}", self.call("state", json!({})));
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn running(&self) -> Value { self.call("state", json!({}))["running"].clone() }
    fn run(&self, command: &str) -> Value {
        assert_eq!(self.feature.run(&format!("cmd.probe.{command}"), "open", "").unwrap(), Outcome::View("command".into()));
        self.running()
    }
    fn tree(&self) -> String {
        let session = self.running()["session"].clone();
        self.feature.call("tree", json!({ "session": session })).map(|t| t.to_string()).unwrap_or_default()
    }
    /// Answers every question the same way until the command is over.
    fn finish(&self, yes: bool) -> Value {
        self.until("the end", |b| {
            let state = b.running();
            if state["dialog"].is_object() { b.call("answer", json!({ "session": state["session"], "id": state["dialog"]["id"], "yes": yes })); }
            state["ended"] == true
        });
        self.running()
    }
    fn stored(&self, section: &str) -> Value {
        let file = std::fs::read(self.dir.join("data/probe.json")).unwrap();
        serde_json::from_slice::<Value>(&file).unwrap()[section].clone()
    }
}
fn b_error(b: &Bench) -> bool { b.said("\"error\":") }
trait Truth { fn holds(&self) -> bool; }
impl Truth for bool { fn holds(&self) -> bool { *self } }

impl Drop for Bench {
    fn drop(&mut self) {
        self.feature.stop();
        std::thread::sleep(Duration::from_millis(50));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_view_draws_acts_and_remembers() {
    let b = Bench::ready("view");
    assert!(b.feature.commands().iter().any(|c| c.id == "cmd.probe.list" && c.title == "Probe List"));
    assert!(b.feature.commands().iter().any(|c| c.id == "cmd.probe.bar"), "a menu bar command opens as a list");
    let session = b.run("list")["session"].clone();
    b.until("the list", |b| b.tree().contains("count 0") && b.tree().contains("saved nothing, token 4"));
    let tree: Value = serde_json::from_str(&b.tree()).unwrap();
    let action = &tree["children"][0]["children"][0]["children"][0]["props"]["actions"]["children"][0]["props"]["onAction"]["$fn"];
    b.call("dispatch", json!({ "session": session, "handler": action, "args": [] }));
    b.until("the question", |b| b.running()["dialog"]["title"] == "Add one?");
    b.call("answer", json!({ "session": session, "id": b.running()["dialog"]["id"], "yes": true }));
    b.until("the new count", |b| b.tree().contains("count 1") && b.running()["toasts"][0]["title"] == "Added");
    let icon = b.call("image", json!({ "session": session, "source": "icon.svg" }));
    assert!(icon.as_str().unwrap().starts_with("data:image/svg+xml;base64,"));
    assert_eq!(b.call("image", json!({ "session": session, "source": "https://example.com/a.png" })), Value::Null, "pictures from the web need permission");
    b.call("leave", json!({ "session": session }));
    b.run("list");
    b.until("the saved value", |b| b.tree().contains("saved yes"));
    // The password is with the app's secrets and nowhere in the files.
    assert_eq!(b.host.secrets.lock().unwrap()["preference.probe.token"], "abcd");
    assert!(!std::fs::read_to_string(b.dir.join("data/probe.json")).unwrap().contains("abcd"));
}

#[test]
fn asks_for_what_is_missing_first() {
    let b = Bench::ready("setup");
    b.call("setPreference", json!({ "name": "probe", "scope": "", "key": "token", "value": "" }));
    // The fields beside the search box ask for arguments, also after a hotkey. The form asks for the rest.
    let command = b.feature.commands().into_iter().find(|c| c.id == "cmd.probe.greet").unwrap();
    assert_eq!((command.inputs[0].id.as_str(), command.inputs[0].label.as_str(), command.inputs[0].is_optional), ("who", "Who", false));
    let ask = b.feature.run("cmd.probe.greet", "open", "").unwrap();
    assert_eq!(ask, Outcome::Ask { id: "cmd.probe.greet".into(), values: Values::new() });
    assert!(b.feature.run_with("cmd.probe.greet", "open", "", &Values::new()).unwrap_err().contains("required"));
    let values = Values::from([("who".into(), "Ada".into()), ("other".into(), "x".into())]);
    assert_eq!(b.feature.run_with("cmd.probe.greet", "open", "", &values).unwrap(), Outcome::View("command".into()));
    let state = b.call("state", json!({}));
    assert_eq!((&state["phase"], &state["preferences"][0]["name"]), (&json!("setup"), &json!("token")));
    b.call("submit", json!({ "preferences": { "token": "t" }, "arguments": { "who": "Ada" } }));
    assert_eq!(b.finish(false)["error"], Value::Null);
    b.until("the message", |b| b.said("toast: Hello Ada"));
    let greet = b.feature.commands().into_iter().find(|c| c.id == "cmd.probe.greet").unwrap();
    assert_eq!(greet.subtitle, "userInitiated Ada");
    // Having been run once, it now refreshes by itself.
    b.until("its schedule", |b| b.stored("refresh")["greet"]["on"] == true);
    b.call("refreshNow", json!({ "name": "probe", "command": "greet" }));
    b.until("the refresh", |b| b.feature.commands().iter().any(|c| c.subtitle.starts_with("background")));
}

#[test]
fn reaches_nothing_without_permission() {
    let b = Bench::ready("refused");
    std::fs::write(b.dir.join("outside.txt"), "private").unwrap();
    #[cfg(unix)]
    {
        std::fs::create_dir_all(b.dir.join("support/probe")).unwrap();
        std::os::unix::fs::symlink(&b.dir, b.dir.join("support/probe/link")).unwrap();
    }
    std::env::set_var("MY_SECRET_KEY", "x");
    let code = std::fs::read(b.dir.join("installed/probe/reach.js")).unwrap();
    b.run("reach");
    assert_eq!(b.finish(false)["error"], Value::Null);
    let got: Value = serde_json::from_str(b.stored("localStorage")["results"].as_str().unwrap()).unwrap();
    assert_eq!((&got["ownWrite"], &got["tmpWrite"], &got["env"]), (&json!("ok"), &json!("ok"), &json!("clean")), "{got:#}");
    for refused in ["ownCode", "readOutside", "writeOutside", "linkOut", "network", "program", "clipboard"] {
        assert_ne!(got[refused], "ok", "{refused} {got:#}");
    }
    assert_ne!(got["existsOutside"], "seen");
    assert_eq!(std::fs::read(b.dir.join("installed/probe/reach.js")).unwrap(), code);
    assert_eq!(std::fs::read_to_string(b.dir.join("outside.txt")).unwrap(), "private");
    // No is for this run of Niwcast only, so nothing is stored.
    assert_eq!(b.stored("permissions"), Value::Null);
}

#[test]
fn permission_is_asked_once_and_can_be_taken_back() {
    let b = Bench::ready("allowed");
    std::fs::write(b.dir.join("outside.txt"), "private").unwrap();
    b.call("setPermission", json!({ "name": "probe", "id": "network", "choice": "deny" }));
    b.run("reach");
    b.finish(true);
    let got: Value = serde_json::from_str(b.stored("localStorage")["results"].as_str().unwrap()).unwrap();
    assert_eq!((&got["readOutside"], &got["writeOutside"], &got["program"]), (&json!("ok"), &json!("ok"), &json!("ok")), "{got:#}");
    assert_ne!(got["network"], "ok");
    assert_ne!(got["ownCode"], "ok", "its own code stays read only");
    assert_eq!(b.stored("permissions")["file-access"], "allow");
    b.call("setPermission", json!({ "name": "probe", "id": "file-access", "choice": "deny" }));
    b.run("reach");
    b.finish(true);
    let got: Value = serde_json::from_str(b.stored("localStorage")["results"].as_str().unwrap()).unwrap();
    assert_ne!(got["readOutside"], "ok");
}

#[test]
fn a_runaway_command_is_stopped() {
    let b = Bench::ready("loop");
    b.run("loop");
    assert!(b.finish(false)["error"].as_str().unwrap().contains("10 seconds"));
}

#[test]
fn memory_is_limited() {
    let b = Bench::ready("hog");
    b.run("hog");
    assert!(b.finish(false)["error"].as_str().is_some_and(|e| e.contains("memory")), "{}", b.running());
}

#[test]
fn node_answers_are_right() {
    let b = Bench::ready("sums");
    b.run("sums");
    assert_eq!(b.finish(true)["error"], Value::Null);
    assert_eq!(b.stored("localStorage")["results"], "[]");
}

#[test]
fn nothing_runs_or_installs_while_turned_off() {
    let b = Bench::ready("off");
    b.call("enable", json!({ "on": false }));
    assert!(b.feature.run("cmd.probe.list", "open", "").is_err());
    assert!(b.feature.call("install", json!({ "kind": "store", "value": "base64" })).is_err());
    assert_eq!(b.feature.commands().len(), 2);
}

#[test]
fn uninstalling_leaves_nothing() {
    let b = Bench::ready("gone");
    b.run("list");
    b.until("the list", |b| b.tree().contains("count 0"));
    b.call("uninstall", json!({ "name": "probe" }));
    assert!(b.host.secrets.lock().unwrap().is_empty());
    for left in ["installed/probe", "installed/.old-probe", "support/probe", "data/probe.json"] {
        assert!(!b.dir.join(left).exists(), "{left}");
    }
    assert_eq!(b.feature.commands().len(), 2);
    let bin = std::env::temp_dir().join(format!("niwcast-recycled-{}", std::process::id()));
    let kept: Vec<_> = std::fs::read_dir(&bin).unwrap().flatten().map(|e| e.path()).collect();
    assert!(kept.iter().any(|k| k.join("extension/package.json").is_file() && k.join("data.json").is_file()), "it can be put back: {kept:?}");
    let _ = std::fs::remove_dir_all(bin);
}

#[test]
fn one_extension_can_be_off() {
    let b = Bench::ready("switch");
    b.run("list");
    b.call("setExtension", json!({ "name": "probe", "on": false }));
    assert_eq!(b.feature.commands().len(), 2);
    assert!(b.feature.run("cmd.probe.list", "open", "").unwrap_err().contains("turned off"));
    assert_eq!(b.call("installed", json!({}))["rows"][0]["on"], false);
    assert_eq!(b.running(), Value::Null, "what was running is stopped");
    b.call("setExtension", json!({ "name": "probe", "on": true }));
    b.run("list");
}

#[test]
fn icons_follow_the_look() {
    let b = Bench::ready("icons");
    let at = |id: &str| b.feature.commands().into_iter().find(|c| c.id == id).unwrap();
    assert!(at("cmd.probe.pages").has_icon && !at("cmd.probe.list").has_icon, "SVG has no picture in the launcher");
    let file = |name: &str| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/probe/assets").join(name)).unwrap();
    assert_eq!(b.feature.icon("cmd.probe.pages").unwrap(), file("dot@dark.png"));
    b.call("look", json!({ "light": true }));
    assert_eq!(b.feature.icon("cmd.probe.pages").unwrap(), file("dot.png"));
    b.feature.run_with("cmd.probe.choose", "open", "", &Values::from([("first".into(), "a".into())])).unwrap();
    b.until("the form", |b| b.tree().contains("look light, asked a-"));
}

/// The address the sign-in opened in the browser.
fn opened(b: &Bench) -> Option<String> {
    b.host.calls.lock().unwrap().iter().rev().find_map(|c| c.strip_prefix("open_url: ").map(String::from))
}
fn state_of(url: &str) -> String {
    url.split('&').find_map(|p| p.strip_prefix("state=")).unwrap().into()
}

#[test]
fn signs_in_through_the_browser() {
    let b = Bench::ready("account");
    let session = b.run("account")["session"].clone();
    b.call("state", json!({ "page": "one" }));
    b.until("the question", |b| b.running()["dialog"]["title"] == "Sign in with Example");
    assert!(opened(&b).is_none(), "the browser opens only after a yes");
    assert!(b.feature.call("signInReturned", json!({ "url": "niwcast://oauth?code=x&state=y" })).is_err());
    b.call("answer", json!({ "session": session, "id": b.running()["dialog"]["id"], "yes": true }));
    b.until("the browser", |b| opened(b).is_some() && b.running()["dialog"]["title"] == "Waiting for Example");
    let url = opened(&b).unwrap();
    use base64::Engine as _;
    let state = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(state_of(&url)).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&state).unwrap()["scheme"], "niwcast", "what the redirect page reads");
    // The panel closes when the browser takes the keyboard, and the command waits.
    b.call("leave", json!({ "session": session, "page": "one" }));
    assert_eq!(b.running()["session"], session);
    b.run("account");
    assert_eq!(b.running()["session"], session, "opening it again goes on with the same sign-in");
    for wrong in ["niwcast://oauth?code=x&state=y".into(), format!("niwcast://oauth?code=x&state={0}&state={0}", state_of(&url)), "niwcast://oauth?code=x".into()] {
        assert!(b.feature.call("signInReturned", json!({ "url": wrong })).is_err(), "{wrong}");
    }
    let answer = json!({ "url": format!("niwcast://oauth?code=se%2Bcret&state={}", state_of(&url)) });
    b.call("signInReturned", answer.clone());
    b.until("the panel", |b| b.said("show_view: command"));
    b.call("state", json!({ "page": "two" }));
    b.until("the code", |b| b.tree().contains("code se+cret"));
    assert!(b.feature.call("signInReturned", answer).is_err(), "an answer counts once");
    assert!(!b.host.calls.lock().unwrap().iter().any(|c| c.contains("cret")), "the answer is in no log or event");
    // An old page saying goodbye late must not end what the new one shows.
    b.call("leave", json!({ "session": session, "page": "one" }));
    assert_eq!(b.running()["session"], session);
}

#[test]
fn a_cancelled_sign_in_says_so() {
    let b = Bench::ready("cancel");
    let session = b.run("account")["session"].clone();
    b.until("the question", |b| b.running()["dialog"].is_object());
    b.call("answer", json!({ "session": session, "id": b.running()["dialog"]["id"], "yes": true }));
    b.until("the wait", |b| b.running()["dialog"]["title"] == "Waiting for Example");
    let url = opened(&b).unwrap();
    b.call("answer", json!({ "session": session, "id": b.running()["dialog"]["id"], "yes": false }));
    b.until("the message", |b| b.tree().contains("was cancelled"));
    assert!(b.feature.call("signInReturned", json!({ "url": format!("niwcast://oauth?code=x&state={}", state_of(&url)) })).is_err());
}

#[test]
fn snippets_and_selections_need_a_yes() {
    let b = Bench::ready("asks");
    b.run("selected");
    assert_eq!(b.finish(false)["error"], Value::Null);
    let got: Value = serde_json::from_str(b.stored("localStorage")["results"].as_str().unwrap()).unwrap();
    assert!(got["text"].as_str().unwrap().contains("not allowed to read what you selected") && got["files"] == got["text"], "{got:#}");
    let session = b.run("pages")["session"].clone();
    b.until("the list", |b| b.tree().contains("Create Snippet"));
    let act = |title: &str| {
        let tree = b.tree();
        let at = tree.find(&format!("\"title\":\"{title}\"")).unwrap();
        let from = tree[..at].rfind("\"props\":").unwrap();
        let handler = tree[from..].split("\"$fn\":\"").nth(1).unwrap().split('"').next().unwrap().to_owned();
        b.call("dispatch", json!({ "session": session, "handler": handler, "args": [] }));
    };
    act("Create Snippet");
    b.until("the question", |b| b.running()["dialog"]["title"] == "Create the snippet “Greeting”?");
    assert!(!b.said("ask: notes-snippets"));
    b.call("answer", json!({ "session": session, "id": b.running()["dialog"]["id"], "yes": true }));
    b.until("the snippet", |b| b.said("ask: notes-snippets snippets.save"));
}

/// Builds real source with npm and Raycast's tool, which needs Node and the network.
#[test]
fn builds_an_extension_from_source() {
    let Some(source) = std::env::var_os("NIWCAST_SOURCE").map(PathBuf::from) else { return };
    let b = Bench::new("source");
    b.call("install", json!({ "kind": "folder", "value": source }));
    let end = Instant::now() + Duration::from_secs(100);
    while !b.said("\"done\":true") && Instant::now() < end { std::thread::sleep(Duration::from_millis(100)) }
    assert!(b.said("Installing dependencies with") && b.said("Building") && !b_error(&b), "{:?}", b.host.calls.lock().unwrap());
    let rows = b.call("installed", json!({}));
    assert_eq!(rows["rows"].as_array().unwrap().len(), 1);
    assert_eq!(std::fs::read_dir(b.dir.join("build")).unwrap().count(), 0, "the workspace is removed");
}
