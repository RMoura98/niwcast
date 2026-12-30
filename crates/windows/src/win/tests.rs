//! Tests against real Windows calls. The ignored ones replace the clipboard, take focus or add a
//! Start menu entry, so they run only when asked for: `cargo test -- --ignored --test-threads=1`

use super::{clip, image, on_shell_thread, paste, secret, wide};
use crate::{icon_png, installed_apps, launch, set_clipboard_text, ClipFilter, ClipKind, ClipboardHistory};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::{FOLDERID_Programs, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::*;

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("niwcast-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn changed(rx: &Receiver<()>) -> bool {
    rx.recv_timeout(Duration::from_millis(1500)).is_ok()
}

#[test]
fn encryption_round_trips() {
    let secret = secret::protect(b"hello history").unwrap();
    assert!(!secret.windows(5).any(|w| w == b"hello"));
    assert_eq!(secret::unprotect(&secret).unwrap(), b"hello history");
    assert!(secret::unprotect(b"junk").is_err());
}

#[test]
fn an_unreadable_history_is_set_aside() {
    let dir = temp("bad");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("history.bin"), b"junk").unwrap();
    let history = ClipboardHistory::open(&dir).unwrap();
    assert!(history.search("", ClipFilter::All).is_empty());
    assert!(dir.join("history.unreadable").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "replaces the clipboard"]
fn clipboard_history_end_to_end() {
    let dir = temp("clip");
    let history = ClipboardHistory::open(&dir).unwrap();
    let (tx, rx) = channel();
    let watcher = history.watch(move || tx.send(()).unwrap()).unwrap();
    let all = |h: &ClipboardHistory| h.search("", ClipFilter::All);

    set_clipboard_text("first ✓").unwrap();
    assert!(changed(&rx), "text wasn't recorded");
    assert_eq!(all(&history)[0].text, "first ✓");
    let source = all(&history)[0].source_app.clone().expect("no source program");
    println!("source: {source}");

    // Every "don't record" mark, then proof that the watcher still works.
    clip::write_marked("secret", "ExcludeClipboardContentFromMonitorProcessing", &[0]);
    clip::write_marked("secret", "Clipboard Viewer Ignore", &[0]);
    clip::write_marked("secret", "CanIncludeInClipboardHistory", &0u32.to_le_bytes());
    assert!(!changed(&rx), "a private copy was recorded");
    clip::write_marked("allowed", "CanIncludeInClipboardHistory", &1u32.to_le_bytes());
    assert!(changed(&rx));
    assert_eq!(all(&history).len(), 2);

    history.set_ignored_apps(&[source.to_uppercase()]);
    set_clipboard_text("from an ignored app").unwrap();
    assert!(!changed(&rx), "an ignored app was recorded");
    history.set_ignored_apps(&[]);
    history.set_paused(true);
    set_clipboard_text("while paused").unwrap();
    assert!(!changed(&rx), "recorded while paused");
    history.set_paused(false);

    // Putting an entry back moves it up and isn't recorded again.
    let first = all(&history)[1].id.clone();
    history.copy(&first).unwrap();
    assert!(!changed(&rx), "our own write was recorded");
    assert_eq!(all(&history)[0].id, first);
    assert_eq!(all(&history).len(), 2);

    // An image from pixels only, then copied back and compared.
    let png = image::encode(&[255, 0, 0, 255, 0, 0, 255, 255], (2, 1)).unwrap();
    clip::write(&clip::Payload::Png(png.clone()), false).unwrap();
    assert!(changed(&rx), "image wasn't recorded");
    let picture = all(&history)[0].clone();
    assert_eq!((picture.kind, picture.size), (ClipKind::Image, Some((2, 1))));
    assert_eq!(history.image_png(&picture.id).unwrap(), png);
    clip::write(&clip::Payload::Png(png), false).unwrap();
    assert!(!changed(&rx), "a repeated image was recorded");
    history.copy(&picture.id).unwrap();

    // A file outside the temp folder.
    let me = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
    clip::write(&clip::Payload::File(me.clone()), false).unwrap();
    assert!(changed(&rx), "file wasn't recorded");
    assert_eq!((all(&history)[0].kind, &all(&history)[0].text), (ClipKind::File, &me));

    // Nothing readable on disk, and all of it back after a restart.
    drop(watcher);
    let saved = std::fs::read(dir.join("history.bin")).unwrap();
    assert!(!saved.windows(5).any(|w| w == b"first"));
    let before = all(&history);
    drop(history);
    let history = ClipboardHistory::open(&dir).unwrap();
    assert_eq!(all(&history), before);
    history.clear().unwrap();
    assert_eq!(std::fs::read_dir(dir.join("images")).unwrap().count(), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opens a window and replaces the clipboard"]
fn pastes_into_the_focused_window() {
    let (tx, rx) = channel();
    let ui = std::thread::spawn(move || unsafe {
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), style, 50, 50, 300, 100, None, None, None, None);
        let edit = edit.unwrap();
        let _ = SetForegroundWindow(edit);
        let _ = SetFocus(Some(edit));
        tx.send(edit.0 as isize).unwrap();
        let mut msg = MSG::default();
        let mut text = [0u16; 64];
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let len = GetWindowTextW(edit, &mut text) as usize;
            if len > 0 {
                return String::from_utf16_lossy(&text[..len]);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        String::new()
    });
    let window = rx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    set_clipboard_text("pasted!").unwrap();
    paste::paste_into(window).unwrap();
    assert_eq!(ui.join().unwrap(), "pasted!");
    assert!(paste::paste_into(0).is_err());
}

#[test]
fn only_web_addresses_open() {
    for bad in ["file:///C:/Windows", "calc.exe", "https://", "javascript:alert(1)", ""] {
        assert!(crate::open_url(bad).is_err(), "{bad}");
    }
}

#[test]
#[ignore = "adds a Start menu entry for a moment"]
fn finds_and_launches_a_shortcut() {
    let programs = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) }.unwrap();
    let folder = PathBuf::from(super::take_string(programs).unwrap()).join("Niwcast test");
    std::fs::create_dir_all(&folder).unwrap();
    let link_file = folder.join("Niwcast Test App.lnk");
    // Starting it writes a file, which proves the launch.
    let target = PathBuf::from(std::env::var_os("ComSpec").unwrap());
    let proof = temp("launched");
    let arguments = wide(&format!("/c echo started> \"{}\"", proof.display()));
    on_shell_thread(|| unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        let target = wide(target.to_str().unwrap());
        link.SetPath(PCWSTR(target.as_ptr())).unwrap();
        link.SetArguments(PCWSTR(arguments.as_ptr())).unwrap();
        let file = wide(link_file.to_str().unwrap());
        link.cast::<IPersistFile>().unwrap().Save(PCWSTR(file.as_ptr()), true).unwrap();
    })
    .unwrap();
    std::fs::write(folder.join("Niwcast Test Game.url"), "[InternetShortcut]\r\nURL=steam://rungameid/1\r\n").unwrap();
    std::fs::write(folder.join("Niwcast Test Site.url"), "[InternetShortcut]\r\nURL=https://example.com\r\n").unwrap();
    let apps = installed_apps();
    let app = apps.iter().find(|a| a.name == "Niwcast Test App").cloned();
    let icon = app.as_ref().and_then(|a| icon_png(a, 32));
    let launched = app.as_ref().map(launch);
    for _ in 0..100 {
        if proof.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let started = std::fs::remove_file(&proof).is_ok();
    std::fs::remove_dir_all(&folder).unwrap();
    println!("found {}", apps.len());
    assert_eq!(launched, Some(Ok(())));
    assert!(started, "the shortcut didn't start its program");
    assert!(app.unwrap().path.unwrap().eq_ignore_ascii_case(target.to_str().unwrap()));
    let icon = icon.expect("no icon");
    println!("icon: {} bytes, {:?}", icon.len(), image::png_size(&icon));
    // Wine always answers with a 1x1 picture.
    if std::env::var_os("WINEPREFIX").is_none() {
        assert!(image::png_size(&icon).unwrap().0 >= 16);
    }
    assert!(apps.iter().any(|a| a.name == "Niwcast Test Game"));
    assert!(!apps.iter().any(|a| a.name == "Niwcast Test Site"));
}
