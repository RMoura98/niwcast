//! Everything that calls Windows. Written for Niwcast; Tinycast has no Windows code.

pub mod apps;
pub mod clip;
pub mod drag;
pub mod image;
pub mod layout;
pub mod ocr;
pub mod snap;
pub mod paste;
pub mod programs;
pub mod secret;
pub mod system;
pub mod watch;

#[cfg(test)]
mod tests;

use windows::core::PWSTR;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE};

/// UTF-16 with a closing NUL.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copies a string Windows allocated, then frees it.
pub(crate) fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: the callers pass NUL-terminated strings that the caller of the API must free with CoTaskMemFree.
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        Some(s)
    }
}

/// Runs shell calls on a thread of their own, so the caller's COM setup never matters.
pub(crate) fn on_shell_thread<T: Send>(work: impl FnOnce() -> T + Send) -> Option<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: paired with CoUninitialize on this same thread, after `work` has dropped its objects.
            unsafe {
                if CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_err() {
                    return None;
                }
                let result = work();
                CoUninitialize();
                Some(result)
            }
        })
        .join()
        .ok()
        .flatten()
    })
}
