//! A hidden window on its own thread that Windows tells about clipboard changes.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetMessageW, PostThreadMessageW, HWND_MESSAGE, MSG,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLIPBOARDUPDATE, WM_QUIT,
};

pub struct Watch {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub fn start(on_update: impl Fn() + Send + 'static) -> Result<Self, String> {
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("clipboard-watch".into())
            .spawn(move || run(ready, on_update))
            .map_err(|e| e.to_string())?;
        let thread_id = started.recv().map_err(|_| "the clipboard watcher stopped early")??;
        Ok(Self { thread_id, thread: Some(thread) })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the thread has a message queue, because it created a window before `start` returned.
        let asked = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok();
        if let Some(thread) = self.thread.take() {
            // Dropped from its own callback, it can't wait for itself.
            if asked && thread.thread().id() != thread::current().id() {
                let _ = thread.join();
            }
        }
    }
}

fn run(ready: mpsc::Sender<Result<u32, String>>, on_update: impl Fn()) {
    // SAFETY: the window is created, used and destroyed on this thread.
    unsafe {
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("STATIC"), w!("Niwcast clipboard"), WINDOW_STYLE(0),
            0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None,
        );
        let window = match window {
            Ok(w) => w,
            Err(e) => {
                let _ = ready.send(Err(e.message()));
                return;
            }
        };
        if let Err(e) = AddClipboardFormatListener(window) {
            let _ = DestroyWindow(window);
            let _ = ready.send(Err(e.message()));
            return;
        }
        let _ = ready.send(Ok(GetCurrentThreadId()));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_CLIPBOARDUPDATE {
                on_update();
            } else {
                DispatchMessageW(&msg);
            }
        }
        let _ = RemoveClipboardFormatListener(window);
        let _ = DestroyWindow(window);
    }
}
