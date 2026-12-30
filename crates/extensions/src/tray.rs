//! Icons by the clock, one for each menu bar command the person put there, each with the command's own menu.
//! What Tinycast's `Features/Extensions/UI/ExtensionStatusItemController.swift` (AGPL-3.0, commit c492d6ea) is on a Mac.
//! Windows shows no text beside an icon, so the command's title goes into its tooltip.

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub title: String,
    /// What to run in the command. Without one the item is only text.
    pub handler: Option<String>,
    pub children: Vec<Item>,
    pub separator: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub tip: String,
    pub items: Vec<Item>,
    pub loading: bool,
}

/// What a command drew, as a menu. None if it isn't a menu bar command's tree.
pub fn read(tree: &str) -> Option<Bar> {
    let tree: Value = serde_json::from_str(tree).ok()?;
    let screen = tree["children"].as_array()?.last()?;
    let node = screen["children"].as_array()?.first().filter(|n| n["type"] == "MenuBarExtra")?;
    let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
    let (title, tooltip) = (text(&node["props"]["title"]), text(&node["props"]["tooltip"]));
    let tip = [title, tooltip].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
    Some(Bar { tip, items: items(node), loading: node["props"]["isLoading"] == true })
}

fn items(node: &Value) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    let line = |out: &mut Vec<Item>| {
        if out.last().is_some_and(|i| !i.separator) {
            out.push(Item { separator: true, ..Item::default() });
        }
    };
    for child in node["children"].as_array().into_iter().flatten() {
        let props = &child["props"];
        let word = |key: &str| props[key].as_str().filter(|t| !t.is_empty());
        let title = [word("title"), word("subtitle")].into_iter().flatten().collect::<Vec<_>>().join("  ");
        match child["type"].as_str() {
            Some("MenuBarExtra.Item") => {
                let handler = props["onAction"]["$fn"].as_str().map(String::from);
                out.push(Item { title, handler, ..Item::default() });
            }
            Some("MenuBarExtra.Submenu") => out.push(Item { title, children: items(child), ..Item::default() }),
            Some("MenuBarExtra.Separator") => line(&mut out),
            Some("MenuBarExtra.Section") => {
                line(&mut out);
                if !title.is_empty() {
                    out.push(Item { title, ..Item::default() });
                }
                out.extend(items(child));
                line(&mut out);
            }
            _ => {}
        }
    }
    if out.last().is_some_and(|i| i.separator) {
        out.pop();
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    Handler(String),
    Refresh,
    Hide,
}

pub use sys::Tray;

#[cfg(windows)]
mod sys {
    use super::{Bar, Item, Picked};
    use std::{
        cell::RefCell,
        collections::BTreeMap,
        sync::{
            mpsc::{channel, Sender},
            Arc, Mutex,
        },
        thread::JoinHandle,
    };
    use windows::{
        core::{w, PCWSTR},
        Win32::{
            Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::{
                Shell::{Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW},
                WindowsAndMessaging::{
                    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
                    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, LoadIconW, PostMessageW, PostQuitMessage,
                    RegisterClassW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, HICON, HMENU, IDI_APPLICATION, LR_DEFAULTCOLOR,
                    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, SM_CXSMICON, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WINDOW_EX_STYLE,
                    WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
                },
            },
        },
    };

    const CLASS: PCWSTR = w!("NiwcastExtensionTray");
    const FROM_ICON: u32 = WM_APP + 1;
    const CHANGED: u32 = WM_APP + 2;

    #[derive(Clone)]
    struct Entry {
        number: u32,
        title: String,
        /// A PNG, or none for a plain icon.
        icon: Option<Arc<Vec<u8>>>,
        bar: Bar,
    }
    type Entries = Arc<Mutex<BTreeMap<String, Entry>>>;

    struct State {
        entries: Entries,
        /// What the taskbar has now: the icon's picture and handle, by number.
        shown: BTreeMap<u32, (Option<Arc<Vec<u8>>>, HICON)>,
        picked: Sender<(String, Picked)>,
        restarted: u32,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    /// The icons are there as long as this is.
    pub struct Tray {
        window: isize,
        entries: Entries,
        thread: Option<JoinHandle<()>>,
    }

    impl Tray {
        /// `picked` gets an icon's key and what was chosen in its menu, on a thread of its own.
        pub fn start(picked: impl Fn(String, Picked) + Send + 'static) -> Result<Self, String> {
            let (tx, rx) = channel::<(String, Picked)>();
            std::thread::spawn(move || rx.into_iter().for_each(|(key, what)| picked(key, what)));
            let entries = Entries::default();
            let (ready, started) = channel();
            let mine = entries.clone();
            let thread = std::thread::spawn(move || match open(mine, tx) {
                Ok(window) => {
                    let _ = ready.send(Ok(window.0 as isize));
                    let mut message = MSG::default();
                    // SAFETY: an ordinary message loop on the window's own thread.
                    unsafe {
                        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                            DispatchMessageW(&message);
                        }
                    }
                }
                Err(e) => drop(ready.send(Err(e))),
            });
            let window = started.recv().map_err(|_| "The icons by the clock couldn't start.".to_owned())??;
            Ok(Self { window, entries, thread: Some(thread) })
        }

