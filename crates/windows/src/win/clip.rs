//! Reads and writes the clipboard.
//!
//! Skips anything marked with the formats Windows documents for this
//! (https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats)
//! and with the older "Clipboard Viewer Ignore" that password managers use.

use super::{image, wide};
use crate::history::MAX_FILES;
use crate::markup;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::thread::sleep;
use std::time::Duration;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::HBITMAP;
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{CF_BITMAP, CF_DIB, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE, WINDOW_EX_STYLE,
    WINDOW_STYLE,
};

/// On our own writes, so putting an entry back doesn't record it again.
const INTERNAL: PCWSTR = w!("Niwcast.Internal");
/// Present in any form, these mean "don't record".
const PRIVATE: [PCWSTR; 2] = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")];
/// Holds a number, where zero means "don't record".
const CAN_INCLUDE: PCWSTR = w!("CanIncludeInClipboardHistory");
const PNG: PCWSTR = w!("PNG");
const MAX_PNG_BYTES: usize = 64 << 20;

pub enum Payload {
    Text(String),
    File(String),
    Png(Vec<u8>),
}

pub enum Content {
    Text(String),
    Files(Vec<String>),
    Image { png: Vec<u8>, size: (u32, u32) },
}

pub struct Read {
    pub content: Content,
    pub source: Option<String>,
}

/// Windows lets two threads of one program open the clipboard together, and then either one closes
/// it for both. This keeps the watcher and a copy from the launcher apart.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

struct Clipboard {
    owner: Option<HWND>,
    _turn: MutexGuard<'static, ()>,
}

impl Clipboard {
    fn open() -> Option<Self> {
        Self::open_as(None)
    }

