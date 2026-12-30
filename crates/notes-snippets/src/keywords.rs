//! Finds snippet keywords in what is typed. Holds only as much as the longest keyword, only in memory.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Snippets/Model/SnippetKeywordPolicy.swift
use std::time::{Duration, Instant};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

pub const PAUSE: Duration = Duration::from_secs(15);
const LONGEST: usize = 256;

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub snippet: String,
    /// As typed, for checking the text before the caret.
    pub keyword: String,
    /// How many times Backspace removes it.
    pub length: usize,
}

/// No Debug on purpose: what was typed must not end up in a log.
#[derive(Default)]
pub struct Matcher {
    /// Longest first, then by snippet, so the choice never depends on file order.
    keywords: Vec<Match>,
    longest: usize,
    typed: String,
    last: Option<Instant>,
}

fn length(s: &str) -> usize {
    s.graphemes(true).count()
}

impl Matcher {
    /// Pairs of snippet id and keyword.
    pub fn set(&mut self, keywords: impl IntoIterator<Item = (String, String)>) {
        self.keywords = keywords
            .into_iter()
            .map(|(snippet, keyword)| {
                let keyword: String = keyword.trim().to_lowercase().nfc().collect();
                Match { snippet, length: length(&keyword), keyword }
            })
            .filter(|k| (1..=LONGEST).contains(&k.length))
            .collect();
        self.keywords.sort_by(|a, b| b.length.cmp(&a.length).then_with(|| a.snippet.cmp(&b.snippet)));
        self.longest = self.keywords.first().map_or(0, |k| k.length);
        self.clear();
    }

    pub fn has_keywords(&self) -> bool {
        !self.keywords.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.typed.is_empty()
    }

    pub fn clear(&mut self) {
        self.typed.clear();
        self.last = None;
    }

    /// Call before each key: what came before a long pause no longer counts.
    pub fn expire(&mut self, now: Instant) {
        if self.last.is_some_and(|last| now.duration_since(last) > PAUSE) {
            self.clear();
        }
    }

    pub fn backspace(&mut self, now: Instant) {
        self.last = Some(now);
        if let Some((at, _)) = self.typed.grapheme_indices(true).next_back() {
            self.typed.truncate(at);
        }
    }

    pub fn typed(&mut self, text: &str, now: Instant) -> Option<Match> {
        self.last = Some(now);
        self.typed.extend(text.chars().flat_map(char::to_lowercase));
        let extra = length(&self.typed).saturating_sub(self.longest);
        if extra > 0 {
            let at = self.typed.grapheme_indices(true).nth(extra).map_or(self.typed.len(), |(i, _)| i);
            self.typed.drain(..at);
        }
        let found = self.keywords.iter().find(|k| self.typed.ends_with(&k.keyword)).cloned();
        if found.is_some() {
            self.clear();
        }
        found
    }
}

/// Puts an accent typed first (a dead key, such as `~` on a Portuguese keyboard) on the letter after it.
/// Windows types both characters when they don't combine.
pub fn combine(accent: char, next: char) -> String {
    let mark = match accent {
        '`' => '\u{300}',
        '´' | '\'' => '\u{301}',
        '^' => '\u{302}',
        '~' => '\u{303}',
        '¯' => '\u{304}',
        '˘' => '\u{306}',
        '˙' => '\u{307}',
        '¨' | '"' => '\u{308}',
        '°' | '˚' => '\u{30A}',
        '˝' => '\u{30B}',
        'ˇ' => '\u{30C}',
        '¸' => '\u{327}',
        '˛' => '\u{328}',
        _ => '\0',
    };
    if next == ' ' {
        return accent.into();
    }
    // Some layouts hand over the finished letter already.
    if mark != '\0' && [next].into_iter().nfd().any(|c| c == mark) {
        return next.into();
    }
    let joined: String = [next, mark].iter().collect::<String>().nfc().collect();
    if mark != '\0' && joined.chars().count() == 1 { joined } else { format!("{accent}{next}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(keywords: &[&str]) -> Matcher {
        let mut m = Matcher::default();
        m.set(keywords.iter().map(|k| (format!("{k}.md"), k.to_string())));
        m
    }

    fn type_all(m: &mut Matcher, text: &str) -> Vec<String> {
        text.chars().filter_map(|c| m.typed(&c.to_string(), Instant::now())).map(|f| f.snippet).collect()
    }

    #[test]
    fn matches_the_end_of_what_was_typed() {
        let mut m = matcher(&["!sig", "sig", " ;ADDR ", "", "ção"]);
        assert_eq!(type_all(&mut m, "hello !SIG and;addr"), ["!sig.md", " ;ADDR .md"]);
        assert_eq!(type_all(&mut m, "Ação"), ["ção.md"]);
        assert_eq!(m.typed("x", Instant::now()), None);
        assert_eq!(m.keywords[0].length, 5);
    }

    #[test]
    fn keeps_no_more_than_the_longest_keyword() {
        let mut m = matcher(&["abcd"]);
        type_all(&mut m, "my secret password");
        assert_eq!(m.typed, "word");
        m.clear();
        assert!(m.is_empty());
    }

    #[test]
    fn backspace_and_pauses() {
        let mut m = matcher(&["abc"]);
        let start = Instant::now();
        m.typed("abx", start);
        m.backspace(start);
        assert!(m.typed("c", start).is_some());
        m.typed("ab", start);
        m.expire(start + PAUSE);
        assert!(!m.is_empty());
        m.expire(start + PAUSE + Duration::from_millis(1));
        assert!(m.typed("c", start).is_none());
        for _ in 0..5 {
            m.backspace(start);
        }
        assert!(m.is_empty());
        assert!(!matcher(&[&"a".repeat(257)]).has_keywords());
    }

    #[test]
    fn accents() {
        assert_eq!(combine('~', 'a'), "ã");
        assert_eq!(combine('´', 'E'), "É");
        assert_eq!(combine('~', 'ã'), "ã");
        assert_eq!(combine('^', ' '), "^");
        assert_eq!(combine('~', 'k'), "~k");
        assert_eq!(combine('?', 'a'), "?a");
    }
}
