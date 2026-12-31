//! Pages of the Windows Settings app, the counterpart of Tinycast's System Settings entries.
//! Addresses: https://learn.microsoft.com/windows/apps/develop/launch/launch-settings
//! Left out: pages that need special hardware or a company setup, sub-pages, and removed pages.

use serde::Serialize;

const WINDOWS_11: u32 = 22000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPage {
    /// Stable, so it can key favourites and usage counts.
    pub id: String,
    pub name: String,
    /// The part of Settings it belongs to, such as "Privacy". Good as the row's grey label.
    pub section: String,
    /// What Windows calls it in the person's language, as good as the name.
    pub other_names: Vec<String>,
    /// Other words to find it by.
    pub keywords: Vec<String>,
}

#[derive(Clone, Copy, PartialEq)]
enum Needs {
    Any,
    Win10,
    Win11,
    Battery,
}
use Needs::*;

/// Address after `ms-settings:`, name, section, keywords, and where it exists.
type Page = (&'static str, &'static str, &'static str, &'static str, Needs);

#[rustfmt::skip]
const PAGES: &[Page] = &[
    ("display", "Display", "System", "screen monitor resolution scale brightness hdr", Any),
    ("nightlight", "Night Light", "System", "blue light warm screen", Any),
    ("display-advancedgraphics", "Graphics Settings", "System", "gpu video card", Any),
    ("sound", "Sound", "System", "audio volume speaker headphones output input", Any),
    ("apps-volume", "Volume Mixer", "System", "audio app volume", Any),
    ("sound-devices", "Sound Devices", "System", "audio speakers microphones", Any),
    ("notifications", "Notifications", "System", "alerts banners", Any),
    ("quiethours", "Focus Assist", "System", "do not disturb focus", Any),
    ("powersleep", "Power & Sleep", "System", "energy battery screen timeout", Any),
    ("batterysaver", "Battery Saver", "System", "power energy", Battery),
    ("storagesense", "Storage", "System", "disk space drive free up", Any),
    ("storagepolicies", "Storage Sense", "System", "disk cleanup temporary files", Any),
    ("disksandvolumes", "Disks & Volumes", "System", "drive partition format", Win11),
    ("multitasking", "Multitasking", "System", "snap windows virtual desktops alt tab", Any),
    ("tabletmode", "Tablet Mode", "System", "touch", Win10),
    ("project", "Projecting to This PC", "System", "wireless display miracast", Any),
    ("remotedesktop", "Remote Desktop", "System", "rdp", Any),
    ("clipboard", "Clipboard Settings", "System", "copy paste history sync", Any),
    ("about", "About This PC", "System", "version specs computer name ram processor", Any),
    ("bluetooth", "Bluetooth & Devices", "Devices", "pair headphones wireless", Any),
    ("printers", "Printers & Scanners", "Devices", "print scan", Any),
    ("mobile-devices", "Phone Link Settings", "Devices", "android iphone mobile your phone", Any),
    ("camera", "Cameras", "Devices", "webcam", Win11),
    ("mousetouchpad", "Mouse", "Devices", "pointer speed scroll buttons", Any),
    ("devices-touchpad", "Touchpad", "Devices", "trackpad gestures", Any),
    ("typing", "Typing", "Devices", "keyboard autocorrect spelling suggestions", Any),
    ("pen", "Pen & Windows Ink", "Devices", "stylus", Any),
    ("autoplay", "AutoPlay", "Devices", "usb memory card", Any),
    ("usb", "USB", "Devices", "ports", Any),
    ("network-status", "Network & Internet", "Network", "connection ip", Any),
    ("network-wifi", "Wi-Fi", "Network", "wifi wireless wlan", Any),
    ("network-wifisettings", "Known Wi-Fi Networks", "Network", "wifi saved forget password", Any),
    ("network-ethernet", "Ethernet", "Network", "cable wired lan ip dns", Any),
    ("network-vpn", "VPN", "Network", "private tunnel", Any),
    ("network-mobilehotspot", "Mobile Hotspot", "Network", "tethering share internet", Any),
    ("network-airplanemode", "Airplane Mode", "Network", "flight radio", Any),
    ("network-proxy", "Proxy", "Network", "server", Any),
    ("network-advancedsettings", "Advanced Network Settings", "Network", "adapters reset", Win11),
    ("personalization", "Personalization", "Personalization", "customise customize look appearance", Any),
    ("personalization-background", "Background", "Personalization", "wallpaper desktop picture", Any),
    ("personalization-colors", "Colors", "Personalization", "colours dark mode light mode accent transparency", Any),
    ("themes", "Themes", "Personalization", "look desktop icons", Any),
    ("lockscreen", "Lock Screen", "Personalization", "screen saver", Any),
    ("personalization-start", "Start Menu", "Personalization", "pinned recommended", Any),
    ("taskbar", "Taskbar", "Personalization", "tray icons alignment", Any),
    ("fonts", "Fonts", "Personalization", "typeface", Any),
    ("personalization-lighting", "Dynamic Lighting", "Personalization", "rgb keyboard lights", Win11),
    ("appsfeatures", "Installed Apps", "Apps", "uninstall remove programs apps features", Any),
    ("defaultapps", "Default Apps", "Apps", "browser file type association", Any),
    ("startupapps", "Startup Apps", "Apps", "boot login autostart", Any),
    ("optionalfeatures", "Optional Features", "Apps", "windows components", Any),
    ("appsforwebsites", "Apps for Websites", "Apps", "links open", Any),
    ("videoplayback", "Video Playback", "Apps", "hdr streaming", Any),
    ("yourinfo", "Your Info", "Accounts", "account picture profile microsoft", Any),
    ("emailandaccounts", "Email & Accounts", "Accounts", "mail", Any),
    ("signinoptions", "Sign-in Options", "Accounts", "password pin windows hello fingerprint face", Any),
    ("otherusers", "Other Users", "Accounts", "family people add account", Any),
    ("sync", "Windows Backup & Sync", "Accounts", "onedrive settings", Any),
    ("workplace", "Work or School Access", "Accounts", "domain company", Any),
    ("dateandtime", "Date & Time", "Time & Language", "clock time zone", Any),
    ("regionlanguage", "Language", "Time & Language", "keyboard layout input display", Any),
    ("regionformatting", "Region", "Time & Language", "country format", Any),
    ("speech", "Speech", "Time & Language", "voice", Any),
    ("gaming-gamebar", "Game Bar", "Gaming", "xbox controller", Any),
    ("gaming-gamedvr", "Captures", "Gaming", "record screen game dvr clips", Any),
    ("gaming-gamemode", "Game Mode", "Gaming", "performance", Any),
    ("easeofaccess-display", "Text Size", "Accessibility", "bigger font ease of access", Any),
    ("easeofaccess-visualeffects", "Visual Effects", "Accessibility", "animations transparency scroll bars", Win11),
    ("easeofaccess-mousepointer", "Mouse Pointer & Touch", "Accessibility", "cursor size colour", Any),
    ("easeofaccess-cursor", "Text Cursor", "Accessibility", "caret", Any),
    ("easeofaccess-magnifier", "Magnifier", "Accessibility", "zoom", Any),
    ("easeofaccess-colorfilter", "Color Filters", "Accessibility", "colour blind greyscale", Any),
    ("easeofaccess-highcontrast", "Contrast Themes", "Accessibility", "high contrast", Any),
    ("easeofaccess-narrator", "Narrator", "Accessibility", "screen reader", Any),
    ("easeofaccess-audio", "Mono Audio", "Accessibility", "hearing sound", Any),
    ("easeofaccess-closedcaptioning", "Captions", "Accessibility", "subtitles live captions", Any),
    ("easeofaccess-speechrecognition", "Voice Access", "Accessibility", "speech dictation", Any),
    ("easeofaccess-keyboard", "Accessibility Keyboard", "Accessibility", "sticky keys on-screen print screen", Any),
    ("search-permissions", "Search Permissions", "Privacy", "safesearch history", Any),
    ("search", "Searching Windows", "Privacy", "index indexing", Any),
    ("privacy", "Privacy", "Privacy", "general tracking advertising", Any),
    ("privacy-location", "Location Permission", "Privacy", "gps", Any),
    ("privacy-webcam", "Camera Permission", "Privacy", "webcam", Any),
    ("privacy-microphone", "Microphone Permission", "Privacy", "mic recording", Any),
    ("privacy-notifications", "Notification Access", "Privacy", "permission", Any),
    ("privacy-broadfilesystemaccess", "File System Permission", "Privacy", "files access", Any),
    ("privacy-feedback", "Diagnostics & Feedback", "Privacy", "telemetry data", Any),
    ("privacy-activityhistory", "Activity History", "Privacy", "timeline", Any),
    ("windowsupdate", "Windows Update", "Windows Update", "check for updates upgrade", Any),
    ("windowsupdate-history", "Update History", "Windows Update", "uninstall updates", Any),
    ("windowsupdate-options", "Advanced Update Options", "Windows Update", "active hours pause", Any),
    ("windowsupdate-optionalupdates", "Optional Updates", "Windows Update", "drivers", Any),
    ("windowsdefender", "Windows Security", "Security", "antivirus defender firewall virus", Any),
    ("deviceencryption", "Device Encryption", "Security", "bitlocker", Any),
    ("findmydevice", "Find My Device", "Security", "lost", Any),
    ("activation", "Activation", "System", "licence license product key", Any),
    ("troubleshoot", "Troubleshoot", "System", "fix problems", Any),
    ("recovery", "Recovery", "System", "reset this pc advanced startup", Any),
    ("developers", "For Developers", "System", "developer mode sideload", Any),
];

