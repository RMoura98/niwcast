//! File search, system commands, custom commands and uninstalling for Niwcast. See README.md.
//!
//! Parts are ported from Tinycast (https://github.com/abue-ammar/tinycast), Copyright (C) 2026 Abue Ammar,
//! AGPL-3.0. Each ported file names its source.

pub mod commands;
pub mod confirm;
pub mod files;
pub mod ops;
mod preview;
mod store;
pub mod system;
pub mod uninstall;
#[cfg(windows)]
mod win;

use commands::run::{self, Event, Run, State};
use commands::{CustomCommand, Library};
use confirm::{Confirm, Job, Question};
use files::kind::Filter;
use files::policy::{abbreviate, Policy};
use files::{query, FileSearch};
use niwcast_feature::*;
use ops::{Installed, Ops, Removal};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use uninstall::Leftover;

const ID: &str = "files-system";

#[cfg(windows)]
pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    let home = std::env::var("USERPROFILE").map_err(|_| "The home folder wasn't found.")?;
    Ok(Box::new(FilesSystem::new(host, Arc::new(win::Windows::default()), home, win::watch::start)))
}

#[cfg(not(windows))]
pub fn create(_host: HostRef) -> Result<Box<dyn Feature>> {
    Err("File search and system commands need Windows.".into())
}

pub struct FilesSystem(Arc<Inner>);

struct Inner {
    host: HostRef,
    ops: Arc<dyn Ops>,
    files: FileSearch,
    library: Library,
    confirm: Confirm,
    /// The newest run, which the output view shows.
    run: Mutex<Option<Arc<Run>>>,
    /// The command whose arguments are being typed, or that is being edited.
    chosen: Mutex<Option<String>>,
    installed: Mutex<Vec<Installed>>,
    leftovers: Mutex<Option<(String, Vec<Leftover>)>>,
    microphone_busy: AtomicBool,
    stopping: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FilesSystem {
    pub fn new(host: HostRef, ops: Arc<dyn Ops>, home: String, watch: files::StartWatch) -> Self {
        let (library, problem) = Library::open(host.data_dir().join("commands.json"));
        if let Some(problem) = problem {
            host.log(&problem);
            host.toast(&problem);
        }
        let inner = Inner {
            files: FileSearch::new(host.clone(), home, watch),
            host,
            ops,
            library,
            confirm: Confirm::default(),
            run: Mutex::default(),
            chosen: Mutex::default(),
            installed: Mutex::default(),
            leftovers: Mutex::default(),
            microphone_busy: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
        };
        inner.configure_files(&inner.host.settings());
        Self(Arc::new(inner))
    }
}

/// The custom commands, for backup and sync.
const COLLECTION: &str = "custom-commands";

fn is_on(settings: &Value, key: &str) -> bool {
    settings[key].as_bool().unwrap_or_else(|| defaults()[key].as_bool().unwrap_or(false))
}

fn defaults() -> Value {
    json!({
        "fileSearchEnabled": true,
        "fileSearchShowInLauncher": false,
        "fileSearchIncludesHiddenFiles": false,
        "fileSearchScopes": "~",
        "fileSearchIgnorePatterns": "",
        "systemActionsEnabled": true,
        "customCommandsEnabled": true,
        "customCommandsShowInLauncher": true,
    })
}

impl Feature for FilesSystem {
    fn id(&self) -> &'static str {
        ID
    }

    fn commands(&self) -> Vec<Command> {
        let settings = self.0.host.settings();
        let mut list = vec![];
        if is_on(&settings, "fileSearchEnabled") {
            list.push(Command::new("search-files", "Search Files", "search").keywords(["find file", "folder"]));
            list.push(Command::new("rebuild-index", "Rebuild File Index", "refresh"));
        }
        list.push(Command::new("uninstall", "Uninstall Application", "trash").keywords(["remove app", "delete program"]));
        if is_on(&settings, "systemActionsEnabled") {
            list.extend(system::ALL.iter().map(|i| {
                Command::new(format!("sys.{}", i.id), i.title, i.symbol).keywords(i.keywords.iter().copied())
            }));
        }
        if is_on(&settings, "customCommandsEnabled") {
            list.push(Command::new("create-command", "Create Custom Command", "plus").keywords(["script", "shell"]));
            list.push(Command::new("search-commands", "Search Custom Commands", "code").keywords(["script", "shell"]));
            list.push(Command::new("command-output", "Show Command Output", "log"));
            list.push(Command::new("import-scripts", "Import Raycast Scripts", "folder"));
            if is_on(&settings, "customCommandsShowInLauncher") {
                list.extend(self.0.library.all().into_iter().filter(|c| c.is_enabled && c.shows_in_root_search).map(|c| {
                    Command {
                        subtitle: "Custom Command".into(),
                        ..Command::new(format!("cmd.{}", c.id), c.name, c.symbol)
                    }
                }));
            }
        }
        list
    }

