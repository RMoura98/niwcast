//! Pasting into the window the user came from.
//! The checks before sending the keys follow Tinycast's `Features/Clipboard/Service/Paster.swift` (AGPL-3.0).

use std::thread::sleep;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL,
    VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT, VK_V,
};
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsWindow, SetForegroundWindow};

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
