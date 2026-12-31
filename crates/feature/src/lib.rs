//! What a Niwcast feature gives the app ([`Feature`]) and gets from it ([`Host`]).
//! No Tauri here, so a feature crate builds and tests on its own.
pub mod lang;

use serde::{Deserialize, Serialize};
pub use serde_json::{json, Value};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

pub type HostRef = Arc<dyn Host>;
/// The error is shown to the person as it is, so write it as a plain sentence.
pub type Result<T = (), E = String> = std::result::Result<T, E>;
/// What was typed into the fields beside the search box, by [`Input::id`].
pub type Values = BTreeMap<String, String>;

/// Every method may be called from any thread, also at the same time. None runs on the UI thread.
/// Each crate also has `pub fn create(host: HostRef) -> Result<Box<dyn Feature>>`. It must return
/// quickly: start slow work on a thread, then call `host.commands_changed()` or `host.emit(..)`.
pub trait Feature: Send + Sync {
    /// The area's folder name, such as `notes`. It prefixes command ids, events and calls.
    fn id(&self) -> &'static str;

    /// What search finds by title, and what a hotkey can be given to.
    /// Read at start and again after `host.commands_changed()`.
    fn commands(&self) -> Vec<Command>;

    /// Live results for the main search, such as file names. Called on each keystroke with
    /// non-empty text, so answer from memory within about 10 ms, with at most 10 rows.
    fn search(&self, _query: &str) -> Vec<Row> {
        vec![]
    }

    /// Rows above everything else while the search is empty, such as a call about to start. The first is
    /// selected. Read when the panel opens, after `host.commands_changed()` and after `host.emit("home", ..)`.
    fn home_rows(&self) -> Vec<Row> {
        vec![]
    }

    /// The rows of a view the app draws itself: a plain list needs no JavaScript.
    fn rows(&self, _view: &str, _query: &str) -> Result<Vec<Row>> {
        Ok(vec![])
    }

    /// Someone picked a command or row. `id` is yours, without the area prefix. `action` is an
    /// [`Action::id`], or `open` for a command run by Enter or by its hotkey.
    fn run(&self, id: &str, action: &str, query: &str) -> Result<Outcome>;

    /// Whether a link may give this command that input. Asked before the person is, so it must not do anything.
    fn takes(&self, _id: &str, _input: &LinkInput) -> bool {
        true
    }

    /// A `niwcast://` link runs a command with an input, which the person has allowed. `None` runs it as its
    /// hotkey would. The app itself types the text into the search screens, so those need nothing here.
    fn run_from_link(&self, _id: &str, _input: &LinkInput) -> Result<Option<Outcome>> {
        Ok(None)
    }

    /// One of this feature's own windows closed, by whatever means.
    fn window_closed(&self, _name: &str) {}

    /// The same, for a command or row with `inputs`. `values` has an entry for each of them, empty where nothing
    /// was typed. The app never runs the first action while a required one is empty, but check anyway.
    fn run_with(&self, id: &str, action: &str, query: &str, _values: &Values) -> Result<Outcome> {
        self.run(id, action, query)
    }

    /// A call from this feature's own UI: `ctx.call(method, args)`.
    /// The arguments come from a web page, so check them.
    fn call(&self, method: &str, _args: Value) -> Result<Value> {
        Err(format!("Unknown call {method}."))
    }

    /// PNG bytes for a row with `has_icon`. Asked for once per id.
    fn icon(&self, _id: &str) -> Option<Vec<u8>> {
        None
    }

    /// Settings with their defaults, as a JSON object. The settings page is built from `settings_schema`.
    fn default_settings(&self) -> Value {
        json!({})
    }

    fn settings_schema(&self) -> Vec<Field> {
        vec![]
    }

    /// The settings changed, here or in the file. `settings` has the defaults filled in.
    fn settings_changed(&self, _settings: &Value) {}

    /// What backup and folder sync can carry, such as notes or snippets.
    fn collections(&self) -> Vec<Collection> {
        vec![]
    }

    /// Every item by its stable key, without secrets. If the items can't be read, return an error,
    /// never an empty map: sync would take that as everything deleted.
    fn export(&self, _collection: &str) -> Result<BTreeMap<String, Value>> {
        Err("This has nothing to export.".into())
    }

