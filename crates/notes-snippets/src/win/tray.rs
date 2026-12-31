//! The optional notes icon by the clock.
//! Follows Tinycast (AGPL-3.0): Tinycast/Features/Notes/UI/NotesMenuBarController.swift
use niwcast_feature::tr;
use std::{cell::RefCell, sync::mpsc, thread::JoinHandle};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIcon, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, HICON, MF_STRING, MSG, SM_CXSMICON, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WNDCLASSW,
};

const CLASS: PCWSTR = w!("NiwcastNotesTray");
const FROM_ICON: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Picked {
    Toggle,
    Create,
    Search,
}

struct State {
    icon: HICON,
    restarted: u32,
    picked: mpsc::Sender<Picked>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The icon is there as long as this is.
pub struct Tray {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// `picked` runs on a thread of its own, so it may take its time.
    pub fn start(picked: impl Fn(Picked) + Send + 'static) -> Result<Self, String> {
        let (sender, events) = mpsc::channel();
        std::thread::spawn(move || events.into_iter().for_each(picked));
        let (ready, started) = mpsc::channel();
        let thread = std::thread::spawn(move || match open(sender) {
            Ok(window) => {
                let _ = ready.send(Ok(window.0 as isize));
                let mut message = MSG::default();
                // SAFETY: an ordinary message loop on the window's own thread.
                unsafe {
                    while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                        DispatchMessageW(&message);
                    }
                }
                STATE.with(|s| s.take());
            }
            Err(e) => drop(ready.send(Err(e))),
        });
        let window = started.recv().map_err(|_| "The icon couldn't start.".to_owned())??;
        Ok(Self { window, thread: Some(thread) })
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: the window belongs to the thread that is joined next.
        let sent = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(thread)) = (sent, self.thread.take()) {
            let _ = thread.join();
        }
    }
}

fn open(picked: mpsc::Sender<Picked>) -> Result<HWND, String> {
    // SAFETY: the class lives as long as the program, and registering it twice fails harmlessly.
    unsafe {
        let module = GetModuleHandleW(None).map_err(|e| e.message())?;
        let class = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let icon = draw(GetSystemMetrics(SM_CXSMICON).clamp(16, 64))?;
        let restarted = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.set(Some(State { icon, restarted, picked }));
        // Hidden, but not message-only: those don't hear that the taskbar restarted.
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0), CLASS, w!("Niwcast"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(module.into()), None,
        )
        .map_err(|e| e.message())?;
        add(window);
        Ok(window)
    }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: 1, ..Default::default() }
}

/// At sign-in the taskbar may not be there yet. It then announces itself, and this runs again.
fn add(window: HWND) {
    let Some(icon) = STATE.with_borrow(|s| s.as_ref().map(|s| s.icon)) else { return };
    let mut data = data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = FROM_ICON;
    data.hIcon = icon;
    for (to, from) in data.szTip.iter_mut().zip(tr!("Niwcast Notes").encode_utf16()) {
        *to = from;
    }
    // SAFETY: `data` is complete and its size is set.
    let _ = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
}

fn send(picked: Picked) {
    STATE.with_borrow(|s| s.as_ref().map(|s| s.picked.send(picked)));
}

fn menu(window: HWND) {
    // SAFETY: the menu is destroyed here. The window is made the front one first, or the menu wouldn't close by itself.
    let picked = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(menu, MF_STRING, 1, &HSTRING::from(tr!("Create Note")));
        let _ = AppendMenuW(menu, MF_STRING, 2, &HSTRING::from(tr!("Search Notes")));
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let _ = SetForegroundWindow(window);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        picked.0
    };
    match picked {
        1 => send(Picked::Create),
        2 => send(Picked::Search),
        _ => {}
    }
}

unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        FROM_ICON => match l.0 as u32 {
            WM_LBUTTONUP => send(Picked::Toggle),
            WM_RBUTTONUP => menu(window),
            _ => {}
        },
        WM_CLOSE => drop(DestroyWindow(window)),
        WM_DESTROY => {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data(window));
            if let Some(icon) = STATE.with_borrow(|s| s.as_ref().map(|s| s.icon)) {
                let _ = DestroyIcon(icon);
            }
            PostQuitMessage(0);
        }
        _ if STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.restarted != 0 && s.restarted == message)) => add(window),
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}

/// A yellow page with lines, which shows on a dark and on a light taskbar.
fn draw(size: i32) -> Result<HICON, String> {
    const YELLOW: [u8; 3] = [0x00, 0xC6, 0xFF]; // Blue, green, red.
    const INK: [u8; 3] = [0x10, 0x3A, 0x5C];
    let side = size as usize;
    let mut colour = vec![0u8; side * side * 4];
    for (i, pixel) in colour.chunks_exact_mut(4).enumerate() {
        // On a 16 by 16 grid, from the middle of the pixel.
        let at = |n: usize| (n as f32 + 0.5) * 16.0 / size as f32;
        let (x, y) = (at(i % side), at(i / side));
        if !(2.5..13.5).contains(&x) || !(1.0..15.0).contains(&y) {
            continue;
        }
        let line = (5.0..11.0).contains(&x) && [4.0, 7.0, 10.0].iter().any(|top| (*top..top + 1.2).contains(&y));
        pixel[..3].copy_from_slice(if line { &INK } else { &YELLOW });
        pixel[3] = 255;
    }
    // Rows of one-bit pixels, padded to 16 bits. All zero: the alpha above decides.
    let mask = vec![0u8; side.div_ceil(16) * 2 * side];
    // SAFETY: both buffers have the size that `size` and the bit depths ask for.
    unsafe { CreateIcon(None, size, size, 1, 32, mask.as_ptr(), colour.as_ptr()) }.map_err(|e| e.message())
}
