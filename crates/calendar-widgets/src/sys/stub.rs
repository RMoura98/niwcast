use super::*;
use crate::widgets::metrics::Counters;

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
pub fn player_icon() -> Option<Vec<u8>> {
    None
}
pub fn open_player() -> Result<(), String> {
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
