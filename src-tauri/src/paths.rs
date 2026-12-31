//! Where Niwcast keeps its files. Setting `NIWCAST_DATA` to a folder keeps everything there instead,
//! so a test run never touches the person's own settings or clipboard history.
use std::path::PathBuf;
use tauri::{AppHandle, Manager};

fn test_folder() -> Option<PathBuf> {
    std::env::var_os("NIWCAST_DATA").filter(|p| !p.is_empty()).map(PathBuf::from)
}

pub fn is_test() -> bool {
    test_folder().is_some()
}

/// Only these apps are found when a test folder names them in `apps.txt`, one a line. Pictures of a test run
/// then show nothing about whose PC it is.
pub fn sample_apps() -> Option<Vec<String>> {
    let names = std::fs::read_to_string(test_folder()?.join("apps.txt")).ok()?;
    Some(names.trim_start_matches('\u{feff}').lines().map(|l| l.trim().to_lowercase()).collect())
}

/// Stays on this PC: history, usage and downloaded data.
pub fn data(app: &AppHandle) -> PathBuf {
    test_folder().unwrap_or_else(|| app.path().app_local_data_dir().unwrap_or_default())
}

/// What the person sets: settings.json and quicklinks.json.
pub fn config(app: &AppHandle) -> PathBuf {
    test_folder().unwrap_or_else(|| app.path().app_config_dir().unwrap_or_default())
}

pub fn logs(app: &AppHandle) -> PathBuf {
    test_folder().map(|p| p.join("logs")).unwrap_or_else(|| app.path().app_log_dir().unwrap_or_default())
}
