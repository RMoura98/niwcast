//! Reads the selection, and types or pastes. Each call runs on a thread of its own, because of COM and the
//! clipboard's window.
use super::{
    clipboard::{changes, Desk},
    screen::{self, BeforeCaret, Reader},
    OURS,
};
use crate::text::{can_be_typed, Borrowing, Insert, Target, TextError, Typed};
use std::{thread::sleep, time::Duration};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_RWIN,
    VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn on_thread<T: Send>(work: impl FnOnce() -> Result<T, TextError> + Send) -> Result<T, TextError> {
    std::thread::scope(|s| s.spawn(work).join())
        .unwrap_or_else(|_| Err(TextError::Failed("it stopped unexpectedly".into())))
}

pub fn front() -> Option<Target> {
    screen::describe(screen::front_window())
}

pub fn describe(window: isize) -> Option<Target> {
    screen::describe(HWND(window as *mut _))
}

pub fn clipboard_text() -> Option<String> {
    on_thread(|| Ok(Desk::new().ok().and_then(|d| d.text()))).ok().flatten()
}

fn in_front(target: &Target) -> bool {
    screen::front_window().0 as isize == target.window
}

/// Checks the target and brings it to the front.
fn prepare(target: &Target, reader: &Reader) -> Result<(), TextError> {
    let window = HWND(target.window as *mut _);
    // SAFETY: a stale handle is harmless here. The process id tells a reused one apart.
    if !unsafe { IsWindow(Some(window)) }.as_bool() || screen::process_of(window) != target.process_id {
        return Err(TextError::Closed);
    }
    if screen::is_out_of_reach(target.process_id) {
        return Err(TextError::Elevated);
    }
    if !in_front(target) {
        // SAFETY: as above.
        let _ = unsafe { SetForegroundWindow(window) };
        for _ in 0..40 {
            if in_front(target) {
                break;
            }
            sleep(ms(10));
        }
        // Being in front comes slightly before accepting keys.
        sleep(ms(80));
    }
    safe_now(target, reader)
}

fn safe_now(target: &Target, reader: &Reader) -> Result<(), TextError> {
    if !in_front(target) {
        return Err(TextError::FocusMoved);
    }
    if reader.is_password() { Err(TextError::PasswordField) } else { Ok(()) }
}

fn event(key: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OURS };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

