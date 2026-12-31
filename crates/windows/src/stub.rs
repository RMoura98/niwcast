//! Stand-ins so the workspace checks on other systems. Nothing here works.
#![allow(dead_code)]
const NO: &str = "only available on Windows";

pub mod apps {
    use crate::App;
    pub fn scan(_: &[String]) -> Vec<App> {
        vec![]
    }
    pub fn icon_png(_: &App, _: u32) -> Option<Vec<u8>> {
        None
    }
    pub fn file_png(_: &str, _: u32) -> Option<Vec<u8>> {
        None
    }
    pub fn launch(_: &App, _: bool) -> Result<(), String> {
        Err(super::NO.into())
    }
    pub fn open(_: &str) -> Result<(), String> {
        Err(super::NO.into())
    }
}
pub mod clip {
    pub enum Payload {
        Text(String),
        File(String),
        Png(Vec<u8>),
    }
    pub enum Content {
        Text(String),
        Files(Vec<String>),
        Image { png: Vec<u8>, size: (u32, u32) },
    }
    pub struct Read {
        pub content: Content,
        pub source: Option<String>,
    }
    pub fn change_number() -> u32 {
        0
    }
    pub fn read(_: &[String]) -> Option<Read> {
        None
    }
    pub fn write(_: &Payload, _: bool) -> Result<(), String> {
        Err(super::NO.into())
    }
}
pub mod drag {
    pub fn drag_out(_: &crate::Dragged) -> Result<bool, String> {
        Err(super::NO.into())
    }
}
pub mod programs {
    use crate::OpenWindow;
    pub fn open_windows() -> Vec<OpenWindow> {
        vec![]
    }
    pub fn owner(_: isize) -> Option<OpenWindow> {
        None
    }
    pub fn description(_: &str) -> Option<String> {
        None
    }
    pub fn bring_forward(_: &OpenWindow) -> Result<(), String> {
        Err(super::NO.into())
    }
    pub fn minimize(_: &OpenWindow) -> Result<(), String> {
        Err(super::NO.into())
    }
    pub fn close(_: &[OpenWindow]) -> Result<(), String> {
        Err(super::NO.into())
    }
    pub fn end(_: &[OpenWindow]) -> Result<(), String> {
        Err(super::NO.into())
    }
    pub fn close_and_wait(_: &[OpenWindow], _: std::time::Duration) -> Result<bool, String> {
        Err(super::NO.into())
    }
}
pub mod ocr {
    pub fn read(_: &[u8], _: bool) -> Result<String, String> {
        Err(super::NO.into())
    }
}
pub mod system {
    pub fn build() -> u32 {
        0
    }
    pub fn has_battery() -> bool {
        false
    }
    pub fn idle_ms() -> u32 {
        0
    }
}
pub mod secret {
    pub fn protect(_: &[u8]) -> Result<Vec<u8>, String> {
        Err(super::NO.into())
    }
    pub fn unprotect(_: &[u8]) -> Result<Vec<u8>, String> {
        Err(super::NO.into())
    }
}
pub mod watch {
    pub struct Watch;
    impl Watch {
        pub fn start(_: impl Fn() + Send + 'static) -> Result<Self, String> {
            Err(super::NO.into())
        }
    }
}
pub mod paste {
    pub fn round_corners(_: isize) {}
    pub fn never_animate(_: isize) {}
    pub fn see_through(_: isize, _: u8) {}
    pub fn cloak(_: isize, _: bool) {}
    pub fn animations_on() -> bool {
        true
    }
    pub fn next_frame() {}
    pub fn set_large_icon(_: isize) {}
    pub fn focused_window() -> isize {
        0
    }
    pub fn paste_into(_: isize) -> Result<(), String> {
        Err(super::NO.into())
    }
}
pub mod layout {
    pub fn all() -> Vec<(String, String)> {
        vec![]
    }
    pub fn switch(_: &str) {}
    pub fn restore() {}
}
pub mod snap {
    pub fn add(_: isize, _: Box<dyn Fn(bool)>) {}
    pub fn place(_: isize, _: i32, _: i32, _: i32) {}
}
