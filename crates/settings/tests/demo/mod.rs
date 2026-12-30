//! A stand-in app for tests and the preview: a few areas shaped like the real ones, all in memory.
#![allow(dead_code)]
use niwcast_feature::{json, Collection, Command, Control, Field, Result, Value};
use niwcast_settings::{shell::{Area, InstalledApp, Shell}, system::{OnShortcut, Pick, Plan, System}};
use std::{collections::{BTreeMap, BTreeSet, HashSet}, path::{Path, PathBuf}, sync::Mutex};

pub fn field(key: &str, label: &str, help: &str, control: Control) -> Field {
    Field { key: key.into(), label: label.into(), help: help.into(), control }
}
fn choice(options: &[(&str, &str)]) -> Control {
    Control::Choice { options: options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect() }
}

pub struct Demo {
    pub areas: Mutex<Vec<Area>>,
    pub items: Mutex<BTreeMap<String, BTreeMap<String, Value>>>,
    pub secrets: Mutex<HashSet<String>>,
    pub calls: Mutex<Vec<String>>,
}

impl Demo {
    pub fn new() -> Self {
        let area = |id: &str, title: &str, commands: Vec<Command>, schema: Vec<Field>, settings: Value| Area {
            id: id.into(), title: title.into(), commands, schema, settings, collections: vec![],
        };
        let own = |id: &str, title: &str, sensitive| Collection { id: id.into(), title: title.into(), sensitive };
        let mut areas = vec![
            area("general", "General", vec![], vec![
                field("hotkey", "Show Launcher", "", Control::Text),
                field("hideOnBlur", "Close when another window is clicked", "", Control::Toggle),
                field("clipboardHistory", "Enable Clipboard History", "", Control::Toggle),
                field("popToRoot", "Pop to Root Search", "", choice(&[("0", "Immediately"), ("90", "After 90 seconds")])),
            ], json!({ "hotkey": "Alt+Shift+Space", "hideOnBlur": true, "clipboardHistory": true, "popToRoot": "0" })),
            area("niwcast", "Niwcast", vec![
                Command::new("clipboard", "Clipboard History", "clipboard"), Command::new("emoji", "Search Emoji", "emoji"),
                Command::new("quit", "Quit Niwcast", "quit"),
            ], vec![], json!({})),
            area("notes-snippets", "Notes and Snippets", vec![
                Command::new("create-note", "Create Note", "text"), Command::new("search-notes", "Search Notes", "search"),
                Command::new("search-snippets", "Search Snippets", "code"),
            ], vec![
                field("enableNotes", "Enable Notes", "", Control::Toggle),
                field("renderMarkdown", "Render Markdown", "", Control::Toggle),
                field("notesFolder", "Notes Folder", "", Control::Folder),
                field("snippetsAction", "Default action", "", choice(&[("paste", "Paste"), ("copy", "Copy to Clipboard")])),
                field("fontSize", "Note text size", "In the floating window.", Control::Number { min: 10.0, max: 30.0 }),
            ], json!({ "enableNotes": true, "renderMarkdown": true, "notesFolder": "", "snippetsAction": "paste", "fontSize": 14 })),
            area("ai", "AI Chat", vec![Command::new("chat", "AI Chat", "chat")], vec![
                field("apiKey", "API key", "", Control::Secret), field("webSearch", "Web search", "", Control::Toggle),
            ], json!({ "webSearch": false })),
        ];
        areas[2].collections = vec![own("notes", "Notes", false), own("snippets", "Snippets", false)];
        areas[1].collections = vec![own("clipboard", "Clipboard History", true), own("custom-commands", "Custom Commands", false)];
        let mut items = BTreeMap::new();
        items.insert("notes-snippets/notes".to_string(), BTreeMap::from([("Ideas.md".to_string(), json!({ "text": "# Ideas" }))]));
        items.insert("notes-snippets/snippets".into(), BTreeMap::new());
        items.insert("niwcast/clipboard".into(), BTreeMap::from([("1".to_string(), json!({ "text": "hunter2" }))]));
        items.insert("niwcast/custom-commands".into(), BTreeMap::new());
        Self { areas: Mutex::new(areas), items: Mutex::new(items), secrets: Mutex::default(), calls: Mutex::default() }
    }
    pub fn setting(&self, area: &str, key: &str) -> Value {
        self.areas.lock().unwrap().iter().find(|a| a.id == area).unwrap().settings[key].clone()
    }
    fn note(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

impl Shell for Demo {
    fn areas(&self) -> Vec<Area> {
        self.areas.lock().unwrap().clone()
    }
    fn apps(&self) -> Vec<InstalledApp> {
        ["Calculator", "Notepad", "Visual Studio Code"]
            .iter()
            .map(|n| InstalledApp { id: n.to_lowercase(), name: n.to_string(), path: Some(format!("C:\\Apps\\{n}.lnk")) })
            .collect()
    }
    fn save_settings(&self, area: &str, settings: Value) -> Result {
        self.areas.lock().unwrap().iter_mut().find(|a| a.id == area).ok_or("no area")?.settings = settings;
        Ok(())
    }
    fn has_secret(&self, area: &str, name: &str) -> bool {
        self.secrets.lock().unwrap().contains(&format!("{area}/{name}"))
    }
    fn set_secret(&self, area: &str, name: &str, value: Option<&str>) -> Result {
        let key = format!("{area}/{name}");
        let mut secrets = self.secrets.lock().unwrap();
        if value.is_some() { secrets.insert(key) } else { secrets.remove(&key) };
        Ok(())
    }
    fn export(&self, area: &str, collection: &str) -> Result<BTreeMap<String, Value>> {
        self.items.lock().unwrap().get(&format!("{area}/{collection}")).cloned().ok_or("nothing".into())
    }
    fn import(&self, area: &str, collection: &str, key: &str, value: Option<&Value>) -> Result {
        let mut items = self.items.lock().unwrap();
        let list = items.entry(format!("{area}/{collection}")).or_default();
        match value {
            Some(v) => list.insert(key.into(), v.clone()),
            None => list.remove(key),
        };
        Ok(())
    }
    fn run(&self, command: &str, query: &str) -> Result {
        self.note(format!("run {command} [{query}]"));
        Ok(())
    }
    fn toggle_panel(&self) {
        self.note("toggle".into());
    }
    fn show_panel(&self, query: &str) {
        self.note(format!("panel [{query}]"));
    }
    fn search_changed(&self) {
        self.note("search_changed".into());
    }
}

/// `taken` stands for keys another program holds; `picks` are answers for the pickers.
#[derive(Default)]
pub struct FakeSystem {
    pub taken: Mutex<BTreeSet<String>>,
    pub plan: Mutex<Plan>,
    pub picks: Mutex<Vec<PathBuf>>,
    pub paused: Mutex<bool>,
    pub login: Mutex<bool>,
    pub fire: Mutex<Option<OnShortcut>>,
    pub cloud: Option<PathBuf>,
}

impl FakeSystem {
    pub fn press(&self, command: &str) {
        self.fire.lock().unwrap().as_ref().unwrap()(command);
    }
}

impl System for FakeSystem {
    fn start(&self, on_shortcut: OnShortcut) -> Result {
        *self.fire.lock().unwrap() = Some(on_shortcut);
        Ok(())
    }
    fn apply(&self, plan: Plan) -> Vec<String> {
        let taken = self.taken.lock().unwrap();
        let failed = plan.bindings.iter().filter(|(_, b)| taken.contains(&b.to_string())).map(|(c, _)| c.clone()).collect();
        *self.plan.lock().unwrap() = plan;
        failed
    }
    fn pause(&self, paused: bool) {
        *self.paused.lock().unwrap() = paused;
    }
    fn launch_at_login(&self) -> bool {
        *self.login.lock().unwrap()
    }
    fn set_launch_at_login(&self, on: bool) -> Result {
        *self.login.lock().unwrap() = on;
        Ok(())
    }
    fn register_links(&self) -> Result {
        Ok(())
    }
    fn pick(&self, _: Pick) -> Result<Option<PathBuf>> {
        Ok(self.picks.lock().unwrap().pop())
    }
    fn reveal(&self, _: &Path) -> Result {
        Ok(())
    }
    fn open_privacy(&self, _: &str) -> Result {
        Ok(())
    }
    fn device_name(&self) -> String {
        "DEMO-PC".into()
    }
    fn cloud_folder(&self) -> Option<PathBuf> {
        self.cloud.clone()
    }
    fn raycast_is_running(&self) -> bool {
        false
    }
    fn stop(&self) {}
}
