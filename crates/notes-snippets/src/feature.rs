//! Joins everything to the app: commands, views, settings and the calls from `ui/`.
//! What happens when a snippet is used follows Tinycast (AGPL-3.0): Tinycast/Features/Snippets/UI/SnippetCoordinator.swift
#[cfg(windows)]
use crate::win::listen::{Heard, Listener};
use crate::{
    dates, dictionary,
    files,
    notes::{Notes, Place},
    snippets::{Library, Snippet, Stored},
    template::{self, Argument, Context, Source},
    text::{clipboard_texts, Insert, Target, TextBridge, TextError, Typed},
    win::{folder_watch::FolderWatch, note_window, tray::{Picked, Tray}},
    NOTES_TITLE,
};
use niwcast_feature::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard, Weak,
    },
};

pub const ID: &str = "notes-snippets";
/// `{clipboard offset=…}` can reach this far back.
const CLIPS: usize = 50;

/// The notes window's size, place and unfolded buttons.
const WINDOW_FILE: &str = "notes-window.json";

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    let inner = Arc::new_cyclic(|this| Inner {
        this: this.clone(),
        settings: Mutex::new(Settings::from(&host.settings())),
        library: Mutex::default(),
        library_problem: Mutex::default(),
        listener: Mutex::default(),
        tray: Mutex::default(),
        watch: Mutex::default(),
        browse: AtomicBool::new(false),
        window: Mutex::new(NoteWindow::read(&host.data_dir().join(WINDOW_FILE))),
        pending: Mutex::default(),
        draft: Mutex::default(),
        offered: Mutex::default(),
        current: Mutex::new(std::fs::read_to_string(host.data_dir().join("current-note.txt")).unwrap_or_default()),
        term: Mutex::default(),
        host,
    });
    // Set before anything can be saved. Reading the folder and hooking the keyboard can wait until the app is up.
    lock(&inner.library).folder = inner.folder(&lock(&inner.settings).snippets_folder, "Snippets");
    let later = inner.clone();
    std::thread::spawn(move || {
        later.reload();
        later.watch();
        later.listen();
        later.show_tray();
        later.host.commands_changed();
    });
    Ok(Box::new(NotesSnippets(inner)))
}

struct NotesSnippets(Arc<Inner>);

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    notes_enabled: bool,
    notes_renders_markdown: bool,
    notes_shows_formatting_bar: bool,
    notes_shows_in_tray: bool,
    notes_folder: String,
    snippets_enabled: bool,
    snippets_show_in_launcher: bool,
    snippet_default_action: String,
    snippets_folder: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notes_enabled: true,
            notes_renders_markdown: true,
            notes_shows_formatting_bar: true,
            notes_shows_in_tray: false,
            notes_folder: String::new(),
            // Turning this on is also agreeing to keywords being watched for.
            snippets_enabled: false,
            snippets_show_in_launcher: true,
            snippet_default_action: "paste".into(),
            snippets_folder: String::new(),
        }
    }
}

