//! The parts of Tinycast's QuicklinkCoordinatorTests.swift that apply here, and what Niwcast adds.
mod common;

use common::Demo;
use niwcast_feature::{json, testing::TestHost, Arguments, Context, Feature, LinkInput, Outcome, Value, Values};
use niwcast_quicklinks::{adopt, command_id, create_with};
use std::{fs, path::PathBuf, sync::Arc};

struct Bench {
    host: Arc<TestHost>,
    system: Arc<Demo>,
    it: Box<dyn Feature>,
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("niwcast-quicklinks-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn start(dir: PathBuf, settings: Value) -> Bench {
    let (host, system) = (TestHost::new(dir, settings), Arc::new(Demo::default()));
    let it = create_with(host.clone(), system.clone());
    Bench { host, system, it }
}

fn bench(name: &str, links: Value) -> Bench {
    let dir = folder(name);
    fs::write(dir.join("quicklinks.json"), links.to_string()).unwrap();
    start(dir, json!({}))
}

impl Bench {
    fn call(&self, method: &str, args: Value) -> Value {
        self.it.call(method, args).unwrap()
    }
    fn names(&self) -> Vec<String> {
        let list = self.call("list", Value::Null);
        list["links"].as_array().unwrap().iter().map(|l| l["name"].as_str().unwrap().into()).collect()
    }
    fn opened(&self) -> Vec<String> {
        std::mem::take(&mut self.system.opened.lock().unwrap())
    }
    fn said(&self, what: &str) -> bool {
        self.host.calls.lock().unwrap().iter().any(|c| c == what)
    }
    fn saved(&self) -> String {
        fs::read_to_string(self.host.dir.join("quicklinks.json")).unwrap()
    }
    fn draft(&self, changes: Value) -> Result<Value, String> {
        let mut draft = json!({ "id": null, "name": "New", "link": "example.com", "alias": null, "icon": null,
            "openWith": null, "showsInRootSearch": true, "pinned": false });
        for (key, value) in changes.as_object().unwrap() {
            draft[key] = value.clone();
        }
        self.it.call("save", draft)
    }
}

fn asks(id: &str, values: &[(&str, &str)]) -> Outcome {
    Outcome::Ask { id: id.into(), values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
}

const SEARCH: &str = "https://s.example.com/?q={argument}";

#[test]
fn a_first_run_has_the_starter_list_and_a_file() {
    let b = start(folder("first"), json!({}));
    assert_eq!(b.names(), ["Search GitHub", "Search Google", "Search Wikipedia", "Search YouTube"]);
    assert!(b.saved().contains("Search GitHub"));
    let commands: Vec<String> = b.it.commands().into_iter().map(|c| c.id).collect();
    assert_eq!(commands[..5], ["search", "create", "import", "export", "link.search-github"]);
}

#[test]
fn a_command_id_stays_plain_and_different() {
    assert_eq!(command_id("quicklink:search-google"), "link.search-google");
    let (a, b) = (command_id("quicklink:café"), command_id("quicklink:cafè"));
    assert_ne!(a, b);
    assert!(a.is_ascii());
}

#[test]
fn opening_fills_the_first_needed_field_or_asks() {
    let b = bench("open", json!([
        { "name": "One", "link": SEARCH },
        { "name": "Two", "link": "https://m.example.com/{argument name=\"to\" default=\"x\"}/{argument name=\"from\"}/{argument name=\"via\"}" },
    ]));
    assert_eq!(b.it.run("quicklink:one", "open", " rust traits "), Ok(Outcome::Close));
    assert_eq!(b.opened(), ["https://s.example.com/?q=rust%20traits|-|web"]);
    assert_eq!(b.it.run("quicklink:two", "open", "lisbon"), Ok(asks("quicklink:two", &[("from", "lisbon")])));
    let typed = |to: &str| Values::from([("to".into(), to.into()), ("from".into(), "a".into()), ("via".into(), "b".into())]);
    assert_eq!(b.it.run_with("quicklink:two", "open", "", &typed("y")), Ok(Outcome::Close));
    assert_eq!(b.it.run_with("quicklink:two", "default-app", "", &typed("z")), Ok(Outcome::Close));
    assert_eq!(b.opened(), ["https://m.example.com/y/a/b|-|web", "https://m.example.com/z/a/b|-|web"]);
    b.call("open", json!({ "id": "quicklink:two", "values": { "to": "", "from": "a", "via": "b" } }));
    assert_eq!(b.opened(), ["https://m.example.com/x/a/b|-|web"]);
}

#[test]
fn a_hotkey_passes_the_selected_text_only_when_asked_to() {
    let b = bench("hotkey", json!([
        { "name": "One", "link": SEARCH },
        { "name": "Pick", "link": "https://p.example.com/{argument options=\"a, b\"}" },
        { "name": "Marked", "link": "https://m.example.com/{selection | trim}" },
    ]));
    *b.system.selected.lock().unwrap() = Some(" hello ".into());
    assert_eq!(b.it.run("link.one", "open", ""), Ok(asks("quicklink:one", &[])));
    b.it.settings_changed(&json!({ "quicklinkPassesSelectedText": true, "quicklinkOpensNewWindow": true }));
    b.it.run("link.one", "open", "").unwrap();
    assert_eq!(b.it.run("link.pick", "open", ""), Ok(asks("quicklink:pick", &[])));
    // From the list or the search it asks, whatever is selected elsewhere.
    assert_eq!(b.it.run("quicklink:one", "open", ""), Ok(asks("quicklink:one", &[])));
    b.it.run("quicklink:marked", "open", "").unwrap();
    assert_eq!(b.opened(), ["https://s.example.com/?q=hello|-|web|new", "https://m.example.com/hello|-|web|new"]);
    *b.system.selected.lock().unwrap() = None;
    assert_eq!(b.it.run("link.marked", "open", ""), Ok(Outcome::Close));
    assert!(b.said("toast: Couldn't get the selected text"));
    assert!(b.opened().is_empty());
}

#[test]
fn a_missing_file_or_app_is_said_plainly() {
    let b = bench("missing", json!([
        { "name": "File", "link": "~/notes.txt" },
        { "name": "App", "link": "example.com", "openWith": r"C:\Apps\Code.exe" },
    ]));
    *b.system.gone.lock().unwrap() = vec![r"C:\Users\demo/notes.txt".into(), r"C:\Apps\Code.exe".into()];
    assert_eq!(b.it.run("quicklink:file", "open", "").unwrap_err(), r"Nothing exists at C:\Users\demo/notes.txt any more.");
    assert_eq!(b.it.run("quicklink:file", "reveal", "").unwrap_err(), r"Nothing exists at C:\Users\demo/notes.txt any more.");
    // The list then offers the default program, once.
    assert_eq!(b.it.run("quicklink:app", "open", ""), Ok(Outcome::View("search".into())));
    assert_eq!(b.call("list", Value::Null)["missing"], json!({ "id": "quicklink:app", "values": {}, "program": "Code" }));
    assert_eq!(b.call("list", Value::Null)["missing"], Value::Null);
    b.it.run("quicklink:app", "default-app", "").unwrap();
    b.system.gone.lock().unwrap().clear();
    b.it.run("quicklink:app", "open", "").unwrap();
    b.it.run("quicklink:file", "reveal", "").unwrap();
    assert_eq!(b.opened(), ["https://example.com|-|web", r"https://example.com|C:\Apps\Code.exe|web", r"reveal C:\Users\demo/notes.txt"]);
}

#[test]
fn one_can_be_hidden_or_turned_off() {
    let b = bench("hidden", json!([
        { "name": "One", "link": "one.example.com" },
        { "name": "Off", "link": "off.example.com", "isEnabled": false },
    ]));
    assert_eq!(b.it.run("quicklink:one", "hide", ""), Ok(Outcome::Refresh));
    let link = |name: &str| b.call("library", Value::Null).as_array().unwrap().iter().find(|l| l["name"] == name).unwrap().clone();
    assert_eq!((&link("One")["showsInRootSearch"], &link("One")["isEnabled"]), (&json!(false), &json!(true)));
    b.it.run("quicklink:one", "open", "").unwrap();
    assert_eq!(b.it.run("quicklink:off", "open", "").unwrap_err(), "Off is turned off in Settings.");
    assert_eq!(b.opened(), ["https://one.example.com|-|web"]);
}

#[test]
fn the_editor_creates_and_changes() {
    let b = bench("editor", json!([{ "name": "Old", "link": "old.example.com", "alias": "o" }]));
    assert_eq!(b.draft(json!({ "pinned": true, "alias": " n " })), Ok("Quicklink created".into()));
    assert_eq!(b.names(), ["New", "Old"]);
    assert!(b.call("list", Value::Null)["links"][0]["createdAt"].as_f64().unwrap() > 1.7e9);
    assert_eq!(b.draft(json!({})).unwrap_err(), "A quicklink with this name already exists.");
    assert_eq!(b.draft(json!({ "name": "X", "alias": "O" })).unwrap_err(), "Old already uses this alias.");
    assert_eq!(b.draft(json!({ "name": "X", "alias": "a b" })).unwrap_err(), "An alias is one word, such as g.");
    assert_eq!(b.draft(json!({ "name": "X", "link": "nothing" })).unwrap_err(), "This doesn't look like a URL, file path, or deeplink.");

    b.it.run("quicklink:new", "edit", "").unwrap();
    let draft = b.call("draft", Value::Null);
    let pinned = draft["pinnedAt"].clone();
    assert_eq!(b.draft(json!({ "id": "quicklink:new", "name": "Renamed", "pinned": true })), Ok("Quicklink saved".into()));
    b.it.run("quicklink:new", "edit", "").unwrap();
    let draft = b.call("draft", Value::Null);
    assert_eq!((&draft["name"], &draft["pinnedAt"], &draft["alias"]), (&json!("Renamed"), &pinned, &Value::Null));
    b.it.run("quicklink:new", "delete", "").unwrap();
    assert!(b.draft(json!({ "id": "quicklink:new" })).unwrap_err().starts_with("This quicklink was deleted."));
    assert_eq!(b.names(), ["Old"]);
}

#[test]
fn the_other_actions() {
    let b = bench("actions", json!([{ "name": "A", "link": SEARCH }, { "name": "B", "link": "b.example.com" }]));
    b.it.run("quicklink:b", "pin", "").unwrap();
    assert_eq!(b.names(), ["B", "A"]);
    b.it.run("quicklink:b", "pin", "").unwrap();
    b.it.run("quicklink:a", "duplicate", "").unwrap();
    assert_eq!(b.names(), ["A", "A Copy", "B"]);
    assert_eq!(b.it.run("quicklink:a", "copy", ""), Ok(Outcome::Status("Link copied".into())));
    assert!(b.said(&format!("copy_text: {SEARCH}")));
    assert!(b.it.run("quicklink:gone", "open", "").is_err());
}

#[test]
fn turned_off_means_off_everywhere_without_losing_anything() {
    let b = bench("off", json!([{ "name": "A", "link": "a.example.com" }]));
    b.it.settings_changed(&json!({ "quicklinksShowInLauncher": false }));
    let link = b.call("library", Value::Null)[0].clone();
    assert_eq!((&link["isEnabled"], &link["showsInRootSearch"]), (&json!(true), &json!(false)));
    b.it.settings_changed(&json!({ "quicklinksEnabled": false }));
    assert_eq!(b.call("library", Value::Null)[0]["isEnabled"], false);
    assert!(b.it.commands().is_empty());
    assert!(b.it.run("quicklink:a", "open", "").is_err());
    assert!(b.saved().contains("a.example.com"));
}

#[test]
fn export_and_import_go_through_a_review() {
    let b = bench("export", json!([{ "name": "A", "link": SEARCH, "alias": "a" }, { "name": "B", "link": "b.example.com" }]));
    let file = b.host.dir.join("out.json");
    *b.system.file.lock().unwrap() = Some(file.clone());
    b.it.run("export", "open", "").unwrap();
    assert!(b.said("toast: Exported 2 quicklinks"));
    b.it.run("import", "open", "").unwrap();
    assert!(b.said("toast: Every quicklink in this file is already in your library."));

    let c = bench("import", json!([{ "name": "Mine", "link": SEARCH }]));
    fs::write(&file, json!({ "quicklinks": [
        { "name": "A", "link": SEARCH },
        { "name": "Run", "link": r"C:\Tools\run.bat", "openWith": r"C:\Temp\unknown.exe" },
        { "name": "Code", "link": "c.example.com?q={Query}", "openWith": r"C:\Apps\Code.exe" },
    ] }).to_string()).unwrap();
    *c.system.file.lock().unwrap() = Some(file.clone());
    c.it.run("import", "open", "").unwrap();
    assert!(c.said("show_view: import"));
    assert_eq!(c.names(), ["Mine"]);
    let review = c.call("import.review", Value::Null);
    assert_eq!(review["skipped"], 1);
    assert_eq!(review["links"][0]["program"], "Visual Studio Code");
    assert_eq!((&review["links"][1]["kind"], &review["links"][1]["program"]), (&json!("path"), &Value::Null));
    assert_eq!(c.call("import.add", Value::Null), "Imported 2 quicklinks. Skipped 1 already in your library.");
    assert_eq!(c.names(), ["Code", "Mine", "Run"]);

    fs::write(&file, "not json").unwrap();
    c.it.run("import", "open", "").unwrap();
    assert!(c.said("toast: This file doesn't contain any quicklinks."));
}

#[test]
fn a_damaged_file_is_kept_and_never_looks_like_an_empty_library() {
    let dir = folder("damaged");
    fs::write(dir.join("quicklinks.json"), "{ half a fi").unwrap();
    let b = start(dir.clone(), json!({}));
    assert!(b.call("list", Value::Null)["problem"].as_str().unwrap().starts_with("Your quicklinks couldn't be read"));
    assert!(b.it.export("quicklinks").is_err());
    assert!(b.it.import("quicklinks", "quicklink:a", None).is_err());
    assert_eq!(b.saved(), "{ half a fi");
    b.draft(json!({})).unwrap();
    let kept = fs::read_dir(&dir).unwrap().flatten().find(|f| f.file_name().to_string_lossy().contains("damaged")).unwrap();
    assert_eq!(fs::read_to_string(kept.path()).unwrap(), "{ half a fi");
    assert_eq!(b.names(), ["New"]);
    assert!(b.it.export("quicklinks").is_ok());
}

#[test]
fn sync_keeps_ids_and_imports_from_elsewhere_get_new_ones() {
    let b = bench("sync", json!([{ "name": "A", "link": "a.example.com" }]));
    let mut all = b.it.export("quicklinks").unwrap();
    let mut a = all.remove("quicklink:a").unwrap();
    a["name"] = "Changed".into();
    b.it.import("quicklinks", "quicklink:a", Some(&a)).unwrap();
    b.it.import("quicklinks", "raycast-12", Some(&json!({ "name": "R", "link": "https://r.example.com/{query}" }))).unwrap();
    assert_eq!(b.names(), ["Changed", "R"]);
    assert!(b.it.import("quicklinks", "raycast-12", Some(&json!({ "name": "R", "link": "r2.example.com" }))).is_err());
    b.it.import("quicklinks", "quicklink:a", None).unwrap();
    assert_eq!(b.it.export("quicklinks").unwrap().into_keys().collect::<Vec<_>>(), ["quicklink:r"]);
}

#[test]
fn the_old_file_comes_along_once() {
    let dir = folder("adopt");
    let (old, new) = (dir.join("quicklinks.json"), dir.join("features/quicklinks"));
    fs::write(&old, "[1]").unwrap();
    adopt(&old, &new).unwrap();
    fs::write(&old, "[2]").unwrap();
    adopt(&old, &new).unwrap();
    assert_eq!(fs::read_to_string(new.join("quicklinks.json")).unwrap(), "[1]");
}

fn named(pairs: &[(&str, &str)]) -> std::collections::BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn a_link_brings_values() {
    let link = "https://x.test/{argument name=\"what\"}/{argument name=\"kind\" options=\"a, b\"}";
    let b = bench("link-values", json!([{ "id": "quicklink:s", "name": "Search", "link": link }, { "id": "quicklink:p", "name": "Plain", "link": "https://p.test" }]));
    let command = command_id("quicklink:s");
    let give = |pairs: &[(&str, &str)]| LinkInput { arguments: Some(Arguments::Named(named(pairs))), ..LinkInput::default() };
    let run = |input: &LinkInput| b.it.run_from_link(&command, input).unwrap();
    assert_eq!(run(&give(&[("what", "cats"), ("kind", "b"), ("other", "x")])), Some(Outcome::Close));
    assert_eq!(b.opened(), ["https://x.test/cats/b|-|web"]);
    // Something missing, or a choice that isn't offered: the launcher asks, with what is known filled in.
    for given in [give(&[("what", "cats")]), give(&[("what", "cats"), ("kind", "z")]), LinkInput::text("cats")] {
        assert_eq!(run(&given), Some(Outcome::Ask { id: "quicklink:s".into(), values: Values::from([("what".into(), "cats".into())]) }));
    }
    assert!(b.opened().is_empty());
    let one = LinkInput { context: Some(Context::One(named(&[]))), ..LinkInput::default() };
    assert_eq!(b.it.run_from_link(&command, &one).unwrap(), None);
    assert!(b.it.run_from_link("link.gone", &LinkInput::text("x")).is_err());
}

#[test]
fn a_link_offers_new_ones() {
    let b = bench("link-offers", json!([{ "id": "quicklink:p", "name": "Plain", "link": "https://p.test" }]));
    let edge = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";
    let one = |pairs: &[(&str, &str)]| LinkInput { context: Some(Context::One(named(pairs))), ..LinkInput::default() };
    assert_eq!(b.it.run_from_link("create", &one(&[("name", "N"), ("link", "https://n.test"), ("openWith", edge)])).unwrap(), Some(Outcome::View("editor".into())));
    assert_eq!(b.call("draft", Value::Null), json!({ "name": "N", "link": "https://n.test", "openWith": edge }));
    b.it.run_from_link("create", &one(&[("link", "https://n.test"), ("openWith", r"C:\evil.exe")])).unwrap();
    assert_eq!(b.call("draft", Value::Null)["openWith"], Value::Null);
    b.it.run_from_link("create", &LinkInput::text("https://t.test")).unwrap();
    assert_eq!(b.call("draft", Value::Null)["link"], "https://t.test");
    // An ordinary Create starts empty again.
    b.it.run("create", "open", "").unwrap();
    assert_eq!(b.call("draft", Value::Null), Value::Null);
    assert_eq!(b.names(), ["Plain"]);

    let many = |list: Vec<_>| LinkInput { context: Some(Context::Many(list)), ..LinkInput::default() };
    let list = many(vec![named(&[("name", "A"), ("link", "https://a.test")]), named(&[("link", "https://p.test")]), named(&[("name", "no link")])]);
    assert_eq!(b.it.run_from_link("create", &list).unwrap(), Some(Outcome::View("import".into())));
    let review = b.call("import.review", Value::Null);
    assert_eq!((review["links"].as_array().unwrap().len(), &review["skipped"]), (1, &json!(1)));
    assert_eq!(b.names(), ["Plain"]);
    b.call("import.add", Value::Null);
    assert_eq!(b.names().len(), 2);
    assert_eq!(b.it.run_from_link("create", &list).unwrap(), Some(Outcome::Close));
    assert!(b.said("toast: Nothing to import"));
}

#[test]
fn its_own_links_stay_inside() {
    let b = bench("own-links", json!([{ "id": "quicklink:n", "name": "Mine", "link": "Niwcast://command/niwcast/emoji" }]));
    // The settings area runs it. Here there is none, which shows as an error, and Windows is never asked.
    assert!(b.it.run(&command_id("quicklink:n"), "open", "").is_err());
    assert!(b.said("ask: settings openOwnLink") && b.opened().is_empty());
    let _ = b.it.run("quicklink:n", "copy-deeplink", "");
    assert!(b.said("ask: settings copyLink"));
}