fn press(key: VIRTUAL_KEY) -> [INPUT; 2] {
    // Without this flag, Insert and the arrows are the ones on the number pad.
    let kind = if key == VK_INSERT || key == VK_LEFT { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
    [event(key, 0, kind), event(key, 0, kind | KEYEVENTF_KEYUP)]
}

fn with_control(key: VIRTUAL_KEY) -> [INPUT; 4] {
    let [down, up] = press(key);
    let [control, release] = press(VK_CONTROL);
    [control, down, up, release]
}

fn type_out(text: &str) -> impl Iterator<Item = INPUT> + '_ {
    let key = VIRTUAL_KEY(0);
    text.encode_utf16()
        .flat_map(move |u| [event(key, u, KEYEVENTF_UNICODE), event(key, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])
}

/// In one call, so nothing the person types lands in between.
fn send(keys: &[INPUT]) -> Result<(), TextError> {
    if keys.is_empty() {
        return Ok(());
    }
    // SAFETY: a valid slice and the true size of its items.
    let sent = unsafe { SendInput(keys, std::mem::size_of::<INPUT>() as i32) } as usize;
    if sent == keys.len() { Ok(()) } else { Err(TextError::Elevated) }
}

/// Keys still held from a shortcut would turn Ctrl+V into something else. Gives the person a moment to let go.
fn release_modifiers() -> Vec<INPUT> {
    let held = || {
        [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
            .into_iter()
            // SAFETY: no pointers involved.
            .filter(|k| unsafe { GetAsyncKeyState(k.0.into()) } < 0)
            .collect::<Vec<_>>()
    };
    for _ in 0..40 {
        if held().is_empty() {
            return vec![];
        }
        sleep(ms(10));
    }
    let held = held();
    let mut keys = vec![];
    if held.iter().any(|k| [VK_MENU, VK_LWIN, VK_RWIN].contains(k)) {
        // Alt or the Windows key let go on its own opens a menu. Another key in between prevents that.
        keys.extend(press(VK_CONTROL));
    }
    keys.extend(held.into_iter().map(|k| event(k, 0, KEYEVENTF_KEYUP)));
    keys
}

pub fn read_selection(target: &Target, allow_copy: bool) -> Result<Option<String>, TextError> {
    on_thread(|| {
        let reader = Reader::new();
        prepare(target, &reader)?;
        match reader.selection() {
            Some(s) if !s.text.is_empty() => return Ok(Some(s.text)),
            Some(s) if s.reliable => return Ok(None),
            _ if !allow_copy => return Ok(None),
            _ => {}
        }

        let desk = Desk::new().map_err(TextError::Failed)?;
        let keys = release_modifiers();
        let _borrowing = Borrowing::new();
        let saved = desk.save().ok_or(TextError::ClipboardBusy)?;
        let before = changes();
        safe_now(target, &reader)?;
        // Ctrl+Insert copies like Ctrl+C, but doesn't stop a command running in a terminal.
        send(&keys.into_iter().chain(with_control(VK_INSERT)).collect::<Vec<_>>())?;
        for _ in 0..40 {
            sleep(ms(15));
            if changes() != before {
                return Ok(desk.take_copied(&saved));
            }
        }
        Ok(None)
    })
}

pub fn caret_context(target: &Target) -> Option<(String, String)> {
    on_thread(|| {
        let reader = Reader::new();
        safe_now(target, &reader)?;
        Ok(reader.around_caret(512))
    })
    .ok()
    .flatten()
}

/// The keyword listener hears a key before the program does, so an early mismatch may just be early.
fn check_keyword(reader: &Reader, typed: &Typed) -> Result<(), TextError> {
    let mut last = BeforeCaret::Unknown;
    for _ in 0..10 {
        sleep(ms(5));
        last = reader.before_caret(typed.keyword, typed.length);
        if !matches!(last, BeforeCaret::Differs { .. }) {
            return Ok(());
        }
    }
    // Browsers and editors built on them can be behind or wrong about this. Other programs aren't.
    if matches!(last, BeforeCaret::Differs { reliable: true }) { Err(TextError::Cancelled) } else { Ok(()) }
}

pub fn insert(target: &Target, insert: &Insert, typed: Option<&Typed>) -> Result<(), TextError> {
    on_thread(|| {
        let reader = Reader::new();
        prepare(target, &reader)?;
        if let Some(typed) = typed {
            check_keyword(&reader, typed)?;
        }
        let mut keys = release_modifiers();
        for _ in 0..typed.map_or(0, |t| t.length) {
            keys.extend(press(VK_BACK));
        }
        let back = insert.caret_from_end.unwrap_or(0).min(5000);
        let caret = || (0..back).flat_map(|_| press(VK_LEFT)).collect::<Vec<_>>();
        let go = || {
            safe_now(target, &reader)?;
            if typed.is_none_or(|t| (t.still_wanted)()) { Ok(()) } else { Err(TextError::Cancelled) }
        };

        if can_be_typed(&insert.text) {
            go()?;
            keys.extend(type_out(&insert.text));
            keys.extend(caret());
            return send(&keys);
        }

        let desk = Desk::new().map_err(TextError::Failed)?;
        let _borrowing = Borrowing::new();
        let saved = desk.lend(&insert.text).ok_or(TextError::ClipboardBusy)?;
        keys.extend(with_control(VK_V));
        let pasted = go().and_then(|_| send(&keys)).and_then(|_| {
            if desk.wait_until_read() { Ok(()) } else { Err(TextError::Failed("the program didn't take the text".into())) }
        });
        desk.end_loan(&saved);
        pasted?;
        if back > 0 && in_front(target) {
            send(&caret())?;
        }
        Ok(())
    })
}

#[cfg(test)]
pub fn press_copy() -> Result<(), TextError> {
    send(&with_control(VK_INSERT))
}