impl Settings {
    /// One bad value in a file edited by hand must not reset the others.
    fn from(value: &Value) -> Self {
        let d = Self::default();
        let flag = |key: &str, or: bool| value[key].as_bool().unwrap_or(or);
        let text = |key: &str| value[key].as_str().unwrap_or_default().trim().to_owned();
        Self {
            notes_enabled: flag("notesEnabled", d.notes_enabled),
            notes_renders_markdown: flag("notesRendersMarkdown", d.notes_renders_markdown),
            notes_shows_formatting_bar: flag("notesShowsFormattingBar", d.notes_shows_formatting_bar),
            notes_shows_in_tray: flag("notesShowsInTray", d.notes_shows_in_tray),
            notes_folder: text("notesFolder"),
            snippets_enabled: flag("snippetsEnabled", d.snippets_enabled),
            snippets_show_in_launcher: flag("snippetsShowInLauncher", d.snippets_show_in_launcher),
            snippet_default_action: if text("snippetDefaultAction") == "copy" { "copy" } else { "paste" }.into(),
            snippets_folder: text("snippetsFolder"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct NoteWindow {
    place: Option<Place>,
    /// Grows with the note, until someone drags the window to a height of their own.
    fits: bool,
    /// Whether the formatting buttons are unfolded.
    formatting: bool,
}

impl Default for NoteWindow {
    fn default() -> Self {
        Self { place: None, fits: true, formatting: false }
    }
}

impl NoteWindow {
    fn read(path: &Path) -> Self {
        std::fs::read(path).ok().and_then(|json| serde_json::from_slice(&json).ok()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    Paste,
    Copy,
}

/// The clipboard, selection and time as they were when the snippet was asked for.
#[derive(Clone)]
struct Moment {
    clipboard: Vec<String>,
    selection: String,
    now: dates::Moment,
}

/// A snippet waiting for its arguments.
struct Pending {
    snippet: Stored,
    arguments: Vec<Argument>,
    moment: Moment,
    how: How,
    target: Option<Target>,
    /// The keyword to replace, and its length.
    typed: Option<(String, usize)>,
}

struct Inner {
    this: Weak<Inner>,
    host: HostRef,
    settings: Mutex<Settings>,
    library: Mutex<Library>,
    /// Why the folder couldn't be read.
    library_problem: Mutex<Option<String>>,
    #[cfg(windows)]
    listener: Mutex<Option<Listener>>,
    #[cfg(not(windows))]
    listener: Mutex<Option<()>>,
    tray: Mutex<Option<Tray>>,
    /// Hears of snippet files changed by another program.
    watch: Mutex<Option<FolderWatch>>,
    window: Mutex<NoteWindow>,
    /// The notes window should open its list of notes.
    browse: AtomicBool,
    pending: Mutex<Option<Pending>>,
    /// What the snippet editor opens with.
    draft: Mutex<Value>,
    /// From a link, until the person says yes.
    offered: Mutex<Vec<Snippet>>,
    /// The note in the notes window.
    current: Mutex<String>,
    /// What the dictionary opens with.
    term: Mutex<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn read<T: DeserializeOwned>(args: &Value, key: &str) -> Result<T> {
    serde_json::from_value(args[key].clone()).map_err(|_| format!("Missing or wrong value: {key}."))
}

fn json_of(value: impl serde::Serialize) -> Result<Value> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn open_folder(path: &Path) -> Result {
    std::fs::create_dir_all(path).map_err(|e| format!("Couldn't open the folder: {e}"))?;
    let program = if cfg!(windows) { "explorer.exe" } else { "true" };
    std::process::Command::new(program).arg(path).spawn().map(drop).map_err(|e| format!("Couldn't open the folder: {e}"))
}

/// Opens the folder with this file selected.
fn show_file(path: &Path) -> Result {
    if !path.is_file() {
        return Err("That file isn't there any more.".into());
    }
    let mut explorer = std::process::Command::new(if cfg!(windows) { "explorer.exe" } else { "true" });
    // Explorer reads its own quotes, and a file name can't hold one.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::raw_arg(&mut explorer, format!("/select,\"{}\"", path.display()));
    explorer.spawn().map(drop).map_err(|e| format!("Couldn't open the folder: {e}"))
}

/// A link that opens this note. A note is known by its file name.
fn note_link(id: &str) -> String {
    let mut link = format!("niwcast://command/{ID}/notes.show?text=");
    for b in id.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => link.push(b as char),
            _ => link.push_str(&format!("%{b:02X}")),
        }
    }
    link
}

impl Inner {
    fn folder(&self, chosen: &str, name: &str) -> PathBuf {
        let chosen = Path::new(chosen);
        if chosen.is_absolute() { chosen.into() } else { self.host.data_dir().join(name) }
    }

    fn notes(&self) -> Notes {
        Notes { folder: self.folder(&lock(&self.settings).notes_folder, "Notes") }
    }

    /// Reads the snippet files again, so ones changed in another program count too.
    fn reload(&self) {
        let folder = self.folder(&lock(&self.settings).snippets_folder, "Snippets");
        // Locked while reading, so a save at the same moment isn't undone.
        let mut library = lock(&self.library);
        let loaded = Library::load(folder.clone());
        let changed;
        (*library, *lock(&self.library_problem)) = match loaded {
            Ok(new) => {
                changed = new.snippets != library.snippets;
                (new, None)
            }
            Err(e) => {
                changed = !library.snippets.is_empty();
                (Library { folder, ..Library::default() }, Some(e))
            }
        };
        drop(library);
        if changed {
            self.snippets_changed();
        }
    }

    /// Makes sure the snippets folder is being watched. It may only just have been made or chosen.
    fn watch(&self) {
        let folder = self.folder(&lock(&self.settings).snippets_folder, "Snippets");
        let mut watch = lock(&self.watch);
        if watch.as_ref().is_some_and(|w| w.watches(&folder)) {
            return;
        }
        let this = self.this.clone();
        *watch = FolderWatch::start(&folder, move || {
            if let Some(this) = this.upgrade() {
                this.reload();
            }
        })
        .ok();
    }

    fn snippets_changed(&self) {
        #[cfg(windows)]
        if let Some(listener) = &*lock(&self.listener) {
            listener.set_keywords(self.keywords());
        }
        self.host.commands_changed();
        self.host.emit("snippets-changed", json!({}));
    }

    #[cfg(windows)]
    fn keywords(&self) -> Vec<(String, String)> {
        let library = lock(&self.library);
        let enabled = library.snippets.iter().filter(|s| s.snippet.enabled);
        enabled.filter_map(|s| Some((s.id.clone(), s.snippet.keyword.clone()?))).collect()
    }

    /// Watches typing only while snippets are on.
    #[cfg(windows)]
    fn listen(&self) {
        let wanted = lock(&self.settings).snippets_enabled;
        let mut listener = lock(&self.listener);
        if !wanted {
            *listener = None;
        } else if listener.is_none() {
            let this = self.this.clone();
            let started = Listener::start(move |heard| {
                if let Some(this) = this.upgrade() {
                    this.heard(heard);
                }
            });
            match started {
                Ok(new) => {
                    new.set_keywords(self.keywords());
                    *listener = Some(new);
                    self.host.log("snippet keywords on");
                }
                Err(e) => {
                    self.host.log(&format!("snippet keywords failed to start: {e}"));
                    self.host.toast("Snippet keywords couldn't start. Restart Niwcast to try again.");
                }
            }
        }
    }

    #[cfg(not(windows))]
    fn listen(&self) {
        let _ = (&self.this, lock(&self.listener));
    }

    #[cfg(windows)]
    fn heard(&self, heard: Heard) {
        let Ok(snippet) = lock(&self.library).get(&heard.found.snippet).cloned() else { return };
        // A keyword just typed leaves nothing selected.
        let moment = self.moment(String::new());
        let typed = Some((heard.found.keyword.clone(), heard.found.length));
        let result = self.finish(Pending {
            snippet,
            arguments: vec![],
            moment,
            how: How::Paste,
            target: Some(heard.target.clone()),
            typed,
        }, &HashMap::new(), &|| heard.is_latest());
        match result {
            Ok(None) => self.host.log("snippet keyword expanded"),
            Ok(Some(pending)) => self.ask_arguments(pending),
            Err(e) => {
                self.host.log(&format!("snippet keyword not expanded: {e}"));
                if !matches!(e, TextError::Cancelled | TextError::PasswordField | TextError::FocusMoved) {
                    self.host.toast(&e.to_string());
                }
            }
        }
    }

    fn moment(&self, selection: String) -> Moment {
        Moment { clipboard: clipboard_texts(CLIPS), selection, now: dates::now() }
    }

    /// Expands and delivers. Gives the snippet back if it still needs arguments.
    fn finish(
        &self,
        mut p: Pending,
        arguments: &HashMap<String, String>,
        still_wanted: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<Pending>, TextError> {
        let expansion = {
            let library = lock(&self.library);
            let all: Vec<Source> = library.snippets.iter().map(Stored::source).collect();
            let context = Context {
                clipboard: p.moment.clipboard.clone(),
                selection: p.moment.selection.clone(),
                now: p.moment.now,
                locales: &dates::System,
                uuid: &|| uuid::Uuid::new_v4().to_string(),
            };
            template::expand(&p.snippet.source(), &all, &context, arguments)
        };
        if !expansion.missing.is_empty() {
            p.arguments = expansion.missing;
            return Ok(Some(p));
        }
        let name = &p.snippet.snippet.name;
        let done = match (p.how, &p.target) {
            (How::Copy, _) => {
                self.host.copy_text(&expansion.text).map_err(TextError::Failed)?;
                format!("Copied {name}")
            }
            (How::Paste, None) => return Err(TextError::Failed("there is no text field to paste into".into())),
            (How::Paste, Some(target)) => {
                let insert = Insert { text: expansion.text, caret_from_end: expansion.caret_from_end };
                let typed = p.typed.as_ref().map(|(keyword, length)| Typed { keyword, length: *length, still_wanted });
                TextBridge.deliver(target, &insert, typed.as_ref())?;
                format!("Inserted {name}")
            }
        };
        if p.snippet.snippet.show_confirmation {
            self.host.toast(&done);
        }
        Ok(None)
    }

    /// Someone picked a snippet in the launcher or pressed its hotkey.
    fn use_snippet(&self, id: &str, how: How) -> Result<Outcome> {
        let snippet = lock(&self.library).get(id)?.clone();
        let reads_selection = {
            let library = lock(&self.library);
            let all: Vec<Source> = library.snippets.iter().map(Stored::source).collect();
            template::reads_selection(&snippet.source(), &all)
        };
        let target = TextBridge.target_from(self.host.target_window());
        if how == How::Paste && target.is_none() {
            return Err("Click into a text field first, then use the snippet.".into());
        }
        // Reading the selection needs the other window in front.
        let selection = match &target {
            Some(target) if reads_selection => {
                self.host.hide_panel();
                // Without a selection the snippet still works, so a program that won't say isn't a failure.
                TextBridge.read_selection(target, true).ok().flatten().unwrap_or_default()
            }
            _ => String::new(),
        };
        let pending = Pending { snippet, arguments: vec![], moment: self.moment(selection), how, target, typed: None };
        self.deliver(pending, &HashMap::new())
    }

    fn deliver(&self, pending: Pending, arguments: &HashMap<String, String>) -> Result<Outcome> {
        // Ask first, so the panel doesn't close and open again.
        let needs_more = {
            let library = lock(&self.library);
            let all: Vec<Source> = library.snippets.iter().map(Stored::source).collect();
            let context = Context {
                clipboard: vec![],
                selection: String::new(),
                now: pending.moment.now,
                locales: &dates::English,
                uuid: &String::new,
            };
            !template::expand(&pending.snippet.source(), &all, &context, arguments).missing.is_empty()
        };
        if !needs_more && pending.how == How::Paste {
            self.host.hide_panel();
        }
        match self.finish(pending, arguments, &|| true) {
            Ok(None) => {}
            Ok(Some(pending)) => {
                // First, or closing it would take the keyboard from the dialog.
                self.host.hide_panel();
                self.ask_arguments(pending);
            }
            // The panel is closed by now, so an error shown there would go unseen.
            Err(e) => self.host.toast(&e.to_string()),
        }
        Ok(Outcome::Close)
    }

    /// Asks for a snippet's arguments in a small dialog, over the program the text goes to.
    fn ask_arguments(&self, pending: Pending) {
        // Tinycast's two widths: narrower when there is nothing to type.
        let narrow = pending.arguments.iter().all(|a| !a.options.is_empty());
        *lock(&self.pending) = Some(pending);
        let shown = self.host.open_window(Window {
            name: "arguments".into(),
            page: "arguments.html".into(),
            title: "Snippet".into(),
            // See-through around the dialog, for its corners and shadow. It stays hidden until the page has fitted it.
            width: if narrow { 370.0 } else { 500.0 },
            height: 0.0,
            resizable: false,
            always_on_top: true,
            transparent: true,
            ..Window::default()
        });
        match shown {
            // If one was open already, it has to be told.
            Ok(()) => self.host.emit("arguments", json!({})),
            Err(e) => {
                lock(&self.pending).take();
                self.host.toast(&e);
            }
        }
    }

    fn set_current(&self, id: &str) {
        let mut current = lock(&self.current);
        if *current != id {
            *current = id.into();
            let _ = std::fs::write(self.host.data_dir().join("current-note.txt"), id);
        }
    }

    fn show_note(&self, id: Option<&str>) -> Result<Outcome> {
        if let Some(id) = id {
            self.set_current(id);
        }
        let NoteWindow { place, .. } = lock(&self.window).clone();
        let place = place.filter(|p| p.width >= 200.0 && p.height >= 120.0);
        self.host.open_window(Window {
            name: "notes".into(),
            page: "notes.html".into(),
            title: NOTES_TITLE.into(),
            width: place.as_ref().map_or(440.0, |p| p.width),
            height: place.as_ref().map_or(180.0, |p| p.height),
            // A screen that was unplugged must not take the window with it.
            position: place.filter(note_window::is_on_screen).map(|p| (p.x, p.y)),
            always_on_top: true,
            ..Window::default()
        })?;
        // If the window was open already, it has to be told.
        self.host.emit("note-selected", json!({ "id": id }));
        Ok(Outcome::Close)
    }

    /// Show Notes closes the window if it is open. The page closes itself, once everything typed is saved.
    fn toggle_notes(&self) -> Result<Outcome> {
        if !note_window::is_open() {
            return self.show_note(None);
        }
        self.host.emit("notes-close", json!({}));
        Ok(Outcome::Close)
    }

    /// The list of notes hangs in the notes window. A window that is only just opening asks for it with `notes.browse`.
    fn browse_notes(&self) -> Result<Outcome> {
        self.browse.store(true, Ordering::SeqCst);
        let shown = self.show_note(None)?;
        self.host.emit("notes-browse", json!({}));
        Ok(shown)
    }

    fn show_tray(&self) {
        let settings = lock(&self.settings).clone();
        let mut tray = lock(&self.tray);
        if !(settings.notes_enabled && settings.notes_shows_in_tray) {
            *tray = None;
        } else if tray.is_none() {
            let this = self.this.clone();
            let started = Tray::start(move |picked| {
                let Some(this) = this.upgrade() else { return };
                let done = match picked {
                    Picked::Toggle => this.toggle_notes(),
                    Picked::Create => this.notes().create("").and_then(|id| this.show_note(Some(&id))),
                    Picked::Search => this.browse_notes(),
                };
                if let Err(e) = done {
                    this.host.toast(&e);
                }
            });
            match started {
                Ok(new) => *tray = Some(new),
                Err(e) => self.host.log(&format!("notes icon failed to start: {e}")),
            }
        }
    }

    fn remember_window(&self, fits: Option<bool>, formatting: Option<bool>) {
        let mut window = lock(&self.window);
        let new = NoteWindow {
            place: note_window::place().or(window.place.clone()),
            fits: fits.unwrap_or(window.fits),
            formatting: formatting.unwrap_or(window.formatting),
        };
        if *window != new {
            *window = new;
            let json = serde_json::to_string(&*window).unwrap_or_default();
            let _ = files::save(&self.host.data_dir().join(WINDOW_FILE), &json);
        }
    }

    /// The key caps of each snippet's own hotkey, which the settings area keeps.
    fn shortcuts(&self) -> Value {
        self.host.ask("settings", "state", json!({})).map(|mut s| s["shortcuts"].take()).unwrap_or_default()
    }

    /// For backup and sync. A folder someone chose that isn't there is a drive that isn't connected, not an empty folder.
    fn chosen_folder_exists(&self, chosen: &str, folder: &Path) -> Result {
        if !chosen.is_empty() && !folder.is_dir() {
            return Err(format!("The folder {} isn't there.", folder.display()));
        }
        Ok(())
    }

    /// The note to show: the last one, or the newest, or none.
    fn note(&self, id: Option<String>) -> Result<Value> {
        let notes = self.notes();
        let list = notes.list()?;
        let wanted = id.unwrap_or_else(|| lock(&self.current).clone());
        let Some(note) = list.iter().find(|n| n.id == wanted).or(list.first()) else { return Ok(Value::Null) };
        self.set_current(&note.id);
        Ok(json!({ "id": note.id, "title": note.title, "text": notes.read(&note.id)? }))
    }

    /// `from` is the view to go back to after.
    fn edit(&self, id: Option<&str>, text: &str, from: &str) -> Result {
        let mut draft = match id {
            Some(id) => json_of(lock(&self.library).get(id)?)?,
            None => json!({ "name": "", "text": text, "keyword": null, "enabled": true, "showConfirmation": false }),
        };
        draft["from"] = from.into();
        *lock(&self.draft) = draft;
        Ok(())
    }

    /// A link brings a list of snippets. The page asks before any is added.
    fn offer(&self, list: &[BTreeMap<String, String>]) -> Outcome {
        let field = |fields: &BTreeMap<String, String>, name: &str| fields.get(name).filter(|v| !v.trim().is_empty()).cloned();
        let read = |fields| {
            let (name, text) = (field(fields, "name")?, field(fields, "text")?);
            Some(Snippet { name, text, keyword: field(fields, "keyword"), enabled: true, show_confirmation: false, pinned: false })
        };
        let snippets: Vec<Snippet> = list.iter().filter_map(read).collect();
        if snippets.is_empty() {
            self.host.toast("Nothing to import");
            return Outcome::Close;
        }
        *lock(&self.offered) = snippets;
        Outcome::View("import".into())
    }

    fn change_library<T>(&self, change: impl FnOnce(&mut Library) -> Result<T>) -> Result<T> {
        let result = change(&mut lock(&self.library));
        self.watch();
        self.snippets_changed();
        result
    }
}

impl Feature for NotesSnippets {
    fn id(&self) -> &'static str {
        ID
    }

    fn commands(&self) -> Vec<Command> {
        let settings = lock(&self.0.settings).clone();
        let mut commands = vec![];
        if settings.notes_enabled {
            commands.extend([
                Command::new("notes.show", "Show Notes", "file").keywords(["memo", "markdown"]),
                Command::new("notes.create", "Create Note", "edit").keywords(["new note"]),
                Command::new("notes.search", "Search Notes", "search").keywords(["find note"]),
            ]);
        }
        // There even while snippets are off: the view says what turning them on means, and offers to.
        let unlisted = !settings.snippets_show_in_launcher;
        commands.extend([
            Command { unlisted, ..Command::new("snippets.search", "Search Snippets", "code").keywords(["template", "text expansion"]) },
            Command { unlisted, ..Command::new("snippets.create", "Create Snippet", "plus").keywords(["new snippet"]) },
            Command::new("define", "Define Word", "text").keywords(["dictionary", "thesaurus", "synonym", "meaning"]),
        ]);
        if settings.snippets_enabled {
            let library = lock(&self.0.library);
            commands.extend(library.snippets.iter().filter(|s| s.snippet.enabled).map(|s| Command {
                subtitle: s.snippet.keyword.clone().unwrap_or_default(),
                kind: "Snippet".into(),
                unlisted,
                actions: vec![
                    Action::new("open", "Paste Snippet", ""),
                    Action::new("copy", "Copy to Clipboard", ""),
                    Action::new("edit", "Edit Snippet", "Ctrl+E"),
                ],
                ..Command::new(s.command(), &s.snippet.name, "code").keywords(s.snippet.keyword.clone())
            }));
        }
        commands
    }

    fn search(&self, query: &str) -> Vec<Row> {
        let term = ["define ", "def "].iter().find_map(|p| {
            query.get(..p.len()).filter(|start| start.eq_ignore_ascii_case(p)).map(|_| query[p.len()..].trim())
        });
        let Some(term) = term.filter(|t| !t.is_empty()) else { return vec![] };
        vec![Row {
            id: format!("define:{term}"),
            title: format!("Define “{term}”"),
            accessory: "Dictionary".into(),
            section: "Dictionary".into(),
            symbol: "text".into(),
            ..Row::default()
        }]
    }

    fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        let it = &self.0;
        if let Some(term) = id.strip_prefix("define:") {
            *lock(&it.term) = term.into();
            return Ok(Outcome::View("define".into()));
        }
        if id.starts_with("notes.") && !lock(&it.settings).notes_enabled {
            return Err("Notes are turned off in Settings.".into());
        }
        if id.starts_with("snippet.") {
            if !lock(&it.settings).snippets_enabled {
                return Err("Snippets are turned off in Settings.".into());
            }
            let snippet = lock(&it.library).snippets.iter().find(|s| s.command() == id).map(|s| s.id.clone());
            let snippet = snippet.ok_or("That snippet no longer exists.")?;
            return match action {
                "edit" => it.edit(Some(&snippet), "", "launcher").map(|_| Outcome::View("snippet-editor".into())),
                "copy" => it.use_snippet(&snippet, How::Copy),
                // Like Tinycast: the launcher and hotkeys always paste. The default action is for the snippet browser.
                _ => it.use_snippet(&snippet, How::Paste),
            };
        }
        match id {
            // A link names a note by its file name. Anything else here is what found this command in the launcher.
            "notes.show" => match files::inside(&it.notes().folder, query) {
                Ok(file) if file.is_file() => it.show_note(Some(query)),
                Ok(_) => Err("That note no longer exists.".into()),
                Err(_) => it.toggle_notes(),
            },
            "notes.create" => it.show_note(Some(&it.notes().create("")?)),
            "notes.search" => it.browse_notes(),
            "snippets.search" => Ok(Outcome::View("snippets".into())),
            "snippets.create" => {
                // Starts from the selected text when a hotkey ran this, with the other program still in front.
                let front = TextBridge.target().filter(|t| t.window == it.host.target_window());
                let text = front.and_then(|t| TextBridge.read_selection(&t, false).ok().flatten()).unwrap_or_default();
                it.edit(None, &text, "launcher")?;
                Ok(Outcome::View("snippet-editor".into()))
            }
            "define" => {
                lock(&it.term).clear();
                Ok(Outcome::View("define".into()))
            }
            _ => Err("That no longer exists.".into()),
        }
    }

    fn run_from_link(&self, id: &str, input: &LinkInput) -> Result<Option<Outcome>> {
        let it = &self.0;
        let text = input.field("text").or(input.text.as_deref());
        Ok(match id {
            // The text is the note's file name.
            "notes.show" => Some(self.run(id, "open", input.text.as_deref().unwrap_or_default())?),
            "notes.create" => match text {
                Some(_) if !lock(&it.settings).notes_enabled => return Err("Notes are turned off in Settings.".into()),
                Some(text) => Some(it.show_note(Some(&it.notes().create(text)?))?),
                None => None,
            },
            "snippets.create" => match (&input.context, text) {
                (Some(niwcast_feature::Context::Many(list)), _) => Some(it.offer(list)),
                (_, Some(text)) => {
                    it.edit(None, text, "launcher")?;
                    let mut draft = lock(&it.draft);
                    draft["name"] = input.field("name").unwrap_or_default().into();
                    draft["keyword"] = input.field("keyword").filter(|k| !k.trim().is_empty()).into();
                    Some(Outcome::View("snippet-editor".into()))
                }
                _ => None,
            },
            _ => None,
        })
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let it = &self.0;
        let id = || read::<String>(&args, "id");
        match method {
            "notes.settings" => {
                let s = lock(&it.settings).clone();
                let window = lock(&it.window).clone();
                Ok(json!({ "rendersMarkdown": s.notes_renders_markdown, "showsFormattingBar": s.notes_shows_formatting_bar, "fits": window.fits, "formatting": window.formatting }))
            }
            "notes.list" => {
                let query: String = read(&args, "query")?;
                let notes = it.notes();
                json_of(if query.trim().is_empty() { notes.list()? } else { notes.search(&query)? })
            }
            // For the widget, which belongs to another area. Only what the card shows.
            "widget.notes" => {
                let on = lock(&it.settings).notes_enabled;
                let notes = if on { it.notes().list()? } else { vec![] };
                let items: Vec<_> = notes.into_iter().take(32).map(|n| json!({ "id": n.id, "title": n.title, "at": n.modified })).collect();
                Ok(json!({ "on": on, "items": items }))
            }
            "widget.note" | "widget.search" if !lock(&it.settings).notes_enabled => Err("Notes is off. Turn it on in Settings.".into()),
            "widget.note" => {
                let id = match args.get("id") {
                    Some(_) => id()?,
                    None => it.notes().create("")?,
                };
                it.show_note(Some(&id))?;
                it.host.hide_panel();
                Ok(Value::Null)
            }
            "widget.search" => {
                it.host.show_view("notes");
                Ok(Value::Null)
            }
            "notes.open" => it.note(read(&args, "id")?),
            "notes.create" => it.note(Some(it.notes().create("")?)),
            "notes.save" => {
                let (id, text) = (id()?, read::<String>(&args, "text")?);
                it.notes().save(&id, &text)?;
                Ok(json!({ "title": crate::notes::title(&id, &text) }))
            }
            "notes.rename" => {
                let new = it.notes().rename(&id()?, &read::<String>(&args, "title")?)?;
                it.set_current(&new);
                Ok(json!(new))
            }
            "notes.delete" => {
                let id = id()?;
                it.notes().delete(&id)?;
                it.host.emit("note-deleted", json!({ "id": id }));
                Ok(Value::Null)
            }
            "notes.browse" => Ok(json!(it.browse.swap(false, Ordering::SeqCst))),
            "notes.copy-link" => {
                it.host.copy_text(&note_link(&id()?))?;
                it.host.toast("Link copied");
                Ok(Value::Null)
            }
            // The page says how high it would like to be, and hears how high it is. Null where that isn't possible.
            "notes.fit" => {
                let height: f64 = read(&args, "height")?;
                Ok(json!(note_window::fit(height)))
            }
            "notes.corner" => Ok(json!(note_window::to_corner().is_some())),
            "notes.remember" => {
                it.remember_window(read(&args, "fits")?, read(&args, "formatting")?);
                Ok(Value::Null)
            }
            // With the open note selected, if there is one.
            "notes.folder" => {
                let (folder, note) = (it.notes().folder, lock(&it.current).clone());
                let file = files::inside(&folder, &note).ok().filter(|f| f.is_file());
                file.map_or_else(|| open_folder(&folder), |f| show_file(&f)).map(|_| Value::Null)
            }
            "notes.link" => it.host.open_url(&read::<String>(&args, "url")?).map(|_| Value::Null),

            "snippets.list" => {
                it.reload();
                it.watch();
                let shortcuts = it.shortcuts();
                let settings = lock(&it.settings).clone();
                let library = lock(&it.library);
                let mut snippets = json_of(&library.snippets)?;
                for (json, snippet) in snippets.as_array_mut().into_iter().flatten().zip(&library.snippets) {
                    json["shortcut"] = shortcuts[format!("{ID}:{}", snippet.command())]["caps"].clone();
                }
                let problems: Vec<&String> = library.problems.iter().collect();
                let problem = lock(&it.library_problem).clone();
                Ok(json!({
                    "enabled": settings.snippets_enabled,
                    "defaultAction": settings.snippet_default_action,
                    "snippets": snippets,
                    "problems": problem.iter().chain(problems).collect::<Vec<_>>(),
                }))
            }
            "snippets.enable" => {
                let mut settings = it.host.settings();
                settings["snippetsEnabled"] = true.into();
                it.host.save_settings(settings)?;
                Ok(Value::Null)
            }
            "snippets.use" => {
                let how = if read::<String>(&args, "how")? == "copy" { How::Copy } else { How::Paste };
                json_of(it.use_snippet(&id()?, how)?)
            }
            "snippets.edit" => it.edit(read::<Option<String>>(&args, "id")?.as_deref(), "", "snippets").map(|_| Value::Null),
            "snippets.draft" => Ok(lock(&it.draft).clone()),
            "snippets.save" => {
                let snippet: Snippet = read(&args, "snippet")?;
                let at = read::<Option<String>>(&args, "id")?.zip(read::<Option<String>>(&args, "revision")?);
                let at = at.as_ref().map(|(id, revision)| (id.as_str(), revision.as_str()));
                let stored = it.change_library(|l| l.save(snippet, at))?;
                it.host.toast(if at.is_some() { "Snippet saved" } else { "Snippet created" });
                json_of(stored)
            }
            "snippets.pin" => {
                let id = id()?;
                let stored = it.change_library(|l| {
                    let old = l.get(&id)?.clone();
                    let snippet = Snippet { pinned: !old.snippet.pinned, ..old.snippet };
                    l.save(snippet, Some((&old.id, &old.revision)))
                })?;
                json_of(stored)
            }
            "snippets.delete" => it.change_library(|l| l.delete(&id()?)).map(|_| Value::Null),
            "snippets.reveal" => {
                let library = lock(&it.library);
                show_file(&files::inside(&library.folder, &library.get(&id()?)?.id)?).map(|_| Value::Null)
            }
            "snippets.folder" => {
                let folder = lock(&it.library).folder.clone();
                open_folder(&folder).map(|_| Value::Null)
            }
            // `[{ name, text, keyword }]`, for an import from Raycast. Keywords stay off until snippets are turned on.
            "snippets.import" => {
                it.reload();
                let snippets: Vec<Snippet> = read(&args, "snippets")?;
                Ok(json!(it.change_library(|l| l.import(snippets))?))
            }

            // What a link brought: first the names to ask about, then yes or no.
            "snippets.offered" => Ok(json!(lock(&it.offered).iter().map(|s| &s.name).collect::<Vec<_>>())),
            "snippets.offered.answer" => {
                let snippets = std::mem::take(&mut *lock(&it.offered));
                if read(&args, "yes")? {
                    it.reload();
                    it.host.toast(&match it.change_library(|l| l.import(snippets))? {
                        0 => "Nothing to import".into(),
                        1 => "Imported 1 snippet.".into(),
                        n => format!("Imported {n} snippets."),
                    });
                }
                Ok(Value::Null)
            }

            "arguments.get" => Ok(lock(&it.pending).as_ref().map_or(Value::Null, |p| {
                json!({ "name": p.snippet.snippet.name, "arguments": p.arguments })
            })),
            "arguments.submit" => {
                let values: HashMap<String, String> = read(&args, "values")?;
                let pending = lock(&it.pending).take().ok_or("That snippet is no longer waiting.")?;
                it.host.close_window("arguments");
                json_of(it.deliver(pending, &values)?)
            }
            "arguments.cancel" => {
                lock(&it.pending).take();
                it.host.close_window("arguments");
                Ok(Value::Null)
            }

            "define.start" => Ok(json!(std::mem::take(&mut *lock(&it.term)))),
            "define" => {
                let term: String = read(&args, "term")?;
                let entries = dictionary::look_up(&term);
                let suggestions = if entries.is_empty() { dictionary::suggest(&term, 8) } else { vec![] };
                Ok(json!({ "entries": entries, "suggestions": suggestions }))
            }
            "copy" => it.host.copy_text(&read::<String>(&args, "text")?).map(|_| Value::Null),
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    fn default_settings(&self) -> Value {
        let d = Settings::default();
        json!({
            "notesEnabled": d.notes_enabled,
            "notesRendersMarkdown": d.notes_renders_markdown,
            "notesShowsFormattingBar": d.notes_shows_formatting_bar,
            "notesShowsInTray": d.notes_shows_in_tray,
            "notesFolder": "",
            "snippetsEnabled": d.snippets_enabled,
            "snippetsShowInLauncher": d.snippets_show_in_launcher,
            "snippetDefaultAction": d.snippet_default_action,
            "snippetsFolder": "",
        })
    }

    /// Titles and order follow Tinycast's Notes and Snippets settings.
    fn settings_schema(&self) -> Vec<Field> {
        let field = |key: &str, label: &str, help: &str, control| Field {
            key: key.into(),
            label: label.into(),
            help: help.into(),
            control,
        };
        let actions = vec![("paste".into(), "Paste".into()), ("copy".into(), "Copy to Clipboard".into())];
        vec![
            field("notesEnabled", "Enable Notes", "Plain Markdown in a floating editor.", Control::Toggle),
            field("notesRendersMarkdown", "Render Markdown", "Formats as you type.", Control::Toggle),
            field("notesShowsFormattingBar", "Show Formatting Bar", "", Control::Toggle),
            field("notesShowsInTray", "Show in System Tray", "Right-click the icon to create or search notes.", Control::Toggle),
            field("notesFolder", "Notes Folder", "Empty uses Niwcast's own folder. Existing notes aren't moved.", Control::Folder),
            field(
                "snippetsEnabled",
                "Enable snippets",
                "Expand templates from the launcher or by keyword. To notice keywords, Niwcast watches what you type. \
                 It keeps only the last few characters, in memory, and never saves or sends them. \
                 It stays off in password fields that Windows reports.",
                Control::Toggle,
            ),
            field("snippetsShowInLauncher", "Show in launcher", "", Control::Toggle),
            field(
                "snippetDefaultAction",
                "Default action",
                "Enter does this in Search Snippets. Ctrl+Enter does the other.",
                Control::Choice { options: actions },
            ),
            field("snippetsFolder", "Snippets Folder", "Empty uses Niwcast's own folder. Existing snippets aren't moved.", Control::Folder),
        ]
    }

    fn settings_changed(&self, settings: &Value) {
        let new = Settings::from(settings);
        let old = std::mem::replace(&mut *lock(&self.0.settings), new.clone());
        if new == old {
            return;
        }
        if new.snippets_folder != old.snippets_folder {
            self.0.reload();
            self.0.watch();
        }
        self.0.listen();
        self.0.show_tray();
        if !new.notes_enabled {
            self.0.host.close_window("notes");
        }
        self.0.host.commands_changed();
        self.0.host.emit("settings-changed", json!({}));
    }

    fn collections(&self) -> Vec<Collection> {
        let collection = |id: &str, title: &str| Collection { id: id.into(), title: title.into(), sensitive: false };
        vec![collection("notes", "Notes"), collection("snippets", "Snippets")]
    }

    /// Items go by file name, which is the same on every PC.
    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        let it = &self.0;
        let settings = lock(&it.settings).clone();
        match collection {
            "notes" => {
                let folder = it.notes().folder;
                it.chosen_folder_exists(&settings.notes_folder, &folder)?;
                Ok(files::read_all(&folder)?.into_iter().map(|(name, text)| (name, json!({ "text": text }))).collect())
            }
            "snippets" => {
                let folder = it.folder(&settings.snippets_folder, "Snippets");
                it.chosen_folder_exists(&settings.snippets_folder, &folder)?;
                files::read_all(&folder)?
                    .into_iter()
                    .map(|(name, content)| {
                        let snippet = crate::snippets::parse(&content, &name).map_err(|e| format!("{name}: {e}"))?;
                        Ok((name, json_of(snippet)?))
                    })
                    .collect()
            }
            _ => Err("This has nothing to export.".into()),
        }
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        let it = &self.0;
        match collection {
            "notes" => {
                let notes = it.notes();
                let Some(value) = value else {
                    if files::inside(&notes.folder, key)?.exists() {
                        notes.delete(key)?;
                        it.host.emit("note-deleted", json!({ "id": key }));
                    }
                    return Ok(());
                };
                notes.put(key, &read::<String>(value, "text")?)?;
                it.host.emit("notes-changed", json!({}));
                Ok(())
            }
            "snippets" => {
                it.reload();
                let Some(value) = value else {
                    let known = lock(&it.library).get(key).is_ok();
                    return if known { it.change_library(|l| l.delete(key)) } else { Ok(()) };
                };
                let snippet: Snippet = serde_json::from_value(value.clone()).map_err(|_| "That isn't a snippet.")?;
                // Another program's snippets come without a file name, and get one here.
                let ours = key.to_ascii_lowercase().ends_with(".md");
                it.change_library(|l| if ours { l.put(key, snippet) } else { l.import(vec![snippet]).map(drop) })
            }
            _ => Err("This has nothing to import.".into()),
        }
    }

    fn restore(&self, collection: &str, key: &str, value: &Value) -> Result {
        let it = &self.0;
        match collection {
            "notes" => {
                it.notes().restore(key, &read::<String>(value, "text")?)?;
                it.host.emit("notes-changed", json!({}));
                Ok(())
            }
            "snippets" => {
                it.reload();
                let snippet: Snippet = serde_json::from_value(value.clone()).map_err(|_| "That isn't a snippet.")?;
                it.change_library(|l| l.restore(key, snippet))
            }
            _ => Err("This has nothing to import.".into()),
        }
    }

    fn stop(&self) {
        *lock(&self.0.tray) = None;
        *lock(&self.0.watch) = None;
        *lock(&self.0.listener) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niwcast_feature::testing::TestHost;

    fn feature() -> (Arc<TestHost>, Box<dyn Feature>) {
        let host = TestHost::new(crate::files::test_folder(), json!({ "snippetsEnabled": false, "notesFolder": 3 }));
        let feature = create(host.clone()).unwrap();
        (host, feature)
    }

    #[test]
    fn notes_from_command_to_file() {
        let (host, f) = feature();
        assert_eq!(f.run("notes.create", "open", "").unwrap(), Outcome::Close);
        assert!(host.calls.lock().unwrap().iter().any(|c| c == "open_window: notes"));
        let note = f.call("notes.open", json!({ "id": null })).unwrap();
        assert_eq!(note["title"], "Untitled");
        let saved = f.call("notes.save", json!({ "id": note["id"], "text": "# Groceries\nPão" })).unwrap();
        assert_eq!(saved["title"], "Groceries");
        let found = f.call("notes.list", json!({ "query": "pao" })).unwrap();
        assert_eq!((&found[0]["title"], &found[0]["id"]), (&json!("Groceries"), &json!("Untitled.md")));
        assert_eq!(f.call("notes.rename", json!({ "id": "Untitled.md", "title": "Food" })).unwrap(), "Food.md");
        assert_eq!(f.call("notes.open", json!({ "id": null })).unwrap()["title"], "Food");
        f.call("notes.delete", json!({ "id": "Food.md" })).unwrap();
        assert!(host.calls.lock().unwrap().iter().any(|c| c.starts_with("emit: note-deleted")));
        assert_eq!(f.call("notes.open", json!({ "id": "Food.md" })).unwrap(), Value::Null);

        // Another start of the window asks once whether to show the list.
        f.run("notes.search", "open", "").unwrap();
        assert_eq!([f.call("notes.browse", json!({})).unwrap(), f.call("notes.browse", json!({})).unwrap()], [true, false]);
        f.import("notes", "Olá & 1.md", Some(&json!({ "text": "" }))).unwrap();
        f.import("notes", "Z.md", Some(&json!({ "text": "" }))).unwrap();
        // A backup never saves over a note, and restoring it twice adds nothing.
        f.import("notes", "Plan.md", Some(&json!({ "text": "mine" }))).unwrap();
        for text in ["from the backup", "from the backup", "mine"] {
            f.restore("notes", "Plan.md", &json!({ "text": text })).unwrap();
        }
        let notes = f.export("notes").unwrap();
        assert_eq!(notes.keys().filter(|k| k.starts_with("Plan")).collect::<Vec<_>>(), ["Plan 2.md", "Plan.md"]);
        assert_eq!((&notes["Plan.md"]["text"], &notes["Plan 2.md"]["text"]), (&json!("mine"), &json!("from the backup")));
        assert!(f.restore("notes", "../Plan.md", &json!({ "text": "" })).is_err());
        f.call("notes.copy-link", json!({ "id": "Olá & 1.md" })).unwrap();
        let link = "copy_text: niwcast://command/notes-snippets/notes.show?text=Ol%C3%A1%20%26%201.md";
        assert!(host.calls.lock().unwrap().iter().any(|c| c == link));
        f.run("notes.show", "open", "Z.md").unwrap();
        assert_eq!(f.call("notes.open", json!({ "id": null })).unwrap()["id"], "Z.md");
        f.run("notes.show", "open", "Olá & 1.md").unwrap();
        assert_eq!(f.call("notes.open", json!({ "id": null })).unwrap()["id"], "Olá & 1.md");
        f.call("notes.remember", json!({ "formatting": true })).unwrap();
        let shown = f.call("notes.settings", json!({})).unwrap();
        assert_eq!((&shown["fits"], &shown["formatting"]), (&json!(true), &json!(true)));

        f.settings_changed(&json!({ "notesEnabled": false }));
        assert!(f.commands().iter().all(|c| !c.id.starts_with("notes.")));
        assert!(f.run("notes.create", "open", "").is_err());
        std::fs::remove_dir_all(&host.dir).unwrap();
    }

    #[test]
    fn snippets_from_editor_to_copy() {
        let (host, f) = feature();
        f.call("snippets.edit", json!({ "id": null })).unwrap();
        assert_eq!(f.call("snippets.draft", json!({})).unwrap()["enabled"], true);
        let save = |name: &str, text: &str| {
            f.call("snippets.save", json!({ "snippet": { "name": name, "text": text, "keyword": " ;k " }, "id": null, "revision": null })).unwrap()
        };
        let greeting = save("Greeting", "Hi {argument name=\"Who\"}!");
        assert_eq!(greeting["keyword"], ";k");
        assert!(!f.commands().iter().any(|c| c.title == "Greeting"));
        f.settings_changed(&json!({ "snippetsEnabled": true }));
        let command = f.commands().into_iter().find(|c| c.title == "Greeting").unwrap();
        assert!(command.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
        assert!(f.run(&command.id, "open", "").unwrap_err().contains("text field"));
        // Out of the main search, but still there for its shortcut.
        f.settings_changed(&json!({ "snippetsEnabled": true, "snippetsShowInLauncher": false }));
        assert!(f.commands().iter().filter(|c| c.unlisted).map(|c| &c.title).eq(["Search Snippets", "Create Snippet", "Greeting"]));
        f.settings_changed(&json!({ "snippetsEnabled": true }));
        assert!(f.commands().iter().all(|c| !c.unlisted));

        assert_eq!(f.run(&command.id, "edit", "").unwrap(), Outcome::View("snippet-editor".into()));
        let draft = f.call("snippets.draft", json!({})).unwrap();
        assert_eq!((&draft["name"], &draft["from"]), (&json!("Greeting"), &json!("launcher")));

        // It asks for the argument, then copies.
        let copy = |id: &Value| f.call("snippets.use", json!({ "id": id, "how": "copy" })).unwrap();
        assert_eq!(copy(&greeting["id"])["kind"], "close");
        assert!(host.calls.lock().unwrap().iter().any(|c| c == "open_window: arguments"));
        assert_eq!(f.call("arguments.get", json!({})).unwrap()["arguments"][0]["name"], "Who");
        f.call("arguments.submit", json!({ "values": { "Who": "Ana" } })).unwrap();
        assert!(host.calls.lock().unwrap().contains(&"copy_text: Hi Ana!".into()));
        assert!(f.call("arguments.submit", json!({ "values": {} })).is_err());

        let pinned = f.call("snippets.pin", json!({ "id": greeting["id"] })).unwrap();
        assert_eq!(pinned["pinned"], true);
        let added = f.call("snippets.import", json!({ "snippets": [{ "name": "R", "text": "r" }, { "name": "R", "text": "r" }] }));
        assert_eq!(added.unwrap(), 1);
        assert_eq!(f.call("snippets.list", json!({})).unwrap()["snippets"].as_array().unwrap().len(), 2);
        f.call("snippets.delete", json!({ "id": greeting["id"] })).unwrap();
        assert!(f.call("snippets.use", json!({ "id": greeting["id"], "how": "copy" })).is_err());
        assert!(f.call("snippets.save", json!({ "snippet": 3 })).is_err() && f.call("nope", json!(null)).is_err());
        // Nothing typed, stored or copied reaches the log.
        assert!(!host.calls.lock().unwrap().iter().any(|c| c.starts_with("log:") && c.contains("Ana")));
        std::fs::remove_dir_all(&host.dir).unwrap();
    }

    #[test]
    fn dictionary_and_settings() {
        let (host, f) = feature();
        assert!(f.search("defin").is_empty() && f.search("dé").is_empty() && f.search("define ").is_empty());
        let row = &f.search("Define mango")[0];
        assert_eq!(f.run(&row.id, "open", "").unwrap(), Outcome::View("define".into()));
        assert_eq!(f.call("define.start", json!({})).unwrap(), "mango");
        assert!(!f.call("define", json!({ "term": "mango" })).unwrap()["entries"].as_array().unwrap().is_empty());
        let defaults = f.default_settings();
        assert_eq!(f.settings_schema().len(), defaults.as_object().unwrap().len());
        assert!(f.settings_schema().iter().all(|s| defaults.get(&s.key).is_some()));
        assert_eq!(Settings::from(&defaults), Settings::default());
        std::fs::remove_dir_all(&host.dir).unwrap();
    }

    #[test]
    fn backup_and_sync() {
        let (host, f) = feature();
        assert_eq!(f.collections().len(), 2);
        assert!(f.export("notes").unwrap().is_empty() && f.export("snippets").unwrap().is_empty());
        f.import("notes", "Plan.md", Some(&json!({ "text": "a\r\nb" }))).unwrap();
        let theirs = json!({ "name": "S", "text": "t\n", "keyword": "!s", "enabled": false, "showConfirmation": true, "pinned": true });
        f.import("snippets", "s.md", Some(&theirs)).unwrap();
        let raycast = json!({ "name": "R", "text": "r", "keyword": null });
        for _ in 0..2 {
            f.import("snippets", "raycast-0a", Some(&raycast)).unwrap();
        }
        assert_eq!(f.export("notes").unwrap(), BTreeMap::from([("Plan.md".into(), json!({ "text": "a\r\nb" }))]));
        let snippets = f.export("snippets").unwrap();
        assert_eq!(snippets.keys().collect::<Vec<_>>(), ["r.md", "s.md"]);
        assert_eq!(snippets["s.md"], theirs);

        for key in ["..\\x.md", "../x.md", "CON.md", "x.txt"] {
            assert!(f.import("notes", key, Some(&json!({ "text": "" }))).is_err(), "{key}");
        }
        assert!(f.import("snippets", "../x.md", Some(&raycast)).is_err() && f.import("nope", "x.md", None).is_err());
        for (collection, key) in [("notes", "Plan.md"), ("snippets", "s.md")] {
            f.import(collection, key, None).unwrap();
            f.import(collection, key, None).unwrap();
            assert!(!f.export(collection).unwrap().contains_key(key));
        }
        // A file that can't be read, or a drive that isn't there, must not look like something deleted.
        std::fs::write(host.dir.join("Notes/bad.md"), [0xff]).unwrap();
        assert!(f.export("notes").is_err());
        f.settings_changed(&json!({ "snippetsFolder": host.dir.join("gone") }));
        assert!(f.export("snippets").is_err());
        std::fs::remove_dir_all(&host.dir).unwrap();
    }

    #[test]
    fn links_bring_text() {
        let (_, f) = feature();
        let fields = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<BTreeMap<_, _>>();
        let with = |context| LinkInput { context: Some(context), ..LinkInput::default() };
        assert_eq!(f.run_from_link("notes.create", &LinkInput::text("From a link")).unwrap(), Some(Outcome::Close));
        let note = f.call("notes.open", json!({ "id": null })).unwrap();
        assert_eq!(note["text"], "From a link");

        // Snippets are only offered. Nothing is saved until the person says yes.
        let good = fields(&[("name", "Bye"), ("text", "Kind regards"), ("keyword", ";bye")]);
        let list = niwcast_feature::Context::Many(vec![good, fields(&[("name", "No text")])]);
        let count = |f: &dyn Feature| f.export("snippets").unwrap().len();
        let before = count(&*f);
        assert_eq!(f.run_from_link("snippets.create", &with(list)).unwrap(), Some(Outcome::View("import".into())));
        assert_eq!(count(&*f), before);
        f.call("snippets.offered.answer", json!({ "yes": false })).unwrap();
        assert_eq!(count(&*f), before);
        let nothing = niwcast_feature::Context::Many(vec![fields(&[("name", "No text")])]);
        assert_eq!(f.run_from_link("snippets.create", &with(nothing)).unwrap(), Some(Outcome::Close));

        f.settings_changed(&json!({ "notesEnabled": false }));
        assert!(f.run_from_link("notes.create", &LinkInput::text("x")).is_err());
    }
}
