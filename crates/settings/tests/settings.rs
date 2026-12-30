mod demo;
use demo::{Demo, FakeSystem};
use niwcast_feature::{json, testing::TestHost, Feature, Value};
use niwcast_settings::{create_with, Settings};
use std::{fs, path::PathBuf, sync::{atomic::{AtomicUsize, Ordering}, Arc}, time::Duration};

struct Bench {
    settings: Settings,
    host: Arc<TestHost>,
    shell: Arc<Demo>,
    system: Arc<FakeSystem>,
    dir: PathBuf,
}

fn bench() -> Bench {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("niwcast-settings-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("data")).unwrap();
    let host = TestHost::new(dir.join("data"), json!({}));
    let (shell, system) = (Arc::new(Demo::new()), Arc::new(FakeSystem::default()));
    let settings = create_with(host.clone(), shell.clone(), system.clone()).unwrap();
    settings.started();
    Bench { settings, host, shell, system, dir }
}

impl Bench {
    fn call(&self, method: &str, args: Value) -> Result<Value, String> {
        self.settings.call(method, args)
    }
    fn ok(&self, method: &str, args: Value) -> Value {
        self.call(method, args).unwrap_or_else(|e| panic!("{method}: {e}"))
    }
    fn said(&self, text: &str) -> bool {
        self.host.calls.lock().unwrap().iter().any(|c| c.contains(text))
    }
    fn ran(&self, text: &str) -> bool {
        self.shell.calls.lock().unwrap().iter().any(|c| c == text)
    }
    fn bound(&self) -> Vec<String> {
        self.system.plan.lock().unwrap().bindings.iter().map(|(c, b)| format!("{c}={b}")).collect()
    }
}

#[test]
fn shortcuts_from_setting_to_running() {
    let b = bench();
    assert_eq!(b.bound(), ["niwcast:panel=Alt+Shift+Space"]);
    b.system.press("niwcast:panel");
    assert!(b.ran("toggle"));

    let set = |command: &str, text: Value| b.call("setShortcut", json!({ "command": command, "text": text }));
    set("notes-snippets:create-note", json!("ctrl+alt+n")).unwrap();
    assert!(b.bound().contains(&"notes-snippets:create-note=Ctrl+Alt+N".to_string()));
    assert_eq!(b.host.settings.lock().unwrap()["shortcuts"]["notes-snippets:create-note"], "Ctrl+Alt+N");
    b.system.press("notes-snippets:create-note");
    assert!(b.ran("run notes-snippets:create-note []"));
    assert_eq!(b.settings.shortcut("notes-snippets:create-note").unwrap(), ["Ctrl", "Alt", "N"]);

    // Used by another command, by the panel, by another program, and nonsense.
    assert!(set("app:notepad", json!("Ctrl+Alt+N")).unwrap_err().contains("Create Note"));
    assert!(set("app:notepad", json!("Alt+Shift+Space")).unwrap_err().contains("Show Launcher"));
    b.system.taken.lock().unwrap().insert("Ctrl+Alt+T".into());
    assert!(set("notes-snippets:create-note", json!("Ctrl+Alt+T")).unwrap_err().contains("another program"));
    assert_eq!(b.settings.shortcut("notes-snippets:create-note").unwrap(), ["Ctrl", "Alt", "N"]);
    assert!(set("nope:x", json!("Ctrl+Alt+Q")).is_err());
    assert!(set("app:notepad", json!("Ctrl+C")).is_err());

    // The panel's own lives in the app's settings.
    set("niwcast:panel", json!("Double-tap Ctrl")).unwrap();
    assert_eq!(b.shell.setting("general", "hotkey"), "Double-tap Ctrl");
    set("notes-snippets:create-note", Value::Null).unwrap();
    assert_eq!(b.bound(), ["niwcast:panel=Double-tap Ctrl"]);
}

#[test]
fn shortcuts_of_a_missing_feature_wait() {
    let b = bench();
    b.ok("setShortcut", json!({ "command": "ai:chat", "text": "Ctrl+Alt+J" }));
    let ai = b.shell.areas.lock().unwrap().pop().unwrap();
    b.settings.refresh();
    assert_eq!(b.bound().len(), 1);
    // Still saved, so nothing else takes it unseen.
    assert!(b.call("setShortcut", json!({ "command": "app:notepad", "text": "Ctrl+Alt+J" })).unwrap_err().contains("isn't available now"));
    b.shell.areas.lock().unwrap().push(ai);
    b.settings.refresh();
    assert_eq!(b.bound().len(), 2);
}

#[test]
fn panel_shortcut_held_by_another_program_is_reported() {
    let b = bench();
    b.system.taken.lock().unwrap().insert("Alt+Space".into());
    // As if edited by hand in settings.json.
    b.settings.settings_changed(&json!({ "shortcuts": { "niwcast:emoji": "Alt+Space", "niwcast:clipboard": "Alt+Shift+Space" } }));
    let problems = b.settings.problems();
    assert!(problems.iter().any(|p| p.contains("held by another program")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("already used by Show Launcher")), "{problems:?}");
    // It starts working once the other program lets go.
    b.system.taken.lock().unwrap().clear();
    b.ok("state", json!({}));
    assert_eq!(b.settings.problems().len(), 1);
}

#[test]
fn aliases_hiding_recording_and_hyper() {
    let b = bench();
    b.ok("setAlias", json!({ "command": "app:notepad", "text": "  np " }));
    assert_eq!(b.settings.alias("app:notepad").as_deref(), Some("np"));
    b.ok("setHidden", json!({ "command": "niwcast:emoji", "on": true }));
    assert!(b.settings.is_hidden("niwcast:emoji") && b.ran("search_changed"));
    b.ok("setHidden", json!({ "command": "niwcast:emoji", "on": false }));
    b.ok("setAlias", json!({ "command": "app:notepad", "text": "" }));
    assert!(!b.settings.is_hidden("niwcast:emoji") && b.settings.alias("app:notepad").is_none());

    b.ok("record", json!({ "on": true }));
    assert!(*b.system.paused.lock().unwrap());
    b.ok("setShortcut", json!({ "command": "app:notepad", "text": "Hyper+N" }));
    assert!(!*b.system.paused.lock().unwrap());
    b.ok("setHyper", json!({ "key": "capsLock", "quickPress": "escape", "includesShift": true }));
    assert!(b.system.plan.lock().unwrap().hyper.is_some());
    assert_eq!(b.settings.shortcut("app:notepad").unwrap(), ["Hyper", "N"]);
    assert!(b.call("setHyper", json!({ "key": "enter", "quickPress": "none", "includesShift": true })).is_err());
}

#[test]
fn settings_are_checked_and_secrets_never_shown() {
    let b = bench();
    let set = |area: &str, key: &str, value: Value| b.call("setField", json!({ "area": area, "key": key, "value": value }));
    set("notes-snippets", "fontSize", json!(20)).unwrap();
    assert_eq!(b.shell.setting("notes-snippets", "fontSize"), 20);
    assert_eq!(b.shell.setting("notes-snippets", "renderMarkdown"), true);
    for (area, key, value) in [
        ("notes-snippets", "fontSize", json!(500)), ("notes-snippets", "snippetsAction", json!("explode")),
        ("notes-snippets", "nope", json!(1)), ("nope", "x", json!(1)), ("ai", "apiKey", json!("sk-1")),
    ] {
        assert!(set(area, key, value).is_err(), "{key}");
    }
    b.ok("setSecret", json!({ "area": "ai", "key": "apiKey", "value": "sk-secret" }));
    let state = b.ok("state", json!({}));
    assert!(state["areas"].as_array().unwrap().iter().any(|a| a["id"] == "ai" && a["secrets"][0] == "apiKey"));
    assert!(!state.to_string().contains("sk-secret"));
    assert!(b.call("setSecret", json!({ "area": "ai", "key": "webSearch", "value": "x" })).is_err());
}

#[test]
fn backup_leaves_private_things_out_and_restores_the_rest() {
    let b = bench();
    b.ok("setShortcut", json!({ "command": "app:notepad", "text": "Ctrl+Alt+P" }));
    b.ok("setSecret", json!({ "area": "ai", "key": "apiKey", "value": "sk-secret" }));
    b.ok("setField", json!({ "area": "notes-snippets", "key": "fontSize", "value": 22 }));
    let file = b.dir.join("Niwcast.niwcast");
    b.system.picks.lock().unwrap().push(file.clone());
    let made = b.ok("exportBackup", json!({ "categories": ["settings", "notes-snippets/notes"] }));
    assert_eq!(made["name"], "Niwcast.niwcast");

    let other = bench();
    for key in ["enableNotes", "renderMarkdown"] {
        other.ok("setField", json!({ "area": "notes-snippets", "key": key, "value": false }));
    }
    other.system.picks.lock().unwrap().push(file);
    let found = other.ok("chooseBackup", json!({}));
    let kinds: Vec<&String> = found["categories"].as_object().unwrap().keys().collect();
    assert_eq!(kinds, ["notes-snippets/notes", "settings", "shortcuts"]);
    let report = other.ok("importBackup", json!({ "categories": ["settings", "notes-snippets/notes"] }));
    assert_eq!(report["skipped"], json!([]));
    assert_eq!(other.settings.shortcut("app:notepad").unwrap(), ["Ctrl", "Alt", "P"]);
    assert_eq!(other.shell.setting("notes-snippets", "fontSize"), 22);
    assert_eq!(other.shell.setting("notes-snippets", "renderMarkdown"), true);
    // A file never switches a feature on.
    assert_eq!(other.shell.setting("notes-snippets", "enableNotes"), false);
    assert!(!other.shell.secrets.lock().unwrap().contains("ai/apiKey"));

    // Cancelled pickers and unusable files.
    assert_eq!(other.ok("chooseBackup", json!({})), Value::Null);
    other.system.picks.lock().unwrap().push(other.dir.join("missing"));
    assert!(other.call("chooseBackup", json!({})).is_err());
}

#[test]
fn importing_something_that_runs_asks_first() {
    let b = bench();
    b.shell.items.lock().unwrap().get_mut("niwcast/custom-commands").unwrap().insert("c".into(), json!({ "run": "x" }));
    let file = b.dir.join("b.niwcast");
    b.system.picks.lock().unwrap().extend([file.clone(), file]);
    let categories = json!(["niwcast/custom-commands"]);
    b.ok("exportBackup", json!({ "categories": categories }));
    b.ok("chooseBackup", json!({}));
    assert_eq!(b.ok("importBackup", json!({ "categories": categories })), json!({ "confirm": true }));
    let report = b.ok("importBackup", json!({ "categories": categories, "confirmed": true }));
    assert_eq!(report["applied"][0][1], 1);
}

#[test]
fn links_ask_and_remember() {
    let b = bench();
    b.settings.open_link("niwcast://search?text=2%2B2");
    assert!(b.ran("panel [2+2]"));
    b.settings.open_link("niwcast://command/notes-snippets/create-note?text=hi");
    assert!(b.said("open_window: link") && !b.ran("run notes-snippets:create-note [hi]"));
    let first = b.ok("link", json!({}));
    assert_eq!((&first["title"], &first["text"]), (&json!("Create Note"), &json!("hi")));
    // A second link replaces it, and an answer meant for the first does nothing.
    b.settings.open_link("niwcast://command/niwcast/emoji");
    assert!(b.call("answerLink", json!({ "id": first["id"], "answer": "always" })).is_err());
    let second = b.ok("link", json!({}));
    b.ok("answerLink", json!({ "id": second["id"], "answer": "always" }));
    assert!(b.ran("run niwcast:emoji []"));
    b.shell.calls.lock().unwrap().clear();
    b.settings.open_link("niwcast://command/niwcast/emoji");
    assert!(b.ran("run niwcast:emoji []"));
    // The same command with text still asks.
    b.settings.open_link("niwcast://command/niwcast/emoji?text=x");
    assert!(!b.ran("run niwcast:emoji [x]"));
    let state = b.ok("state", json!({}));
    b.ok("removeLink", json!({ "key": state["links"][0]["key"] }));
    assert_eq!(b.ok("state", json!({}))["links"], json!([]));
    for bad in ["niwcast://command/niwcast/quit", "niwcast://command/nope/x"] {
        b.settings.open_link(bad);
        assert_eq!(b.ok("link", json!({}))["text"], "x");
    }
}

#[test]
fn sync_between_two_pcs() {
    let (a, b) = (bench(), bench());
    let folder = a.dir.join("cloud");
    fs::create_dir_all(&folder).unwrap();
    assert!(a.call("setSync", json!({ "on": true })).is_err());
    a.ok("setAlias", json!({ "command": "app:notepad", "text": "np" }));
    for pc in [&a, &b] {
        pc.system.picks.lock().unwrap().push(folder.clone());
        pc.ok("chooseSyncFolder", json!({}));
        pc.ok("setSync", json!({ "on": true }));
        wait(|| !pc.ok("state", json!({}))["sync"]["last"].is_null());
    }
    wait(|| b.settings.alias("app:notepad").as_deref() == Some("np"));
    let mut everything = String::new();
    for file in fs::read_dir(folder.join("Niwcast Sync/items")).unwrap() {
        everything += &fs::read_to_string(file.unwrap().path()).unwrap();
    }
    // Clipboard history stays home until chosen.
    assert!(everything.contains("Ideas") && !everything.contains("hunter2"));
    a.ok("setSyncCategory", json!({ "id": "niwcast/clipboard", "on": true }));
    assert!(a.call("setSyncCategory", json!({ "id": "niwcast/custom-commands", "on": true })).is_err());
    let count = || fs::read_dir(folder.join("Niwcast Sync/items")).unwrap().count();
    let before = everything.matches("\"schema\"").count();
    wait(|| count() > before);
    let state = b.ok("state", json!({}));
    assert_eq!(state["sync"]["devices"].as_array().unwrap().len(), 2);
    a.ok("deleteSyncData", json!({}));
    assert!(!folder.join("Niwcast Sync").exists());
}

fn wait(done: impl Fn() -> bool) {
    for _ in 0..100 {
        if done() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("waited too long");
}

#[test]
fn welcome_shows_once_and_updates_say_so() {
    let b = bench();
    assert!(b.said("open_window: welcome"));
    b.ok("finishWelcome", json!({}));
    assert!(b.said("close_window: welcome") && b.ran("panel []"));
    b.host.calls.lock().unwrap().clear();
    let again = create_with(b.host.clone(), b.shell.clone(), b.system.clone()).unwrap();
    again.started();
    assert!(!b.said("open_window: welcome"));
    assert!(b.call("checkUpdates", json!({})).unwrap_err().contains("aren't set up yet"));
    for command in b.settings.commands() {
        b.settings.run(&command.id, "open", "").unwrap();
    }
    assert!(b.call("nope", json!({})).is_err() && b.call("setField", json!([])).is_err());
    b.settings.stop();
}
