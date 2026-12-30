use super::*;
use std::sync::mpsc;
use windows::Win32::UI::WindowsAndMessaging::*;

// Only windows that these tests make are minimized or closed. They show for well under a second.
struct Own {
    handle: isize,
    thread: Option<thread::JoinHandle<()>>,
}
impl Own {
    fn new(title: &str, extra: WINDOW_EX_STYLE, style: WINDOW_STYLE) -> Self {
        let (tx, rx) = mpsc::channel();
        let title = HSTRING::from(title);
        let thread = thread::spawn(move || unsafe {
            let window = CreateWindowExW(extra, windows::core::w!("STATIC"), &title, style, 40, 40, 200, 100, None, None, None, None).unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            tx.send(window.0 as isize).unwrap();
            let mut message = MSG::default();
            while IsWindow(Some(window)).as_bool() && GetMessageW(&mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&message);
            }
        });
        Self { handle: rx.recv().unwrap(), thread: Some(thread) }
    }
}
impl Drop for Own {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.handle as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let _ = self.thread.take().unwrap().join();
    }
}
fn until(test: impl Fn() -> bool) -> bool {
    (0..200).any(|_| test() || { thread::sleep(Duration::from_millis(10)); false })
}

#[test]
fn lists_minimizes_restores_and_closes_its_own_windows() {
    let desk = Windows::default();
    let plain = Own::new("Niwcast test ü", WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW);
    let tool = Own::new("Niwcast test tool", WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW);
    let nameless = Own::new("", WINDOW_EX_STYLE(0), WS_POPUP);
    let find = |handle| desk.sweep(0).into_iter().find(|w| w.handle == handle);

    let open = find(plain.handle).expect("listed");
    assert_eq!((open.title.as_str(), open.minimized, open.process), ("Niwcast test ü", false, std::process::id()));
    assert!(open.key.ends_with(".exe") && open.app.starts_with("niwcast_navigation"), "{open:?}");
    assert!(find(tool.handle).is_none() && find(nameless.handle).is_none());
    assert!(desk.windows().iter().all(|w| w.process != std::process::id()), "its own program's windows are left out");
    assert!(desk.is_open(&open) && !desk.is_open(&Open { process: 1, ..open.clone() }));

    assert_eq!(desk.app_of(plain.handle), Some(open.app.clone()));
    assert_eq!(desk.app_of(0), None);

    desk.minimize(&open).unwrap();
    assert!(until(|| find(plain.handle).is_some_and(|w| w.minimized)));
    // Windows may refuse the front to a test in the background, but the window must come back up.
    let switched = desk.switch_to(&open);
    println!("switching: {switched:?}");
    assert!(until(|| find(plain.handle).is_some_and(|w| !w.minimized)));

    desk.close(&open).unwrap();
    assert!(until(|| !desk.is_open(&open)));
}

#[test]
fn reads_names_and_keys() {
    let explorer = format!("{}\\explorer.exe", std::env::var("SystemRoot").unwrap());
    println!("{:?}", description(&explorer));
    assert!(!name(&explorer).is_empty());
    assert_eq!(name("C:\\nowhere\\Some App.exe"), "Some App");
    let _ = Windows::default().held();
}
