//! What a row's menu offers besides opening it, and doing it.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Launcher/UI/AppActionsMenu.swift,
//! Tinycast/Features/Emoji/UI/EmojiScreen.swift and Tinycast/Features/Clipboard/UI/ClipboardCoordinator.swift.
use crate::{
    clips,
    features::{toast, Features},
    panel,
    results::{act, command_key, favorite_key, lock, now, show_in_folder, Results},
    App,
};
use niwcast_feature::{Action, Outcome, Row};
use niwcast_windows::{self as windows, ClipKind, Dragged, OpenWindow, TextForm};
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter, Manager};

const COLUMNS: std::ops::RangeInclusive<usize> = 6..=10;
/// Long enough for an app to close, short enough that it doesn't open again under the person's hands.
const EXIT_GRACE: Duration = Duration::from_secs(5);
/// One search asks for many rows, and typing asks often.
const WINDOWS_AGE: Duration = Duration::from_secs(1);

/// Pasting names the app it goes to, such as `Paste to Notepad`.
fn name_target(action: &mut Action, target: &str) {
    match action.id.as_str() {
        "paste" => action.label = format!("Paste to {target}"),
        "plain" => action.label = format!("Paste as Plain Text to {target}"),
        _ => {}
    }
}

/// The emoji grid can show this many columns after one of its zoom actions, or it stays as it is.
fn zoomed(columns: usize, usual: usize, action: &str) -> Option<usize> {
    let next = match action {
        "zoom-in" => columns.checked_sub(1)?,
        "zoom-out" => columns + 1,
        _ => usual,
    };
    (next != columns && COLUMNS.contains(&next)).then_some(next)
}

fn is_symbol(category: &str) -> bool {
    ["Symbols", "Arrows", "Currency", "Math", "Shapes & Punctuation", "CJK Symbols", "Keys & Technical"].contains(&category)
}

/// `[Ctrl, +]` can't be written as `Ctrl++`.
fn zoom_action(id: &str, label: &str, key: &str) -> Action {
    Action { keys: vec!["Ctrl".into(), key.into()], ..Action::new(id, label, "") }
}

impl Results {
    /// Call when the panel opens, with the window that was in front.
    pub fn opened_from(&self, window: isize) {
        let owner = windows::window_owner(window).filter(|w| w.process != std::process::id());
        let name = owner.and_then(|w| {
            let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
            let known = apps.values().find(|a| w.belongs_to(a)).map(|a| a.name.clone());
            known.or_else(|| windows::program_name(&w.path)).or_else(|| {
                Some(Path::new(w.path.rsplit('\\').next()?).file_stem()?.to_str()?.to_owned())
            })
        });
        *lock(&self.0.target) = name;
        if self.0.zoom.swap(0, Ordering::SeqCst) != 0 {
            let _ = self.0.app.emit("look-changed", ());
        }
    }

    /// How many columns the emoji grid has now. Zooming lasts until the panel opens again.
    pub fn columns(&self) -> usize {
        match self.0.zoom.load(Ordering::SeqCst) {
            0 => self.0.app.state::<App>().settings().emoji_columns,
            zoom => zoom,
        }
    }

    /// Adds the actions that depend on more than the row itself.
    pub fn complete(&self, features: &Features, view: &str, rows: &mut [Row]) {
        if let Some(target) = &*lock(&self.0.target) {
            let pasting = rows.iter_mut().filter(|r| r.id.starts_with("clip:") || r.id.starts_with("emoji:"));
            pasting.flat_map(|r| &mut r.actions).for_each(|a| name_target(a, target));
        }
        if view == "emoji" || view == "root" {
            self.complete_emoji(view == "emoji", rows);
        }
        if view == "root" {
            self.complete_launcher(features, rows);
        }
    }

    fn complete_emoji(&self, in_grid: bool, rows: &mut [Row]) {
        let (columns, usual) = (self.columns(), self.0.app.state::<App>().settings().emoji_columns);
        let engine = lock(&self.0.engine);
        let pins: Vec<&String> = engine.emoji_pins.ids().iter().filter(|g| engine.emoji().get(g).is_some()).collect();
        for row in rows {
            let Some(emoji) = row.id.strip_prefix("emoji:").and_then(|g| engine.emoji().get(g)) else { continue };
            row.actions.insert(2, act("paste-keep"));
            if is_symbol(emoji.category) {
                row.actions.iter_mut().filter(|a| a.id == "pin").for_each(|a| a.label = a.label.replace("Emoji", "Symbol"));
            }
            if let Some(at) = pins.iter().position(|g| **g == emoji.glyph) {
                if at > 0 {
                    row.actions.push(act("pin-up"));
                }
                if at + 1 < pins.len() {
                    row.actions.push(act("pin-down"));
                }
            }
            if in_grid {
                let all = [("zoom-reset", "Actual Size", "0"), ("zoom-in", "Zoom In", "+"), ("zoom-out", "Zoom Out", "-")];
                let possible = all.into_iter().filter(|(id, ..)| zoomed(columns, usual, id).is_some());
                row.actions.extend(possible.map(|(id, label, key)| zoom_action(id, label, key)));
            }
        }
    }