    /// Adds or replaces one item. `None` deletes it.
    fn import(&self, _collection: &str, _key: &str, _value: Option<&Value>) -> Result {
        Err("This has nothing to import.".into())
    }

    /// Adds one item from a backup. Sync keeps the copy it replaces and this doesn't, so where a key can
    /// stand for two different things, such as a file name, keep both.
    fn restore(&self, collection: &str, key: &str, value: &Value) -> Result {
        self.import(collection, key, Some(value))
    }

    /// Niwcast is quitting. Take at most a second.
    fn stop(&self) {}
}

/// What the app does for a feature. Paths, settings, secrets and events are the feature's own.
pub trait Host: Send + Sync {
    /// `%LOCALAPPDATA%\app.niwcast.launcher\features\<area>`, already created. Nothing here leaves the PC.
    fn data_dir(&self) -> PathBuf;
    /// This feature's settings, with defaults filled in.
    fn settings(&self) -> Value;
    /// Saves the whole object, then calls `settings_changed`.
    fn save_settings(&self, settings: Value) -> Result;
    /// Kept encrypted for this Windows user. For API keys and tokens, which never go in settings.
    fn secret(&self, name: &str) -> Option<String>;
    /// `None` deletes it.
    fn set_secret(&self, name: &str, value: Option<&str>) -> Result;

    /// Reaches `ctx.on(event, ..)` in every open page of this feature.
    fn emit(&self, event: &str, payload: Value);
    /// Reads `commands()` again.
    fn commands_changed(&self);
    /// Events and counts only: never what someone typed, copied, said or stored.
    fn log(&self, message: &str);
    /// A short message on screen that disappears by itself. Works with the panel closed.
    /// Its mark is guessed from the words. Say which one with `toast_as` where that goes wrong.
    fn toast(&self, message: &str);
    fn toast_as(&self, _tone: Tone, message: &str) {
        self.toast(message);
    }

    /// Another feature's `call`, for showing its data. An error if that area is missing or did not start,
    /// so work without it. Don't hold a lock while asking: the other area may ask back.
    fn ask(&self, area: &str, method: &str, args: Value) -> Result<Value>;

    /// Opens the panel on one of this feature's views.
    fn show_view(&self, view: &str);
    fn hide_panel(&self);
    /// Opens one of this feature's own windows, or brings it to the front.
    fn open_window(&self, window: Window) -> Result;
    fn close_window(&self, name: &str);

    /// The window that was active before the panel opened, as an HWND, or the active one if it is closed.
    fn target_window(&self) -> isize;
    /// Hides the panel, then pastes into `target_window`. The text goes through the clipboard.
    fn paste_text(&self, text: &str) -> Result;
    fn copy_text(&self, text: &str) -> Result;
    /// http and https only.
    fn open_url(&self, url: &str) -> Result;

