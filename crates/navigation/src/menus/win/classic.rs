//! The menu bar Windows itself draws, as in Notepad++, 7-Zip or Registry Editor.
//! No menu opens on screen. Each app is told that a menu is about to open, as Windows does for a keyboard shortcut,
//! so that it fills the menu in and greys out what can't be used now.

use crate::menus::{
    menu::{self, Item, Node, MAX_DEPTH},
    system::Trouble,
};
use std::time::Instant;
use windows::{
    core::PWSTR,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            GetMenu, GetMenuInfo, GetMenuItemCount, GetMenuItemInfoW, IsMenu, PostMessageW, SendMessageTimeoutW, HMENU, MENUINFO,
            MENUITEMINFOW, MFS_DISABLED, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MIM_STYLE,
            MNS_NOTIFYBYPOS, SMTO_ABORTIFHUNG, WM_COMMAND, WM_INITMENU, WM_INITMENUPOPUP, WM_MENUCOMMAND,
        },
    },
};

const MESSAGE_MS: u32 = 150;
/// From here on, the numbers are window commands such as Close, which don't go through WM_COMMAND.
const WINDOW_COMMANDS: u32 = 0xF000;

struct Entry {
    node: Node,
    id: u32,
    submenu: HMENU,
}

struct Reader {
    window: HWND,
    deadline: Instant,
    /// Stops telling an app about its menus once it was too slow to answer.
    answers: bool,
}

pub struct Found {
    window: HWND,
    bar: HMENU,
    menu: HMENU,
    position: u32,
    id: u32,
}

impl Reader {
    fn new(window: HWND, deadline: Instant) -> Option<(Self, HMENU)> {
        // SAFETY: a stale window gives null. For a child window GetMenu returns a number, which IsMenu refuses.
        let bar = unsafe { GetMenu(window) };
        if bar.is_invalid() || !unsafe { IsMenu(bar) }.as_bool() {
            return None;
        }
        let mut reader = Self { window, deadline, answers: true };
        reader.tell(WM_INITMENU, bar, 0);
        Some((reader, bar))
    }

    fn tell(&mut self, message: u32, menu: HMENU, position: u32) {
        if !self.answers || Instant::now() >= self.deadline {
            return;
        }
        // SAFETY: the handle is only passed along as a number.
        let sent = unsafe {
            SendMessageTimeoutW(
                self.window,
                message,
                WPARAM(menu.0 as usize),
                LPARAM(position as isize),
                SMTO_ABORTIFHUNG,
                MESSAGE_MS,
                None,
            )
        };
        self.answers = sent.0 != 0;
    }

    fn entries(&self, menu: HMENU) -> impl Iterator<Item = (u32, Entry)> {
        // SAFETY: gives -1 for a menu that is gone.
        let count = unsafe { GetMenuItemCount(Some(menu)) }.max(0) as u32;
        let deadline = self.deadline;
        (0..count).take_while(move |_| Instant::now() < deadline).filter_map(move |at| Some((at, entry(menu, at)?)))
    }

    fn nodes(&mut self, menu: HMENU, depth: usize) -> Vec<Node> {
        if depth >= MAX_DEPTH {
            return vec![];
        }
        let all: Vec<_> = self.entries(menu).collect();
        all.into_iter()
            .map(|(at, mut entry)| {
                if !entry.submenu.is_invalid() && entry.node.enabled {
                    self.tell(WM_INITMENUPOPUP, entry.submenu, at);
                    entry.node.children = self.nodes(entry.submenu, depth + 1);
                }
                entry.node
            })
            .collect()
    }

    /// Goes down only where the names fit, so other menus aren't touched.
    fn find(&mut self, menu: HMENU, item: &Item, trail: &mut Vec<String>, depth: usize) -> Option<(HMENU, u32, u32)> {
        if depth >= MAX_DEPTH {
            return None;
        }
        let all: Vec<_> = self.entries(menu).collect();
        for (at, entry) in all {
            if entry.submenu.is_invalid() {
                if item.is(&entry.node, trail) {
                    return Some((menu, at, entry.id));
                }
                continue;
            }
            if !entry.node.enabled {
                continue;
            }
            let named = !entry.node.title.is_empty();
            if named {
                trail.push(entry.node.title);
            }
            let mut found = None;
            if item.parents.starts_with(trail) {
                self.tell(WM_INITMENUPOPUP, entry.submenu, at);
                found = self.find(entry.submenu, item, trail, depth + 1);
            }
            if named {
                trail.pop();
            }
            if found.is_some() {
                return found;
            }
        }
        None
    }
}

fn entry(menu: HMENU, at: u32) -> Option<Entry> {
    let mut info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_ID | MIIM_STATE | MIIM_STRING | MIIM_SUBMENU,
        ..Default::default()
    };
    // SAFETY: with no buffer, this only gives the text's length.
    unsafe { GetMenuItemInfoW(menu, at, true, &mut info) }.ok()?;
    let mut buffer = vec![0u16; info.cch.min(1024) as usize + 1];
    if info.cch > 0 {
        info.cch = buffer.len() as u32;
        info.dwTypeData = PWSTR(buffer.as_mut_ptr());
        // SAFETY: `cch` holds the buffer's size.
        unsafe { GetMenuItemInfoW(menu, at, true, &mut info) }.ok()?;
    }
    let end = buffer.iter().position(|u| *u == 0).unwrap_or(buffer.len());
    let (title, shortcut) = menu::split_text(&String::from_utf16_lossy(&buffer[..end]));
    let separator = info.fType.contains(MFT_SEPARATOR);
    let submenu = !info.hSubMenu.is_invalid();
    let node = Node {
        title: if separator { String::new() } else { title },
        shortcut,
        enabled: info.fState.0 & MFS_DISABLED.0 == 0,
        can_press: !separator && info.wID != 0 && info.wID < WINDOW_COMMANDS,
        submenu,
        can_open: false,
        children: vec![],
    };
    Some(Entry { node, id: info.wID, submenu: info.hSubMenu })
}

pub fn read(window: HWND, deadline: Instant) -> Vec<Node> {
    Reader::new(window, deadline).map_or_else(Vec::new, |(mut reader, bar)| reader.nodes(bar, 0))
}

pub fn find(window: HWND, item: &Item, deadline: Instant) -> Option<Found> {
    let (mut reader, bar) = Reader::new(window, deadline)?;
    let (menu, position, id) = reader.find(bar, item, &mut vec![], 0)?;
    Some(Found { window, bar, menu, position, id })
}

/// Sends what Windows sends when the entry is clicked.
pub fn press(found: &Found) -> Result<(), Trouble> {
    let mut info = MENUINFO { cbSize: size_of::<MENUINFO>() as u32, fMask: MIM_STYLE, ..Default::default() };
    // SAFETY: `info` outlives the call, and the messages carry only numbers.
    unsafe {
        let by_position = GetMenuInfo(found.bar, &mut info).is_ok() && info.dwStyle.contains(MNS_NOTIFYBYPOS);
        let (message, first, second) = if by_position {
            (WM_MENUCOMMAND, found.position as usize, found.menu.0 as isize)
        } else {
            (WM_COMMAND, (found.id & 0xFFFF) as usize, 0)
        };
        PostMessageW(Some(found.window), message, WPARAM(first), LPARAM(second)).map_err(|_| Trouble::Elevated)
    }
}
