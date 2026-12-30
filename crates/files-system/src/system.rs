//! The system commands: names, symbols, and which ones ask first.
//! Ported from Tinycast: `Tinycast/Features/SystemActions/Model/{SystemAction,VolumeLevel}.swift` (AGPL-3.0).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    LockScreen,
    Sleep,
    Hibernate,
    SleepDisplays,
    Restart,
    ShutDown,
    LogOut,
    ShowScreenSaver,
    PlayPause,
    NextTrack,
    PreviousTrack,
    ToggleMute,
    ToggleMicrophoneMute,
    VolumeUp,
    VolumeDown,
    SetVolume,
    Volume0,
    Volume25,
    Volume50,
    Volume75,
    Volume100,
    ShowDesktop,
    ToggleAppearance,
    OpenTrash,
    EmptyTrash,
    EjectAllDisks,
    ToggleHiddenFiles,
    HideOthers,
    UnhideAll,
    QuitAllApps,
    ToggleBluetooth,
}

pub struct Info {
    pub action: Action,
    pub id: &'static str,
    pub title: &'static str,
    pub symbol: &'static str,
    pub keywords: &'static [&'static str],
}

use Action::*;

macro_rules! info {
    ($a:ident, $id:literal, $title:literal, $symbol:literal, $($k:literal),*) => {
        Info { action: $a, id: $id, title: $title, symbol: $symbol, keywords: &[$($k),*] }
    };
}

/// Ids follow Tinycast's, so an imported hotkey or favourite can keep its meaning.
pub const ALL: &[Info] = &[
    info!(LockScreen, "lock-screen", "Lock Screen", "lock", "lock pc"),
    info!(Sleep, "sleep", "Sleep", "moon", "suspend", "standby"),
    info!(Hibernate, "hibernate", "Hibernate", "moon",),
    info!(SleepDisplays, "sleep-displays", "Sleep Displays", "display", "turn off screen", "monitor off"),
    info!(Restart, "restart", "Restart", "refresh", "reboot"),
    info!(ShutDown, "shut-down", "Shut Down", "quit", "shutdown", "power off", "turn off"),
    info!(LogOut, "log-out", "Log Out", "logout", "sign out", "log off"),
    info!(ShowScreenSaver, "show-screen-saver", "Show Screen Saver", "screensaver", "screensaver"),
    info!(PlayPause, "play-pause", "Play / Pause", "play", "music", "media"),
    info!(NextTrack, "next-track", "Next Track", "next", "skip song", "media"),
    info!(PreviousTrack, "previous-track", "Previous Track", "previous", "last song", "media"),
    info!(ToggleMute, "toggle-mute", "Toggle Mute", "mute", "unmute", "sound", "silence"),
    info!(ToggleMicrophoneMute, "toggle-microphone-mute", "Toggle Microphone Mute", "micoff", "unmute mic"),
    info!(VolumeUp, "volume-up", "Turn Volume Up", "louder", "louder", "sound"),
    info!(VolumeDown, "volume-down", "Turn Volume Down", "quieter", "quieter", "sound"),
    info!(SetVolume, "set-volume", "Set Volume…", "volume", "sound"),
    info!(Volume0, "volume-0", "Set Volume to 0%", "speaker", "sound"),
    info!(Volume25, "volume-25", "Set Volume to 25%", "volume-low", "sound"),
    info!(Volume50, "volume-50", "Set Volume to 50%", "volume", "sound"),
    info!(Volume75, "volume-75", "Set Volume to 75%", "volume-high", "sound"),
    info!(Volume100, "volume-100", "Set Volume to 100%", "volume-high", "sound"),
    info!(ShowDesktop, "show-desktop", "Show Desktop", "desktop",),
    info!(ToggleAppearance, "toggle-system-appearance", "Toggle System Appearance", "contrast", "dark mode", "light mode", "theme"),
    info!(OpenTrash, "open-trash", "Open Recycle Bin", "trash", "trash"),
    info!(EmptyTrash, "empty-trash", "Empty Recycle Bin", "trash-empty", "trash"),
    info!(EjectAllDisks, "eject-all-disks", "Eject All Disks", "eject", "usb", "safely remove"),
    info!(ToggleHiddenFiles, "toggle-hidden-files", "Toggle Hidden Files", "eyeoff", "show hidden", "explorer"),
    info!(HideOthers, "hide-all-apps-except-frontmost", "Minimize All Windows Except the Active One", "minimize", "hide others"),
    info!(UnhideAll, "unhide-all-hidden-apps", "Restore Minimized Windows", "window", "unhide"),
    info!(QuitAllApps, "quit-all-apps", "Quit All Applications", "close", "close all windows"),
    info!(ToggleBluetooth, "toggle-bluetooth", "Toggle Bluetooth", "bluetooth",),
];

pub fn find(id: &str) -> Option<&'static Info> {
    ALL.iter().find(|i| i.id == id)
}

/// The question for actions that end the session. Emptying the bin and closing windows count first.
pub fn question(action: Action) -> Option<(&'static str, &'static str)> {
    const UNSAVED: &str = "Applications with unsaved changes may ask you to save.";
    match action {
        Restart => Some(("Restart your PC?", UNSAVED)),
        ShutDown => Some(("Shut down your PC?", UNSAVED)),
        LogOut => Some(("Log out now?", UNSAVED)),
        _ => None,
    }
}

/// 20 steps of 5%, so every level is round. A device may store a level slightly off.
pub fn stepped(level: f32, up: bool) -> f32 {
    let line = (level.clamp(0.0, 1.0) * 20.0).round() + if up { 1.0 } else { -1.0 };
    (line / 20.0).clamp(0.0, 1.0)
}

/// `50` or `50%`.
pub fn percent(text: &str) -> Option<f32> {
    let digits = text.trim();
    let value: f32 = digits.strip_suffix('%').unwrap_or(digits).trim().parse().ok()?;
    (0.0..=100.0).contains(&value).then_some(value / 100.0)
}

pub fn preset(action: Action) -> Option<f32> {
    Some(match action {
        Volume0 => 0.0,
        Volume25 => 0.25,
        Volume50 => 0.5,
        Volume75 => 0.75,
        Volume100 => 1.0,
        _ => return None,
    })
}

#[test]
fn volume_levels() {
    assert_eq!(stepped(0.5, true), 0.55);
    assert_eq!(stepped(0.52, false), 0.45);
    assert_eq!((stepped(0.0, false), stepped(1.0, true)), (0.0, 1.0));
    assert_eq!(percent(" 50 % "), Some(0.5));
    assert!(percent("101").is_none() && percent("NaN").is_none() && percent("").is_none());
}
