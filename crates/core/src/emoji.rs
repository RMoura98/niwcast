//! Emoji and symbol search.
//!
//! Ported from Tinycast: Features/Emoji/Service/{EmojiIndex,FrequentEmojiStore}.swift and
//! Features/Emoji/Model/EmojiCatalog.swift.

use crate::text::{fold, tier_match, Tier};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const CATALOG: &str = include_str!("../data/emoji.txt");

/// Search words besides English, by language code.
const KEYWORDS: [(&str, &str); 8] = [
    ("de", include_str!("../data/emoji-keywords/de.txt")),
    ("es", include_str!("../data/emoji-keywords/es.txt")),
    ("fr", include_str!("../data/emoji-keywords/fr.txt")),
    ("ja", include_str!("../data/emoji-keywords/ja.txt")),
    ("ko", include_str!("../data/emoji-keywords/ko.txt")),
    ("pt", include_str!("../data/emoji-keywords/pt.txt")),
    ("ru", include_str!("../data/emoji-keywords/ru.txt")),
    ("zh", include_str!("../data/emoji-keywords/zh-Hans.txt")),
];

/// Categories in display order, with the code the data file uses.
const CATEGORIES: [(&str, &str); 14] = [
    ("sp", "Smileys & People"), ("an", "Animals & Nature"), ("fd", "Food & Drink"), ("ac", "Activity"),
    ("tp", "Travel & Places"), ("ob", "Objects"), ("sy", "Symbols"), ("fl", "Flags"), ("xa", "Arrows"),
    ("xc", "Currency"), ("xm", "Math"), ("xs", "Shapes & Punctuation"), ("xj", "CJK Symbols"),
    ("xk", "Keys & Technical"),
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Emoji {
    /// The untoned form, which doubles as the id.
    pub glyph: String,
    pub name: String,
    pub category: &'static str,
    pub supports_skin_tone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkinTone {
    #[default]
    None,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

impl Emoji {
    pub fn with_tone(&self, tone: SkinTone) -> String {
        let modifier = match tone {
            SkinTone::Light => '\u{1F3FB}',
            SkinTone::MediumLight => '\u{1F3FC}',
            SkinTone::Medium => '\u{1F3FD}',
            SkinTone::MediumDark => '\u{1F3FE}',
            SkinTone::Dark => '\u{1F3FF}',
            SkinTone::None => return self.glyph.clone(),
        };
        if !self.supports_skin_tone {
            return self.glyph.clone();
        }
        // The modifier already forces the emoji form, so the variation selector goes.
        self.glyph.chars().filter(|c| *c != '\u{FE0F}').chain([modifier]).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmojiUse {
    pub glyph: String,
    pub count: u32,
    pub last_used: f64,
}

const HISTORY_CAP: usize = 300;

/// Which emoji the user picks. Save it as JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EmojiHistory {
    records: Vec<EmojiUse>,
}

impl EmojiHistory {
    pub fn record(&mut self, glyph: &str, now: f64) {
        let count = match self.records.iter().position(|r| r.glyph == glyph) {
            Some(index) => self.records.remove(index).count.saturating_add(1),
            None => 1,
        };
        self.records.insert(0, EmojiUse { glyph: glyph.to_owned(), count, last_used: now });
        self.records.truncate(HISTORY_CAP);
    }

    /// Newest first, which is how the grid's Frequently Used section is ordered.
    pub fn recent(&self) -> impl Iterator<Item = &str> {
        self.records.iter().map(|r| r.glyph.as_str())
    }

    /// Most used first; the more recent wins a tie.
    pub fn top(&self, limit: usize) -> Vec<&str> {
        let mut sorted: Vec<_> = self.records.iter().collect();
        sorted.sort_by(|a, b| b.count.cmp(&a.count).then(b.last_used.total_cmp(&a.last_used)));
        sorted.into_iter().take(limit).map(|r| r.glyph.as_str()).collect()
    }
}

struct Entry {
    emoji: Emoji,
    name: String,
    keywords: String,
    /// Its name in each extra language, which is the first word of its line in that pack.
    local_names: Vec<String>,
}

pub struct EmojiIndex {
    entries: Vec<Entry>,
}

/// Just under half a tier, so an equal-quality name match always wins.
const KEYWORD_PENALTY: i64 = 500;
/// Not in Tinycast: `foguete` means 🚀 before the astronauts who share the word.
const LOCAL_NAME_BONUS: i64 = 50;
const FREQUENT_LIMIT: usize = 100;
/// A complete leading name word: above an exact keyword, below the exact name.
const LEADING_WORD: i64 = 95_000;
/// Scattered query words rank below every literal phrase, name-only words first.
const NAME_WORDS: i64 = 60_000;
const MIXED_WORDS: i64 = 50_000;

impl EmojiIndex {
    /// English always works; `languages` such as `["pt-PT"]` add their own words.
    pub fn new(languages: &[&str]) -> Self {
        let mut packs: Vec<&str> = vec![];
        for language in languages {
            let code = language.split(['-', '_']).next().unwrap_or("").to_lowercase();
            if let Some((_, pack)) = KEYWORDS.iter().find(|(c, _)| *c == code) {
                if !packs.contains(pack) {
                    packs.push(pack);
                }
            }
        }
        Self::parse(CATALOG, &packs)
    }

    pub(crate) fn parse(raw: &str, packs: &[&str]) -> Self {
        let mut extra: HashMap<&str, Vec<&str>> = HashMap::new();
        for (glyph, words) in packs.iter().flat_map(|p| p.lines()).filter_map(|l| l.split_once('|')) {
            extra.entry(glyph).or_default().push(words);
        }
        let entries = raw
            .lines()
            .filter_map(|line| {
                let fields: Vec<&str> = line.splitn(5, '|').collect();
                let [glyph, name, category, tone, keywords] = fields[..] else { return None };
                let category = CATEGORIES.iter().find(|(code, _)| *code == category)?.1;
                let words = || extra.get(glyph).into_iter().flatten().copied();
                let keywords: Vec<&str> =
                    std::iter::once(keywords).chain(words()).filter(|k| !k.is_empty()).collect();
                Some(Entry {
                    name: fold(name),
                    keywords: fold(&keywords.join(",")),
                    local_names: words().filter_map(|w| w.split(',').next()).map(fold).collect(),
                    emoji: Emoji {
                        glyph: glyph.to_owned(),
                        name: name.to_owned(),
                        category,
                        supports_skin_tone: tone == "1",
                    },
                })
            })
            .collect();
        Self { entries }
    }

    /// The whole catalog in display order, for the grid.
    pub fn all(&self) -> impl Iterator<Item = &Emoji> {
        self.entries.iter().map(|e| &e.emoji)
    }

    pub fn get(&self, glyph: &str) -> Option<&Emoji> {
        self.all().find(|e| e.glyph == glyph)
    }

    /// Best first. A blank query returns nothing; use `all` for that.
    pub fn search(&self, query: &str, history: &EmojiHistory, limit: usize) -> Vec<&Emoji> {
        let folded = fold(query);
        let trimmed = folded.trim();
        let unwrapped = trimmed
            .strip_prefix(':')
            .and_then(|q| q.strip_suffix(':'))
            .filter(|q| !q.is_empty())
            .unwrap_or(trimmed);
        let words: Vec<&str> = unwrapped.split_whitespace().collect();
        let query = words.join(" ");
        if query.is_empty() {
            return vec![];
        }
        let terms = if words.len() > 1 { &words[..] } else { &[] };
        let top = history.top(FREQUENT_LIMIT);
        let mut scored: Vec<(i64, &Emoji)> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let used = top.iter().position(|g| *g == entry.emoji.glyph);
                let bonus = used.map_or(0, |rank| (FREQUENT_LIMIT - rank) as i64);
                Some((text_score(&query, terms, entry)? + bonus, &entry.emoji))
            })
            .collect();
        // Letters scattered over a name are only a guess for a typo: "rocket" is also in "right corner bracket".
        // Tinycast lists those below the real finds. Here they show only when there are none.
        if scored.iter().any(|(score, _)| *score >= MIXED_WORDS) {
            scored.retain(|(score, _)| *score >= MIXED_WORDS);
        }
        // Stable, so equal scores stay in catalog order.
        scored.sort_by_key(|(score, _)| -score);
        scored.into_iter().take(limit).map(|(_, emoji)| emoji).collect()
    }
}

fn text_score(query: &str, terms: &[&str], entry: &Entry) -> Option<i64> {
    let mut name_only = true;
    for term in terms.iter().filter(|t| !contains_word_start(t, &entry.name)) {
        if term.contains(',') || !contains_word_start(term, &entry.keywords) {
            return None;
        }
        name_only = false;
    }

    let name_match = tier_match(query, &entry.name);
    let mut best = name_match.map(|m| m.score());
    match name_match.map(|m| m.tier) {
        Some(Tier::Exact) => return best,
        Some(Tier::Prefix)
            if entry.name[query.len()..].chars().next().is_some_and(|c| !c.is_alphanumeric()) =>
        {
            best = Some(LEADING_WORD - entry.name.chars().count() as i64);
        }
        _ => {}
    }
    if !terms.is_empty() {
        let ordered =
            name_match.filter(|m| m.tier == Tier::Subsequence).map_or(0, |m| m.score());
        best = best.max(Some(if name_only { NAME_WORDS } else { MIXED_WORDS } + ordered));
    }
    for keyword in entry.keywords.split(',').filter(|k| !k.is_empty()) {
        if let Some(hit) = tier_match(query, keyword) {
            let is_name = entry.local_names.iter().any(|n| n == keyword);
            let bonus = if is_name { LOCAL_NAME_BONUS } else { 0 };
            best = best.max(Some(hit.score().min(LEADING_WORD) - KEYWORD_PENALTY + bonus));
            if hit.tier == Tier::Exact {
                break;
            }
        }
    }
    best
}

fn contains_word_start(term: &str, candidate: &str) -> bool {
    candidate.match_indices(term).any(|(at, _)| !candidate[..at].ends_with(char::is_alphanumeric))
}

#[cfg(test)]
mod tests;
