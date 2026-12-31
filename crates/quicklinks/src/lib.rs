//! Search Quicklinks, the editor, import and export, and opening a quicklink from anywhere in Niwcast.
//!
//! Follows Tinycast (AGPL-3.0): Features/Quicklinks/UI/{QuicklinkCoordinator,QuicklinkListScreen,
//! QuicklinkEditorSession}.swift. What a link means lives in `niwcast-core`.
mod store;
pub mod system;
#[cfg(windows)]
mod win;

pub use store::adopt;

use niwcast_core::{
    quicklinks::{has_placeholder, Destination, Quicklink, QuicklinkError, QuicklinkLibrary, ID_PREFIX},
    Context,
};
use niwcast_feature::{tr, Collection, Command, Context as LinkContext, Control, Feature, Field, HostRef, LinkInput, Outcome, Result, Values};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, MutexGuard, OnceLock},
};
use store::{now, Store};
use system::{stem, Program, System};

/// Command ids of single quicklinks start with this, so that each can have a hotkey.
pub const LINK_COMMAND: &str = "link.";

type Recent = Box<dyn Fn(usize) -> Vec<String> + Send + Sync>;
static CLIPBOARD: OnceLock<Recent> = OnceLock::new();

/// Called once by the app at start. Gives up to that many copied texts, newest first, for `{clipboard}`.
pub fn connect_clipboard(recent: impl Fn(usize) -> Vec<String> + Send + Sync + 'static) {
    let _ = CLIPBOARD.set(Box::new(recent));
}

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    #[cfg(windows)]
    return Ok(create_with(host, Arc::new(win::Windows)));
    #[cfg(not(windows))]
    {
        let _ = host;
        Err("Quicklinks only work on Windows.".into())
    }
}

pub fn create_with(host: HostRef, system: Arc<dyn System>) -> Box<dyn Feature> {
    let settings = Settings::read(&host.settings());
    let store = Store::open(&host.data_dir());
    host.log(&format!("{} quicklinks", store.library.links().len()));
    let inner = Inner { host, system, store: store.into(), settings: settings.into(), page: Mutex::default(), programs: Mutex::default() };
    Box::new(Quicklinks(Arc::new(inner)))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn text(e: QuicklinkError) -> String {
    e.to_string()
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    quicklinks_enabled: bool,
    quicklinks_show_in_launcher: bool,
    quicklink_opens_new_window: bool,
    quicklink_passes_selected_text: bool,
    quicklink_confirms_before_delete: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            quicklinks_enabled: true,
            quicklinks_show_in_launcher: true,
            quicklink_opens_new_window: false,
            quicklink_passes_selected_text: false,
            quicklink_confirms_before_delete: true,
        }
    }
}

impl Settings {
    fn read(value: &Value) -> Self {
        serde_json::from_value(value.clone()).unwrap_or_default()
    }
}

/// What the open view was asked to show.
#[derive(Default)]
struct Page {
    /// The one to select.
    selected: Option<String>,
    /// The one whose program is gone, with its values. The view offers the default program.
    missing: Option<(String, HashMap<String, String>, String)>,
    /// The id being edited, or None for a new one.
    editing: Option<String>,
    /// What a new one starts with, from a link.
    offered: Option<Value>,
    importing: Vec<Quicklink>,
}

struct Inner {
    host: HostRef,
    system: Arc<dyn System>,
    store: Mutex<Store>,
    settings: Mutex<Settings>,
    page: Mutex<Page>,
    programs: Mutex<Option<Vec<Program>>>,
}

struct Quicklinks(Arc<Inner>);

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Normal,
    /// By a hotkey, with the other program still in front.
    Hotkey,
    DefaultProgram,
}

impl Inner {
    fn link(&self, id: &str) -> Result<Quicklink> {
        lock(&self.store).library.get(id).cloned().ok_or_else(|| text(QuicklinkError::NotFound))
    }

