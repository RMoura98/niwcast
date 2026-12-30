//! A made-up app with menus, for the tests and for `examples/menus-preview.rs`.
use super::{
    menu::{Item, Node},
    system::{Front, System, Trouble},
};
use std::sync::Mutex;

pub struct Pretend {
    pub front: Mutex<Option<Front>>,
    pub menus: Mutex<Result<Vec<Node>, Trouble>>,
    pub refuses: Mutex<Option<Trouble>>,
    /// What was read and pressed, oldest first.
    pub did: Mutex<Vec<String>>,
}

pub fn leaf(title: &str, shortcut: &str) -> Node {
    Node { title: title.into(), shortcut: shortcut.into(), ..Node::default() }
}
pub fn menu(title: &str, children: Vec<Node>) -> Node {
    Node { title: title.into(), submenu: true, children, ..Node::default() }
}
/// What an app shows that keeps its menus to itself until they are open.
pub fn closed(title: &str) -> Node {
    Node { title: title.into(), submenu: true, can_open: true, ..Node::default() }
}

impl Default for Pretend {
    fn default() -> Self {
        let menus = vec![
            menu("File", vec![
                leaf("New", "Ctrl+N"),
                leaf("Open...", "Ctrl+O"),
                leaf("Save As...", "Ctrl+Shift+S"),
                menu("Export As", vec![leaf("PDF", ""), leaf("Web Page", "")]),
                Node { enabled: false, ..leaf("Revert", "") },
            ]),
            menu("Edit", vec![leaf("Copy", "Ctrl+C"), leaf("Find and Replace...", "Ctrl+H"), leaf("<img src=x onerror=alert(1)>", "")]),
            menu("View", vec![leaf("Zoom In", "Ctrl++"), leaf("Full Screen", "F11"), leaf("Export Panel", "")]),
        ];
        Self {
            front: Mutex::new(Some(Front { name: "Text Editor".into(), file: "editor.exe".into(), key: "C:\\editor.exe".into(), own: false })),
            menus: Mutex::new(Ok(menus)),
            refuses: Mutex::default(),
            did: Mutex::default(),
        }
    }
}

impl System for Pretend {
    fn front(&self, _: isize) -> Option<Front> {
        self.front.lock().unwrap().clone()
    }
    fn read(&self, _: isize) -> Result<Vec<Node>, Trouble> {
        self.did.lock().unwrap().push("read".into());
        self.menus.lock().unwrap().clone()
    }
    fn press(&self, _: isize, item: &Item) -> Result<(), Trouble> {
        if let Some(trouble) = *self.refuses.lock().unwrap() {
            return Err(trouble);
        }
        self.did.lock().unwrap().push(format!("{} {}", if item.opens { "open" } else { "press" }, item.path()));
        Ok(())
    }
    fn icon(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
}