    /// For writing. SetClipboardData needs the clipboard to have an owner window.
    fn open_to_write() -> Result<Self, String> {
        // SAFETY: destroyed by Drop, on this same thread.
        let owner = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("STATIC"), w!("Niwcast copy"), WINDOW_STYLE(0),
                0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None,
            )
        }
        .map_err(|e| e.message())?;
        Self::open_as(Some(owner)).ok_or_else(|| {
            // SAFETY: created just above.
            let _ = unsafe { DestroyWindow(owner) };
            "another program is using the clipboard".into()
        })
    }

    /// Other programs hold the clipboard for short moments, so try for about a third of a second.
    fn open_as(owner: Option<HWND>) -> Option<Self> {
        let turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        for wait in [0, 5, 10, 20, 40, 80, 160] {
            sleep(Duration::from_millis(wait));
            // SAFETY: closed by Drop.
            if unsafe { OpenClipboard(owner) }.is_ok() {
                return Some(Self { owner, _turn: turn });
            }
        }
        None
    }

    fn format(name: PCWSTR) -> u32 {
        // SAFETY: only called with literals.
        unsafe { RegisterClipboardFormatW(name) }
    }

    fn has(&self, format: u32) -> bool {
        // SAFETY: no pointers involved.
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    }

    fn handle(&self, format: u32) -> Option<HANDLE> {
        if !self.has(format) {
            return None;
        }
        // SAFETY: the clipboard is open. The handle stays Windows' and is only used until it closes.
        unsafe { GetClipboardData(format) }.ok().filter(|h| !h.is_invalid())
    }

    /// Bytes of a memory format, or None if it is missing or longer than `max`.
    fn bytes(&self, format: u32, max: usize) -> Option<Vec<u8>> {
        let memory = HGLOBAL(self.handle(format)?.0);
        // SAFETY: the block is locked while it is read, and read no further than its size.
        unsafe {
            let size = GlobalSize(memory);
            if size == 0 || size > max {
                return None;
            }
            let data = GlobalLock(memory);
            if data.is_null() {
                return None;
            }
            let copy = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
            let _ = GlobalUnlock(memory);
            Some(copy)
        }
    }

    fn is_private(&self) -> bool {
        if PRIVATE.iter().any(|f| self.has(Self::format(*f))) {
            return true;
        }
        let can_include = Self::format(CAN_INCLUDE);
        // A mark that can't be read counts as "no".
        self.has(can_include)
            && self.bytes(can_include, 64).and_then(|b| b.first_chunk::<4>().copied()).is_none_or(|n| n == [0; 4])
    }

    fn text(&self) -> Option<String> {
        // Room for text far over the limit, which `History` then turns down.
        let bytes = self.bytes(CF_UNICODETEXT.0.into(), 64 << 20)?;
        let units: Vec<u16> =
            bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&u| u != 0).collect();
        Some(String::from_utf16_lossy(&units)).filter(|t| !t.trim().is_empty())
    }

    /// For a copy that has neither plain text nor a picture.
    fn formatted_text(&self) -> Option<String> {
        let rtf = self.bytes(Self::format(w!("Rich Text Format")), markup::MAX_RTF_BYTES);
        let html = || self.bytes(Self::format(w!("HTML Format")), markup::MAX_HTML_BYTES);
        rtf.and_then(|r| markup::from_rtf(&r)).or_else(|| markup::from_html(&html()?))
    }

    fn files(&self) -> Vec<String> {
        let Some(handle) = self.handle(CF_HDROP.0.into()) else { return vec![] };
        let drop = HDROP(handle.0);
        // SAFETY: each buffer is as long as DragQueryFileW asked for, plus the NUL.
        unsafe {
            let count = DragQueryFileW(drop, u32::MAX, None).min(MAX_FILES as u32);
            (0..count)
                .map(|n| {
                    let mut buffer = vec![0u16; DragQueryFileW(drop, n, None) as usize + 1];
                    let len = DragQueryFileW(drop, n, Some(&mut buffer)) as usize;
                    String::from_utf16_lossy(&buffer[..len])
                })
                .collect()
        }
    }

    fn picture(&self) -> Option<Picture> {
        let png = self.bytes(Self::format(PNG), MAX_PNG_BYTES);
        if let Some((png, size)) = png.and_then(|p| image::png_size(&p).map(|s| (p, s))) {
            return Some(Picture::Png(png, size));
        }
        // Windows makes this from whichever bitmap format is there.
        let (rgba, size) = image::pixels(HBITMAP(self.handle(CF_BITMAP.0.into())?.0))?;
        Some(Picture::Pixels(rgba, size))
    }

    fn put(&self, format: u32, data: &[u8]) -> Result<(), String> {
        // SAFETY: the block is as large as `data`. Windows owns it once SetClipboardData succeeds.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).map_err(|e| e.message())?;
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err("out of memory".into());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), target.cast(), data.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(format, Some(HANDLE(memory.0))).map_err(|e| {
                let _ = GlobalFree(Some(memory));
                format!("couldn't write to the clipboard: {}", e.message())
            })?;
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open.
        unsafe {
            let _ = CloseClipboard();
            if let Some(owner) = self.owner {
                let _ = DestroyWindow(owner);
            }
        }
    }
}

enum Picture {
    Png(Vec<u8>, (u32, u32)),
    Pixels(Vec<u8>, (u32, u32)),
}

/// Grows with every change to the clipboard.
pub fn change_number() -> u32 {
    // SAFETY: no pointers involved.
    unsafe { GetClipboardSequenceNumber() }
}

