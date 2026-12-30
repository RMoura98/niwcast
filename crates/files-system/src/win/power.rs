//! Sleep, shutdown, media keys, theme, disks and Bluetooth.

use super::{on_free_thread, wide};
use crate::system::Action;
use niwcast_feature::Result;
use windows::core::{w, PCWSTR};
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_NOT_ALL_ASSIGNED, HANDLE, LPARAM, WPARAM};
use windows::Win32::Security::{
    AdjustTokenPrivileges, LookupPrivilegeValueW, LUID_AND_ATTRIBUTES, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
    TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, GetDriveTypeW, GetLogicalDrives, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Ioctl::{
    FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_MEDIA_REMOVAL,
};
use windows::Win32::System::Power::{IsPwrHibernateAllowed, SetSuspendState};
use windows::Win32::System::Registry::{
    RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_HYBRID_SHUTDOWN, EWX_LOGOFF, EWX_POWEROFF, EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED,
    SHTDN_REASON_MAJOR_OTHER,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SC_MONITORPOWER, SMTO_ABORTIFHUNG, SMTO_NOTIMEOUTIFNOTHUNG, WM_SETTINGCHANGE,
    WM_SYSCOMMAND,
};

pub fn lock() -> Result {
    // SAFETY: no pointers involved.
    unsafe { LockWorkStation() }.map_err(|e| format!("The PC couldn't be locked: {}", e.message()))
}

fn shutdown_privilege() -> Result {
    let fail = |e: windows::core::Error| format!("Windows didn't allow that: {}", e.message());
    // SAFETY: every pointer is to a local that outlives its call, and the token is closed.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).map_err(fail)?;
        let mut wanted = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }],
        };
        let result = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut wanted.Privileges[0].Luid)
            .and_then(|()| AdjustTokenPrivileges(token, false, Some(&wanted), 0, None, None));
        // It reports success even when it granted nothing.
        let missing = GetLastError() == ERROR_NOT_ALL_ASSIGNED;
        let _ = CloseHandle(token);
        result.map_err(fail)?;
        if missing { Err("Your account isn't allowed to do that.".into()) } else { Ok(()) }
    }
}

pub fn sleep(hibernate: bool) -> Result {
    // SAFETY: no pointers involved.
    unsafe {
        if hibernate && !IsPwrHibernateAllowed() {
            return Err("Hibernation is turned off on this PC.".into());
        }
        shutdown_privilege()?;
        if SetSuspendState(hibernate, false, false) { Ok(()) } else { Err("The PC couldn't go to sleep.".into()) }
    }
}

/// Without any "force" flag, so an app with unsaved work can still stop it.
pub fn end_session(action: Action) -> Result {
    let flags = match action {
        Action::Restart => EWX_REBOOT,
        // What the Start menu does: keeps Fast Startup if it is on.
        Action::ShutDown => EWX_POWEROFF | EWX_HYBRID_SHUTDOWN,
        Action::LogOut => EWX_LOGOFF,
        _ => return Err("That isn't a way to end the session.".into()),
    };
    if action != Action::LogOut {
        shutdown_privilege()?;
    }
    // SAFETY: no pointers involved.
    unsafe { ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED) }.map_err(|e| e.message())
}

pub fn displays_off() {
    // SAFETY: no pointers involved. A hung program can't hold this up.
    unsafe {
        SendMessageTimeoutW(HWND_BROADCAST, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2), SMTO_ABORTIFHUNG, 500, None);
    }
}

pub fn screen_saver() -> Result {
    let path = read_string(w!(r"Control Panel\Desktop"), w!("SCRNSAVE.EXE")).filter(|p| !p.is_empty());
    let path = path.ok_or("No screen saver is chosen in Windows settings.")?;
    std::process::Command::new(path).arg("/s").spawn().map(drop).map_err(|e| format!("The screen saver didn't start: {e}"))
}

pub fn media_key(action: Action) -> Result {
    let key = match action {
        Action::NextTrack => VK_MEDIA_NEXT_TRACK,
        Action::PreviousTrack => VK_MEDIA_PREV_TRACK,
        _ => VK_MEDIA_PLAY_PAUSE,
    };
    let press = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, dwFlags: KEYEVENTF_EXTENDEDKEY | flags, ..Default::default() } },
    };
    let keys = [press(KEYBD_EVENT_FLAGS(0)), press(KEYEVENTF_KEYUP)];
    // SAFETY: the size given is that of one INPUT.
    let sent = unsafe { SendInput(&keys, size_of::<INPUT>() as i32) };
    if sent == 2 { Ok(()) } else { Err("The media key couldn't be sent.".into()) }
}

fn read_string(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: `bytes` is the size of `buffer`.
    let got = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut bytes))
    };
    got.ok().ok()?;
    let end = buffer.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&buffer[..end]))
}