    fn by_command(&self, id: &str) -> Result<Quicklink> {
        lock(&self.store).library.links().iter().find(|l| command_id(&l.id) == id).cloned().ok_or_else(|| text(QuicklinkError::NotFound))
    }

    fn change<T>(&self, change: impl FnOnce(&mut QuicklinkLibrary) -> Result<T>) -> Result<T> {
        let done = lock(&self.store).change(change)?;
        self.host.commands_changed();
        self.host.emit("changed", Value::Null);
        Ok(done)
    }

    fn programs(&self) -> Vec<Program> {
        // Held while scanning, so a second caller waits for the first instead of scanning too.
        lock(&self.programs).get_or_insert_with(|| self.system.programs()).clone()
    }

    fn open(&self, id: &str, mut values: HashMap<String, String>, way: Way) -> Result<Outcome> {
        let settings = lock(&self.settings).clone();
        if !settings.quicklinks_enabled {
            return Err("Quicklinks are turned off in Settings.".into());
        }
        let link = self.link(id)?;
        if !link.is_enabled {
            return Err(format!("{} is turned off in Settings.", link.name));
        }
        let arguments = link.arguments();
        values.retain(|_, value| !value.is_empty());

        let mut selection = None;
        if way == Way::Hotkey && settings.quicklink_passes_selected_text {
            // A list of choices can't take any text, so only a first field that is free does.
            if let Some(first) = arguments.first().filter(|a| a.options.is_empty()) {
                selection = self.selection();
                if let Some(found) = &selection {
                    values.entry(first.name.clone()).or_insert_with(|| found.trim().to_owned());
                }
            }
        }
        if arguments.iter().any(|a| !a.is_optional && !values.contains_key(&a.name)) {
            return Ok(Outcome::Ask { id: link.id, values: values.into_iter().collect() });
        }

        let mut context = Context { now: self.system.local_time(), words: self.system.date_words(), ..Context::default() };
        if let Some(recent) = CLIPBOARD.get() {
            context.clipboard = recent(10);
        }
        if reads_selection(&link.link) {
            match selection.or_else(|| self.selection()) {
                Some(found) => context.selection = found,
                None => {
                    self.host.toast("Couldn't get the selected text");
                    return Ok(Outcome::Close);
                }
            }
        }
        let destination = link.resolve(&values, &context, &self.system.home()).map_err(text)?;
        if let Destination::Deeplink(url) = &destination {
            if url.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("niwcast:")) {
                self.host.ask("settings", "openOwnLink", json!({ "url": url }))?;
                // The panel stays as the link left it: closed, or on what it opened.
                return Ok(Outcome::Refresh);
            }
        }
        let program = link.open_with.as_deref().filter(|_| way != Way::DefaultProgram);
        if let Some(program) = program.filter(|p| !self.system.exists(p)) {
            lock(&self.page).missing = Some((link.id.clone(), values, self.program_name(program)));
            return Ok(Outcome::View("search".into()));
        }
        let (target, web) = match &destination {
            Destination::Web(url) => (url, true),
            Destination::Network(url) | Destination::Deeplink(url) => (url, false),
            Destination::Path(path) if !self.system.exists(path) => return Err(format!("Nothing exists at {path} any more.")),
            Destination::Path(path) => (path, false),
        };
        self.system.open(target, web, program, settings.quicklink_opens_new_window)?;
        Ok(Outcome::Close)
    }

    /// Reading it needs the other window in front, so the panel closes first.
    fn selection(&self) -> Option<String> {
        self.host.hide_panel();
        self.system.selection(self.host.target_window()).filter(|t| !t.trim().is_empty())
    }

    /// From the list of apps when it has been read, or else from the file's name.
    fn program_name(&self, path: &str) -> String {
        let known = self.programs.try_lock().ok();
        let name = known.as_ref().and_then(|p| p.as_ref()?.iter().find(|p| p.path.eq_ignore_ascii_case(path)));
        name.map_or_else(|| stem(path), |p| p.name.clone())
    }

    fn act(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        match action {
            "default-app" => self.open(id, HashMap::new(), Way::DefaultProgram),
            "copy" => {
                self.host.copy_text(&self.link(id)?.link)?;
                Ok(Outcome::Status("Link copied".into()))
            }
            // A link of Niwcast's own that opens this quicklink.
            "copy-deeplink" => {
                self.link(id)?;
                self.host.ask("settings", "copyLink", json!({ "command": format!("quicklinks:{}", command_id(id)) }))?;
                Ok(Outcome::Close)
            }
            "edit" => {
                self.link(id)?;
                let mut page = lock(&self.page);
                (page.editing, page.offered) = (Some(id.into()), None);
                Ok(Outcome::View("editor".into()))
            }
            "pin" => {
                self.change(|library| {
                    let mut link = library.get(id).cloned().ok_or_else(|| text(QuicklinkError::NotFound))?;
                    link.pinned_at = if link.pinned_at.is_some() { None } else { Some(now()) };
                    library.update(link).map_err(text)
                })?;
                Ok(Outcome::Refresh)
            }
            "hide" => {
                self.change(|library| {
                    let link = library.get(id).cloned().ok_or_else(|| text(QuicklinkError::NotFound))?;
                    library.update(Quicklink { shows_in_root_search: false, ..link }).map_err(text)
                })?;
                Ok(Outcome::Refresh)
            }
            "duplicate" => {
                self.change(|library| {
                    let mut copy = library.duplicate(id).map_err(text)?;
                    copy.created_at = Some(now());
                    library.update(copy).map_err(text)
                })?;
                Ok(Outcome::Refresh)
            }
            "delete" => {
                self.change(|library| {
                    library.remove(id);
                    Ok(())
                })?;
                Ok(Outcome::Refresh)
            }
            "reveal" => {
                let path = self.file(&self.link(id)?).ok_or("That quicklink isn't a file or folder.")?;
                if !self.system.exists(&path) {
                    return Err(format!("Nothing exists at {path} any more."));
                }
                self.system.reveal(&path)?;
                Ok(Outcome::Close)
            }
            // The text goes to the first field that needs one, which is how "Use … with" works in Tinycast.
            _ => {
                let arguments = self.link(id)?.arguments();
                let first = arguments.iter().find(|a| !a.is_optional).or(arguments.first());
                let values = first.map(|a| (a.name.clone(), query.trim().to_owned())).into_iter().collect();
                self.open(id, values, Way::Normal)
            }
        }
    }

    /// The path it points at, when that is known without opening it.
    fn file(&self, link: &Quicklink) -> Option<String> {
        match Destination::detect(&link.link, &self.system.home()) {
            Some(Destination::Path(path)) if !has_placeholder(&link.link) => Some(path),
            _ => None,
        }
    }

    fn kind(&self, link: &str) -> &'static str {
        match Destination::detect(link, &self.system.home()) {
            Some(Destination::Web(_)) => "web",
            Some(Destination::Network(_)) => "network",
            Some(Destination::Deeplink(_)) => "deeplink",
            Some(Destination::Path(_)) => "path",
            None if has_placeholder(link) => "unknown",
            None => "none",
        }
    }

    fn describe(&self, link: &Quicklink) -> Value {
        let mut value = json!(link);
        value["kind"] = self.kind(&link.link).into();
        value["arguments"] = json!(link.arguments());
        value["isFile"] = self.file(link).is_some().into();
        value["program"] = json!(link.open_with.as_deref().map(|path| self.program_name(path)));
        value
    }

    fn list(&self) -> Value {
        let (selected, missing) = {
            let mut page = lock(&self.page);
            (page.selected.take(), page.missing.take())
        };
        let (links, problem) = {
            let store = lock(&self.store);
            (store.library.links().to_vec(), store.problem.clone())
        };
        let settings = lock(&self.settings).clone();
        // Hotkeys belong to the settings window. Without it the list just doesn't show them.
        let commands: Vec<String> = links.iter().map(|l| format!("quicklinks:{}", command_id(&l.id))).collect();
        let hotkeys = self.host.ask("settings", "shortcuts", json!({ "commands": commands })).unwrap_or_default();
        let described = links.iter().enumerate().map(|(at, l)| {
            let mut value = self.describe(l);
            value["hotkey"] = hotkeys[at].clone();
            value
        });
        json!({
            "links": described.collect::<Vec<_>>(),
            "selected": selected,
            "missing": missing.map(|(id, values, program)| json!({ "id": id, "values": values, "program": program })),
            "confirmsDelete": settings.quicklink_confirms_before_delete,
            "enabled": settings.quicklinks_enabled,
            "problem": problem,
        })
    }

    /// What the search should know: with the feature off, every link is off.
    fn for_search(&self) -> Value {
        let settings = lock(&self.settings).clone();
        let mut links = lock(&self.store).library.links().to_vec();
        for link in &mut links {
            link.is_enabled &= settings.quicklinks_enabled;
            link.shows_in_root_search &= settings.quicklinks_show_in_launcher;
        }
        json!(links)
    }

    fn save(&self, draft: Draft) -> Result<Value> {
        let created = draft.id.is_none();
        self.change(|library| {
            let mut link = match &draft.id {
                Some(id) => library.get(id).cloned().ok_or("This quicklink was deleted. Copy your changes before closing.")?,
                None => Quicklink { created_at: Some(now()), ..Quicklink::new("", "") },
            };
            let alias = draft.alias.map(|a| a.trim().to_owned()).filter(|a| !a.is_empty());
            if let Some(alias) = &alias {
                if alias.contains(char::is_whitespace) {
                    return Err("An alias is one word, such as g.".into());
                }
                let taken = |l: &&Quicklink| l.id != link.id && l.alias.as_ref().is_some_and(|a| a.to_lowercase() == alias.to_lowercase());
                if let Some(other) = library.links().iter().find(taken) {
                    return Err(format!("{} already uses this alias.", other.name));
                }
            }
            link.name = draft.name;
            link.link = draft.link;
            link.alias = alias;
            link.icon = draft.icon;
            link.open_with = draft.open_with;
            link.shows_in_root_search = draft.shows_in_root_search;
            link.pinned_at = draft.pinned.then(|| link.pinned_at.unwrap_or_else(now));
            let id = link.id.clone();
            if created { library.add(link).map(|l| l.id) } else { library.update(link).map(|()| id) }.map_err(text)
        })
        .map(|id| {
            lock(&self.page).selected = Some(id);
            if created { "Quicklink created" } else { "Quicklink saved" }.into()
        })
    }

    /// Asks for a file, then shows what is in it. Nothing is added yet.
    fn choose_import(&self) -> Result {
        let Some(path) = self.system.choose_file()? else { return Ok(()) };
        let mut links = store::read_archive(&path)?;
        for link in &mut links {
            link.open_with = self.installed(link.open_with.take());
        }
        if self.new_ones(&links).is_empty() {
            self.host.toast(if links.is_empty() {
                "This file doesn't contain any quicklinks."
            } else {
                "Every quicklink in this file is already in your library."
            });
            return Ok(());
        }
        lock(&self.page).importing = links;
        self.host.show_view("import");
        Ok(())
    }

    /// What comes from elsewhere may only name programs that are installed here.
    fn installed(&self, program: Option<String>) -> Option<String> {
        program.filter(|w| self.programs().iter().any(|p| p.path.eq_ignore_ascii_case(w)))
    }

    /// A `niwcast://` link offers new quicklinks. One fills in the editor, and a list shows what is in it first.
    /// Nothing is saved before the person says so.
    fn offer(&self, input: &LinkInput) -> Option<Outcome> {
        let Some(LinkContext::Many(list)) = &input.context else {
            let link = input.field("link").or(input.text.as_deref())?;
            let program = self.installed(input.field("openWith").map(String::from));
            let draft = json!({ "name": input.field("name").unwrap_or_default(), "link": link, "openWith": program });
            let mut page = lock(&self.page);
            (page.editing, page.offered) = (None, Some(draft));
            return Some(Outcome::View("editor".into()));
        };
        let field = |fields: &BTreeMap<String, String>, name: &str| fields.get(name).map(|v| v.trim().to_owned()).unwrap_or_default();
        let links: Vec<Quicklink> = list
            .iter()
            .map(|fields| {
                let (name, link) = (field(fields, "name"), field(fields, "link"));
                let open_with = self.installed(fields.get("openWith").cloned());
                Quicklink { open_with, ..Quicklink::new(if name.is_empty() { &link } else { &name }, &link) }
            })
            .filter(|l| !l.link.is_empty())
            .collect();
        if self.new_ones(&links).is_empty() {
            self.host.toast("Nothing to import");
            return Some(Outcome::Close);
        }
        lock(&self.page).importing = links;
        Some(Outcome::View("import".into()))
    }

    fn new_ones(&self, links: &[Quicklink]) -> Vec<Quicklink> {
        let mut library = lock(&self.store).library.clone();
        let before: Vec<String> = library.links().iter().map(|l| l.id.clone()).collect();
        library.merge(links.to_vec());
        library.links().iter().filter(|l| !before.contains(&l.id)).cloned().collect()
    }

    fn import_chosen(&self) -> Result<Value> {
        let links = std::mem::take(&mut lock(&self.page).importing);
        let total = links.len();
        let dated = links.into_iter().map(|l| Quicklink { created_at: l.created_at.or(Some(now())), ..l }).collect();
        let added = self.change(|library| Ok(library.merge(dated)))?;
        let skipped = match total - added {
            0 => String::new(),
            n => format!(" {}", tr!("Skipped {0} already in your library.", n)),
        };
        Ok(format!("{}{skipped}", tr!("Imported {0}.", count(added))).into())
    }

    fn choose_export(&self) -> Result {
        let (bytes, total) = {
            let store = lock(&self.store);
            if let Some(problem) = &store.problem {
                return Err(problem.clone());
            }
            (store::archive(&store.library)?, store.library.links().len())
        };
        if total == 0 {
            return Err("You haven't created any quicklinks yet.".into());
        }
        if let Some(path) = self.system.choose_destination("Niwcast Quicklinks.json")? {
            store::write(&path, &bytes)?;
            self.host.toast(&tr!("Exported {0}", count(total)));
        }
        Ok(())
    }
}

