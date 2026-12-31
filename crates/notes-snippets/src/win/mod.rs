//! Everything that calls Windows for text and typing. Written for Niwcast.

mod clipboard;
pub mod deliver;
pub mod folder_watch;
pub mod listen;
pub mod note_window;
mod screen;
#[cfg(test)]
mod tests;
pub mod tray;

use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// On the keys Niwcast sends, so the keyword listener can tell them from the person's.
const OURS: usize = 0x4E57_4341;

/// COM for the current thread. UI Automation wants a thread without a message queue of its own.
struct Com;

impl Com {
    fn start() -> Option<Self> {
        // SAFETY: paired with CoUninitialize in Drop, on the same thread: the value isn't Send.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok().then_some(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: see `start`.
        unsafe { CoUninitialize() }
    }
}
