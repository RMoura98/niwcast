//! Folding and the two matchers.
//!
//! Ported from Tinycast: Platform/Localization/SearchNormalization.swift,
//! Features/Launcher/Model/{SearchRelevance,LauncherMatch,ScriptRomanization}.swift.
//! Han, kana and Hangul are not romanised here, because Tinycast leans on ICU for them.

use unicode_normalization::UnicodeNormalization;

/// Case, accent and width blind, and independent of the system language.
pub fn fold(value: &str) -> String {
    if value.chars().all(|c| (c as u32) < 0xAD) {
        return value.to_lowercase();
    }
    let narrow = value.chars().filter(|c| !is_format(*c)).map(|c| match c as u32 {
        0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        0x3000 => ' ',
        _ => c,
    });
    let lower: String = narrow.collect::<String>().to_lowercase();
    // Only the Latin, Greek and Cyrillic marks go; recomposing keeps kana and Hangul whole.
    lower.nfd().filter(|c| !('\u{300}'..='\u{36F}').contains(c)).nfc().collect()
}

fn is_format(c: char) -> bool {
    matches!(c as u32, 0xAD | 0x600..=0x605 | 0x61C | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E
        | 0x2060..=0x2064 | 0x2066..=0x206F | 0xFEFF)
}

fn cyrillic(c: char) -> Option<&'static str> {
    Some(match c {
        'а' => "a", 'б' => "b", 'в' => "v", 'г' | 'ґ' => "g", 'д' => "d", 'е' => "e", 'ё' => "yo",
        'є' => "ye", 'ж' => "zh", 'з' => "z", 'и' | 'і' => "i", 'ї' => "yi", 'й' => "y", 'к' => "k",
        'л' => "l", 'м' => "m", 'н' => "n", 'о' => "o", 'п' => "p", 'р' => "r", 'с' => "s", 'т' => "t",
        'у' | 'ў' => "u", 'ф' => "f", 'х' => "kh", 'ц' => "ts", 'ч' => "ch", 'ш' => "sh", 'щ' => "shch",
        'ъ' | 'ь' => "", 'ы' => "y", 'э' => "e", 'ю' => "yu", 'я' => "ya",
        _ => return None,
    })
}

/// A Cyrillic name the way it is typed on a Latin keyboard; `None` for anything else.
fn romanized(name: &str) -> Option<String> {
    if !name.chars().any(|c| ('\u{400}'..='\u{52F}').contains(&c)) {
        return None;
    }
    let mut out = String::new();
    for c in name.to_lowercase().nfc() {
        match cyrillic(c) {
            Some(latin) => out.push_str(latin),
            None if c.is_alphanumeric() => out.push(c),
            None => out.push(' '),
        }
    }
    let folded = fold(&out.split_whitespace().collect::<Vec<_>>().join(" "));
    (!folded.is_empty()).then_some(folded)
}

/// Text folded once per index change, never per keystroke.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchText {
    pub(crate) units: Vec<char>,
    /// Word starts no separator marks, such as a capital after a lowercase letter.
    pub(crate) humps: Vec<usize>,
}

impl SearchText {
    pub fn new(raw: &str, transliterated: bool) -> Self {
        let latin = if transliterated { romanized(raw) } else { None };
        match latin {
            Some(latin) => Self { units: latin.chars().collect(), humps: vec![] },
            None => Self { units: fold(raw).chars().collect(), humps: humps(raw) },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.units.is_empty()
    }

    pub fn string(&self) -> String {
        self.units.iter().collect()
    }

    /// Two texts as one phrase, so `brew search` reaches `Search` under `Brew`.
    pub(crate) fn joined(&self, other: &Self) -> Self {
        let mut units = self.units.clone();
        units.push(' ');
        units.extend(&other.units);
        let shift = self.units.len() + 1;
        let humps = self.humps.iter().copied().chain(other.humps.iter().map(|h| h + shift)).collect();
        Self { units, humps }
    }
}

/// ASCII only: its fold keeps every index, where another script's can shift them.
fn humps(raw: &str) -> Vec<usize> {
    let mut humps = vec![];
    let (mut before, mut previous) = (0u8, 0u8);
    for (offset, byte) in raw.bytes().enumerate() {
        if byte >= 0x80 {
            return vec![];
        }
        if (previous.is_ascii_lowercase() && byte.is_ascii_uppercase())
            || (previous.is_ascii_digit() && byte.is_ascii_alphabetic())
        {
            humps.push(offset);
        } else if before.is_ascii_uppercase() && previous.is_ascii_uppercase() && byte.is_ascii_lowercase() {
            // The capital before this lowercase letter ends an acronym and starts a word.
            humps.push(offset - 1);
        }
        (before, previous) = (previous, byte);
    }
    humps
}

// ---- The launcher's alignment ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Exact,
    /// `skipped` counts query separators with nothing to land on.
    Scored { score: i64, skipped: usize },
}

impl Outcome {
    pub(crate) fn value(self) -> i64 {
        match self {
            Outcome::Exact => i64::MAX,
            Outcome::Scored { score, .. } => score,
        }
    }
}

const MISS: i64 = i64::MIN;

fn is_separator(c: char) -> bool {
    matches!(c, '\t' | '\n' | ' ' | '(' | ')' | '-' | '.' | '/' | '[' | ']')
}