fn count(n: usize) -> String {
    if n == 1 { tr!("1 quicklink") } else { tr!("{0} quicklinks", n) }
}

fn reads_selection(link: &str) -> bool {
    link.split('{').skip(1).any(|token| {
        let name = token.trim_start().to_lowercase();
        ["selection", "selectedtext"].iter().any(|word| {
            name.strip_prefix(word).is_some_and(|rest| rest.trim_start().starts_with(['}', '|']))
        })
    })
}

/// Hotkeys are stored under this, so it never changes for a link. Letters, digits, `-`, `_` and `.` only.
pub fn command_id(quicklink: &str) -> String {
    let slug = quicklink.strip_prefix(ID_PREFIX).unwrap_or(quicklink);
    if slug.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return format!("{LINK_COMMAND}{slug}");
    }
    let hash = slug.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    format!("{LINK_COMMAND}_{hash:016x}")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Draft {
    id: Option<String>,
    name: String,
    link: String,
    alias: Option<String>,
    icon: Option<String>,
    open_with: Option<String>,
    shows_in_root_search: bool,
    pinned: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Args {
    id: String,
    link: String,
    action: String,
    values: HashMap<String, String>,
    default_app: bool,
}

fn parse<T: for<'a> Deserialize<'a>>(args: Value) -> Result<T> {
    serde_json::from_value(args).map_err(|_| "Quicklinks got a request it doesn't understand.".into())
}

impl Feature for Quicklinks {
    fn id(&self) -> &'static str {
        "quicklinks"
    }

    fn commands(&self) -> Vec<Command> {
        if !lock(&self.0.settings).quicklinks_enabled {
            return vec![];
        }
        let words = ["links", "bookmarks", "url"];
        let mut commands = vec![
            Command::new("search", "Search Quicklinks", "link").keywords(words),
            Command::new("create", "Create Quicklink", "link").keywords(words),
            Command::new("import", "Import Quicklinks", "link").keywords(["json", "raycast"]),
            Command::new("export", "Export Quicklinks", "link").keywords(["json", "backup"]),
        ];
        let store = lock(&self.0.store);
        let links = store.library.links().iter().filter(|l| l.is_enabled);
        commands.extend(links.map(|l| Command {
            subtitle: "Quicklink".into(),
            ..Command::new(command_id(&l.id), &l.name, l.icon.as_deref().unwrap_or("link"))
        }));
        commands
    }

    fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome> {
        let it = &self.0;
        match id {
            "search" => Ok(Outcome::View("search".into())),
            "create" => {
                let mut page = lock(&it.page);
                (page.editing, page.offered) = (None, None);
                Ok(Outcome::View("editor".into()))
            }
            "import" | "export" => {
                // The panel stays until the file window takes the keyboard, or that window could open behind others.
                // It is gone by the time there is something to say, so that goes on screen by itself.
                if let Err(e) = if id == "import" { it.choose_import() } else { it.choose_export() } {
                    it.host.toast(&e);
                }
                Ok(Outcome::Refresh)
            }
            _ if id.starts_with(LINK_COMMAND) => {
                let link = it.by_command(id)?.id;
                if action == "open" { it.open(&link, HashMap::new(), Way::Hotkey) } else { it.act(&link, action, query) }
            }
            _ => it.act(id, action, query),
        }
    }

    fn run_from_link(&self, id: &str, input: &LinkInput) -> Result<Option<Outcome>> {
        let it = &self.0;
        if id == "create" {
            return Ok(it.offer(input));
        }
        if !id.starts_with(LINK_COMMAND) || (input.arguments.is_none() && input.text.is_none()) {
            return Ok(None);
        }
        let link = it.by_command(id)?;
        if input.arguments.is_none() {
            // The text goes to the first field that needs one, as from "Use … with".
            return it.act(&link.id, "open", input.text.as_deref().unwrap_or_default()).map(Some);
        }
        let arguments = link.arguments();
        let names: Vec<&str> = arguments.iter().map(|a| a.name.as_str()).collect();
        // A list of choices takes only one of its own. For anything else the person is asked.
        let values = arguments.iter().zip(input.values(&names)).filter_map(|(a, value)| {
            Some((a.name.clone(), value.filter(|v| a.options.is_empty() || a.options.contains(v))?))
        });
        it.open(&link.id, values.collect(), Way::Normal).map(Some)
    }

    fn run_with(&self, id: &str, action: &str, query: &str, values: &Values) -> Result<Outcome> {
        let way = match action {
            "open" => Way::Normal,
            "default-app" => Way::DefaultProgram,
            _ => return self.run(id, action, query),
        };
        if values.is_empty() || lock(&self.0.store).library.get(id).is_none() {
            return self.run(id, action, query);
        }
        self.0.open(id, values.clone().into_iter().collect(), way)
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let it = &self.0;
        let args = if args.is_null() { json!({}) } else { args };
        match method {
            "library" => Ok(it.for_search()),
            "list" => Ok(it.list()),
            "open" => {
                let args: Args = parse(args)?;
                let way = if args.default_app { Way::DefaultProgram } else { Way::Normal };
                Ok(json!(it.open(&args.id, args.values, way)?))
            }
            "act" => {
                let args: Args = parse(args)?;
                Ok(json!(it.act(&args.id, &args.action, "")?))
            }
            "create" => {
                let mut page = lock(&it.page);
                (page.editing, page.offered) = (None, None);
                Ok(Value::Null)
            }
            "draft" => {
                let (id, offered) = {
                    let page = lock(&it.page);
                    (page.editing.clone(), page.offered.clone())
                };
                Ok(match id {
                    Some(id) => json!(it.link(&id)?),
                    None => offered.unwrap_or_default(),
                })
            }
            "kind" => Ok(it.kind(parse::<Args>(args)?.link.trim()).into()),
            "programs" => Ok(json!(it.programs())),
            "save" => it.save(parse(args)?),
            "import" | "export" => self.run(method, "open", "").map(|o| json!(o)),
            "import.review" => {
                let links = lock(&it.page).importing.clone();
                let new = it.new_ones(&links);
                let rows: Vec<Value> = new.iter().map(|l| it.describe(l)).collect();
                Ok(json!({ "links": rows, "skipped": links.len() - new.len() }))
            }
            "import.add" => it.import_chosen(),
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    fn default_settings(&self) -> Value {
        json!({
            "quicklinksEnabled": true,
            "quicklinksShowInLauncher": true,
            "quicklinkOpensNewWindow": false,
            "quicklinkPassesSelectedText": false,
            "quicklinkConfirmsBeforeDelete": true,
        })
    }

    fn settings_schema(&self) -> Vec<Field> {
        let toggle = |key: &str, label: &str, help: &str| Field { key: key.into(), label: label.into(), help: help.into(), control: Control::Toggle };
        vec![
            toggle("quicklinksEnabled", "Enable quicklinks", "Open saved links and searches from the launcher."),
            toggle("quicklinksShowInLauncher", "Show in launcher", "List quicklinks alongside apps and commands."),
            toggle("quicklinkOpensNewWindow", "Open in a new window", "Where the app supports it."),
            toggle("quicklinkPassesSelectedText", "Pass selected text as argument", "Fills the first argument when a shortcut opens the quicklink."),
            toggle("quicklinkConfirmsBeforeDelete", "Confirm before deleting", "From the launcher's Actions menu."),
        ]
    }

    fn settings_changed(&self, settings: &Value) {
        *lock(&self.0.settings) = Settings::read(settings);
        self.0.host.commands_changed();
        self.0.host.emit("changed", Value::Null);
    }

    fn collections(&self) -> Vec<Collection> {
        vec![Collection { id: "quicklinks".into(), title: "Quicklinks".into(), sensitive: false }]
    }

    fn export(&self, collection: &str) -> Result<BTreeMap<String, Value>> {
        if collection != "quicklinks" {
            return Err("This has nothing to export.".into());
        }
        let store = lock(&self.0.store);
        match &store.problem {
            Some(problem) => Err(problem.clone()),
            None => Ok(store.library.links().iter().map(|l| (l.id.clone(), json!(l))).collect()),
        }
    }

    fn import(&self, collection: &str, key: &str, value: Option<&Value>) -> Result {
        if collection != "quicklinks" {
            return Err("This has nothing to import.".into());
        }
        if let Some(problem) = &lock(&self.0.store).problem {
            return Err(problem.clone());
        }
        let Some(value) = value else {
            return self.0.change(|library| {
                library.remove(key);
                Ok(())
            });
        };
        let mut found = QuicklinkLibrary::parse(&json!([value]).to_string()).map_err(text)?;
        let mut link = found.pop().ok_or("That isn't a quicklink.")?;
        self.0.change(|library| {
            if key.starts_with(ID_PREFIX) {
                link.id = key.into();
                return library.put(link).map_err(text);
            }
            // From another launcher, which has keys of its own.
            link.created_at = link.created_at.or(Some(now()));
            if library.merge(vec![link]) == 0 { Err("Already in your library.".into()) } else { Ok(()) }
        })
    }
}
