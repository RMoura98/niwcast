mod demo;
use demo::{Demo, FakeSystem};
use niwcast_feature::{json, testing::TestHost, Feature, Value};
use niwcast_settings::shell::Shell as _;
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
    bench_with(None)
}

fn bench_with(source: Option<niwcast_settings::updates::Source>) -> Bench {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!("niwcast-settings-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("data")).unwrap();
    let host = TestHost::new(dir.join("data"), json!({}));
    let (shell, system) = (Arc::new(Demo::new()), Arc::new(FakeSystem::default()));
    let settings = create_with(host.clone(), shell.clone(), system.clone(), source).unwrap();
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
    assert_eq!(b.bound(), ["niwcast:panel=Alt+Space"]);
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
    assert!(set("app:notepad", json!("Alt+Space")).unwrap_err().contains("Show Launcher"));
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
fn panel_shortcut_held_by_another_program_gets_a_stand_in() {
    let b = bench();
    b.system.taken.lock().unwrap().insert("Alt+Space".into());
    // As at the next start, with Raycast running.
    b.settings.settings_changed(&json!({ "shortcuts": { "niwcast:emoji": "Ctrl+Alt+E" } }));
    b.system.taken.lock().unwrap().insert("Ctrl+Alt+E".into());
    b.ok("setShortcut", json!({ "command": "app:notepad", "text": "Ctrl+Alt+N" }));
    b.settings.started();
    assert!(b.bound().contains(&"niwcast:panel-stand-in=Alt+Shift+Space".into()), "{:?}", b.bound());
    b.system.press("niwcast:panel-stand-in");
    assert!(b.ran("toggle"));
    assert_eq!(b.settings.shortcut("niwcast:panel").unwrap(), ["Alt", "Shift", "Space"]);
    let panel = b.ok("state", json!({}))["shortcuts"]["niwcast:panel"].clone();
    assert_eq!((&panel["text"], &panel["now"]), (&json!("Alt+Space"), &json!(["Alt", "Shift", "Space"])));
    assert!(panel["problem"].as_str().unwrap().contains("Alt+Shift+Space opens Niwcast until it's free"), "{panel}");
    let told = || b.host.calls.lock().unwrap().iter().filter(|c| c.contains("for now")).count();
    assert_eq!(told(), 1);
    b.settings.started();
    assert_eq!(told(), 1, "said once");
    // Recording lets go of every key, which must not look as if Alt+Space were free.
    b.ok("record", json!({ "on": true }));
    b.ok("state", json!({}));
    assert_eq!(b.settings.shortcut("niwcast:panel").unwrap(), ["Alt", "Shift", "Space"]);
    b.ok("record", json!({ "on": false }));
    // It comes back once the other program lets go.
    b.system.taken.lock().unwrap().clear();
    b.ok("state", json!({}));
    assert_eq!(b.settings.shortcut("niwcast:panel").unwrap(), ["Alt", "Space"]);
    assert!(!b.bound().iter().any(|x| x.contains("stand-in")));
    assert!(b.settings.problems().is_empty());
}

#[test]
fn the_panel_takes_its_keys_back_by_itself() {
    let b = bench();
    b.system.taken.lock().unwrap().insert("Alt+Space".into());
    b.settings.settings_changed(&json!({ "shortcuts": { "niwcast:emoji": "Ctrl+Alt+E" } }));
    assert_eq!(b.settings.shortcut("niwcast:panel").unwrap(), ["Alt", "Shift", "Space"]);
    b.system.taken.lock().unwrap().clear();
    for _ in 0..80 {
        if b.said("Alt+Space opens Niwcast now.") {
            assert_eq!(b.settings.shortcut("niwcast:panel").unwrap(), ["Alt", "Space"]);
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("still the stand-in");
}

#[test]
fn a_stand_in_never_takes_a_command_s_keys() {
    let b = bench();
    b.system.taken.lock().unwrap().insert("Alt+Space".into());
    // As if edited by hand in settings.json.
    b.settings.settings_changed(&json!({ "shortcuts": { "niwcast:emoji": "Alt+Space", "niwcast:clipboard": "Alt+Shift+Space" } }));
    let problems = b.settings.problems();
    assert!(problems.iter().any(|p| p.contains("can't open Show Launcher")), "{problems:?}");
    assert!(problems.iter().any(|p| p.contains("already used by Show Launcher")), "{problems:?}");
    assert!(b.bound().contains(&"niwcast:clipboard=Alt+Shift+Space".into()));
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
    b.ok("setField", json!({ "area": "general", "key": "clipboardHistory", "value": false }));
    b.ok("setLanguage", json!({ "language": "pt" }));
    b.ok("setLaunchAtLogin", json!({ "on": true }));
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
    // These are the person's choice, and none of them is a consent.
    assert_eq!(other.shell.setting("general", "clipboardHistory"), false);
    assert_eq!(other.settings.language(), "pt");
    assert!(*other.system.login.lock().unwrap());
    // A file never switches on a feature it isn't known to be harmless for.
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
    b.shell.items.lock().unwrap().get_mut("niwcast/custom-commands").unwrap().insert("c".into(), json!({ "name": "Clean Up" }));
    b.ok("setShortcut", json!({ "command": "app:notepad", "text": "Ctrl+Alt+P" }));
    let file = b.dir.join("b.niwcast");
    b.system.picks.lock().unwrap().extend([file.clone(), file]);
    let categories = json!(["niwcast/custom-commands", "shortcuts"]);
    b.ok("exportBackup", json!({ "categories": categories }));
    b.ok("chooseBackup", json!({}));
    let ask = b.ok("importBackup", json!({ "categories": categories }));
    assert_eq!((&ask["confirm"], &ask["commands"]), (&json!(true), &json!(["Clean Up"])));
    assert!(ask["shortcuts"].as_array().unwrap().contains(&json!(["Notepad", "Ctrl+Alt+P"])));
    let report = b.ok("importBackup", json!({ "categories": categories, "confirmed": true }));
    assert_eq!(report["applied"][0][1], 1);
}

#[test]
fn links_ask_and_remember() {
    let b = bench();
    let clear = || {
        b.shell.calls.lock().unwrap().clear();
        b.host.calls.lock().unwrap().clear();
    };
    let answer = |answer: &str| {
        let link = b.ok("link", json!({}));
        b.ok("answerLink", json!({ "id": link["id"], "answer": answer }));
        link
    };
    // Only opening a screen never asks.
    b.settings.open_link("niwcast://");
    b.settings.open_link("niwcast://command/niwcast/clipboard");
    assert!(b.ran("panel []") && b.ran("run niwcast:clipboard []") && !b.said("open_window: link"));

    // Text a page chose always asks, also for the main search.
    b.settings.open_link("niwcast://search?text=2%2B2");
    assert!(b.said("open_window: link") && !b.ran("panel [2+2]"));
    let asked = answer("once");
    assert_eq!((&asked["title"], &asked["text"]), (&json!("Show Launcher"), &json!("2+2")));
    assert!(b.ran("panel [2+2]"));
    b.settings.open_link("niwcast://command/notes-snippets/create-note?text=hi");
    let asked = answer("no");
    assert_eq!((&asked["title"], &asked["text"]), (&json!("Create Note"), &json!("hi")));
    assert!(!b.ran("run notes-snippets:create-note with hi"));

    // What acts outside Niwcast asks without text too, and a second link can't take the question's place.
    b.settings.open_link("niwcast://command/files-system/lock");
    b.settings.open_link("niwcast://command/app/notepad");
    assert_eq!(b.ok("link", json!({}))["title"], "Lock Screen");
    assert!(b.call("answerLink", json!({ "id": 0, "answer": "always" })).is_err());
    answer("always");
    assert!(b.ran("run files-system:lock []") && !b.ran("run app:notepad []"));
    clear();
    b.settings.open_link("niwcast://command/files-system/lock");
    assert!(b.ran("run files-system:lock []") && !b.said("open_window: link"));
    // The same command with text still asks.
    b.settings.open_link("niwcast://command/files-system/lock?text=x");
    assert!(!b.ran("run files-system:lock with x"));
    // Closing the question some other way is a no, and lets the next one in.
    b.settings.window_closed("link");
    b.settings.open_link("niwcast://command/app/notepad");
    assert_eq!(answer("no")["title"], "Notepad");

    let state = b.ok("state", json!({}));
    assert_eq!(state["links"][0]["title"], "Lock Screen");
    b.ok("removeLink", json!({ "key": state["links"][0]["key"] }));
    assert_eq!(b.ok("state", json!({}))["links"], json!([]));
}

#[test]
fn links_that_cannot_run_say_so_before_asking() {
    let b = bench();
    for bad in [
        "niwcast://command/niwcast/quit", "niwcast://command/nope/x", "niwcast://settings/nope", "niwcast://command/niwcast/emoji?arguments={",
        "niwcast://command/niwcast/emoji?text=refused", "niwcast://command/quicklinks/link.x",
    ] {
        b.host.calls.lock().unwrap().clear();
        b.settings.open_link(bad);
        assert!(b.said("toast: Niwcast can’t open this link") && b.ok("link", json!({})).is_null(), "{bad}");
    }
    b.settings.open_link("niwcast://command/quicklinks/create");
    assert!(b.said("toast: “Create Quicklink” is turned off"));
    // Turned off while the question was open.
    b.settings.open_link("niwcast://command/niwcast/emoji?text=x");
    let id = b.ok("link", json!({}))["id"].clone();
    b.shell.areas.lock().unwrap().iter_mut().for_each(|a| a.commands.retain(|c| c.id != "emoji"));
    b.ok("answerLink", json!({ "id": id, "answer": "once" }));
    assert!(b.said("toast: “Search Emoji & Symbols” is turned off") && !b.ran("run niwcast:emoji with x"));
}

#[test]
fn links_from_quicklinks_and_sign_in() {
    let b = bench();
    // The person made the quicklink, so it runs at once. One that opened a quicklink could open itself forever.
    b.ok("openOwnLink", json!({ "url": "niwcast://command/files-system/lock" }));
    b.ok("openOwnLink", json!({ "url": "niwcast://search?text=a" }));
    assert!(b.ran("run files-system:lock []") && b.ran("panel [a]") && !b.said("open_window: link"));
    assert!(b.call("openOwnLink", json!({ "url": "niwcast://command/quicklinks/link.x" })).unwrap_err().contains("another quicklink"));

    // The one-time code goes to the extensions area and nowhere else.
    b.settings.open_link("niwcast://oauth/?code=secret&state=s");
    assert!(b.said("toast: Niwcast can’t open this link") && !b.said("ask: extensions"), "this version has no extensions");
    b.shell.areas.lock().unwrap().push(niwcast_settings::shell::Area { id: "extensions".into(), ..Default::default() });
    b.settings.open_link("niwcast://oauth/?code=secret&state=s");
    assert!(b.said("ask: extensions signInReturned") && !b.said("open_window: link") && !b.said("secret") && !b.ran("panel []"));
    b.settings.open_link("niwcast://chat/a-1");
    assert!(b.said("toast: “AI Chat” is turned off") && !b.said("ask: ai openChat"));

    b.settings.copy_link("files-system:lock").unwrap();
    assert!(b.said("copy_text: niwcast://command/files-system/lock") && b.said("toast: Deeplink copied"));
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
    let again = create_with(b.host.clone(), b.shell.clone(), b.system.clone(), None).unwrap();
    again.started();
    assert!(!b.said("open_window: welcome"));
    assert!(b.call("checkUpdates", json!({})).unwrap_err().contains("aren't set up yet"));
    for command in b.settings.commands() {
        b.settings.run(&command.id, "open", "").unwrap();
    }
    assert!(b.call("nope", json!({})).is_err() && b.call("setField", json!([])).is_err());
    b.settings.stop();
}

#[test]
fn an_update_is_found_checked_and_started() {
    let b = bench_with(Some(demo::release_server("9.8.7", false)));
    let stage = |wanted: &str| {
        for _ in 0..400 {
            let update = b.ok("state", json!({}))["update"].clone();
            if update["stage"] == wanted {
                return update;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("never {wanted}: {}", b.ok("state", json!({}))["update"]);
    };
    // The daily look finds it without being asked, and says so once.
    b.ok("syncNow", json!({}));
    assert_eq!(stage("available")["version"], "9.8.7");
    assert!(b.said("Niwcast 9.8.7 is available"));
    assert_eq!(b.settings.update().as_deref(), Some("9.8.7"));

    assert!(b.call("downloadUpdate", json!({})).unwrap_err().contains("wasn't installed"));
    *b.system.installed.lock().unwrap() = true;
    assert!(b.call("installUpdate", json!({})).is_err(), "nothing has been checked yet");
    b.ok("downloadUpdate", json!({}));
    b.ok("cancelUpdate", json!({}));
    stage("available");
    b.ok("downloadUpdate", json!({}));
    stage("ready");
    assert!(b.system.setups.lock().unwrap().is_empty(), "nothing runs until the person says so");
    b.ok("installUpdate", json!({}));
    let setups = b.system.setups.lock().unwrap().clone();
    assert_eq!(fs::metadata(&setups[0]).unwrap().len(), 3_000_000);
    assert!(b.ran("run niwcast:quit []"));
}

#[test]
fn a_changed_setup_file_is_never_run() {
    let b = bench_with(Some(demo::release_server("9.8.7", true)));
    *b.system.installed.lock().unwrap() = true;
    b.ok("checkUpdates", json!({}));
    for _ in 0..400 {
        if b.call("downloadUpdate", json!({})).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    for _ in 0..400 {
        let update = b.ok("state", json!({}))["update"].clone();
        if update["stage"] == "failed" {
            assert!(update["message"].as_str().unwrap().contains("isn't signed by Niwcast"));
            assert!(b.call("installUpdate", json!({})).is_err());
            assert_eq!(fs::read_dir(b.dir.join("data/update")).unwrap().count(), 0, "the file is gone");
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("it was not refused");
}

#[test]
fn updates_stay_off_without_a_source() {
    let b = bench();
    assert_eq!(b.ok("state", json!({}))["updates"], false);
    for call in ["checkUpdates", "downloadUpdate", "installUpdate"] {
        assert!(b.call(call, json!({})).is_err(), "{call}");
    }
}

#[test]
fn raycast_shortcuts_need_a_reading_chosen_by_the_person() {
    let b = bench();
    let file = b.dir.join("x.rayconfig");
    fs::write(&file, demo::raycast_export(&demo::raycast_payload(), "pass")).unwrap();
    b.system.picks.lock().unwrap().push(file);
    b.ok("chooseRaycast", json!({}));
    let ask = |reading: Value| b.ok("importRaycast", json!({ "passphrase": "pass", "categories": ["shortcuts"], "reading": reading }));
    let readings = ask(Value::Null)["readings"].clone();
    assert_eq!(readings[0]["id"], "windows");
    assert_eq!(readings[0]["examples"][0], json!(["Show Launcher", "Alt+Space"]));
    assert_eq!(readings[0]["examples"][1], json!(["Clipboard History", "Ctrl+Shift+V"]));
    assert_eq!(b.bound().len(), 1, "asking changes nothing");

    b.ok("setShortcut", json!({ "command": "niwcast:panel", "text": "Alt+Shift+Space" }));
    b.system.taken.lock().unwrap().insert("Alt+Space".into());
    let report = ask(json!("windows"));
    assert_eq!(report["applied"], json!([["Shortcuts", 2]]));
    let notes = report["skipped"].to_string();
    assert!(notes.contains("held by another program") && notes.contains("doesn't have: Left Half"), "{notes}");
    let bound = b.bound();
    assert!(bound.contains(&"niwcast:panel=Alt+Shift+Space".into()), "the panel keeps a shortcut that works");
    assert!(notes.contains("Choose another shortcut"), "{notes}");
    assert!(bound.contains(&"niwcast:clipboard=Ctrl+Shift+V".into()) && bound.contains(&"app:notepad=Ctrl+Alt+N".into()));
    // "None of these" leaves everything as it is.
    assert!(ask(json!("none"))["skipped"].to_string().contains("couldn't be read"));
}

#[test]
fn a_raycast_export_brings_its_items_over() {
    let b = bench();
    let file = b.dir.join("y.rayconfig");
    fs::write(&file, demo::raycast_export(&demo::raycast_payload(), "pass")).unwrap();
    b.system.picks.lock().unwrap().push(file);
    b.ok("chooseRaycast", json!({}));
    let ask = || b.ok("importRaycast", json!({ "passphrase": "pass", "categories": ["snippets", "quicklinks", "clipboard", "aliases", "favorites", "settings"], "reading": null }));
    b.shell.import("niwcast", "favorites", "launcher", Some(&json!(["app:calculator"]))).unwrap();
    let report = ask();
    assert_eq!(report["applied"], json!([["Snippets", 1], ["Quicklinks", 2], ["Clipboard History", 2], ["Aliases", 1], ["Favorites", 2], ["Settings", 1]]));
    let notes = report["skipped"].to_string();
    assert!(notes.contains("isn't installed here: 1") && notes.contains("1 copied pictures") && notes.contains("doesn't have: Left Half"), "{notes}");
    let items = |collection: &str| b.shell.items.lock().unwrap()[&format!("niwcast/{collection}")].clone();
    assert_eq!(items("favorites")["launcher"], json!(["app:calculator", "app:notepad", "cmd:clipboard"]));
    let clips = items("clipboard");
    assert_eq!(clips.len(), 3);
    assert!(clips.iter().filter(|(id, _)| id.starts_with("raycast-")).all(|(_, c)| c["createdAt"].as_u64().unwrap() > 0));
    let links = b.shell.items.lock().unwrap()["quicklinks/quicklinks"].clone();
    let with: Vec<&Value> = links.values().map(|l| &l["openWith"]).collect();
    assert!(with.contains(&&json!("C:\\Apps\\Notepad.lnk")) && with.contains(&&Value::Null), "only an installed app is kept: {with:?}");
    // Again adds nothing.
    ask();
    assert_eq!((items("clipboard").len(), items("favorites")["launcher"].as_array().unwrap().len()), (3, 3));
}

#[test]
fn an_item_is_switched_off_or_deleted() {
    let b = bench();
    b.shell.import("niwcast", "custom-commands", "a", Some(&json!({ "name": "A", "isEnabled": true }))).unwrap();
    let args = |on: Value| json!({ "area": "niwcast", "collection": "custom-commands", "key": "a", "on": on });
    b.ok("setItem", args(json!(false)));
    assert_eq!(b.ok("items", args(Value::Null)), json!({ "a": { "name": "A", "isEnabled": false } }));
    b.ok("setItem", args(Value::Null));
    assert_eq!(b.ok("items", args(Value::Null)), json!({}));
    assert!(b.settings.call("setItem", args(json!(true))).is_err());
}

#[test]
fn lists_languages_and_running_a_command() {
    let b = bench();
    let list = |b: &Bench| b.shell.setting("files-system", "fileSearchScopes");
    b.system.picks.lock().unwrap().extend([PathBuf::from("/d/work"), PathBuf::from("/d/WORK"), PathBuf::from("/a;b")]);
    let add = || b.call("addToList", json!({ "area": "files-system", "key": "fileSearchScopes", "kind": "folder" }));
    assert!(add().is_err(), "a semicolon would split it in two");
    add().unwrap();
    add().unwrap();
    assert_eq!(list(&b), "~; /d/WORK");
    b.ok("setLanguage", json!({ "language": "pt" }));
    assert_eq!(b.settings.language(), "pt");
    assert!(b.call("setLanguage", json!({ "language": "xx" })).is_err());
    b.ok("runCommand", json!({ "command": "niwcast:clipboard" }));
    assert!(b.ran("run niwcast:clipboard []"));
    assert!(b.call("runCommand", json!({ "command": "niwcast:nothing" })).is_err());
}