pub fn read_number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut value, mut bytes) = (0u32, 4u32);
    // SAFETY: `value` has the four bytes promised.
    let got = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut bytes))
    };
    got.ok().ok().map(|()| value)
}

pub fn write_number(key: PCWSTR, name: PCWSTR, value: u32) -> Result {
    // SAFETY: `value` has the four bytes promised.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_DWORD.0, Some((&raw const value).cast()), 4) }
        .ok()
        .map_err(|e| e.message())
}

/// Returns whether it is dark now.
pub fn toggle_appearance() -> Result<bool> {
    let key = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let light = u32::from(read_number(key, w!("AppsUseLightTheme")) == Some(0));
    write_number(key, w!("AppsUseLightTheme"), light)?;
    write_number(key, w!("SystemUsesLightTheme"), light)?;
    let what = wide("ImmersiveColorSet");
    // SAFETY: `what` outlives the call, which waits for every window.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize),
            SMTO_ABORTIFHUNG | SMTO_NOTIMEOUTIFNOTHUNG, 200, None,
        );
    }
    Ok(light == 0)
}

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_CDROM: u32 = 5;

/// USB sticks, memory cards and discs. A disk with an open file is left alone and named.
pub fn eject_all() -> Result<String> {
    // SAFETY: no pointers involved.
    let drives = unsafe { GetLogicalDrives() };
    let (mut done, mut busy) = (0, vec![]);
    for letter in (0..26u8).filter(|i| drives & (1 << i) != 0).map(|i| char::from(b'A' + i)) {
        let root = wide(&format!("{letter}:\\"));
        // SAFETY: `root` outlives the call.
        let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
        // An empty card reader or disc drive has nothing to eject.
        if ![DRIVE_REMOVABLE, DRIVE_CDROM].contains(&kind) || std::fs::read_dir(format!("{letter}:\\")).is_err() {
            continue;
        }
        if eject(letter).is_ok() { done += 1 } else { busy.push(format!("{letter}:")) }
    }
    match (done, busy.is_empty()) {
        (0, true) => Ok("No disks to eject".into()),
        (_, false) => Err(format!("{} is in use and wasn't ejected", busy.join(", "))),
        (1, _) => Ok("1 disk ejected".into()),
        (n, _) => Ok(format!("{n} disks ejected")),
    }
}

fn eject(letter: char) -> windows::core::Result<()> {
    const GENERIC_READ_WRITE: u32 = 0xC000_0000;
    let path = wide(&format!(r"\\.\{letter}:"));
    // SAFETY: `path` and the locals outlive the calls, and the handle is closed.
    unsafe {
        let volume = CreateFileW(
            PCWSTR(path.as_ptr()), GENERIC_READ_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0), None,
        )?;
        let mut bytes = 0;
        let mut control = |code: u32, input: Option<&u8>| {
            let size = input.map_or(0, |_| 1);
            DeviceIoControl(volume, code, input.map(|b| std::ptr::from_ref(b).cast()), size, None, 0, Some(&mut bytes), None)
        };
        // The lock fails while any file on it is open, and writes out what is still in memory.
        let result = control(FSCTL_LOCK_VOLUME, None)
            .and_then(|()| control(FSCTL_DISMOUNT_VOLUME, None))
            .and_then(|()| {
                let _ = control(IOCTL_STORAGE_MEDIA_REMOVAL, Some(&0)); // Not every device has a latch.
                control(IOCTL_STORAGE_EJECT_MEDIA, None)
            });
        let _ = CloseHandle(volume);
        result
    }
}

/// Returns whether it is on now.
pub fn toggle_bluetooth() -> Result<bool> {
    on_free_thread(|| {
        let fail = |e: windows::core::Error| format!("Bluetooth couldn't be changed: {}", e.message());
        if Radio::RequestAccessAsync().and_then(|o| o.join()).map_err(fail)? != RadioAccessStatus::Allowed {
            return Err("Windows didn't let Niwcast change Bluetooth. See Settings, Privacy, Radios.".into());
        }
        let radios = Radio::GetRadiosAsync().and_then(|o| o.join()).map_err(fail)?;
        let radio = radios.into_iter().find(|r| r.Kind() == Ok(RadioKind::Bluetooth)).ok_or("This PC has no Bluetooth.")?;
        let on = radio.State().map_err(fail)? != RadioState::On;
        let state = if on { RadioState::On } else { RadioState::Off };
        match radio.SetStateAsync(state).and_then(|o| o.join()).map_err(fail)? {
            RadioAccessStatus::Allowed => Ok(on),
            _ => Err("Windows didn't let Niwcast change Bluetooth.".into()),
        }
    })
}
