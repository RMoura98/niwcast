//! What a file search looks for and how a name scores.
//! Ported from Tinycast: `Sources/FileIndexing/Model/FileSearchQuery.swift` (AGPL-3.0).

use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub const RESULT_LIMIT: usize = 200;
pub const RECENT_LIMIT: usize = 20;
pub const LAUNCHER_LIMIT: usize = 5;
/// Below this a query matches too many names to be useful in the main search.
pub const LAUNCHER_MIN_CHARS: usize = 3;
pub const PRIOR_WEIGHT: i32 = 1_500;
const NON_ASCII: u64 = 1 << 40;

#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    pub terms: Vec<Vec<u8>>,
    whole: Vec<u8>,
    pub mask: u64,
    term_masks: Vec<u64>,
    /// Set when the text reads as a path, which is then also checked on disk.
    pub location: Option<String>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Hits {
    pub held: u8,
    pub starting_words: u8,
}

impl Query {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let location = location(text);
        let terms: Vec<Vec<u8>> =
            terms(text).into_iter().map(|t| fold(t).into_bytes()).filter(|t| !t.is_empty()).collect();
        if terms.is_empty() && location.is_none() {
            return None;
        }
        let term_masks: Vec<u64> = terms.iter().map(|t| mask(t)).collect();
        Some(Self {
            whole: terms.join(&b' '),
            mask: term_masks.iter().fold(0, |a, b| a | b),
            term_masks,
            terms,
            location,
        })
    }

    /// Each term owns one bit of a `u8`, so folders can stand in for at most eight.
    pub fn reaches_folders(&self) -> bool {
        (2..=8).contains(&self.terms.len())
    }

    pub fn every_term(&self) -> u8 {
        ((1u16 << self.terms.len().min(8)) - 1) as u8
    }

    /// `None` unless the name holds every term.
    pub fn score(&self, name: &[u8], name_mask: u64, prior: i8) -> Option<i32> {
        with_folded(name, name_mask, |name| {
            let lead = self.terms.first()?;
            let first = find(lead, name)?;
            for term in &self.terms[1..] {
                find(term, name)?;
            }
            let whole_at = if self.terms.len() == 1 { Some(first) } else { find(&self.whole, name) };
            let mut score = base(name, prior) + lead_score(lead, first, name);
            if whole_at == Some(0) && name.len() == self.whole.len() {
                score += 4_000;
            } else if self.terms.len() > 1 && whole_at.is_some() {
                score += 1_500;
            }
            Some(score)
        })
    }

    /// For a name that holds only some terms, while its folders hold the rest.
    pub fn score_holding(&self, name: &[u8], name_mask: u64, held: u8, prior: i8) -> Option<i32> {
        with_folded(name, name_mask, |name| {
            let lead = self.terms.get(held.trailing_zeros() as usize)?;
            let first = find(lead, name)?;
            let exact = if first == 0 && name.len() == lead.len() { 4_000 } else { 0 };
            Some(base(name, prior) + lead_score(lead, first, name) + exact)
        })
    }

    pub fn hits(&self, name: &[u8], name_mask: u64) -> Hits {
        let mut candidates = 0u8;
        for (i, m) in self.term_masks.iter().enumerate().take(8) {
            if name_mask & m == *m {
                candidates |= 1 << i;
            }
        }
        if candidates == 0 {
            return Hits::default();
        }
        with_folded(name, name_mask, |name| {
            let mut hits = Hits::default();
            for (i, term) in self.terms.iter().enumerate().take(8) {
                if candidates & (1 << i) == 0 {
                    continue;
                }
                if let Some(first) = find(term, name) {
                    hits.held |= 1 << i;
                    if starts_word(term, name, first) {
                        hits.starting_words |= 1 << i;
                    }
                }
            }
            hits
        })
    }
}

fn base(name: &[u8], prior: i8) -> i32 {
    i32::from(prior) * PRIOR_WEIGHT - 4 * name.len() as i32
}

/// Whether the main search should ask the index: long enough, or a path.
pub fn answers_launcher(text: &str) -> bool {
    let text = text.trim();
    text.chars().count() >= LAUNCHER_MIN_CHARS || (location(text).is_some() && terms(text).is_empty())
}

/// No name holds a separator, so a typed path searches its parts through folders.
fn terms(text: &str) -> Vec<&str> {
    let text = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => rest,
        _ => text,
    };
    let text = if has_drive(text) { &text[2..] } else { text };
    text.split(|c: char| c.is_whitespace() || c == '/' || c == '\\').filter(|t| !t.is_empty()).collect()
}

fn has_drive(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b.get(2).is_none_or(|c| matches!(c, b'/' | b'\\'))
}

/// Network paths (`\\server\share`) are left alone: checking one can hang, and signs in to that server.
fn location(text: &str) -> Option<String> {
    // Explorer's "Copy as path" adds quotes.
    let text = text.strip_prefix('"').map_or(text, |t| t.strip_suffix('"').unwrap_or(t));
    if text.contains('\0') || super::policy::is_network(text) {
        return None;
    }
    let home = text == "~" || text.starts_with("~/") || text.starts_with("~\\");
    (home || has_drive(text) || (cfg!(not(windows)) && text.starts_with('/'))).then(|| text.to_owned())
}

/// Lowercase without accents.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