    /// An address this app's pages can play or show a local file from, without loading it whole.
    fn file_url(&self, _path: &str) -> Result<String> {
        Err("Files can't be played here.".into())
    }
    /// For Windows calls that only work on the thread that owns the windows, such as dragging. Returns at once.
    fn on_main_thread(&self, work: Box<dyn FnOnce() + Send>) {
        work();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Command {
    /// Stable, since hotkeys, favourites and ranking are stored under it. Letters, digits, `-`, `_`, `.`.
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub keywords: Vec<String>,
    /// A name from the icon list in `ui/icons.js`, or an emoji.
    pub symbol: String,
    /// The grey word on the right of its row, such as `System Action`. Empty means `Command`.
    pub kind: String,
    /// The first runs on Enter and must have the id `open`. Empty means a plain `Open`.
    pub actions: Vec<Action>,
    /// What it asks for beside the search box while its row is selected.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
    /// A suggestion shown in settings. It is never set without asking.
    pub suggested_hotkey: Option<String>,
    /// Stays out of the main search, for a feature's own "Show in launcher". Its hotkey and links still work,
    /// and Settings still lists it. A command left out of `commands()` loses those too.
    pub unlisted: bool,
}

impl Command {
    pub fn new(id: impl Into<String>, title: impl Into<String>, symbol: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), symbol: symbol.into(), ..Self::default() }
    }
    pub fn keywords<S: Into<String>>(mut self, words: impl IntoIterator<Item = S>) -> Self {
        self.keywords = words.into_iter().map(Into::into).collect();
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// Grey text on the right.
    pub accessory: String,
    /// The heading. Rows with the same one must be next to each other.
    pub section: String,
    /// The app then asks `icon(id)`. `symbol` shows until it arrives.
    pub has_icon: bool,
    pub symbol: String,
    /// A colour for a small bar before the title, such as a calendar's `#0b8043`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub color: String,
    /// Small labels under the two sides of a calculator card, such as `Kilometers` and `Miles`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub badges: Vec<String>,
    /// `[start, end)` in UTF-16 units of `title`.
    pub highlights: Vec<(usize, usize)>,
    /// The first runs on Enter. Empty means a plain `Open`.
    pub actions: Vec<Action>,
    /// What it asks for beside the search box while it is selected.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<Input>,
}

/// One field beside the search box. The values come back in [`Feature::run_with`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Input {
    /// Unique within its row.
    pub id: String,
    /// Shows in the empty field, so keep it to a word or two.
    pub label: String,
    /// Pairs of value and label. Any at all make it a menu instead of a text field.
    pub options: Vec<(String, String)>,
    pub is_optional: bool,
    /// Shows dots, for passwords.
    pub is_secret: bool,
    /// What it starts with.
    pub value: String,
}

