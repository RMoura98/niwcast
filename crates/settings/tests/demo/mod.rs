//! A stand-in app for tests and the preview: a few areas shaped like the real ones, all in memory.
#![allow(dead_code)]
use niwcast_feature::{json, Collection, Command, Control, Field, LinkInput, Result, Value};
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
            ], json!({ "hotkey": "Alt+Space", "hideOnBlur": true, "clipboardHistory": true, "popToRoot": "0" })),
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
        areas[1].collections = vec![own("favorites", "Favorites and Pinned Emoji", false), own("clipboard", "Clipboard History", true), own("custom-commands", "Custom Commands", false)];
        let mut links = area("quicklinks", "Quicklinks", vec![Command::new("search", "Search Quicklinks", "link")], vec![], json!({}));
        links.collections = vec![own("quicklinks", "Quicklinks", false)];
        areas.insert(3, links);
        areas.insert(3, area("files-system", "Files and System", vec![
            Command::new("search-files", "Search Files", "search"), Command::new("import-scripts", "Import Raycast Scripts", "folder"),
            Command::new("lock", "Lock Screen", "lock"),
        ], vec![
            field("fileSearchEnabled", "Enable File Search", "Indexes file names in your folders.", Control::Toggle),
            field("fileSearchScopes", "Search Scopes", "The folders to search, separated by semicolons, such as ~; D:\\Work. ~ is your home folder.", Control::Text),
            field("fileSearchIgnorePatterns", "Ignore Patterns", "More to skip, separated by semicolons: node_modules, *.tmp or ~/Movies. Put ! in front to include one, such as !build.", Control::Text),
            field("customCommandsEnabled", "Enable custom commands", "Run as you in PowerShell or Command Prompt.", Control::Toggle),
            field("customCommandsShowInLauncher", "Show in launcher", "Lists custom commands in the main search.", Control::Toggle),
        ], json!({ "fileSearchEnabled": true, "fileSearchScopes": "~", "fileSearchIgnorePatterns": "node_modules; *.tmp", "customCommandsEnabled": true, "customCommandsShowInLauncher": true })));
        let mut items = BTreeMap::new();
        items.insert("notes-snippets/notes".to_string(), BTreeMap::from([("Ideas.md".to_string(), json!({ "text": "# Ideas" }))]));
        items.insert("notes-snippets/snippets".into(), BTreeMap::new());
        items.insert("niwcast/clipboard".into(), BTreeMap::from([("1".to_string(), json!({ "text": "hunter2" }))]));
        items.insert("niwcast/favorites".into(), BTreeMap::new());
        items.insert("quicklinks/quicklinks".into(), BTreeMap::new());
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
    fn takes(&self, _: &str, input: &LinkInput) -> bool {
        input.text.as_deref() != Some("refused")
    }
    fn run_from_link(&self, command: &str, input: &LinkInput) -> Result {
        self.note(format!("run {command} with {}", input.text.as_deref().unwrap_or("values")));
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
    pub installed: Mutex<bool>,
    pub setups: Mutex<Vec<PathBuf>>,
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
    fn is_installed(&self) -> bool {
        *self.installed.lock().unwrap()
    }
    fn run_setup(&self, path: &Path) -> Result {
        self.setups.lock().unwrap().push(path.into());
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

/// A Raycast export as the real ones are packed.
pub fn raycast_export(payload: &Value, passphrase: &str) -> Vec<u8> {
    use aes_gcm::{aead::{consts::U16, Aead}, aes::Aes256, AesGcm, KeyInit, Nonce};
    use std::io::Write;
    let gzip = |bytes: &[u8]| {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(bytes).unwrap();
        gz.finish().unwrap()
    };
    let mut key = [0u8; 32];
    scrypt::scrypt(passphrase.as_bytes(), &[7; 16], &scrypt::Params::new(14, 8, 1, 32).unwrap(), &mut key).unwrap();
    let header = json!({ "schemaVersion": 3, "encryption": { "iv": "0b".repeat(16), "salt": "07".repeat(16) } });
    let header = gzip(header.to_string().as_bytes());
    let body = AesGcm::<Aes256, U16>::new(&key.into())
        .encrypt(Nonce::<U16>::from_slice(&[0x0b; 16]), gzip(payload.to_string().as_bytes()).as_slice())
        .unwrap();
    [b"RAYCFG3\n".as_slice(), &(header.len() as u32).to_le_bytes(), &header, &body].concat()
}

/// Alt+Space for the panel and Ctrl+Shift+V for the clipboard, numbered as Windows does, and one or two of everything else.
pub fn raycast_payload() -> Value {
    let key = |code: u16, mods: &[&str]| json!({ "kind": { "type": "SingleStep", "shortcut": {
        "key": { "type": "LayoutIndependent", "code": code }, "modifiers": mods.iter().map(|m| json!({ "modifier": m })).collect::<Vec<_>>()
    } }, "locality": "Global" });
    let command = |group: &str, name: &str, hotkey: Value| json!({
        "id": format!("c:r:{group}::-::{name}"), "extensionId": format!("e:r:{group}"), "windowsHotkey": hotkey
    });
    let clip = |kind: &str, content: &str, created: &str, pinned: bool| json!({
        "createdAt": created, "pinned": pinned, "items": [{ "representations": [{ "mimeType": kind, "content": content }] }]
    });
    let mut payload = json!({ "settings": { "general": { "globalHotkey": key(0x20, &["Alt"]), "popToRootTimeout": 90 }, "commands": [
        command("clipboard-history", "history", key(0x56, &["Ctrl", "Shift"])),
        command("applications", "x::=::C:\\Apps\\Notepad.lnk", key(0x4E, &["Ctrl", "Alt"])),
        command("window-management", "leftHalf", key(0x25, &["Ctrl", "Alt"])),
    ] },
    "snippets": { "snippets": [{ "title": "Greeting", "text": "Hello from Raycast", "keyword": "!hi" }] },
    "quicklinks": {
        "openWithPlatforms": [{ "id": "editor", "windows": "C:\\Apps\\Notepad.lnk" }],
        "quicklinks": [
            { "name": "Find a Book", "link": "https://books.example/?q={Query}", "openWith": "editor", "createdAt": "2026-01-02T03:04:05Z" },
            { "name": "Team Page", "link": "https://team.example", "openWith": "C:\\Gone\\old.exe" },
        ]
    },
    "clipboardHistory": { "clipboardEntries": [
        clip("text/plain;charset=utf-8", "A made-up copy", "2026-12-29T10:00:00.250Z", true), clip("text/plain", "No date here", "", false),
        clip("image/png", "C:\\x.png", "2026-12-29T10:00:00Z", false),
    ] } });
    for (i, order) in [(0, 1), (1, 0), (2, 2)] {
        payload["settings"]["commands"][i]["favoriteOrder"] = json!(order);
    }
    payload["settings"]["commands"][1]["alias"] = json!("np");
    payload
}

/// A release server on this PC, with a signed setup file. `tamper` changes the file after signing.
pub fn release_server(version: &str, tamper: bool) -> niwcast_settings::updates::Source {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use ed25519_dalek::{Signer, SigningKey};
    use niwcast_settings::updates::{signed_text, Source, Version};
    use sha2::{Digest, Sha256};
    use std::io::{BufRead, BufReader, Write};
    let key = SigningKey::from_bytes(&[9; 32]);
    let mut setup = vec![0x5A; 3_000_000];
    let hash = Sha256::digest(&setup).into();
    let signature = STANDARD.encode(key.sign(signed_text(&Version::parse(version).unwrap(), &hash).as_bytes()).to_bytes());
    if tamper {
        setup[1_000_000] ^= 1;
    }
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/", server.local_addr().unwrap());
    let name = format!("Niwcast_{version}_x64-setup.exe");
    let feed = json!([{ "tag_name": format!("v{version}"), "assets": [
        { "name": name, "browser_download_url": format!("{base}setup"), "size": setup.len() },
        { "name": format!("{name}.sig"), "browser_download_url": format!("{base}sig") },
    ] }]).to_string();
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 2 {
                line.clear();
            }
            let body = if first.contains("/setup") { &setup } else if first.contains("/sig") { signature.as_bytes() } else { feed.as_bytes() };
            let stream = reader.get_mut();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            for part in body.chunks(100_000) {
                if stream.write_all(part).is_err() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    });
    Source { feed: format!("{base}releases"), downloads: base, key: key.verifying_key(), first_look: Default::default() }
}
