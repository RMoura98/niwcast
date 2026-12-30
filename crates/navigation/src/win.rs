//! Finding, naming and moving other programs' windows.
//! Which windows count follows Tinycast's Features/WindowSwitcher/Service/{WindowSwitchSweep,WindowZOrder}.swift
//! (AGPL-3.0), with the rules Alt+Tab uses in place of the Mac's.
use crate::desk::{Desk, Open};
use niwcast_feature::Result;
use niwcast_windows::{icon_png, App, AppKind};
use std::{collections::HashMap, ffi::c_void, path::Path, sync::Mutex, thread, time::Duration};
use windows::{
    core::{HSTRING, PWSTR},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, PROPERTYKEY, WPARAM},
        Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_SHELL},
        Storage::{
            FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
            Packaging::Appx::GetApplicationUserModelId,
        },
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED},
            Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT},
            Shell::{
                IShellItem, IVirtualDesktopManager, PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                SHCreateItemFromParsingName, VirtualDesktopManager, SIGDN_NORMALDISPLAY,
            },
            WindowsAndMessaging::{
                EnumWindows, GetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowTextW,
                GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindowAsync,
                GWL_EXSTYLE, GWL_STYLE, GW_OWNER, SW_RESTORE, SW_SHOWMINNOACTIVE, WM_CLOSE, WS_CAPTION, WS_EX_APPWINDOW,
                WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            },
        },
    },
};

const REFUSED: &str = "Windows refused, and it may be running as administrator";
const STORE: &str = "shell:AppsFolder\\";
/// System.AppUserModel.ID
const APP_ID: PROPERTYKEY =
    PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };

#[derive(Default)]
pub struct Windows {
    /// By key. Reading a name means opening the program's file.
    names: Mutex<HashMap<String, String>>,
}

fn handle(window: &Open) -> HWND {
    HWND(window.handle as *mut _)
}

pub(crate) fn process(window: HWND) -> u32 {
    let mut process = 0;
    // SAFETY: `process` outlives the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

pub(crate) fn text(window: HWND) -> String {
    let mut text = [0u16; 512];
    // SAFETY: the length comes from the slice. For another program this reads what Windows keeps, so a hung one can't block.
    let len = unsafe { GetWindowTextW(window, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..len])
}

/// Every window on the desktop, front to back.
fn all() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> windows::core::BOOL {
        // SAFETY: `list` is the Vec below, which outlives EnumWindows.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// The part of Alt+Tab's rule that needs no other program or COM.
fn is_app_window(window: HWND) -> bool {
    // SAFETY: a window that has gone meanwhile only makes these fail.
    unsafe {
        let extra = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let has = |flag: u32| extra & flag != 0;
        // Some programs hang their main window on a hidden one.
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid() && IsWindowVisible(o).as_bool());
        IsWindowVisible(window).as_bool()
            && (has(WS_EX_APPWINDOW.0) || !(owned || has(WS_EX_TOOLWINDOW.0) || has(WS_EX_NOACTIVATE.0)))
            && (style & WS_CAPTION.0 == WS_CAPTION.0 || !text(window).trim().is_empty())
    }
}

/// Windows cloaks what is on another desktop, and also the empty frames that closed Store apps leave behind.
fn is_really_there(window: HWND, desktops: Option<&IVirtualDesktopManager>) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: Windows writes four bytes to `cloaked`, and checks the window itself.
    unsafe {
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        cloaked == 0
            || cloaked == DWM_CLOAKED_SHELL
                && desktops.is_some_and(|d| {
                    d.IsWindowOnCurrentVirtualDesktop(window).is_ok_and(|here| !here.as_bool())
                        && d.GetWindowDesktopId(window).is_ok_and(|id| id != Default::default())
                })
    }
}