    fn search(&self, text: &str) -> Vec<Row> {
        if !is_on(&self.0.host.settings(), "fileSearchShowInLauncher") || !query::answers_launcher(text) {
            return vec![];
        }
        let found = self.0.files.search(text, Filter::All);
        found
            .into_iter()
            .take(query::LAUNCHER_LIMIT)
            .map(|f| {
                let (folder, name) = split_path(&f.path);
                Row {
                    badges: vec![],
                    title: name.into(),
                    subtitle: abbreviate(folder, self.0.files.home()),
                    accessory: if f.is_dir { "Folder" } else { "File" }.into(),
                    section: "Files".into(),
                    has_icon: true,
                    symbol: if f.is_dir { "folder" } else { "file" }.into(),
                    highlights: query::highlights(text, name),
                    actions: file_actions(f.is_dir),
                    id: format!("file:{}", f.path),
                }
            })
            .collect()
    }

    fn rows(&self, view: &str, text: &str) -> Result<Vec<Row>> {
        match view {
            "volume" => Ok(self.0.volume_rows(text)),
            "commands" => Ok(self.0.command_rows(text)),
            "uninstall" => Ok(self.0.uninstall_rows(text)),
            _ => Err("That view doesn't exist.".into()),
        }
    }

    fn run(&self, id: &str, action: &str, text: &str) -> Result<Outcome> {
        let inner = &self.0;
        let _ = text;
        if let Some(path) = id.strip_prefix("file:") {
            return inner.file_action(path, action);
        }
        if let Some(id) = id.strip_prefix("sys.") {
            return inner.system(system::find(id).ok_or("That command doesn't exist.")?.action);
        }
        if let Some(level) = id.strip_prefix("volume:") {
            inner.ops.set_volume(system::percent(level).ok_or("Choose a volume from 0 to 100.")?)?;
            inner.toast_volume()?;
            return Ok(Outcome::Close);
        }
        if let Some(id) = id.strip_prefix("cmd.") {
            return inner.command_action(id, action);
        }
        if let Some(id) = id.strip_prefix("app:") {
            return inner.app_action(id, action);
        }
        match id {
            "search-files" => Ok(Outcome::View("files".into())),
            "rebuild-index" => {
                inner.files.rebuild();
                Ok(Outcome::View("files".into()))
            }
            "uninstall" => {
                lock(&inner.installed).clear();
                Ok(Outcome::View("uninstall".into()))
            }
            "create-command" => {
                *lock(&inner.chosen) = None;
                Ok(Outcome::View("command-editor".into()))
            }
            "search-commands" => Ok(Outcome::View("commands".into())),
            "command-output" => Ok(Outcome::View("output".into())),
            "import-scripts" => {
                let inner = inner.clone();
                std::thread::spawn(move || inner.import());
                Ok(Outcome::Close)
            }
            _ => Err("That command doesn't exist.".into()),
        }
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let inner = &self.0;
        let text = |key: &str| args[key].as_str().map(str::to_owned).ok_or("Something was missing from that request.");
        match method {
            "files" => {
                let filter = serde_json::from_value(args["filter"].clone()).unwrap_or_default();
                Ok(inner.file_list(&text("query")?, filter))
            }
            "preview" => Ok(preview::preview(&*inner.ops, inner.known_file(&text("path")?)?, inner.files.home())),
            "fileIcon" => {
                let png = inner.ops.icon(inner.known_file(&text("path")?)?, 48);
                Ok(png.map_or(Value::Null, |p| json!(preview::data_url(&p))))
            }
            "fileAction" => to_json(inner.file_action(&text("path")?, &text("action")?)?),
            "question" => to_json(inner.confirm.current()),
            "answer" => {
                let job = inner.confirm.take(args["token"].as_u64().unwrap_or(0), args["yes"] == json!(true))?;
                job.map_or(Ok(json!({ "kind": "cancelled" })), |job| to_json(inner.perform(job)?))
            }
            "chosenCommand" => {
                let id = lock(&inner.chosen).clone();
                to_json(id.and_then(|id| inner.library.get(&id)))
            }
            "saveCommand" => {
                inner.commands_on()?;
                let draft = serde_json::from_value(args).map_err(|_| "The command couldn't be read.")?;
                let saved = inner.library.save(draft)?;
                inner.host.commands_changed();
                to_json(saved)
            }
            "runCommand" => {
                let values: Vec<String> = serde_json::from_value(args["values"].clone()).unwrap_or_default();
                to_json(inner.run_command(&text("id")?, values)?)
            }
            "output" => to_json(lock(&inner.run).as_ref().map(|r| r.snapshot())),
            "stopCommand" => {
                let run = lock(&inner.run).clone();
                if let Some(run) = run.filter(|r| Some(r.snapshot().run) == args["run"].as_u64()) {
                    run.stop();
                }
                Ok(Value::Null)
            }
            "rerunCommand" => {
                let run = lock(&inner.run).clone().ok_or("Nothing has run yet.")?;
                to_json(inner.run_command(&run.snapshot().command_id, run.values.clone())?)
            }
            "leftovers" => {
                let left = lock(&inner.leftovers).clone();
                Ok(left.map_or(Value::Null, |(app, items)| {
                    let home = inner.files.home();
                    let items: Vec<_> = items
                        .iter()
                        .map(|l| json!({ "path": l.path, "name": l.name, "folder": abbreviate(&l.folder, home) }))
                        .collect();
                    json!({ "app": app, "items": items })
                }))
            }
            "leftoverSize" => {
                let path = inner.known_leftovers(&[text("path")?])?.remove(0);
                let (bytes, more) = uninstall::size(&path);
                Ok(json!({ "bytes": bytes, "more": more }))
            }
            "removeLeftovers" => {
                let paths: Vec<String> = serde_json::from_value(args["paths"].clone()).unwrap_or_default();
                let paths = inner.known_leftovers(&paths)?;
                let app = lock(&inner.leftovers).as_ref().map_or(String::new(), |l| l.0.clone());
                to_json(inner.ask(Question {
                    title: format!("Move {} to the Recycle Bin?", folders(paths.len())),
                    message: format!("They were left behind by {app}. You can put them back from the Recycle Bin."),
                    detail: paths.join("\n"),
                    confirm: "Move to Recycle Bin".into(),
                    danger: true,
                    job: Job::RemoveLeftovers(paths),
                }))
            }
            "showLeftover" => {
                inner.ops.reveal(&inner.known_leftovers(&[text("path")?])?[0])?;
                Ok(Value::Null)
            }
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    fn icon(&self, id: &str) -> Option<Vec<u8>> {
        if let Some(path) = id.strip_prefix("file:") {
            return self.0.ops.icon(self.0.known_file(path).ok()?, 48);
        }
        let app = self.0.app(id.strip_prefix("app:")?)?;
        self.0.ops.icon(&app.icon?, 48)
    }

    fn default_settings(&self) -> Value {
        defaults()
    }

    fn settings_schema(&self) -> Vec<Field> {
        let field = |key: &str, label: &str, help: &str, control| Field {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            control,
        };
        vec![
            field("fileSearchEnabled", "Enable File Search", "Indexes file names in your folders for instant results. The index stays on this PC.", Control::Toggle),
            field("fileSearchShowInLauncher", "Include file results in the launcher", "Adds the best five to the main search.", Control::Toggle),
            field("fileSearchScopes", "Search Scopes", "The folders to search, separated by semicolons, such as ~; D:\\Work. ~ is your home folder.", Control::Text),
            field("fileSearchIncludesHiddenFiles", "Include hidden files", "Hidden files, and names that start with a dot, like ~\\.config.", Control::Toggle),
            field("fileSearchIgnorePatterns", "Ignore Patterns", "More to skip, separated by semicolons: node_modules, *.tmp or ~/Movies. AppData and build folders are skipped already. Put ! in front to include one, such as !build.", Control::Text),
            field("systemActionsEnabled", "Enable System Actions", "Lock, sleep, volume and the like. Shutting down, restarting, logging out and emptying the Recycle Bin always ask first.", Control::Toggle),
            field("customCommandsEnabled", "Enable custom commands", "Run as you in PowerShell or Command Prompt.", Control::Toggle),
            field("customCommandsShowInLauncher", "Show in launcher", "Lists custom commands in the main search.", Control::Toggle),
        ]
    }

    fn settings_changed(&self, settings: &Value) {
        self.0.configure_files(settings);
        self.0.host.commands_changed();
    }

    fn collections(&self) -> Vec<Collection> {
        vec![Collection { id: COLLECTION.into(), title: "Custom Commands".into(), sensitive: false }]
    }

    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        if collection != COLLECTION {
            return Err("This has nothing to export.".into());
        }
        self.0.library.export()?.into_iter().map(|(id, c)| Ok((id, to_json(c)?))).collect()
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        if collection != COLLECTION {
            return Err("This has nothing to import.".into());
        }
        match value {
            None => self.0.library.remove(key),
            Some(value) => {
                let command = CustomCommand::deserialize(value).map_err(|_| "That custom command can't be read.")?;
                self.0.library.put_as(key, command)
            }
        }
    }

    fn stop(&self) {
        self.0.stopping.store(true, SeqCst);
        self.0.files.stop();
    }
}

fn to_json(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn folders(n: usize) -> String {
    if n == 1 { "1 folder".into() } else { format!("{n} folders") }
}

/// Folder and name. `C:\` is its own name.
fn split_path(path: &str) -> (&str, &str) {
    match path.rfind(std::path::MAIN_SEPARATOR) {
        Some(i) if i + 1 < path.len() => (if path[..i].contains(std::path::MAIN_SEPARATOR) { &path[..i] } else { &path[..=i] }, &path[i + 1..]),
        _ => ("", path),
    }
}

fn matches(text: &str, name: &str) -> bool {
    let name = query::fold(name);
    query::fold(text).split_whitespace().all(|t| name.contains(t))
}

fn file_actions(is_dir: bool) -> Vec<Action> {
    vec![
        Action::new("open", if is_dir { "Open Folder" } else { "Open File" }, ""),
        Action::new("reveal", "Show in File Explorer", "Ctrl+Enter"),
        Action::new("copy-path", "Copy Path", "Ctrl+Shift+C"),
        Action::new("copy-file", "Copy File", "Ctrl+Alt+C"),
        Action::new("copy-name", "Copy Name", "Ctrl+Alt+Shift+C"),
        Action::new("paste", "Paste File to Active App", "Ctrl+Shift+V"),
        Action::new("trash", "Move to Recycle Bin", "Ctrl+D"),
    ]
}

impl Inner {
    fn configure_files(&self, settings: &Value) {
        let text = |key: &str| settings[key].as_str().map(str::to_owned).unwrap_or_else(|| defaults()[key].as_str().unwrap_or("").into());
        let policy = is_on(settings, "fileSearchEnabled").then(|| {
            Policy::new(
                &text("fileSearchScopes"),
                &text("fileSearchIgnorePatterns"),
                is_on(settings, "fileSearchIncludesHiddenFiles"),
                self.files.home(),
            )
        });
        self.files.configure(policy);
    }

    fn ask(&self, question: Question) -> Outcome {
        self.confirm.set(question);
        Outcome::View("confirm".into())
    }

    // Files

    fn file_list(&self, text: &str, filter: Filter) -> Value {
        let rows: Vec<_> = self
            .files
            .search(text, filter)
            .into_iter()
            .map(|f| {
                let (folder, name) = split_path(&f.path);
                let parent = split_path(folder).1;
                json!({ "path": f.path, "name": name, "isDir": f.is_dir, "parent": parent,
                        "highlights": query::highlights(text, name), "actions": file_actions(f.is_dir) })
            })
            .collect();
        json!({ "rows": rows, "status": self.files.status() })
    }

    /// Paths come back from a web page: only a real one on this PC will do.
    fn known_file<'a>(&self, path: &'a str) -> Result<&'a str> {
        let local = !files::policy::is_network(path) && !path.contains('\0') && std::path::Path::new(path).is_absolute();
        if !local || !self.files.is_on() {
            return Err("That file can't be opened from here.".into());
        }
        match std::fs::symlink_metadata(path) {
            Ok(_) => Ok(path),
            Err(_) => Err("That file is no longer there.".into()),
        }
    }

