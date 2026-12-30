//! Paste Sequentially: each press pastes the next older entry.
//! Ported from Tinycast's `Features/Clipboard/Model/PasteSequence.swift` (AGPL-3.0).

use crate::history::ClipItem;

const IDLE_MS: u64 = 60_000;
/// Outlasts the paste itself, so a held shortcut can't replace the clipboard before it is read.
const SETTLE_MS: u64 = 250;

/// A walk down history, fixed when it begins.
#[derive(Clone)]
pub(crate) struct PasteSequence {
    ids: Vec<String>,
    next: usize,
    /// The clipboard's change number after our last write. Any other number is a newer copy.
    change: u32,
    last_paste: u64,
}

impl PasteSequence {
    pub fn new(items: &[ClipItem], change: u32, now: u64) -> Self {
        Self { ids: items.iter().map(|i| i.id.clone()).collect(), next: 0, change, last_paste: now }
    }

    pub fn continues(&self, change: u32, now: u64) -> bool {
        change == self.change && now.saturating_sub(self.last_paste) < IDLE_MS
    }

    pub fn is_settling(&self, now: u64) -> bool {
        now.saturating_sub(self.last_paste) < SETTLE_MS
    }

    /// None at the end, rather than starting over. Entries deleted since are passed by.
    pub fn next(&mut self, items: &[ClipItem]) -> Option<ClipItem> {
        while let Some(id) = self.ids.get(self.next) {
            self.next += 1;
            if let Some(item) = items.iter().find(|i| i.id == *id) {
                return Some(item.clone());
            }
        }
        None
    }

    pub fn pasted(&mut self, change: u32, now: u64) {
        self.change = change;
        self.last_paste = now;
    }

    /// The paste didn't arrive, so the next press tries the same entry again.
    pub fn retry(&mut self) {
        self.next = self.next.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Capture, History};

    #[test]
    fn walks_from_newest_to_oldest_and_stops() {
        let mut h = History::new(vec![]);
        for s in ["a", "b", "c", "d"] {
            h.add(Capture::Text(s.into()), None, 1);
        }
        let mut walk = PasteSequence::new(&h.items, 7, 0);
        assert_eq!(walk.next(&h.items).unwrap().text, "d");
        walk.retry();
        assert_eq!(walk.next(&h.items).unwrap().text, "d");
        let c = h.items[1].id.clone();
        h.remove(&c);
        assert_eq!(walk.next(&h.items).unwrap().text, "b");
        assert_eq!(walk.next(&h.items).unwrap().text, "a");
        assert!(walk.next(&h.items).is_none());

        walk.pasted(9, 1000);
        assert!(walk.continues(9, 1000 + IDLE_MS - 1));
        assert!(!walk.continues(9, 1000 + IDLE_MS));
        assert!(!walk.continues(10, 1001));
        assert!(walk.is_settling(1249) && !walk.is_settling(1250));
    }
}