pub(crate) struct Process(pub HANDLE);
impl Process {
    pub fn open(id: u32) -> Option<Self> {
        // SAFETY: the handle is closed below.
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) }.ok().map(Self)
    }
    pub fn path(&self) -> Option<String> {
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32;
        // SAFETY: `len` is the buffer's length.
        unsafe { QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) }.ok()?;
        Some(String::from_utf16_lossy(&path[..len as usize]))
    }
    /// For programs from the Store.
    fn app_id(&self) -> Option<String> {
        let mut id = [0u16; 512];
        let mut len = id.len() as u32;
        // SAFETY: `len` is the buffer's length, and comes back with the closing NUL counted.
        let done = unsafe { GetApplicationUserModelId(self.0, &mut len, Some(PWSTR(id.as_mut_ptr()))) };
        (done.is_ok() && len > 1).then(|| String::from_utf16_lossy(&id[..len as usize - 1]))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: ours, and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Which app a Store window belongs to. The frame's own program is the same for all of them.
fn framed_app(window: HWND) -> Option<String> {
    // SAFETY: plain COM calls. The value frees itself.
    let value = unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        store.GetValue(&APP_ID).ok()?
    };
    Some(value.to_string()).filter(|id| id.contains('!'))
}

fn key(window: HWND, process: u32) -> Option<String> {
    let program = Process::open(process)?;
    let path = program.path()?;
    let frame = Path::new(&path).file_name().is_some_and(|n| n.eq_ignore_ascii_case("ApplicationFrameHost.exe"));
    let store = ["\\windowsapps\\", "\\systemapps\\"].iter().any(|folder| path.to_lowercase().contains(folder));
    let id = if frame { framed_app(window) } else { store.then(|| program.app_id()).flatten() };
    Some(id.map_or(path, |id| format!("{STORE}{id}")))
}

/// The name a program gives itself, such as `Windows Explorer`.
fn description(path: &str) -> Option<String> {
    let path = HSTRING::from(path);
    // SAFETY: every pointer comes from `data`, which lives until the end, and lengths come from Windows.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let find = |name: &HSTRING| {
            let (mut at, mut len) = (std::ptr::null_mut::<c_void>(), 0);
            let found = VerQueryValueW(data.as_ptr().cast(), name, &mut at, &mut len).as_bool();
            (found && !at.is_null() && len > 0).then_some((at, len as usize))
        };
        let (languages, bytes) = find(&HSTRING::from("\\VarFileInfo\\Translation"))?;
        if bytes < 4 {
            return None;
        }
        let (language, page) = (languages.cast::<u16>().read_unaligned(), languages.cast::<u16>().add(1).read_unaligned());
        let (name, len) = find(&HSTRING::from(format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription")))?;
        let name = std::slice::from_raw_parts(name.cast::<u16>(), len);
        let name = String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or(&[]));
        Some(name.trim().to_owned()).filter(|n| !n.is_empty())
    }
}

fn store_name(address: &str) -> Option<String> {
    // SAFETY: the string Windows allocates is freed after copying it.
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(address), None).ok()?;
        let name = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let copy = String::from_utf16_lossy(name.as_wide());
        CoTaskMemFree(Some(name.0 as *const _));
        Some(copy)
    }
}

fn name(key: &str) -> String {
    let own = if key.starts_with(STORE) { store_name(key) } else { description(key) };
    own.unwrap_or_else(|| Path::new(key).file_stem().map_or_else(|| key.into(), |s| s.to_string_lossy().into_owned()))
}

/// On a thread of its own, so the caller's COM setup never matters.
fn on_com_thread<T: Send + Default>(work: impl FnOnce() -> T + Send) -> T {
    thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: paired with CoUninitialize, after everything made in between is dropped.
            let ready = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
            let found = work();
            if ready {
                unsafe { CoUninitialize() };
            }
            found
        })
        .join()
        .unwrap_or_default()
    })
}

impl Windows {
    /// `skip` is a process whose windows don't count.
    pub(crate) fn sweep(&self, skip: u32) -> Vec<Open> {
        on_com_thread(|| self.look(skip))
    }

    fn name(&self, key: &str) -> String {
        let mut names = self.names.lock().unwrap_or_else(|e| e.into_inner());
        names.entry(key.into()).or_insert_with(|| name(key)).clone()
    }

