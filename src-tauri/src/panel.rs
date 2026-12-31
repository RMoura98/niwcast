//! Showing, placing and hiding the panel.
//! Placement ported from Tinycast (AGPL-3.0): Tinycast/Palette/PalettePlacement.swift
use crate::App;
use niwcast_feature::Values;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        MutexGuard,
    },
    time::{Duration, Instant},
};
use tauri::{
    utils::config::WindowEffectsConfig,
    window::{Color, Effect},
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewWindow,
};

/// How far down the work area the panel's top edge sits.
const TOP_MARGIN: f64 = 0.18;

/// Which screen the panel shows, and which command opened it.
#[derive(Default)]
pub struct Screen {
    /// As the page last said.
    pub now: String,
    /// The view that `command` opened.
    opened: String,
    command: String,
}

pub fn lock_screen(state: &App) -> MutexGuard<'_, Screen> {
    state.screen.lock().unwrap_or_else(|e| e.into_inner())
}

/// Remembers it for the command's next hotkey press.
pub fn opened_by(state: &App, command: &str, view: &str) {
    let mut screen = lock_screen(state);
    (screen.command, screen.opened) = (command.into(), view.into());
}

/// A command's hotkey was pressed again. Closes its screen, or brings it back as it was soon after closing. False when the
/// command has to run. Ported from Tinycast (AGPL-3.0): Tinycast/Palette/PaletteCoordinator.swift
pub fn again(app: &AppHandle, command: &str) -> bool {
    let state = app.state::<App>();
    let view = {
        let screen = lock_screen(&state);
        if screen.command != command || screen.now != screen.opened {
            return false;
        }
        screen.now.clone()
    };
    if state.visible.load(Ordering::SeqCst) {
        hide(app, "command hotkey");
        return true;
    }
    if !closed_just_now(&state) {
        return false;
    }
    place(app, &view, "", None, "command hotkey");
    true
}

/// Within the time after which the panel starts over.
fn closed_just_now(state: &App) -> bool {
    let closed = *state.closed_at.lock().unwrap_or_else(|e| e.into_inner());
    closed.is_some_and(|at| at.elapsed() < Duration::from_secs(state.settings().pop_to_root))
}

fn window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("panel")
}

/// Centred, with the top edge a fraction of the way down. Kept inside the work area.
pub fn anchor(area: (i32, i32, u32, u32), size: (u32, u32)) -> (i32, i32) {
    let (x, y, w, h) = area;
    let left = x + (w as i32 - size.0 as i32) / 2;
    let top = y + (h as f64 * TOP_MARGIN).round() as i32;
    (left.max(x), top.min(y + h as i32 - size.1 as i32).max(y))
}

pub fn show(app: &AppHandle, reason: &str) {
    show_view(app, "root", reason);
}

pub fn show_view(app: &AppHandle, view: &str, reason: &str) {
    place(app, view, "", None, reason);
}

/// A view with this text in its search field.
pub fn show_view_with(app: &AppHandle, view: &str, query: &str, reason: &str) {
    place(app, view, query, None, reason);
}

/// The main search with this text typed.
pub fn show_with(app: &AppHandle, query: &str, reason: &str) {
    place(app, "root", query, None, reason);
}

/// The main search on one row alone, asking for the values it still needs.
pub fn show_ask(app: &AppHandle, id: &str, values: &Values, reason: &str) {
    place(app, "root", "", Some(json!({ "id": id, "values": values })), reason);
}

fn place(app: &AppHandle, view: &str, query: &str, ask: Option<Value>, reason: &str) {
    let state = app.state::<App>();
    let Some(win) = window(app) else { return };
    if !state.visible.load(Ordering::SeqCst) {
        state.results.opening(app);
    }
    let settings = state.settings();
    // Soon after closing, it can open where it was left.
    let recent = closed_just_now(&state);
    *state.closed_at.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let same = lock_screen(&state).now == view;
    let keep = query.is_empty()
        && ask.is_none()
        && if state.visible.load(Ordering::SeqCst) { view == "root" && same } else { recent && (view == "root" || (same && reason == "command hotkey")) };
    let slim = settings.is_compact() && view == "root" && query.is_empty() && ask.is_none();
    let monitor = settings
        .follow_cursor
        .then(|| app.cursor_position().ok())
        .flatten()
        .and_then(|p| app.monitor_from_point(p.x, p.y).ok().flatten())
        .or_else(|| app.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        // Move first, so the size below is already in the target screen's scale.
        let area = m.work_area();
        let _ = win.set_position(area.position);
        // Placed as if at full height, so the slim bar grows downwards from the same spot.
        let (width, height) = settings.panel_size(false);
        let scaled = |v: f64| (v * m.scale_factor()).round() as u32;
        let (x, y) = anchor(
            (area.position.x, area.position.y, area.size.width, area.size.height),
            (scaled(width), scaled(height)),
        );
        let _ = win.set_position(PhysicalPosition::new(x, y));
        // Left as it was, the page knows which size it needs.
        if !keep {
            resize(app, slim);
        }
    }
    let _ = app.emit("panel-reset", json!({ "view": view, "query": query, "keep": keep, "ask": ask }));
    *state.opened_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let shown = win.show().and_then(|_| win.set_focus());
    state.visible.store(true, Ordering::SeqCst);
    match shown {
        Ok(()) => state.log.write(format!("panel shown by {reason}")),
        Err(e) => state.log.write(format!("panel failed to show: {e}")),
    }
}

