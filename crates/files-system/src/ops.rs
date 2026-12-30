//! Everything that touches Windows goes through [`Ops`], so tests can use a stand-in that only takes notes.

use crate::system::Action;
use niwcast_feature::Result;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    /// 0 to 1.
    pub level: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWindow {
    pub handle: isize,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Removal {
    /// The program's own uninstaller, as the registry words it.
    Command(String),
    /// A Microsoft Store package's full name.
    Store(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installed {
    /// The registry key or package name. Stable.
    pub id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub folder: Option<String>,
    /// A file whose icon stands for the program.
    pub icon: Option<String>,
    pub bytes: Option<u64>,
    pub removal: Removal,
}

pub trait Ops: Send + Sync {
    /// Does it at once, with no question. Returns what to tell the person, if anything.
    fn system(&self, action: Action, target: isize) -> Result<Option<String>>;
    fn volume(&self) -> Result<Volume>;
    fn set_volume(&self, level: f32) -> Result;
    fn recycle_bin_items(&self) -> Result<u64>;
    /// The windows a person would call open, without Niwcast's own.
    fn open_windows(&self) -> Vec<OpenWindow>;
    /// Asks each window to close, as its X button does. Never forces one.
    fn close_windows(&self, windows: &[OpenWindow]);

    fn open(&self, path: &str) -> Result;
    fn reveal(&self, path: &str) -> Result;
    fn copy_file(&self, path: &str) -> Result;
    fn paste_into(&self, window: isize) -> Result;
    /// To the Recycle Bin, never deleted for good without Windows asking.
    fn recycle(&self, paths: &[String]) -> Result;
    fn icon(&self, path: &str, size: u32) -> Option<Vec<u8>>;
    fn thumbnail(&self, path: &str, size: u32) -> Option<Vec<u8>>;
    /// Online-only files, which reading would download.
    fn is_online_only(&self, path: &str) -> bool;
    fn choose_folder(&self, title: &str) -> Option<String>;

    fn installed(&self) -> Vec<Installed>;
    fn is_installed(&self, app: &Installed) -> bool;
    fn uninstall(&self, app: &Installed) -> Result;
    /// AppData and similar folders, where programs leave files.
    fn leftover_roots(&self) -> Vec<String>;
}
