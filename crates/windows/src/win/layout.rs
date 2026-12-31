//! The keyboard layout while the launcher is open.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Platform/Input/InputSourceSwitcher.swift. Windows has no call that sets
//! another program's layout, and the launcher's page lives in WebView2's process, so the windows are asked by message.

use std::sync::{Mutex, MutexGuard};
use std::thread::{sleep, spawn};
use std::time::Duration;
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDDISPLAYNAME};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayout, GetKeyboardLayoutList, HKL};
use windows::Win32::UI::Shell::SHLoadIndirectString;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId, PostMessageW, SystemParametersInfoW, GUITHREADINFO,
    SPI_GETTHREADLOCALINPUTSETTINGS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WM_INPUTLANGCHANGEREQUEST,
};

const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";

#[derive(Default)]
struct Session {
    wanted: isize,
    /// The launcher's own layout before the switch. None until the switch was asked for.
    own: Option<isize>,
    /// Goes up with every opening and closing, so that a late switch does nothing.
    turn: u32,
}

static SESSION: Mutex<Session> = Mutex::new(Session { wanted: 0, own: None, turn: 0 });

fn session() -> MutexGuard<'static, Session> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

fn text(buffer: &[u16]) -> String {
    String::from_utf16_lossy(&buffer[..buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len())])
}

/// A value of one layout in the registry.
fn value(layout: &str, name: PCWSTR) -> Option<String> {
    let path = super::wide(&format!(r"{LAYOUTS}\{layout}"));
    let mut buffer = [0u16; 260];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `path` ends with a NUL, and `size` says how many bytes `buffer` has.
    let read = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    };
    read.is_ok().then(|| text(&buffer)).filter(|t| !t.is_empty())
}

/// The layouts Windows knows, as named in the registry.
fn known() -> Vec<String> {
    let path = super::wide(LAYOUTS);
    let (mut key, mut names) = (HKEY::default(), vec![]);
    // SAFETY: the key is closed below, and each call gets the buffer's real length.
    unsafe {
        if RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(path.as_ptr()), None, KEY_READ, &mut key).is_err() {
            return names;
        }
        loop {
            let mut buffer = [0u16; 64];
            let mut length = buffer.len() as u32;
            if RegEnumKeyExW(key, names.len() as u32, Some(PWSTR(buffer.as_mut_ptr())), &mut length, None, None, None, None).is_err() {
                break;
            }
            names.push(text(&buffer));
        }
        let _ = RegCloseKey(key);
    }
    names
}

/// The registry's name for a layout. Its upper half is the layout, or for some a number to look up.
fn registry_name(layout: u32, known: impl FnOnce() -> Vec<String>, number: impl Fn(&str) -> Option<String>) -> Option<String> {
    let upper = layout >> 16;
    match upper >> 12 {
        0xf => known().into_iter().find(|k| number(k).and_then(|n| u32::from_str_radix(&n, 16).ok()) == Some(upper & 0xfff)),
        0xe => Some(format!("{layout:08x}")),
        _ => Some(format!("{upper:08x}")),
    }
}

fn layout_name(layout: u32) -> Option<String> {
    let name = registry_name(layout, known, |k| value(k, w!("Layout Id")))?;
    let shown = value(&name, w!("Layout Display Name")).and_then(|source| {
        let (source, mut buffer) = (super::wide(&source), [0u16; 260]);
        // SAFETY: `source` ends with a NUL. The length of `buffer` goes along with it.
        unsafe { SHLoadIndirectString(PCWSTR(source.as_ptr()), &mut buffer, None) }.ok()?;
        Some(text(&buffer)).filter(|t| !t.is_empty())
    });
    shown.or_else(|| value(&name, w!("Layout Text")))
}

fn language_name(layout: u32) -> Option<String> {
    let (mut locale, mut name) = ([0u16; 85], [0u16; 260]);
    // SAFETY: both buffers go in with their lengths, and `locale` ends with a NUL when the first call succeeds.
    unsafe {
        if LCIDToLocaleName(layout & 0xffff, Some(&mut locale), 0) == 0 {
            return None;
        }
        (GetLocaleInfoEx(PCWSTR(locale.as_ptr()), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut name)) > 0).then(|| text(&name))
    }
}

/// The language alone, and the layout too where one language has several.
fn titles(all: Vec<(u32, Option<String>, Option<String>)>) -> Vec<(String, String)> {
    let several = |language: &str| all.iter().filter(|(_, l, _)| l.as_deref() == Some(language)).count() > 1;
    let title = |(id, language, layout): &(u32, Option<String>, Option<String>)| {
        let title = match (language, layout) {
            (Some(language), Some(layout)) if several(language) => format!("{language}, {layout}"),
            (Some(name), _) | (None, Some(name)) => name.clone(),
            (None, None) => format!("Layout {id:08x}"),
        };
        (format!("{id:08x}"), title)
    };
    all.iter().map(title).collect()
}

