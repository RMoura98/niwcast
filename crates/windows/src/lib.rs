//! Windows features for Niwcast. See README.md for the interface.
//!
//! Parts are ported from Tinycast (https://github.com/abue-ammar/tinycast, commit a54689df),
//! Copyright (C) 2026 Abue Ammar, AGPL-3.0. Each ported file names its source.

mod apps;
mod classify;
mod clipboard;
mod history;
mod markup;
mod programs;
mod sequence;
mod settings_names;
mod settings_pages;

#[cfg(windows)]
mod win;
#[cfg(not(windows))]
#[path = "stub.rs"]
mod win;

pub use apps::{App, AppKind};
pub use classify::TextForm;
pub use clipboard::{ClipboardHistory, ClipboardWatcher};
pub use history::{ClipFilter, ClipItem, ClipKind, DEFAULT_IGNORED_APPS, DEFAULT_RETENTION_DAYS};

pub use programs::OpenWindow;
pub use settings_pages::SettingsPage;

/// Pages of the Windows Settings app that exist on this version of Windows, in display order.
/// `language` is the one Windows shows, such as `pt-BR`, so that its own names find the pages too.
pub fn settings_pages(language: &str) -> Vec<SettingsPage> {
    settings_pages::available(win::system::build(), win::system::has_battery(), language)
}

/// Opens a page by its id. Unknown ids are refused.
pub fn open_settings_page(id: &str) -> Result<(), String> {
    win::apps::open(&settings_pages::address(id).ok_or("there is no such settings page")?)
}

/// Every launchable app, sorted by name. Takes a moment, so call it off the UI thread.
pub fn installed_apps() -> Vec<App> {
    installed_apps_and(&[])
}

/// The same, with the programs and shortcuts found in these folders.
pub fn installed_apps_and(folders: &[String]) -> Vec<App> {
    apps::finish(win::apps::scan(folders))
}

/// The app's icon as a PNG, about `size` pixels square.
pub fn icon_png(app: &App, size: u32) -> Option<Vec<u8>> {
    win::apps::icon_png(app, size)
}

/// Starts the app, or does what Windows does when its Start menu entry is clicked.
pub fn launch(app: &App) -> Result<(), String> {
    win::apps::launch(app, false)
}

/// Starts a desktop app as administrator. Windows shows its own prompt.
pub fn launch_as_admin(app: &App) -> Result<(), String> {
    if app.kind == AppKind::Store {
        return Err("Store apps can't be run as administrator".into());
    }
    win::apps::launch(app, true)
}

/// Opens an http or https address in the default browser. Anything else is refused.
pub fn open_url(url: &str) -> Result<(), String> {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    if rest.is_none_or(str::is_empty) || url.contains('\0') {
        return Err("only http and https addresses can be opened".into());
    }
    win::apps::open(url.trim())
}

/// Opens a path, share or registered link the way Explorer would, so a program file runs.
/// Only for targets the person wrote or confirmed, never for one that came from a web page or a file.
pub fn open_target(target: &str) -> Result<(), String> {
    if target.trim().is_empty() || target.contains('\0') {
        return Err("there is nothing to open".into());
    }
    win::apps::open(target.trim())
}

/// What File Explorer shows for a file: a small picture of what is in it, or its icon.
pub fn file_png(path: &str, size: u32) -> Option<Vec<u8>> {
    win::apps::file_png(path, size)
}

/// Puts text on the clipboard. It enters clipboard history like any other copy.
pub fn set_clipboard_text(text: &str) -> Result<(), String> {
    win::clip::write(&win::clip::Payload::Text(text.to_owned()), false)
}

/// Puts text on the clipboard without recording it, for what the launcher itself hands over, such as an emoji.
pub fn set_clipboard_text_unrecorded(text: &str) -> Result<(), String> {
    win::clip::write(&win::clip::Payload::Text(text.to_owned()), true)
}

/// Grows with every copy, in any program.
pub fn clipboard_change() -> u32 {
    win::clip::change_number()
}

/// Rounds the corners of a window without a title bar. Windows 11 only; Windows 10 leaves them square.
pub fn round_corners(window: isize) {
    win::paste::round_corners(window)
}

/// Keeps Windows from animating a window that animates itself.
pub fn never_animate(window: isize) {
    win::paste::never_animate(window)
}

/// How solid a window is with everything in it, from 0 (can't be seen) to 255.
pub fn see_through(window: isize, solid: u8) {
    win::paste::see_through(window, solid)
}

