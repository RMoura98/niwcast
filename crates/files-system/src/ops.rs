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
    /// Returns whether it is muted now.
    fn toggle_mute(&self, microphone: bool) -> Result<bool>;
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
    /// Width and height of up to `limit` pages.
    fn pdf_pages(&self, path: &str, limit: u32) -> Option<Vec<(f32, f32)>>;
    /// A PNG, `width` pixels wide.
    fn pdf_page(&self, path: &str, page: u32, width: u32) -> Option<Vec<u8>>;
    /// Lets go of a file that was previewed.
    fn close_preview(&self);
    /// Follows the mouse until the button is let go. Only on the main thread. Returns whether it was dropped somewhere.
    fn drag(&self, path: &str) -> Result<bool>;
    /// Opens the Windows share sheet.
    fn share(&self, path: &str) -> Result;
    /// Where a box goes on the display with the cursor: centred, `down` (0 to 1) of the way.
    fn place(&self, down: f64, width: f64, height: f64) -> Option<(i32, i32)>;
    /// Shows one of Niwcast's own windows without giving it the keyboard, or hides it. False if there is none.
    fn show_window(&self, title: &str, at: Option<(i32, i32)>) -> bool;
    fn choose_folder(&self, title: &str) -> Option<String>;

    fn installed(&self) -> Vec<Installed>;
    fn is_installed(&self, app: &Installed) -> bool;
    fn uninstall(&self, app: &Installed) -> Result;
    /// AppData and similar folders, where programs leave files.
    fn leftover_roots(&self) -> Vec<String>;
}
