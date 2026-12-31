//! What an app entry is, and which Start menu entries count as apps.
//! Deduplication, alternate names and subtitles follow Tinycast's
//! `Features/Launcher/Service/AppIndex.swift` and `Model/EntryNaming.swift` (AGPL-3.0).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppKind {
    #[default]
    Desktop,
    Store,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct App {
    /// Stable across restarts, so it can key usage counts and favourites.
    pub id: String,
    pub name: String,
    pub kind: AppKind,
    /// The program behind the entry, where Windows says.
    pub path: Option<String>,
    /// Set only when two apps share a name: the folder that tells them apart.
    pub subtitle: Option<String>,
    /// Other names to find it by, such as `winword` for Word.
    pub keywords: Vec<String>,
    /// The names it goes by elsewhere, such as `Calculator` for `Calculadora`. As good as the name itself.
    pub other_names: Vec<String>,
    /// Unix seconds, for an app with a Start menu shortcut.
    pub installed_at: Option<u64>,
    /// What the Windows shell opens. Not for display.
    pub shell_target: String,
}

pub(crate) fn fold(s: &str) -> String {
    s.trim().to_lowercase()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn stem_and_ext(path: &str) -> (String, String) {
    let name = file_name(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) => (stem.to_lowercase(), ext.to_lowercase()),
        None => (name.to_lowercase(), String::new()),
    }
}

/// Start menus also hold manuals, web links and uninstallers, which aren't apps.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn is_app(name: &str, target: Option<&str>, id: &str) -> bool {
    if name.trim().is_empty() {
        return false;
    }
    let is_web = |s: &str| {
        let s = s.to_ascii_lowercase();
        s.starts_with("http:") || s.starts_with("https:")
    };
    if is_web(id) || target.is_some_and(is_web) {
        return false;
    }
    let Some(target) = target.filter(|t| !t.is_empty()) else {
        let name = fold(name);
        return !["uninstall ", "desinstalar "].iter().any(|p| name.starts_with(p));
    };
    let (stem, ext) = stem_and_ext(target);
    const DOCUMENTS: &[&str] = &[
        "txt", "pdf", "htm", "html", "mht", "chm", "hlp", "rtf", "md", "doc", "docx", "ini", "log", "xml",
    ];
    if DOCUMENTS.contains(&ext.as_str()) {
        return false;
    }
    // Whole words only: `foo-uninst` and `Uninstall Foo` remove something, `UninstallTool` is an app.
    let removes = |word: &str| {
        ["uninstall", "uninst", "uninstaller"].contains(&word)
            || word.strip_prefix("unins").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let folder = target.rsplit(['\\', '/']).nth(1).unwrap_or("").to_lowercase();
    let name = fold(name);
    !(stem == "msiexec"
        || stem.split(|c: char| !c.is_alphanumeric()).any(removes)
        || removes(&folder)
        || ["uninstall", "desinstalar"].contains(&name.as_str()))
}

/// Some programs remove themselves, through a shortcut such as `foo.exe --uninstall`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn uninstalls(arguments: &str) -> bool {
    arguments.split_whitespace().any(|a| {
        ["uninstall", "uninst"].contains(&a.trim_matches(['-', '/', '"']).to_ascii_lowercase().as_str())
    })
}

/// Programs that come with Windows, whose English names people know from guides. By program or by Store name.
const ENGLISH: &[(&str, &str)] = &[
    ("charmap", "Character Map"), ("cleanmgr", "Disk Cleanup"), ("cmd", "Command Prompt"), ("control", "Control Panel"),
    ("dfrgui", "Defragment and Optimize Drives"), ("eventvwr", "Event Viewer"), ("explorer", "File Explorer"),
    ("magnify", "Magnifier"), ("msconfig", "System Configuration"), ("msinfo32", "System Information"), ("mspaint", "Paint"),
    ("mstsc", "Remote Desktop Connection"), ("narrator", "Narrator"), ("notepad", "Notepad"), ("osk", "On-Screen Keyboard"),
    ("perfmon", "Performance Monitor"), ("regedit", "Registry Editor"), ("resmon", "Resource Monitor"),
    ("snippingtool", "Snipping Tool"), ("taskmgr", "Task Manager"),
    // Store names that say little.
    ("immersivecontrolpanel", "Settings"), ("ScreenSketch", "Snipping Tool"), ("SecHealthUI", "Windows Security"),
    ("WindowsAlarms", "Clock"), ("WindowsStore", "Microsoft Store"), ("windowscommunicationsapps", "Mail and Calendar"),
    ("ZuneMusic", "Media Player"), ("ZuneVideo", "Movies & TV"),
];

/// The English name of an app Microsoft made, which has a translated one on a Windows in another language.
/// `Microsoft.WindowsCalculator_8wekyb3d8bbwe!App` holds it in its id. Tinycast reads it from the app's bundle.
fn english_name(app: &App) -> Option<String> {
    let known = |key: &str| ENGLISH.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, name)| name.to_string());
    if let Some(path) = &app.path {
        return if fold(path).contains(r"\windows\") { known(&stem_and_ext(path).0) } else { None };
    }
    let family = app.id.split(['_', '!']).next()?;
    if app.id.contains('\\') || !["microsoft.", "windows."].iter().any(|p| fold(family).starts_with(p)) {
        return None;
    }
    let name = family.rsplit('.').next()?;
    let mut words = String::new();
    let mut before = ' ';
    for c in name.chars() {
        if c.is_uppercase() && before.is_lowercase() {
            words.push(' ');
        }
        words.push(c);
        before = c;
    }
    let short = ["Microsoft ", "Windows "].iter().find_map(|p| words.strip_prefix(p)).unwrap_or(&words).to_owned();
    known(name).or(Some(short)).filter(|n| n.len() > 2)
}

