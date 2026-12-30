use super::{pretend::*, system::Trouble, COMMAND, EXCLUDED};
use crate::{desk::{Desk, Open}, Navigation};
use niwcast_feature::{json, testing::TestHost, Feature, Outcome, Result, Value};
use std::sync::Arc;

struct NoDesk;
impl Desk for NoDesk {
    fn windows(&self) -> Vec<Open> {
        vec![]
    }
    fn is_open(&self, _: &Open) -> bool {
        false
    }
    fn switch_to(&self, _: &Open) -> Result {
        Ok(())
    }
    fn minimize(&self, _: &Open) -> Result {
        Ok(())
    }
    fn close(&self, _: &Open) -> Result {
        Ok(())
    }
    fn app_of(&self, _: isize) -> Option<String> {
        None
    }
    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn held(&self) -> u8 {
        0
    }
}

fn start(settings: Value) -> (Arc<TestHost>, Arc<Pretend>, Navigation) {
    let (host, app) = (TestHost::new(std::env::temp_dir(), settings), Arc::new(Pretend::default()));
    let feature = Navigation::new(host.clone(), Arc::new(NoDesk), app.clone());
    (host, app, feature)
}
fn load(it: &Navigation) -> Value {
    it.call("menus.load", Value::Null).unwrap()
}
fn did(app: &Pretend) -> Vec<String> {
    app.did.lock().unwrap().clone()
}

#[test]
fn lists_searches_and_presses() {
    let (host, app, it) = start(json!({}));
    assert_eq!(it.run(COMMAND, "open", "").unwrap(), Outcome::View("menus".into()));
    let list = load(&it);
    assert_eq!((list["name"].as_str(), list["items"].as_array().unwrap().len()), (Some("Text Editor"), 11));
    assert_eq!(list["items"][2], json!({ "title": "Save As...", "parents": ["File"], "keys": ["Ctrl", "Shift", "S"], "opens": false }));
    let found = it.call("menus.find", json!({ "turn": list["turn"], "query": "export" })).unwrap();
    assert_eq!(found, json!([10, 3, 4]));
    it.call("menus.activate", json!({ "turn": list["turn"], "index": 3 })).unwrap();
    assert_eq!(did(&app), ["read", "press File → Export As → PDF"]);
    let calls = host.calls.lock().unwrap().clone();
    assert!(calls.contains(&"hide_panel".into()) && !calls.iter().any(|c| c.starts_with("toast")));
    // The log never says what a menu holds.
    assert!(!calls.iter().any(|c| c.contains("PDF") || c.contains("Text Editor")), "{calls:?}");
}

#[test]
fn an_excluded_app_is_never_read() {
    let (_, app, it) = start(json!({ EXCLUDED: "keepass.exe; Editor.EXE" }));
    assert_eq!(load(&it)["message"], "Menu search is turned off for Text Editor");
    assert!(did(&app).is_empty());
}

#[test]
fn an_app_excluded_after_reading_is_not_pressed() {
    let (host, app, it) = start(json!({}));
    let list = load(&it);
    *host.settings.lock().unwrap() = json!({ EXCLUDED: "editor.exe" });
    it.call("menus.activate", json!({ "turn": list["turn"], "index": 0 })).unwrap();
    assert_eq!(did(&app), ["read"]);
}

#[test]
fn an_old_list_presses_nothing() {
    let (_, app, it) = start(json!({}));
    let old = load(&it);
    let new = load(&it);
    let press = |turn: &Value, index: u64| it.call("menus.activate", json!({ "turn": turn, "index": index }));
    assert!(press(&old["turn"], 0).is_err() && press(&new["turn"], 99).is_err());
    // A late goodbye from the old page leaves the new list alone.
    it.call("menus.forget", json!({ "turn": old["turn"] })).unwrap();
    assert!(press(&new["turn"], 0).is_ok());
    it.call("menus.forget", json!({ "turn": new["turn"] })).unwrap();
    assert!(press(&new["turn"], 0).is_err());
    assert_eq!(it.call("menus.find", json!({ "turn": new["turn"], "query": "new" })).unwrap(), json!([]));
    assert_eq!(did(&app), ["read", "read", "press File → New"]);
}

#[test]
fn says_why_there_is_nothing() {
    let (_, app, it) = start(json!({}));
    for (trouble, message) in [
        (Trouble::NoMenu, "Text Editor has no menu bar to search"),
        (Trouble::Elevated, "Text Editor runs as administrator"),
        (Trouble::Busy, "Text Editor is waiting for an answer"),
        (Trouble::NotResponding, "Text Editor isn't responding"),
    ] {
        *app.menus.lock().unwrap() = Err(trouble);
        assert_eq!(load(&it)["message"], message);
    }
    *app.menus.lock().unwrap() = Ok(vec![menu("File", vec![])]);
    assert_eq!(load(&it)["message"], "Text Editor has no menu bar to search");
    app.front.lock().unwrap().as_mut().unwrap().own = true;
    assert_eq!(load(&it)["message"], "Niwcast has no menu to search");
    *app.front.lock().unwrap() = None;
    assert_eq!(load(&it)["message"], "No application to search");
}

#[test]
fn offers_closed_menus_and_says_so() {
    let (_, app, it) = start(json!({}));
    *app.menus.lock().unwrap() = Ok(vec![closed("File"), closed("Edit")]);
    let list = load(&it);
    assert_eq!(list["note"], "Text Editor only shows what is in a menu once it is open. Pick one to open it.");
    it.call("menus.activate", json!({ "turn": list["turn"], "index": 1 })).unwrap();
    assert_eq!(did(&app), ["read", "open Edit"]);
}

#[test]
fn a_failed_press_is_told_after_the_panel_closes() {
    let (host, app, it) = start(json!({}));
    let list = load(&it);
    *app.refuses.lock().unwrap() = Some(Trouble::Changed);
    it.call("menus.activate", json!({ "turn": list["turn"], "index": 0 })).unwrap();
    let last = host.calls.lock().unwrap().last().cloned().unwrap();
    assert_eq!(last, "toast: Couldn't choose “New”. The menu changed since it was read. Search again.");
}

#[test]
fn navigation_turned_off_takes_it_along() {
    let (_, _, it) = start(json!({}));
    assert!(it.commands().iter().any(|c| c.id == COMMAND));
    it.settings_changed(&json!({ "navigationEnabled": false }));
    assert!(it.commands().is_empty() && it.run(COMMAND, "open", "").is_err());
}
