use crate::{desk::{Desk, Open}, order, Navigation};
use niwcast_feature::{json, testing::TestHost, Feature, Outcome, Result, Value};
use std::{
    sync::{
        atomic::{AtomicU8, Ordering},
        Arc, Mutex,
    },
    thread::sleep,
    time::Duration,
};

// The first five follow Tinycast (AGPL-3.0): Tests/TinycastTests/Features/WindowSwitcher/WindowSwitchTests.swift

fn window(handle: isize, app: &str, title: &str, minimized: bool) -> Open {
    Open { handle, process: 1, app: app.into(), key: format!("C:\\{app}.exe"), title: title.into(), minimized }
}
fn handles<'a>(all: impl IntoIterator<Item = &'a Open>) -> Vec<isize> {
    all.into_iter().map(|w| w.handle).collect()
}

#[test]
fn a_window_without_a_title_shows_its_app() {
    for (title, shown) in [("Notes.md", "Notes.md"), ("", "Edge"), ("   ", "Edge")] {
        assert_eq!(order::title(&window(1, "Edge", title, false)), shown);
    }
}

#[test]
fn recent_apps_first_and_minimized_last() {
    let all = vec![window(1, "Edge", "a", false), window(2, "Mail", "b", false), window(3, "Edge", "c", false), window(4, "Edge", "d", true), window(5, "Zed", "e", true)];
    assert_eq!(handles(&order::sorted(all.clone(), 0)), [1, 3, 2, 4, 5]);
    // An always-on-top window lies above the active one, which still leads.
    assert_eq!(handles(&order::sorted(all, 2)), [2, 1, 3, 4, 5]);
}

#[test]
fn search_reads_title_and_app() {
    let all = [window(0, "Mail", "Drafts", false), window(1, "Safari", "Inbox", false), window(2, "Safari", "Inbox archive", false)];
    for (query, found) in [("", vec![0, 1, 2]), ("  ", vec![0, 1, 2]), ("Safari", vec![1, 2]), ("zzz", vec![])] {
        assert_eq!(handles(order::matching(&all, query)), found, "{query}");
    }
    assert_eq!(order::matching(&all, "Inbox")[0].handle, 1);
}

#[test]
fn at_most_two_hundred() {
    let all: Vec<Open> = (0..250).map(|n| window(n, "Edge", &format!("Tab {n}"), false)).collect();
    assert_eq!(order::matching(&all, "").len(), order::LIMIT);
    assert_eq!(order::matching(&all, "Tab").len(), order::LIMIT);
}

#[derive(Default)]
struct Fake {
    open: Mutex<Vec<Open>>,
    done: Mutex<Vec<String>>,
    held: AtomicU8,
    refuses: Mutex<bool>,
}
impl Fake {
    fn did(&self, what: &str, w: &Open) -> Result {
        if *self.refuses.lock().unwrap() {
            return Err("Windows refused".into());
        }
        self.done.lock().unwrap().push(format!("{what} {}", w.handle));
        Ok(())
    }
}
impl Desk for Fake {
    fn windows(&self) -> Vec<Open> {
        self.open.lock().unwrap().clone()
    }
    fn is_open(&self, window: &Open) -> bool {
        self.open.lock().unwrap().iter().any(|w| w.handle == window.handle)
    }
    fn switch_to(&self, w: &Open) -> Result {
        self.did("switch", w)
    }
    fn minimize(&self, w: &Open) -> Result {
        self.did("minimize", w)
    }
    fn close(&self, w: &Open) -> Result {
        self.did("close", w)
    }
    fn app_of(&self, window: isize) -> Option<String> {
        self.windows().into_iter().find(|w| w.handle == window).map(|w| w.app)
    }
    fn icon(&self, key: &str) -> Option<Vec<u8>> {
        Some(key.into())
    }
    fn held(&self) -> u8 {
        self.held.load(Ordering::SeqCst)
    }
}

fn start() -> (Arc<TestHost>, Arc<Fake>, Navigation) {
    let host = TestHost::new(std::env::temp_dir(), json!({}));
    let desk = Arc::new(Fake::default());
    *desk.open.lock().unwrap() = vec![window(1, "Edge", "News", false), window(2, "Mail", "Inbox", false), window(3, "Edge", "Shop", false)];
    let feature = Navigation::new(host.clone(), desk.clone(), Arc::new(crate::menus::pretend::Pretend::default()));
    (host, desk, feature)
}
fn press(f: &Navigation, id: &str) -> Outcome {
    f.run(id, "open", "").unwrap()
}
fn said(host: &TestHost) -> Vec<String> {
    std::mem::take(&mut host.calls.lock().unwrap())
}
fn wait(ms: u64) {
    sleep(Duration::from_millis(ms));
}
fn titles(rows: &Value) -> Vec<&str> {
    rows["windows"].as_array().unwrap().iter().map(|r| r["title"].as_str().unwrap()).collect()
}

