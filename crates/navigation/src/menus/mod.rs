//! Search Menu Bar Items: searches the menus of the app in front and presses what the person picks. See ../../README.md.
//! Follows Tinycast (AGPL-3.0): Features/MenuSearch.

pub mod menu;
pub mod rank;
pub mod system;
#[cfg(windows)]
pub mod win;
#[cfg(test)]
pub(crate) mod pretend;
#[cfg(test)]
mod tests;

use base64::{engine::general_purpose::STANDARD, Engine};
use menu::Item;
use niwcast_feature::{json, tr, HostRef, Result, Value};
use rank::Texts;
use std::sync::{Arc, Mutex, MutexGuard};
use system::{Front, System, Trouble};

pub const VIEW: &str = "menus";
pub const COMMAND: &str = "search-menu-items";
pub const EXCLUDED: &str = "menuItemDisabledApps";

pub struct Menus {
    host: HostRef,
    system: Arc<dyn System>,
    open: Mutex<Open>,
}

/// The list on screen. It belongs to one window, and a pick never goes to another.
#[derive(Default)]
struct Open {
    /// Goes up with every read, so a late answer or an old page can't press the wrong entry.
    turn: u64,
    window: isize,
    name: String,
    items: Vec<Item>,
    texts: Vec<Texts>,
}

impl Menus {
    pub fn new(host: HostRef, system: Arc<dyn System>) -> Self {
        Self { host, system, open: Mutex::default() }
    }

    /// Calls from the page.
    pub fn call(&self, method: &str, args: &Value) -> Result<Value> {
        let number = |key: &str| args[key].as_u64().ok_or("Pick an entry first.");
        match method {
            "load" => Ok(self.load()),
            "find" => Ok(self.find(number("turn")?, args["query"].as_str().unwrap_or_default())),
            "activate" => self.activate(number("turn")?, number("index")? as usize),
            "forget" => {
                self.forget(number("turn")?);
                Ok(Value::Null)
            }
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    fn find(&self, turn: u64, query: &str) -> Value {
        let open = self.open();
        if open.turn == turn { json!(rank::rank(&open.texts, query)) } else { json!([]) }
    }

    /// Nothing outlives the page: menus can hold names of files and people.
    pub fn forget(&self, turn: u64) {
        let mut open = self.open();
        if open.turn == turn {
            *open = Open { turn: turn + 1, ..Open::default() };
        }
    }

    pub fn stop(&self) {
        let turn = self.open().turn;
        self.forget(turn);
    }

    fn open(&self) -> MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn load(&self) -> Value {
        let window = self.host.target_window();
        let turn = {
            let mut open = self.open();
            *open = Open { turn: open.turn + 1, window, ..Open::default() };
            open.turn
        };
        let Some(front) = self.system.front(window) else {
            return nothing("No application to search", "Bring an app to the front, then try again.");
        };
        if front.own {
            return nothing("Niwcast has no menu to search", "Bring another app to the front, then try again.");
        }
        let name = &front.name;
        // Before reading, so an excluded app's menus are never looked at.
        if self.is_excluded(&front) {
            return nothing(&format!("Menu search is turned off for {name}"), "You can change this in Settings, under Navigation.");
        }
        let items = match self.system.read(window) {
            Ok(roots) => menu::collect(&roots),
            Err(trouble) => {
                self.host.log(&format!("menus not read: {trouble:?}"));
                let (message, hint) = explain(trouble, name);
                return nothing(&message, hint);
            }
        };
        if items.is_empty() {
            let (message, hint) = explain(Trouble::NoMenu, name);
            return nothing(&message, hint);
        }
        let closed = items.iter().filter(|i| i.opens).count();
        self.host.log(&format!("{} menu entries read, {closed} of them closed menus", items.len()));
        let note = if closed == items.len() { format!("{name} only shows what is in a menu once it is open. Pick one to open it.") } else { String::new() };
        let icon = self.system.icon(&front.key).map(|png| format!("data:image/png;base64,{}", STANDARD.encode(png)));
        let answer = json!({ "turn": turn, "name": name, "icon": icon, "items": items, "note": note });
        let mut open = self.open();
        if open.turn == turn {
            open.texts = items.iter().map(Texts::new).collect();
            open.items = items;
            open.name = name.clone();
        }
        answer
    }

    fn is_excluded(&self, front: &Front) -> bool {
        let file = front.file.to_lowercase();
        let settings = self.host.settings();
        let list = settings[EXCLUDED].as_str().unwrap_or_default().to_lowercase();
        !file.is_empty() && list.split(';').any(|app| app.trim() == file)
    }

    fn activate(&self, turn: u64, index: usize) -> Result<Value> {
        let (window, name, item) = {
            let open = self.open();
            let item = open.items.get(index).filter(|_| open.turn == turn).ok_or("That list is out of date. Search again.")?;
            (open.window, open.name.clone(), item.clone())
        };
        // The app may have been excluded, or its window handle reused, since the list was read.
        let front = self.system.front(window).filter(|f| f.name == name && !f.own && !self.is_excluded(f));
        self.host.hide_panel();
        let done = if front.is_some() { self.system.press(window, &item) } else { Err(Trouble::Closed) };
        if let Err(trouble) = done {
            self.host.log(&format!("menu entry not pressed: {trouble:?}"));
            let why = match trouble {
                Trouble::Changed | Trouble::NoMenu => tr!("The menu changed since it was read. Search again."),
                Trouble::Closed => tr!("{0} is no longer open.", name),
                Trouble::NotInFront => tr!("{0} didn't come to the front.", name),
                other => explain(other, &name).0 + ".",
            };
            // The panel is closed by now.
            self.host.toast(&format!("{} {why}", tr!("Couldn't choose “{0}”.", item.title)));
        }
        Ok(Value::Null)
    }
}

fn nothing(message: &str, hint: &str) -> Value {
    json!({ "items": [], "message": message, "hint": hint })
}

fn explain(trouble: Trouble, name: &str) -> (String, &'static str) {
    match trouble {
        Trouble::Elevated => (
            tr!("{0} runs as administrator", name),
            "Windows doesn't let other apps read or use its menus.",
        ),
        Trouble::Busy => (tr!("{0} is waiting for an answer", name), "Close its open dialog, then try again."),
        Trouble::NotResponding => (tr!("{0} isn't responding", name), "Try again in a moment."),
        Trouble::Closed => (tr!("{0} is no longer open", name), ""),
        Trouble::NoMenu | Trouble::Changed | Trouble::NotInFront => (
            tr!("{0} has no menu bar to search", name),
            "Many newer apps use their own buttons instead, which can't be searched here.",
        ),
    }
}