/// Also covers the folded spelling, so `resume` still passes for `Résumé`.
pub fn name_mask(name: &str) -> u64 {
    let raw = mask(name.as_bytes());
    if raw & NON_ASCII == 0 { raw } else { raw | mask(fold(name).as_bytes()) }
}

fn mask(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |m, b| {
        m | match b {
            b'a'..=b'z' => 1 << (b - b'a'),
            b'A'..=b'Z' => 1 << (b - b'A'),
            b'0'..=b'9' => 1 << (26 + b - b'0'),
            b'.' => 1 << 36,
            b'_' => 1 << 37,
            b'-' => 1 << 38,
            b' ' => 1 << 39,
            0x80.. => NON_ASCII,
            _ => 0,
        }
    })
}

fn with_folded<T>(name: &[u8], name_mask: u64, body: impl FnOnce(&[u8]) -> T) -> T {
    if name_mask & NON_ASCII == 0 {
        return body(name);
    }
    body(fold(&String::from_utf8_lossy(name)).as_bytes())
}

fn lead_score(lead: &[u8], first: usize, name: &[u8]) -> i32 {
    let mut score = if first == 0 {
        2_000
    } else if is_boundary(name, first) {
        1_000
    } else {
        0
    };
    // `report` should find `report.pdf` ahead of `reporting.pdf`.
    if name.get(first + lead.len()).is_none_or(|b| !is_alphanumeric(*b)) {
        score += 500;
    }
    score
}

fn starts_word(term: &[u8], name: &[u8], first: usize) -> bool {
    let mut at = first;
    while at > 0 && !is_boundary(name, at) {
        match find(term, &name[at + 1..]) {
            Some(next) => at += 1 + next,
            None => return false,
        }
    }
    true
}

/// `needle` is already lowercase.
fn find(needle: &[u8], haystack: &[u8]) -> Option<usize> {
    let (&head, rest) = needle.split_first()?;
    let last = haystack.len().checked_sub(needle.len())?;
    (0..=last).find(|&i| {
        haystack[i].to_ascii_lowercase() == head
            && haystack[i + 1..].iter().zip(rest).all(|(h, n)| h.to_ascii_lowercase() == *n)
    })
}

fn is_alphanumeric(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b >= 0x80
}

fn is_boundary(name: &[u8], at: usize) -> bool {
    let before = name[at - 1];
    !is_alphanumeric(before) || (before.is_ascii_lowercase() && name[at].is_ascii_uppercase())
}

/// Where the typed words sit in `title`, in UTF-16 units, for the bold letters in a row.
pub fn highlights(text: &str, title: &str) -> Vec<(usize, usize)> {
    let mut folded = String::new();
    let mut origin = vec![]; // for each folded byte, the UTF-16 range of the character it came from
    let mut at = 0;
    for c in title.chars() {
        let before = folded.len();
        folded.push_str(&fold(c.encode_utf8(&mut [0; 4])));
        origin.resize(origin.len() + folded.len() - before, (at, at + c.len_utf16()));
        at += c.len_utf16();
    }
    let mut ranges: Vec<(usize, usize)> = terms(text.trim())
        .into_iter()
        .filter_map(|t| {
            let t = fold(t);
            let start = find(t.as_bytes(), folded.as_bytes())?;
            Some((origin[start].0, origin[start + t.len() - 1].1))
        })
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(usize, usize)> = vec![];
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, name: &str) -> Option<i32> {
        Query::parse(query)?.score(name.as_bytes(), name_mask(name), 0)
    }

    #[test]
    fn better_names_score_higher() {
        assert!(score("report", "report") > score("report", "report.pdf"));
        assert!(score("report", "report.pdf") > score("report", "reporting.pdf"));
        assert!(score("report", "my report.pdf") > score("report", "myreport.pdf"));
        assert!(score("surge", "FooSurge.txt") > score("surge", "foosurge.txt"));
        assert!(score("annual report", "annual report.pdf") > score("annual report", "report annual.pdf"));
        assert_eq!(score("report x", "report.pdf"), None);
        assert!(score("resume", "Résumé.docx").is_some());
        assert!(score("résumé", "resume.docx").is_some());
    }

    #[test]
    fn paths_become_terms_and_locations() {
        let q = Query::parse(r"C:\Users\me").unwrap();
        assert_eq!(q.terms, [b"users".to_vec(), b"me".to_vec()]);
        assert_eq!(q.location.as_deref(), Some(r"C:\Users\me"));
        assert_eq!(Query::parse("\"C:\\a b\"").unwrap().location.as_deref(), Some(r"C:\a b"));
        assert_eq!(Query::parse(r"\\server\share").unwrap().location, None);
        assert_eq!(Query::parse("~").unwrap().terms.len(), 0);
        assert_eq!(Query::parse("c:notes").unwrap().location, None);
        assert_eq!(Query::parse("  "), None);
        assert!(!answers_launcher("ab") && answers_launcher("abc") && answers_launcher("~"));
    }

    #[test]
    fn highlights_use_utf16() {
        assert_eq!(highlights("cafe", "😀 Café.txt"), [(3, 7)]);
        assert_eq!(highlights("ab bc", "abc"), [(0, 3)]);
        assert_eq!(highlights("zz", "abc"), []);
        // One letter that folds to more bytes, or to none.
        assert_eq!(highlights("i", "İ"), [(0, 1)]);
    }
}