    /// The key and name of the app a window belongs to.
    pub(crate) fn identify(&self, window: HWND) -> Option<(String, String)> {
        let window = window.0 as isize;
        on_com_thread(|| {
            let window = HWND(window as *mut _);
            let key = key(window, process(window))?;
            let name = self.name(&key);
            Some((key, name))
        })
    }

    fn look(&self, skip: u32) -> Vec<Open> {
        // SAFETY: a plain COM call on a prepared thread.
        let desktops: Option<IVirtualDesktopManager> = unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) }.ok();
        let open = all().into_iter().filter(|w| is_app_window(*w) && is_really_there(*w, desktops.as_ref()));
        open.filter_map(|window| {
            let process = process(window);
            if process == 0 || process == skip {
                return None;
            }
            // A program Windows won't let us look into is still a window to switch to.
            let key = key(window, process).unwrap_or_default();
            let app = if key.is_empty() { text(window) } else { self.name(&key) };
            // SAFETY: no pointers involved.
            let minimized = unsafe { IsIconic(window) }.as_bool();
            let key = if key.is_empty() { format!("process:{process}") } else { key };
            Some(Open { handle: window.0 as isize, process, app, key, title: text(window), minimized })
        })
        .collect()
    }
}

/// Itself, or the dialog it is waiting for.
fn answers(window: HWND) -> HWND {
    // SAFETY: no pointers involved.
    unsafe {
        let popup = GetLastActivePopup(window);
        if IsWindowVisible(popup).as_bool() { popup } else { window }
    }
}

impl Desk for Windows {
    fn windows(&self) -> Vec<Open> {
        self.sweep(std::process::id())
    }

    fn is_open(&self, window: &Open) -> bool {
        // SAFETY: no pointers involved.
        unsafe { IsWindow(Some(handle(window))) }.as_bool() && process(handle(window)) == window.process && is_app_window(handle(window))
    }

    fn switch_to(&self, window: &Open) -> Result {
        let window = handle(window);
        // SAFETY: no pointers involved, and a window that has gone only makes these fail.
        unsafe {
            if IsIconic(window).as_bool() && !ShowWindowAsync(window, SW_RESTORE).as_bool() {
                return Err(REFUSED.into());
            }
            for _ in 0..3 {
                let target = answers(window);
                let _ = SetForegroundWindow(target);
                for _ in 0..15 {
                    if GetForegroundWindow() == target || GetForegroundWindow() == answers(window) {
                        return Ok(());
                    }
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        Err("Windows kept it in the background".into())
    }

    fn minimize(&self, window: &Open) -> Result {
        // SAFETY: no pointers involved. This one leaves the keyboard where it is.
        unsafe { ShowWindowAsync(handle(window), SW_SHOWMINNOACTIVE) }.as_bool().then_some(()).ok_or_else(|| REFUSED.into())
    }

    fn close(&self, window: &Open) -> Result {
        // SAFETY: no pointers involved.
        unsafe { PostMessageW(Some(handle(window)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.map_err(|_| REFUSED.into())
    }

    fn app_of(&self, window: isize) -> Option<String> {
        Some(self.identify(HWND(window as *mut _))?.1)
    }

    fn icon(&self, key: &str) -> Option<Vec<u8>> {
        let app = App {
            id: key.into(),
            name: String::new(),
            kind: if key.starts_with(STORE) { AppKind::Store } else { AppKind::Desktop },
            path: None,
            subtitle: None,
            keywords: vec![],
            shell_target: key.into(),
        };
        icon_png(&app, 64)
    }

    fn held(&self) -> u8 {
        // SAFETY: reads the state of a key.
        let down = |key: u16| unsafe { GetAsyncKeyState(key.into()) } < 0;
        let bit = |on: bool, bit: u8| if on { bit } else { 0 };
        bit(down(VK_CONTROL.0), 1) | bit(down(VK_MENU.0), 2) | bit(down(VK_SHIFT.0), 4) | bit(down(VK_LWIN.0) || down(VK_RWIN.0), 8)
    }
}

#[cfg(test)]
mod tests {
    include!("win_tests.rs");
}
