use super::*;
use std::sync::mpsc::{Receiver, Sender};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{LPARAM, LRESULT, WPARAM},
        UI::{Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
    },
};

// Only a window that these tests make is read and pressed. It shows for well under a second.
struct Own {
    window: isize,
    heard: Receiver<(u32, usize)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

unsafe extern "system" fn answer(window: HWND, message: u32, first: WPARAM, second: LPARAM) -> LRESULT {
    unsafe {
        let tell = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Sender<(u32, usize)>;
        if [WM_COMMAND, WM_MENUCOMMAND, WM_INITMENU].contains(&message) && !tell.is_null() {
            let _ = (*tell).send((message, first.0));
        }
        if message == WM_INITMENUPOPUP {
            // As many apps do: greys out what can't be used now, and fills a menu in only when it is needed.
            let menu = HMENU(first.0 as *mut _);
            let _ = EnableMenuItem(menu, 12, MF_BYCOMMAND | MF_GRAYED);
            if GetMenuItemCount(Some(menu)) == 0 {
                let _ = AppendMenuW(menu, MF_STRING, 30, w!("letter.txt"));
            }
        }
        DefWindowProcW(window, message, first, second)
    }
}

fn own(by_position: bool) -> Own {
    let (ready, window) = mpsc::channel();
    let (tell, heard) = mpsc::channel();
    let thread = std::thread::spawn(move || unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(answer), lpszClassName: w!("NiwcastMenuTest"), ..Default::default() };
        RegisterClassW(&class);
        let add = |menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
            AppendMenuW(menu, flags, id, PCWSTR(HSTRING::from(text).as_ptr())).unwrap();
        };
        let (bar, file, recent, edit) = (CreateMenu().unwrap(), CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap(), CreatePopupMenu().unwrap());
        add(file, MF_STRING, 10, "&New\tCtrl+N");
        add(file, MF_STRING, 11, "Save && &Close");
        add(file, MF_STRING, 12, "Re&vert");
        add(file, MF_SEPARATOR, 0, "");
        add(file, MF_POPUP, recent.0 as usize, "&Recent");
        add(edit, MF_STRING | MF_GRAYED, 20, "&Undo\tCtrl+Z");
        add(edit, MF_STRING, 21, "&Größe ändern...");
        add(bar, MF_POPUP, file.0 as usize, "&File");
        add(bar, MF_POPUP, edit.0 as usize, "&Edit");
        add(bar, MF_STRING, 40, "&Help");
        if by_position {
            let style = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, dwStyle: MNS_NOTIFYBYPOS, ..Default::default() };
            SetMenuInfo(bar, &style).unwrap();
        }
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0), w!("NiwcastMenuTest"), w!("Niwcast menu test"), WS_OVERLAPPEDWINDOW, 40, 40, 300, 160, None, Some(bar), None, None,
        )
        .unwrap();
        let tell = Box::new(tell);
        SetWindowLongPtrW(window, GWLP_USERDATA, (&raw const *tell) as isize);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        ready.send(window.0 as isize).unwrap();
        let mut message = MSG::default();
        while IsWindow(Some(window)).as_bool() && GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    });
    Own { window: window.recv().unwrap(), heard, thread: Some(thread) }
}
impl Drop for Own {
    fn drop(&mut self) {
        // SAFETY: no pointers involved.
        let _ = unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        let _ = self.thread.take().unwrap().join();
    }
}

fn soon() -> Instant {
    Instant::now() + READING
}
fn items(own: &Own) -> Vec<Item> {
    menu::collect(&classic::read(hwnd(own.window), soon()))
}
fn paths(own: &Own) -> Vec<String> {
    items(own).iter().map(Item::path).collect()
}
fn next(own: &Own, wanted: u32) -> usize {
    loop {
        let (message, value) = own.heard.recv_timeout(Duration::from_secs(5)).expect("the window hears of it");
        if message == wanted {
            return value;
        }
    }
}

#[test]
fn reads_a_classic_menu_bar_as_it_would_open() {
    let own = own(false);
    assert_eq!(paths(&own), ["File → New", "File → Save & Close", "File → Recent → letter.txt", "Edit → Größe ändern...", "Help"]);
    assert_eq!(items(&own)[0].keys, ["Ctrl", "N"]);
    next(&own, WM_INITMENU);
}

#[test]
fn presses_the_entry_that_was_picked() {
    let own = own(false);
    for (item, id) in items(&own).iter().zip([10, 11, 30, 21, 40]) {
        let found = classic::find(hwnd(own.window), item, soon()).expect("found again");
        classic::press(&found).unwrap();
        assert_eq!(next(&own, WM_COMMAND), id, "{}", item.path());
    }
    let gone = Item { title: "Revert".into(), parents: vec!["File".into()], keys: vec![], opens: false };
    assert!(classic::find(hwnd(own.window), &gone, soon()).is_none(), "greyed out since");
}

#[test]
fn presses_by_position_where_the_app_wants_that() {
    let own = own(true);
    let found = classic::find(hwnd(own.window), &items(&own)[1], soon()).unwrap();
    classic::press(&found).unwrap();
    assert_eq!(next(&own, WM_MENUCOMMAND), 1);
}

#[test]
fn the_whole_way_and_a_window_behind_a_dialog() {
    let own = own(false);
    let system = Windows(Arc::default());
    let front = system.front(own.window).unwrap();
    assert!(front.own && front.file.starts_with("niwcast_navigation"), "{front:?}");
    assert_eq!(system.front(0), None);
    let items = menu::collect(&system.read(own.window).unwrap());
    assert_eq!(items.len(), 5);
    match system.press(own.window, &items[0]) {
        Ok(()) => assert_eq!(next(&own, WM_COMMAND), 10),
        // Windows may refuse the front to a test in the background. Then nothing may be sent.
        Err(trouble) => assert_eq!(trouble, Trouble::NotInFront),
    }
    // SAFETY: no pointers involved.
    let _ = unsafe { EnableWindow(hwnd(own.window), false) };
    assert_eq!(system.read(own.window), Err(Trouble::Busy));
    assert_eq!(system.read(0), Err(Trouble::Closed));
}
