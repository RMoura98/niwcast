//! Which programs have windows open, and closing them.

use super::{on_shell_thread, wide};
use crate::OpenWindow;
use std::collections::HashSet;
use std::ffi::c_void;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, PROPERTYKEY, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_SHELL};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject, PROCESS_ACCESS_RIGHTS,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetForegroundWindow, GetLastActivePopup, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, PostMessageW, SetForegroundWindow, ShowWindowAsync, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, WM_CLOSE, WS_EX_TOOLWINDOW,
};

struct Process(HANDLE);
impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: opened by `open`, and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn open(id: u32, rights: PROCESS_ACCESS_RIGHTS) -> Option<Process> {
    // SAFETY: no pointers involved.
    (id != 0).then(|| unsafe { OpenProcess(rights, false, id) }.ok().map(Process))?
}

fn process_of(window: HWND) -> u32 {
    let mut id = 0;
    // SAFETY: `id` is writable. A window that is gone leaves it 0.
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: every caller passes a Vec that outlives the enumeration.
    unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
    true.into()
}

fn path_of(process: &Process) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` holds the buffer's size.
    unsafe { QueryFullProcessImageNameW(process.0, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len) }.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

fn app_id_of(process: &Process) -> Option<String> {
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` holds the buffer's size, and afterwards the length with the closing NUL.
    let found = unsafe { GetApplicationUserModelId(process.0, &mut len, Some(PWSTR(buffer.as_mut_ptr()))) };
    found.is_ok().then(|| String::from_utf16_lossy(&buffer[..(len as usize).saturating_sub(1)]))
}

/// Which Store app a frame was drawn for.
fn framed_app(frame: HWND) -> Option<String> {
    /// System.AppUserModel.ID
    const APP_ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
    let window = frame.0 as isize;
    let id = on_shell_thread(|| {
        // SAFETY: plain COM calls on a prepared thread. The value frees itself.
        let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(HWND(window as *mut _)) }.ok()?;
        unsafe { store.GetValue(&APP_ID) }.ok().map(|v| v.to_string())
    });
    id.flatten().filter(|id| id.contains('!'))
}