impl Input {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self { id: id.into(), label: label.into(), ..Self::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub id: String,
    pub label: String,
    /// `["Ctrl", "Shift", "C"]`. Modifiers in the order Ctrl, Alt, Shift. Enter is the first action's.
    pub keys: Vec<String>,
}

impl Action {
    /// `keys` is written as `Ctrl+Shift+C`, or empty.
    pub fn new(id: &str, label: &str, keys: &str) -> Self {
        let keys = keys.split('+').filter(|k| !k.is_empty()).map(String::from).collect();
        Self { id: id.into(), label: label.into(), keys }
    }
}

/// What the panel does after `run`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", content = "value")]
pub enum Outcome {
    Close,
    /// Shows one of this feature's views.
    View(String),
    /// Puts text in the search field.
    Fill(String),
    /// Opens the main search on this command or row alone, with the cursor in its first empty field. For a hotkey
    /// whose command still needs a value. `id` is yours, without the area prefix, and must be one of `commands()`.
    Ask { id: String, values: Values },
    /// Stays open and reads the rows again.
    Refresh,
    /// Stays open and shows this at the bottom.
    Status(String),
}

/// What a link carries besides its command. Ported from Tinycast (AGPL-3.0): Features/DeepLinks/Model/DeepLinkInput.swift
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkInput {
    /// `fallbackText`: for the command's first field.
    pub text: Option<String>,
    pub arguments: Option<Arguments>,
    /// What an editor should start with.
    pub context: Option<Context>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Arguments {
    Named(BTreeMap<String, String>),
    Ordered(Vec<String>),
}

/// One object fills an editor. A list is a batch to add, after asking.
#[derive(Clone, Debug, PartialEq)]
pub enum Context {
    One(BTreeMap<String, String>),
    Many(Vec<BTreeMap<String, String>>),
}

impl LinkInput {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: Some(text.into()).filter(|t| !t.is_empty()), ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// A value for each of these fields. Named ones fill the first field of that name, and without arguments
    /// the text fills the first field.
    pub fn values(&self, names: &[&str]) -> Vec<Option<String>> {
        let mut values = vec![None; names.len()];
        match (&self.arguments, &self.text) {
            (Some(Arguments::Named(given)), _) => {
                for (name, value) in given {
                    if let Some(at) = names.iter().position(|n| n == name) {
                        values[at] = Some(value.clone());
                    }
                }
            }
            (Some(Arguments::Ordered(given)), _) => {
                values.iter_mut().zip(given).for_each(|(to, value)| *to = Some(value.clone()));
            }
            (None, Some(text)) => values.iter_mut().take(1).for_each(|to| *to = Some(text.clone())),
            (None, None) => {}
        }
        values
    }

    /// A field of the one object in `context`.
    pub fn field(&self, name: &str) -> Option<&str> {
        match &self.context {
            Some(Context::One(fields)) => fields.get(name).map(String::as_str),
            _ => None,
        }
    }
}

/// The mark beside a message: a tick, an exclamation mark or an i.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tone {
    Success,
    Danger,
    Info,
}

impl Tone {
    /// For messages that don't say: what went wrong reads "couldn't", what worked ends a verb in the past.
    pub fn of(message: &str) -> Self {
        const WRONG: &[&str] = &["n't ", "n’t ", "cannot ", "could not ", "failed", "went wrong", "no longer", " not found"];
        const DONE: &[&str] = &[
            "copied", "saved", "created", "added", "removed", "imported", "exported", "moved", "applied", "uninstalled", "deleted",
            "updated", "ready", "ran ",
        ];
        let words = format!("{} ", message.trim_end_matches('.').to_lowercase());
        let has = |all: &[&str]| all.iter().any(|w| words.contains(w));
        match () {
            _ if has(WRONG) => Self::Danger,
            _ if message.ends_with('…') => Self::Info,
            _ if DONE.iter().any(|w| words.split_whitespace().any(|x| x == w.trim())) => Self::Success,
            _ => Self::Info,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Collection {
    pub id: String,
    pub title: String,
    /// Such as clipboard history. It starts unticked in backups.
    pub sensitive: bool,
}

/// One control on the settings page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    /// The key in the settings object.
    pub key: String,
    pub label: String,
    pub help: String,
    pub control: Control,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum Control {
    Toggle,
    Text,
    Number { min: f64, max: f64 },
    /// Pairs of value and label.
    Choice { options: Vec<(String, String)> },
    Folder,
    /// Stored with `set_secret` under the field's key. The page never reads it back.
    Secret,
}

/// A window of the feature's own, such as a floating note.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Window {
    /// Unique within the feature.
    pub name: String,
    /// A file in the feature's `ui` folder.
    pub page: String,
    pub title: String,
    pub width: f64,
    /// 0 fits the height to the page: the window stays hidden until the page calls `fit()` from bridge.js.
    pub height: f64,
    /// Physical pixels of the top-left corner. `None` centres it.
    pub position: Option<(i32, i32)>,
    pub resizable: bool,
    /// The smallest width and height it can be dragged to.
    pub minimum: Option<(f64, f64)>,
    /// Opens where the person left it, as large as they made it.
    pub remember: bool,
    pub always_on_top: bool,
    /// Off for overlays that must not take the keyboard.
    pub focus: bool,
    pub transparent: bool,
    /// On gives the window Niwcast's own title bar (bridge.js draws it) and a taskbar button. No window ever gets
    /// Windows' title bar. Off means no bar at all, for dialogs, overlays and pages with a bar of their own. Windows 11 still rounds the corners and draws a shadow, unless `transparent` is on.
    /// Drag it by an element with `data-tauri-drag-region`.
    pub decorations: bool,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            name: "main".into(),
            page: "window.html".into(),
            title: "Niwcast".into(),
            width: 440.0,
            height: 320.0,
            position: None,
            resizable: true,
            minimum: None,
            remember: false,
            always_on_top: false,
            focus: true,
            transparent: false,
            decorations: false,
        }
    }
}

/// A [`Host`] for tests and examples. It keeps everything in memory and records what was asked of it.
pub mod testing {
    use super::*;
    use std::{collections::HashMap, sync::Mutex};

    #[derive(Default)]
    pub struct TestHost {
        pub dir: PathBuf,
        pub settings: Mutex<Value>,
        pub secrets: Mutex<HashMap<String, String>>,
        /// Such as `toast: Saved`, oldest first.
        pub calls: Mutex<Vec<String>>,
    }

    impl TestHost {
        /// `dir` must exist and be the test's own.
        pub fn new(dir: impl Into<PathBuf>, settings: Value) -> Arc<Self> {
            Arc::new(Self { dir: dir.into(), settings: Mutex::new(settings), ..Self::default() })
        }
        fn note(&self, call: String) {
            self.calls.lock().unwrap().push(call);
        }
    }

