//! Borrowing the clipboard: everything on it is kept, and put back unless someone else copied in the meantime.
use std::{cell::RefCell, thread::sleep, time::Duration, time::Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardFormatNameW,
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjects, PeekMessageW,
    RegisterClassW, HWND_MESSAGE, MSG, PM_REMOVE, QS_ALLINPUT, WINDOW_EX_STYLE, WINDOW_STYLE, WM_RENDERFORMAT, WNDCLASSW,
};

const TEXT: u32 = 13; // CF_UNICODETEXT
const CLASS: PCWSTR = w!("NiwcastClipboardLoan");
/// Niwcast's clipboard history skips anything with this mark.
const INTERNAL: PCWSTR = w!("Niwcast.Internal");
/// Holds this loan's number, to recognise it when putting things back.
const LOAN: PCWSTR = w!("Niwcast.Loan");
/// These keep other histories, Windows' own and its cloud copy from recording a loan.
/// https://learn.microsoft.com/windows/win32/dataxchg/clipboard-formats#cloud-clipboard-and-clipboard-history-formats
const NOT_RECORDED: [(PCWSTR, &[u8]); 4] = [
    (w!("ExcludeClipboardContentFromMonitorProcessing"), &[0]),
    (w!("Clipboard Viewer Ignore"), &[0]),
    (w!("CanIncludeInClipboardHistory"), &[0; 4]),
    (w!("CanUploadToCloudClipboard"), &[0; 4]),
];
/// More than this isn't copied: the loan is refused instead.
const MOST: usize = 256 << 20;

fn named(name: PCWSTR) -> u32 {
    // SAFETY: only called with literals.
    unsafe { RegisterClipboardFormatW(name) }
}

pub fn changes() -> u32 {
    // SAFETY: no arguments.
    unsafe { GetClipboardSequenceNumber() }
}

struct Loan {
    text: Vec<u8>,
    /// When a program first asked for the text.
    read: Option<Instant>,
}

thread_local! {
    static LENT: RefCell<Option<Loan>> = const { RefCell::new(None) };
}

/// Windows asks here for the text the moment a program pastes it, which is how Niwcast knows that it has.
unsafe extern "system" fn answer(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_RENDERFORMAT && wparam.0 == TEXT as usize {
        LENT.with_borrow_mut(|lent| {
            if let Some(loan) = lent {
                let _ = put(TEXT, &loan.text);
                loan.read.get_or_insert_with(Instant::now);
            }
        });
        return LRESULT(0);
    }
    DefWindowProcW(window, message, wparam, lparam)
}

/// The clipboard must be open, or be asking through WM_RENDERFORMAT.
fn put(format: u32, data: &[u8]) -> Result<(), String> {
    // SAFETY: the block is as large as `data`. Windows owns it once SetClipboardData succeeds.
    unsafe {
        let memory = GlobalAlloc(GMEM_MOVEABLE, data.len().max(1)).map_err(|e| e.message())?;
        let room = GlobalLock(memory);
        if room.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), room.cast(), data.len());
        let _ = GlobalUnlock(memory);
        SetClipboardData(format, Some(HANDLE(memory.0))).map_err(|e| {
            let _ = GlobalFree(Some(memory));
            e.message()
        })?;
    }
    Ok(())
}

/// A hidden window that owns the loan. Stays on one thread.
pub struct Desk {
    window: HWND,
}

/// The clipboard, open. Closes when dropped.
struct Open;

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: exists only while the clipboard is open.
        let _ = unsafe { CloseClipboard() };
    }
}

pub struct Saved(Vec<(u32, Vec<u8>)>);

