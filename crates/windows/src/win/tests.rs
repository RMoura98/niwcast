//! Tests against real Windows calls. The ignored ones replace the clipboard, take focus or add a
//! Start menu entry, so they run only when asked for: `cargo test -- --ignored --test-threads=1`

use super::{clip, drag, image, ocr, on_shell_thread, paste, programs, secret, system, wide};
use crate::{icon_png, Dragged, installed_apps, launch, set_clipboard_text, set_clipboard_text_unrecorded, ClipFilter, ClipKind, ClipboardHistory};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, SetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_MENU,
};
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
    // Copying the older one without moving it, for pasting several in a row.
    history.copy_in_place(&first).unwrap();
    assert_eq!((clip::read_own().1.as_deref(), &all(&history)[0].id), (Some("first ✓"), &picture.id));
    // As a file only while its entry is there.
    let shown = history.image_file(&picture.id).unwrap();
    assert_eq!(std::fs::read(&shown).unwrap(), history.image_png(&picture.id).unwrap());
    assert!(history.image_file(&first).is_err() && history.image_file("../history").is_err());

    // What the launcher hands over itself stays out, and a copy with formatted text only comes in.
    set_clipboard_text_unrecorded("🎉").unwrap();
    assert!(!changed(&rx), "an emoji was recorded");
    assert_eq!(clip::read_own().1.as_deref(), Some("🎉"));
    clip::write_format(w!("HTML Format"), b"Version:0.9\r\n<html><body><p>only <b>formatted</b></p></body></html>\0");
    assert!(changed(&rx), "formatted text wasn't recorded");
    assert_eq!(all(&history)[0].text, "only formatted");
    clip::write_format(w!("Rich Text Format"), br"{\rtf1\ansi rich \'e9\par}");
    assert!(changed(&rx), "rich text wasn't recorded");
    assert_eq!(all(&history)[0].text, "rich é");

    // A picture from a backup, whose name must be harmless.
    let png = image::encode(&[0, 255, 0, 255], (1, 1)).unwrap();
    let mut old = picture.clone();
    old.id = "5f00".into();
    history.restore(old.clone(), Some(png.clone()), true).unwrap();
    assert_eq!((history.image_png("5f00").unwrap(), history.get("5f00").unwrap().size), (png.clone(), Some((1, 1))));
    old.id = "5f01".into();
    assert!(history.restore(old.clone(), Some(b"no picture".to_vec()), true).is_err() && history.get("5f01").is_none());
    old.id = "../x".into();
    assert!(history.restore(old, Some(png), true).is_err());
    history.remove_where(|i| i.id == "5f00");
    assert!(history.image_png("5f00").is_none() && history.get("5f00").is_none());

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
    assert!(shown.exists());
    drop(history);
    let history = ClipboardHistory::open(&dir).unwrap();
    assert_eq!(all(&history), before);
    assert!(!shown.exists(), "a readable picture stayed behind");
    history.image_file(&picture.id).unwrap();
    history.clear().unwrap();
    assert_eq!(std::fs::read_dir(dir.join("images")).unwrap().count(), 0);
    assert!(!shown.exists());
    std::fs::remove_dir_all(dir).unwrap();
}

fn on_wine() -> bool {
    std::env::var_os("WINEPREFIX").is_some()
}

/// Black text on white, drawn by Windows.
fn picture_of(text: &str) -> Vec<u8> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let screen = GetDC(None);
        let canvas = CreateCompatibleDC(Some(screen));
        let bitmap = image::Bitmap(CreateCompatibleBitmap(screen, 700, 120));
        let old = SelectObject(canvas, bitmap.0.into());
        let mut area = RECT { left: 0, top: 0, right: 700, bottom: 120 };
        FillRect(canvas, &area, HBRUSH(GetStockObject(WHITE_BRUSH).0));
        let font = CreateFontW(
            48, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, 0,
            w!("Arial"),
        );
        let old_font = SelectObject(canvas, font.into());
        let mut text: Vec<u16> = text.encode_utf16().collect();
        area.left = 30;
        area.top = 30;
        DrawTextW(canvas, &mut text, &mut area, DT_LEFT | DT_SINGLELINE);
        SelectObject(canvas, old_font);
        SelectObject(canvas, old);
        let (mut rgba, size) = image::pixels(bitmap.0).unwrap();
        image::make_opaque(&mut rgba);
        let _ = (DeleteObject(font.into()), DeleteDC(canvas), ReleaseDC(None, screen));
        image::encode(&rgba, size).unwrap()
    }
}

