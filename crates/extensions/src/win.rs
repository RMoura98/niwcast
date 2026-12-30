//! The few Windows calls extensions need that `niwcast-windows` doesn't have.
//! Elsewhere these answer with harmless values, so the crate builds and tests on any system.

#[cfg(windows)]
mod sys {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::{
            SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::{OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE},
        },
    };

    /// Total and free memory in bytes.
    pub fn memory() -> (u64, u64) {
        let mut status = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        match unsafe { GlobalMemoryStatusEx(&mut status) } {
            Ok(()) => (status.ullTotalPhys, status.ullAvailPhys),
            Err(_) => (0, 0),
        }
    }

    /// Seconds since Windows started.
    pub fn uptime() -> f64 {
        unsafe { GetTickCount64() as f64 / 1000.0 }
    }

    /// As Node does it: signal 0 only asks whether the process exists, any other ends it.
    pub fn end_process(pid: u32, signal: i32) -> bool {
        let access = if signal == 0 { PROCESS_QUERY_LIMITED_INFORMATION } else { PROCESS_TERMINATE };
        unsafe {
            let Ok(process) = OpenProcess(access, false, pid) else { return false };
            let done = signal == 0 || TerminateProcess(process, 1).is_ok();
            let _ = CloseHandle(process);
            done
        }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn memory() -> (u64, u64) {
        (8 << 30, 4 << 30)
    }
    pub fn uptime() -> f64 {
        std::fs::read_to_string("/proc/uptime").ok().and_then(|s| s.split(' ').next()?.parse().ok()).unwrap_or(0.0)
    }
}

pub use sys::*;