impl Desk {
    pub fn new() -> Result<Self, String> {
        // SAFETY: the class lives as long as the program. Registering it twice fails harmlessly.
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.message())?;
            let class =
                WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
            RegisterClassW(&class);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0), CLASS, w!("Niwcast"), WINDOW_STYLE(0),
                0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(module.into()), None,
            )
            .map_err(|e| e.message())?;
            Ok(Self { window })
        }
    }

    /// Other programs hold the clipboard for short moments, so this tries for about a third of a second.
    fn open(&self) -> Option<Open> {
        [0, 5, 10, 20, 40, 80, 160].into_iter().find_map(|wait| {
            sleep(Duration::from_millis(wait));
            // SAFETY: closed by Open.
            unsafe { OpenClipboard(Some(self.window)) }.ok().map(|_| Open)
        })
    }

    pub fn text(&self) -> Option<String> {
        let _open = self.open()?;
        read_text()
    }

    /// Everything on the clipboard. None if it can't be opened or is too large to keep.
    pub fn save(&self) -> Option<Saved> {
        let _open = self.open()?;
        save()
    }

    /// Offers the text, and nothing of what was there before: a rich editor would prefer the old HTML.
    pub fn lend(&self, text: &str) -> Option<Saved> {
        let _open = self.open()?;
        let saved = save()?;
        let text = text.replace('\n', "\r\n");
        let bytes = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        LENT.set(Some(Loan { text: bytes, read: None }));
        // SAFETY: the clipboard is open and this window owns it. A format without data is asked for later.
        let lent = unsafe { EmptyClipboard() }.is_ok()
            && put(named(INTERNAL), &[1]).is_ok()
            && NOT_RECORDED.iter().all(|(name, value)| put(named(*name), value).is_ok())
            && put(named(LOAN), &std::process::id().to_le_bytes()).is_ok()
            && {
                // The handle is null on purpose, which the call also reports as a failure. So look instead.
                let _ = unsafe { SetClipboardData(TEXT, None) };
                unsafe { IsClipboardFormatAvailable(TEXT) }.is_ok()
            };
        if !lent {
            restore(&saved);
            return None;
        }
        Some(saved)
    }

    /// Waits until the text was read and had a moment to land. False if nobody asked for it.
    pub fn wait_until_read(&self) -> bool {
        let start = Instant::now();
        loop {
            // SAFETY: a normal message loop. It is also what lets Windows call `answer`.
            unsafe {
                MsgWaitForMultipleObjects(None, false, 10, QS_ALLINPUT);
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
            }
            let read = LENT.with_borrow(|l| l.as_ref().and_then(|l| l.read));
            match read {
                // Another program watching the clipboard may read first, so this never returns at once.
                Some(at) if at.elapsed() > Duration::from_millis(150) && start.elapsed() > Duration::from_millis(350) => {
                    return true;
                }
                None if start.elapsed() > Duration::from_secs(2) => return false,
                _ => {}
            }
        }
    }

    /// Puts everything back, unless something else was copied since.
    pub fn end_loan(&self, saved: &Saved) {
        let Some(_open) = self.open() else { return };
        if bytes(named(LOAN)).is_some_and(|b| b.starts_with(&std::process::id().to_le_bytes())) {
            restore(saved);
        }
    }

    /// The text that was just copied, after which everything is put back in the same step.
    pub fn take_copied(&self, saved: &Saved) -> Option<String> {
        let _open = self.open()?;
        let text = read_text();
        restore(saved);
        text
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        LENT.set(None);
        // SAFETY: created by this value, on this thread.
        let _ = unsafe { DestroyWindow(self.window) };
    }
}

/// The clipboard must be open for all of these.
fn bytes(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the handle stays Windows'. The block is locked while it is read, no further than its size.
    unsafe {
        IsClipboardFormatAvailable(format).ok()?;
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        let data = if size == 0 || size > MOST { return None } else { GlobalLock(memory) };
        if data.is_null() {
            return None;
        }
        let copy = std::slice::from_raw_parts(data.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(copy)
    }
}

fn read_text() -> Option<String> {
    let units: Vec<u16> =
        bytes(TEXT)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
    Some(String::from_utf16_lossy(&units)).filter(|t| !t.is_empty())
}

/// Formats whose data isn't plain memory. Windows makes the bitmap again from its other form, CF_DIB.
fn is_memory(format: u32) -> bool {
    // CF_BITMAP, CF_METAFILEPICT, CF_PALETTE, CF_ENHMETAFILE, CF_OWNERDISPLAY and CF_DSP*, then private and GDI ranges.
    if matches!(format, 2 | 3 | 9 | 14 | 0x80..=0x8E) || (0x200..=0x3FF).contains(&format) {
        return false;
    }
    let mut name = [0u16; 64];
    // SAFETY: the buffer's length is passed along. Built-in formats have no name.
    let len = unsafe { GetClipboardFormatNameW(format, &mut name) }.max(0) as usize;
    // These point into the program that copied, and mean nothing once it no longer owns the clipboard.
    !matches!(String::from_utf16_lossy(&name[..len]).as_str(), "DataObject" | "Ole Private Data")
}

fn save() -> Option<Saved> {
    let mut formats = vec![];
    let mut next = 0;
    loop {
        // SAFETY: the clipboard is open.
        next = unsafe { EnumClipboardFormats(next) };
        if next == 0 {
            break;
        }
        formats.push(next);
    }
    // CF_TEXT and CF_OEMTEXT: Windows makes them from the Unicode text.
    let made = |f: u32| matches!(f, 1 | 7) && formats.contains(&TEXT);
    let mut saved = vec![];
    let mut total = 0;
    for format in formats.iter().copied().filter(|f| is_memory(*f) && !made(*f)) {
        if let Some(data) = bytes(format) {
            total += data.len();
            if total > MOST {
                return None;
            }
            saved.push((format, data));
        }
    }
    // Something is there, but none of it can be kept: don't lose it.
    (!saved.is_empty() || formats.is_empty()).then_some(Saved(saved))
}

fn restore(saved: &Saved) {
    // SAFETY: the clipboard is open.
    if unsafe { EmptyClipboard() }.is_err() || saved.0.is_empty() {
        return;
    }
    // Marked, so no history lists the same copy twice.
    let _ = put(named(INTERNAL), &[1]);
    for (name, value) in &NOT_RECORDED[2..] {
        if !saved.0.iter().any(|(f, _)| *f == named(*name)) {
            let _ = put(named(*name), value);
        }
    }
    for (format, data) in &saved.0 {
        let _ = put(*format, data);
    }
}