/// The best alignment of a query over a text, where a word start outscores any other letter.
pub fn align(query: &SearchText, target: &SearchText) -> Option<Outcome> {
    let (q, t) = (&query.units, &target.units);
    if q.is_empty() {
        return None;
    }
    if q == t {
        return Some(Outcome::Exact);
    }
    let letters = q.iter().filter(|c| !is_separator(**c)).count();
    if letters > t.len() || (letters > 2 && !is_rough_subsequence(q, t)) {
        return None;
    }

    let width = t.len();
    let mut previous = vec![MISS; width];
    let mut current = vec![MISS; width];
    // The first column the last kept row matched at; the next row starts after it.
    let mut anchor: Option<usize> = None;
    let (mut row_start, mut row_end) = (0, 0);
    let (mut matched, mut skipped) = (0usize, 0usize);

    for &unit in q {
        let unit_separates = is_separator(unit);
        let lower = anchor.map_or(0, |a| a + 1);
        // Matched separators count against letters still owed, so the bound can pass the end.
        let owed = letters as i64 - 1 - matched as i64;
        let upper = (width as i64 - owed.max(0)).max(0) as usize;
        let mut first = None;
        let mut gap_best = MISS;
        for column in lower..upper {
            if let Some(a) = anchor {
                if column >= a + 2 {
                    gap_best = gap_best.max(previous[column - 2]);
                }
            }
            let same = t[column] == unit;
            let both_separate = !same && unit_separates && is_separator(t[column]);
            if !same && !both_separate {
                current[column] = MISS;
                continue;
            }
            let points = if both_separate {
                1
            } else if column == 0 {
                4
            } else if (is_separator(t[column - 1]) && !is_separator(t[column])) || target.humps.contains(&column) {
                3
            } else {
                2
            };
            current[column] = if anchor.is_none() {
                points
            } else {
                let mut best = MISS;
                if previous[column - 1] != MISS {
                    best = previous[column - 1] + points;
                }
                if gap_best != MISS {
                    best = best.max(gap_best + points - 1);
                }
                best
            };
            first = first.or(Some(column));
        }
        if first.is_some() {
            anchor = first;
            matched += 1;
            (row_start, row_end) = (lower, upper);
            std::mem::swap(&mut previous, &mut current);
        } else if unit_separates {
            skipped += 1;
        } else {
            return None;
        }
    }
    anchor?;
    let score = previous[row_start..row_end].iter().copied().max().unwrap_or(MISS);
    (score != MISS).then_some(Outcome::Scored { score, skipped })
}

/// A query separator may skip ahead, so this only rules out a letter the text lacks.
fn is_rough_subsequence(q: &[char], t: &[char]) -> bool {
    let mut position = 0;
    for &unit in q {
        if is_separator(unit) {
            if t.get(position).is_some_and(|c| is_separator(*c)) {
                position += 1;
            }
            continue;
        }
        match t[position..].iter().position(|c| *c == unit) {
            Some(found) => position += found + 1,
            None => return false,
        }
    }
    true
}

/// How loose a fuzzy hit may be and still show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Sensitivity {
    Low,
    #[default]
    Medium,
    High,
}

impl Sensitivity {
    /// `query_length` is in the characters the outcome was scored against.
    pub fn accepts(self, outcome: Outcome, query_length: usize) -> bool {
        let Outcome::Scored { score, skipped } = outcome else { return true };
        let length = query_length as i64 - skipped as i64;
        match self {
            Sensitivity::Low => true,
            Sensitivity::Medium => score as f64 >= 1.5 * (length - 2) as f64 + 4.0,
            Sensitivity::High => score > 2 * length,
        }
    }
}

// ---- The tiered matcher emoji search uses ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Exact,
    Prefix,
    WordStart,
    Substring,
    Subsequence,
}

#[derive(Debug, Clone, Copy)]
pub struct TierMatch {
    pub tier: Tier,
    pub query_length: usize,
    pub candidate_length: usize,
    spread: i64,
}

impl TierMatch {
    pub fn score(&self) -> i64 {
        let length = self.candidate_length as i64;
        match self.tier {
            Tier::Exact => 100_000,
            Tier::Prefix => 90_000 - length,
            Tier::WordStart => 80_000 - length,
            Tier::Substring => 70_000 - length,
            Tier::Subsequence => self.spread,
        }
    }
}

/// Both sides must be folded already.
pub fn tier_match(query: &str, candidate: &str) -> Option<TierMatch> {
    let hit = |tier, spread| {
        Some(TierMatch {
            tier,
            query_length: query.chars().count(),
            candidate_length: candidate.chars().count(),
            spread,
        })
    };
    if query.is_empty() || query == candidate {
        return hit(Tier::Exact, 0);
    }
    if candidate.starts_with(query) {
        return hit(Tier::Prefix, 0);
    }
    if let Some(at) = candidate.find(query) {
        let word_start = !candidate[..at].ends_with(char::is_alphanumeric);
        return hit(if word_start { Tier::WordStart } else { Tier::Substring }, 0);
    }
    hit(Tier::Subsequence, subsequence_score(query, candidate)?)
}

fn subsequence_score(query: &str, candidate: &str) -> Option<i64> {
    let mut wanted = query.chars().peekable();
    let (mut score, mut run) = (0, 0);
    let mut last_hit: Option<usize> = None;
    let mut previous: Option<char> = None;
    for (index, c) in candidate.chars().enumerate() {
        if wanted.peek() == Some(&c) {
            let mut bonus = 1;
            if index > 0 && last_hit == Some(index - 1) {
                run += 1;
                bonus += run * 3;
            } else {
                run = 0;
            }
            match previous {
                None => bonus += 12,
                Some(p) if !p.is_alphanumeric() => bonus += 8,
                _ => {}
            }
            score += bonus;
            last_hit = Some(index);
            wanted.next();
            if wanted.peek().is_none() {
                return Some(score);
            }
        }
        previous = Some(c);
    }
    None
}