pub fn all() -> Vec<(String, String)> {
    let mut found = [HKL::default(); 64];
    // SAFETY: Windows writes at most as many as the slice holds.
    let count = unsafe { GetKeyboardLayoutList(Some(&mut found)) }.clamp(0, 64) as usize;
    titles(found[..count].iter().map(|l| l.0 as usize as u32).map(|id| (id, language_name(id), layout_name(id))).collect())
}

/// This id's layout, if the person still has it.
fn find(id: &str) -> Option<isize> {
    let wanted = u32::from_str_radix(id, 16).ok()?;
    let mut found = [HKL::default(); 64];
    // SAFETY: as above.
    let count = unsafe { GetKeyboardLayoutList(Some(&mut found)) }.clamp(0, 64) as usize;
    found[..count].iter().map(|l| l.0 as isize).find(|l| *l as usize as u32 == wanted)
}

fn layout_of(window: HWND) -> isize {
    // SAFETY: Windows checks the handle, and thread 0 means this thread.
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(window, None)).0 as isize }
}

fn ask(window: HWND, layout: isize) {
    // SAFETY: posting to a window that is gone fails without harm.
    let _ = unsafe { PostMessageW(Some(window), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(layout)) };
}

/// The window in front if it is the launcher's, and the one inside it that has the keyboard.
fn launcher() -> Option<(HWND, HWND)> {
    let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: `info` says its own size.
    unsafe {
        let front = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(front, Some(&mut process));
        if process != GetCurrentProcessId() {
            return None;
        }
        let known = GetGUIThreadInfo(0, &mut info).is_ok() && !info.hwndFocus.is_invalid();
        Some((front, if known { info.hwndFocus } else { front }))
    }
}

/// Whether the person lets each window keep a layout of its own. Otherwise Windows carries a switch to the next window.
fn per_window() -> bool {
    let mut on = BOOL(0);
    // SAFETY: Windows writes one BOOL.
    let asked = unsafe { SystemParametersInfoW(SPI_GETTHREADLOCALINPUTSETTINGS, 0, Some((&raw mut on).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    asked.is_ok() && on.as_bool()
}

pub fn switch(id: &str) {
    let Some(wanted) = find(id) else { return };
    let turn = {
        let mut session = session();
        session.turn += 1;
        (session.wanted, session.own) = (wanted, None);
        session.turn
    };
    // The page inside the launcher gets the keyboard a moment after the window itself.
    spawn(move || {
        for _ in 0..20 {
            sleep(Duration::from_millis(20));
            let mut session = session();
            if session.turn != turn {
                return;
            }
            let Some((front, inside)) = launcher() else { continue };
            for window in [front, inside] {
                if layout_of(window) != wanted {
                    session.own.get_or_insert(layout_of(window));
                    ask(window, wanted);
                }
            }
            if front != inside {
                return;
            }
        }
    });
}

pub fn restore() {
    let (turn, wanted, own) = {
        let mut session = session();
        session.turn += 1;
        (session.turn, session.wanted, session.own.take())
    };
    let Some(own) = own else { return };
    // None when the person clicked another window.
    if let Some((front, inside)) = launcher() {
        // Picked by hand meanwhile, so it stays.
        if layout_of(inside) != wanted {
            return;
        }
        ask(front, own);
        ask(inside, own);
    }
    if per_window() {
        return;
    }
    spawn(move || {
        sleep(Duration::from_millis(150));
        if session().turn != turn {
            return; // Open again.
        }
        // SAFETY: no arguments.
        let front = unsafe { GetForegroundWindow() };
        if !front.is_invalid() && layout_of(front) == wanted {
            ask(front, own);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_the_registry() {
        let known = || vec!["00000409".to_string(), "00010409".into()];
        let number = |k: &str| (k == "00010409").then(|| "0002".to_string());
        assert_eq!(registry_name(0x0409_0409, known, number).unwrap(), "00000409");
        assert_eq!(registry_name(0xf002_0409, known, number).unwrap(), "00010409");
        assert_eq!(registry_name(0xf009_0409, known, number), None);
        assert_eq!(registry_name(0xe001_0411, known, number).unwrap(), "e0010411");
    }

    #[test]
    fn a_layout_is_named_only_where_it_must_be() {
        let some = |s: &str| Some(s.to_string());
        let all = titles(vec![(0x0409_0409, some("English"), some("US")), (0xf002_0409, some("English"), some("Dvorak")), (0x0407_0407, some("German"), some("German")), (1, None, None)]);
        let shown: Vec<_> = all.iter().map(|(_, title)| title.as_str()).collect();
        assert_eq!(shown, ["English, US", "English, Dvorak", "German", "Layout 00000001"]);
        assert_eq!(all[1].0, "f0020409");
    }

    #[test]
    fn this_pc_has_a_layout() {
        let all = all();
        assert!(!all.is_empty());
        assert!(find(&all[0].0).is_some());
        assert_eq!(find("nonsense"), None);
    }
}
