//! Files, windows and the Recycle Bin through the Windows shell.

use super::{on_shell_thread, power, take_string, wide};
use crate::ops::OpenWindow;
use niwcast_feature::Result;
use std::time::Duration;
use windows::core::{w, BOOL, Interface, PCWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, HANDLE, HWND, LPARAM, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, INVALID_FILE_ATTRIBUTES,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileOperation, IFileOpenDialog, IFileOperation, IShellDispatch4, IShellItem, IShellItemImageFactory,
    IShellWindows, IWebBrowser2, SHChangeNotify, SHCreateItemFromParsingName, SHEmptyRecycleBinW, SHOpenFolderAndSelectItems,
    SHParseDisplayName, SHQueryRecycleBinW, Shell, ShellExecuteExW, ShellWindows, DROPFILES, FOFX_RECYCLEONDELETE,
    FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHELLEXECUTEINFOW, SHERB_NOCONFIRMATION,
    SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHQUERYRBINFO, SIGDN_FILESYSPATH, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, PostMessageW, ShowWindowAsync, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL,
    WM_CLOSE, WS_EX_TOOLWINDOW,
};

type WinResult<T> = windows::core::Result<T>;

/// What double-clicking it in File Explorer does. `args` is only for uninstallers.
pub fn open(target: &str, args: &str) -> Result {
    let folder = std::path::Path::new(target).parent().and_then(|p| p.to_str()).unwrap_or("").to_owned();
    let (file, args, folder) = (wide(target), wide(args), wide(&folder));
    let text = |t: &[u16]| if t.len() > 1 { PCWSTR(t.as_ptr()) } else { PCWSTR::null() };
    on_shell_thread(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // NOASYNC because this thread ends right after the call.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: text(&args),
            lpDirectory: text(&folder),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` and the strings it points at outlive the call.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() { "Cancelled.".into() } else { format!("Windows couldn't open it: {}", e.message()) }
        })
    })
}

pub fn reveal(path: &str) -> Result {
    let path = wide(path);
    on_shell_thread(|| {
        let mut item: *mut ITEMIDLIST = std::ptr::null_mut();
        // SAFETY: `path` outlives the calls, and the list is freed.
        unsafe {
            let shown = SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut item, 0, None)
                .and_then(|()| SHOpenFolderAndSelectItems(item, None, 0));
            windows::Win32::System::Com::CoTaskMemFree(Some(item.cast()));
            shown.map_err(|e| format!("File Explorer couldn't show it: {}", e.message()))
        }
    })
}

/// As a file, for File Explorer and mail, and as text, for a terminal. It enters clipboard history like any copy.
pub fn copy_file(path: &str) -> Result {
    let mut drop = vec![0u8; size_of::<DROPFILES>()];
    let header = DROPFILES { pFiles: drop.len() as u32, pt: POINT::default(), fNC: BOOL(0), fWide: BOOL(1) };
    // SAFETY: `drop` is exactly as long as the header, which has no padding.
    unsafe { drop.as_mut_ptr().cast::<DROPFILES>().write_unaligned(header) };
    let text = wide(path);
    drop.extend(text.iter().chain(&[0]).flat_map(|u| u.to_le_bytes()));
    let text: Vec<u8> = text.iter().flat_map(|u| u.to_le_bytes()).collect();

    let busy = "Another program is using the clipboard.";
    let mut waits = [0u64, 10, 20, 40, 80, 160].iter();
    // SAFETY: opened here and closed below. Windows owns each block once SetClipboardData took it.
    unsafe {
        while waits.next().map(|w| std::thread::sleep(Duration::from_millis(*w))).ok_or(busy).map(|()| OpenClipboard(None).is_err())? {}
        let put = |format: u16, bytes: &[u8]| -> WinResult<()> {
            let block = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let at = GlobalLock(block);
            if at.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
            let _ = GlobalUnlock(block);
            SetClipboardData(format.into(), Some(HANDLE(block.0))).map(|_| ())
        };
        let done = EmptyClipboard().and_then(|()| put(CF_HDROP.0, &drop)).and_then(|()| put(CF_UNICODETEXT.0, &text));
        let _ = CloseClipboard();
        done.map_err(|e| format!("The file couldn't be copied: {}", e.message()))
    }
}

pub fn recycle(paths: &[String]) -> Result {
    let paths: Vec<_> = paths.iter().map(|p| wide(p)).collect();
    on_shell_thread(|| {
        // SAFETY: plain COM calls on an initialised thread. The strings outlive them.
        let moved = unsafe {
            (|| -> WinResult<bool> {
                let work: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
                // Windows itself asks if something is too big for the Recycle Bin and would be gone for good.
                work.SetOperationFlags(
                    FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT | FOFX_RECYCLEONDELETE,
                )?;
                for path in &paths {
                    let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)?;
                    work.DeleteItem(&item, None)?;
                }
                work.PerformOperations()?;
                Ok(!work.GetAnyOperationsAborted()?.as_bool())
            })()
        };
        match moved {
            Ok(true) => Ok(()),
            Ok(false) => Err("Not everything was moved. A file may be in use.".into()),
            Err(e) => Err(format!("It couldn't be moved to the Recycle Bin: {}", e.message())),
        }
    })
}

pub fn recycle_bin_items() -> Result<u64> {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: `info` says its own size.
    unsafe { SHQueryRecycleBinW(None, &mut info) }.map_err(|e| format!("The Recycle Bin couldn't be read: {}", e.message()))?;
    Ok(info.i64NumItems.max(0) as u64)
}

pub fn empty_recycle_bin() -> Result {
    on_shell_thread(|| {
        // SAFETY: no path means every drive.
        unsafe { SHEmptyRecycleBinW(None, None, SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND) }
            .map_err(|e| format!("The Recycle Bin couldn't be emptied: {}", e.message()))
    })
}

pub fn toggle_desktop() -> Result {
    on_shell_thread(|| {
        // SAFETY: plain COM calls on an initialised thread.
        unsafe {
            CoCreateInstance::<_, IShellDispatch4>(&Shell, None, CLSCTX_INPROC_SERVER)
                .and_then(|s| s.ToggleDesktop())
                .map_err(|e| e.message())
        }
    })
}

/// Returns whether hidden files show now.
pub fn toggle_hidden_files() -> Result<bool> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");
    let show = power::read_number(key, w!("Hidden")) != Some(1);
    power::write_number(key, w!("Hidden"), if show { 1 } else { 2 })?;
    on_shell_thread(|| {
        // SAFETY: plain COM calls on an initialised thread.
        unsafe {
            SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None);
            // Folder windows already open read the setting again when refreshed.
            if let Ok(list) = CoCreateInstance::<_, IShellWindows>(&ShellWindows, None, CLSCTX_LOCAL_SERVER) {
                for i in 0..list.Count().unwrap_or(0) {
                    if let Ok(window) = list.Item(&VARIANT::from(i)).and_then(|d| d.cast::<IWebBrowser2>()) {
                        let _ = window.Refresh();
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(show)
}

/// What Alt+Tab would show, front to back, without Niwcast.
fn windows() -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the Vec below, which outlives EnumWindows.
        unsafe { (*(list.0 as *mut Vec<HWND>)).push(window) };
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    // SAFETY: as above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all.retain(|w| is_app_window(*w));
    all
}

fn is_app_window(window: HWND) -> bool {
    // SAFETY: a window that has gone meanwhile only makes these fail.
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(window, Some(&mut process));
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        let tool = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        let mut class = [0u16; 64];
        let len = GetClassNameW(window, &mut class).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        IsWindowVisible(window).as_bool()
            && process != std::process::id()
            && cloaked == 0
            && !owned
            && !tool
            && !["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str())
            && !title(window).is_empty()
    }
}

fn title(window: HWND) -> String {
    let mut text = [0u16; 256];
    // SAFETY: the length comes from the slice.
    let len = unsafe { GetWindowTextW(window, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..len])
}

pub fn open_windows() -> Vec<OpenWindow> {
    windows().into_iter().map(|w| OpenWindow { handle: w.0 as isize, title: title(w) }).collect()
}

/// A handle may have been reused since the question was asked, so it must still pass the same test.
pub fn close_windows(windows: &[OpenWindow]) {
    for w in windows.iter().map(|w| HWND(w.handle as *mut _)).filter(|w| is_app_window(*w)) {
        // SAFETY: no pointers involved.
        let _ = unsafe { PostMessageW(Some(w), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

pub fn minimize_others(keep: isize) -> Vec<isize> {
    let others = windows().into_iter().filter(|w| w.0 as isize != keep);
    // SAFETY: no pointers involved.
    others.filter(|w| unsafe { !IsIconic(*w).as_bool() && ShowWindowAsync(*w, SW_MINIMIZE).as_bool() }).map(|w| w.0 as isize).collect()
}

/// Back to front, so the order stays. Returns how many.
pub fn restore(windows: &[isize]) -> usize {
    let windows = windows.iter().rev().map(|w| HWND(*w as *mut _));
    // SAFETY: no pointers involved.
    windows.filter(|w| unsafe { IsWindow(Some(*w)).as_bool() && IsIconic(*w).as_bool() && ShowWindowAsync(*w, SW_RESTORE).as_bool() }).count()
}

pub fn is_online_only(path: &str) -> bool {
    let path = wide(path);
    // SAFETY: `path` outlives the call.
    let attributes = unsafe { GetFileAttributesW(PCWSTR(path.as_ptr())) };
    attributes != INVALID_FILE_ATTRIBUTES && attributes & (FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS).0 != 0
}

pub fn choose_folder(title: &str) -> Option<String> {
    let title = wide(title);
    on_shell_thread(|| {
        // SAFETY: plain COM calls on an initialised thread. Closing the dialog is an error, and gives None.
        unsafe {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?;
            (|| {
                dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
                dialog.SetTitle(PCWSTR(title.as_ptr()))?;
                dialog.Show(None)?;
                dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)
            })()
            .map_err(|e: windows::core::Error| e.message())
            .map(take_string)
        }
    })
    .ok()
    .flatten()
}

/// Pictures, videos and whatever else has a real preview in File Explorer. No icons.
pub fn thumbnail(path: &str, size: u32) -> Option<Vec<u8>> {
    let path = wide(path);
    let size = size.clamp(16, 2048) as i32;
    on_shell_thread(|| {
        // SAFETY: `path` outlives the calls, and the bitmap is ours to delete.
        unsafe {
            let factory: IShellItemImageFactory =
                SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None).map_err(|e| e.message())?;
            let bitmap = factory.GetImage(SIZE { cx: size, cy: size }, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK).map_err(|e| e.message())?;
            let png = png(bitmap);
            let _ = DeleteObject(bitmap.into());
            Ok(png)
        }
    })
    .ok()
    .flatten()
}

fn png(bitmap: HBITMAP) -> Option<Vec<u8>> {
    let mut info = BITMAP::default();
    // SAFETY: the buffers are as large as the sizes given.
    let (mut data, width, height) = unsafe {
        let got = GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast()));
        let (width, height) = (info.bmWidth, info.bmHeight.checked_abs()?);
        if got == 0 || !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return None;
        }
        let mut data = vec![0u8; width as usize * height as usize * 4];
        let mut layout = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let screen = GetDC(None);
        let rows = GetDIBits(screen, bitmap, 0, height as u32, Some(data.as_mut_ptr().cast()), &mut layout, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        if rows != height {
            return None;
        }
        (data, width as u32, height as u32)
    };
    // Photos have no alpha at all. Drawings have colours multiplied by theirs.
    let opaque = data.chunks_exact(4).all(|p| p[3] == 0);
    for p in data.chunks_exact_mut(4) {
        p.swap(0, 2);
        let alpha = u32::from(p[3]);
        if opaque {
            p[3] = 255;
        } else if alpha > 0 {
            p[..3].iter_mut().for_each(|c| *c = (u32::from(*c) * 255 / alpha).min(255) as u8);
        }
    }
    let mut out = vec![];
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&data).ok()?;
    writer.finish().ok()?;
    Some(out)
}
