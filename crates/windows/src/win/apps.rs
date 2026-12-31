//! Finds apps in the shell's own app list (desktop and Store apps together), then adds any
//! Start menu shortcuts that list doesn't have.

use super::{image, on_shell_thread, take_string, wide};
use crate::apps::{fold, is_app, uninstalls, App, AppKind};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use windows::core::{w, Interface, GUID, PCWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, PROPERTYKEY, SIZE};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_CommonPrograms, FOLDERID_Programs, IEnumShellItems, IShellItem,
    IShellItem2, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, SHGetKnownFolderItem,
    SHGetKnownFolderPath, ShellExecuteExW, ShellLink, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// System.Link.TargetParsingPath
const LINK_TARGET: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };

/// System.Link.Arguments
const LINK_ARGUMENTS: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x436f2667_14e2_4feb_b30a_146c53b5b674), pid: 100 };

const MAX_DEPTH: usize = 6;
const MAX_FOUND: usize = 5000;

pub fn scan(folders: &[String]) -> Vec<App> {
    on_shell_thread(|| {
        let mut apps = apps_folder().unwrap_or_default();
        add_shortcuts(&mut apps, folders);
        apps
    })
    .unwrap_or_default()
}

fn apps_folder() -> windows::core::Result<Vec<App>> {
    let mut apps = vec![];
    // SAFETY: plain COM calls on an initialised thread; every returned string goes through take_string.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let mut got = 0;
            if items.Next(&mut next, Some(&mut got)).is_err() || got == 0 {
                break;
            }
            let Some(item) = next[0].take() else { break };
            let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok().and_then(take_string);
            let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().and_then(take_string);
            let (Some(name), Some(id)) = (name, id) else { continue };
            let details = item.cast::<IShellItem2>().ok();
            let text = |key| {
                details.as_ref().and_then(|d| d.GetString(key).ok()).and_then(take_string).filter(|t| !t.is_empty())
            };
            let path = text(&LINK_TARGET);
            if !is_app(&name, path.as_deref(), &id) || text(&LINK_ARGUMENTS).is_some_and(|a| uninstalls(&a)) {
                continue;
            }
            // Store ids look like `Family_publisherhash!App`, and have no link target.
            let store = path.is_none() && id.split_once('!').is_some_and(|(family, _)| family.contains('_'));
            apps.push(App {
                shell_target: format!("shell:AppsFolder\\{id}"),
                kind: if store { AppKind::Store } else { AppKind::Desktop },
                id,
                name,
                path,
                ..App::default()
            });
        }
    }
    Ok(apps)
}

fn add_shortcuts(apps: &mut Vec<App>, folders: &[String]) {
    let mut names: HashSet<String> = apps.iter().map(|a| fold(&a.name)).collect();
    let mut paths: HashSet<String> = apps.iter().filter_map(|a| a.path.as_deref()).map(fold).collect();
    let mut files = vec![];
    for id in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
        // SAFETY: the returned string is freed by take_string.
        if let Some(dir) = unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok().and_then(take_string) {
            collect_shortcuts(Path::new(&dir), 0, &mut files);
        }
    }
    // By name and by program: when the shortcut arrived, the oldest first. An update may add another.
    let mut arrived: HashMap<String, u64> = HashMap::new();
    for dir in folders {
        // The shell refuses a path with `/` in it, which someone may type.
        let dir = &dir.replace('/', "\\");
        // A single program, or a shortcut to one.
        if Path::new(dir).is_file() {
            files.push(dir.into());
            continue;
        }
        collect_shortcuts(Path::new(dir), 0, &mut files);
        collect_programs(Path::new(dir), 0, &mut files);
    }
    for file in files {
        let Some(shortcut) = file.to_str().map(str::to_owned) else { continue };
        let Some(name) = display_name(&shortcut) else { continue };
        let (target, arguments) = if has_ext(&file, "url") {
            (url_target(&file), String::new())
        } else if has_ext(&file, "exe") {
            (Some(shortcut.clone()), String::new())
        } else {
            link_target(&shortcut).unwrap_or_default()
        };
        let created = fs::metadata(&file).and_then(|m| m.created()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        if let Some(created) = created.map(|t| t.as_secs()) {
            for key in [Some(fold(&name)), target.as_deref().map(fold)].into_iter().flatten() {
                arrived.entry(key).and_modify(|t| *t = created.min(*t)).or_insert(created);
            }
        }
        // Arguments can make one program do different things, so only a plain repeat is dropped.
        let repeat = arguments.is_empty() && target.as_deref().is_some_and(|t| paths.contains(&fold(t)));
        if repeat || names.contains(&fold(&name)) || !is_app(&name, target.as_deref(), &shortcut) || uninstalls(&arguments)
        {
            continue;
        }
        names.insert(fold(&name));
        paths.extend(target.as_deref().map(fold));
        apps.push(App {
            id: shortcut.clone(),
            name,
            kind: AppKind::Desktop,
            path: target,
            shell_target: shortcut,
            ..App::default()
        });
    }
    for app in apps {
        app.installed_at = arrived.get(&fold(&app.name)).or_else(|| arrived.get(&fold(app.path.as_deref()?))).copied();
    }
}

