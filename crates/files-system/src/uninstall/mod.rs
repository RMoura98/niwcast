//! Uninstalling: reading an uninstall command, and which folders a removed program left behind.
//! The name rules follow Tinycast's `Tinycast/Features/Uninstall/Model/{UninstallRules,UninstallTarget}.swift`
//! (AGPL-3.0). On Windows the program's own uninstaller removes it, so only leftovers are moved here,
//! and only to the Recycle Bin.

use crate::files::policy::{contains, join, same};
use crate::files::query::fold;
use crate::ops::{Installed, Removal};
use serde::Serialize;
use std::path::{Path, MAIN_SEPARATOR as SEP};

/// Three, so a three-letter program still matches. The other rules carry the safety.
const MIN_NAME: usize = 3;

/// Folders that belong to Windows, to a vendor or to many programs. A program with such a name claims nothing.
const RESERVED: &[&str] = &[
    "adobe", "amd", "apple", "apple computer", "application data", "apps", "cache", "caches", "common", "common files",
    "comms", "connecteddevicesplatform", "crashdumps", "d3dscache", "data", "desktop", "documents", "fontcache", "fonts",
    "google", "history", "intel", "local", "locallow", "logs", "microsoft", "microsoft help", "mozilla", "npm", "nvidia",
    "nvidia corporation", "oracle", "package cache", "packages", "peerdistrepub", "placeholdertilelogofolder", "programs",
    "publishers", "python", "roaming", "settings", "sun", "temp", "templates", "temporary internet files", "tools", "update",
    "updates", "user data", "virtualstore", "windows",
];

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Leftover {
    pub path: String,
    pub name: String,
    pub folder: String,
}

/// The entry in Windows' list of programs that removes an app of the Start menu. `target` is what starts the app and
/// `path` its program. Unsure means none: the question names what it found, but a near miss is easily overlooked.
pub fn behind<'a>(target: &str, path: Option<&str>, name: &str, all: &'a [Installed]) -> Option<&'a Installed> {
    let is_store = |a: &Installed| matches!(a.removal, crate::ops::Removal::Store(_));
    if target.contains('!') {
        if let Some(app) = all.iter().find(|a| is_store(a) && a.icon.as_deref().is_some_and(|i| same(i, target))) {
            return Some(app);
        }
    }
    let programs = || all.iter().filter(|a| !is_store(a));
    let named: Vec<_> = programs().filter(|a| fold(&a.name) == fold(name) || short_name(&a.name) == short_name(name)).collect();
    let inside = |folder: &str| path.is_some_and(|p| p.len() > folder.len() && p.as_bytes()[folder.len()] == b'\\' && p.is_char_boundary(folder.len()) && same(&p[..folder.len()], folder));
    // `C:\Program Files` as somebody's folder would claim every program.
    let near: Vec<_> = programs().filter(|a| a.folder.as_deref().is_some_and(|f| f.matches('\\').count() >= 2 && inside(f))).collect();
    let icon = || programs().filter(|a| path.is_some_and(|p| a.icon.as_deref().is_some_and(|i| same(i, p)))).collect::<Vec<_>>();
    let only = |list: &[&'a Installed]| if let [one] = list { Some(*one) } else { None };
    let both: Vec<_> = near.iter().copied().filter(|a| named.iter().any(|n| n.id == a.id)).collect();
    only(&both).or_else(|| only(&named)).or_else(|| only(&near)).or_else(|| only(&icon()))
}

struct Names {
    /// Good enough to claim a folder directly inside AppData.
    own: Vec<String>,
    publisher: Option<String>,
    /// Good enough only inside the publisher's folder, such as `Chrome` in `Google`.
    inside_publisher: Vec<String>,
}

/// `7-Zip 23.01 (x64)` is `7-zip`.
fn short_name(name: &str) -> String {
    let name = fold(name);
    let cut = name.find(['(', '[']).map_or(name.as_str(), |i| &name[..i]);
    let mut words: Vec<&str> = cut.split_whitespace().collect();
    while words.len() > 1 {
        let last = words[words.len() - 1];
        let version = last.trim_start_matches('v');
        let is_version = version.contains('.') && version.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        if is_version || matches!(last, "version" | "x64" | "x86" | "64-bit" | "32-bit" | "-") {
            words.pop();
        } else {
            break;
        }
    }
    words.join(" ")
}

fn vendor(publisher: &str) -> String {
    let folded = fold(publisher).replace([',', '.'], " ");
    let mut words: Vec<&str> = folded.split_whitespace().collect();
    while words.len() > 1
        && ["inc", "llc", "ltd", "corp", "corporation", "gmbh", "co", "limited", "ab", "bv", "sa", "srl", "foundation"]
            .contains(&words[words.len() - 1])
    {
        words.pop();
    }
    words.join(" ")
}