    fn file_action(&self, path: &str, action: &str) -> Result<Outcome> {
        let path = self.known_file(path)?;
        let (folder, name) = split_path(path);
        match action {
            "open" => self.ops.open(path)?,
            "reveal" => self.ops.reveal(path)?,
            "copy-path" => {
                self.host.copy_text(path)?;
                return Ok(Outcome::Status("Path copied".into()));
            }
            "copy-name" => {
                self.host.copy_text(name)?;
                return Ok(Outcome::Status("Name copied".into()));
            }
            "copy-file" => {
                self.ops.copy_file(path)?;
                return Ok(Outcome::Status("File copied".into()));
            }
            "paste" => {
                let target = self.host.target_window();
                self.ops.copy_file(path)?;
                self.host.hide_panel();
                self.ops.paste_into(target)?;
            }
            "trash" => {
                // Never the home folder, a scope or something outside every scope.
                if !self.files.is_indexed(path) || !self.files.is_indexed(folder) {
                    return Err("Only files inside your search scopes can be moved from here.".into());
                }
                self.ops.recycle(&[path.to_owned()])?;
                self.files.refresh(folder);
                self.host.toast("Moved to the Recycle Bin");
                return Ok(Outcome::Refresh);
            }
            _ => return Err("That action doesn't exist.".into()),
        }
        Ok(Outcome::Close)
    }