    impl Host for TestHost {
        fn data_dir(&self) -> PathBuf {
            self.dir.clone()
        }
        fn settings(&self) -> Value {
            self.settings.lock().unwrap().clone()
        }
        fn save_settings(&self, settings: Value) -> Result {
            *self.settings.lock().unwrap() = settings;
            Ok(())
        }
        fn secret(&self, name: &str) -> Option<String> {
            self.secrets.lock().unwrap().get(name).cloned()
        }
        fn set_secret(&self, name: &str, value: Option<&str>) -> Result {
            let mut secrets = self.secrets.lock().unwrap();
            match value {
                Some(v) => secrets.insert(name.into(), v.into()),
                None => secrets.remove(name),
            };
            Ok(())
        }
        fn emit(&self, event: &str, payload: Value) {
            self.note(format!("emit: {event} {payload}"));
        }
        fn commands_changed(&self) {
            self.note("commands_changed".into());
        }
        fn log(&self, message: &str) {
            self.note(format!("log: {message}"));
        }
        fn toast(&self, message: &str) {
            self.note(format!("toast: {message}"));
        }
        fn ask(&self, area: &str, method: &str, _args: Value) -> Result<Value> {
            self.note(format!("ask: {area} {method}"));
            Err("That feature is not part of this version.".into())
        }
        fn show_view(&self, view: &str) {
            self.note(format!("show_view: {view}"));
        }
        fn hide_panel(&self) {
            self.note("hide_panel".into());
        }
        fn open_window(&self, window: Window) -> Result {
            self.note(format!("open_window: {}", window.name));
            Ok(())
        }
        fn close_window(&self, name: &str) {
            self.note(format!("close_window: {name}"));
        }
        fn target_window(&self) -> isize {
            0
        }
        fn paste_text(&self, text: &str) -> Result {
            self.note(format!("paste_text: {text}"));
            Ok(())
        }
        fn copy_text(&self, text: &str) -> Result {
            self.note(format!("copy_text: {text}"));
            Ok(())
        }
        fn open_url(&self, url: &str) -> Result {
            self.note(format!("open_url: {url}"));
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_keys() {
        assert_eq!(Action::new("c", "Copy", "Ctrl+Shift+C").keys, ["Ctrl", "Shift", "C"]);
        assert!(Action::new("c", "Copy", "").keys.is_empty());
    }

    #[test]
    fn input_fills_fields() {
        let names = ["who", "what", "who"];
        let some = |v: &str| Some(v.to_string());
        assert_eq!(LinkInput::text("a").values(&names), [some("a"), None, None]);
        assert!(LinkInput::text("").is_empty() && LinkInput::text("a").values(&[]).is_empty());
        let ordered = LinkInput { arguments: Some(Arguments::Ordered(vec!["a".into(), "b".into()])), ..LinkInput::text("t") };
        assert_eq!(ordered.values(&names), [some("a"), some("b"), None]);
        assert_eq!(ordered.values(&["one"]), [some("a")]);
        let given = BTreeMap::from([("who".to_string(), "x".to_string()), ("else".into(), "y".into())]);
        let named = LinkInput { arguments: Some(Arguments::Named(given)), ..LinkInput::default() };
        assert_eq!(named.values(&names), [some("x"), None, None]);
    }

    #[test]
    fn tones() {
        for (message, tone) in [
            ("Link copied", Tone::Success),
            ("Couldn't take the photo", Tone::Danger),
            ("That file doesn’t exist any more.", Tone::Danger),
            ("Uninstalling Sample…", Tone::Info),
            ("No open windows", Tone::Info),
            ("Moved to the Recycle Bin", Tone::Success),
            ("The Recycle Bin is already empty", Tone::Info),
        ] {
            assert_eq!(Tone::of(message), tone, "{message}");
        }
    }

    #[test]
    fn outcome_shape() {
        assert_eq!(serde_json::to_value(Outcome::Close).unwrap(), json!({ "kind": "close" }));
        assert_eq!(serde_json::to_value(Outcome::View("a".into())).unwrap(), json!({ "kind": "view", "value": "a" }));
        let ask = Outcome::Ask { id: "a".into(), values: Values::from([("b".into(), "c".into())]) };
        assert_eq!(serde_json::to_value(ask).unwrap(), json!({ "kind": "ask", "value": { "id": "a", "values": { "b": "c" } } }));
    }
}