/// Fills in keywords, drops repeats, tells namesakes apart and sorts.
pub(crate) fn finish(found: Vec<App>) -> Vec<App> {
    let mut ids = HashSet::new();
    let mut seen = HashSet::new();
    let mut apps: Vec<App> = Vec::new();
    for mut app in found {
        app.name = app.name.trim().to_owned();
        if !ids.insert(fold(&app.id)) {
            continue;
        }
        // The same program under the same name, once per Start menu folder.
        if let Some(path) = &app.path {
            if !seen.insert((fold(&app.name), fold(path))) {
                continue;
            }
            let (stem, ext) = stem_and_ext(path);
            let known = fold(&app.name) == stem || app.keywords.iter().any(|k| fold(k) == stem);
            if ext == "exe" && !known {
                app.keywords.push(stem);
            }
        }
        app.other_names.extend(english_name(&app).filter(|n| fold(n) != fold(&app.name)));
        apps.push(app);
    }
    let mut count: HashMap<String, usize> = HashMap::new();
    for app in &apps {
        *count.entry(fold(&app.name)).or_default() += 1;
    }
    for app in &mut apps {
        if count[&fold(&app.name)] > 1 {
            app.subtitle = match app.kind {
                AppKind::Store => Some("Microsoft Store".into()),
                AppKind::Desktop => app
                    .path
                    .as_deref()
                    .and_then(|p| p.rsplit_once(['\\', '/']))
                    .map(|(folder, _)| folder.to_owned()),
            };
        }
    }
    apps.sort_by_cached_key(|a| (fold(&a.name), fold(&a.id)));
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, path: Option<&str>) -> App {
        App {
            id: id.into(),
            name: name.into(),
            kind: AppKind::Desktop,
            path: path.map(Into::into),
            subtitle: None,
            shell_target: id.into(),
            ..App::default()
        }
    }

    #[test]
    fn keeps_apps_and_drops_the_rest() {
        assert!(is_app("Word", Some(r"C:\Office\WINWORD.EXE"), "w"));
        assert!(is_app("Uninstall Tool", Some(r"C:\UT\UninstallTool.exe"), "u"));
        assert!(is_app("Hades", Some("steam://rungameid/1145360"), "s"));
        assert!(is_app("Calculator", None, "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"));
        assert!(!is_app("Remove Foo", Some(r"C:\Foo\unins000.exe"), "f"));
        assert!(!is_app("Desinstalar Foo", None, "f"));
        assert!(!is_app("Uninstall Foo", Some(r"C:\Foo\foo-uninst.exe"), "f"));
        assert!(!is_app("Uninstall Foo", Some(r"C:\Foo\uninstall-foo.exe"), "f"));
        assert!(!is_app("Uninstall Foo", Some(r"C:\Foo\Uninstall Foo.exe"), "f"));
        assert!(!is_app("Uninstall Foo", Some(r"C:\Foo\Uninstall\Installer.exe"), "f"));
        assert!(!is_app("Uninstall", Some(r"C:\Foo\setup.exe"), "f"));
        assert!(is_app("Foo Installer", Some(r"C:\Foo\Installer.exe"), "f"));
        assert!(!is_app("Remove Foo", Some(r"C:\Windows\System32\msiexec.exe"), "f"));
        assert!(!is_app("Manual", Some(r"C:\Foo\manual.PDF"), "f"));
        assert!(!is_app("Foo website", None, "https://foo.example"));
        assert!(!is_app(" ", None, "x"));
        assert!(uninstalls("--profile x --Uninstall") && uninstalls("/uninstall"));
        assert!(!uninstalls("") && !uninstalls(r"--open C:\uninstall\notes.txt"));
    }

    #[test]
    fn translated_apps_keep_their_english_name() {
        let english = |id: &str, name: &str, path: Option<&str>| finish(vec![app(id, name, path)]).remove(0).other_names;
        let calculator = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
        assert_eq!(english(calculator, "Calculadora", None), ["Calculator"]);
        assert!(english(calculator, "Calculator", None).is_empty());
        assert_eq!(english("windows.immersivecontrolpanel_cw5n1h2txyewy!x", "Definições", None), ["Settings"]);
        assert_eq!(english("Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App", "Notas", None), ["Sticky Notes"]);
        assert_eq!(english("x", "Gestor de Tarefas", Some(r"C:\Windows\System32\Taskmgr.exe")), ["Task Manager"]);
        assert!(english("x", "Notas", Some(r"C:\Apps\notepad.exe")).is_empty());
        assert!(english("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", "WhatsApp", None).is_empty());
    }

    #[test]
    fn repeats_go_and_namesakes_get_a_folder() {
        let apps = finish(vec![
            app("2", "Terminal", Some(r"C:\B\term.exe")),
            app("1", "Terminal", Some(r"C:\A\term.exe")),
            app("3", "Terminal", Some(r"c:\a\TERM.exe")),
            app("4", "Editor", Some(r"C:\A\editor.exe")),
        ]);
        let ids: Vec<_> = apps.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["4", "1", "2"]);
        assert_eq!(apps[0].subtitle, None);
        assert!(apps[0].keywords.is_empty());
        assert_eq!(apps[1].subtitle.as_deref(), Some(r"C:\A"));
        assert_eq!(apps[1].keywords, ["term"]);
    }
}
