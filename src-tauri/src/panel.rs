//! Showing, placing and hiding the panel.
//! Placement ported from Tinycast (AGPL-3.0): Tinycast/Palette/PalettePlacement.swift
use crate::App;
use std::sync::atomic::Ordering;
use tauri::{
    utils::config::WindowEffectsConfig,
    window::{Color, Effect},
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewWindow,
};

/// How far down the work area the panel's top edge sits.
const TOP_MARGIN: f64 = 0.18;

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
    let state = app.state::<App>();
    let Some(win) = window(app) else { return };
    if !state.visible.load(Ordering::SeqCst) {
        state.results.opening(app);
    }
    let settings = state.settings();
    let slim = settings.is_compact() && view == "root";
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
        resize(app, slim);
    }
    let _ = app.emit("panel-reset", view);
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

/// Glass needs Windows to blur what is behind the window. The page then paints a see-through colour.
pub fn apply_look(app: &AppHandle) {
    let settings = app.state::<App>().settings();
    let Some(win) = window(app) else { return };
    let effects = settings.glass.then(|| WindowEffectsConfig {
        effects: vec![Effect::Acrylic],
        state: None,
        radius: None,
        interactive: false,
        color: Some(if settings.appearance == "light" { Color(245, 245, 245, 120) } else { Color(24, 24, 24, 120) }),
    });
    if let Err(e) = win.set_effects(effects) {
        app.state::<App>().log.write(format!("glass look failed: {e}"));
    }
    let _ = win.set_zoom(settings.interface_size.clamp(1.0, 1.2));
    let _ = app.emit("look-changed", ());
}

pub fn hide(app: &AppHandle, reason: &str) {
    let state = app.state::<App>();
    if !state.visible.swap(false, Ordering::SeqCst) {
        return;
    }
    if let Some(win) = window(app) {
        let _ = win.hide();
    }
    let _ = app.emit("panel-hidden", ());
    state.log.write(format!("panel hidden by {reason}"));
}

pub fn toggle(app: &AppHandle, reason: &str) {
    if app.state::<App>().visible.load(Ordering::SeqCst) {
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
