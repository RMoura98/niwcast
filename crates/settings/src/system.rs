//! What needs the operating system, behind a trait so the rest can be tested without it.
use crate::{chord::Binding, tap::Hyper};
use niwcast_feature::Result;
use std::path::PathBuf;

/// Everything that should be listened for. Applying a new plan replaces the old one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Command key and its shortcut.
    pub bindings: Vec<(String, Binding)>,
    pub hyper: Option<Hyper>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Folder,
    /// A name for the kind of file, and its extension.
    Open(&'static str, &'static str),
    /// The same, and a suggested file name.
    Save(&'static str, &'static str, String),
}

pub type OnShortcut = Box<dyn Fn(&str) + Send + Sync>;

pub trait System: Send + Sync {
    /// Called once, before any plan. The callback runs on a thread of its own, never the UI thread.
    fn start(&self, on_shortcut: OnShortcut) -> Result;
    /// Returns the commands whose shortcut another program holds.
    fn apply(&self, plan: Plan) -> Vec<String>;
    /// While a shortcut is being recorded, none of them run.
    fn pause(&self, paused: bool);
    fn launch_at_login(&self) -> bool;
    fn set_launch_at_login(&self, on: bool) -> Result;
    /// Makes this program answer `niwcast://` links, for this user only.
    fn register_links(&self) -> Result;
    /// Shows a picker and waits. `None` when it was cancelled.
    fn pick(&self, pick: Pick) -> Result<Option<PathBuf>>;
    fn reveal(&self, path: &std::path::Path) -> Result;
    /// Opens a page of Windows Settings: `privacy-microphone` or `privacy-webcam`.
    fn open_privacy(&self, page: &str) -> Result;
    /// Whether Windows lets desktop apps use it. `None` when it doesn't say.
    fn is_allowed(&self, _page: &str) -> Option<bool> {
        None
    }
    /// Running programs that also change keys, such as PowerToys.
    fn key_tools(&self) -> Vec<String> {
        vec![]
    }
    /// Asks Raycast to close, as its own window's close button does. Returns whether it is gone.
    fn quit_raycast(&self) -> Result<bool> {
        Err("This needs Windows.".into())
    }
    /// Whether the setup file put this copy here, so running a newer one replaces it.
    fn is_installed(&self) -> bool;
    /// Starts a setup file that then closes this program, replaces it and opens it again.
    fn run_setup(&self, path: &std::path::Path) -> Result;
    fn device_name(&self) -> String;
    /// OneDrive's folder, if there is one.
    fn cloud_folder(&self) -> Option<PathBuf>;
    fn raycast_is_running(&self) -> bool;
    fn stop(&self);
}

#[cfg(not(windows))]
pub struct Native;

#[cfg(not(windows))]
impl Native {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl System for Native {
    fn start(&self, _: OnShortcut) -> Result {
        Ok(())
    }
    fn apply(&self, _: Plan) -> Vec<String> {
        vec![]
    }
    fn pause(&self, _: bool) {}
    fn launch_at_login(&self) -> bool {
        false
    }
    fn set_launch_at_login(&self, _: bool) -> Result {
        Err("This needs Windows.".into())
    }
    fn register_links(&self) -> Result {
        Ok(())
    }
    fn pick(&self, _: Pick) -> Result<Option<PathBuf>> {
        Err("This needs Windows.".into())
    }
    fn reveal(&self, _: &std::path::Path) -> Result {
        Err("This needs Windows.".into())
    }
    fn open_privacy(&self, _: &str) -> Result {
        Err("This needs Windows.".into())
    }
    fn is_installed(&self) -> bool {
        false
    }
    fn run_setup(&self, _: &std::path::Path) -> Result {
        Err("This needs Windows.".into())
    }
    fn device_name(&self) -> String {
        "This PC".into()
    }
    fn cloud_folder(&self) -> Option<PathBuf> {
        None
    }
    fn raycast_is_running(&self) -> bool {
        false
    }
    fn stop(&self) {}
}
