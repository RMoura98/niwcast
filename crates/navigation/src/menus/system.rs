//! What this needs from Windows, so that tests can stand in for it.
use super::menu::{Item, Node};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Front {
    pub name: String,
    /// The program's file name, such as `notepad.exe`, if Windows says.
    pub file: String,
    /// What `icon` takes: a program's path or a Store app's address.
    pub key: String,
    pub own: bool,
}

/// Why nothing could be read or pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoMenu,
    /// It runs as administrator, so Windows keeps other programs out.
    Elevated,
    /// Another window of the app, such as a question, has to be answered first.
    Busy,
    NotResponding,
    Closed,
    /// The entry is gone or turned off now.
    Changed,
    /// Windows didn't let the app come to the front.
    NotInFront,
}

pub trait System: Send + Sync {
    /// None for no window, the desktop and the taskbar.
    fn front(&self, window: isize) -> Option<Front>;
    /// The menus as they are now, without opening one. Takes up to about a second and a half.
    fn read(&self, window: isize) -> Result<Vec<Node>, Trouble>;
    /// Brings the window forward, finds the entry again and presses it.
    fn press(&self, window: isize, item: &Item) -> Result<(), Trouble>;
    fn icon(&self, key: &str) -> Option<Vec<u8>>;
}

#[cfg(not(windows))]
pub struct Nowhere;
#[cfg(not(windows))]
impl System for Nowhere {
    fn front(&self, _: isize) -> Option<Front> {
        None
    }
    fn read(&self, _: isize) -> Result<Vec<Node>, Trouble> {
        Err(Trouble::NoMenu)
    }
    fn press(&self, _: isize, _: &Item) -> Result<(), Trouble> {
        Err(Trouble::NoMenu)
    }
    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}
