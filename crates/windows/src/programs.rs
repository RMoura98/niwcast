//! Open windows, and which app each belongs to. What counts as running, and quitting before starting again, follow
//! Tinycast's `Features/Launcher/Service/{RunningAppsMonitor,AppLauncher}.swift` (AGPL-3.0). There an app runs until
//! its process ends. Here it runs while it has a window, since Windows programs quit by closing it.

use crate::{App, AppKind};

/// A window the taskbar would show, and the program behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWindow {
    pub window: isize,
    pub process: u32,
    pub path: String,
    /// Only for programs from the Store, in the form of a Store app's `id`.
    pub app_id: Option<String>,
}

impl OpenWindow {
    pub fn belongs_to(&self, app: &App) -> bool {
        match app.kind {
            AppKind::Store => self.app_id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case(&app.id)),
            AppKind::Desktop => app.path.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(&self.path)),
        }
    }

    /// Explorer also draws the desktop and the taskbar, so its process must not be ended.
    pub fn is_explorer(&self) -> bool {
        let name = self.path.rsplit('\\').next().unwrap_or_default();
        name.eq_ignore_ascii_case("explorer.exe")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(kind: AppKind, id: &str, path: Option<&str>) -> App {
        App {
            id: id.into(),
            name: "Notes".into(),
            kind,
            path: path.map(String::from),
            subtitle: None,
            keywords: vec![],
            shell_target: String::new(),
        }
    }

    #[test]
    fn windows_find_their_app() {
        let window = |path: &str, id: Option<&str>| OpenWindow {
            window: 1,
            process: 2,
            path: path.into(),
            app_id: id.map(String::from),
        };
        let desktop = app(AppKind::Desktop, "Notes.lnk", Some(r"C:\Apps\Notes.exe"));
        assert!(window(r"c:\apps\notes.EXE", None).belongs_to(&desktop));
        assert!(!window(r"C:\Other\Notes.exe", None).belongs_to(&desktop));
        assert!(!window("", None).belongs_to(&app(AppKind::Desktop, "x", None)));
        let store = app(AppKind::Store, "A.Notes_1x!App", None);
        assert!(window(r"C:\Program Files\WindowsApps\n.exe", Some("A.Notes_1x!App")).belongs_to(&store));
        assert!(!window(r"C:\Program Files\WindowsApps\n.exe", None).belongs_to(&store));
        assert!(window(r"C:\Windows\Explorer.EXE", None).is_explorer() && !window(r"C:\a\xexplorer.exe", None).is_explorer());
    }
}