/// One page, with the cross-reference table worked out.
fn pdf_of(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 36 Tf 60 700 Td ({text}) Tj ET");
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".to_owned(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    let mut pdf = String::from("%PDF-1.4\n");
    let mut table = String::from("0000000000 65535 f \n");
    for (n, object) in objects.iter().enumerate() {
        table += &format!("{:010} 00000 n \n", pdf.len());
        pdf += &format!("{} 0 obj{object}endobj\n", n + 1);
    }
    let start = pdf.len();
    pdf += &format!("xref\n0 6\n{table}trailer<</Size 6/Root 1 0 R>>\nstartxref\n{start}\n%%EOF");
    pdf.into_bytes()
}

#[test]
fn reads_text_in_pictures_and_pdfs() {
    let png = picture_of("Invoice number 4217");
    if on_wine() {
        println!("skipped: Wine has no text recognition");
        assert!(ocr::read(&png, false).is_err());
        return;
    }
    let text = ocr::read(&png, false).unwrap();
    assert!(text.contains("Invoice") && text.contains("4217"), "read {text:?}");
    let text = ocr::read(&pdf_of("Quarterly report 2026"), true).unwrap();
    assert!(text.contains("Quarterly") && text.contains("2026"), "read {text:?}");
    assert!(ocr::read(b"junk", false).is_err());
    assert!(ocr::read(b"junk", true).is_err());
}

#[test]
fn settings_pages_fit_this_pc() {
    println!("build {}, battery {}, {} pages", system::build(), system::has_battery(), crate::settings_pages("en-US").len());
    assert!(system::build() >= 10240);
    assert!(crate::open_settings_page("settings:made-up").is_err());
}

/// Needs a couple of seconds without keyboard or mouse input, or it waits longer.
#[test]
#[ignore = "replaces the clipboard"]
fn finds_a_copied_picture_by_its_text() {
    let dir = temp("inside");
    let history = ClipboardHistory::open(&dir).unwrap();
    let (tx, rx) = channel();
    let watcher = history.watch(move || tx.send(()).unwrap()).unwrap();
    clip::write(&clip::Payload::Png(picture_of("Invoice number 4217")), false).unwrap();
    assert!(changed(&rx));
    let id = history.search("", ClipFilter::All)[0].id.clone();
    if !on_wine() {
        assert!(history.search("invoice", ClipFilter::All).is_empty());
        history.set_text_search(true).unwrap();
        let found = (0..300).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            !history.search("invoice", ClipFilter::All).is_empty()
        });
        assert!(found, "not read within 30 seconds");
        assert!(history.text_inside(&id).unwrap().contains("4217"));
        assert!(!std::fs::read(dir.join("recognised.bin")).unwrap().windows(4).any(|w| w == b"4217"));
        history.set_text_search(false).unwrap();
        assert!(history.search("invoice", ClipFilter::All).is_empty());
        history.set_text_search(true).unwrap();
        assert!(!history.search("invoice", ClipFilter::All).is_empty(), "what was read wasn't kept");
    } else {
        history.set_text_search(true).unwrap();
        assert!(history.text_inside(&id).is_err());
    }
    history.remove(&id).unwrap();
    drop((watcher, history));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Windows refuses focus to a program in the background, except while Alt is down.
fn take_focus(window: isize) {
    let alt = |up: bool| {
        let flags = if up { KEYEVENTF_KEYUP } else { Default::default() };
        let ki = KEYBDINPUT { wVk: VK_MENU, dwFlags: flags, ..Default::default() };
        let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) }
    };
    alt(false);
    let _ = unsafe { SetForegroundWindow(windows::Win32::Foundation::HWND(window as *mut _)) };
    alt(true);
}