    // System commands

    fn system(self: &Arc<Self>, action: system::Action) -> Result<Outcome> {
        use system::Action::*;
        if !is_on(&self.host.settings(), "systemActionsEnabled") {
            return Err("System actions are turned off in Settings.".into());
        }
        if let Some((title, message)) = system::question(action) {
            return Ok(self.ask(Question {
                title: title.into(),
                message: message.into(),
                detail: String::new(),
                confirm: system::ALL.iter().find(|i| i.action == action).map_or("OK", |i| i.title).into(),
                danger: true,
                job: Job::System(action),
            }));
        }
        if let Some(level) = system::preset(action) {
            self.ops.set_volume(level)?;
            self.toast_volume()?;
            return Ok(Outcome::Close);
        }
        match action {
            SetVolume => return Ok(Outcome::View("volume".into())),
            VolumeUp | VolumeDown => {
                self.ops.set_volume(system::stepped(self.ops.volume()?.level, action == VolumeUp))?;
                self.toast_volume()?;
            }
            EmptyTrash => {
                let items = self.ops.recycle_bin_items()?;
                if items == 0 {
                    self.host.toast("The Recycle Bin is already empty");
                    return Ok(Outcome::Close);
                }
                let what = if items == 1 { "The item".into() } else { format!("The {items} items") };
                return Ok(self.ask(Question {
                    title: "Empty the Recycle Bin?".into(),
                    message: format!("{what} in it will be permanently deleted."),
                    detail: String::new(),
                    confirm: "Empty Recycle Bin".into(),
                    danger: true,
                    job: Job::System(EmptyTrash),
                }));
            }
            QuitAllApps => {
                let windows = self.ops.open_windows();
                if windows.is_empty() {
                    self.host.toast("No open windows");
                    return Ok(Outcome::Close);
                }
                let count = if windows.len() == 1 { "1 window".into() } else { format!("{} windows", windows.len()) };
                return Ok(self.ask(Question {
                    title: format!("Close {count}?"),
                    message: "Applications with unsaved changes will ask you to save.".into(),
                    detail: windows.iter().map(|w| w.title.as_str()).collect::<Vec<_>>().join("\n"),
                    confirm: "Quit All".into(),
                    danger: true,
                    job: Job::CloseWindows(windows),
                }));
            }
            _ => self.system_now(action),
        }
        Ok(Outcome::Close)
    }

