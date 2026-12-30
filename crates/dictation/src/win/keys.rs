//! Which keys are down, and Enter and Esc during a dictation. No keyboard hook, and no key is ever stored.
use std::{
    sync::mpsc::channel,
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT, VK_CONTROL, VK_ESCAPE,
            VK_LCONTROL, VK_RCONTROL, VK_RETURN,
        },
        WindowsAndMessaging::{GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT},
    },
};

/// How often a held key is looked at.
pub const POLL: Duration = Duration::from_millis(20);
/// The first key code after the mouse buttons.
const FIRST_KEY: u16 = 0x08;

pub fn is_down(key: u16) -> bool {
    // SAFETY: reads the state of one key.
    unsafe { GetAsyncKeyState(key as i32) < 0 }
}

/// The keys of the shortcut that is down now. Enter is left out: it picks a command in the panel.
pub fn held_keys() -> Vec<u16> {
    (FIRST_KEY..0xff).filter(|k| *k != VK_RETURN.0 && is_down(*k)).collect()
}

pub fn hold_key(name: &str) -> Option<u16> {
    match name {
        "rightCtrl" => Some(VK_RCONTROL.0),
        "leftCtrl" => Some(VK_LCONTROL.0),
        _ => None,
    }
}

/// Any other key, or a mouse button. Windows reports each Ctrl key a second time as plain Ctrl.
pub fn others_down(key: u16) -> bool {
    (1..0xff).any(|k| k != key && k != VK_CONTROL.0 && is_down(k))
}

/// Takes Esc, and Enter if asked, from every program until it is dropped.
pub struct Keys {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

const ESCAPE: i32 = 1;
const ENTER: i32 = 2;

impl Keys {
    /// `pressed(true)` means Enter, `pressed(false)` Esc.
    pub fn take(enter: bool, pressed: impl Fn(bool) + Send + 'static) -> Self {
        let (ready, is_ready) = channel();
        let thread = thread::spawn(move || {
            // SAFETY: hotkeys without a window belong to this thread, which also reads and frees them.
            unsafe {
                let mut message = MSG::default();
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE); // Makes the queue `drop` posts to.
                // If another program holds one of them, the panel's buttons still work.
                let none = HOT_KEY_MODIFIERS(0);
                let _ = RegisterHotKey(None, ESCAPE, none | MOD_NOREPEAT, VK_ESCAPE.0 as u32);
                if enter {
                    let _ = RegisterHotKey(None, ENTER, none | MOD_NOREPEAT, VK_RETURN.0 as u32);
                }
                let _ = ready.send(GetCurrentThreadId());
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    if message.message == WM_HOTKEY {
                        pressed(message.wParam.0 == ENTER as usize);
                    }
                }
                let _ = UnregisterHotKey(None, ESCAPE);
                if enter {
                    let _ = UnregisterHotKey(None, ENTER);
                }
            }
        });
        Self { thread_id: is_ready.recv().unwrap_or(0), thread: Some(thread) }
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        // SAFETY: the thread has a message queue since before its id was sent, and lives until it is joined here.
        let told = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok();
        if let (true, Some(thread)) = (told, self.thread.take()) {
            let _ = thread.join();
        }
    }
}