/// A text box in front, and what it holds once that is `len` characters or five seconds have passed.
fn text_box(len: usize) -> (isize, std::thread::JoinHandle<String>) {
    let (tx, rx) = channel();
    let ui = std::thread::spawn(move || unsafe {
        let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
        let edit = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), style, 50, 50, 300, 100, None, None, None, None);
        let edit = edit.unwrap();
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
            if GetWindowTextW(edit, &mut text) as usize >= len {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let got = GetWindowTextW(edit, &mut text) as usize;
        let _ = DestroyWindow(edit);
        String::from_utf16_lossy(&text[..got])
    });
    let window = rx.recv().unwrap();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        if paste::focused_window() == window {
            break;
        }
        take_focus(window);
    }
    assert_eq!(paste::focused_window(), window, "Windows didn't let the test window take focus");
    (window, ui)
}

#[test]
#[ignore = "opens a window and replaces the clipboard"]
fn pastes_one_after_another() {
    let dir = temp("sequence");
    let history = ClipboardHistory::open(&dir).unwrap();
    let (tx, rx) = channel();
    let watcher = history.watch(move || tx.send(()).unwrap()).unwrap();
    for text in ["A", "B"] {
        set_clipboard_text(text).unwrap();
        assert!(changed(&rx));
    }
    let (window, ui) = text_box(3);
    // Not waited for: the press itself must notice it.
    set_clipboard_text("C").unwrap();
    // A paste with nowhere to go is retried with the same entry.
    assert!(history.paste_next(0).is_err());
    std::thread::sleep(Duration::from_millis(300));
    for _ in 0..3 {
        assert_eq!(history.paste_next(window), Ok(true));
        std::thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(history.paste_next(window), Ok(false));
    assert_eq!(ui.join().unwrap(), "CBA");
    let order: Vec<_> = history.search("", ClipFilter::All).into_iter().map(|i| i.text).collect();
    assert_eq!(order, ["C", "B", "A"]);

    // Plain text turns a file into its path.
    while rx.try_recv().is_ok() {}
    let me = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
    clip::write(&clip::Payload::File(me.clone()), false).unwrap();
    assert!(changed(&rx));
    let id = history.search("", ClipFilter::File)[0].id.clone();
    history.copy_plain(&id).unwrap();
    let now = clip::read_own();
    assert_eq!(now, (false, Some(me)));
    drop((watcher, history));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "opens a window and replaces the clipboard"]
fn pastes_into_the_focused_window() {
    let (window, ui) = text_box(7);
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
    // It starts a program the list already has, but with arguments of its own.
    assert!(app.is_some(), "the shortcut isn't listed");
    assert_eq!(launched, Some(Ok(())));
    assert!(started, "the shortcut didn't start its program");
    assert!(app.unwrap().path.unwrap().eq_ignore_ascii_case(target.to_str().unwrap()));
    let icon = icon.expect("no icon");
    println!("icon: {} bytes, {:?}", icon.len(), image::png_size(&icon));
    // Wine always answers with a 1x1 picture.
    if !on_wine() {
        assert!(image::png_size(&icon).unwrap().0 >= 16);
    }
    let hour_ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 3600;
    assert!(apps.iter().find(|a| a.name == "Niwcast Test Game").expect("the game isn't listed").installed_at > Some(hour_ago));
    assert!(!apps.iter().any(|a| a.name == "Niwcast Test Site"));
}

/// Starts Notepad and waits for its window.
fn notepad() -> (std::process::Child, Vec<crate::OpenWindow>) {
    let child = std::process::Command::new("notepad.exe").spawn().unwrap();
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(50));
        let mine: Vec<_> = programs::open_windows().into_iter().filter(|w| w.process == child.id()).collect();
        if !mine.is_empty() {
            return (child, mine);
        }
    }
    panic!("Notepad has no window");
}

