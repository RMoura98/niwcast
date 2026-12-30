use super::*;
use crate::widgets::metrics::Counters;
use std::sync::Arc;

const NOT_HERE: &str = "This works on Windows only.";

pub fn counters(_cpu: bool, _memory: bool, _network: bool) -> Counters {
    Counters::default()
}
pub fn track() -> Option<Track> {
    None
}
pub fn artwork(_track: &Track) -> Option<(String, Vec<u8>)> {
    None
}
pub fn media(_command: MediaCommand, _track: &Track) -> Result<(), String> {
    Err(NOT_HERE.into())
}
pub fn uses_24h() -> bool {
    true
}
pub fn uses_fahrenheit() -> bool {
    false
}
pub fn browsers() -> Vec<(String, String)> {
    vec![]
}
pub fn open_in_browser(_id: &str, _url: &str) -> bool {
    false
}
pub fn open_in_app(_url: &str) -> bool {
    false
}
pub fn task_manager() -> Result<(), String> {
    Err(NOT_HERE.into())
}

pub struct Tray;
impl Tray {
    pub fn start(_handler: Arc<dyn TrayHandler>) -> Result<Self, String> {
        Ok(Self)
    }
    pub fn show(&self, _tip: Option<&str>, _minutes: Option<u32>) {}
}
