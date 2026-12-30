//! What comes from Windows. The stubs let the crate build and test elsewhere.
use serde::Serialize;

pub mod icon;

#[cfg(windows)]
mod win;
#[cfg(windows)]
pub use win::*;
#[cfg(not(windows))]
mod stub;
#[cfg(not(windows))]
pub use stub::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Seconds, when this was read. The page moves it along by itself.
    pub position: f64,
    pub duration: f64,
    pub rate: f64,
    pub can_toggle: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaCommand {
    Toggle,
    Next,
    Previous,
}

pub enum MenuItem {
    Line,
    /// Grey text.
    Heading(String),
    Pick { id: String, label: String, checked: bool },
}

/// Called on the icon's own thread.
pub trait TrayHandler: Send + Sync {
    fn menu(&self) -> Vec<MenuItem>;
    fn pick(&self, id: &str);
}
