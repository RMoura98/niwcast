//! PDF pages, dragging a file out, the Windows share sheet and the volume box's window.

use super::{on_free_thread, on_thread, wide};
use niwcast_feature::Result;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use windows::core::{h, w, AgileReference, Interface, HSTRING, PCWSTR};
use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::{IStorageItem, StorageFile, StorageFolder};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Com::{IDataObject, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Ole::{IDropSource, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::WinRT::RoGetActivationFactory;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{
    BHID_DataObject, IDataTransferManagerInterop, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, FindWindowExW, GetCursorPos, GetWindowThreadProcessId,
    MsgWaitForMultipleObjects, PeekMessageW, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    HWND_TOPMOST, MSG, PM_REMOVE, QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

type Opened = (String, Option<SystemTime>, PdfDocument);
/// The PDF looked at last, since its pages are asked for one by one.
static PDF: Mutex<Option<Opened>> = Mutex::new(None);

fn pdf<T: Send>(path: &str, work: impl FnOnce(&PdfDocument) -> windows::core::Result<T> + Send) -> Option<T> {
    let stamp = std::fs::metadata(path).ok()?.modified().ok();
    on_free_thread(|| {
        let mut last = PDF.lock().unwrap_or_else(|e| e.into_inner());
        (|| {
            if !matches!(&*last, Some((p, s, _)) if p == path && *s == stamp) {
                *last = None;
                let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
                *last = Some((path.into(), stamp, PdfDocument::LoadFromFileAsync(&file)?.join()?));
            }
            last.as_ref().map(|(_, _, doc)| work(doc)).transpose()
        })()
        .map_err(|e: windows::core::Error| e.message())
    })
    .ok()
    .flatten()
}

/// Lets go of the last PDF, which holds its file open.
pub fn close_pdf() {
    *PDF.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Width and height of each page. `None` for a PDF with a password or a damaged one.
pub fn pdf_pages(path: &str, limit: u32) -> Option<Vec<(f32, f32)>> {
    pdf(path, |doc| {
        (0..doc.PageCount()?.min(limit))
            .map(|n| doc.GetPage(n).and_then(|p| p.Size()).map(|s| (s.Width, s.Height)))
            .collect()
    })
}

pub fn pdf_page(path: &str, page: u32, width: u32) -> Option<Vec<u8>> {
    pdf(path, |doc| {
        let page = doc.GetPage(page)?;
        let options = PdfPageRenderOptions::new()?;
        options.SetDestinationWidth(width.clamp(100, 2400))?;
        let stream = InMemoryRandomAccessStream::new()?;
        page.RenderWithOptionsToStreamAsync(&stream, &options)?.join()?;
        let size = stream.Size()? as u32;
        let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
        reader.LoadAsync(size)?.join()?;
        let mut png = vec![0u8; size as usize];
        reader.ReadBytes(&mut png)?;
        Ok(png)
    })
}

/// Follows the mouse until the button is let go. Only on the thread that owns the windows, with the button down.
/// Copy or link, never move: a drag must not make a file vanish from where it was.
pub fn drag(path: &str) -> Result<bool> {
    let path = wide(path);
    // SAFETY: `path` outlives the calls. Tauri has set up OLE on this thread.
    let effect = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItem>(PCWSTR(path.as_ptr()), None)
            .and_then(|item| item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| SHDoDragDrop(None, &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_LINK))
    };
    effect.map(|e| e != DROPEFFECT_NONE).map_err(|e| format!("The file couldn't be dragged: {}", e.message()))
}

struct Anchor(HWND);
impl Drop for Anchor {
    fn drop(&mut self) {
        // SAFETY: created by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// The share sheet belongs to a window, and the panel hides as soon as it loses focus. So it gets a tiny one of its own,
/// kept until something was shared or five minutes went by. Returns once the sheet is open.
pub fn share(path: &str) -> Result {
    let is_dir = std::path::Path::new(path).is_dir();
    let title = crate::split_path(path).1.to_owned();
    let path = HSTRING::from(path);
    let item: AgileReference<IStorageItem> = on_free_thread(|| {
        let item = if is_dir {
            StorageFolder::GetFolderFromPathAsync(&path).and_then(|o| o.join()).and_then(|f| f.cast())
        } else {
            StorageFile::GetFileFromPathAsync(&path).and_then(|o| o.join()).and_then(|f| f.cast())
        };
        item.and_then(|i| AgileReference::new(&i)).map_err(|e| format!("Windows can't share it: {}", e.message()))
    })?;
    let (tx, opened) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let failed = tx.clone();
        let done = on_thread(COINIT_APARTMENTTHREADED, move || show_share(item, &title, &tx).map_err(|e| e.message()));
        if let Err(e) = done {
            let _ = failed.send(Err(format!("Windows couldn't open the share sheet: {e}")));
        }
    });
    opened.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| Err("Windows didn't open the share sheet.".into()))
}

fn show_share(item: AgileReference<IStorageItem>, title: &str, tx: &std::sync::mpsc::Sender<Result>) -> windows::core::Result<()> {
    let (x, y) = screen(0.5, 1.0, 1.0).unwrap_or((0, 0));
    // SAFETY: plain calls on the thread that owns the window.
    let anchor = Anchor(unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("STATIC"), w!("Niwcast share"), WS_POPUP | WS_VISIBLE, x, y, 1, 1, None, None, None, None,
        )?
    });
    let over = Arc::new(AtomicBool::new(false));
    // SAFETY: the window outlives the manager, and both live on this thread.
    let (interop, manager): (IDataTransferManagerInterop, DataTransferManager) = unsafe {
        let _ = SetForegroundWindow(anchor.0);
        let interop: IDataTransferManagerInterop =
            RoGetActivationFactory(h!("Windows.ApplicationModel.DataTransfer.DataTransferManager"))?;
        let manager = interop.GetForWindow(anchor.0)?;
        (interop, manager)
    };
    let title = HSTRING::from(title);
    let ended = over.clone();
    manager.DataRequested(&TypedEventHandler::new(move |_, args: windows::core::Ref<DataRequestedEventArgs>| {
        let data = args.ok()?.Request()?.Data()?;
        data.Properties()?.SetTitle(&title)?;
        let items: windows_collections::IIterable<IStorageItem> = vec![Some(item.resolve()?)].into();
        data.SetStorageItems(&items, true)?;
        let (a, b) = (ended.clone(), ended.clone());
        data.ShareCompleted(&TypedEventHandler::new(move |_, _| {
            a.store(true, SeqCst);
            Ok(())
        }))?;
        data.ShareCanceled(&TypedEventHandler::new(move |_, _| {
            b.store(true, SeqCst);
            Ok(())
        }))?;
        Ok(())
    }))?;
    // SAFETY: as above.
    unsafe { interop.ShowShareUIForWindow(anchor.0)? };
    let _ = tx.send(Ok(()));
    let start = Instant::now();
    while !over.load(SeqCst) && start.elapsed() < Duration::from_secs(300) {
        let mut message = MSG::default();
        // SAFETY: this thread's own queue.
        unsafe {
            MsgWaitForMultipleObjects(None, false, 500, QS_ALLINPUT);
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

/// Where a box of this size goes on the display with the cursor, centred, `height` down the free part of it.
/// The size is in the page's pixels, the answer in the display's.
pub fn screen(height: f64, w: f64, h: f64) -> Option<(i32, i32)> {
    let mut at = POINT::default();
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let (mut dpi, mut same) = (96, 96);
    // SAFETY: every pointer is to a local.
    unsafe {
        let _ = GetCursorPos(&mut at);
        let monitor = MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
    }
    let (area, scale) = (info.rcWork, f64::from(dpi) / 96.0);
    let place = |from: i32, to: i32, size: f64, part: f64| from + ((f64::from(to - from) - size * scale) * part) as i32;
    Some((place(area.left, area.right, w, 0.5), place(area.top, area.bottom, h, height)))
}

/// Shows one of Niwcast's own windows at a place, or hides it, without giving it the keyboard. False if there is none.
pub fn show_window(title: &str, at: Option<(i32, i32)>) -> bool {
    let title = wide(title);
    let mut window = HWND::default();
    // SAFETY: `title` outlives the calls. Windows of other programs with the same title are skipped.
    unsafe {
        loop {
            window = match FindWindowExW(None, Some(window), None, PCWSTR(title.as_ptr())) {
                Ok(w) if !w.is_invalid() => w,
                _ => return false,
            };
            let mut process = 0;
            GetWindowThreadProcessId(window, Some(&mut process));
            if process == GetCurrentProcessId() {
                break;
            }
        }
        match at {
            Some((x, y)) => SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW).is_ok(),
            None => {
                let _ = ShowWindow(window, SW_HIDE);
                true
            }
        }
    }
}
