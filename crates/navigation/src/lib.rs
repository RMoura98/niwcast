//! Switch Windows and Search Menu Bar Items for Niwcast. See README.md.
//!
//! Ported from Tinycast (https://github.com/abue-ammar/tinycast), Copyright (C) 2026 Abue Ammar, AGPL-3.0:
//! Features/WindowSwitcher/UI/{WindowSwitchCoordinator,WindowSwitchScreen}.swift and Service/WindowSwitchSession.swift.

pub mod desk;
pub mod menus;
mod order;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod win;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use desk::{Desk, Open};
use menus::{system::System, Menus};
use niwcast_feature::{json, Command, Control, Feature, Field, HostRef, Outcome, Result, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const VIEW: &str = "switch";
const ENABLED: &str = "navigationEnabled";
/// How long the page may take to appear after the shortcut.
const OPENING: Duration = Duration::from_secs(2);

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    #[cfg(windows)]
    let (desk, menus) = {
        let desk = Arc::new(win::Windows::default());
        (desk.clone(), Arc::new(menus::win::Windows(desk)))
    };
    #[cfg(not(windows))]
    let (desk, menus) = (Arc::new(desk::Nowhere), Arc::new(menus::system::Nowhere));
    Ok(Box::new(Navigation::new(host, desk, menus)))
}

#[derive(Default)]
enum Page {
    #[default]
    Closed,
    /// Asked for, and not there yet.
    Opening(Instant),
    Open,
}

#[derive(Default)]
struct Session {
    page: Page,
    /// Counts openings, so that a late goodbye from one page can't close the next.
    round: u64,
    windows: Vec<Open>,
    /// Shortcut presses and the release that came before the page did.
    steps: i64,
    released: bool,
    /// Someone waits for the held keys to be let go.
    armed: bool,
}

impl Session {
    fn is_live(&self) -> bool {
        match self.page {
            Page::Closed => false,
            Page::Opening(since) => since.elapsed() < OPENING,
            Page::Open => true,
        }
    }
}

struct Inner {
    host: HostRef,
    desk: Arc<dyn Desk>,
    enabled: AtomicBool,
    session: Mutex<Session>,
}

pub struct Navigation(Arc<Inner>, Menus);

impl Navigation {
    pub fn new(host: HostRef, desk: Arc<dyn Desk>, menus: Arc<dyn System>) -> Self {
        let menus = Menus::new(host.clone(), menus);
        Self(Arc::new(Inner { host, desk, enabled: AtomicBool::new(true), session: Mutex::default() }), menus)
    }
}

