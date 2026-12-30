//! Installed programs: the registry's uninstall list, and Microsoft Store packages.

use super::{on_free_thread, shell, take_string, wide};
use crate::ops::{Installed, Removal};
use crate::uninstall::split_command;
use niwcast_feature::Result;
use std::collections::HashSet;
use windows::core::{HSTRING, PCWSTR, PWSTR};
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
    KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_LocalAppDataLow, FOLDERID_ProgramData, FOLDERID_RoamingAppData, SHGetKnownFolderPath,
    KF_FLAG_DEFAULT,
};

const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Option<Self> {
        let path = wide(path);
        let mut key = HKEY::default();
        // SAFETY: the locals outlive the call.
        unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, KEY_READ | view, &mut key) }.ok().ok()?;
        Some(Self(key))
    }

    fn children(&self) -> Vec<String> {
        let mut names = vec![];
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: `len` is the size of `name`.
            let next = unsafe {
                RegEnumKeyExW(self.0, names.len() as u32, Some(PWSTR(name.as_mut_ptr())), &mut len, None, None, None, None)
            };
            if next.is_err() {
                return names;
            }
            names.push(String::from_utf16_lossy(&name[..len as usize]));
        }
    }

    fn text(&self, name: &str) -> Option<String> {
        let name = wide(name);
        let mut buffer = vec![0u16; 2048];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: `bytes` is the size of `buffer`. `%ProgramFiles%` and the like come back filled in.
        let got = unsafe {
            RegGetValueW(
                self.0, None, PCWSTR(name.as_ptr()), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ, None,
                Some(buffer.as_mut_ptr().cast()), Some(&mut bytes),
            )
        };
        got.ok().ok()?;
        let end = buffer.iter().position(|c| *c == 0)?;
        Some(String::from_utf16_lossy(&buffer[..end]).trim().to_owned()).filter(|t| !t.is_empty())
    }

    fn number(&self, name: &str) -> Option<u32> {
        let name = wide(name);
        let (mut value, mut bytes) = (0u32, 4u32);
        // SAFETY: `value` has the four bytes promised.
        let got = unsafe {
            RegGetValueW(self.0, None, PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut bytes))
        };
        got.ok().ok().map(|()| value)
    }
}