fn names(app: &Installed, others: &[Installed]) -> Names {
    let taken: Vec<String> =
        others.iter().filter(|o| o.id != app.id).flat_map(|o| [fold(&o.name), short_name(&o.name)]).collect();
    let usable = |n: &String| n.chars().count() >= MIN_NAME && !taken.contains(n);
    let publisher = Some(vendor(&app.publisher)).filter(|p| p.chars().count() >= MIN_NAME);
    let all = [fold(&app.name), short_name(&app.name)];
    // A folder with the publisher's name may hold its other programs' files too.
    let shares_publisher = |n: &String| {
        publisher.as_ref() == Some(n) && others.iter().any(|o| o.id != app.id && vendor(&o.publisher) == *n)
    };
    let own: Vec<String> = all
        .iter()
        .filter(|n| usable(n) && !RESERVED.contains(&n.as_str()) && !shares_publisher(n))
        .cloned()
        .collect();
    let mut inside: Vec<String> = all.iter().filter(|n| usable(n)).cloned().collect();
    if let Some(p) = &publisher {
        let stripped = all.iter().filter_map(|n| n.strip_prefix(p.as_str())?.strip_prefix(' '));
        inside.extend(stripped.map(str::to_owned).filter(usable));
    }
    Names { own, publisher, inside_publisher: inside }
}

/// Exact names only: `Foo` never claims `Foo Bar`. Looks one level deep, or two inside the publisher's folder.
pub fn leftovers(app: &Installed, others: &[Installed], roots: &[String]) -> Vec<Leftover> {
    let names = names(app, others);
    let mut found: Vec<Leftover> = vec![];
    let mut add = |folder: &str, name: &str| {
        let path = join(folder, name);
        // Never another program's home, wherever it chose to live.
        let shared = others.iter().filter(|o| o.id != app.id).filter_map(|o| o.folder.as_deref());
        if !shared.into_iter().any(|f| crate::files::policy::contains(&path, f)) && !found.iter().any(|l| same(&l.path, &path)) {
            found.push(Leftover { path, name: name.into(), folder: folder.into() });
        }
    };
    for root in roots {
        for child in folders(root) {
            let folded = fold(&child);
            if names.own.contains(&folded) {
                add(root, &child);
            } else if names.publisher.as_ref() == Some(&folded) {
                let vendor = join(root, &child);
                for inner in folders(&vendor).into_iter().filter(|n| names.inside_publisher.contains(&fold(n))) {
                    add(&vendor, &inner);
                }
            }
        }
    }
    if let Some((parent, name)) = app.folder.as_deref().filter(|f| Path::new(f).is_dir()).and_then(split) {
        if names.own.contains(&fold(name)) {
            add(parent, name);
        }
    }
    found
}

fn split(path: &str) -> Option<(&str, &str)> {
    let (parent, name) = path.trim_end_matches(['\\', '/']).rsplit_once(std::path::MAIN_SEPARATOR)?;
    // Not directly in the root of a drive.
    (parent.contains(std::path::MAIN_SEPARATOR) && !name.is_empty()).then_some((parent, name))
}

/// Links are left out: what they point at belongs to something else.
fn folders(path: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

/// Bytes, and whether counting stopped early.
pub fn size(path: &str) -> (u64, bool) {
    let mut left = 200_000;
    let mut bytes = 0;
    let mut todo = vec![std::path::PathBuf::from(path)];
    while let Some(folder) = todo.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            left -= 1;
            if left == 0 {
                return (bytes, true);
            }
            match entry.file_type() {
                Ok(t) if t.is_dir() => todo.push(entry.path()),
                Ok(t) if t.is_file() => bytes += entry.metadata().map_or(0, |m| m.len()),
                _ => {}
            }
        }
    }
    (bytes, false)
}

/// Splits an uninstall command into program and arguments. Many programs forget the quotes around a path
/// with spaces, so those are tried the way Windows does, against the files that exist.
pub fn split_command(text: &str, exists: impl Fn(&str) -> bool) -> Option<(String, String)> {
    let text = text.trim();
    let (program, args) = if let Some(rest) = text.strip_prefix('"') {
        let (program, args) = rest.split_once('"')?;
        (program.to_owned(), args.trim().to_owned())
    } else {
        let spaces = text.match_indices(' ').map(|(i, _)| i).chain([text.len()]);
        let real = spaces.map(|i| (&text[..i], &text[i..])).find(|(p, _)| exists(p));
        let (program, args) = real.unwrap_or_else(|| text.split_at(text.find(' ').unwrap_or(text.len())));
        (program.to_owned(), args.trim().to_owned())
    };
    if program.is_empty() {
        return None;
    }
    let file = program.rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
    // `/I` opens the installer to change the program. `/X` removes it.
    let args = if file == "msiexec" || file == "msiexec.exe" {
        args.replacen("/I", "/X", 1).replacen("/i", "/X", 1)
    } else {
        args
    };
    Some((program, args))
}