/// `build` is Windows' build number, 22000 and up being Windows 11.
pub(crate) fn available(build: u32, battery: bool, language: &str) -> Vec<SettingsPage> {
    let here = |needs| match needs {
        Any => true,
        Win10 => build < WINDOWS_11,
        Win11 => build >= WINDOWS_11,
        Battery => battery,
    };
    PAGES
        .iter()
        .filter(|p| here(p.4))
        .map(|&(address, name, section, keywords, _)| SettingsPage {
            id: format!("settings:{address}"),
            name: name.into(),
            section: section.into(),
            other_names: crate::settings_names::local(address, language),
            keywords: keywords.split(' ').map(Into::into).collect(),
        })
        .collect()
}

/// What to open for an id, if it is one of ours.
pub(crate) fn address(id: &str) -> Option<String> {
    let wanted = id.strip_prefix("settings:")?;
    PAGES.iter().find(|p| p.0 == wanted).map(|p| format!("ms-settings:{}", p.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_and_names_are_unique() {
        for field in [|p: &Page| p.0, |p: &Page| p.1] {
            assert_eq!(PAGES.iter().map(field).collect::<HashSet<_>>().len(), PAGES.len());
        }
        assert!(PAGES.iter().all(|p| p.0.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')));
    }

    #[test]
    fn follows_the_version_and_the_battery() {
        let has = |build, battery, id: &str| available(build, battery, "").iter().any(|p| p.id == id);
        assert!(has(19045, false, "settings:tabletmode") && !has(22631, false, "settings:tabletmode"));
        assert!(has(22631, false, "settings:camera") && !has(19045, false, "settings:camera"));
        assert!(has(22631, true, "settings:batterysaver") && !has(22631, false, "settings:batterysaver"));
    }

    #[test]
    fn only_listed_pages_have_an_address() {
        assert_eq!(address("settings:bluetooth"), Some("ms-settings:bluetooth".into()));
        assert_eq!(address("settings:bluetooth?x"), None);
        assert_eq!(address("bluetooth"), None);
    }
}