const PLACES: [(&str, HKEY, REG_SAM_FLAGS); 3] = [
    ("user", HKEY_CURRENT_USER, REG_SAM_FLAGS(0)),
    ("pc", HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
    ("pc32", HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
];

pub fn installed() -> Vec<Installed> {
    let mut all = vec![];
    for (place, root, view) in PLACES {
        let Some(list) = Key::open(root, LIST, view) else { continue };
        let entries = list.children();
        all.extend(entries.iter().filter_map(|name| {
            let key = Key::open(root, &format!(r"{LIST}\{name}"), view)?;
            read(&key, format!("{place}/{name}"))
        }));
    }
    // The same program may be listed for the user and for the PC.
    let mut seen = HashSet::new();
    all.retain(|a| seen.insert((a.name.to_lowercase(), a.version.clone(), a.publisher.clone())));
    all.extend(on_free_thread(store).unwrap_or_default());
    all
}

/// The same entries Windows' own list shows: no updates, no parts of something else.
fn read(key: &Key, id: String) -> Option<Installed> {
    let name = key.text("DisplayName")?;
    let hidden = key.number("SystemComponent") == Some(1)
        || key.number("NoRemove") == Some(1)
        || key.text("ParentKeyName").is_some()
        || key.text("ReleaseType").is_some_and(|t| t.contains("Update") || t == "Hotfix");
    // Niwcast doesn't remove itself.
    if hidden || name.eq_ignore_ascii_case("niwcast") {
        return None;
    }
    let folder = key.text("InstallLocation").map(|f| f.trim_matches('"').trim_end_matches('\\').to_owned());
    let icon = key.text("DisplayIcon").map(|i| {
        // `C:\a.exe,0`
        let path = i.rsplit_once(',').filter(|(_, n)| n.trim().parse::<i32>().is_ok()).map_or(i.as_str(), |(p, _)| p);
        path.trim_matches('"').to_owned()
    });
    Some(Installed {
        id,
        name,
        publisher: key.text("Publisher").unwrap_or_default(),
        version: key.text("DisplayVersion").unwrap_or_default(),
        folder: folder.filter(|f| std::path::Path::new(f).is_dir()),
        icon: icon.filter(|i| !crate::files::policy::is_network(i) && std::path::Path::new(i).is_file()),
        bytes: key.number("EstimatedSize").filter(|k| *k > 0).map(|k| u64::from(k) * 1024),
        removal: Removal::Command(key.text("UninstallString")?),
    })
}

fn store() -> Result<Vec<Installed>> {
    let packages = PackageManager::new()
        // An empty name means the signed-in user.
        .and_then(|m| m.FindPackagesByUserSecurityId(&HSTRING::new()))
        .map_err(|e| e.message())?;
    Ok(packages.into_iter().filter_map(|p| store_app(&p).ok().flatten()).collect())
}

fn store_app(p: &windows::ApplicationModel::Package) -> windows::core::Result<Option<Installed>> {
    let part_of_windows = p.SignatureKind()? == PackageSignatureKind::System;
    if part_of_windows || p.IsFramework()? || p.IsResourcePackage()? || p.IsBundle()? {
        return Ok(None);
    }
    let id = p.Id()?;
    let name = p.DisplayName()?.to_string();
    if name.is_empty() || name.starts_with("ms-resource:") {
        return Ok(None);
    }
    let full = id.FullName()?.to_string();
    let v = id.Version()?;
    // Any app of the package has its icon.
    let icon = p.GetAppListEntries().and_then(|l| l.GetAt(0)).and_then(|a| a.AppUserModelId());
    Ok(Some(Installed {
        id: format!("store/{full}"),
        publisher: p.PublisherDisplayName().map(|n| n.to_string()).unwrap_or_default(),
        version: format!("{}.{}.{}", v.Major, v.Minor, v.Build),
        folder: None,
        icon: icon.ok().map(|i| format!("shell:AppsFolder\\{i}")),
        bytes: None,
        name,
        removal: Removal::Store(full),
    }))
}

pub fn is_installed(app: &Installed) -> bool {
    match &app.removal {
        Removal::Command(_) => app.id.split_once('/').is_some_and(|(place, name)| {
            PLACES.iter().filter(|p| p.0 == place).any(|(_, root, view)| Key::open(*root, &format!(r"{LIST}\{name}"), *view).is_some())
        }),
        Removal::Store(full) => {
            on_free_thread(|| Ok(store()?.iter().any(|a| a.removal == Removal::Store(full.clone())))).unwrap_or(false)
        }
    }
}

/// Opens a program's own uninstaller, which asks its own questions. Removes a Store app right away.
pub fn uninstall(app: &Installed) -> Result {
    match &app.removal {
        Removal::Command(command) => {
            let is_file = |p: &str| std::path::Path::new(p).is_file();
            let (program, args) = split_command(command, is_file).ok_or("Its uninstall command can't be read.")?;
            shell::open(&program, &args).map_err(|e| format!("The uninstaller for {} didn't start. {e}", app.name))
        }
        Removal::Store(full) => on_free_thread(|| {
            let fail = |e: windows::core::Error| format!("{} couldn't be uninstalled: {}", app.name, e.message());
            let done = PackageManager::new()
                .and_then(|m| m.RemovePackageAsync(&HSTRING::from(full.as_str())))
                .and_then(|o| o.join())
                .map_err(fail)?;
            done.ExtendedErrorCode().map_err(fail)?.ok().map_err(fail)
        }),
    }
}

pub fn leftover_roots() -> Vec<String> {
    [&FOLDERID_RoamingAppData, &FOLDERID_LocalAppData, &FOLDERID_LocalAppDataLow, &FOLDERID_ProgramData]
        .into_iter()
        // SAFETY: the returned string is freed by take_string.
        .filter_map(|id| take_string(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }.ok()?))
        .flat_map(|root| [format!(r"{root}\Programs"), root])
        .collect()
}
