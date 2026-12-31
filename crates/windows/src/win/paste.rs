//! Pasting into the window the user came from.
//! The checks before sending the keys follow Tinycast's `Features/Clipboard/Service/Paster.swift` (AGPL-3.0).

use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, ICON_BIG, IMAGE_ICON, IsWindow, LR_SHARED, LWA_ALPHA, LoadImageW,
    SPI_GETCLIENTAREAANIMATION, SendMessageW, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
    SystemParametersInfoW, WM_SETICON, WS_EX_LAYERED,
};
use windows::core::{BOOL, PCWSTR};

pub fn round_corners(window: isize) {
    let round = DWMWCP_ROUND;
    // SAFETY: Windows reads four bytes from `round`, and checks the window itself.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(window as _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        )
    };
}

pub fn see_through(window: isize, solid: u8) {
    let window = HWND(window as _);
    // SAFETY: these only change how the window is drawn. A window that is gone makes the calls fail.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        if style & WS_EX_LAYERED.0 as isize == 0 {
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
        }
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), solid, LWA_ALPHA);
    }
}

pub fn cloak(window: isize, on: bool) {
    let on = BOOL::from(on);
    // SAFETY: Windows reads four bytes from `on`, and checks the window itself.
    let _ = unsafe { DwmSetWindowAttribute(HWND(window as _), DWMWA_CLOAK, (&raw const on).cast(), size_of_val(&on) as u32) };
}

pub fn animations_on() -> bool {
    let mut on = BOOL(1);
    // SAFETY: Windows writes four bytes to `on`.
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()) };
    on.as_bool()
}

pub fn next_frame() {
    // SAFETY: it only waits.
    if unsafe { DwmFlush() }.is_err() {
        sleep(Duration::from_millis(16));
    }
}

/// Windows doesn't animate the opening of a window without a title bar today. This keeps it so.
pub fn never_animate(window: isize) {
    let still = 1i32;
    // SAFETY: Windows reads four bytes from `still`, and checks the window itself.
    let _ = unsafe {
        DwmSetWindowAttribute(
            HWND(window as _),
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const still).cast(),
            size_of_val(&still) as u32,
        )
    };
}

pub fn set_large_icon(window: isize) {
    // Tauri's build script gives the program's icon this number.
    let icon = PCWSTR(32512 as _);
    // SAFETY: the icon is shared, so Windows frees it. A window that is gone makes the call fail.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        // Larger than any taskbar at usual scales, so Windows only ever makes it smaller.
        if let Ok(icon) = LoadImageW(Some(module.into()), icon, IMAGE_ICON, 64, 64, LR_SHARED) {
            SendMessageW(HWND(window as _), WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(icon.0 as isize)));
        }
    }
}

pub fn focused_window() -> isize {
    // SAFETY: no pointers involved.
    unsafe { GetForegroundWindow() }.0 as isize
}

fn key(key: VIRTUAL_KEY, up: bool) -> INPUT {
    let flags = if up { KEYEVENTF_KEYUP } else { Default::default() };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: flags, ..Default::default() } },
    }
}

pub fn paste_into(window: isize) -> Result<(), String> {
    let target = HWND(window as *mut _);
    // SAFETY: a stale window handle is harmless to these calls, and the inputs are a valid slice.
    unsafe {
        if window == 0 || !IsWindow(Some(target)).as_bool() {
            return Err("the window to paste into has closed".into());
        }
        let copied = GetClipboardSequenceNumber();
        let _ = SetForegroundWindow(target);
        for _ in 0..30 {
            if GetForegroundWindow() == target {
                break;
            }
            sleep(Duration::from_millis(10));
        }
        // Being in front comes slightly before accepting keys.
        sleep(Duration::from_millis(80));
        if GetForegroundWindow() != target {
            return Err("couldn't switch back to the window to paste into".into());
        }
        if GetClipboardSequenceNumber() != copied {
            return Err("something else was copied before the paste".into());
        }
        // Keys still held from the launcher shortcut would turn Ctrl+V into something else.
        let mut inputs: Vec<INPUT> = [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            .filter(|k| GetAsyncKeyState(k.0.into()) < 0)
            .map(|k| key(k, true))
            .collect();
        inputs.extend([key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)]);
        if SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) as usize != inputs.len() {
            return Err("Windows refused the paste. The other program may be running as administrator".into());
        }
    }
    Ok(())
}