impl Feature for Navigation {
    fn id(&self) -> &'static str {
        "navigation"
    }

    fn commands(&self) -> Vec<Command> {
        if !self.0.enabled.load(Ordering::SeqCst) {
            return vec![];
        }
        let words = ["window", "switcher", "alt tab", "open windows", "focus"];
        vec![
            Command::new("switch-windows", "Switch Windows", "window").keywords(words),
            Command::new("switch-windows-backwards", "Switch Windows Backwards", "window").keywords(words),
            Command::new(menus::COMMAND, "Search Menu Bar Items", "menu").keywords(["app menu", "menu search", "commands", "file edit view"]),
        ]
    }

    fn run(&self, id: &str, _action: &str, _query: &str) -> Result<Outcome> {
        let offset = match id {
            "switch-windows" => 1,
            "switch-windows-backwards" => -1,
            menus::COMMAND => 0,
            _ => return Err("Unknown command.".into()),
        };
        if !self.0.enabled.load(Ordering::SeqCst) {
            return Err("Navigation is turned off in Settings.".into());
        }
        if offset == 0 {
            return Ok(Outcome::View(menus::VIEW.into()));
        }
        Ok(self.0.press(offset))
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let inner = &self.0;
        let text = |name: &str| args[name].as_str().ok_or_else(|| format!("{name} is missing."));
        match method {
            "show" => Ok(inner.show()),
            "hide" => {
                inner.hide(args["round"].as_u64().unwrap_or(0));
                Ok(Value::Null)
            }
            "filter" => Ok(rows(&inner.session().windows, args["query"].as_str().unwrap_or(""))),
            "act" => {
                let handle = text("id")?.parse().map_err(|_| "Unknown window.")?;
                inner.act(handle, text("action")?)
            }
            // For other areas, such as `Paste File to Word`.
            "appOf" => Ok(inner.desk.app_of(args["window"].as_i64().unwrap_or(0) as isize).map_or(Value::Null, Value::String)),
            "icon" => {
                let key = text("key")?;
                // Only for programs that are listed, since the page names it.
                let known = inner.session().windows.iter().any(|w| w.key == key);
                let png = known.then(|| inner.desk.icon(key)).flatten();
                Ok(png.map_or(Value::Null, |p| json!(format!("data:image/png;base64,{}", STANDARD.encode(p)))))
            }
            _ => match method.strip_prefix("menus.") {
                Some(method) => self.1.call(method, &args),
                None => Err(format!("Unknown call {method}.")),
            },
        }
    }

    fn default_settings(&self) -> Value {
        json!({ ENABLED: true, menus::EXCLUDED: "" })
    }

    fn settings_schema(&self) -> Vec<Field> {
        vec![
            Field {
                key: ENABLED.into(),
                label: "Enable navigation".into(),
                help: "Switch windows and search menu bar items.".into(),
                control: Control::Toggle,
            },
            Field {
                key: menus::EXCLUDED.into(),
                label: "Excluded Applications".into(),
                help: "Search Menu Bar Items never reads their menus. File names such as notepad.exe, separated by semicolons.".into(),
                control: Control::Text,
            },
        ]
    }

    fn settings_changed(&self, settings: &Value) {
        let on = settings[ENABLED].as_bool().unwrap_or(true);
        if self.0.enabled.swap(on, Ordering::SeqCst) != on {
            self.0.host.commands_changed();
        }
    }

    fn stop(&self) {
        *self.0.session() = Session::default();
        self.1.stop();
    }
}

impl Inner {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The first press opens the list. Each one after that moves along it.
    fn press(self: &Arc<Self>, offset: i64) -> Outcome {
        let mut session = self.session();
        if !session.is_live() {
            *session = Session { page: Page::Opening(Instant::now()), round: session.round + 1, ..Session::default() };
            return Outcome::View(VIEW.into());
        }
        let open = matches!(session.page, Page::Open);
        if !open {
            session.steps += offset;
        }
        self.arm(&mut session);
        drop(session);
        if open {
            self.host.emit("step", json!(offset));
        }
        // Nothing for the app to do: the page moves the selection.
        Outcome::Refresh
    }