/// Which entry removes an app the launcher found, by its launcher id, name and program. Nothing when that isn't
/// clear, so the person picks from the list rather than being asked about another program.
pub fn find<'a>(all: &'a [Installed], id: &str, name: &str, program: Option<&str>) -> Option<&'a Installed> {
    fn only<'a>(all: &'a [Installed], fits: impl Fn(&Installed) -> bool) -> Option<&'a Installed> {
        let mut found = all.iter().filter(|a| fits(a));
        found.next().filter(|_| found.next().is_none())
    }
    // A Store app is `Name_publisher!App` in the launcher, and its package is `Name_1.2.3.4_x64__publisher`.
    if let Some((name, publisher)) = id.split_once('!').and_then(|(family, _)| family.rsplit_once('_')) {
        return only(all, |a| match &a.removal {
            Removal::Store(full) => {
                full.split('_').next().is_some_and(|n| same(n, name)) && full.rsplit('_').next().is_some_and(|p| same(p, publisher))
            }
            Removal::Command(_) => false,
        });
    }
    let command = |a: &Installed| matches!(a.removal, Removal::Command(_));
    if let Some(program) = program.filter(|p| !p.is_empty()) {
        // Something like `C:\Program Files` says nothing about which program is meant.
        let holds = |a: &Installed| {
            a.folder.as_deref().is_some_and(|f| f.trim_end_matches(SEP).split(SEP).count() > 2 && contains(f, program))
        };
        let deepest = all.iter().filter(|a| command(a) && holds(a)).filter_map(|a| a.folder.as_deref()).map(|f| f.trim_end_matches(SEP).len()).max();
        let inside = |a: &Installed| {
            command(a) && holds(a) && a.folder.as_deref().map(|f| f.trim_end_matches(SEP).len()) == deepest
        };
        let shown = |a: &Installed| command(a) && a.icon.as_deref().is_some_and(|i| same(i, program));
        if let Some(found) = only(all, inside).or_else(|| only(all, shown)) {
            return Some(found);
        }
    }
    only(all, |a| command(a) && fold(&a.name) == fold(name)).or_else(|| only(all, |a| command(a) && short_name(&a.name) == short_name(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, publisher: &str) -> Installed {
        Installed {
            id: name.into(),
            name: name.into(),
            publisher: publisher.into(),
            version: String::new(),
            folder: None,
            icon: None,
            bytes: None,
            removal: Removal::Command("x".into()),
        }
    }

    #[test]
    fn finds_what_removes_an_app() {
        let path = |p: &str| p.replace('/', &SEP.to_string());
        let folder = |name: &str, f: &str| Installed { folder: Some(path(f)), ..app(name, "") };
        let package = |full: &str| Installed { removal: Removal::Store(full.into()), ..app("Notes", "") };
        let all = [
            folder("Suite", "C:/Program Files/Suite/"),
            folder("Suite Draw", "C:/Program Files/Suite/Draw"),
            folder("Careless", "C:/Program Files"),
            Installed { icon: Some(path("C:/Tools/zed.exe")), ..app("Zed Editor", "") },
            app("7-Zip 24.01 (x64)", ""),
            app("Twice 1.0", ""),
            app("Twice 2.0", ""),
            package("A.Notes_1.2.0.0_x64__8wek"),
            package("B.Notes_1.2.0.0_x64__8wek"),
        ];
        let find = |id: &str, name: &str, program: &str| find(&all, id, name, Some(&path(program))).map(|a| a.id.as_str());
        assert_eq!(find("", "Anything", "C:/Program Files/Suite/bin/a.exe"), Some("Suite"));
        assert_eq!(find("", "Anything", "c:/program files/suite/draw/d.exe"), Some("Suite Draw"));
        assert_eq!(find("", "Other", "C:/Program Files/Other/o.exe"), None);
        assert_eq!(find("", "Zed", "C:/Tools/zed.exe"), Some("Zed Editor"));
        assert_eq!(find("", "7-Zip", ""), Some("7-Zip 24.01 (x64)"));
        assert_eq!(find("", "Twice", ""), None);
        assert_eq!(find("", "Notes", ""), None, "a Store app is found by its id only");
        let store = super::find(&all, "B.Notes_8wek!App", "Notes", None).map(|a| &a.removal);
        assert_eq!(store, Some(&Removal::Store("B.Notes_1.2.0.0_x64__8wek".into())));
        assert!(super::find(&all, "C.Notes_8wek!App", "Notes", None).is_none());
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("7-Zip 23.01 (x64)"), "7-zip");
        assert_eq!(short_name("Python 3.12.1 (64-bit)"), "python");
        assert_eq!(short_name("Paint 3D"), "paint 3d");
        assert_eq!(vendor("Google LLC"), "google");
        assert_eq!(vendor("Foo Co., Ltd."), "foo");
    }

    #[test]
    fn only_its_own_folders() {
        let root = crate::testing::temp_dir("leftovers");
        for f in ["Google/Chrome", "Google/Drive", "Foo", "Foo Bar", "FOO/x", "Microsoft/Foo", "Zed", "ab", "Temp"] {
            std::fs::create_dir_all(root.join(f)).unwrap();
        }
        let root = root.to_str().unwrap().to_owned();
        let find = |a: &Installed, others: &[Installed]| {
            let l = leftovers(a, others, std::slice::from_ref(&root));
            l.into_iter().map(|l| l.path[root.len() + 1..].replace('\\', "/")).collect::<Vec<_>>()
        };
        let chrome = app("Google Chrome", "Google LLC");
        assert_eq!(find(&chrome, &[]), ["Google/Chrome"]);
        let mut foo = find(&app("Foo 1.2", "Foo Inc."), &[]);
        foo.dedup_by_key(|p| p.to_lowercase());
        assert_eq!(foo, if cfg!(windows) { vec!["Foo"] } else { vec!["FOO"] });
        // Another program answers to the same name.
        assert!(find(&app("Zed", "Z"), &[Installed { id: "other".into(), ..app("Zed 2.0", "Y") }]).is_empty());
        // Another program lives inside.
        let guest = Installed { folder: Some(join(&join(&root, "Zed"), "guest")), ..app("Guest", "G") };
        assert!(find(&app("Zed", "Z"), &[guest]).is_empty());
        assert_eq!(find(&app("Zed", "Z"), &[]), ["Zed"]);
        for reserved in ["Google", "Temp", "ab", "Bar"] {
            assert!(find(&app(reserved, "Someone"), &[]).is_empty(), "{reserved}");
        }
    }

    #[test]
    fn finds_the_entry_behind_an_app() {
        let at = |name: &str, folder: &str| Installed { id: format!("pc/{name}"), folder: Some(folder.into()), ..app(name, "") };
        let all = [
            at("Google Chrome", r"C:\Program Files\Google\Chrome\Application"),
            at("Office 365", r"C:\Program Files\Office"),
            at("Loose Tool", r"C:\Program Files"),
            Installed { icon: Some(r"D:\Games\play.exe".into()), ..app("Some Game Deluxe", "") },
            Installed { icon: Some(r"shell:AppsFolder\Notes_1a!App".into()), removal: Removal::Store("Notes_1".into()), ..app("Notes", "") },
            app("Twin 1.0", ""), Installed { id: "b".into(), ..app("Twin 2.0", "") },
        ];
        let find = |target: &str, path: Option<&str>, name: &str| behind(target, path, name, &all).map(|a| a.name.as_str());
        assert_eq!(find(r"shell:AppsFolder\Chrome", Some(r"c:\program files\google\chrome\application\chrome.exe"), "Chrome"), Some("Google Chrome"));
        assert_eq!(find("Word", Some(r"C:\Program Files\Office\root\WINWORD.EXE"), "Word"), Some("Office 365"));
        assert_eq!(find("x", None, "google chrome"), Some("Google Chrome"));
        assert_eq!(find("x", Some(r"D:\Games\play.exe"), "Play"), Some("Some Game Deluxe"));
        assert_eq!(find(r"shell:appsfolder\notes_1a!app", None, "Notizen"), Some("Notes"));
        // A Store app by name only, a folder that only starts the same, one that holds everything, and two that fit.
        assert_eq!(find("x", None, "Notes"), None);
        assert_eq!(find("x", Some(r"C:\Program Files\Office2\a.exe"), "A"), None);
        assert_eq!(find("x", Some(r"C:\Program Files\Other\a.exe"), "Other"), None);
        assert_eq!(find("x", None, "Twin"), None);
    }

    #[test]
    fn uninstall_commands() {
        let none = |_: &str| false;
        let split = |t: &str| split_command(t, none);
        assert_eq!(split(r#""C:\A b\u.exe" /S"#), Some((r"C:\A b\u.exe".into(), "/S".into())));
        assert_eq!(split("MsiExec.exe /I{12-I}"), Some(("MsiExec.exe".into(), "/X{12-I}".into())));
        let real = split_command(r"C:\A b\u.exe /S", |p| p == r"C:\A b\u.exe");
        assert_eq!(real, Some((r"C:\A b\u.exe".into(), "/S".into())));
        assert_eq!(split("").or(split("\"")), None);
    }
}
