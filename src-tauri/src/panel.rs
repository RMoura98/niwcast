//! Showing, placing and hiding the panel.
use crate::{
    paths,
    placement::{Area, Drag, Places},
    App,
};
use niwcast_feature::Values;
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use tauri::{
    window::Color, AppHandle, Emitter, LogicalSize, Manager, Monitor, PhysicalPosition, WebviewWindow,
};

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

fn area_of(m: &Monitor) -> Area {
    let area = m.work_area();
    let (at, size) = (area.position.cast::<f64>(), area.size.cast::<f64>());
    Area { x: at.x, y: at.y, w: size.width, h: size.height, scale: m.scale_factor() }
}

fn name_of(m: &Monitor) -> String {
    m.name().cloned().unwrap_or_else(|| "primary".into())
}

fn places_file(app: &AppHandle) -> std::path::PathBuf {
    paths::data(app).join("panel-places.json")
}

/// The drag that is going on.
static DRAG: Mutex<Option<Drag>> = Mutex::new(None);

/// The page says when the pointer takes the panel, moves and lets go.
pub fn drag(app: &AppHandle, phase: &str, by: (f64, f64)) -> Option<()> {
    let state = app.state::<App>();
    let mut drag = DRAG.lock().unwrap_or_else(|e| e.into_inner());
    if phase == "end" {
        let mut places = Places::load(&places_file(app));
        drag.take()?.end(&mut places);
        if let Err(e) = places.save(&places_file(app)) {
            state.log.write(format!("panel's place not saved: {e}"));
        }
        return Some(());
    }
    let win = window(app)?;
    let pointer = app.cursor_position().ok()?;
    let monitor = win.current_monitor().ok()??;
    let (name, area) = (name_of(&monitor), area_of(&monitor));
    if phase == "start" {
        let corner = win.outer_position().ok()?.cast::<f64>();
        let size = state.settings().panel_size(false);
        *drag = state.settings().drag_to_move.then(|| Drag::new((pointer.x - by.0, pointer.y - by.1), (corner.x, corner.y), name, area, size));
        return Some(());
    }
    let (x, y) = drag.as_mut()?.to((pointer.x, pointer.y), &name, area, Instant::now());
    win.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32)).ok()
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
        let _ = win.set_position(m.work_area().position);
        // Placed as if at full height, so the slim bar grows downwards from the same spot.
        let bar = settings.panel_size(true).1;
        let (x, y) = Places::load(&places_file(app)).corner(&name_of(&m), area_of(&m), settings.panel_size(false), bar);
        let _ = win.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
        // Left as it was, the page knows which size it needs.
        if !keep {
            resize(app, slim, None);
        }
    }
    let opening = !state.visible.load(Ordering::SeqCst);
    let rested = RESTED.swap(false, Ordering::SeqCst) && view == "root" && query.is_empty() && ask.is_none();
    if opening {
        // Also ends a rest that hasn't begun.
        TURN.fetch_add(1, Ordering::SeqCst);
        if !keep && !rested {
            veil(app);
        }
    }
    let _ = app.emit("panel-reset", json!({ "view": view, "query": query, "keep": keep, "ask": ask }));
    *state.opened_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let shown = win.show().and_then(|_| if VEILED.load(Ordering::SeqCst) { lift(app) } else { Ok(()) }).and_then(|_| win.set_focus());
    state.visible.store(true, Ordering::SeqCst);
    if opening && !settings.input_layout.is_empty() {
        niwcast_windows::switch_layout(&settings.input_layout);
    }
    match shown {
        Ok(()) => state.log.write(format!("panel shown by {reason}")),
        Err(e) => state.log.write(format!("panel failed to show: {e}")),
    }
}

/// Set from the moment the panel opens until it may be seen.
static VEILED: AtomicBool = AtomicBool::new(false);
/// Counts the openings and closings, so that what waits for one of them can tell if it is still the last.
static TURN: AtomicU32 = AtomicU32::new(0);

/// Opens the panel unseen. Otherwise its last page would show until the new one is drawn.
fn veil(app: &AppHandle) {
    /// The panel opens even if its page doesn't answer.
    const LONGEST: Duration = Duration::from_millis(250);
    let turn = TURN.load(Ordering::SeqCst);
    VEILED.store(true, Ordering::SeqCst);
    // Showing a window makes it solid again for a moment, so it is also kept off the screen until `lift`.
    #[cfg(windows)]
    if let Some(handle) = window(app).and_then(|w| w.hwnd().ok()) {
        niwcast_windows::cloak(handle.0 as isize, true);
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(LONGEST);
        if TURN.load(Ordering::SeqCst) == turn {
            unveil(&app);
        }
    });
}