    /// A single press still searches. Only a held shortcut that is pressed again switches when it is let go.
    fn arm(self: &Arc<Self>, session: &mut Session) {
        let held = self.desk.held();
        if held == 0 || session.armed {
            return;
        }
        session.armed = true;
        let (inner, round) = (self.clone(), session.round);
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(10));
            let down = inner.desk.held() & held != 0;
            let mut session = inner.session();
            if session.round != round || !session.is_live() {
                return;
            }
            if down {
                continue;
            }
            session.armed = false;
            let open = matches!(session.page, Page::Open);
            session.released = !open;
            drop(session);
            if open {
                inner.host.emit("release", Value::Null);
            }
            return;
        });
    }

    /// The page is there and wants its rows. Every opening looks anew.
    fn show(self: &Arc<Self>) -> Value {
        let windows = order::sorted(self.desk.windows(), self.host.target_window());
        let mut session = self.session();
        if matches!(session.page, Page::Open) || !session.is_live() {
            // Opened from inside the panel, or again without the shortcut.
            *session = Session { round: session.round + 1, ..Session::default() };
        }
        session.page = Page::Open;
        session.windows = windows;
        let round = session.round;
        let (steps, released) = (std::mem::take(&mut session.steps), std::mem::take(&mut session.released));
        let rows = rows(&session.windows, "");
        drop(session);
        self.watch(round);
        json!({ "round": round, "rows": rows, "steps": steps, "released": released })
    }

    fn hide(&self, round: u64) {
        let mut session = self.session();
        if session.round == round && matches!(session.page, Page::Open) {
            *session = Session { round: round + 1, ..Session::default() };
        }
    }

    /// While the list shows, a window that closes takes its row with it.
    fn watch(self: &Arc<Self>, round: u64) {
        let inner = self.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_millis(300));
            let windows = {
                let session = inner.session();
                if session.round != round {
                    return;
                }
                session.windows.clone()
            };
            let gone: Vec<isize> = windows.iter().filter(|w| !inner.desk.is_open(w)).map(|w| w.handle).collect();
            if gone.is_empty() {
                continue;
            }
            let mut session = inner.session();
            if session.round != round {
                return;
            }
            session.windows.retain(|w| !gone.contains(&w.handle));
            drop(session);
            inner.host.emit("changed", Value::Null);
        });
    }

    fn act(&self, handle: isize, action: &str) -> Result<Value> {
        // Copied, because hiding the panel ends the session.
        let (window, same_app) = {
            let session = self.session();
            let window = session.windows.iter().find(|w| w.handle == handle).cloned().ok_or("That window has closed.")?;
            let same_app: Vec<Open> = session.windows.iter().filter(|w| w.key == window.key).cloned().collect();
            (window, same_app)
        };
        let name = order::title(&window);
        if !self.desk.is_open(&window) {
            return Err(format!("Couldn’t reach “{name}”. It has closed."));
        }
        // The first one that fails explains the rest.
        let each = |sentence: &str, work: &dyn Fn(&Open) -> Result| {
            let open = same_app.iter().filter(|w| self.desk.is_open(w));
            open.map(work).fold(Ok(()), Result::and).map_err(|e| sentence.replacen("{}", &window.app, 1).replacen("{}", &e.to_string(), 1))
        };
        match action {
            "open" => {
                // In front first, while Niwcast is the active program and Windows allows it.
                self.desk.switch_to(&window).map_err(|e| format!("Couldn’t switch to “{name}”: {e}."))?;
                self.host.hide_panel();
                Ok(json!("close"))
            }
            "minimize" => {
                if !window.minimized {
                    self.desk.minimize(&window).map_err(|e| format!("Couldn’t minimize “{name}”: {e}."))?;
                    let mut session = self.session();
                    if let Some(w) = session.windows.iter_mut().find(|w| w.handle == handle) {
                        w.minimized = true;
                    }
                    session.windows = order::sorted(std::mem::take(&mut session.windows), 0);
                }
                Ok(json!("refresh"))
            }
            // Windows has no hidden apps, so their windows go to the taskbar.
            "hide" => {
                each("Couldn’t hide “{}”: {}.", &|w| if w.minimized { Ok(()) } else { self.desk.minimize(w) })?;
                self.host.hide_panel();
                Ok(json!("close"))
            }
            // The rows leave when the windows do, so an app that asks about unsaved work keeps them.
            "quit" => each("Couldn’t quit “{}”: {}.", &|w| self.desk.close(w)).map(|_| json!("refresh")),
            _ => Err("Unknown action.".into()),
        }
    }
}

fn rows(windows: &[Open], query: &str) -> Value {
    let row = |w: &Open| {
        json!({ "id": w.handle.to_string(), "title": order::title(w), "app": w.app, "key": w.key, "minimized": w.minimized })
    };
    json!({ "any": !windows.is_empty(), "windows": order::matching(windows, query).into_iter().map(row).collect::<Vec<_>>() })
}
