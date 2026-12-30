//! What this feature needs from Windows, so that everything else runs in tests anywhere.
use niwcast_feature::Result;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Open {
    pub handle: isize,
    pub process: u32,
    /// The app's name, such as `File Explorer`.
    pub app: String,
    /// What tells apps apart, and what `icon` takes: a program's path or a Store app's address.
    pub key: String,
    pub title: String,
    pub minimized: bool,
}

/// Errors say why, as the end of a sentence: `it may be running as administrator`.
pub trait Desk: Send + Sync {
    /// The windows Alt+Tab would show on every desktop, front to back, without Niwcast's own.
    fn windows(&self) -> Vec<Open>;
    /// Whether it is still there. Windows gives old handles to new windows, so the program is compared too.
    fn is_open(&self, window: &Open) -> bool;
    /// Restores it if needed and brings it to the front.
    fn switch_to(&self, window: &Open) -> Result;
    fn minimize(&self, window: &Open) -> Result;
    /// Asks it to close, as its own Close button does. It may ask about unsaved work first.
    fn close(&self, window: &Open) -> Result;
    /// The name of the app a window belongs to.
    fn app_of(&self, window: isize) -> Option<String>;
    /// PNG bytes.
    fn icon(&self, key: &str) -> Option<Vec<u8>>;
    /// One bit for each modifier key that is down: Ctrl, Alt, Shift, Windows.
    fn held(&self) -> u8;
}

#[cfg(not(windows))]
pub struct Nowhere;
#[cfg(not(windows))]
impl Desk for Nowhere {
    fn windows(&self) -> Vec<Open> {
        vec![]
    }
    fn is_open(&self, _: &Open) -> bool {
        false
    }
    fn switch_to(&self, _: &Open) -> Result {
        Err("this only works on Windows".into())
    }
    fn minimize(&self, _: &Open) -> Result {
        Err("this only works on Windows".into())
    }
    fn close(&self, _: &Open) -> Result {
        Err("this only works on Windows".into())
    }
    fn app_of(&self, _: isize) -> Option<String> {
        None
    }
    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn held(&self) -> u8 {
        0
    }
}
