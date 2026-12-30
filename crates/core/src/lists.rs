//! The small lists the user arranges or builds up: favorites, fallbacks, emoji pins and past
//! calculations.
//!
//! Ported from Tinycast: Features/Launcher/{Service/FavoritesStore,Model/FavoriteSlots,Model/Fallback,
//! Service/FallbackStore}.swift, Features/Emoji/Service/PinnedEmojiStore.swift and
//! Features/Calculator/CalculatorHistoryStore.swift.

use crate::calc::{Answer, CalcResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Ids in the user's own order, without repeats.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<String>", into = "Vec<String>")]
pub struct Arranged(Vec<String>);

impl From<Vec<String>> for Arranged {
    fn from(ids: Vec<String>) -> Self {
        let mut seen = BTreeSet::new();
        Self(ids.into_iter().filter(|id| !id.is_empty() && seen.insert(id.clone())).collect())
    }
}

impl From<Arranged> for Vec<String> {
    fn from(list: Arranged) -> Self {
        list.0
    }
}

impl Arranged {
    pub fn ids(&self) -> &[String] {
        &self.0
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.iter().any(|i| i == id)
    }

    /// Adds at the end, or removes. Returns whether it is in the list now.
    pub fn toggle(&mut self, id: &str) -> bool {
        if id.is_empty() {
            return false;
        }
        if self.contains(id) {
            self.0.retain(|i| i != id);
            return false;
        }
        self.0.push(id.to_owned());
        true
    }

    /// Swaps two. Take the pair from what is on screen, so anything hidden keeps its place.
    pub fn swap(&mut self, first: &str, second: &str) {
        let at = |id: &str| self.0.iter().position(|i| i == id);
        if let (Some(a), Some(b)) = (at(first), at(second)) {
            self.0.swap(a, b);
        }
    }
}

/// The digit that opens the favorite at `index` with Ctrl held: 1 to 9, then 0 for the tenth.
pub fn favorite_digit(index: usize) -> Option<char> {
    "1234567890".chars().nth(index)
}

/// The built-in places a typed text can be sent to, in the order a new install offers them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Builtin {
    QuickAi,
    SearchFiles,
    RunShellCommand,
    Define,
}

impl Builtin {
    pub const ALL: [Self; 4] = [Self::QuickAi, Self::SearchFiles, Self::RunShellCommand, Self::Define];

    pub fn id(self) -> &'static str {
        match self {
            Self::QuickAi => "fallback:quick-ai",
            Self::SearchFiles => "fallback:search-files",
            Self::RunShellCommand => "fallback:run-shell-command",
            Self::Define => "fallback:define-word",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::QuickAi => "Quick AI",
            Self::SearchFiles => "Search Files",
            Self::RunShellCommand => "Run Shell Command",
            Self::Define => "Define Word",
        }
    }
}

/// How the user arranged the fallbacks. Tinycast leaves this out of its backups.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FallbackSettings {
    pub order: Vec<String>,
    pub disabled: BTreeSet<String>,
}

impl FallbackSettings {
    /// The saved order first, then anything new, so a quicklink added today lands last.
    pub fn arrange<T>(&self, mut available: Vec<T>, id: impl Fn(&T) -> &str) -> Vec<T> {
        let place = |item: &T| self.order.iter().position(|o| o == id(item)).unwrap_or(usize::MAX);
        available.sort_by_key(place);
        available
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        !self.disabled.contains(id)
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) {
        if enabled {
            self.disabled.remove(id);
        } else {
            self.disabled.insert(id.to_owned());
        }
    }
}

/// `Use “rust traits” with…`. A long text loses its middle, so the end always shows.
pub fn fallback_heading(query: &str, limit: usize) -> String {
    let letters: Vec<char> = query.chars().collect();
    if letters.len() <= limit {
        return format!("Use “{query}” with…");
    }
    let head: String = letters[..limit / 2].iter().collect();
    let tail: String = letters[letters.len() - (limit - limit / 2).saturating_sub(1)..].iter().collect();
    format!("Use “{head}…{tail}” with…")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Calculation {
    pub id: u64,
    pub expression: String,
    pub result: String,
    pub copy_text: String,
    /// Unix seconds.
    pub created_at: f64,
}

const HISTORY_CAP: usize = 200;

/// Past calculations, newest first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CalcHistory {
    entries: Vec<Calculation>,
}

impl CalcHistory {
    pub fn entries(&self) -> &[Calculation] {
        &self.entries
    }

    /// Call this when an answer is copied or put in the search bar. An error is not kept, and
    /// repeating the latest one adds nothing.
    pub fn record(&mut self, result: &CalcResult, now: f64) -> Option<&Calculation> {
        let Answer::Value { display, copy_text } = &result.answer else { return None };
        let repeated = self.entries.first().is_some_and(|latest| {
            latest.expression == result.expression && latest.result == *display && latest.copy_text == *copy_text
        });
        if !repeated {
            let id = self.entries.iter().map(|e| e.id).max().unwrap_or(0).saturating_add(1);
            let entry = Calculation {
                id,
                expression: result.expression.clone(),
                result: display.clone(),
                copy_text: copy_text.clone(),
                created_at: now,
            };
            self.entries.insert(0, entry);
            self.entries.truncate(HISTORY_CAP);
        }
        self.entries.first()
    }