/// The window is open now: it goes on the screen, still unseen. This runs after `show`, which may only be waiting for the main thread.
fn lift(app: &AppHandle) -> tauri::Result<()> {
    let here = app.clone();
    app.run_on_main_thread(move || {
        if VEILED.load(Ordering::SeqCst) {
            solid(&here, 0);
        }
        #[cfg(windows)]
        if let Some(handle) = window(&here).and_then(|w| w.hwnd().ok()) {
            niwcast_windows::cloak(handle.0 as isize, false);
        }
    })
}

/// The page has drawn what the panel opens with.
pub fn unveil(app: &AppHandle) {
    if VEILED.swap(false, Ordering::SeqCst) {
        solid(app, 255);
    }
}

/// Whether the closed panel's page already shows an empty main search, so that it can open at once.
static RESTED: AtomicBool = AtomicBool::new(false);

/// Once the panel no longer opens where it was left, its page goes back to the main search while nobody sees it.
fn rest(app: &AppHandle) {
    let turn = TURN.load(Ordering::SeqCst);
    let wait = Duration::from_secs(app.state::<App>().settings().pop_to_root);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        if TURN.load(Ordering::SeqCst) == turn {
            let _ = app.emit("panel-rest", ());
        }
    });
}

pub fn rested(app: &AppHandle) {
    let state = app.state::<App>();
    if !state.visible.load(Ordering::SeqCst) {
        if state.settings().is_compact() {
            resize(app, true, None);
        }
        RESTED.store(true, Ordering::SeqCst);
    }
}

#[cfg_attr(not(windows), allow(unused_variables))]
fn solid(app: &AppHandle, how: u8) {
    #[cfg(windows)]
    if let Some(handle) = window(app).and_then(|w| w.hwnd().ok()) {
        niwcast_windows::see_through(handle.0 as isize, how);
    }
}

/// Switches between the slim bar and the full panel. `widgets` is how much taller the widgets make the bar, and is
/// remembered, so that the panel opens at the right size before the page has drawn them.
pub fn resize(app: &AppHandle, slim: bool, widgets: Option<f64>) {
    static WIDGETS: AtomicU32 = AtomicU32::new(0);
    let settings = app.state::<App>().settings();
    let (width, mut height) = settings.panel_size(slim);
    if let Some(more) = widgets.filter(|_| slim) {
        WIDGETS.store(more.clamp(0.0, 200.0).round() as u32, Ordering::SeqCst);
    }
    if slim && settings.compact_widgets {
        height += f64::from(WIDGETS.load(Ordering::SeqCst)) * zoom(app);
    }
    if let Some(win) = window(app) {
        let _ = win.set_size(LogicalSize::new(width, height));
    }
}

/// The solid colour behind a page, as `--bg` in style.css. Before the page has drawn, the window would flash white.
pub fn backdrop(app: &AppHandle) -> Color {
    let light = match app.state::<App>().settings().appearance.as_str() {
        "system" => window(app).and_then(|w| w.theme().ok()) == Some(tauri::Theme::Light),
        chosen => chosen == "light",
    };
    let shade = if light { 0xf7 } else { 0x1f };
    Color(shade, shade, shade, 255)
}

/// The interface size, for the windows that follow it.
pub fn zoom(app: &AppHandle) -> f64 {
    app.state::<App>().settings().interface_size.clamp(1.0, 1.2)
}

pub fn apply_look(app: &AppHandle) {
    let Some(win) = window(app) else { return };
    let _ = win.set_background_color(Some(backdrop(app)));
    #[cfg(windows)]
    if let Ok(handle) = win.hwnd() {
        niwcast_windows::round_corners(handle.0 as isize);
        niwcast_windows::never_animate(handle.0 as isize);
    }
    let _ = win.set_zoom(zoom(app));
    let _ = app.emit("look-changed", ());
}

pub fn hide(app: &AppHandle, reason: &str) {
    let state = app.state::<App>();
    if !state.visible.swap(false, Ordering::SeqCst) {
        return;
    }
    TURN.fetch_add(1, Ordering::SeqCst);
    *state.closed_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    niwcast_windows::restore_layout();
    if let Some(win) = window(app) {
        let _ = win.hide();
    }
    let _ = app.emit("panel-hidden", ());
    rest(app);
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
