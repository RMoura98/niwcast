use super::{keys::Keys, shell};
use crate::{chord::{Binding, Mods}, system::Plan, tap::{Hyper, QuickPress}};
use std::{sync::mpsc, thread::sleep, time::Duration};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

fn press(keys: &[(u16, bool)]) {
    for &(vk, down) in keys {
        let ki = KEYBDINPUT {
            wVk: VIRTUAL_KEY(vk),
            dwFlags: if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP },
            ..Default::default()
        };
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
        sleep(Duration::from_millis(30));
    }
}

fn plan(bindings: &[(&str, &str)], hyper: Option<Hyper>) -> Plan {
    let read = |t| Binding::parse(t, Mods::HYPER).unwrap();
    Plan { bindings: bindings.iter().map(|(c, t)| (c.to_string(), read(t))).collect(), hyper }
}

/// Presses keys for real, so it is not run by default. Takes about 5 seconds.
#[test]
#[ignore = "presses real keys"]
fn shortcuts_taps_and_hyper() {
    let (sender, fired) = mpsc::channel();
    let keys = Keys::start(Box::new(move |c| sender.send(c.to_string()).unwrap())).unwrap();
    let next = || fired.recv_timeout(Duration::from_millis(900)).ok();
    let some = |c: &str| Some(c.to_string());

    let first = [("combo", "Ctrl+Alt+Shift+F9"), ("double", "Double-tap Ctrl"), ("single", "Right Shift")];
    assert!(keys.apply(plan(&first, None)).is_empty());
    let combo = [(0xA2, true), (0xA4, true), (0xA0, true), (0x78, true), (0x78, false), (0xA0, false), (0xA4, false), (0xA2, false)];
    press(&combo);
    assert_eq!(next(), some("combo"));
    press(&[(0xA2, true), (0xA2, false), (0xA2, true), (0xA2, false)]);
    assert_eq!(next(), some("double"));
    // Two quick Ctrl+clicks are no double tap.
    for _ in 0..2 {
        press(&[(0xA2, true)]);
        for flag in [MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP] {
            let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flag, ..Default::default() } } };
            unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
            sleep(Duration::from_millis(20));
        }
        press(&[(0xA2, false)]);
    }
    assert_eq!(next(), None);
    press(&[(0xA1, true), (0xA1, false)]);
    assert_eq!(next(), some("single"));
    // One tap of a key that only has a double tap does nothing.
    press(&[(0xA2, true), (0xA2, false)]);
    assert_eq!(next(), None);

    keys.pause(true);
    press(&combo);
    assert_eq!(next(), None);
    keys.pause(false);
    press(&combo);
    assert_eq!(next(), some("combo"));

    // A second listener stands in for another program that holds the keys.
    let other = Keys::start(Box::new(|_| {})).unwrap();
    assert_eq!(other.apply(plan(&[("mine", "Ctrl+Alt+Shift+F9"), ("free", "Ctrl+Alt+Shift+F10")], None)), ["mine"]);
    drop(other);

    let hyper = Hyper { vk: 0x14, mods: Mods::HYPER, quick_press: QuickPress::Nothing };
    let caps_before = unsafe { GetKeyState(0x14) } & 1;
    assert!(keys.apply(plan(&[("hyper", "Hyper+F9")], Some(hyper))).is_empty());
    press(&[(0x14, true), (0x78, true), (0x78, false), (0x14, false)]);
    assert_eq!(next(), some("hyper"));
    assert_eq!(unsafe { GetKeyState(0x14) } & 1, caps_before);
    for vk in [0x10, 0x11, 0x12, 0x5B] {
        assert!(unsafe { GetAsyncKeyState(vk) } >= 0, "key {vk:#x} is stuck");
    }

    drop(keys);
    press(&combo);
    assert_eq!(next(), None);
}

/// Changes this user's registry and puts it back.
#[test]
#[ignore = "changes the registry for a moment"]
fn start_with_windows() {
    let before = shell::launch_at_login();
    shell::set_launch_at_login(true).unwrap();
    assert!(shell::launch_at_login());
    shell::set_launch_at_login(false).unwrap();
    assert!(!shell::launch_at_login());
    if before {
        shell::set_launch_at_login(true).unwrap();
    }
}

#[test]
fn login_entries() {
    let me = r"C:\Apps\niwcast.exe";
    for entry in [me, r#""C:\Apps\niwcast.exe""#, r#""c:\apps\Niwcast.exe" --at-login"#] {
        assert!(shell::starts(entry, me), "{entry}");
    }
    assert!(!shell::starts(r#""C:\Old\niwcast.exe" --at-login"#, me));
}

#[test]
fn running_programs() {
    let me = std::env::current_exe().unwrap();
    assert!(shell::is_running(&me.file_name().unwrap().to_string_lossy()));
    assert!(!shell::is_running("no-such-program.exe"));
}