/// The program behind a window, whatever kind of window it is.
pub fn owner(window: isize) -> Option<OpenWindow> {
    let frame = HWND(window as *mut _);
    let mut id = process_of(frame);
    let mut process = open(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let mut path = path_of(&process)?;
    // Windows draws the frame around many Store apps itself. The app is a window inside it.
    if path.to_ascii_lowercase().ends_with(r"\applicationframehost.exe") {
        let mut inside: Vec<HWND> = vec![];
        // SAFETY: see `collect`.
        let _ = unsafe { EnumChildWindows(Some(frame), Some(collect), LPARAM(&raw mut inside as isize)) };
        let Some(app) = inside.into_iter().map(process_of).find(|p| *p != 0 && *p != id) else {
            // Minimised, the app's window is elsewhere. The frame still knows whose it is, but not the process.
            return Some(OpenWindow { window, process: 0, path, app_id: Some(framed_app(frame)?) });
        };
        id = app;
        process = open(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
        path = path_of(&process)?;
    }
    // Everything from the Store lives in one of these. Asking about the rest only costs time.
    let lower = path.to_ascii_lowercase();
    let packaged = [r"\windowsapps\", r"\systemapps\", r"\immersivecontrolpanel\"].iter().any(|f| lower.contains(f));
    let app_id = if packaged { app_id_of(&process) } else { None };
    Some(OpenWindow { window, process: id, path, app_id })
}

/// What the taskbar shows, without Niwcast.
fn is_app_window(window: HWND) -> bool {
    // SAFETY: a window that has gone meanwhile only makes these fail.
    unsafe {
        let mut class = [0u16; 64];
        let len = GetClassNameW(window, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        IsWindowVisible(window).as_bool()
            && process_of(window) != std::process::id()
            && !GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid())
            && GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            && GetWindowTextLengthW(window) > 0
            && !["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str())
    }
}

fn cloaked(window: HWND) -> u32 {
    let mut cloaked = 0u32;
    // SAFETY: Windows writes four bytes to `cloaked`, and checks the window itself.
    let _ = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    cloaked
}

/// Windows hides what is on another desktop, and also the empty frames that closed Store apps leave behind.
fn on_another_desktop(windows: &[isize]) -> Vec<isize> {
    // SAFETY: plain COM calls, on a prepared thread.
    unsafe {
        let Ok(desktops) = CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL) else { return vec![] };
        let is_away = |w: &&isize| {
            let window = HWND(**w as *mut _);
            cloaked(window) == DWM_CLOAKED_SHELL
                && desktops.IsWindowOnCurrentVirtualDesktop(window).is_ok_and(|here| !here.as_bool())
                && desktops.GetWindowDesktopId(window).is_ok_and(|id| id != GUID::zeroed())
        };
        windows.iter().filter(is_away).copied().collect()
    }
}

pub fn open_windows() -> Vec<OpenWindow> {
    let mut all: Vec<HWND> = vec![];
    // SAFETY: see `collect`.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) };
    all.retain(|w| is_app_window(*w));
    let away: Vec<isize> = all.iter().filter(|w| cloaked(**w) != 0).map(|w| w.0 as isize).collect();
    if !away.is_empty() {
        let elsewhere = on_shell_thread(|| on_another_desktop(&away)).unwrap_or_default();
        all.retain(|w| !away.contains(&(w.0 as isize)) || elsewhere.contains(&(w.0 as isize)));
    }
    all.into_iter().filter_map(|w| owner(w.0 as isize)).collect()
}

/// A window's number may have been given to another since the list was made, so it must still be the same one.
fn still_open(windows: &[OpenWindow]) -> impl Iterator<Item = &OpenWindow> {
    windows.iter().filter(|w| owner(w.window).as_ref() == Some(w))
}

/// The steps are those of Switch Windows, in the crate `navigation`.
pub fn bring_forward(window: &OpenWindow) -> Result<(), String> {
    if still_open(std::slice::from_ref(window)).next().is_none() {
        return Err("that window has closed".into());
    }
    let window = HWND(window.window as *mut _);
    // SAFETY: no pointers involved, and a window that has gone only makes these fail.
    unsafe {
        if IsIconic(window).as_bool() && !ShowWindowAsync(window, SW_RESTORE).as_bool() {
            return Err("Windows refused. The app may be running as administrator".into());
        }
        // Itself, or the dialog it is waiting for.
        let answers = || Some(GetLastActivePopup(window)).filter(|p| IsWindowVisible(*p).as_bool()).unwrap_or(window);
        for _ in 0..3 {
            let _ = SetForegroundWindow(answers());
            for _ in 0..15 {
                if GetForegroundWindow() == answers() {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
    Err("Windows kept it in the background".into())
}

pub fn minimize(window: &OpenWindow) -> Result<(), String> {
    // SAFETY: no pointers involved.
    let done = unsafe { ShowWindowAsync(HWND(window.window as *mut _), SW_MINIMIZE) }.as_bool();
    done.then_some(()).ok_or_else(|| "Windows refused. The app may be running as administrator".into())
}

pub fn close(windows: &[OpenWindow]) -> Result<(), String> {
    let mut refused = false;
    for w in still_open(windows) {
        // SAFETY: no pointers involved.
        refused |= unsafe { PostMessageW(Some(HWND(w.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_err();
    }
    if refused { Err("Windows didn't allow it. The app may be running as administrator.".into()) } else { Ok(()) }
}

pub fn end(windows: &[OpenWindow]) -> Result<(), String> {
    let processes: HashSet<u32> = still_open(windows).filter(|w| !w.is_explorer()).map(|w| w.process).collect();
    let mut refused = false;
    for id in processes {
        // SAFETY: the handle is open.
        let ended = open(id, PROCESS_TERMINATE).is_some_and(|p| unsafe { TerminateProcess(p.0, 1) }.is_ok());
        refused |= !ended;
    }
    if refused { Err("Windows didn't allow it. The app may be running as administrator.".into()) } else { Ok(()) }
}

pub fn close_and_wait(windows: &[OpenWindow], limit: Duration) -> Result<bool, String> {
    let ids: HashSet<u32> = windows.iter().map(|w| w.process).collect();
    // Opened first, so a number given to a new process can't be mistaken for the old one.
    let processes: Vec<Process> = ids.into_iter().filter_map(|id| open(id, PROCESS_SYNCHRONIZE)).collect();
    close(windows)?;
    let end = Instant::now() + limit;
    Ok(processes.iter().all(|p| {
        let left = end.saturating_duration_since(Instant::now()).as_millis() as u32;
        // SAFETY: the handle is open.
        unsafe { WaitForSingleObject(p.0, left) == WAIT_OBJECT_0 }
    }))
}

/// The name a program gives itself, such as `Google Chrome` for `chrome.exe`.
pub fn description(path: &str) -> Option<String> {
    let path = wide(path);
    // SAFETY: the buffer has the size Windows asked for, and what VerQueryValue points at lies inside it.
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(path.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(path.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut found, mut len) = (std::ptr::null_mut::<c_void>(), 0u32);
        let read = VerQueryValueW(data.as_ptr().cast(), w!(r"\VarFileInfo\Translation"), &mut found, &mut len);
        if !read.as_bool() || len < 4 {
            return None;
        }
        let [language, page] = found.cast::<[u16; 2]>().read_unaligned();
        let name = wide(&format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"));
        if !VerQueryValueW(data.as_ptr().cast(), PCWSTR(name.as_ptr()), &mut found, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(found.cast::<u16>(), len as usize));
        Some(text.trim_end_matches('\0').trim().to_owned()).filter(|t| !t.is_empty())
    }
}
