//! Reading and inserting text in other programs. The rules for refusing, checking and putting the clipboard back
//! follow Tinycast (AGPL-3.0): Tinycast/Features/TextInjection/TextInjector.swift. The Windows calls are new.
use serde::Serialize;
use std::{
    fmt,
    sync::{Mutex, RwLock},
};

#[cfg(not(windows))]
#[path = "stub.rs"]
mod sys;
#[cfg(windows)]
use crate::win::deliver as sys;

/// Longer text, and text with line breaks or tabs, is pasted. Typing it could press Enter or leave the field.
pub(crate) const TYPED_LIMIT: usize = 100;

/// A window text can be read from or inserted into.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub window: isize,
    pub process_id: u32,
    /// Such as `notepad.exe`.
    pub program: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Insert {
    pub text: String,
    /// Leaves the caret this many characters before the end.
    pub caret_from_end: Option<usize>,
}

impl Insert {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), caret_from_end: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TextError {
    Closed,
    FocusMoved,
    PasswordField,
    Elevated,
    ClipboardBusy,
    /// The person kept typing, or the text before the caret is no longer the keyword.
    Cancelled,
    Failed(String),
    Unsupported,
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Closed => "That window has closed.",
            Self::FocusMoved => "Couldn't switch back to the window you were in.",
            Self::PasswordField => "Niwcast doesn't read or type in password fields.",
            Self::Elevated => "That program is running as administrator, so Windows doesn't let Niwcast read or type in it.",
            Self::ClipboardBusy => "Another program is using the clipboard. Try again.",
            Self::Cancelled => "Cancelled, because the text changed.",
            Self::Failed(why) => return write!(f, "Windows reported a problem: {why}"),
            Self::Unsupported => "This only works on Windows.",
        })
    }
}

impl std::error::Error for TextError {}

impl From<TextError> for String {
    fn from(e: TextError) -> Self {
        e.to_string()
    }
}

/// How the app's clipboard history takes part. Without it everything works, except that text
/// copied to read a selection shows up in the history, and `{clipboard offset=1}` is empty.
pub struct ClipboardLink {
    /// `true` before the clipboard is borrowed and `false` once it is back. Pause the history in between.
    pub borrowing: Box<dyn Fn(bool) + Send + Sync>,
    /// Up to this many copied texts, newest first.
    pub recent: Box<dyn Fn(usize) -> Vec<String> + Send + Sync>,
}

static LINK: RwLock<Option<ClipboardLink>> = RwLock::new(None);

/// Called once by the app at start.
pub fn connect_clipboard(link: ClipboardLink) {
    *LINK.write().unwrap_or_else(|e| e.into_inner()) = Some(link);
}

/// Texts on the clipboard, newest first.
pub(crate) fn clipboard_texts(count: usize) -> Vec<String> {
    let linked = LINK.read().unwrap_or_else(|e| e.into_inner()).as_ref().map(|l| (l.recent)(count)).unwrap_or_default();
    // What is there now wins: the history may be paused, or may have skipped it.
    let mut texts: Vec<String> = sys::clipboard_text().into_iter().collect();
    let current = texts.first().cloned();
    texts.extend(linked.into_iter().skip_while(|t| Some(t) == current.as_ref()));
    texts.truncate(count);
    texts
}

/// Tells the history that the clipboard is borrowed, for as long as it lives.
pub(crate) struct Borrowing;

impl Borrowing {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self::tell(true);
        Self
    }
    fn tell(borrowed: bool) {
        if let Some(link) = &*LINK.read().unwrap_or_else(|e| e.into_inner()) {
            (link.borrowing)(borrowed);
        }
    }
}

impl Drop for Borrowing {
    fn drop(&mut self) {
        Self::tell(false);
    }
}

/// A keyword that was just typed, to be replaced.
pub(crate) struct Typed<'a> {
    pub keyword: &'a str,
    pub length: usize,
    /// Asked right before the keys are sent.
    pub still_wanted: &'a (dyn Fn() -> bool + Sync),
}

/// One delivery at a time in the whole app: two would mix their keys and their clipboards.
static QUEUE: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default)]
pub struct TextBridge;

impl TextBridge {
    pub fn new() -> Self {
        Self
    }

    /// The program in front now. None if that is Niwcast itself.
    pub fn target(&self) -> Option<Target> {
        sys::front()
    }

    pub fn target_from(&self, window: isize) -> Option<Target> {
        sys::describe(window)
    }

    /// The selected text, or None if nothing is selected. Blocks.
    pub fn read_selection(&self, target: &Target, allow_copy: bool) -> Result<Option<String>, TextError> {
        let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let text = sys::read_selection(target, allow_copy)?;
        Ok(text.map(|t| t.replace("\r\n", "\n").replace('\r', "\n")).filter(|t| !t.is_empty()))
    }

    /// Up to 512 characters on each side of the caret or selection. None when the program doesn't say, is no longer
    /// in front, or the field is a password. Never uses the clipboard or changes which window is in front. Blocks.
    pub fn caret_context(&self, target: &Target) -> Option<(String, String)> {
        sys::caret_context(target)
    }

    /// Puts text at the caret, over the selection if there is one. Blocks.
    pub fn insert(&self, target: &Target, text: &Insert) -> Result<(), TextError> {
        self.deliver(target, text, None)
    }

    pub(crate) fn deliver(&self, target: &Target, insert: &Insert, typed: Option<&Typed>) -> Result<(), TextError> {
        let _turn = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
        let insert = Insert { text: insert.text.replace("\r\n", "\n"), ..*insert };
        if insert.text.is_empty() && typed.is_none() {
            return Ok(());
        }
        sys::insert(target, &insert, typed)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn can_be_typed(text: &str) -> bool {
    text.chars().count() <= TYPED_LIMIT && !text.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_or_pasted() {
        assert!(can_be_typed("olá 👋") && can_be_typed(&"a".repeat(100)));
        assert!(!can_be_typed(&"a".repeat(101)) && !can_be_typed("a\nb") && !can_be_typed("a\tb"));
    }
}
