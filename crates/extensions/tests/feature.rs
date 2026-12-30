//! The whole feature through the interface the app uses, with the small extension in `tests/probe`.
use niwcast_extensions::create;
use niwcast_feature::{json, testing::TestHost, Feature, HostRef, Outcome, Value};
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
    assert!(!b.feature.commands().iter().any(|c| c.id.ends_with(".bar")), "menu bar commands can't be shown");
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
    b.run("greet");
    let state = b.call("state", json!({}));
    assert_eq!((&state["phase"], &state["preferences"][0]["name"], &state["arguments"][0]["name"]), (&json!("setup"), &json!("token"), &json!("who")));
    assert!(b.feature.call("submit", json!({ "preferences": { "token": "t" }, "arguments": {} })).unwrap_err().contains("required"));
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

#[test]
fn a_link_fills_in_arguments() {
    use niwcast_feature::{Arguments, Context, LinkInput};
    let b = Bench::ready("links");
    let named = |pairs: &[(&str, &str)]| LinkInput {
        arguments: Some(Arguments::Named(pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())),
        ..LinkInput::default()
    };
    let greet = "cmd.probe.greet";
    for (input, fits) in [
        (LinkInput::text("Ada"), true),
        (named(&[("who", "Ada")]), true),
        (named(&[("nobody", "Ada")]), false),
        (LinkInput { arguments: Some(Arguments::Ordered(vec!["Ada".into()])), ..LinkInput::default() }, false),
        (LinkInput { context: Some(Context::One(Default::default())), ..LinkInput::default() }, false),
    ] {
        assert_eq!(b.feature.takes(greet, &input), fits, "{input:?}");
        assert!(fits || b.feature.run_from_link(greet, &input).is_err());
    }
    // Empty where something is required: the form asks.
    b.feature.run_from_link(greet, &named(&[("who", "")])).unwrap();
    let state = b.call("state", json!({}));
    assert_eq!((&state["phase"], &state["given"]), (&json!("setup"), &json!({ "who": "" })));
    b.feature.run_from_link(greet, &LinkInput::text("Grace")).unwrap();
    b.finish(false);
    b.until("the message", |b| b.said("toast: Hello Grace"));
}
