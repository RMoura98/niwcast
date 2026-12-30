//! Stands in for Windows on other systems, so the crate builds and tests there.
use super::{Insert, Target, TextError, Typed};

pub fn front() -> Option<Target> {
    None
}
pub fn describe(_: isize) -> Option<Target> {
    None
}
pub fn clipboard_text() -> Option<String> {
    None
}
pub fn caret_context(_: &Target) -> Option<(String, String)> {
    None
}
pub fn read_selection(_: &Target, _: bool) -> Result<Option<String>, TextError> {
    Err(TextError::Unsupported)
}
pub fn insert(_: &Target, _: &Insert, typed: Option<&Typed>) -> Result<(), TextError> {
    let _ = typed.map(|t| (t.keyword, t.length, (t.still_wanted)()));
    Err(TextError::Unsupported)
}