/// Explorer, the recycle bin and the clipboard formats that plain text doesn't cover.
#[cfg(windows)]
mod shell {
    use std::{ffi::c_void, path::Path, time::Duration};
    use windows::{
        core::{w, PCWSTR, PWSTR},
        Win32::{
            Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND},
            System::{
                DataExchange::{
                    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
                },
                Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE},
                Ole::{CF_HDROP, CF_UNICODETEXT},
                Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION},
            },
            UI::{
                Shell::{
                    DragQueryFileW, SHFileOperationW, ShellExecuteW, DROPFILES, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
                    FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, HDROP, SHFILEOPSTRUCTW,
                },
                WindowsAndMessaging::{GetWindowThreadProcessId, SW_SHOWNORMAL},
            },
        },
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
    }

    fn execute(verb: PCWSTR, file: &str, arguments: Option<&str>) -> Result<(), String> {
        let (file, arguments) = (wide(file), arguments.map(wide));
        let arguments = arguments.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
        let code = unsafe { ShellExecuteW(None, verb, PCWSTR(file.as_ptr()), arguments, PCWSTR::null(), SW_SHOWNORMAL) };
        // Above 32 means it worked.
        if code.0 as usize > 32 { Ok(()) } else { Err("Windows couldn't open it.".into()) }
    }

    /// Opens a file, folder or link, in `app` if one is given.
    pub fn open(target: &str, app: Option<&str>) -> Result<(), String> {
        match app {
            None => execute(w!("open"), target, None),
            Some(app) => execute(w!("open"), app, Some(&quoted(target)?)),
        }
    }

    /// One argument for a program's command line.
    fn quoted(text: &str) -> Result<String, String> {
        if text.contains('"') {
            return Err("The path has characters that are not allowed.".into());
        }
        let tail = text.len() - text.trim_end_matches('\\').len();
        Ok(format!("\"{text}{}\"", "\\".repeat(tail)))
    }

    pub fn open_with(path: &str) -> Result<(), String> {
        execute(w!("openas"), path, None)
    }

    /// Selects the file in its folder.
    pub fn show(path: &Path) -> Result<(), String> {
        let path = quoted(&path.to_string_lossy())?;
        execute(w!("open"), "explorer.exe", Some(&format!("/select,{path}")))
    }

    /// Moves files to the Recycle Bin. Windows asks first if something would be deleted for good.
    pub fn recycle(paths: &[String]) -> Result<(), String> {
        let mut list: Vec<u16> = paths.iter().flat_map(|p| wide(&p.replace('/', "\\"))).collect();
        list.push(0);
        let mut operation = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: PCWSTR(list.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16,
            ..Default::default()
        };
        let code = unsafe { SHFileOperationW(&mut operation) };
        if code == 0 && !operation.fAnyOperationsAborted.as_bool() {
            Ok(())
        } else {
            Err("Windows couldn't move it to the Recycle Bin.".into())
        }
    }

    /// The program that owns a window.
    pub fn program_of(window: isize) -> Option<String> {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(HWND(window as *mut c_void), Some(&mut pid));
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buffer = [0u16; 1024];
            let mut length = buffer.len() as u32;
            let done = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut length);
            let _ = CloseHandle(process);
            done.ok()?;
            Some(String::from_utf16_lossy(&buffer[..length as usize]))
        }
    }

    struct Clipboard;
    impl Clipboard {
        /// Another program may hold it for a moment.
        fn open() -> Result<Self, String> {
            for _ in 0..20 {
                if unsafe { OpenClipboard(None) }.is_ok() {
                    return Ok(Self);
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err("Another program is using the clipboard.".into())
        }
        fn put(&self, format: u32, data: &[u8]) -> Result<(), String> {
            let failed = |_| "Windows refused the clipboard data.".to_owned();
            unsafe {
                let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).map_err(failed)?;
                let target = GlobalLock(memory) as *mut u8;
                if target.is_null() {
                    let _ = GlobalFree(Some(memory));
                    return Err("Windows refused the clipboard data.".into());
                }
                target.copy_from_nonoverlapping(data.as_ptr(), data.len());
                let _ = GlobalUnlock(memory);
                // From here on the memory belongs to Windows.
                if let Err(e) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                    let _ = GlobalFree(Some(memory));
                    return Err(failed(e));
                }
            }
            Ok(())
        }
        /// Keeps this copy out of Windows' and Niwcast's clipboard history.
        fn conceal(&self) -> Result<(), String> {
            let format = unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) };
            self.put(format, &[0, 0, 0, 0])
        }
    }
    impl Drop for Clipboard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    pub fn copy_concealed(text: &str) -> Result<(), String> {
        let clipboard = Clipboard::open()?;
        unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
        // Marked first, so that a listener never sees the text unmarked.
        clipboard.conceal()?;
        clipboard.put(CF_UNICODETEXT.0 as u32, &wide(text).iter().flat_map(|c| c.to_le_bytes()).collect::<Vec<_>>())
    }

    pub fn copy_file(path: &Path, concealed: bool) -> Result<(), String> {
        let clipboard = Clipboard::open()?;
        unsafe { EmptyClipboard() }.map_err(|e| e.to_string())?;
        if concealed {
            clipboard.conceal()?;
        }
        let header = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, fWide: true.into(), ..Default::default() };
        let header = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<DROPFILES>()) };
        let mut data = header.to_vec();
        data.extend(wide(&path.to_string_lossy()).into_iter().chain([0]).flat_map(u16::to_le_bytes));
        clipboard.put(CF_HDROP.0 as u32, &data)
    }

    pub fn clear_clipboard() -> Result<(), String> {
        let _clipboard = Clipboard::open()?;
        unsafe { EmptyClipboard() }.map_err(|e| e.to_string())
    }

    /// The text and the first file on the clipboard.
    pub fn read_clipboard() -> Result<(Option<String>, Option<String>), String> {
        let _clipboard = Clipboard::open()?;
        unsafe {
            let text = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|data| {
                let memory = HGLOBAL(data.0);
                let start = GlobalLock(memory) as *const u16;
                if start.is_null() {
                    return None;
                }
                let units = std::slice::from_raw_parts(start, GlobalSize(memory) / 2);
                let text = String::from_utf16_lossy(units.split(|c| *c == 0).next().unwrap_or(&[]));
                let _ = GlobalUnlock(memory);
                Some(text)
            });
            let file = GetClipboardData(CF_HDROP.0 as u32).ok().and_then(|data| {
                let mut name = vec![0u16; 32768];
                let length = DragQueryFileW(HDROP(data.0), 0, Some(&mut name)) as usize;
                (length > 0).then(|| String::from_utf16_lossy(&name[..length]))
            });
            Ok((text, file))
        }
    }
}

#[cfg(not(windows))]
mod shell {
    use std::path::Path;
    const ONLY: &str = "This works on Windows only.";

    pub fn open(_: &str, _: Option<&str>) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn open_with(_: &str) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn show(_: &Path) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn recycle(_: &[String]) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn program_of(_: isize) -> Option<String> {
        None
    }
    pub fn copy_concealed(_: &str) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn copy_file(_: &Path, _: bool) -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn clear_clipboard() -> Result<(), String> {
        Err(ONLY.into())
    }
    pub fn read_clipboard() -> Result<(Option<String>, Option<String>), String> {
        Err(ONLY.into())
    }
}

pub use shell::*;
