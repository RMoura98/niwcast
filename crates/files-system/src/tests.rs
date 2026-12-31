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
    fn called(&self, call: &str) -> bool {
        self.host.calls.lock().unwrap().iter().any(|c| c == call)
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
    act(&a.path("a.txt"), "share").unwrap();
    a.feature.call("dragFile", json!({ "path": a.path("a.txt") })).unwrap();
    act(&a.path("a.txt"), "trash").unwrap();
    assert_eq!(a.ops.take(), ["open", "share", "drag", "recycle"].map(|w| format!("{w} {}", a.path("a.txt"))));
    for bad in [a.home.clone(), a.path("node_modules/b.js"), a.path("gone"), "a.txt".into(), r"\\server\x".into(), "https://x".into()] {
        assert!(act(&bad, "trash").is_err(), "{bad}");
    }
    for method in ["dragFile", "quickLook", "preview", "pdfPage"] {
        assert!(a.feature.call(method, json!({ "path": r"\\server\x", "page": 0, "width": 9 })).is_err());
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
    assert_eq!(a.feature.call("volume", json!({})).unwrap()["percent"], 55);
    assert_eq!(a.feature.call("setVolume", json!({ "percent": 30 })).unwrap()["kind"], "close");
    assert!(a.toasts().contains("already empty"));
    assert_eq!(a.feature.call("volumeBox", json!({})).unwrap(), json!({ "percent": 30, "muted": false }));
    assert!(a.feature.call("setVolume", json!({ "percent": 200 })).is_err());
    a.feature.run("sys.toggle-microphone-mute", "open", "").unwrap();
    wait("microphone", || a.feature.call("volumeBox", json!({})).unwrap()["microphone"] == json!(true));
    wait("box", || a.called("open_window: volume"));
}

#[test]
fn failures_explain_themselves() {
    let a = app(json!({}), &[]);
    a.feature.run("sys.hibernate", "open", "").unwrap();
    wait("message", || a.called("show_view: confirm"));
    let q = a.feature.call("question", json!({})).unwrap();
    assert_eq!((&q["title"], &q["message"]), (&json!("“Hibernate” Failed"), &json!("Hibernation is turned off on this PC.")));
    assert_eq!((&q["cancel"], &q["confirm"]), (&json!(false), &json!("OK")));
    // Nothing is decided here, so the first Enter closes it.
    assert_eq!(a.feature.call("answer", json!({ "token": q["token"], "yes": true })).unwrap()["kind"], "close");
}

#[test]
fn favorite_files() {
    let a = app(json!({}), &["docs/plan.txt", "b.txt"]);
    let toggle = |name: &str| a.feature.call("fileAction", json!({ "path": a.path(name), "action": "favorite" })).unwrap();
    toggle("docs/plan.txt");
    toggle("docs");
    let rows = a.feature.home_rows();
    assert_eq!(rows.iter().map(|r| (r.title.as_str(), r.accessory.as_str(), r.section.as_str())).collect::<Vec<_>>(),
        [("plan.txt", "File", "Favorites"), ("docs", "Folder", "Favorites")]);
    assert!(rows[0].actions.iter().any(|x| x.id == "favorite" && x.label == "Remove from Favorites"));
    // They answer in the launcher even while other files don't.
    assert_eq!(a.feature.search("pl").len(), 1);
    assert!(a.feature.search("b.txt").is_empty() && a.feature.search(" ").is_empty());
    let saved = a.feature.export("favorite-files").unwrap();
    assert!(saved.keys().all(|k| k.starts_with('~')));
    a.feature.run(&rows[0].id, "favorite", "").unwrap();
    assert_eq!(a.feature.home_rows().len(), 1);
    for (key, value) in &saved {
        a.feature.import("favorite-files", key, Some(value)).unwrap();
    }
    assert_eq!(a.feature.home_rows().len(), 2);
    a.feature.import("favorite-files", saved.keys().next().unwrap(), None).unwrap();
    assert_eq!(a.feature.home_rows().len(), 1);
}

#[test]
fn quick_look_follows_the_list() {
    let a = app(json!({}), &["a.txt", "b.pdf"]);
    let look = |name: &str, toggle: bool| a.feature.call("quickLook", json!({ "path": a.path(name), "toggle": toggle })).unwrap();
    assert!(a.feature.call("quickLookFile", json!({})).is_err());
    assert_eq!(look("a.txt", true), json!(true));
    assert_eq!(a.feature.call("quickLookFile", json!({})).unwrap()["text"], "a.txt");
    assert_eq!(look("b.pdf", false), json!(true));
    let shown = a.feature.call("quickLookFile", json!({})).unwrap();
    assert_eq!((&shown["pages"], &shown["text"]), (&json!([[595.0, 842.0]]), &Value::Null));
    let page = |n: u32| a.feature.call("pdfPage", json!({ "path": a.path("b.pdf"), "page": n, "width": 500 })).unwrap();
    assert!(page(0).is_string() && page(1).is_null());
    assert_eq!(a.host.calls.lock().unwrap().iter().filter(|c| *c == "open_window: quick-look").count(), 1);
    assert_eq!(look("b.pdf", true), json!(false));
    assert!(a.called("close_window: quick-look") && a.feature.call("quickLookFile", json!({})).is_err());
}

#[test]
fn quick_look_shows_copied_things_with_file_search_off() {
    let a = app(json!({ "fileSearchEnabled": false }), &["b.pdf"]);
    let call = |method: &str, args: Value| a.feature.call(method, args);
    let pdf = a.path("b.pdf");
    let page = || call("pdfPage", json!({ "path": pdf, "page": 0, "width": 500 }));
    assert!(call("quickLook", json!({ "path": pdf })).is_err() && page().is_err());
    assert_eq!(call("quickLookCopied", json!({ "path": pdf, "toggle": true })), Ok(json!(true)));
    assert_eq!(call("quickLookFile", json!({})).unwrap()["path"], json!(pdf));
    assert!(page().unwrap().is_string());
    let picture = json!({ "image": "data:image/png;base64,AA==", "type": "2×1" });
    assert_eq!(call("quickLookCopied", picture), Ok(json!(true)));
    let shown = call("quickLookFile", json!({})).unwrap();
    assert_eq!((&shown["name"], &shown["image"]), (&json!("Image"), &json!("data:image/png;base64,AA==")));
    assert!(page().is_err());
    for bad in [r"\\server\x", "a.txt", "/no/such/file"] {
        assert!(call("quickLookCopied", json!({ "path": bad })).is_err());
    }
}

#[test]
fn command_library_flow() {
    let a = app(json!({}), &[]);
    let save = |v: Value| a.feature.call("saveCommand", v);
    let saved = save(json!({ "name": "Greet", "command": "'hi'", "requiresConfirmation": true, "arguments": [{ "name": "Who" }] })).unwrap();
    let id = format!("cmd.{}", saved["id"].as_str().unwrap());
    assert!(a.feature.commands().iter().any(|c| c.id == id && c.title == "Greet" && c.kind == "Custom Command" && c.actions[1].id == "edit"));
    let listed = || a.feature.commands().into_iter().find(|c| c.id == id).unwrap();
    assert_eq!(listed().inputs, [Input::new("0", "Who")]);
    // A hotkey: the main search asks for the value.
    assert_eq!(a.feature.run(&id, "open", ""), Ok(Outcome::Ask { id: id.clone(), values: Values::new() }));
    let typed = |text: &str| Values::from([("0".to_string(), text.to_string())]);
    assert_eq!(a.feature.run_with(&id, "open", "", &typed("me")), Ok(Outcome::View("confirm".into())));
    a.answer(false).unwrap();
    assert_eq!(a.feature.run_with(&id, "open", "", &typed("")), Ok(Outcome::View("command-arguments".into())), "checked here too");
    assert_eq!(a.feature.run_with(&id, "edit", "", &typed("")), Ok(Outcome::View("command-editor".into())));
    let next = a.feature.call("runCommand", json!({ "id": saved["id"], "values": ["you"] })).unwrap();
    assert_eq!(next["value"], "confirm");
    a.answer(false).unwrap();
    assert_eq!(a.feature.call("output", json!({})).unwrap(), Value::Null, "nothing ran");
    // Hidden from search, but its hotkey and links still find it.
    let unlisted = || listed().unlisted;
    assert!(!unlisted());
    a.host.settings.lock().unwrap()["customCommandsShowInLauncher"] = json!(false);
    assert!(unlisted());
    a.host.settings.lock().unwrap()["customCommandsShowInLauncher"] = json!(true);
    a.feature.run(&id, "hide", "").unwrap();
    assert!(unlisted());
    assert_eq!(a.feature.run(&id, "open", ""), Ok(Outcome::View("command-arguments".into())), "it has no row to ask on");
    a.feature.run(&id, "toggle", "").unwrap();
    assert!(a.feature.commands().iter().all(|c| c.id != id));
    assert!(a.feature.run(&id, "open", "").is_err());
    a.feature.run(&id, "delete", "").unwrap();
    assert!(!a.host.calls.lock().unwrap().iter().any(|c| c.contains("command-gone")));
    assert_eq!(a.answer(true).unwrap()["value"], "commands");
    assert!(a.called(&format!("emit: command-gone \"{id}\"")), "its hotkey and alias go too");
    assert_eq!(a.feature.call("commands", json!({ "query": "" })).unwrap(), json!({ "any": false, "rows": [] }));
    a.feature.call("commandAction", json!({ "id": "", "action": "create" })).unwrap();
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
    std::fs::write(scripts.join("b.scpt"), "#!/usr/bin/osascript\n# @raycast.title Mac\n").unwrap();
    std::fs::write(scripts.join("notes.txt"), "nothing").unwrap();
    let ops = FakeOps { roots: vec![scripts.to_str().unwrap().into()], ..Default::default() };
    let a = app_with(ops, json!({}), &[]);
    let shown = || a.host.calls.lock().unwrap().iter().filter(|c| *c == "show_view: confirm").count();
    a.feature.run("import-scripts", "open", "").unwrap();
    wait("question", || shown() == 1);
    assert!(a.feature.0.library.all().is_empty());
    let question = || a.feature.call("question", json!({})).unwrap();
    assert_eq!((question()["title"].clone(), question()["detail"].clone()),
        (json!("Import 1 command?"), json!("Hello\n\n1 script can’t run here.\nb.scpt: needs osascript")));
    a.answer(true).unwrap();
    assert!(a.toasts().ends_with("Imported 1 command. 1 can’t run here."), "{}", a.toasts());
    assert_eq!(a.feature.0.library.all()[0].name, "Hello");
    a.feature.run("import-scripts", "open", "").unwrap();
    wait("repeat", || shown() == 2);
    assert_eq!(question()["title"], "Nothing to Import");
    assert!(question()["message"].as_str().unwrap().contains("already in your library"));
    std::fs::write(scripts.join("c.ps1"), "# @raycast.title Second\n'x'").unwrap();
    a.feature.run("import-scripts", "open", "").unwrap();
    wait("second", || shown() == 3);
    a.answer(true).unwrap();
    assert!(a.toasts().ends_with("Imported 1 command. Skipped 1 already in your library. 1 can’t run here."), "{}", a.toasts());
}

/// Needs a PowerShell: 7 through NIWCAST_TEST_PWSH, or the one in Windows.
#[test]
fn quiet_commands_leave_the_output_window_alone() {
    let a = app(json!({}), &[]);
    let Some(shell) = run::tests::shell() else { return };
    let make = |name: &str, command: &str, shows: bool| {
        let c = json!({ "name": name, "command": command, "shell": shell, "showsOutput": shows, "showsConfirmation": true });
        a.feature.call("saveCommand", c).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let start = |id: &str| a.feature.call("runCommand", json!({ "id": id, "values": [] }));
    let (long, quick) = (make("Long", "'on'; Start-Sleep 60", true), make("Quick", "\"$([char]27)[31mall done\"", false));
    start(&long).unwrap();
    let output = || a.feature.call("output", json!({})).unwrap();
    wait("long", || output()["log"].as_str().unwrap().contains("on"));
    start(&quick).unwrap();
    wait("quick", || a.toasts().contains("toast: all done"));
    assert_eq!((output()["name"].clone(), output()["state"].clone()), (json!("Long"), json!("running")));
    a.feature.call("stopCommand", json!({ "run": output()["run"] })).unwrap();
    wait("stopped", || output()["state"] == json!("stopped"));

    let missing = make("Alias", "'first'; nosuchalias", false);
    start(&missing).unwrap();
    wait("failure", || a.called("show_view: confirm"));
    let question = a.feature.call("question", json!({})).unwrap();
    assert_eq!((question["title"].clone(), question["confirm"].clone()), (json!("“Alias” Failed"), json!("Edit Command…")));
    assert!(question["message"].as_str().unwrap().starts_with("The command exited with code 127. If it uses an alias"));
    let detail = question["detail"].as_str().unwrap();
    assert!(detail.starts_with("first\n") && detail.contains("nosuchalias") && !detail.contains('\u{1b}'), "{detail}");
    assert_eq!(a.answer(true).unwrap()["value"], "command-editor");
    assert_eq!(a.feature.call("chosenCommand", json!({})).unwrap()["id"], json!(missing));
}

#[test]
fn one_typed_line() {
    let a = app(json!({}), &[]);
    assert!(a.feature.run("shell", "open", "  ").is_err(), "nothing was typed");
    // Runs for real where Windows PowerShell is.
    if a.feature.run("shell", "open", " echo typed ").is_err() || run::tests::shell().is_none() {
        return;
    }
    let output = || a.feature.call("output", json!({})).unwrap();
    let done = || wait("the line", || output()["state"] == json!("succeeded"));
    done();
    let first = output();
    assert!(first["log"].as_str().unwrap().contains("typed") && first["name"] == "Run Shell Command", "{first}");
    a.feature.call("rerunCommand", json!({})).unwrap();
    done();
    assert_ne!(output()["run"], first["run"], "Run Again starts the same line again");
}

#[test]
fn a_link_sets_the_volume_or_fills_a_command() {
    let a = app(json!({}), &[]);
    let ordered = |v: &[&str]| LinkInput { arguments: Some(Arguments::Ordered(v.iter().map(|v| v.to_string()).collect())), ..LinkInput::default() };
    for (typed, fits) in [("0", true), ("50%", true), (" 100 ", true), ("101", false), ("-1", false), ("NaN", false), ("loud", false)] {
        assert_eq!(a.feature.takes(SET_VOLUME, &LinkInput::text(typed)), fits, "{typed}");
    }
    assert_eq!(a.feature.run_from_link(SET_VOLUME, &ordered(&["25"])).unwrap(), Some(Outcome::Close));
    assert_eq!(*a.ops.level.lock().unwrap(), 0.25);
    assert!(a.feature.run_from_link(SET_VOLUME, &LinkInput::text("200")).is_err());
    assert_eq!(*a.ops.level.lock().unwrap(), 0.25);
    assert_eq!(a.feature.run_from_link("sys.lock-screen", &LinkInput::text("x")).unwrap(), None);

    let argument = |name: &str, is_optional: bool| json!({ "name": name, "isOptional": is_optional });
    let saved = a.feature.call("saveCommand", json!({ "name": "Greet", "command": "echo", "requiresConfirmation": true, "arguments": [argument("who", false), argument("how", true)] })).unwrap();
    let id = format!("cmd.{}", saved["id"].as_str().unwrap());
    // The command's own question still comes, now with nothing left to fill in.
    assert_eq!(a.feature.run_from_link(&id, &ordered(&["Ana"])).unwrap(), Some(Outcome::View("confirm".into())));
    assert_eq!(a.feature.run_from_link(&id, &ordered(&["", "x"])).unwrap(), Some(Outcome::Ask { id: id.clone(), values: Values::from([("1".into(), "x".into())]) }));
}