#[test]
fn pressing_again_steps_and_letting_go_switches() {
    let (host, desk, f) = start();
    desk.held.store(2, Ordering::SeqCst);
    assert_eq!(press(&f, "switch-windows"), Outcome::View("switch".into()));
    let first = f.call("show", json!({})).unwrap();
    assert_eq!(titles(&first["rows"]), ["News", "Shop", "Inbox"]);
    assert_eq!((&first["steps"], &first["released"]), (&json!(0), &json!(false)));

    // One press only opens: letting go must not switch.
    desk.held.store(0, Ordering::SeqCst);
    wait(60);
    assert!(said(&host).is_empty());

    // Held again, one step forward and one back. Shift may come and go meanwhile.
    desk.held.store(2, Ordering::SeqCst);
    assert_eq!(press(&f, "switch-windows"), Outcome::Refresh);
    desk.held.store(2 | 4, Ordering::SeqCst);
    assert_eq!(press(&f, "switch-windows-backwards"), Outcome::Refresh);
    wait(60);
    assert_eq!(said(&host), ["emit: step 1", "emit: step -1"]);
    desk.held.store(4, Ordering::SeqCst);
    wait(60);
    assert_eq!(said(&host), ["emit: release null"]);
}

#[test]
fn presses_before_the_page_is_there_count() {
    let (host, desk, f) = start();
    desk.held.store(2, Ordering::SeqCst);
    press(&f, "switch-windows");
    press(&f, "switch-windows");
    press(&f, "switch-windows");
    desk.held.store(0, Ordering::SeqCst);
    wait(60);
    let first = f.call("show", json!({})).unwrap();
    assert_eq!((&first["steps"], &first["released"]), (&json!(2), &json!(true)));
    assert!(said(&host).is_empty());
}

#[test]
fn closing_ends_the_wait_for_the_keys() {
    let (host, desk, f) = start();
    press(&f, "switch-windows");
    let round = f.call("show", json!({})).unwrap()["round"].clone();
    desk.held.store(2, Ordering::SeqCst);
    press(&f, "switch-windows");
    f.call("hide", json!({ "round": round })).unwrap();
    desk.held.store(0, Ordering::SeqCst);
    wait(60);
    assert_eq!(said(&host), ["emit: step 1"]);
    // A late goodbye from the old page leaves the new one alone.
    assert_eq!(press(&f, "switch-windows"), Outcome::View("switch".into()));
    f.call("show", json!({})).unwrap();
    f.call("hide", json!({ "round": round })).unwrap();
    assert_eq!(press(&f, "switch-windows"), Outcome::Refresh);
}

#[test]
fn acts_on_listed_windows_only() {
    let (host, desk, f) = start();
    let act = |id: &str, action: &str| f.call("act", json!({ "id": id, "action": action }));
    let done = || std::mem::take(&mut *desk.done.lock().unwrap());
    f.call("show", json!({})).unwrap();
    assert!(act("9", "open").is_err() && act("x", "open").is_err() && act("1", "format").is_err());
    assert!(done().is_empty());

    assert_eq!(act("1", "minimize").unwrap(), "refresh");
    assert_eq!(done(), ["minimize 1"]);
    let rows = f.call("filter", json!({ "query": "" })).unwrap();
    assert_eq!(titles(&rows), ["Shop", "Inbox", "News"]);
    assert_eq!(rows["windows"][2]["minimized"], true);

    assert_eq!(act("3", "quit").unwrap(), "refresh");
    assert_eq!(done(), ["close 3", "close 1"]);
    assert!(said(&host).is_empty());
    // Already minimized ones stay as they are.
    assert_eq!(act("3", "hide").unwrap(), "close");
    assert_eq!(done(), ["minimize 3"]);
    assert_eq!(said(&host), ["hide_panel"]);
    assert_eq!(act("2", "open").unwrap(), "close");
    assert_eq!(done(), ["switch 2"]);
    assert_eq!(said(&host), ["hide_panel"]);

    assert!(f.call("icon", json!({ "key": "C:\\Mail.exe" })).unwrap().is_string());
    assert!(f.call("icon", json!({ "key": "C:\\Other.exe" })).unwrap().is_null());
    assert_eq!(f.call("appOf", json!({ "window": 2 })).unwrap(), "Mail");
    assert!(f.call("appOf", json!({ "window": 77 })).unwrap().is_null());
    *desk.refuses.lock().unwrap() = true;
    assert_eq!(act("2", "open").unwrap_err(), "Couldn’t switch to “Inbox”: Windows refused.");
    assert!(said(&host).is_empty());
}

#[test]
fn a_closed_window_leaves_the_list() {
    let (host, desk, f) = start();
    let round = f.call("show", json!({})).unwrap()["round"].clone();
    desk.open.lock().unwrap().retain(|w| w.handle != 2);
    assert_eq!(f.call("act", json!({ "id": "2", "action": "open" })).unwrap_err(), "Couldn’t reach “Inbox”. It has closed.");
    wait(500);
    assert_eq!(said(&host), ["emit: changed null"]);
    assert_eq!(titles(&f.call("filter", json!({ "query": "" })).unwrap()), ["News", "Shop"]);
    f.call("hide", json!({ "round": round })).unwrap();
    assert_eq!(f.call("filter", json!({})).unwrap()["any"], false);
}

#[test]
fn turned_off_it_offers_nothing() {
    let (host, _, f) = start();
    assert_eq!(f.commands().len(), 3);
    f.settings_changed(&json!({ "navigationEnabled": false }));
    assert!(f.commands().is_empty() && f.run("switch-windows", "open", "").is_err());
    f.settings_changed(&json!({ "navigationEnabled": false }));
    assert_eq!(said(&host), ["commands_changed"]);
}