    fn complete_launcher(&self, features: &Features, rows: &mut [Row]) {
        let open = self.open_windows();
        let engine = lock(&self.0.engine);
        for row in rows {
            let Some(key) = favorite_key(&row.id) else { continue };
            let ranked = engine.usage.usage(key, now()).frecency > 0.0;
            let window = features.settings_window();
            // A quicklink has its own switch for the main search, which its editor shows too.
            if row.id.starts_with("link:") {
                row.actions.extend(window.map(|_| Action { keys: vec![], ..act("copy-deeplink") }));
                row.actions.extend(ranked.then(|| act("reset-ranking")));
                row.actions.push(act("hide"));
            } else if let Some(window) = window {
                let command = command_key(&row.id);
                if window.has_link(&command) {
                    let mut link = act("copy-deeplink");
                    if row.actions.iter().any(|a| a.keys == link.keys) {
                        link.keys.clear();
                    }
                    row.actions.push(link);
                }
                if ranked {
                    row.actions.push(act("reset-ranking"));
                }
                row.actions.push(act("hide"));
            } else {
                row.actions.extend(ranked.then(|| act("reset-ranking")));
            }
            if row.id.starts_with("app:") {
                let running = self.windows_of(&row.id, &open);
                if !running.is_empty() {
                    let explorer = running.iter().any(OpenWindow::is_explorer);
                    let all = ["new-window", "restart-app", "quit-app", "force-quit-app"];
                    row.actions.extend(all.iter().filter(|a| !explorer || ["new-window", "quit-app"].contains(a)).map(|a| act(a)));
                }
                if self.removable(&row.id) {
                    row.actions.push(act("uninstall"));
                }
            }
        }
    }