    pub fn remove(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Entries whose sum or answer holds the text; a blank text gives them all.
    pub fn search(&self, query: &str) -> Vec<&Calculation> {
        let query = query.trim().to_lowercase();
        let holds = |text: &str| text.to_lowercase().contains(&query);
        self.entries.iter().filter(|e| holds(&e.expression) || holds(&e.result) || holds(&e.copy_text)).collect()
    }
}

#[cfg(test)]
mod tests {
    //! From Tinycast's FavoritesTests, FallbackTests, EmojiSearchTests and CalculatorSuite.
    use super::*;
    use crate::calc::{calculate, Settings};

    #[test]
    fn ten_favorites_have_a_digit() {
        let digits: Vec<_> = (0..11).map(favorite_digit).collect();
        assert_eq!(digits.iter().flatten().collect::<String>(), "1234567890");
        assert_eq!(digits[9], Some('0'));
        assert_eq!(digits[10], None);
    }

    #[test]
    fn a_list_keeps_its_order_through_edits() {
        let mut pins: Arranged = serde_json::from_str(r#"["A","","A","B"]"#).unwrap();
        assert_eq!(pins.ids(), ["A", "B"]);
        assert!(pins.toggle("C"));
        pins.swap("C", "B");
        assert_eq!(pins.ids(), ["A", "C", "B"]);
        pins.swap("A", "missing");
        assert_eq!(pins.ids(), ["A", "C", "B"]);
        assert!(!pins.toggle("C"));
        assert_eq!(serde_json::to_string(&pins).unwrap(), r#"["A","B"]"#);
    }

    #[test]
    fn saved_fallback_order_leads_and_new_ones_follow() {
        let arranged = |available: &[&'static str], order: &[&str]| {
            let settings =
                FallbackSettings { order: order.iter().map(|o| o.to_string()).collect(), ..Default::default() };
            settings.arrange(available.to_vec(), |id| *id)
        };
        assert_eq!(arranged(&["ai", "files", "shell"], &[]), ["ai", "files", "shell"]);
        assert_eq!(arranged(&["ai", "files", "shell"], &["shell", "ai", "files"]), ["shell", "ai", "files"]);
        assert_eq!(arranged(&["ai", "link", "files"], &["files", "ai"]), ["files", "ai", "link"]);
        assert_eq!(arranged(&["ai", "files"], &["link", "files", "ai"]), ["files", "ai"]);
        assert!(arranged(&[], &["ai"]).is_empty());
        let ids: BTreeSet<_> = Builtin::ALL.iter().map(|b| b.id()).collect();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn a_long_heading_loses_its_middle() {
        for query in ["todo", "https://github.com/vgnshiyer/py-apple-books.git"] {
            assert_eq!(fallback_heading(query, 72), format!("Use “{query}” with…"));
        }
        assert_eq!(fallback_heading(&"b".repeat(20), 20), format!("Use “{}” with…", "b".repeat(20)));
        let title = fallback_heading(&"a".repeat(200), 20);
        assert!(title.ends_with("” with…") && title.contains("…a") && title.chars().count() <= 33);
        assert_eq!(fallback_heading("ab", 0), "Use “…” with…");
    }

    #[test]
    fn history_keeps_the_answer_and_its_copy_text() {
        let mut history = CalcHistory::default();
        let answer = |query: &str| calculate(query, &Settings::default(), 0.0).unwrap();
        let first = history.record(&answer("1000+250"), 1.0).unwrap().clone();
        assert_eq!((first.result.as_str(), first.copy_text.as_str()), ("1,250", "1250"));
        assert_eq!(history.record(&answer("1000+250"), 2.0), Some(&first));
        history.record(&answer(r#"uppercase "a,b""#), 3.0);
        assert_eq!(history.entries()[0].copy_text, "A,B");
        assert!(history.record(&answer("1kg + 1m"), 4.0).is_none());
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.search("1250"), [&first]);
        assert_eq!(history.search("a,B").len(), 1);
        assert_eq!(history.search(" ").len(), 2);

        let saved = serde_json::to_string(&history).unwrap();
        assert_eq!(serde_json::from_str::<CalcHistory>(&saved).unwrap(), history);
        history.remove(first.id);
        assert!(history.search("1250").is_empty());
        for n in 0..250 {
            history.record(&answer(&format!("{n}+1")), 5.0);
        }
        assert_eq!(history.entries().len(), HISTORY_CAP);
        history.clear();
        assert!(history.entries().is_empty());
    }
}