        fn post(&self, message: u32) -> bool {
            // SAFETY: a window that is gone only makes this fail.
            unsafe { PostMessageW(Some(HWND(self.window as *mut _)), message, WPARAM(0), LPARAM(0)) }.is_ok()
        }

        pub fn set(&self, key: &str, title: &str, icon: Option<Vec<u8>>, bar: Bar) {
            let mut entries = self.entries.lock().unwrap();
            let free = || (1..).find(|n| !entries.values().any(|e| e.number == *n)).unwrap_or(1);
            let old = entries.get(key);
            let number = old.map_or_else(free, |e| e.number);
            // The same picture keeps its handle.
            let icon = match (old.and_then(|e| e.icon.clone()), icon) {
                (Some(a), Some(b)) if *a == b => Some(a),
                (_, b) => b.map(Arc::new),
            };
            entries.insert(key.into(), Entry { number, title: title.into(), icon, bar });
            drop(entries);
            self.post(CHANGED);
        }

        pub fn remove(&self, key: &str) {
            if self.entries.lock().unwrap().remove(key).is_some() {
                self.post(CHANGED);
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            if let (true, Some(thread)) = (self.post(WM_CLOSE), self.thread.take()) {
                let _ = thread.join();
            }
        }
    }

    fn open(entries: Entries, picked: Sender<(String, Picked)>) -> Result<HWND, String> {
        // SAFETY: the class lives as long as the program, and registering it twice fails harmlessly.
        unsafe {
            let module = GetModuleHandleW(None).map_err(|e| e.message())?;
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module.into(), lpszClassName: CLASS, ..Default::default() });
            let restarted = RegisterWindowMessageW(w!("TaskbarCreated"));
            STATE.set(Some(State { entries, shown: BTreeMap::new(), picked, restarted }));
            // Hidden, but not message-only: those don't hear that the taskbar restarted.
            CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, w!("Niwcast"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(module.into()), None).map_err(|e| e.message())
        }
    }

    fn data(window: HWND, number: u32) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: window, uID: number, ..Default::default() }
    }

    fn picture(png: Option<&Vec<u8>>) -> HICON {
        // SAFETY: Windows reads PNG here since Vista, and copies it.
        unsafe {
            let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
            let made = png.and_then(|p| CreateIconFromResourceEx(p, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR).ok());
            made.or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default()
        }
    }

    /// Brings the taskbar in line with `entries`. `again` after the taskbar itself is new.
    fn draw(window: HWND, again: bool) {
        STATE.with_borrow_mut(|state| {
            let Some(state) = state else { return };
            let entries: Vec<Entry> = state.entries.lock().unwrap().values().cloned().collect();
            // SAFETY: every `data` is complete and its size is set. Each handle is freed once, after its icon changed.
            unsafe {
                let gone: Vec<u32> = state.shown.keys().filter(|n| !entries.iter().any(|e| e.number == **n)).copied().collect();
                for number in gone {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &data(window, number));
                    if let Some((_, icon)) = state.shown.remove(&number) {
                        let _ = DestroyIcon(icon);
                    }
                }
                for entry in entries {
                    let known = state.shown.get(&entry.number).cloned();
                    let same = known.as_ref().is_some_and(|(png, _)| match (png, &entry.icon) {
                        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                        (a, b) => a.is_none() && b.is_none(),
                    });
                    let icon = if same { known.as_ref().map(|k| k.1).unwrap_or_default() } else { picture(entry.icon.as_deref()) };
                    let mut data = data(window, entry.number);
                    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
                    data.uCallbackMessage = FROM_ICON;
                    data.hIcon = icon;
                    let tip = if entry.bar.tip.is_empty() { entry.title.clone() } else { format!("{}\n{}", entry.title, entry.bar.tip) };
                    let last = data.szTip.len() - 1;
                    for (to, from) in data.szTip[..last].iter_mut().zip(tip.encode_utf16()) {
                        *to = from;
                    }
                    let _ = Shell_NotifyIconW(if known.is_some() && !again { NIM_MODIFY } else { NIM_ADD }, &data);
                    state.shown.insert(entry.number, (entry.icon, icon));
                    if let Some((_, old)) = known.filter(|_| !same) {
                        let _ = DestroyIcon(old);
                    }
                }
            }
        });
    }

    fn wide(text: &str) -> Vec<u16> {
        // A `&` would underline the next letter.
        text.replace('&', "&&").replace(['\n', '\t'], " ").encode_utf16().filter(|c| *c != 0).take(200).chain([0]).collect()
    }

    /// Fills a menu and remembers what each number stands for.
    unsafe fn fill(menu: HMENU, items: &[Item], actions: &mut Vec<Picked>) {
        for item in items {
            let title = wide(&item.title);
            let title = PCWSTR(title.as_ptr());
            let _ = if item.separator {
                AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())
            } else if !item.children.is_empty() {
                let Ok(inner) = CreatePopupMenu() else { continue };
                fill(inner, &item.children, actions);
                // The outer menu destroys it.
                AppendMenuW(menu, MF_POPUP, inner.0 as usize, title)
            } else if let Some(handler) = &item.handler {
                actions.push(Picked::Handler(handler.clone()));
                AppendMenuW(menu, MF_STRING, actions.len(), title)
            } else {
                AppendMenuW(menu, MF_GRAYED, 0, title)
            };
        }
    }

    fn menu(window: HWND, number: u32) {
        let found = STATE.with_borrow(|s| {
            let state = s.as_ref()?;
            let entries = state.entries.lock().unwrap();
            entries.iter().find(|(_, e)| e.number == number).map(|(k, e)| (k.clone(), e.bar.items.clone(), state.picked.clone()))
        });
        let Some((key, items, picked)) = found else { return };
        let mut actions = Vec::new();
        // SAFETY: the menu is destroyed here. The window is made the front one first, or the menu wouldn't close by itself.
        let chosen = unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            fill(menu, &items, &mut actions);
            if !items.is_empty() {
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            }
            for (title, what) in [(w!("Refresh"), Picked::Refresh), (w!("Hide This Icon"), Picked::Hide)] {
                actions.push(what);
                let _ = AppendMenuW(menu, MF_STRING, actions.len(), title);
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let _ = SetForegroundWindow(window);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
            let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            chosen.0
        };
        if let Some(what) = usize::try_from(chosen).ok().and_then(|n| n.checked_sub(1)).and_then(|n| actions.get(n)) {
            let _ = picked.send((key, what.clone()));
        }
    }

    unsafe extern "system" fn answer(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match message {
            FROM_ICON if matches!(l.0 as u32, WM_LBUTTONUP | WM_RBUTTONUP) => menu(window, w.0 as u32),
            CHANGED => draw(window, false),
            WM_CLOSE => drop(DestroyWindow(window)),
            WM_DESTROY => {
                if let Some(state) = STATE.take() {
                    for (number, (_, icon)) in state.shown {
                        let _ = Shell_NotifyIconW(NIM_DELETE, &data(window, number));
                        let _ = DestroyIcon(icon);
                    }
                }
                PostQuitMessage(0);
            }
            _ if STATE.with_borrow(|s| s.as_ref().is_some_and(|s| s.restarted == message)) => draw(window, true),
            _ => return DefWindowProcW(window, message, w, l),
        }
        LRESULT(0)
    }
}

