//! What this crate needs from the app, beyond the `Host` every feature gets, because its pages show every feature.
use niwcast_feature::{Collection, Command, Field, LinkInput, Result, Row, Value};
use serde::Serialize;
use std::{collections::BTreeMap, sync::Arc};

pub type ShellRef = Arc<dyn Shell>;

/// A feature, the app itself (`general`, with no commands) or the app's own commands (`niwcast`).
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    pub id: String,
    pub title: String,
    pub commands: Vec<Command>,
    pub schema: Vec<Field>,
    /// The values, with defaults filled in.
    pub settings: Value,
    pub collections: Vec<Collection>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    /// What follows `app:` in a command key.
    pub id: String,
    pub name: String,
    /// The shortcut or program file, if it has one. Used to match a Raycast export.
    pub path: Option<String>,
}

/// A place "Use … with" can send the typed text to.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    pub id: String,
    pub title: String,
    /// `Quicklink` or `Command`.
    pub kind: String,
    pub symbol: String,
    pub on: bool,
}

/// Called from any thread but the UI thread. Command keys are `area:id`, or `app:id` for an app.
pub trait Shell: Send + Sync {
    /// Every area but this crate's own. Called often, so answer from memory.
    fn areas(&self) -> Vec<Area>;
    fn apps(&self) -> Vec<InstalledApp>;
    /// Saves the whole object for that area, then tells it, as `Host::save_settings` does.
    fn save_settings(&self, area: &str, settings: Value) -> Result;
    fn has_secret(&self, area: &str, name: &str) -> bool;
    fn set_secret(&self, area: &str, name: &str, value: Option<&str>) -> Result;
    fn export(&self, area: &str, collection: &str) -> Result<BTreeMap<String, Value>>;
    fn import(&self, area: &str, collection: &str, key: &str, value: Option<&Value>) -> Result;
    /// One item from a backup: `Feature::restore`.
    fn restore(&self, area: &str, collection: &str, key: &str, value: &Value) -> Result {
        self.import(area, collection, key, Some(value))
    }
    /// Runs a command as Enter would, showing the panel if it opens a view. `query` is empty for a hotkey.
    fn run(&self, command: &str, query: &str) -> Result;
    /// Whether a link may give this command that input.
    fn takes(&self, command: &str, input: &LinkInput) -> bool;
    /// The same as `run` with an empty query, but with what a link brought along.
    fn run_from_link(&self, command: &str, input: &LinkInput) -> Result;
    /// The rows of a list view, such as the calendars.
    fn rows(&self, _area: &str, _view: &str) -> Result<Vec<Row>> {
        Err("That list isn't available.".into())
    }
    /// What picking an action on one of those rows does. Opens the panel if it leads to a view.
    fn act(&self, _area: &str, _id: &str, _action: &str) -> Result {
        Err("That isn't available.".into())
    }
    /// Opens the panel on a view, such as an editor.
    fn show_view(&self, _area: &str, _view: &str) {}
    /// Items of this area were changed through `import`: read its commands again.
    fn items_changed(&self, _area: &str) {}
    /// In the person's order.
    fn fallbacks(&self) -> Vec<Fallback> {
        vec![]
    }
    /// Every id in its new order, and the ones that are switched off.
    fn set_fallbacks(&self, _order: Vec<String>, _off: Vec<String>) -> Result {
        Err("The order can't be changed yet.".into())
    }
    /// Deletes every copy that isn't pinned.
    fn clear_clipboard(&self) -> Result {
        Err("There is no clipboard history to clear.".into())
    }
    fn toggle_panel(&self);
    /// Opens the panel with this text typed.
    fn show_panel(&self, query: &str);
    /// Whether this kind of command is switched off, so its shortcuts are let go too.
    fn is_off(&self, _command: &str) -> bool {
        false
    }
    /// Whether anything was learned yet from what the person picks.
    fn has_ranking(&self) -> bool {
        true
    }
    /// Forgets what the person picks most.
    fn reset_ranking(&self) -> Result {
        Err("The learned ranking can't be reset yet.".into())
    }
    /// The app speaks another language now: `niwcast_feature::lang`.
    fn language_changed(&self) {}
    /// Aliases or hidden commands changed: read `Settings::alias` and `Settings::is_hidden` again.
    fn search_changed(&self);
}