    /// On a thread, after the panel has closed, so the action meets the desktop as the person left it.
    fn system_now(self: &Arc<Self>, action: system::Action) {
        let microphone = action == system::Action::ToggleMicrophoneMute;
        if microphone && self.microphone_busy.swap(true, SeqCst) {
            return;
        }
        let inner = self.clone();
        let target = self.host.target_window();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(if cfg!(test) { 0 } else { 250 }));
            match inner.ops.system(action, target) {
                Ok(Some(message)) => inner.host.toast(&message),
                Ok(None) => {}
                Err(e) => inner.host.toast(&e),
            }
            if microphone {
                inner.microphone_busy.store(false, SeqCst);
            }
        });
    }

    fn toast_volume(&self) -> Result {
        let v = self.ops.volume()?;
        let percent = (v.level * 100.0).round();
        self.host.toast(&if v.muted { format!("Volume {percent}% (muted)") } else { format!("Volume {percent}%") });
        Ok(())
    }

    fn volume_rows(&self, text: &str) -> Vec<Row> {
        let row = |level: u32, title: String, section: &str| Row {
            id: format!("volume:{level}"),
            title,
            section: section.into(),
            symbol: "volume".into(),
            actions: vec![Action::new("open", "Set Volume", "")],
            ..Row::default()
        };
        if !text.trim().is_empty() {
            return system::percent(text)
                .map(|l| (l * 100.0).round() as u32)
                .map(|l| vec![row(l, format!("Set Volume to {l}%"), "")])
                .unwrap_or_default();
        }
        // The current level first, so a view opened by mistake changes nothing.
        let now = self.ops.volume().ok().map(|v| (v.level * 100.0).round() as u32);
        let current = now.map(|l| row(l, format!("{l}%"), "Current volume. Type a number to set another."));
        current.into_iter().chain((0..=10).map(|n| row(n * 10, format!("{}%", n * 10), "Set volume to"))).collect()
    }

    // Custom commands

    fn commands_on(&self) -> Result {
        if is_on(&self.host.settings(), "customCommandsEnabled") {
            Ok(())
        } else {
            Err("Custom commands are turned off in Settings.".into())
        }
    }

    fn command_rows(&self, text: &str) -> Vec<Row> {
        let create = Action::new("create", "Create Custom Command", "Ctrl+N");
        let edit = Action::new("edit", "Edit Custom Command", "Ctrl+E");
        let delete = Action::new("delete", "Delete Custom Command", "Ctrl+D");
        let mut rows: Vec<_> = self
            .library
            .all()
            .into_iter()
            .filter(|c| matches(text, &c.name))
            .map(|c| Row {
                id: format!("cmd.{}", c.id),
                highlights: query::highlights(text, &c.name),
                title: c.name,
                subtitle: c.command.lines().next().unwrap_or("").chars().take(120).collect(),
                accessory: if c.is_enabled { "" } else { "Disabled" }.into(),
                symbol: c.symbol,
                actions: if c.is_enabled {
                    vec![Action::new("run", "Run Command", ""), edit.clone(), create.clone(), Action::new("toggle", "Disable Command", ""), delete.clone()]
                } else {
                    vec![Action::new("toggle", "Enable Command", ""), edit.clone(), create.clone(), delete.clone()]
                },
                ..Row::default()
            })
            .collect();
        if rows.is_empty() {
            rows.push(Row {
                id: "create-command".into(),
                title: "Create Custom Command".into(),
                symbol: "plus".into(),
                actions: vec![Action::new("open", "Create Custom Command", "")],
                ..Row::default()
            });
        }
        rows
    }

    fn command_action(self: &Arc<Self>, id: &str, action: &str) -> Result<Outcome> {
        self.commands_on()?;
        let command = self.library.get(id).ok_or("That command was deleted.")?;
        match action {
            "open" | "run" => self.run_command(id, vec![]),
            "edit" => {
                *lock(&self.chosen) = Some(id.into());
                Ok(Outcome::View("command-editor".into()))
            }
            "create" => {
                *lock(&self.chosen) = None;
                Ok(Outcome::View("command-editor".into()))
            }
            "toggle" => {
                self.library.save(CustomCommand { is_enabled: !command.is_enabled, ..command })?;
                self.host.commands_changed();
                Ok(Outcome::Refresh)
            }
            "delete" => Ok(self.ask(Question {
                title: format!("Delete “{}”?", command.name),
                message: "Its script is deleted with it.".into(),
                detail: command.command,
                confirm: "Delete".into(),
                danger: true,
                job: Job::DeleteCommand(id.into()),
            })),
            _ => Err("That action doesn't exist.".into()),
        }
    }

    /// The one way in for the launcher, hotkeys and the forms, so the question can't be skipped.
    fn run_command(self: &Arc<Self>, id: &str, values: Vec<String>) -> Result<Outcome> {
        self.commands_on()?;
        let command = self.library.get(id).ok_or("That command was deleted.")?;
        if !command.is_enabled {
            return Err("That command is disabled.".into());
        }
        // An optional value deserves a chance to be typed too, so only an answered form skips the form.
        let answered = !command.arguments.is_empty() && values.len() == command.arguments.len();
        let Some(values) = command.complete(&values).filter(|_| answered || command.arguments.is_empty()) else {
            *lock(&self.chosen) = Some(id.into());
            return Ok(Outcome::View("command-arguments".into()));
        };
        if command.requires_confirmation {
            return Ok(self.ask(Question {
                title: format!("Run “{}”?", command.name),
                message: String::new(),
                detail: command.command.clone(),
                confirm: "Run Command".into(),
                danger: false,
                job: Job::Run { id: id.into(), values },
            }));
        }
        self.start_command(&command, values)
    }

    fn start_command(self: &Arc<Self>, command: &CustomCommand, values: Vec<String>) -> Result<Outcome> {
        let host = self.host.clone();
        let quiet = !command.shows_output;
        let confirm = command.shows_confirmation;
        let started = run::start(command, values, self.files.home(), move |event| match event {
            Event::Output { run, text, revision, trimmed } => {
                host.emit("output", json!({ "run": run, "text": text, "revision": revision, "trimmed": trimmed }));
            }
            Event::Done(done) => {
                if quiet {
                    let last = run::last_line(&done.log).map(|l| l.chars().take(160).collect::<String>());
                    match done.state {
                        State::Failed => host.toast(&format!("{} failed: {}", done.name, last.unwrap_or_else(|| exit_text(done.exit_code)))),
                        State::Succeeded if confirm => host.toast(&last.unwrap_or_else(|| format!("Ran {}", done.name))),
                        _ => {}
                    }
                }
                host.emit("command-done", json!({ "run": done.run }));
            }
        })?;
        *lock(&self.run) = Some(started);
        Ok(if quiet { Outcome::Close } else { Outcome::View("output".into()) })
    }

    fn import(&self) {
        let Some(folder) = self.ops.choose_folder("Choose a folder of Raycast script commands") else { return };
        let found = commands::import::scan(folder.as_ref());
        let known: Vec<String> = self.library.all().iter().map(|c| c.name.to_lowercase()).collect();
        let new: Vec<_> = found.iter().filter(|c| !known.contains(&c.name.trim().to_lowercase())).cloned().collect();
        if new.is_empty() {
            self.host.toast(if found.is_empty() { "No script commands in that folder" } else { "Those scripts are already here" });
            return;
        }
        let count = if new.len() == 1 { "1 command".into() } else { format!("{} commands", new.len()) };
        self.confirm.set(Question {
            title: format!("Import {count}?"),
            message: "They can run anything on this PC, so import only scripts you trust.".into(),
            detail: new.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join("\n"),
            confirm: "Import".into(),
            danger: false,
            job: Job::Import(new),
        });
        self.host.show_view("confirm");
    }

    // Uninstalling

    fn app(&self, id: &str) -> Option<Installed> {
        let mut apps = lock(&self.installed);
        if apps.is_empty() {
            *apps = self.ops.installed();
            apps.sort_by_key(|a| a.name.to_lowercase());
        }
        apps.iter().find(|a| a.id == id).cloned()
    }

    fn uninstall_rows(&self, text: &str) -> Vec<Row> {
        self.app("");
        let apps = lock(&self.installed);
        apps.iter()
            .filter(|a| matches(text, &a.name))
            .map(|a| Row {
                badges: vec![],
                id: format!("app:{}", a.id),
                title: a.name.clone(),
                subtitle: a.publisher.clone(),
                accessory: a.bytes.map_or(a.version.clone(), preview::bytes),
                section: "Applications".into(),
                has_icon: a.icon.is_some(),
                symbol: "app".into(),
                highlights: query::highlights(text, &a.name),
                actions: {
                    let mut actions = vec![Action::new("open", "Uninstall Application", "")];
                    if a.folder.is_some() {
                        actions.push(Action::new("reveal", "Show in File Explorer", "Ctrl+Enter"));
                    }
                    actions.push(Action::new("copy-name", "Copy Name", "Ctrl+Shift+C"));
                    actions
                },
            })
            .collect()
    }

    fn app_action(&self, id: &str, action: &str) -> Result<Outcome> {
        let app = self.app(id).ok_or("That application is no longer installed.")?;
        match action {
            "open" => Ok(self.ask(Question {
                title: format!("Uninstall “{}”?", app.name),
                message: match app.removal {
                    Removal::Store(_) => "It will be removed for you, together with its data.".into(),
                    Removal::Command(_) => {
                        "Its own uninstaller will open. Afterwards Niwcast looks for files it left behind.".into()
                    }
                },
                detail: String::new(),
                confirm: "Uninstall".into(),
                danger: true,
                job: Job::Uninstall(app),
            })),
            "reveal" => {
                self.ops.open(app.folder.as_deref().ok_or("Its folder isn't known.")?)?;
                Ok(Outcome::Close)
            }
            "copy-name" => {
                self.host.copy_text(&app.name)?;
                Ok(Outcome::Status("Name copied".into()))
            }
            _ => Err("That action doesn't exist.".into()),
        }
    }

    fn uninstall(self: &Arc<Self>, app: Installed) -> Result {
        // Before anything goes: the names of the programs that stay protect their folders.
        let others = self.ops.installed();
        if matches!(app.removal, Removal::Command(_)) {
            self.ops.uninstall(&app)?;
        } else {
            self.host.toast(&format!("Uninstalling {}…", app.name));
        }
        let inner = self.clone();
        std::thread::spawn(move || {
            if matches!(app.removal, Removal::Store(_)) {
                let done = inner.ops.uninstall(&app);
                return inner.host.toast(&done.map_or_else(|e| e, |()| format!("{} was uninstalled", app.name)));
            }
            // Uninstallers start others and exit early, so the registry entry tells when it is over.
            let (pause, limit) = if cfg!(test) { (10, 5) } else { (2_000, 1_800) };
            let start = Instant::now();
            while inner.ops.is_installed(&app) {
                if start.elapsed() > Duration::from_secs(limit) || inner.stopping.load(SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(pause));
            }
            // It may still be deleting its own folders.
            std::thread::sleep(Duration::from_millis(pause));
            lock(&inner.installed).clear();
            let left = uninstall::leftovers(&app, &others, &inner.ops.leftover_roots());
            inner.host.toast(&if left.is_empty() {
                format!("{} was uninstalled", app.name)
            } else {
                format!("{} was uninstalled and left {} behind", app.name, folders(left.len()))
            });
            if !left.is_empty() {
                *lock(&inner.leftovers) = Some((app.name, left));
                inner.host.show_view("leftovers");
            }
        });
        Ok(())
    }

    /// Only folders the scan found, whatever the page asks for.
    fn known_leftovers(&self, paths: &[String]) -> Result<Vec<String>> {
        let known = lock(&self.leftovers);
        let known = known.as_ref().map_or(&[][..], |l| &l.1);
        if paths.is_empty() || !paths.iter().all(|p| known.iter().any(|l| l.path == *p)) {
            return Err("Choose at least one of the folders in the list.".into());
        }
        Ok(paths.to_vec())
    }

    // Answers

    fn perform(self: &Arc<Self>, job: Job) -> Result<Outcome> {
        match job {
            Job::System(action) => self.system_now(action),
            Job::CloseWindows(windows) => self.ops.close_windows(&windows),
            Job::Run { id, values } => {
                self.commands_on()?;
                let command = self.library.get(&id).ok_or("That command was deleted.")?;
                return self.start_command(&command, values);
            }
            Job::DeleteCommand(id) => {
                self.library.remove(&id)?;
                self.host.commands_changed();
                return Ok(Outcome::View("commands".into()));
            }
            Job::Import(commands) => {
                self.commands_on()?;
                let added = self.library.import(commands)?;
                self.host.commands_changed();
                self.host.toast(&if added == 1 { "Imported 1 command".into() } else { format!("Imported {added} commands") });
                return Ok(Outcome::View("commands".into()));
            }
            Job::Uninstall(app) => self.uninstall(app)?,
            Job::RemoveLeftovers(paths) => {
                self.ops.recycle(&paths)?;
                *lock(&self.leftovers) = None;
                self.host.toast(&format!("Moved {} to the Recycle Bin", folders(paths.len())));
            }
        }
        Ok(Outcome::Close)
    }
}

fn exit_text(code: Option<i32>) -> String {
    code.map_or("it ended early".into(), |c| format!("exit code {c}"))
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