/// Remembers what would show, for the tests and the preview.
#[cfg(not(windows))]
mod sys {
    use super::{Bar, Picked};
    use std::{collections::BTreeMap, sync::Mutex};

    pub struct Tray {
        pub shown: Mutex<BTreeMap<String, Bar>>,
        _picked: Box<dyn Fn(String, Picked) + Send + Sync>,
    }
    impl Tray {
        pub fn start(picked: impl Fn(String, Picked) + Send + Sync + 'static) -> Result<Self, String> {
            Ok(Self { shown: Mutex::default(), _picked: Box::new(picked) })
        }
        pub fn set(&self, key: &str, _title: &str, _icon: Option<Vec<u8>>, bar: Bar) {
            self.shown.lock().unwrap().insert(key.into(), bar);
        }
        pub fn remove(&self, key: &str) {
            self.shown.lock().unwrap().remove(key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_menu_from_a_tree() {
        let item = |t: &str, f: Option<&str>| serde_json::json!({ "type": "MenuBarExtra.Item", "props": { "title": t, "onAction": f.map(|f| serde_json::json!({ "$fn": f })) }, "children": [] });
        let tree = serde_json::json!({ "children": [{ "props": { "active": true }, "children": [{ "type": "MenuBarExtra", "props": { "title": "3", "tooltip": "Unread", "isLoading": true }, "children": [
            item("One", Some("7")),
            { "type": "MenuBarExtra.Section", "props": { "title": "More" }, "children": [item("Two", None), { "type": "MenuBarExtra.Submenu", "props": { "title": "Deep" }, "children": [item("Three", Some("8"))] }] },
            { "type": "MenuBarExtra.Separator", "props": {}, "children": [] },
        ] }] }] });
        let bar = read(&tree.to_string()).unwrap();
        assert_eq!((bar.tip.as_str(), bar.loading), ("3\nUnread", true));
        let shape: Vec<_> = bar.items.iter().map(|i| if i.separator { "-" } else { &i.title }).collect();
        assert_eq!(shape, ["One", "-", "More", "Two", "Deep"]);
        assert_eq!(bar.items[0].handler.as_deref(), Some("7"));
        assert_eq!(bar.items[4].children[0].handler.as_deref(), Some("8"));
        assert!(read(r#"{"children":[{"children":[{"type":"List","props":{}}]}]}"#).is_none());
    }
}
