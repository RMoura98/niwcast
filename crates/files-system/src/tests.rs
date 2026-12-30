use super::*;
use crate::files::{Change, Watch};
use crate::testing::{temp_dir, FakeOps};
use niwcast_feature::testing::TestHost;
use std::path::MAIN_SEPARATOR as SEP;
use std::sync::mpsc::Sender;

struct App {
    host: Arc<TestHost>,
    ops: Arc<FakeOps>,
    feature: FilesSystem,
    home: String,
}

static WATCHERS: Mutex<Vec<(String, Sender<Change>)>> = Mutex::new(vec![]);
struct Nothing;
impl Watch for Nothing {}
fn fake_watch(roots: &[String], tx: Sender<Change>) -> Option<Box<dyn Watch>> {
    WATCHERS.lock().unwrap().push((roots[0].clone(), tx));
    Some(Box::new(Nothing))
}

fn wait(what: &str, test: impl Fn() -> bool) {
    let start = Instant::now();
    while !test() {
        assert!(start.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn app_with(ops: FakeOps, settings: Value, files: &[&str]) -> App {
    let home = temp_dir("home");
    for f in files {
        let path = home.join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, f).unwrap();
    }
    let mut all = defaults();
    settings.as_object().unwrap().iter().for_each(|(k, v)| all[k] = v.clone());
    let host = TestHost::new(temp_dir("data"), all);
    let ops = Arc::new(ops);
    let home = home.to_str().unwrap().to_owned();
    let feature = FilesSystem::new(host.clone(), ops.clone(), home.clone(), fake_watch);
    let app = App { host, ops, feature, home };
    wait("index", || app.status()["building"] == json!(false));
    app
}

fn app(settings: Value, files: &[&str]) -> App {
    app_with(FakeOps { level: Mutex::new(0.5), bin: 3, ..Default::default() }, settings, files)
}

impl App {
    fn status(&self) -> Value {
        self.feature.0.files.status()
    }
    fn find(&self, text: &str) -> Vec<String> {
        self.find_kind(text, "all")
    }
    fn find_kind(&self, text: &str, filter: &str) -> Vec<String> {
        let list = self.feature.call("files", json!({ "query": text, "filter": filter })).unwrap();
        let rows = list["rows"].as_array().unwrap().iter();
        rows.map(|r| r["path"].as_str().unwrap()[self.home.len()..].trim_start_matches(SEP).replace(SEP, "/")).collect()
    }
    fn path(&self, name: &str) -> String {
        format!("{}{SEP}{}", self.home, name.replace('/', &SEP.to_string()))
    }
    fn changed(&self, folder: &str) {
        let folder = if folder.is_empty() { self.home.clone() } else { self.path(folder) };
        let list = WATCHERS.lock().unwrap();
        list.iter().filter(|w| w.0 == self.home).for_each(|w| drop(w.1.send(Change::Folder(folder.clone()))));
    }
    fn answer(&self, yes: bool) -> Result<Value> {
        let token = self.feature.call("question", json!({}))?["token"].clone();
        if yes {
            std::thread::sleep(Duration::from_millis(420));
        }
        self.feature.call("answer", json!({ "token": token, "yes": yes }))
    }
    fn toasts(&self) -> String {
        self.host.calls.lock().unwrap().iter().filter(|c| c.starts_with("toast")).cloned().collect::<Vec<_>>().join("\n")
    }
}

#[test]
fn finds_files() {
    let files = [
        "report.pdf", "docs/annual report.docx", "docs/reporting.txt", "node_modules/report.js", ".hidden/report.md",
        ".claude/skills/surge/SKILL.md", "Work/Surge/notes.txt", "AppData/report.log", "pics/Résumé.png",
    ];
    let a = app(json!({}), &files);
    assert_eq!(a.find("report"), ["report.pdf", "docs/reporting.txt", "docs/annual report.docx"]);
    assert_eq!(a.find("resume"), ["pics/Résumé.png"]);
    // Words may sit in the folders above.
    assert_eq!(a.find("surge notes"), ["Work/Surge/notes.txt"]);
    assert_eq!(a.find("work/surge/notes"), ["Work/Surge/notes.txt"]);
    assert_eq!(a.find_kind("report", "documents").len(), 3);
    assert_eq!(a.find_kind("s", "folders"), ["Work/Surge", "docs", "pics"]);
    // Recent, without folders.
    assert_eq!(a.find("").len(), 5);
    // A typed path answers even when it is skipped.
    assert_eq!(a.find(&a.path("node_modules/report.js"))[0], "node_modules/report.js");
    assert!(a.find("zzz").is_empty());
    assert!(a.feature.search("report").is_empty(), "off in the launcher unless chosen");

    let a = app(json!({ "fileSearchIncludesHiddenFiles": true, "fileSearchShowInLauncher": true }), &files);
    assert_eq!(a.find("claude surge skill"), [".claude/skills/surge", ".claude/skills/surge/SKILL.md"]);
    let rows = a.feature.search("report");
    assert_eq!((rows.len(), rows[0].title.as_str(), &rows[0].highlights), (4, "report.pdf", &vec![(0, 6)]));
    assert!(a.feature.search("re").is_empty());
}

#[test]
fn follows_changes_and_settings() {
    let a = app(json!({}), &["one.txt", "sub/two.txt"]);
    std::fs::write(a.path("sub/three.txt"), "").unwrap();
    std::fs::create_dir_all(a.path("new/deep")).unwrap();
    std::fs::write(a.path("new/deep/four.txt"), "").unwrap();
    std::fs::remove_file(a.path("one.txt")).unwrap();
    a.changed("sub");
    a.changed("");
    a.changed("nowhere");
    wait("changes", || a.find("four").len() == 1);
    assert_eq!(a.find("three"), ["sub/three.txt"]);
    assert!(a.find("one").is_empty());
    assert_eq!(a.status()["count"], 6);
    std::fs::remove_dir_all(a.path("new")).unwrap();
    a.changed("");
    wait("removal", || a.find("four").is_empty());
    assert_eq!(a.status()["count"], 3);

    // The stored index loads again, but not with other settings, and not once damaged.
    let file = a.host.dir.join("files.index");
    let policy = Policy::new("~", "", false, &a.home);
    let bytes = std::fs::read(&file).unwrap();
    let index = files::index::Index::from_bytes(&bytes, &policy).unwrap();
    assert_eq!(index.to_bytes(policy.fingerprint()), bytes);
    assert!(files::index::Index::from_bytes(&bytes, &Policy::new("~", "x", false, &a.home)).is_none());
    for cut in 0..bytes.len() {
        assert!(files::index::Index::from_bytes(&bytes[..cut], &policy).is_none());
    }

    let mut off = defaults();
    off["fileSearchEnabled"] = json!(false);
    a.host.save_settings(off.clone()).unwrap();
    a.feature.settings_changed(&off);
    assert!(a.find("two").is_empty() && !file.exists());
    assert!(a.feature.commands().iter().all(|c| c.id != "search-files"));
    assert!(a.feature.run(&format!("file:{}", a.path("sub/two.txt")), "open", "").is_err());
}

#[test]
fn file_actions_stay_in_bounds() {
    let a = app(json!({}), &["a.txt", "node_modules/b.js"]);
    let act = |path: &str, action: &str| a.feature.call("fileAction", json!({ "path": path, "action": action }));
    act(&a.path("a.txt"), "open").unwrap();
    act(&a.path("a.txt"), "trash").unwrap();
    assert_eq!(a.ops.take(), [format!("open {}", a.path("a.txt")), format!("recycle {}", a.path("a.txt"))]);
    for bad in [a.home.clone(), a.path("node_modules/b.js"), a.path("gone"), "a.txt".into(), r"\\server\x".into(), "https://x".into()] {
        assert!(act(&bad, "trash").is_err(), "{bad}");
    }
    assert!(act("https://x", "open").is_err() && a.ops.take().is_empty());
    let p = a.feature.call("preview", json!({ "path": a.path("a.txt") })).unwrap();
    assert_eq!((&p["text"], &p["where"], &p["type"]), (&json!("a.txt"), &json!("~"), &json!("TXT file")));
}

#[test]
fn risky_commands_ask_first() {
    let a = app(json!({}), &[]);
    for id in ["shut-down", "restart", "log-out", "empty-trash", "quit-all-apps"] {
        let id = format!("sys.{id}");
        assert_eq!(a.feature.run(&id, "open", ""), Ok(Outcome::View("confirm".into())));
        assert_eq!(a.answer(false).unwrap()["kind"], "cancelled");
        assert!(a.answer(false).is_err(), "answered once");
        // A held Enter answers too early, and changes nothing.
        a.feature.run(&id, "open", "").unwrap();
        let token = a.feature.call("question", json!({})).unwrap()["token"].clone();
        assert!(a.feature.call("answer", json!({ "token": token, "yes": true })).is_err());
        assert!(a.feature.call("answer", json!({ "token": 0, "yes": true })).is_err());
        std::thread::sleep(Duration::from_millis(20));
        assert!(a.ops.take().is_empty(), "{id} ran without a yes");
        assert_eq!(a.answer(true).unwrap()["kind"], "close");
        wait("action", || !a.ops.calls.lock().unwrap().is_empty());
        assert_eq!(a.ops.take().len(), 1);
    }
    a.feature.run("sys.lock-screen", "open", "").unwrap();
    wait("lock", || a.ops.take() == ["system LockScreen"]);
    // Every catalog entry that isn't harmless is in the list above.
    let asks: Vec<_> = system::ALL.iter().filter(|i| system::question(i.action).is_some()).map(|i| i.id).collect();
    assert_eq!(asks, ["restart", "shut-down", "log-out"]);
}

#[test]
fn empty_bin_and_volume() {
    let a = app_with(FakeOps { level: Mutex::new(0.5), ..Default::default() }, json!({}), &[]);
    assert_eq!(a.feature.run("sys.empty-trash", "open", ""), Ok(Outcome::Close));
    a.feature.run("sys.volume-up", "open", "").unwrap();
    a.feature.run("volume:30", "open", "").unwrap();
    assert!(a.toasts().contains("already empty") && a.toasts().contains("Volume 55%") && a.toasts().contains("Volume 30%"));
    assert!(a.feature.run("volume:200", "open", "").is_err());
    assert_eq!(a.feature.rows("volume", "").unwrap()[0].id, "volume:30");
    assert_eq!(a.feature.rows("volume", "45%").unwrap()[0].id, "volume:45");
    assert!(a.feature.rows("volume", "x").unwrap().is_empty());
}

#[test]
fn command_library_flow() {
    let a = app(json!({}), &[]);
    let save = |v: Value| a.feature.call("saveCommand", v);
    let saved = save(json!({ "name": "Greet", "command": "'hi'", "requiresConfirmation": true, "arguments": [{ "name": "Who" }] })).unwrap();
    let id = format!("cmd.{}", saved["id"].as_str().unwrap());
    assert!(a.feature.commands().iter().any(|c| c.id == id && c.title == "Greet"));
    assert_eq!(a.feature.run(&id, "open", ""), Ok(Outcome::View("command-arguments".into())));
    let next = a.feature.call("runCommand", json!({ "id": saved["id"], "values": ["you"] })).unwrap();
    assert_eq!(next["value"], "confirm");
    a.answer(false).unwrap();
    assert_eq!(a.feature.call("output", json!({})).unwrap(), Value::Null, "nothing ran");
    a.feature.run(&id, "toggle", "").unwrap();
    assert!(a.feature.commands().iter().all(|c| c.id != id));
    assert!(a.feature.run(&id, "open", "").is_err());
    a.feature.run(&id, "delete", "").unwrap();
    assert_eq!(a.answer(true).unwrap()["value"], "commands");
    assert_eq!(a.feature.rows("commands", "").unwrap()[0].id, "create-command");
}

#[test]
fn uninstall_flow() {
    let left = temp_dir("roaming");
    std::fs::create_dir_all(left.join("Foo/cache")).unwrap();
    std::fs::write(left.join("Foo/cache/x"), "12345").unwrap();
    let root = left.to_str().unwrap().to_owned();
    let make = |name: &str| Installed {
        id: name.into(),
        name: name.into(),
        publisher: "Baz Inc.".into(),
        version: "1".into(),
        folder: None,
        icon: None,
        bytes: None,
        removal: Removal::Command("x".into()),
    };
    let ops = FakeOps { apps: Mutex::new(vec![make("Foo"), make("Bar")]), roots: vec![root.clone()], ..Default::default() };
    let a = app_with(ops, json!({}), &[]);
    a.feature.run("uninstall", "open", "").unwrap();
    assert_eq!(a.feature.rows("uninstall", "").unwrap().len(), 2);
    a.feature.run("app:Foo", "open", "").unwrap();
    assert!(a.ops.take().is_empty());
    a.answer(true).unwrap();
    wait("leftovers", || a.host.calls.lock().unwrap().contains(&"show_view: leftovers".into()));
    assert_eq!(a.ops.take(), ["uninstall Foo"]);
    let list = a.feature.call("leftovers", json!({})).unwrap();
    let path = list["items"][0]["path"].clone();
    assert_eq!((list["items"].as_array().unwrap().len(), &list["items"][0]["name"]), (1, &json!("Foo")));
    assert_eq!(a.feature.call("leftoverSize", json!({ "path": path })).unwrap()["bytes"], 5);
    // Only what the scan found can be moved, and only after a yes.
    assert!(a.feature.call("removeLeftovers", json!({ "paths": [root] })).is_err());
    assert!(a.feature.call("removeLeftovers", json!({ "paths": [] })).is_err());
    a.feature.call("removeLeftovers", json!({ "paths": [path] })).unwrap();
    assert!(a.ops.take().is_empty());
    a.answer(true).unwrap();
    assert_eq!(a.ops.take(), [format!("recycle {}", path.as_str().unwrap())]);
}

#[test]
fn import_asks_first() {
    let scripts = temp_dir("scripts");
    std::fs::write(scripts.join("a.ps1"), "# @raycast.title Hello\n'x'").unwrap();
    let ops = FakeOps { roots: vec![scripts.to_str().unwrap().into()], ..Default::default() };
    let a = app_with(ops, json!({}), &[]);
    let shown = || a.host.calls.lock().unwrap().iter().filter(|c| *c == "show_view: confirm").count();
    a.feature.run("import-scripts", "open", "").unwrap();
    wait("question", || shown() == 1);
    assert!(a.feature.0.library.all().is_empty());
    a.answer(true).unwrap();
    assert_eq!(a.feature.0.library.all()[0].name, "Hello");
    a.feature.run("import-scripts", "open", "").unwrap();
    wait("repeat", || a.toasts().contains("already here"));
}