#[test]
#[ignore = "opens Notepad twice and takes focus"]
fn opened_apps_come_forward_and_go_away() {
    let (mut one, first) = notepad();
    let (mut two, second) = notepad();
    let front = || unsafe { GetForegroundWindow() }.0 as isize;
    // SAFETY: only asks about a window.
    let is_away = |w: &crate::OpenWindow| unsafe { IsIconic(windows::Win32::Foundation::HWND(w.window as *mut _)) }.as_bool();
    let done = std::panic::catch_unwind(|| {
        programs::bring_forward(&first[0]).unwrap();
        assert_eq!(front(), first[0].window);
        programs::bring_forward(&second[0]).unwrap();
        assert_eq!(front(), second[0].window);
        assert_eq!(programs::open_windows().iter().find(|w| [one.id(), two.id()].contains(&w.process)), Some(&second[0]));
        programs::minimize(&first[0]).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(is_away(&first[0]) && programs::open_windows().contains(&first[0]));
        programs::bring_forward(&first[0]).unwrap();
        assert!(!is_away(&first[0]));
        assert_eq!(front(), first[0].window);
    });
    programs::end(&first).unwrap();
    programs::end(&second).unwrap();
    let _ = (one.wait(), two.wait());
    assert!(programs::bring_forward(&first[0]).is_err());
    done.unwrap();
}

#[test]
#[ignore = "opens and closes Notepad"]
fn quits_and_force_quits() {
    let (mut child, windows) = notepad();
    let app = crate::App {
        id: "Notepad".into(),
        name: "Notepad".into(),
        kind: crate::AppKind::Desktop,
        path: Some(windows[0].path.to_uppercase()),
        ..Default::default()
    };
    assert!(windows[0].belongs_to(&app) && windows[0].app_id.is_none());
    assert_eq!(programs::owner(windows[0].window).as_ref(), Some(&windows[0]));
    // A list that names the wrong process closes nothing.
    let stale = crate::OpenWindow { process: 4, ..windows[0].clone() };
    programs::end(&[stale.clone()]).unwrap();
    programs::close(&[stale]).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none());
    assert_eq!(programs::close_and_wait(&windows, Duration::from_secs(5)), Ok(true));
    assert!(child.wait().unwrap().success());

    let (mut child, windows) = notepad();
    programs::end(&windows).unwrap();
    assert_eq!(child.wait().unwrap().code(), Some(1));
    assert!(programs::owner(0).is_none());
}

#[test]
fn dragged_entries_carry_their_text() {
    use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::GlobalLock;
    use windows::Win32::System::Ole::{ReleaseStgMedium, CF_HDROP, CF_UNICODETEXT};
    on_shell_thread(|| unsafe {
        let read = |what: &Dragged, format: u16| {
            let shape = FORMATETC { cfFormat: format, dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() };
            let mut medium = drag::data(what).unwrap().GetData(&shape).ok()?;
            let text = PCWSTR(GlobalLock(medium.u.hGlobal).cast()).to_string().unwrap();
            ReleaseStgMedium(&mut medium);
            Some(text)
        };
        let me = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
        assert!(drag::data(&Dragged::File(me)).unwrap().GetData(&FORMATETC { cfFormat: CF_HDROP.0, dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32, ..Default::default() }).is_ok());
        assert!(drag::data(&Dragged::File(r"C:\no\such file".into())).is_err());
        assert!(drag::data(&Dragged::App(r"C:\no\such app.lnk".into())).is_err());
        if on_wine() {
            println!("skipped: Wine's data object takes no text");
            return;
        }
        let url = RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16;
        assert_eq!(read(&Dragged::Text("héllo ✓".into()), CF_UNICODETEXT.0).unwrap(), "héllo ✓");
        assert_eq!(read(&Dragged::Text("héllo".into()), url), None);
        let link = Dragged::Link("https://example.com/a ".into());
        assert_eq!(read(&link, url).unwrap(), "https://example.com/a");
        assert_eq!(read(&link, CF_UNICODETEXT.0).unwrap(), "https://example.com/a ");
    })
    .unwrap();
}
