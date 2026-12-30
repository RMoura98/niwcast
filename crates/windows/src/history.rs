//! The rules of clipboard history, with no Windows calls.
//! Ported from Tinycast's `Features/Clipboard/Model/ClipboardStore.swift` (AGPL-3.0).
//! Different here: everything is held in memory and saved as one encrypted file, not SQLite,
//! so unpinned history also stops at `MAX_ITEMS` entries and `MAX_TOTAL` bytes of text.

use crate::classify::{classify, TextForm};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const DEFAULT_RETENTION_DAYS: u32 = 90;
/// A longer copy is skipped, because cutting it would lose its end.
pub(crate) const MAX_TEXT_CHARS: usize = 32_000;
/// Far more than people copy in the longest time offered. Every change writes the whole file again.
pub(crate) const MAX_ITEMS: usize = 10_000;
const MAX_TOTAL: usize = 16 << 20;
/// Selecting a whole folder must not push everything else out of history.
pub(crate) const MAX_FILES: usize = 32;
const SEARCH_LIMIT: usize = 200;
const DAY_MS: u64 = 86_400_000;

/// Password managers whose copies are never recorded, even if they forget to mark them.
pub const DEFAULT_IGNORED_APPS: &[&str] = &[
    "1password.exe",
    "bitwarden.exe",
    "dashlane.exe",
    "enpass.exe",
    "keepass.exe",
    "keepassxc.exe",
    "keeperpasswordmanager.exe",
    "lastpass.exe",
    "nordpass.exe",
    "protonpass.exe",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipKind {
    Text,
    Image,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipItem {
    pub id: String,
    pub kind: ClipKind,
    /// The text, or a file's full path. Empty for an image.
    pub text: String,
    /// Set for text only.
    pub form: Option<TextForm>,
    /// Width and height, set for images only.
    pub size: Option<(u32, u32)>,
    /// Milliseconds since 1970.
    pub created_at: u64,
    pub pinned_at: Option<u64>,
    /// File name of the program it was copied from, such as `chrome.exe`.
    pub source_app: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipFilter {
    #[default]
    All,
    Text,
    Image,
    File,
    Color,
    Link,
    Email,
}

impl ClipFilter {
    fn matches(self, item: &ClipItem) -> bool {
        match self {
            Self::All => true,
            Self::Image => item.kind == ClipKind::Image,
            Self::File => item.kind == ClipKind::File,
            Self::Text => item.form == Some(TextForm::Plain),
            Self::Color => item.form == Some(TextForm::Color),
            Self::Link => item.form == Some(TextForm::Link),
            Self::Email => item.form == Some(TextForm::Email),
        }
    }
}

/// Something new from the clipboard.
#[derive(Debug, PartialEq)]
pub(crate) enum Capture {
    Text(String),
    Files(Vec<String>),
    Image { id: String, size: (u32, u32) },
}

/// Newest first. Methods that drop images return their ids, so the caller can delete the files.
pub(crate) struct History {
    pub items: Vec<ClipItem>,
    pub retention_days: Option<u32>,
    last_id: u64,
}

impl History {
    pub fn new(items: Vec<ClipItem>) -> Self {
        Self { items, retention_days: Some(DEFAULT_RETENTION_DAYS), last_id: 0 }
    }

    pub fn new_id(&mut self, now: u64) -> String {
        // Never repeats: at least the clock in microseconds, and always above the last one.
        self.last_id = (now * 1000).max(self.last_id + 1);
        format!("{:x}", self.last_id)
    }

    /// Returns whether anything was added, and the images that fell out.
    pub fn add(&mut self, capture: Capture, source: Option<&str>, now: u64) -> (bool, Vec<String>) {
        let push = |this: &mut Self, id: Option<String>, kind, text: String, size| {
            let id = id.unwrap_or_else(|| this.new_id(now));
            let form = (kind == ClipKind::Text).then(|| classify(&text));
            let source_app = source.map(Into::into);
            this.items.insert(0, ClipItem { id, kind, text, form, size, created_at: now, pinned_at: None, source_app });
        };
        let repeats = |this: &Self, kind, text: &str| this.items.first().is_some_and(|i| i.kind == kind && i.text == text);
        match capture {
            Capture::Text(text) => {
                if text.trim().is_empty() || text.chars().count() > MAX_TEXT_CHARS || repeats(self, ClipKind::Text, &text) {
                    return (false, vec![]);
                }
                push(self, None, ClipKind::Text, text, None);
            }
            Capture::Files(paths) => {
                if paths.is_empty() || (paths.len() == 1 && repeats(self, ClipKind::File, &paths[0])) {
                    return (false, vec![]);
                }
                // Reversed, so the first file copied ends up on top.
                for path in paths.into_iter().take(MAX_FILES).rev() {
                    push(self, None, ClipKind::File, path, None);
                }
            }
            Capture::Image { id, size } => push(self, Some(id), ClipKind::Image, String::new(), Some(size)),
        }
        (true, self.prune(now))
    }

    pub fn prune(&mut self, now: u64) -> Vec<String> {
        let cutoff = self.cutoff(now);
        let (mut unpinned, mut bytes) = (0, 0);
        self.drop_where(|item| {
            if item.pinned_at.is_some() {
                return false;
            }
            unpinned += 1;
            bytes += item.text.len();
            unpinned > MAX_ITEMS || bytes > MAX_TOTAL || item.created_at < cutoff
        })
    }

    /// Pins survive; `remove` is the way to drop one.
    pub fn clear(&mut self) -> Vec<String> {
        self.drop_where(|item| item.pinned_at.is_none())
    }

    pub fn remove(&mut self, id: &str) -> Vec<String> {
        self.drop_where(|item| item.id == id)
    }

    fn drop_where(&mut self, mut unwanted: impl FnMut(&ClipItem) -> bool) -> Vec<String> {
        let mut images = vec![];
        self.items.retain(|item| {
            let gone = unwanted(item);
            if gone && item.kind == ClipKind::Image {
                images.push(item.id.clone());
            }
            !gone
        });
        images
    }

    /// Puts in an entry from a backup, another PC or another program, at the place its date gives it. Text that is
    /// already here is not added twice. Then `replace` says whether it takes over the pin, and otherwise a pin only
    /// ever comes. After Tinycast's `importStoredItems` and `ClipboardSyncSource.swift`.
    pub fn restore(&mut self, mut item: ClipItem, replace: bool, now: u64) -> Result<Vec<String>, String> {
        if item.kind == ClipKind::Text {
            if item.text.trim().is_empty() || item.text.chars().count() > MAX_TEXT_CHARS {
                return Err("Some entries are empty or too long.".into());
            }
            item.form = Some(classify(&item.text));
        }
        // A clock that is ahead elsewhere must not keep an entry on top for good.
        item.created_at = item.created_at.min(now);
        let same = |i: &ClipItem| i.kind == item.kind && if i.kind == ClipKind::Text { i.text == item.text } else { i.id == item.id };
        let known = self.items.iter().position(|i| same(i) && i.pinned_at.is_some()).or_else(|| self.items.iter().position(same));
        if let Some(at) = known {
            let old = self.items.remove(at);
            item.id = old.id;
            item.created_at = item.created_at.max(old.created_at);
            item.pinned_at = if replace { item.pinned_at } else { old.pinned_at.or(item.pinned_at) };
            item.source_app = item.source_app.or(old.source_app);
        } else if item.pinned_at.is_none() && item.created_at < self.cutoff(now) {
            return Err("Some entries are older than Clipboard History keeps them.".into());
        } else if item.id.is_empty() {
            item.id = self.new_id(now);
        }
        let at = self.items.iter().position(|i| i.created_at <= item.created_at).unwrap_or(self.items.len());
        self.items.insert(at, item);
        Ok(self.prune(now))
    }

    fn cutoff(&self, now: u64) -> u64 {
        self.retention_days.map_or(0, |d| now.saturating_sub(u64::from(d) * DAY_MS))
    }

    pub fn get(&self, id: &str) -> Option<&ClipItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Replaces the text of a text entry, which keeps its id and place.
    pub fn set_text(&mut self, id: &str, text: String) -> Result<(), String> {
        let item = self.items.iter_mut().find(|i| i.id == id).ok_or("that entry is gone")?;
        if item.kind != ClipKind::Text {
            return Err("only text can be edited".into());
        }
        if text.trim().is_empty() {
            return Err("an entry can't be empty".into());
        }
        if text.chars().count() > MAX_TEXT_CHARS {
            return Err("an entry can be up to 32,000 characters long".into());
        }
        item.form = Some(classify(&text));
        item.text = text;
        Ok(())
    }

    /// Using an entry makes it the newest. A pinned one keeps its place.
    pub fn promote(&mut self, id: &str, now: u64) {
        if self.get(id).is_some_and(|i| i.pinned_at.is_none()) {
            self.move_to_top(id, now);
        }
    }

    pub fn toggle_pin(&mut self, id: &str, now: u64) -> bool {
        let last_pin = self.items.iter().filter_map(|i| i.pinned_at).max().unwrap_or(0);
        let Some(item) = self.items.iter_mut().find(|i| i.id == id) else { return false };
        if item.pinned_at.is_some() {
            item.pinned_at = None;
            self.move_to_top(id, now);
        } else {
            item.pinned_at = Some(now.max(last_pin + 1));
        }
        true
    }

    fn move_to_top(&mut self, id: &str, now: u64) {
        if let Some(at) = self.items.iter().position(|i| i.id == id) {
            let mut item = self.items.remove(at);
            item.created_at = now;
            self.items.insert(0, item);
        }
    }

    /// Pinned entries first in the order they were pinned, then the rest newest first.
    /// Entries found only by text recognised inside them (`recognised`, by id) come after the others.
    pub fn search(&self, query: &str, filter: ClipFilter, recognised: Option<&HashMap<String, String>>) -> Vec<ClipItem> {
        let query = query.trim().to_lowercase();
        let own = |i: &ClipItem| query.is_empty() || i.text.to_lowercase().contains(&query);
        let inside = |i: &ClipItem| {
            recognised.and_then(|r| r.get(&i.id)).is_some_and(|text| text.to_lowercase().contains(&query))
        };
        let listed = || self.items.iter().filter(|i| filter.matches(i));
        let mut found: Vec<&ClipItem> = listed().filter(|i| i.pinned_at.is_some() && (own(i) || inside(i))).collect();
        found.sort_by_key(|i| i.pinned_at);
        let limit = found.len() + if query.is_empty() { MAX_ITEMS } else { SEARCH_LIMIT };
        found.extend(listed().filter(|i| i.pinned_at.is_none() && own(i)));
        if found.len() < limit {
            found.extend(listed().filter(|i| i.pinned_at.is_none() && !own(i) && inside(i)));
        }
        found.truncate(limit);
        found.into_iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(h: &mut History, s: &str, now: u64) -> bool {
        h.add(Capture::Text(s.into()), Some("a.exe"), now).0
    }
    fn texts(items: &[ClipItem]) -> Vec<&str> {
        items.iter().map(|i| i.text.as_str()).collect()
    }

    #[test]
    fn skips_blank_long_and_repeated_text() {
        let mut h = History::new(vec![]);
        assert!(text(&mut h, "one", 1));
        assert!(!text(&mut h, "one", 2));
        assert!(!text(&mut h, " \r\n", 3));
        assert!(!text(&mut h, &"x".repeat(MAX_TEXT_CHARS + 1), 4));
        assert!(text(&mut h, &"é".repeat(MAX_TEXT_CHARS), 5));
        assert_eq!(h.items.len(), 2);
        assert_ne!(h.items[0].id, h.items[1].id);
    }

    #[test]
    fn files_keep_their_order_and_are_capped() {
        let mut h = History::new(vec![]);
        h.add(Capture::Files((0..40).map(|n| format!("f{n}")).collect()), None, 1);
        assert_eq!(h.items.len(), MAX_FILES);
        assert_eq!(texts(&h.items[..2]), ["f0", "f1"]);
    }

    #[test]
    fn pins_lead_and_survive() {
        let mut h = History::new(vec![]);
        for (n, s) in ["a", "b", "c"].into_iter().enumerate() {
            text(&mut h, s, n as u64);
        }
        let id = |h: &History, s: &str| h.items.iter().find(|i| i.text == s).unwrap().id.clone();
        let (a, b) = (id(&h, "a"), id(&h, "b"));
        // Same millisecond: the pin order still holds.
        h.toggle_pin(&b, 10);
        h.toggle_pin(&a, 10);
        assert_eq!(texts(&h.search("", ClipFilter::All, None)), ["b", "a", "c"]);
        h.clear();
        assert_eq!(texts(&h.search("", ClipFilter::All, None)), ["b", "a"]);
        h.prune(400 * DAY_MS);
        assert_eq!(h.items.len(), 2);
        h.toggle_pin(&b, 20);
        assert_eq!(texts(&h.search("", ClipFilter::All, None)), ["a", "b"]);
    }

    #[test]
    fn old_and_excess_entries_go_with_their_images() {
        let mut h = History::new(vec![]);
        h.add(Capture::Image { id: "img".into(), size: (1, 1) }, None, 0);
        let (_, gone) = h.add(Capture::Text("new".into()), None, 91 * DAY_MS);
        assert_eq!(gone, ["img"]);
        for n in 0..MAX_ITEMS + 5 {
            text(&mut h, &n.to_string(), 91 * DAY_MS);
        }
        assert_eq!(h.items.len(), MAX_ITEMS);
    }

    #[test]
    fn using_an_entry_moves_it_up_and_search_filters() {
        let mut h = History::new(vec![]);
        text(&mut h, "Hello", 1);
        text(&mut h, "https://example.com", 2);
        let id = h.items[1].id.clone();
        h.promote(&id, 3);
        assert_eq!(h.items[0].text, "Hello");
        assert_eq!(texts(&h.search("HELL", ClipFilter::All, None)), ["Hello"]);
        assert_eq!(texts(&h.search("", ClipFilter::Link, None)), ["https://example.com"]);
        assert!(h.search("", ClipFilter::Image, None).is_empty());
    }

    #[test]
    fn recognised_text_is_found_after_ordinary_matches() {
        let mut h = History::new(vec![]);
        text(&mut h, "invoice in text", 1);
        h.add(Capture::Image { id: "img".into(), size: (1, 1) }, None, 2);
        let inside = HashMap::from([("img".to_owned(), "Invoice 42".to_owned())]);
        let ids = |r| h.search("INVOICE", ClipFilter::All, r).iter().map(|i| i.kind).collect::<Vec<_>>();
        assert_eq!(ids(None), [ClipKind::Text]);
        assert_eq!(ids(Some(&inside)), [ClipKind::Text, ClipKind::Image]);
        assert_eq!(h.search("", ClipFilter::All, Some(&inside)).len(), 2);
        assert!(h.search("invoice", ClipFilter::File, Some(&inside)).is_empty());
    }

    #[test]
    fn editing_keeps_the_entry_and_checks_the_text() {
        let mut h = History::new(vec![]);
        text(&mut h, "one", 1);
        text(&mut h, "two", 2);
        h.add(Capture::Files(vec!["f".into()]), None, 3);
        let id = h.items[2].id.clone();
        h.set_text(&id, "https://example.com".into()).unwrap();
        assert_eq!((&h.items[2].id, h.items[2].form, h.items[2].created_at), (&id, Some(TextForm::Link), 1));
        assert!(h.set_text(&id, " ".into()).is_err());
        assert!(h.set_text(&id, "x".repeat(MAX_TEXT_CHARS + 1)).is_err());
        let file = h.items[0].id.clone();
        assert!(h.set_text(&file, "x".into()).is_err());
        assert_eq!(h.items[2].text, "https://example.com");
    }

    fn text_entry(text: &str, created_at: u64, pinned_at: Option<u64>) -> ClipItem {
        ClipItem { id: String::new(), kind: ClipKind::Text, text: text.into(), form: None, size: None, created_at, pinned_at, source_app: None }
    }

    #[test]
    fn restored_entries_find_their_place() {
        let now = 100 * DAY_MS;
        let mut h = History { retention_days: Some(30), ..History::new(vec![]) };
        for (text, at) in [("old", now - 9000), ("new", now - 1000)] {
            h.restore(text_entry(text, at, None), true, now).unwrap();
        }
        h.restore(text_entry("https://a.example", now - 5000, None), true, now).unwrap();
        let texts = |h: &History| h.items.iter().map(|i| i.text.clone()).collect::<Vec<_>>();
        assert_eq!(texts(&h), ["new", "https://a.example", "old"]);
        assert_eq!(h.items[1].form, Some(TextForm::Link));
        assert!(h.items.iter().all(|i| !i.id.is_empty()) && h.items[0].id != h.items[1].id);
        // Again, later and pinned: no second one, and the id stays.
        let id = h.items[2].id.clone();
        h.restore(text_entry("old", now, Some(now)), true, now).unwrap();
        assert_eq!((texts(&h).len(), h.items[0].id.clone(), h.items[0].pinned_at), (3, id, Some(now)));
        // Raycast's copy never unpins, and another PC's does.
        h.restore(text_entry("old", 5, None), false, now).unwrap();
        assert!(h.items[0].pinned_at.is_some() && h.items[0].created_at == now);
        h.restore(text_entry("old", 5, None), true, now).unwrap();
        assert_eq!(h.items[0].pinned_at, None);
        // Too old, unless pinned. Empty never.
        assert!(h.restore(text_entry("ancient", 5, None), true, now).is_err());
        assert!(h.restore(text_entry("ancient", 5, Some(6)), true, now).is_ok());
        assert!(h.restore(text_entry(" ", now, None), true, now).is_err());
        // A clock that runs ahead.
        h.restore(text_entry("future", now + DAY_MS, None), true, now).unwrap();
        assert_eq!(h.items[0].created_at, now);
    }

    #[test]
    fn long_texts_together_have_a_limit() {
        let mut h = History::new(vec![]);
        for i in 0..700 {
            h.restore(text_entry(&format!("{i}{}", "x".repeat(MAX_TEXT_CHARS - 5)), 1000 + i, None), true, 5000).unwrap();
        }
        assert!(h.items.len() < 600 && h.items[0].text.starts_with("699"), "{}", h.items.len());
    }
}
