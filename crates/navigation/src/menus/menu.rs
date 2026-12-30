//! What a menu holds, and the flat list made from it.
//! Ported from Tinycast (AGPL-3.0): Features/MenuSearch/Model/{MenuTreeNode,MenuSearchItem,MenuSnapshotPolicy}.swift.

use serde::Serialize;
use std::collections::HashSet;

pub const MAX_DEPTH: usize = 20;
pub const ITEM_LIMIT: usize = 4_000;
/// One submenu such as a browser's history must not fill the whole list.
pub const PER_SUBMENU: usize = 200;

/// One entry of a menu as it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub title: String,
    pub shortcut: String,
    pub enabled: bool,
    pub can_press: bool,
    /// It opens a menu. Without `children`, the app didn't say what is in it.
    pub submenu: bool,
    /// Such a menu can be opened from here.
    pub can_open: bool,
    pub children: Vec<Node>,
}

impl Default for Node {
    fn default() -> Self {
        Self {
            title: String::new(),
            shortcut: String::new(),
            enabled: true,
            can_press: true,
            submenu: false,
            can_open: false,
            children: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Item {
    pub title: String,
    pub parents: Vec<String>,
    /// One text per key, such as `Ctrl` and `S`.
    pub keys: Vec<String>,
    /// Picking it opens this menu, because the app doesn't say what is in it.
    pub opens: bool,
}

impl Item {
    pub fn path(&self) -> String {
        let all: Vec<&str> = self.parents.iter().map(String::as_str).chain([self.title.as_str()]).collect();
        all.join(" → ")
    }

    /// Whether this entry, found below `parents`, is the one that was listed.
    pub fn is(&self, node: &Node, parents: &[String]) -> bool {
        self.parents == parents && self.title == node.title && offered(node) == Some(self.opens)
    }
}

/// `Some(true)` for a menu that can only be opened, `Some(false)` for a command, `None` for neither.
pub fn offered(node: &Node) -> Option<bool> {
    if !node.enabled || node.title.trim().is_empty() || !node.children.is_empty() {
        return None;
    }
    if node.submenu {
        return node.can_open.then_some(true);
    }
    node.can_press.then_some(false)
}

pub fn collect(roots: &[Node]) -> Vec<Item> {
    let mut list = List::default();
    list.add(roots, &mut vec![], 0);
    list.items
}

#[derive(Default)]
struct List {
    items: Vec<Item>,
    seen: HashSet<(Vec<String>, String)>,
}

impl List {
    fn add(&mut self, nodes: &[Node], trail: &mut Vec<String>, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        let mut direct = 0;
        for node in nodes {
            if self.items.len() >= ITEM_LIMIT {
                return;
            }
            if !node.children.is_empty() {
                // Windows greys out a submenu as a whole.
                if !node.enabled {
                    continue;
                }
                let named = !node.title.trim().is_empty();
                if named {
                    trail.push(node.title.clone());
                }
                self.add(&node.children, trail, depth + 1);
                if named {
                    trail.pop();
                }
                continue;
            }
            // Caps direct entries only, never what is further down.
            if depth > 0 && direct >= PER_SUBMENU {
                continue;
            }
            let Some(opens) = offered(node) else { continue };
            // Real menus repeat an exact path, and only the first could be found again.
            if self.seen.insert((trail.clone(), node.title.clone())) {
                direct += 1;
                let keys = if opens { vec![] } else { keys(&node.shortcut) };
                self.items.push(Item { title: node.title.clone(), parents: trail.clone(), keys, opens });
            }
        }
    }
}

/// A menu text as Windows stores it, `&Save As...\tCtrl+Shift+S`, as its title and shortcut.
pub fn split_text(raw: &str) -> (String, String) {
    let (title, shortcut) = raw.split_once(['\t', '\u{8}']).unwrap_or((raw, ""));
    (plain(title), shortcut.trim().to_owned())
}

/// Without the `&` that marks the underlined letter, nor the `(&F)` some languages add for it.
fn plain(title: &str) -> String {
    let mut out = String::new();
    let chars: Vec<char> = title.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if let ['(', '&', letter, ')', ..] = chars[i..] {
            if letter != '&' {
                i += 4;
                continue;
            }
        }
        if chars[i] == '&' {
            i += 1;
            if chars.get(i) != Some(&'&') {
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Ctrl+K Ctrl+O` as `Ctrl`, `K`, `Ctrl`, `O`. A `+` can be the key itself, as in `Ctrl++`.
pub fn keys(shortcut: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut key = String::new();
    for c in shortcut.trim().chars() {
        if c == '+' && !key.trim().is_empty() {
            push_key(&mut out, &key);
            key.clear();
        } else {
            key.push(c);
        }
    }
    push_key(&mut out, &key);
    // Not a shortcut but a sentence, which key drawings can't hold.
    if out.len() > 8 || out.iter().any(|k| k.chars().count() > 14) { vec![] } else { out }
}

fn push_key(out: &mut Vec<String>, key: &str) {
    let key = key.trim();
    match key.rsplit_once(' ') {
        // The end of one chord and the start of the next. `Page Down` is a single key.
        Some((last, next)) if ["ctrl", "alt", "shift", "win"].contains(&next.to_lowercase().as_str()) => {
            out.push(last.trim_end_matches(',').trim().to_owned());
            out.push(next.to_owned());
        }
        _ if key.is_empty() => {}
        _ => out.push(key.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaf(title: &str) -> Node {
        Node { title: title.into(), ..Node::default() }
    }
    fn menu(title: &str, children: Vec<Node>) -> Node {
        Node { title: title.into(), submenu: true, children, ..Node::default() }
    }
    fn paths(roots: &[Node]) -> Vec<String> {
        collect(roots).iter().map(Item::path).collect()
    }

    // The next five follow Tinycast's MenuSearchTests.swift.
    #[test]
    fn lists_what_can_be_pressed() {
        let file = menu("File", vec![
            leaf("New"),
            Node { enabled: false, ..leaf("Open...") },
            menu("Export as", vec![leaf("PDF")]),
            Node { submenu: true, ..leaf("Recent") },
            leaf(""),
            leaf("  "),
            Node { can_press: false, ..leaf("Reload") },
        ]);
        let bar = [menu("", vec![file, menu("Edit", vec![leaf("Copy")])])];
        assert_eq!(paths(&bar), ["File → New", "File → Export as → PDF", "Edit → Copy"]);
    }

    #[test]
    fn stops_at_the_depth_limit() {
        let deep = |levels: usize| (0..levels).fold(leaf("Deep"), |child, n| menu(&format!("L{n}"), vec![child]));
        assert_eq!(collect(&[deep(10)]).len(), 1);
        assert!(collect(&[deep(25)]).is_empty());
    }

    #[test]
    fn stops_at_the_item_limit() {
        let bar: Vec<Node> =
            (0..25).map(|m| menu(&format!("M{m}"), (0..200).map(|i| leaf(&format!("I{i}"))).collect())).collect();
        let items = collect(&bar);
        assert_eq!(items.len(), ITEM_LIMIT);
        assert_eq!(items[0].path(), "M0 → I0");
        assert_eq!(items[ITEM_LIMIT - 1].path(), "M19 → I199");
    }

    #[test]
    fn one_long_menu_leaves_room_for_the_rest() {
        let mut long: Vec<Node> = (0..300).map(|i| leaf(&format!("Page {i}"))).collect();
        long.push(menu("More", vec![leaf("Clear")]));
        let found = paths(&[menu("History", long), menu("Help", vec![leaf("About")])]);
        assert_eq!(found.len(), PER_SUBMENU + 2);
        assert_eq!(found[PER_SUBMENU..], ["History → More → Clear", "Help → About"]);
    }

    #[test]
    fn lists_a_repeated_path_once() {
        assert_eq!(paths(&[menu("Edit", vec![leaf("Copy"), leaf("Copy")])]), ["Edit → Copy"]);
    }

    #[test]
    fn offers_to_open_a_menu_that_hides_its_entries() {
        let file = Node { submenu: true, can_open: true, shortcut: "Alt+F".into(), ..leaf("File") };
        let items = collect(std::slice::from_ref(&file));
        assert!(items[0].opens && items[0].keys.is_empty());
        assert!(items[0].is(&file, &[]));
        // Once it can be read, it is no longer something to pick.
        assert!(!items[0].is(&menu("File", vec![leaf("New")]), &[]));
        assert!(!items[0].is(&leaf("File"), &[]));
    }

    #[test]
    fn a_disabled_submenu_hides_everything_in_it() {
        let off = Node { enabled: false, ..menu("Table", vec![leaf("Sort")]) };
        assert!(collect(&[menu("Edit", vec![off])]).is_empty());
    }

    #[test]
    fn reads_menu_texts() {
        let split = |raw| split_text(raw);
        assert_eq!(split("&Save As...\tCtrl+Shift+S"), ("Save As...".into(), "Ctrl+Shift+S".into()));
        assert_eq!(split("Find && &Replace"), ("Find & Replace".into(), String::new()));
        assert_eq!(split("ファイル(&F)"), ("ファイル".into(), String::new()));
        assert_eq!(split("Print(&P)...\tCtrl+P"), ("Print...".into(), "Ctrl+P".into()));
        assert_eq!(split("Trailing&"), ("Trailing".into(), String::new()));
        assert_eq!(split(""), (String::new(), String::new()));
    }

    #[test]
    fn splits_shortcuts_into_keys() {
        assert_eq!(keys("Ctrl+Shift+S"), ["Ctrl", "Shift", "S"]);
        assert_eq!(keys("Ctrl++"), ["Ctrl", "+"]);
        assert_eq!(keys("+"), ["+"]);
        assert_eq!(keys("Ctrl+K Ctrl+O"), ["Ctrl", "K", "Ctrl", "O"]);
        assert_eq!(keys("Ctrl+K, Ctrl+O"), ["Ctrl", "K", "Ctrl", "O"]);
        assert_eq!(keys("Shift+Page Down"), ["Shift", "Page Down"]);
        assert_eq!(keys("F5"), ["F5"]);
        assert!(keys("").is_empty());
        assert!(keys("Double-click the selection").is_empty());
    }
}
