//! Which program a window belongs to, and what to call it.
use crate::{menus::system::Front, win::{self, Process}};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND},
    Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
    UI::WindowsAndMessaging::GetClassNameW,
};

struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        // SAFETY: only made from a handle this file opened.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// None when Windows doesn't say, which is itself a sign of a program with more rights.
fn elevated(process: HANDLE) -> Option<bool> {
    let mut token = HANDLE::default();
    let mut info = TOKEN_ELEVATION::default();
    let mut size = 0;
    // SAFETY: `info` is as large as stated, and the token is closed.
    unsafe {
        OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
        let token = Token(token);
        let room = size_of::<TOKEN_ELEVATION>() as u32;
        GetTokenInformation(token.0, TokenElevation, Some((&raw mut info).cast()), room, &mut size).ok()?;
    }
    Some(info.TokenIsElevated != 0)
}

pub fn is_out_of_reach(process: u32) -> bool {
    // SAFETY: a pseudo handle that needs no closing.
    if elevated(unsafe { GetCurrentProcess() }) == Some(true) {
        return false;
    }
    Process::open(process).is_none_or(|p| elevated(p.0).unwrap_or(true))
}

/// None for no window, the desktop and the taskbar.
pub fn front(desk: &win::Windows, window: HWND) -> Option<Front> {
    let mut class = [0u16; 64];
    // SAFETY: the length comes from the slice.
    let length = unsafe { GetClassNameW(window, &mut class) }.max(0) as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    if class.is_empty() || ["Progman", "WorkerW", "Shell_TrayWnd", "Shell_SecondaryTrayWnd"].contains(&class.as_str()) {
        return None;
    }
    let process = win::process(window);
    let (key, name) = desk.identify(window).unwrap_or_else(|| (String::new(), win::text(window)));
    let path = Process::open(process).and_then(|p| p.path()).unwrap_or_default();
    Some(Front {
        name: if name.trim().is_empty() { "This app".into() } else { name.trim().to_owned() },
        file: path.rsplit('\\').next().unwrap_or_default().to_owned(),
        key,
        own: process == std::process::id(),
    })
}