/// What is on the clipboard now, or None if it is empty, private, ours, or from an ignored program.
pub fn read(ignored: &[String]) -> Option<Read> {
    let clipboard = Clipboard::open()?;
    if clipboard.has(Clipboard::format(INTERNAL)) || clipboard.is_private() {
        return None;
    }
    // SAFETY: no pointers involved.
    let (owner, front) = unsafe { (GetClipboardOwner().ok().and_then(program), program(GetForegroundWindow())) };
    if [&owner, &front].into_iter().flatten().any(|p| ignored.contains(&p.to_lowercase())) {
        return None;
    }
    // Files first: Explorer adds other formats beside them.
    let mut files = clipboard.files();
    let mut text = clipboard.text();
    // A program that stages a scratch file beside a picture or text means the picture or text.
    let temp = std::env::temp_dir();
    files.retain(|f| !Path::new(f).starts_with(&temp));
    let picture = if text.is_none() { clipboard.picture() } else { None };
    if files.is_empty() && picture.is_none() {
        text = text.or_else(|| clipboard.formatted_text());
    }
    drop(clipboard);

    // Slow work waits until other programs can use the clipboard again.
    files.retain(|f| Path::new(f).exists());
    let content = if !files.is_empty() {
        Content::Files(files)
    } else if let Some(text) = text {
        Content::Text(text)
    } else {
        match picture? {
            Picture::Png(png, size) => Content::Image { png, size },
            Picture::Pixels(mut rgba, size) => {
                image::make_opaque(&mut rgba);
                Content::Image { png: image::encode(&rgba, size)?, size }
            }
        }
    };
    Some(Read { content, source: owner.or(front) })
}

/// File name of the program that owns a window.
fn program(window: HWND) -> Option<String> {
    let mut id = 0;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    // SAFETY: `len` holds the buffer's size, and the process handle is closed.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut id));
        if id == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let named = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        named.ok()?;
    }
    let path = String::from_utf16_lossy(&buffer[..len as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

fn utf16_bytes(s: &str) -> Vec<u8> {
    wide(s).into_iter().flat_map(u16::to_le_bytes).collect()
}

pub fn write(payload: &Payload, internal: bool) -> Result<(), String> {
    // Prepared first, so a failure leaves the clipboard as it was.
    let formats: Vec<(u32, Vec<u8>)> = match payload {
        Payload::Text(text) => vec![(CF_UNICODETEXT.0.into(), utf16_bytes(text))],
        Payload::File(path) => {
            // DROPFILES: offset of the list, a point, two flags (the last says UTF-16), then the list.
            let mut drop = vec![];
            for field in [20u32, 0, 0, 0, 1] {
                drop.extend(field.to_le_bytes());
            }
            drop.extend(utf16_bytes(path));
            drop.extend([0, 0]);
            // The path too, so a text box receives something.
            vec![(CF_HDROP.0.into(), drop), (CF_UNICODETEXT.0.into(), utf16_bytes(path))]
        }
        Payload::Png(png) => {
            let dib = image::png_to_dib(png).ok_or("that image can't be read")?;
            vec![(Clipboard::format(PNG), png.clone()), (CF_DIB.0.into(), dib)]
        }
    };
    let clipboard = Clipboard::open_to_write()?;
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard() }.map_err(|e| e.message())?;
    // The marker goes first, so there is never a moment when the content is there without it.
    if internal {
        clipboard.put(Clipboard::format(INTERNAL), &[1])?;
    }
    formats.iter().try_for_each(|(format, data)| clipboard.put(*format, data))
}

/// Test helper: text carrying one of the "don't record" marks.
#[cfg(test)]
pub fn write_marked(text: &str, mark: &str, value: &[u8]) {
    let clipboard = Clipboard::open_to_write().unwrap();
    unsafe { EmptyClipboard() }.unwrap();
    let mark = wide(mark);
    clipboard.put(Clipboard::format(PCWSTR(mark.as_ptr())), value).unwrap();
    clipboard.put(CF_UNICODETEXT.0.into(), &utf16_bytes(text)).unwrap();
}

/// Test helper: one format alone.
#[cfg(test)]
pub fn write_format(name: PCWSTR, data: &[u8]) {
    let clipboard = Clipboard::open_to_write().unwrap();
    unsafe { EmptyClipboard() }.unwrap();
    clipboard.put(Clipboard::format(name), data).unwrap();
}

/// Test helper: whether files are on the clipboard, and its text, even when we wrote them.
#[cfg(test)]
pub fn read_own() -> (bool, Option<String>) {
    let clipboard = Clipboard::open().unwrap();
    (!clipboard.files().is_empty(), clipboard.text())
}
