//! Counters, regional settings, browsers and opening links.
use super::wide;
use crate::widgets::metrics::{Counters, CpuTicks, Memory};
use std::collections::HashMap;
use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
        Foundation::{ERROR_SUCCESS, FILETIME},
        Globalization::{GetLocaleInfoEx, GetUserDefaultGeoName, LOCALE_STIMEFORMAT},
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2},
            Ndis::IfOperStatusUp,
        },
        System::{
            Registry::{
                RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ,
                RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
            },
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
        UI::{
            Shell::{AssocQueryStringW, ShellExecuteW, ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

pub fn counters(want_cpu: bool, want_memory: bool, want_network: bool) -> Counters {
    Counters {
        cpu: want_cpu.then(cpu).flatten(),
        memory: want_memory.then(memory).flatten(),
        links: want_network.then(links).flatten(),
    }
}

fn cpu() -> Option<CpuTicks> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    let n = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    // Windows counts idle time as part of kernel time.
    Some(CpuTicks { user: n(user), system: n(kernel).saturating_sub(n(idle)), idle: n(idle) })
}

fn memory() -> Option<Memory> {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    (m.ullTotalPhys > 0).then(|| Memory { used: m.ullTotalPhys.saturating_sub(m.ullAvailPhys), total: m.ullTotalPhys })
}

fn links() -> Option<HashMap<u32, (u64, u64)>> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    unsafe {
        if GetIfTable2(&mut table) != ERROR_SUCCESS || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Real adapters only. Windows also lists filters and virtual switches, which carry the same bytes again.
        let found = rows
            .iter()
            .filter(|r| {
                let flags = r.InterfaceAndOperStatusFlags._bitfield;
                flags & 1 != 0 && flags & 2 == 0 && r.OperStatus == IfOperStatusUp
            })
            .map(|r| (r.InterfaceIndex, (r.InOctets, r.OutOctets)))
            .collect();
        FreeMibTable(table as *const _);
        Some(found)
    }
}

pub fn uses_24h() -> bool {
    let mut buffer = [0u16; 80];
    let n = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_STIMEFORMAT, Some(&mut buffer)) };
    n <= 0 || buffer[..n as usize].contains(&(b'H' as u16))
}

pub fn uses_fahrenheit() -> bool {
    let mut buffer = [0u16; 16];
    let n = unsafe { GetUserDefaultGeoName(&mut buffer) };
    let country = String::from_utf16_lossy(&buffer[..(n.max(1) - 1) as usize]);
    ["US", "BS", "BZ", "KY", "PW", "LR", "FM", "MH"].contains(&country.as_str())
}

fn text_value(root: HKEY, path: &str) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let path = wide(path);
    let kinds = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    let read = unsafe {
        RegGetValueW(root, PCWSTR(path.as_ptr()), PCWSTR::null(), kinds, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    };
    let text = String::from_utf16_lossy(&buffer[..size as usize / 2]);
    (read == ERROR_SUCCESS).then(|| text.trim_end_matches('\0').to_string()).filter(|t| !t.is_empty())
}

const BROWSERS: &str = "SOFTWARE\\Clients\\StartMenuInternet";

/// The registry key of each installed browser with its name.
pub fn browsers() -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = vec![];
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let mut key = HKEY::default();
        let path = wide(BROWSERS);
        if unsafe { RegOpenKeyExW(root, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key) } != ERROR_SUCCESS {
            continue;
        }
        for i in 0..64 {
            let mut buffer = [0u16; 256];
            let mut size = buffer.len() as u32;
            let read = unsafe { RegEnumKeyExW(key, i, Some(PWSTR(buffer.as_mut_ptr())), &mut size, None, None, None, None) };
            if read != ERROR_SUCCESS {
                break;
            }
            let id = String::from_utf16_lossy(&buffer[..size as usize]);
            if found.iter().any(|(known, _)| *known == id) || program(&id).is_none() {
                continue;
            }
            let name = text_value(root, &format!("{BROWSERS}\\{id}")).unwrap_or_else(|| id.clone());
            found.push((id, name));
        }
        let _ = unsafe { RegCloseKey(key) };
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

fn program(id: &str) -> Option<std::path::PathBuf> {
    if id.contains(['\\', '/']) {
        return None;
    }
    let path = format!("{BROWSERS}\\{id}\\shell\\open\\command");
    let command = text_value(HKEY_CURRENT_USER, &path).or_else(|| text_value(HKEY_LOCAL_MACHINE, &path))?;
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => &command,
    };
    Some(exe.into()).filter(|p: &std::path::PathBuf| p.is_file())
}

/// False if that browser is gone, so the caller can use the default one.
pub fn open_in_browser(id: &str, url: &str) -> bool {
    let web = url.starts_with("https://") || url.starts_with("http://");
    web && program(id).is_some_and(|exe| std::process::Command::new(exe).arg(url).spawn().is_ok())
}

/// Opens a Zoom or Teams address in its app. False if the app isn't installed.
pub fn open_in_app(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else { return false };
    if !["zoommtg", "msteams"].contains(&scheme) {
        return false;
    }
    let mut size = 0;
    let name = wide(scheme);
    // Asking for the length is enough: it stays zero when nothing handles the scheme.
    let _ = unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_PROGID, PCWSTR(name.as_ptr()), PCWSTR::null(), None, &mut size) };
    size > 1 && shell_open(url)
}

fn shell_open(target: &str) -> bool {
    let target = wide(target);
    let done = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(target.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
    done.0 as isize > 32
}

pub fn task_manager() -> Result<(), String> {
    shell_open("taskmgr.exe").then_some(()).ok_or_else(|| "Couldn't open Task Manager.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_read_and_grow() {
        let a = counters(true, true, true);
        std::thread::sleep(std::time::Duration::from_millis(400));
        let b = counters(true, true, true);
        let s = crate::widgets::metrics::sample(&b, Some((&a, std::time::Duration::from_millis(400))));
        let cpu = s.cpu.unwrap();
        assert!((0.0..=1.0).contains(&(cpu.user + cpu.system)), "{cpu:?}");
        let m = s.memory.unwrap();
        assert!(m.used > 0 && m.used < m.total);
        println!("{s:?}");
    }

    #[test]
    fn regional_settings_and_browsers_read() {
        println!("24h {} F {} browsers {:?}", uses_24h(), uses_fahrenheit(), browsers());
        assert!(!open_in_browser("..\\x", "https://example.com"));
        assert!(!open_in_app("https://example.com"));
        assert!(!open_in_app("calc:"));
    }
}
