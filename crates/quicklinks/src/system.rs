//! What this needs from Windows, so that tests can stand in for it.
use niwcast_core::{DateWords, LocalTime};
use niwcast_feature::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A program that a quicklink can be opened with.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Program {
    pub name: String,
    pub path: String,
}

pub trait System: Send + Sync {
    fn home(&self) -> String;
    fn local_time(&self) -> LocalTime;
    /// How the person's region writes dates. None is American English.
    fn date_words(&self) -> Option<Arc<dyn DateWords>> {
        None
    }
    /// Slow the first time.
    fn programs(&self) -> Vec<Program>;
    fn exists(&self, path: &str) -> bool;
    /// `web` says the target is an http or https address. `program` is None for the default one.
    fn open(&self, target: &str, web: bool, program: Option<&str>, new_window: bool) -> Result;
    /// Shows it selected in File Explorer.
    fn reveal(&self, path: &str) -> Result;
    /// None when the person closed the window without choosing.
    fn choose_file(&self) -> Result<Option<PathBuf>>;
    fn choose_destination(&self, name: &str) -> Result<Option<PathBuf>>;
    /// The text selected in that window, which must be able to come to the front.
    fn selection(&self, window: isize) -> Option<String>;
}

/// Browsers that understand `--new-window`.
pub fn makes_new_window(program: &str) -> bool {
    const BROWSERS: [&str; 9] =
        ["chrome", "msedge", "firefox", "brave", "vivaldi", "opera", "chromium", "librewolf", "waterfox"];
    BROWSERS.contains(&stem(program).to_lowercase().as_str())
}

/// `C:\Apps\Code.exe` is `Code`.
pub fn stem(program: &str) -> String {
    let file = program.rsplit(['\\', '/']).next().unwrap_or(program);
    Path::new(file).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}