fn has_ext(path: &Path, ext: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn collect_shortcuts(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() && depth < MAX_DEPTH => collect_shortcuts(&path, depth + 1, found),
            Ok(t) if t.is_file() && ["lnk", "url", "appref-ms"].iter().any(|e| has_ext(&path, e)) => found.push(path),
            _ => {}
        }
    }
}

/// Programs in a folder the person added. Deeper down are mostly helpers nobody starts by hand.
fn collect_programs(dir: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if found.len() >= MAX_FOUND {
            return;
        }
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() && depth < 2 => collect_programs(&path, depth + 1, found),
            Ok(t) if t.is_file() && has_ext(&path, "exe") => found.push(path),
            _ => {}
        }
    }
}

/// The name Explorer shows, which may be translated and has no extension.
fn display_name(path: &str) -> Option<String> {
    let path_w = wide(path);
    // SAFETY: path_w outlives the call.
    let shown = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path_w.as_ptr()), None)
            .and_then(|i| i.GetDisplayName(SIGDN_NORMALDISPLAY))
    };
    let shown = shown.ok().and_then(take_string)?;
    // Explorer keeps extensions if the user asked it to show them.
    let cut = [".lnk", ".url", ".appref-ms", ".exe"]
        .iter()
        .find_map(|e| shown.len().checked_sub(e.len()).filter(|&n| shown.is_char_boundary(n) && shown[n..].eq_ignore_ascii_case(e)));
    Some(cut.map_or(shown.as_str(), |n| &shown[..n]).to_owned())
}

/// The program a shortcut starts, if it names one, and its arguments.
fn link_target(path: &str) -> Option<(Option<String>, String)> {
    let path_w = wide(path);
    let (mut target, mut arguments) = ([0u16; 1024], [0u16; 2048]);
    // SAFETY: path_w and the buffers outlive the calls.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(PCWSTR(path_w.as_ptr()), STGM_READ).ok()?;
        // Either may be missing, and then its buffer stays empty.
        let _ = link.GetPath(&mut target, std::ptr::null_mut(), 0);
        let _ = link.GetArguments(&mut arguments);
    }
    let text = |buffer: &[u16]| String::from_utf16_lossy(buffer.split(|&c| c == 0).next().unwrap_or(&[]));
    Some((Some(text(&target)).filter(|t| !t.is_empty()), text(&arguments)))
}

/// Games are often `.url` files with an address such as `steam://rungameid/10`.
fn url_target(path: &Path) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    text.lines().find_map(|l| l.trim().strip_prefix("URL=")).map(str::to_owned)
}

pub fn icon_png(app: &App, size: u32) -> Option<Vec<u8>> {
    let target = wide(&app.shell_target);
    on_shell_thread(|| {
        // SAFETY: `target` outlives the call.
        let factory: IShellItemImageFactory =
            unsafe { SHCreateItemFromParsingName(PCWSTR(target.as_ptr()), None) }.ok()?;
        let draw = |size: u32| {
            let size = SIZE { cx: size as i32, cy: size as i32 };
            // SAFETY: `Bitmap` frees the bitmap we now own.
            let bitmap = image::Bitmap(unsafe { factory.GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?);
            let (mut rgba, size) = image::pixels(bitmap.0)?;
            image::restore_alpha(&mut rgba);
            Some((rgba, size))
        };
        let mut icon = draw(size.clamp(16, 256))?;
        // A program with only small icons gets one drawn tiny in the middle of a frame. Ask again at its own size.
        while let Some(real) = image::small_inside(&icon.0, icon.1) {
            let Some(smaller) = [16, 32, 48].into_iter().find(|&s| s >= real && s < icon.1 .0) else { break };
            match draw(smaller) {
                Some(next) if next.1 .0 < icon.1 .0 => icon = next,
                _ => break,
            }
        }
        image::encode(&icon.0, icon.1)
    })?
}

pub fn file_png(path: &str, size: u32) -> Option<Vec<u8>> {
    let path = wide(path);
    on_shell_thread(|| {
        let size = SIZE { cx: size as i32, cy: size as i32 };
        // SAFETY: `path` outlives the call, and `Bitmap` frees the bitmap we now own.
        let bitmap = unsafe {
            let factory: IShellItemImageFactory = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).ok()?;
            image::Bitmap(factory.GetImage(size, SIIGBF_BIGGERSIZEOK).ok()?)
        };
        let (mut rgba, size) = image::pixels(bitmap.0)?;
        image::restore_alpha(&mut rgba);
        image::encode(&rgba, size)
    })?
}

pub fn launch(app: &App, admin: bool) -> Result<(), String> {
    execute(&app.shell_target, admin).map_err(|e| format!("couldn't open {}: {e}", app.name))
}

pub fn open(target: &str) -> Result<(), String> {
    execute(target, false).map_err(|e| format!("couldn't open {target}: {e}"))
}

fn execute(target: &str, admin: bool) -> Result<(), String> {
    let target = wide(target);
    on_shell_thread(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            // NOASYNC because this thread ends right after the call.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
            lpFile: PCWSTR(target.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` and the strings it points at outlive the call.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() {
                "cancelled".to_owned()
            } else {
                e.message()
            }
        })
    })
    .unwrap_or_else(|| Err("the Windows shell didn't start".into()))
}
