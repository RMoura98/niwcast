//! These open a small window, type into it and use the clipboard, so they run only when asked:
//! `cargo test -- --ignored --test-threads=1`. Leave the keyboard and mouse alone for the few seconds they take.
use super::{clipboard::Desk, listen::Listener, OURS};
use crate::{
    text::{Insert, Target, TextBridge, TextError, Typed},
    NOTES_TITLE,
};
use std::{
    sync::mpsc::{self, Receiver},
    thread::{self, sleep},
    time::{Duration, Instant},
};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

struct Field {
    window: isize,
    edit: isize,
}

impl Field {
    /// A window with one text box, on a thread of its own as in another program.
    fn open(style: i32) -> Self {
        let (sender, made) = mpsc::channel();
        thread::spawn(move || unsafe {
            let title = HSTRING::from(NOTES_TITLE);
            let window = CreateWindowExW(
                WS_EX_TOPMOST, w!("STATIC"), PCWSTR(title.as_ptr()), WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100, 100, 500, 300, None, None, None, None,
            )
            .unwrap();
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0), w!("EDIT"), w!(""), WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style as u32),
                0, 0, 480, 250, Some(window), None, None, None,
            )
            .unwrap();
            let _ = SetForegroundWindow(window);
            let _ = SetFocus(Some(edit));
            sender.send((window.0 as isize, edit.0 as isize)).unwrap();
            let mut message = MSG::default();
            while IsWindow(Some(window)).as_bool() && GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        });
        let (window, edit) = made.recv().unwrap();
        let field = Self { window, edit };
        wait(|| super::screen::front_window().0 as isize == window);
        sleep(Duration::from_millis(200));
        field
    }
    fn send(&self, message: u32, a: usize, b: isize) -> isize {
        unsafe { SendMessageW(HWND(self.edit as *mut _), message, Some(WPARAM(a)), Some(LPARAM(b))) }.0
    }
    fn set(&self, text: &str) {
        let text = HSTRING::from(text);
        self.send(WM_SETTEXT, 0, text.as_ptr() as isize);
        self.send(0xB1, text.len(), text.len() as isize); // EM_SETSEL
    }
    fn select(&self, from: usize, to: isize) {
        self.send(0xB1, from, to);
    }
    fn text(&self) -> String {
        let mut buffer = [0u16; 4096];
        let len = self.send(WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
        String::from_utf16_lossy(&buffer[..len as usize])
    }
    fn caret(&self) -> usize {
        (self.send(0xB0, 0, 0) & 0xFFFF) as usize // EM_GETSEL
    }
    fn target(&self) -> Target {
        TextBridge.target_from(self.window).unwrap()
    }
}

impl Drop for Field {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        sleep(Duration::from_millis(200));
    }
}