    /// Programs in Windows' own folder can't be uninstalled.
    fn removable(&self, row: &str) -> bool {
        let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
        apps.get(row).is_some_and(|a| !a.path.as_deref().unwrap_or_default().to_lowercase().contains(r":\windows\"))
    }

    fn open_windows(&self) -> Vec<OpenWindow> {
        let mut known = lock(&self.0.open);
        if known.as_ref().is_none_or(|(at, _)| at.elapsed() > WINDOWS_AGE) {
            *known = Some((Instant::now(), windows::open_windows()));
        }
        known.as_ref().map(|(_, all)| all.clone()).unwrap_or_default()
    }

    /// None for one of several apps that start the same program, since its windows could be any of theirs.
    fn windows_of(&self, row: &str, open: &[OpenWindow]) -> Vec<OpenWindow> {
        let apps = self.0.apps.read().unwrap_or_else(|e| e.into_inner());
        let Some(app) = apps.get(row) else { return vec![] };
        let mine: Vec<OpenWindow> = open.iter().filter(|w| w.belongs_to(app)).cloned().collect();
        let shared = mine.first().is_some_and(|w| apps.values().filter(|a| w.belongs_to(a)).count() > 1);
        if shared { vec![] } else { mine }
    }

    fn windows_now(&self, row: &str) -> Vec<OpenWindow> {
        lock(&self.0.open).take();
        self.windows_of(row, &self.open_windows())
    }

    /// Opening an app that is already open shows the window it used last. False when it has none, or Windows refuses.
    pub fn bring_forward(&self, row: &str) -> bool {
        // Windows lists them from front to back.
        self.windows_now(row).first().is_some_and(|w| windows::bring_forward(w).is_ok())
    }

    /// An app's own shortcut, pressed while the app is in front, puts it away again.
    /// Tinycast (AGPL-3.0): Tinycast/Features/Launcher/Service/AppLauncher.swift
    pub fn put_away(&self, row: &str) -> bool {
        if !row.starts_with("app:") {
            return false;
        }
        let front = windows::focused_window();
        self.windows_now(row).iter().find(|w| w.window == front).is_some_and(|w| windows::minimize(w).is_ok())
    }

    /// Runs one of the actions from `complete`. None for any other.
    pub fn run_row_action(&self, app: &AppHandle, row: &str, action: &str) -> Option<Result<Outcome, String>> {
        let state = app.state::<App>();
        let features = &state.features;
        if let Some(glyph) = row.strip_prefix("emoji:") {
            return match action {
                "zoom-in" | "zoom-out" | "zoom-reset" => {
                    let usual = state.settings().emoji_columns;
                    if let Some(next) = zoomed(self.columns(), usual, action) {
                        self.0.zoom.store(if next == usual { 0 } else { next }, Ordering::SeqCst);
                        // The page reads the number of columns again.
                        let _ = app.emit("look-changed", ());
                    }
                    Some(Ok(Outcome::Refresh))
                }
                "move-up" | "move-down" => {
                    self.move_pin(glyph, action == "move-up");
                    Some(Ok(Outcome::Refresh))
                }
                _ => None,
            };
        }
        let key = favorite_key(row)?;
        Some(match action {
            "reset-ranking" => {
                lock(&self.0.engine).usage.reset(key);
                self.0.save_memory();
                Ok(Outcome::Refresh)
            }
            "hide" if row.starts_with("link:") => features.run(&format!("quicklinks/{key}"), "hide", ""),
            "hide" => {
                features.call("settings", "setHidden", json!({ "command": command_key(row), "on": true })).map(|_| Outcome::Refresh)
            }
            "copy-deeplink" => {
                let window = features.settings_window().ok_or("Links are not available.");
                window.map_err(String::from).and_then(|w| w.copy_link(&command_key(row))).map(|_| Outcome::Close)
            }
            "restart-app" | "quit-app" | "force-quit-app" => self.quit(app, row, action),
            "uninstall" => self.uninstall(features, row),
            _ => return None,
        })
    }

    fn move_pin(&self, glyph: &str, up: bool) {
        {
            let mut engine = lock(&self.0.engine);
            let known = |g: &&String| engine.emoji().get(g).is_some();
            let pins: Vec<String> = engine.emoji_pins.ids().iter().filter(known).cloned().collect();
            let Some(at) = pins.iter().position(|g| g == glyph) else { return };
            let next = if up { at.checked_sub(1) } else { Some(at + 1) };
            let Some(other) = next.and_then(|i| pins.get(i)) else { return };
            engine.emoji_pins.swap(glyph, other);
        }
        self.0.save_memory();
    }

    fn quit(&self, app: &AppHandle, row: &str, action: &str) -> Result<Outcome, String> {
        // Not the list the menu was drawn from: windows may have come and gone since.
        let mine = self.windows_now(row);
        lock(&self.0.open).take();
        if mine.is_empty() {
            return Err("That app has no open window.".into());
        }
        match action {
            "quit-app" => windows::close_windows(&mine)?,
            "force-quit-app" => windows::force_quit(&mine)?,
            _ => {
                let gone = "That app is no longer installed.";
                let found = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(row).cloned().ok_or(gone)?;
                let app = app.clone();
                std::thread::spawn(move || {
                    let done = windows::close_and_wait(&mine, EXIT_GRACE).and_then(|closed| {
                        // It may be asking whether to save. Starting it again would get in the way.
                        if closed { windows::launch(&found) } else { Err(format!("{} is still open, so it wasn't restarted.", found.name)) }
                    });
                    if let Err(e) = done {
                        toast(&app, &e);
                    }
                });
            }
        }
        Ok(Outcome::Close)
    }

    /// Opens a question, and only a yes there starts anything.
    fn uninstall(&self, features: &Features, row: &str) -> Result<Outcome, String> {
        let gone = "That app is no longer installed.";
        let app = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(row).cloned().ok_or(gone)?;
        features.call("files-system", "uninstallApp", json!({ "target": app.shell_target, "path": app.path, "name": app.name }))?;
        Ok(Outcome::View("files-system/confirm".into()))
    }

    /// Pastes what is on the clipboard and comes back, so several can go over one after another.
    pub fn paste_keeping_open(&self, app: &AppHandle) -> Result<Outcome, String> {
        /// A second press before the first is done would paste the wrong thing.
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, Ordering::SeqCst) {
            return Err("Still pasting.".into());
        }
        let pasted = panel::step_aside(app, || windows::paste_into(self.before()));
        BUSY.store(false, Ordering::SeqCst);
        pasted?;
        let target = lock(&self.0.target).clone();
        Ok(Outcome::Status(target.map_or("Pasted".into(), |t| format!("Pasted to {t}"))))
    }

    pub fn show_clip(&self, id: &str) -> Result<Outcome, String> {
        let item = self.clip(id).ok_or("That entry is gone.")?;
        if item.kind == ClipKind::Image {
            let file = self.0.history().ok_or("Clipboard history is off.")?.image_file(id)?;
            show_in_folder(&file.to_string_lossy())?;
        } else {
            show_in_folder(&item.text)?;
        }
        Ok(Outcome::Close)
    }

    /// What the page does with an entry beyond running an action: `save` after editing, `clear` after a yes,
    /// `preview` of a file, `look`, `close-look` and `drag`, which also takes an app.
    pub fn clip_tool(&self, app: &AppHandle, id: &str, tool: &str, value: Value) -> Result<Value, String> {
        let features = &app.state::<App>().features;
        if tool == "close-look" {
            return features.call("files-system", "closeQuickLook", json!({}));
        }
        if let ("drag", true) = (tool, id.starts_with("app:")) {
            let known = self.0.apps.read().unwrap_or_else(|e| e.into_inner()).get(id).cloned();
            return drag(app, Dragged::App(known.ok_or("That app is no longer installed.")?.shell_target));
        }
        let history = self.0.history().ok_or("Clipboard history is off.")?;
        if tool == "clear" {
            return history.clear().map(|_| Value::Null);
        }
        let id = id.strip_prefix("clip:").ok_or("That entry is gone.")?;
        let item = self.clip(id).ok_or("That entry is gone.")?;
        match tool {
            "save" => {
                history.edit(id, value.as_str().ok_or("There is no text to save.")?)?;
                history.copy(id)?;
                Ok(Value::Null)
            }
            "preview" if item.kind == ClipKind::File => {
                let mut shown = features.call("files-system", "previewCopied", json!({ "path": item.text }))?;
                shown["path"] = json!(item.text);
                Ok(shown)
            }
            "look" => {
                let toggle = value == json!(true);
                let args = match item.kind {
                    ClipKind::Image => {
                        let image = clips::picture(&item, history.image_png(id)).ok_or("That picture can't be shown.")?;
                        json!({ "image": image, "type": item.size.map_or(String::new(), |(w, h)| format!("{w}×{h}")), "toggle": toggle })
                    }
                    ClipKind::File => json!({ "path": item.text, "toggle": toggle }),
                    ClipKind::Text => return Err("Only pictures and files have a preview.".into()),
                };
                features.call("files-system", "quickLookCopied", args)
            }
            "drag" => {
                drag(app, match item.kind {
                    ClipKind::Image => Dragged::File(history.image_file(id)?.to_string_lossy().into_owned()),
                    ClipKind::File if !Path::new(&item.text).exists() => return Err("That file has moved or been deleted.".into()),
                    ClipKind::File => Dragged::File(item.text),
                    ClipKind::Text if item.form == Some(TextForm::Link) && item.text.contains("://") => Dragged::Link(item.text),
                    ClipKind::Text => Dragged::Text(item.text),
                })
            }
            _ => Err("Unknown tool.".into()),
        }
    }
}

fn drag(app: &AppHandle, what: Dragged) -> Result<Value, String> {
    let dragging = app.clone();
    let started = app.run_on_main_thread(move || match windows::drag_out(&what) {
        Ok(true) => panel::hide(&dragging, "drop"),
        Ok(false) => {}
        Err(e) => toast(&dragging, &e),
    });
    started.map(|_| Value::Null).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_stays_between_six_and_ten() {
        assert_eq!((zoomed(8, 8, "zoom-in"), zoomed(8, 8, "zoom-out"), zoomed(8, 8, "zoom-reset")), (Some(7), Some(9), None));
        assert_eq!((zoomed(6, 8, "zoom-in"), zoomed(10, 8, "zoom-out"), zoomed(10, 8, "zoom-reset")), (None, None, Some(8)));
        assert_eq!(zoom_action("zoom-in", "Zoom In", "+").keys, ["Ctrl", "+"]);
    }

    #[test]
    fn pasting_names_the_app() {
        let named = |id: &str| {
            let mut action = act(id);
            name_target(&mut action, "Notepad");
            action.label
        };
        assert_eq!(named("paste"), "Paste to Notepad");
        assert_eq!(named("plain"), "Paste as Plain Text to Notepad");
        assert_eq!(named("copy"), "Copy to Clipboard");
        assert!(is_symbol("Arrows") && !is_symbol("Flags"));
    }
}
