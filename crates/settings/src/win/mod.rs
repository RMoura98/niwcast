//! The Windows side: shortcuts, start with Windows, `niwcast://`, pickers.
mod keys;
mod shell;
#[cfg(test)]
mod tests;

use crate::system::{OnShortcut, Pick, Plan, System};
use niwcast_feature::Result;
use std::{path::{Path, PathBuf}, sync::Mutex};

pub struct Native {
    keys: Mutex<Option<keys::Keys>>,
}

impl Native {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { keys: Mutex::new(None) }
    }
    fn with<T>(&self, run: impl FnOnce(&keys::Keys) -> T) -> Option<T> {
        self.keys.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(run)
    }
}

impl System for Native {
    fn start(&self, on_shortcut: OnShortcut) -> Result {
        let keys = keys::Keys::start(on_shortcut)?;
        *self.keys.lock().unwrap_or_else(|e| e.into_inner()) = Some(keys);
        shell::renew_login_entry();
        Ok(())
    }
    fn apply(&self, plan: Plan) -> Vec<String> {
        self.with(|k| k.apply(plan)).unwrap_or_default()
    }
    fn pause(&self, paused: bool) {
        self.with(|k| k.pause(paused));
    }
    fn launch_at_login(&self) -> bool {
        shell::launch_at_login()
    }
    fn set_launch_at_login(&self, on: bool) -> Result {
        shell::set_launch_at_login(on)
    }
    fn register_links(&self) -> Result {
        shell::register_links()
    }
    fn pick(&self, pick: Pick) -> Result<Option<PathBuf>> {
        shell::pick(pick)
    }
    fn reveal(&self, path: &Path) -> Result {
        shell::reveal(path)
    }
    fn open_privacy(&self, page: &str) -> Result {
        shell::open_privacy(page)
    }
    fn is_allowed(&self, page: &str) -> Option<bool> {
        shell::is_allowed(page)
    }
    fn key_tools(&self) -> Vec<String> {
        let known: [(&str, &[&str]); 2] = [
            ("PowerToys Keyboard Manager", &["PowerToys.KeyboardManagerEngine.exe"]),
            ("AutoHotkey", &["AutoHotkey.exe", "AutoHotkey32.exe", "AutoHotkey64.exe", "AutoHotkeyU32.exe", "AutoHotkeyU64.exe"]),
        ];
        known.iter().filter(|(_, files)| files.iter().any(|f| shell::is_running(f))).map(|(name, _)| name.to_string()).collect()
    }
    fn quit_raycast(&self) -> Result<bool> {
        shell::ask_to_close("raycast.exe");
        for _ in 0..20 {
            if !shell::is_running("raycast.exe") {
                return Ok(true);
            }
            std::thread::sleep(std::time::Duration::from_millis(150));
        }
        Ok(false)
    }
    fn is_installed(&self) -> bool {
        std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").is_file())
    }
    fn run_setup(&self, path: &Path) -> Result {
        // Tauri's own updater passes the same: a small progress window, then Niwcast opens again.
        std::process::Command::new(path)
            .args(["/P", "/R", "/UPDATE"])
            .spawn()
            .map(drop)
            .map_err(|e| format!("The setup file couldn't start: {e}"))
    }
    fn device_name(&self) -> String {
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into())
    }
    fn cloud_folder(&self) -> Option<PathBuf> {
        ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"]
            .iter()
            .filter_map(|name| std::env::var_os(name).map(PathBuf::from))
            .find(|path| path.is_dir())
    }
    fn raycast_is_running(&self) -> bool {
        shell::is_running("raycast.exe")
    }
    fn stop(&self) {
        // Dropping it lets go of every key and joins the thread.
        let keys = self.keys.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(keys);
    }
}