fn wait(ready: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(4) {
        if ready() {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

/// Presses real keys, as the person would: without Niwcast's own mark.
fn press(text: &str) {
    for c in text.chars() {
        let layout = unsafe { GetKeyboardLayout(0) };
        let code = unsafe { VkKeyScanExW(c as u16, layout) };
        let key = |k: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(k),
                    wScan: unsafe { MapVirtualKeyW(k.into(), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    ..Default::default()
                },
            },
        };
        let (k, shift) = ((code & 0xFF) as u16, code & 0x100 != 0);
        let mut keys = vec![key(k, false), key(k, true)];
        if shift {
            keys.insert(0, key(VK_SHIFT.0, false));
            keys.push(key(VK_SHIFT.0, true));
        }
        unsafe { SendInput(&keys, std::mem::size_of::<INPUT>() as i32) };
        sleep(Duration::from_millis(40));
    }
}

fn copy(text: &str) {
    // Copies the way any program does: through a text box.
    let field = Field::open(0);
    field.set(text);
    field.select(0, -1);
    field.send(WM_COPY, 0, 0);
}

fn clipboard() -> Option<String> {
    Desk::new().unwrap().text()
}

#[test]
#[ignore = "types into a window"]
fn types_and_pastes_and_puts_the_clipboard_back() {
    copy("mine");
    let field = Field::open(ES_MULTILINE | ES_AUTOVSCROLL);
    field.set("ab");
    field.select(1, 1);
    TextBridge.insert(&field.target(), &Insert { text: "Olá 👋()".into(), caret_from_end: Some(1) }).unwrap();
    assert!(wait(|| field.text() == "aOlá 👋()b"), "{}", field.text());
    assert!(wait(|| field.caret() == 8), "{}", field.caret());

    field.select(0, -1);
    let long = "line one\nline two\t".repeat(10);
    TextBridge.insert(&field.target(), &Insert { text: long.clone(), caret_from_end: Some(2) }).unwrap();
    assert!(wait(|| field.text() == long.replace('\n', "\r\n")), "{:?}", field.text());
    assert!(wait(|| field.caret() == long.replace('\n', "\r\n").len() - 2), "{}", field.caret());
    assert_eq!(clipboard().as_deref(), Some("mine"));
}

#[test]
#[ignore = "types into a window"]
fn reads_the_selection_and_puts_the_clipboard_back() {
    copy("mine");
    let field = Field::open(0);
    field.set("some words here");
    field.select(5, 10);
    assert_eq!(TextBridge.read_selection(&field.target(), true).unwrap().as_deref(), Some("words"));
    field.select(3, 3);
    assert_eq!(TextBridge.read_selection(&field.target(), true).unwrap(), None);
    assert_eq!(clipboard().as_deref(), Some("mine"));
    if let Some((before, after)) = TextBridge.caret_context(&field.target()) {
        assert_eq!((before.as_str(), after.as_str()), ("som", "e words here"));
    }
}

/// Copying alone, since Windows usually answers without it.
#[test]
#[ignore = "types into a window"]
fn copying_as_a_fallback() {
    copy("mine");
    let field = Field::open(0);
    field.set("some words here");
    field.select(5, 10);
    let desk = Desk::new().unwrap();
    let saved = desk.save().unwrap();
    let before = super::clipboard::changes();
    super::deliver::press_copy().unwrap();
    assert!(wait(|| super::clipboard::changes() != before));
    assert_eq!(desk.take_copied(&saved).as_deref(), Some("words"));
    assert_eq!(clipboard().as_deref(), Some("mine"));
}

#[test]
#[ignore = "types into a window"]
fn refuses_password_fields_and_closed_windows() {
    let field = Field::open(ES_PASSWORD);
    let target = field.target();
    assert_eq!(TextBridge.insert(&target, &Insert::new("x")), Err(TextError::PasswordField));
    assert_eq!(TextBridge.read_selection(&target, true), Err(TextError::PasswordField));
    assert_eq!(TextBridge.caret_context(&target), None);
    let (listener, heard) = listen();
    press(";sig");
    assert!(heard.recv_timeout(Duration::from_millis(500)).is_err());
    drop((listener, field));
    assert_eq!(TextBridge.insert(&target, &Insert::new("x")), Err(TextError::Closed));
}

fn listen() -> (Listener, Receiver<String>) {
    let (sender, heard) = mpsc::channel();
    let listener = Listener::start(move |h| {
        let typed = Typed { keyword: &h.found.keyword, length: h.found.length, still_wanted: &|| h.is_latest() };
        let done = TextBridge.deliver(&h.target, &Insert::new("Best,\nAna"), Some(&typed));
        let _ = sender.send(format!("{} {done:?}", h.found.snippet));
    })
    .unwrap();
    listener.set_keywords(vec![("sig.md".into(), ";SIG".into())]);
    sleep(Duration::from_millis(200));
    (listener, heard)
}

#[test]
#[ignore = "types into a window"]
fn expands_a_typed_keyword() {
    copy("mine");
    let field = Field::open(ES_MULTILINE);
    let (listener, heard) = listen();
    press("Hi ;xig");
    for _ in 0..3 {
        press("\u{8}");
    }
    press("sig");
    assert_eq!(heard.recv_timeout(Duration::from_secs(5)).unwrap(), "sig.md Ok(())");
    assert!(wait(|| field.text() == "Hi Best,\r\nAna"), "{:?}", field.text());
    assert_eq!(clipboard().as_deref(), Some("mine"));

    // An arrow moves the caret, so what follows isn't the rest of the keyword.
    field.set("");
    press(";s");
    let arrow = |f| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_LEFT, dwFlags: KEYEVENTF_EXTENDEDKEY | f, ..Default::default() } },
    };
    unsafe { SendInput(&[arrow(KEYBD_EVENT_FLAGS(0)), arrow(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32) };
    press("ig");
    assert!(heard.recv_timeout(Duration::from_millis(500)).is_err());

    drop(listener);
    press(";sig");
    assert!(heard.recv_timeout(Duration::from_millis(500)).is_err());
    assert_ne!(OURS, 0);
}

#[test]
#[ignore = "opens a window"]
fn sizes_and_places_the_note_window() {
    use super::note_window::{fit, is_on_screen, is_open, place, to_corner};
    use crate::notes::Place;
    let field = Field::open(0);
    assert!(is_open());
    assert_eq!(fit(400.0).map(f64::round), Some(400.0));
    let now = place().unwrap();
    assert_eq!(now.height.round(), 400.0);
    assert!(is_on_screen(&now) && !is_on_screen(&Place { x: 90_000, ..now.clone() }));
    assert_eq!(fit(10.0).map(f64::round), Some(180.0));
    assert!(fit(5000.0).unwrap() <= 861.0);
    to_corner().unwrap();
    assert!(place().unwrap().x > now.x);
    drop(field);
    assert!(wait(|| !is_open()));
    assert_eq!(fit(400.0), None);
}

#[test]
#[ignore = "shows an icon by the clock"]
fn tray_icon_comes_and_goes() {
    for _ in 0..3 {
        drop(super::tray::Tray::start(|_| {}).unwrap());
    }
}

/// Touches no window, so it isn't left out like the others.
#[test]
fn a_change_in_the_folder_is_heard_once() {
    let folder = crate::files::test_folder();
    let (sender, heard) = mpsc::channel();
    let watch = super::folder_watch::FolderWatch::start(&folder, move || { let _ = sender.send(()); }).unwrap();
    for n in 0..3 {
        std::fs::write(folder.join("a.md"), n.to_string()).unwrap();
    }
    heard.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(heard.recv_timeout(Duration::from_millis(800)).is_err());
    std::fs::write(folder.join("a.md"), "again").unwrap();
    heard.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(watch.watches(&folder) && !watch.watches(&folder.join("other")));
    drop(watch);
    assert!(heard.recv_timeout(Duration::from_secs(5)).is_err());
    assert!(super::folder_watch::FolderWatch::start(&folder.join("none"), || {}).is_err());
    std::fs::remove_dir_all(&folder).unwrap();
}