/// Switches between the slim bar and the full panel.
pub fn resize(app: &AppHandle, slim: bool) {
    let (width, height) = app.state::<App>().settings().panel_size(slim);
    if let Some(win) = window(app) {
        let _ = win.set_size(LogicalSize::new(width, height));
    }
}

/// None while it is off, or Windows can't do it.
pub fn glass(app: &AppHandle) -> Option<WindowEffectsConfig> {
    let settings = app.state::<App>().settings();
    (settings.glass && crate::region::see_through()).then(|| WindowEffectsConfig {
        effects: vec![Effect::Acrylic],
        state: None,
        radius: None,
        interactive: false,
        color: Some(if settings.appearance == "light" { Color(245, 245, 245, 120) } else { Color(24, 24, 24, 120) }),
    })
}

/// The interface size, for the windows that follow it.
pub fn zoom(app: &AppHandle) -> f64 {
    app.state::<App>().settings().interface_size.clamp(1.0, 1.2)
}

/// Glass needs Windows to blur what is behind the window. The page then paints a see-through colour.
pub fn apply_look(app: &AppHandle) {
    let Some(win) = window(app) else { return };
    if let Err(e) = win.set_effects(glass(app)) {
        app.state::<App>().log.write(format!("glass look failed: {e}"));
    }
    let _ = win.set_zoom(zoom(app));
    let _ = app.emit("look-changed", ());
}

pub fn hide(app: &AppHandle, reason: &str) {
    let state = app.state::<App>();
    if !state.visible.swap(false, Ordering::SeqCst) {
        return;
    }
    *state.closed_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    if let Some(win) = window(app) {
        let _ = win.hide();
    }
    let _ = app.emit("panel-hidden", ());
    state.log.write(format!("panel hidden by {reason}"));
}

/// Set while the panel lets another window have the keyboard for a moment.
static ASIDE: AtomicBool = AtomicBool::new(false);

/// Keeps the panel open while `work` uses another window, then takes the keyboard back.
pub fn step_aside<T>(app: &AppHandle, work: impl FnOnce() -> T) -> T {
    /// Keys just sent must arrive before the panel is in front again, or it would get them itself.
    const ARRIVE: Duration = Duration::from_millis(120);
    ASIDE.store(true, Ordering::SeqCst);
    let done = work();
    std::thread::sleep(ARRIVE);
    if let Some(win) = window(app).filter(|_| app.state::<App>().visible.load(Ordering::SeqCst)) {
        let _ = win.set_focus();
    }
    // Windows reports the changes of focus a little later.
    std::thread::sleep(ARRIVE);
    ASIDE.store(false, Ordering::SeqCst);
    done
}

/// Windows may report the loss from the last closing only after the panel is open again, so a loss
/// right after opening counts only if another window really has the keyboard a moment later.
pub fn lost_focus(app: &AppHandle) {
    const SETTLE: Duration = Duration::from_millis(150);
    let state = app.state::<App>();
    if !state.settings().hide_on_blur || ASIDE.load(Ordering::SeqCst) {
        return;
    }
    let opened = *state.opened_at.lock().unwrap_or_else(|e| e.into_inner());
    if opened.is_none_or(|at| at.elapsed() >= SETTLE) {
        return hide(app, "focus loss");
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        let same = *app.state::<App>().opened_at.lock().unwrap_or_else(|e| e.into_inner()) == opened;
        if same && !has_focus(&app) {
            hide(&app, "focus loss");
        }
    });
}

#[cfg(windows)]
fn has_focus(app: &AppHandle) -> bool {
    let panel = window(app).and_then(|w| w.hwnd().ok());
    panel.is_some_and(|h| h.0 as isize == niwcast_windows::focused_window())
}

#[cfg(not(windows))]
fn has_focus(app: &AppHandle) -> bool {
    window(app).is_some_and(|w| w.is_focused().unwrap_or(false))
}

pub fn toggle(app: &AppHandle, reason: &str) {
    let state = app.state::<App>();
    // From another screen it goes to the main search first.
    let in_root = matches!(lock_screen(&state).now.as_str(), "" | "root");
    if state.visible.load(Ordering::SeqCst) && in_root {
        hide(app, reason);
    } else {
        show(app, reason);
    }
}

#[cfg(test)]
mod tests {
    use super::anchor;

    #[test]
    fn placement() {
        assert_eq!(anchor((0, 0, 1920, 1040), (750, 475)), (585, 187));
        // A second screen to the left, and one too small for the panel.
        assert_eq!(anchor((-1280, 0, 1280, 720), (750, 475)), (-1015, 130));
        assert_eq!(anchor((0, 0, 640, 400), (750, 475)), (0, 0));
    }
}