/// Keeps a window off the screen, although it is open.
pub fn cloak(window: isize, on: bool) {
    win::paste::cloak(window, on)
}

/// Whether the person has animations on in Windows itself.
pub fn animations_on() -> bool {
    win::paste::animations_on()
}

/// Waits until the screen has shown another frame.
pub fn next_frame() {
    win::paste::next_frame()
}

/// The program's own icon in full size, for the taskbar and Alt+Tab. Tauri sets only the small one.
pub fn set_large_icon(window: isize) {
    win::paste::set_large_icon(window)
}

/// Lays an invisible button over the maximise button of a window without Windows' own title bar, so that Windows
/// offers Snap Layouts there. A click maximises or restores. `hover` hears when the mouse comes and goes.
/// Call it on the window's own thread, then `place_snap_button`. It goes away with the window.
pub fn add_snap_button(window: isize, hover: Box<dyn Fn(bool)>) {
    win::snap::add(window, hover)
}

/// Puts it at the top, `right` pixels from the right edge to its left side. Call again after each resize.
pub fn place_snap_button(window: isize, right: i32, width: i32, height: i32) {
    win::snap::place(window, right, width, height)
}

/// The window that has focus. Take it just before showing the launcher, then pass it to `paste_into`.
pub fn focused_window() -> isize {
    win::paste::focused_window()
}

/// The keyboard layouts this person has turned on, each with an id that stays the same on this PC.
pub fn input_layouts() -> Vec<(String, String)> {
    win::layout::all()
}

/// Switches to this layout once the launcher has the keyboard. Returns at once.
pub fn switch_layout(id: &str) {
    win::layout::switch(id);
}

/// Undoes `switch_layout`. Call while the launcher still has the keyboard. A layout picked since then stays.
pub fn restore_layout() {
    win::layout::restore();
}

/// Gives focus back to `window` and presses Ctrl+V there. Hide the launcher first.
/// Blocks for about a tenth of a second.
pub fn paste_into(window: isize) -> Result<(), String> {
    win::paste::paste_into(window)
}

/// The windows of open programs, front to back, without Niwcast's own.
pub fn open_windows() -> Vec<OpenWindow> {
    win::programs::open_windows()
}

/// The program behind a window, such as the one that will be pasted into.
pub fn window_owner(window: isize) -> Option<OpenWindow> {
    win::programs::owner(window)
}

/// The name a program gives itself, such as `Google Chrome` for `chrome.exe`.
pub fn program_name(path: &str) -> Option<String> {
    win::programs::description(path)
}

/// Brings an open program to the front, out of the taskbar and from another desktop if need be.
/// Only works while Niwcast has the keyboard or has just been called by a shortcut.
pub fn bring_forward(window: &OpenWindow) -> Result<(), String> {
    win::programs::bring_forward(window)
}

/// Puts a window away into the taskbar.
pub fn minimize(window: &OpenWindow) -> Result<(), String> {
    win::programs::minimize(window)
}

/// Quits a program the way its close button does, so it can still ask to save.
pub fn close_windows(windows: &[OpenWindow]) -> Result<(), String> {
    win::programs::close(windows)
}

/// `close_windows`, then waits for the programs to end. False if one is still running after `limit`.
pub fn close_and_wait(windows: &[OpenWindow], limit: std::time::Duration) -> Result<bool, String> {
    win::programs::close_and_wait(windows, limit)
}

/// Ends the programs at once, and anything not saved is lost. Never Explorer, which is also the desktop.
pub fn force_quit(windows: &[OpenWindow]) -> Result<(), String> {
    win::programs::end(windows)
}

/// What `drag_out` carries.
pub enum Dragged {
    /// By its `shell_target`. Gives a shortcut wherever it lands, and leaves the app where it is.
    App(String),
    File(String),
    Text(String),
    /// Browsers take it as an address, and everything else as text.
    Link(String),
}

/// Follows the mouse until the button is let go. True if it was dropped somewhere.
/// Only on the thread that owns the windows, with the button down.
pub fn drag_out(what: &Dragged) -> Result<bool, String> {
    win::drag::drag_out(what)
}

/// Encrypts for the signed-in Windows user, as clipboard history does. Used for API keys.
pub fn protect(plain: &[u8]) -> Result<Vec<u8>, String> {
    win::secret::protect(plain)
}

/// Undoes `protect`. Fails for another user or a damaged value.
pub fn unprotect(secret: &[u8]) -> Result<Vec<u8>, String> {
    win::secret::unprotect(secret)
}
