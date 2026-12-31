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
use files::favorites::Favorites;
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
    favorites: Favorites,
    library: Library,
    confirm: Confirm,
    /// The run in the output window. One without Show output never takes its place.
    run: Mutex<Option<Arc<Run>>>,
    /// The newest line for `shell`, for Run Again. It isn't in the library.
    line: Mutex<String>,
    /// The command whose arguments are being typed, or that is being edited.
    chosen: Mutex<Option<String>>,
    installed: Mutex<Vec<Installed>>,
    leftovers: Mutex<Option<(String, Vec<Leftover>)>>,
    /// What the Quick Look window shows, while that is open.
    looking: Mutex<Option<Looking>>,
    /// The copied file beside the clipboard list, whose pages may be drawn.
    copied: Mutex<Option<String>>,
    /// What the volume box shows, and how often it was asked for.
    volume_box: Mutex<(u64, Value)>,
    microphone_busy: AtomicBool,
    stopping: AtomicBool,
}

/// What Quick Look shows.
enum Looking {
    File(String),
    /// A copied picture, which has no file. Holds the whole answer for the page.
    Picture(Value),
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
            favorites: Favorites::open(host.data_dir().join("favorites.json"), &files::policy::tidy(&home)),
            files: FileSearch::new(host.clone(), home, watch),
            host,
            ops,
            library,
            confirm: Confirm::default(),
            looking: Mutex::default(),
            copied: Mutex::default(),
            volume_box: Mutex::default(),
            run: Mutex::default(),
            line: Mutex::default(),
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
const FAVORITES: &str = "favorite-files";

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

const SET_VOLUME: &str = "sys.set-volume";
const VOLUME_RANGE: &str = "Choose a volume from 0 to 100.";

/// `volume` by name, in order, or as the link's text.
fn typed_volume(input: &LinkInput) -> Option<String> {
    input.values(&["volume"]).remove(0)
}

/// `50` or `50%`. Nothing outside 0 to 100.
fn volume_level(typed: &str) -> Option<f64> {
    let typed = typed.trim();
    typed.strip_suffix('%').unwrap_or(typed).trim_end().parse().ok().filter(|level| (0.0..=100.0).contains(level))
}

impl FilesSystem {
    /// What a command still needs is asked for beside the search box, with the `given` values filled in.
    /// A hidden command has no row there, so it keeps its form.
    fn asked_beside(&self, id: &str, done: Outcome, given: Values) -> Outcome {
        let command = format!("cmd.{id}");
        let asks = done == Outcome::View("command-arguments".into()) && self.commands().iter().any(|c| c.id == command && !c.unlisted);
        if asks { Outcome::Ask { id: command, values: given } } else { done }
    }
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
                let command = Command::new(format!("sys.{}", i.id), i.title, i.symbol).keywords(i.keywords.iter().copied());
                Command { kind: "System Action".into(), ..command }
            }));
        }
        if is_on(&settings, "customCommandsEnabled") {
            list.push(Command::new("create-command", "Create Custom Command", "plus").keywords(["script", "shell"]));
            list.push(Command::new("search-commands", "Search Custom Commands", "code").keywords(["script", "shell"]));
            list.push(Command::new("command-output", "Show Command Output", "log"));
            list.push(Command::new("import-scripts", "Import Raycast Scripts", "folder"));
            // Hidden ones are listed too: their hotkeys and links keep working.
            let shown = is_on(&settings, "customCommandsShowInLauncher");
            list.extend(self.0.library.all().into_iter().filter(|c| c.is_enabled).map(|c| Command {
                kind: "Custom Command".into(),
                actions: vec![
                    Action::new("open", "Run Command", "Enter"),
                    Action::new("edit", "Edit Custom Command", "Ctrl+E"),
                    Action::new("hide", "Hide from Search", ""),
                ],
                unlisted: !(shown && c.shows_in_root_search),
                inputs: inputs(&c),
                ..Command::new(format!("cmd.{}", c.id), c.name, c.symbol)
            }));
        }
        list
    }

    fn home_rows(&self) -> Vec<Row> {
        let inner = &self.0;
        // The app puts these among its own favorites, in the person's order.
        inner.favorite_files().iter().map(|f| Row { section: "Favorites".into(), ..inner.file_row(f, "") }).collect()
    }

    fn search(&self, text: &str) -> Vec<Row> {
        let inner = &self.0;
        if text.trim().is_empty() {
            return vec![];
        }
        // Favorites answer even while other files stay out of the launcher.
        let mut found: Vec<_> = inner.favorite_files().into_iter().filter(|f| matches(text, split_path(&f.path).1)).collect();
        if is_on(&inner.host.settings(), "fileSearchShowInLauncher") && query::answers_launcher(text) {
            let more = inner.files.search(text, Filter::All);
            let new = more.into_iter().filter(|m| !found.iter().any(|f| files::policy::same(&f.path, &m.path)));
            let new: Vec<_> = new.collect();
            found.extend(new);
        }
        found.iter().take(query::LAUNCHER_LIMIT).map(|f| inner.file_row(f, text)).collect()
    }

    fn rows(&self, view: &str, text: &str) -> Result<Vec<Row>> {
        match view {
            "uninstall" => Ok(self.0.uninstall_rows(text)),
            _ => Err("That view doesn't exist.".into()),
        }
    }

    fn run(&self, id: &str, action: &str, text: &str) -> Result<Outcome> {
        let inner = &self.0;
        if let Some(path) = id.strip_prefix("file:") {
            return inner.file_action(path, action);
        }
        if let Some(id) = id.strip_prefix("sys.") {
            return inner.system(system::find(id).ok_or("That command doesn't exist.")?.action);
        }
        if let Some(id) = id.strip_prefix("cmd.") {
            return Ok(self.asked_beside(id, inner.command_action(id, action)?, Values::new()));
        }
        if let Some(id) = id.strip_prefix("app:") {
            return inner.app_action(id, action);
        }
        match id {
            "search-files" => Ok(Outcome::View("files".into())),
            // One line typed in the launcher. It works with custom commands off, as in Tinycast.
            "shell" => inner.run_line(text),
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
            "command-output" => {
                inner.show_output()?;
                Ok(Outcome::Close)
            }
            "import-scripts" => {
                let inner = inner.clone();
                std::thread::spawn(move || inner.import());
                Ok(Outcome::Close)
            }
            _ => Err("That command doesn't exist.".into()),
        }
    }

    fn takes(&self, id: &str, input: &LinkInput) -> bool {
        id != SET_VOLUME || typed_volume(input).is_none_or(|v| volume_level(&v).is_some())
    }

    fn run_from_link(&self, id: &str, input: &LinkInput) -> Result<Option<Outcome>> {
        let inner = &self.0;
        if id == SET_VOLUME {
            let Some(typed) = typed_volume(input) else { return Ok(None) };
            if !is_on(&inner.host.settings(), "systemActionsEnabled") {
                return Err("System actions are turned off in Settings.".into());
            }
            return inner.set_volume(volume_level(&typed).ok_or(VOLUME_RANGE)?).map(Some);
        }
        let Some(command) = id.strip_prefix("cmd.").and_then(|id| inner.library.get(id)) else { return Ok(None) };
        if command.arguments.is_empty() || (input.arguments.is_none() && input.text.is_none()) {
            return Ok(None);
        }
        let names: Vec<&str> = command.arguments.iter().map(|a| a.name.as_str()).collect();
        let values: Vec<String> = input.values(&names).into_iter().map(Option::unwrap_or_default).collect();
        let given = values.iter().enumerate().filter(|(_, v)| !v.is_empty()).map(|(i, v)| (i.to_string(), v.clone())).collect();
        Ok(Some(self.asked_beside(&command.id, inner.run_command(&command.id, values)?, given)))
    }

    fn run_with(&self, id: &str, action: &str, query: &str, values: &Values) -> Result<Outcome> {
        match id.strip_prefix("cmd.").filter(|_| action == "open") {
            Some(id) => {
                let count = self.0.library.get(id).map_or(0, |c| c.arguments.len());
                self.0.run_command(id, (0..count).map(|i| values.get(&i.to_string()).cloned().unwrap_or_default()).collect())
            }
            None => self.run(id, action, query),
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
            "status" => Ok(json!(inner.files.status())),
            // For an app's own row in the main search, which knows it by what starts it.
            "uninstallApp" => {
                let (target, name) = (text("target")?, text("name")?);
                lock(&inner.installed).clear();
                inner.app("");
                let found = uninstall::behind(&target, args["path"].as_str(), &name, &lock(&inner.installed)).map(|a| a.id.clone());
                let id = found.ok_or_else(|| format!("No uninstaller was found for “{name}”. It may be part of Windows, or need no installing."))?;
                to_json(inner.app_action(&id, "open")?)
            }
            "preview" => inner.preview(&text("path")?, false),
            "pdfPage" => {
                let number = |key: &str| args[key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or("Which page?");
                let png = inner.ops.pdf_page(inner.shown_file(&text("path")?)?, number("page")?, number("width")?);
                Ok(png.map_or(Value::Null, |p| json!(preview::data_url(&p))))
            }
            "quickLook" => {
                let path = text("path")?;
                inner.known_file(&path)?;
                inner.quick_look(Looking::File(path), args["toggle"] == json!(true))
            }
            // For clipboard history, so also with file search off.
            "quickLookCopied" => {
                let what = match args["path"].as_str() {
                    Some(path) => Looking::File(local_file(path)?.into()),
                    None => Looking::Picture(json!({ "name": "Image", "type": text("type")?, "image": text("image")? })),
                };
                inner.quick_look(what, args["toggle"] == json!(true))
            }
            "previewCopied" => {
                let path = text("path")?;
                let shown = inner.show_file(local_file(&path)?, false);
                *lock(&inner.copied) = Some(path);
                Ok(shown)
            }
            "closeQuickLook" => {
                inner.close_quick_look();
                Ok(Value::Null)
            }
            "quickLookFile" => {
                let path = match &*lock(&inner.looking) {
                    None => return Err("Nothing to look at.".into()),
                    Some(Looking::Picture(shown)) => return Ok(shown.clone()),
                    Some(Looking::File(path)) => path.clone(),
                };
                let mut shown = inner.show_file(local_file(&path)?, true);
                shown["path"] = json!(path);
                Ok(shown)
            }
            "dragFile" => {
                let path = inner.known_file(&text("path")?)?.to_owned();
                let (ops, host) = (inner.ops.clone(), inner.host.clone());
                inner.host.on_main_thread(Box::new(move || match ops.drag(&path) {
                    Ok(true) => host.hide_panel(),
                    Ok(false) => {}
                    Err(e) => host.toast(&e),
                }));
                Ok(Value::Null)
            }
            "volume" => {
                let v = inner.ops.volume()?;
                Ok(json!({ "percent": percent(v.level), "muted": v.muted }))
            }
            "setVolume" => {
                let level = args["percent"].as_f64().filter(|p| (0.0..=100.0).contains(p)).ok_or(VOLUME_RANGE)?;
                to_json(inner.set_volume(level)?)
            }
            "volumeBox" => Ok(lock(&inner.volume_box).1.clone()),
            "commands" => {
                let all = inner.library.all();
                let found: Vec<_> = all.iter().filter(|c| matches(&text("query").unwrap_or_default(), &c.name)).collect();
                // The settings area knows shortcuts. Without it the details just don't show them.
                let ids: Vec<_> = found.iter().map(|c| format!("{ID}:cmd.{}", c.id)).collect();
                let shortcuts = inner.host.ask("settings", "shortcuts", json!({ "commands": ids })).unwrap_or_default();
                let rows: Vec<_> = found.iter().enumerate().map(|(i, c)| inner.command_row(c, &args["query"], shortcuts[i].as_str())).collect();
                Ok(json!({ "any": !all.is_empty(), "rows": rows }))
            }
            "commandAction" => to_json(inner.command_action(&text("id")?, &text("action")?)?),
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
            // The dialog takes the keyboard, so the panel hides. The page then asks for `showEditor` to go on.
            "chooseFolder" => {
                inner.commands_on()?;
                Ok(json!(inner.ops.choose_folder("Choose the folder the command starts in")))
            }
            "showEditor" => {
                inner.commands_on()?;
                inner.host.show_view("command-editor");
                Ok(Value::Null)
            }
            "ignoredByDefault" => Ok(json!(files::policy::DEFAULT_IGNORES)),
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
                let done = run.snapshot();
                if done.command_id.is_empty() {
                    let line = lock(&inner.line).clone();
                    inner.run_line(&line)?;
                    return Ok(Value::Null);
                }
                // Asked from the output window, so a question has to open the panel.
                if let Outcome::View(view) = inner.run_command(&done.command_id, run.values.clone())? {
                    inner.host.show_view(&view);
                }
                Ok(Value::Null)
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
                    title: tr!("Move {0} to the Recycle Bin?", folders(paths.len())),
                    message: tr!("They were left behind by {0}. You can put them back from the Recycle Bin.", app),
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
        vec![
            Collection { id: COLLECTION.into(), title: "Custom Commands".into(), sensitive: false },
            Collection { id: FAVORITES.into(), title: "Favorite Files".into(), sensitive: false },
        ]
    }

    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        if collection == FAVORITES {
            return Ok(self.0.favorites.export()?.into_iter().map(|(path, is_dir)| (path, json!({ "isDir": is_dir }))).collect());
        }
        if collection != COLLECTION {
            return Err("This has nothing to export.".into());
        }
        self.0.library.export()?.into_iter().map(|(id, c)| Ok((id, to_json(c)?))).collect()
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        if collection == FAVORITES {
            self.0.favorites.import(key, value.map(|v| v["isDir"] == json!(true)))?;
            self.0.host.emit("home", Value::Null);
            return Ok(());
        }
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
    if n == 1 { tr!("1 folder") } else { tr!("{0} folders", n) }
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

/// 0 to 100.
fn percent(level: f32) -> u32 {
    (level.clamp(0.0, 1.0) * 100.0).round() as u32
}

/// `into` is the app a pasted file goes to, if its name is known.
fn file_actions(is_dir: bool, favorite: bool, into: Option<&str>) -> Vec<Action> {
    let mut actions = vec![
        Action::new("open", if is_dir { "Open Folder" } else { "Open File" }, ""),
        Action::new("reveal", "Show in File Explorer", "Ctrl+Enter"),
        Action::new("quick-look", "Quick Look", "Ctrl+Y"),
        Action::new("share", "Share…", ""),
        Action::new("favorite", if favorite { "Remove from Favorites" } else { "Add to Favorites" }, "Ctrl+Shift+F"),
        Action::new("copy-file", "Copy File", "Ctrl+Alt+C"),
        Action::new("paste", &format!("Paste File to {}", into.unwrap_or("Active App")), "Ctrl+Shift+V"),
        Action::new("copy-name", "Copy Name", "Ctrl+Alt+Shift+C"),
        Action::new("copy-path", "Copy Path", "Ctrl+Shift+C"),
        Action::new("trash", "Move to Recycle Bin", "Ctrl+X"),
    ];
    if is_dir {
        actions.remove(2);
    }
    actions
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

    /// The app that was active before the panel opened. The navigation area knows names.
    fn active_app(&self) -> Option<String> {
        let name = self.host.ask("navigation", "appOf", json!({ "window": self.host.target_window() })).ok()?;
        name.as_str().map(str::to_owned)
    }

    fn file_list(&self, text: &str, filter: Filter) -> Value {
        let into = self.active_app();
        let rows: Vec<_> = self
            .files
            .search(text, filter)
            .into_iter()
            .map(|f| {
                let (folder, name) = split_path(&f.path);
                let parent = split_path(folder).1;
                json!({ "path": f.path, "name": name, "isDir": f.is_dir, "parent": parent,
                        "highlights": query::highlights(text, name), "actions": file_actions(f.is_dir, self.favorites.contains(&f.path), into.as_deref()) })
            })
            .collect();
        json!({ "rows": rows, "status": self.files.status() })
    }

    fn favorite_files(&self) -> Vec<files::index::Found> {
        if self.files.is_on() { self.favorites.all() } else { vec![] }
    }

    fn file_row(&self, f: &files::index::Found, text: &str) -> Row {
        let (folder, name) = split_path(&f.path);
        let mut actions = file_actions(f.is_dir, self.favorites.contains(&f.path), None);
        // The Quick Look window belongs to the Search Files page, which closes it again.
        actions.retain(|a| a.id != "quick-look");
        Row {
            title: name.into(),
            subtitle: abbreviate(folder, self.files.home()),
            accessory: if f.is_dir { "Folder" } else { "File" }.into(),
            section: "Files".into(),
            has_icon: true,
            symbol: if f.is_dir { "folder" } else { "file" }.into(),
            color: String::new(),
            badges: vec![],
            highlights: query::highlights(text, name),
            actions,
            id: format!("file:{}", f.path),
            ..Row::default()
        }
    }

    fn preview(&self, path: &str, large: bool) -> Result<Value> {
        Ok(self.show_file(self.known_file(path)?, large))
    }

    fn show_file(&self, path: &str, large: bool) -> Value {
        preview::preview(&*self.ops, path, self.files.home(), large, |p| self.host.file_url(p).ok())
    }

    /// Opens the large preview, or shows something else in it. `toggle` closes it if it is open. Says whether it is open now.
    fn quick_look(&self, what: Looking, toggle: bool) -> Result<Value> {
        let was = lock(&self.looking).is_some();
        if was && toggle {
            self.close_quick_look();
            return Ok(json!(false));
        }
        *lock(&self.looking) = Some(what);
        if was {
            self.host.emit("quick-look", Value::Null);
            return Ok(json!(true));
        }
        // Without the keyboard, so the arrows still move through the list behind it.
        let opened = self.host.open_window(Window {
            name: "quick-look".into(),
            page: "quick-look.html".into(),
            title: "Quick Look".into(),
            width: 900.0,
            height: 640.0,
            position: self.ops.place(0.5, 900.0, 640.0),
            always_on_top: true,
            focus: false,
            ..Window::default()
        });
        if opened.is_err() {
            *lock(&self.looking) = None;
        }
        opened.map(|()| json!(true))
    }

    fn close_quick_look(&self) {
        if lock(&self.looking).take().is_some() {
            self.host.close_window("quick-look");
            self.host.emit("quick-look-closed", Value::Null);
        }
        self.ops.close_preview();
    }

    /// Paths come back from a web page: only a real one on this PC will do.
    fn known_file<'a>(&self, path: &'a str) -> Result<&'a str> {
        if !self.files.is_on() {
            return Err(NOT_FROM_HERE.into());
        }
        local_file(path)
    }

    /// As `known_file`. The file in Quick Look or beside the clipboard list may be a copied one, which works with file search off.
    fn shown_file<'a>(&self, path: &'a str) -> Result<&'a str> {
        let looking = matches!(&*lock(&self.looking), Some(Looking::File(now)) if now == path);
        let looking = looking || lock(&self.copied).as_deref() == Some(path);
        if looking { local_file(path) } else { self.known_file(path) }
    }

    fn file_action(&self, path: &str, action: &str) -> Result<Outcome> {
        let path = self.known_file(path)?;
        let (folder, name) = split_path(path);
        let ask_failed = |title: String, e: String| self.failed(&title, e, None);
        match action {
            "open" => {
                if let Err(e) = self.ops.open(path) {
                    return Ok(ask_failed(tr!("Couldn’t Open {0}", name), e));
                }
            }
            "reveal" => self.ops.reveal(path)?,
            "copy-path" => {
                self.host.copy_text(path)?;
                return Ok(Outcome::Status("Copied path".into()));
            }
            "copy-name" => {
                self.host.copy_text(name)?;
                return Ok(Outcome::Status("Copied name".into()));
            }
            "copy-file" => {
                self.ops.copy_file(path)?;
                return Ok(Outcome::Status("Copied file".into()));
            }
            "favorite" => {
                let on = self.favorites.toggle(path, std::path::Path::new(path).is_dir())?;
                self.host.emit("home", Value::Null);
                self.host.toast(if on { "Added to Favorites" } else { "Removed from Favorites" });
                return Ok(Outcome::Refresh);
            }
            "share" => {
                self.host.hide_panel();
                if let Err(e) = self.ops.share(path) {
                    return Ok(ask_failed(tr!("Couldn’t Share {0}", name), e));
                }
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
                self.close_quick_look();
                if let Err(e) = self.ops.recycle(&[path.to_owned()]) {
                    return Ok(ask_failed(tr!("Couldn’t Recycle {0}", name), e));
                }
                self.files.refresh(folder);
                self.host.toast("Moved to the Recycle Bin");
                return Ok(Outcome::Refresh);
            }
            _ => return Err("That action doesn't exist.".into()),
        }
        Ok(Outcome::Close)
    }

    // Messages

    /// A message that stays until it is read, unlike a toast. `settings` is a page of Windows Settings that helps.
    fn failed(&self, title: &str, message: String, settings: Option<&'static str>) -> Outcome {
        self.ask(Question {
            title: title.into(),
            message,
            detail: String::new(),
            confirm: if settings.is_some() { "Open Windows Settings" } else { "OK" }.into(),
            danger: false,
            job: settings.map_or(Job::Dismiss, Job::OpenSettings),
        })
    }

    fn attempt(&self, title: &str, work: impl FnOnce() -> Result) -> Outcome {
        work().map_or_else(|e| self.failed(&tr!("“{0}” Failed", lang::tr(title)), e, None), |()| Outcome::Close)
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
        let title = system::ALL.iter().find(|i| i.action == action).map_or("", |i| i.title);
        if let Some(level) = system::preset(action) {
            return Ok(self.attempt(title, || {
                self.ops.set_volume(level)?;
                self.show_volume()
            }));
        }
        match action {
            SetVolume => return Ok(Outcome::View("volume".into())),
            VolumeUp | VolumeDown => {
                return Ok(self.attempt(title, || {
                    self.ops.set_volume(system::stepped(self.ops.volume()?.level, action == VolumeUp))?;
                    self.show_volume()
                }))
            }
            EmptyTrash => {
                let items = self.ops.recycle_bin_items()?;
                if items == 0 {
                    self.host.toast("The Recycle Bin is already empty");
                    return Ok(Outcome::Close);
                }
                return Ok(self.ask(Question {
                    title: "Empty the Recycle Bin?".into(),
                    message: match items {
                        1 => tr!("The item in it will be permanently deleted."),
                        n => tr!("The {0} items in it will be permanently deleted.", n),
                    },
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
                return Ok(self.ask(Question {
                    title: if windows.len() == 1 { tr!("Close 1 window?") } else { tr!("Close {0} windows?", windows.len()) },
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
            let done = match action {
                system::Action::ToggleMute => inner.ops.toggle_mute(false).and_then(|_| inner.show_volume()).map(|()| None),
                system::Action::ToggleMicrophoneMute => {
                    inner.ops.toggle_mute(true).map(|muted| inner.show_box(json!({ "microphone": true, "muted": muted }))).map(|()| None)
                }
                _ => inner.ops.system(action, target),
            };
            match done {
                Ok(Some(message)) => inner.host.toast(&message),
                Ok(None) => {}
                Err(e) => {
                    let title = system::ALL.iter().find(|i| i.action == action).map_or("", |i| i.title);
                    let refused = action == system::Action::ToggleBluetooth && e.starts_with("Windows didn't let");
                    inner.failed(&tr!("“{0}” Failed", lang::tr(title)), e, refused.then_some("ms-settings:privacy-radios"));
                    inner.host.show_view("confirm");
                }
            }
            if microphone {
                inner.microphone_busy.store(false, SeqCst);
            }
        });
    }

    /// `level` is a percentage that was checked.
    fn set_volume(self: &Arc<Self>, level: f64) -> Result<Outcome> {
        Ok(self.attempt("Set Volume", || {
            self.ops.set_volume((level / 100.0) as f32)?;
            self.show_volume()
        }))
    }

    fn show_volume(self: &Arc<Self>) -> Result {
        let v = self.ops.volume()?;
        self.show_box(json!({ "percent": percent(v.level), "muted": v.muted }));
        Ok(())
    }

    /// The box with the level bar. Its window is kept and hidden, so only the first one has to load.
    fn show_box(self: &Arc<Self>, state: Value) {
        const TITLE: &str = "Niwcast volume";
        let mine = {
            let mut now = lock(&self.volume_box);
            *now = (now.0 + 1, state.clone());
            now.0
        };
        self.host.emit("volume-box", state);
        let inner = self.clone();
        std::thread::spawn(move || {
            {
                static OPENING: Mutex<()> = Mutex::new(());
                let _one = lock(&OPENING);
                let at = inner.ops.place(0.88, 200.0, 100.0);
                if !at.is_some_and(|at| inner.ops.show_window(TITLE, Some(at))) {
                    let opened = inner.host.open_window(Window {
                        name: "volume".into(),
                        page: "volume.html".into(),
                        title: TITLE.into(),
                        width: 200.0,
                        height: 100.0,
                        position: at,
                        resizable: false,
                        always_on_top: true,
                        focus: false,
                        transparent: true,
                        ..Window::default()
                    });
                    if let Err(e) = opened {
                        inner.host.log(&format!("the volume box didn't open: {e}"));
                    }
                    std::thread::sleep(Duration::from_millis(if cfg!(test) { 0 } else { 700 }));
                }
            }
            std::thread::sleep(Duration::from_millis(1_600));
            if lock(&inner.volume_box).0 == mine {
                inner.ops.show_window(TITLE, None);
            }
        });
    }

    // Custom commands

    fn commands_on(&self) -> Result {
        if is_on(&self.host.settings(), "customCommandsEnabled") {
            Ok(())
        } else {
            Err("Custom commands are turned off in Settings.".into())
        }
    }

    fn command_row(&self, c: &CustomCommand, text: &Value, shortcut: Option<&str>) -> Value {
        let mut info = vec![
            ("Run In", if c.working_directory.is_empty() { tr!("Home folder") } else { c.working_directory.clone() }),
            ("Output", if c.shows_output { tr!("Show output") } else { tr!("Silent") }),
        ];
        if !c.arguments.is_empty() {
            let name = |(i, a): (usize, &commands::Argument)| format!("$args[{i}] · {}", if a.is_optional { tr!("{0} (optional)", a.name) } else { a.name.clone() });
            info.push(("Arguments", c.arguments.iter().enumerate().map(name).collect::<Vec<_>>().join(", ")));
        }
        if let Some(shortcut) = shortcut {
            info.push(("Shortcut", shortcut.into()));
        }
        if c.requires_confirmation {
            info.push(("Confirmation", tr!("Required before running")));
        }
        let edit = Action::new("edit", "Edit Custom Command", "Ctrl+E");
        let create = Action::new("create", "Create Custom Command", "Ctrl+N");
        let delete = Action::new("delete", "Delete Custom Command", "Ctrl+X");
        let actions = if c.is_enabled {
            vec![Action::new("run", "Run Command", ""), edit, create, Action::new("toggle", "Disable Command", ""), delete]
        } else {
            vec![Action::new("toggle", "Enable Command", ""), edit, create, delete]
        };
        json!({ "id": c.id, "name": c.name, "command": c.command, "symbol": c.symbol, "isEnabled": c.is_enabled, "info": info,
                "inputs": if c.is_enabled { inputs(c) } else { vec![] },
                "highlights": query::highlights(text.as_str().unwrap_or(""), &c.name), "actions": actions })
    }

    fn command_action(self: &Arc<Self>, id: &str, action: &str) -> Result<Outcome> {
        self.commands_on()?;
        if action == "create" {
            *lock(&self.chosen) = None;
            return Ok(Outcome::View("command-editor".into()));
        }
        let command = self.library.get(id).ok_or("That command was deleted.")?;
        match action {
            "open" | "run" => self.run_command(id, vec![]),
            "edit" => {
                *lock(&self.chosen) = Some(id.into());
                Ok(Outcome::View("command-editor".into()))
            }
            "hide" => {
                self.library.save(CustomCommand { shows_in_root_search: false, ..command })?;
                self.host.commands_changed();
                Ok(Outcome::Refresh)
            }
            "toggle" => {
                self.library.save(CustomCommand { is_enabled: !command.is_enabled, ..command })?;
                self.host.commands_changed();
                Ok(Outcome::Refresh)
            }
            "delete" => Ok(self.ask(Question {
                title: tr!("Delete “{0}”?", command.name),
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
        let Some(values) = command.complete(&values) else {
            *lock(&self.chosen) = Some(id.into());
            return Ok(Outcome::View("command-arguments".into()));
        };
        if command.requires_confirmation {
            return Ok(self.ask(Question {
                title: tr!("Run “{0}”?", command.name),
                message: String::new(),
                detail: command.command.clone(),
                confirm: "Run Command".into(),
                danger: false,
                job: Job::Run { id: id.into(), values },
            }));
        }
        self.start_command(&command, values)
    }

    /// Runs in the home folder with the profile loaded, because someone typing `ll` means their own alias.
    fn run_line(self: &Arc<Self>, line: &str) -> Result<Outcome> {
        let line = line.trim();
        if line.is_empty() {
            return Err("Type a command first.".into());
        }
        *lock(&self.line) = line.into();
        let command = CustomCommand {
            name: "Run Shell Command".into(),
            command: line.into(),
            loads_shell_environment: true,
            shows_output: true,
            ..CustomCommand::default()
        };
        self.start_command(&command, vec![])
    }

    fn start_command(self: &Arc<Self>, command: &CustomCommand, values: Vec<String>) -> Result<Outcome> {
        let (host, inner) = (self.host.clone(), Arc::downgrade(self));
        let quiet = !command.shows_output;
        let confirm = command.shows_confirmation;
        let may_need_profile = !command.loads_shell_environment && command.shell != commands::Shell::Cmd;
        let started = run::start(command, values, self.files.home(), move |event| match event {
            Event::Output { .. } if quiet => {}
            Event::Output { run, text, revision, trimmed } => {
                host.emit("output", json!({ "run": run, "text": text, "revision": revision, "trimmed": trimmed }));
            }
            Event::Done(done) => {
                if !quiet {
                    return host.emit("command-done", json!({ "run": done.run }));
                }
                let text = run::plain(&done.log);
                match done.state {
                    State::Failed => {
                        if let Some(inner) = inner.upgrade() {
                            inner.command_failed(&done, &text, may_need_profile);
                        }
                    }
                    State::Succeeded if confirm => {
                        let last = run::last_line(&text).map(|l| l.chars().take(160).collect());
                        host.toast(&last.unwrap_or_else(|| format!("Ran {}", done.name)));
                    }
                    _ => {}
                }
            }
        })?;
        if !quiet {
            *lock(&self.run) = Some(started);
            self.show_output()?;
        }
        Ok(Outcome::Close)
    }

    /// For a command without Show output: how it ended, and the end of what it printed.
    fn command_failed(&self, done: &run::Snapshot, text: &str, may_need_profile: bool) {
        const HINT: &str = "If it uses an alias or a function from your PowerShell profile, turn on Load shell environment for this command.";
        let ended = done.exit_code.map_or_else(|| tr!("The command ended early."), |c| tr!("The command exited with code {0}.", c));
        let hint = may_need_profile && done.exit_code == Some(run::NOT_FOUND);
        self.confirm.set(Question {
            title: tr!("“{0}” Failed", done.name),
            message: if hint { format!("{ended} {}", lang::tr(HINT)) } else { ended },
            detail: run::tail(text, 8 * 1024).into(),
            confirm: if hint { "Edit Command…" } else { "OK" }.into(),
            danger: false,
            job: if hint { Job::EditCommand(done.command_id.clone()) } else { Job::Dismiss },
        });
        self.host.show_view("confirm");
    }

    /// A window of its own, which stays open while the panel comes and goes.
    fn show_output(&self) -> Result {
        // One that is already open turns to the newest run.
        self.host.emit("command-started", Value::Null);
        self.host.open_window(Window {
            name: "output".into(),
            page: "output.html".into(),
            title: "Command Output".into(),
            width: 720.0,
            height: 460.0,
            decorations: true,
            ..Window::default()
        })
    }

    fn import(&self) {
        let Some(folder) = self.ops.choose_folder("Choose a folder of Raycast script commands") else { return };
        let commands::import::Scan { commands: found, skipped } = commands::import::scan(folder.as_ref());
        let known: Vec<String> = self.library.all().iter().map(|c| c.name.to_lowercase()).collect();
        let offered = found.len();
        let new: Vec<_> = found.into_iter().filter(|c| !known.contains(&c.name.trim().to_lowercase())).collect();
        let list = skipped.iter().map(|(file, why)| format!("{file}: {why}")).collect::<Vec<_>>().join("\n");
        let unusable = match skipped.len() {
            0 => String::new(),
            1 => tr!("1 script can’t run here."),
            n => tr!("{0} scripts can’t run here.", n),
        };
        if new.is_empty() {
            let why = if offered > 0 {
                "Every script in this folder is already in your library."
            } else if skipped.is_empty() {
                "No Raycast script commands were found in this folder."
            } else {
                ""
            };
            self.confirm.set(Question {
                title: "Nothing to Import".into(),
                message: format!("{} {unusable}", lang::tr(why)).trim().into(),
                detail: list,
                confirm: "OK".into(),
                danger: false,
                job: Job::Dismiss,
            });
            self.host.show_view("confirm");
            return;
        }
        self.confirm.set(Question {
            title: if new.len() == 1 { tr!("Import 1 command?") } else { tr!("Import {0} commands?", new.len()) },
            message: "They can run anything on this PC, so import only scripts you trust.".into(),
            detail: {
                let names = new.iter().map(|c| c.name.as_str()).collect::<Vec<_>>().join("\n");
                if list.is_empty() { names } else { format!("{names}\n\n{unusable}\n{list}") }
            },
            confirm: "Import".into(),
            danger: false,
            job: Job::Import { known: offered - new.len(), unusable: skipped.len(), commands: new },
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
                id: format!("app:{}", a.id),
                title: a.name.clone(),
                subtitle: a.publisher.clone(),
                accessory: a.bytes.map_or(a.version.clone(), preview::bytes),
                section: "Applications".into(),
                has_icon: a.icon.is_some(),
                symbol: "app".into(),
                color: String::new(),
                badges: vec![],
                highlights: query::highlights(text, &a.name),
                actions: {
                    let mut actions = vec![Action::new("open", "Uninstall Application", "")];
                    if a.folder.is_some() {
                        actions.push(Action::new("reveal", "Show in File Explorer", "Ctrl+Enter"));
                    }
                    actions.push(Action::new("copy-name", "Copy Name", "Ctrl+Shift+C"));
                    actions
                },
                ..Row::default()
            })
            .collect()
    }

    fn app_action(&self, id: &str, action: &str) -> Result<Outcome> {
        let app = self.app(id).ok_or("That application is no longer installed.")?;
        match action {
            "open" => Ok(self.ask(Question {
                title: tr!("Uninstall “{0}”?", app.name),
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
                return match done {
                    Ok(()) => {
                        inner.host.emit("app-uninstalled", Value::Null);
                        inner.host.toast(&format!("{} was uninstalled", app.name));
                    }
                    Err(e) => {
                        inner.failed(&format!("Couldn’t Uninstall {}", app.name), e, None);
                        inner.host.show_view("confirm");
                    }
                };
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
            inner.host.emit("app-uninstalled", Value::Null);
            let left = uninstall::leftovers(&app, &others, &inner.ops.leftover_roots());
            inner.host.toast(&if left.is_empty() {
                format!("{} was uninstalled", app.name)
            } else {
                tr!("{0} was uninstalled and left {1} behind", app.name, folders(left.len()))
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
                // Lets go of its hotkey and alias too.
                self.host.emit("command-gone", json!(format!("cmd.{id}")));
                self.host.commands_changed();
                return Ok(Outcome::View("commands".into()));
            }
            Job::Import { commands, known, unusable } => {
                self.commands_on()?;
                let offered = commands.len() + known;
                let added = self.library.import(commands)?;
                self.host.commands_changed();
                let mut said = if added == 1 { tr!("Imported 1 command.") } else { tr!("Imported {0} commands.", added) };
                if offered > added {
                    said += &format!(" {}", tr!("Skipped {0} already in your library.", offered - added));
                }
                if unusable > 0 {
                    said += &format!(" {}", tr!("{0} can’t run here.", unusable));
                }
                self.host.toast(&said);
                return Ok(Outcome::View("commands".into()));
            }
            Job::Dismiss => {}
            Job::OpenSettings(page) => self.ops.open(page)?,
            Job::EditCommand(id) => return self.command_action(&id, "edit"),
            Job::Uninstall(app) => {
                let title = format!("Couldn’t Uninstall {}", app.name);
                if let Err(e) = self.uninstall(app) {
                    return Ok(self.failed(&title, e, None));
                }
            }
            Job::RemoveLeftovers(paths) => {
                self.ops.recycle(&paths)?;
                *lock(&self.leftovers) = None;
                self.host.toast(&tr!("Moved {0} to the Recycle Bin", folders(paths.len())));
            }
        }
        Ok(Outcome::Close)
    }
}

/// Named by position, since two arguments may share a name.
fn inputs(c: &CustomCommand) -> Vec<Input> {
    c.arguments.iter().enumerate().map(|(i, a)| Input { is_optional: a.is_optional, ..Input::new(i.to_string(), &a.name) }).collect()
}

const NOT_FROM_HERE: &str = "That file can't be opened from here.";

fn local_file(path: &str) -> Result<&str> {
    if files::policy::is_network(path) || path.contains('\0') || !std::path::Path::new(path).is_absolute() {
        return Err(NOT_FROM_HERE.into());
    }
    std::fs::symlink_metadata(path).map(|_| path).map_err(|_| "That file is no longer there.".into())
}

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;
