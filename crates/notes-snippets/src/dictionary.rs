//! An English dictionary and thesaurus that works offline. Windows has none a program can ask.
//! `data/dictionary.bin` holds a compressed index, then compressed blocks of about 48 KB, sorted by word.
use crate::fold;
use flate2::read::ZlibDecoder;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, io::Read, sync::OnceLock};

static DATA: &[u8] = include_bytes!("../data/dictionary.bin");

#[derive(Deserialize)]
struct Index {
    /// First word, offset, length.
    blocks: Vec<(String, usize, usize)>,
    /// Irregular forms, such as `ran`.
    forms: HashMap<String, Vec<String>>,
    #[serde(skip)]
    body: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub word: String,
    pub pronunciation: String,
    pub senses: Vec<Sense>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sense {
    pub part: String,
    pub definition: String,
    pub examples: Vec<String>,
    pub synonyms: Vec<String>,
    pub opposites: Vec<String>,
}

type RawSense = (String, String, Vec<String>, Vec<String>, Vec<String>);

fn inflate(data: &[u8]) -> Option<String> {
    let mut out = String::new();
    ZlibDecoder::new(data).read_to_string(&mut out).ok()?;
    Some(out)
}

fn index() -> Option<&'static Index> {
    static INDEX: OnceLock<Option<Index>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            let size = u32::from_le_bytes(*DATA.strip_prefix(b"NWD1")?.first_chunk()?) as usize;
            let mut index: Index = serde_json::from_str(&inflate(DATA.get(8..8 + size)?)?).ok()?;
            index.body = 8 + size;
            Some(index)
        })
        .as_ref()
}

fn block(index: &Index, n: usize) -> Option<String> {
    let (_, offset, size) = index.blocks.get(n)?;
    inflate(DATA.get(index.body + offset..index.body + offset + size)?)
}

fn exact(index: &Index, key: &str) -> Vec<Entry> {
    let n = index.blocks.partition_point(|b| b.0.as_str() <= key);
    let Some(text) = n.checked_sub(1).and_then(|n| block(index, n)) else { return vec![] };
    text.lines()
        .filter_map(|line| line.split_once('\t').filter(|(k, _)| *k == key))
        .filter_map(|(_, json)| serde_json::from_str::<(String, String, Vec<RawSense>)>(json).ok())
        .map(|(word, pronunciation, senses)| Entry {
            word,
            pronunciation,
            senses: senses
                .into_iter()
                .map(|(part, definition, examples, synonyms, opposites)| Sense { part, definition, examples, synonyms, opposites })
                .collect(),
        })
        .collect()
}

/// Regular forms: `cities`, `boxes`, `stopped`, `making`, `bigger`.
fn stems(word: &str) -> Vec<String> {
    let mut found = vec![];
    for (ending, replacements) in [
        ("ies", &["y"][..]), ("es", &["", "e"]), ("s", &[""]), ("ied", &["y"]), ("ed", &["", "e"]), ("ing", &["", "e"]),
        ("ier", &["y"]), ("iest", &["y"]), ("er", &["", "e"]), ("est", &["", "e"]), ("'s", &[""]),
    ] {
        let Some(stem) = word.strip_suffix(ending).filter(|s| s.chars().count() >= 2) else { continue };
        found.extend(replacements.iter().map(|r| format!("{stem}{r}")));
        let mut last = stem.chars().rev();
        // stopp(ed) comes from stop.
        if let (Some(a), Some(b)) = (last.next(), last.next()) {
            if a == b {
                found.push(stem[..stem.len() - a.len_utf8()].into());
            }
        }
    }
    found
}

/// Entries for the word, or for the word it is a form of.
pub fn look_up(term: &str) -> Vec<Entry> {
    let Some(index) = index() else { return vec![] };
    let key = fold(term.trim());
    if key.is_empty() || key.len() > 200 {
        return vec![];
    }
    let mut found = exact(index, &key);
    // "ran" is only a form, but "left" is both a word and one.
    for base in index.forms.get(&key).into_iter().flatten() {
        found.extend(exact(index, base));
    }
    if found.is_empty() {
        found = stems(&key).iter().map(|s| exact(index, s)).find(|e| !e.is_empty()).unwrap_or_default();
    }
    // Everyday words before names: "may" before "May".
    found.sort_by_key(|e| e.word != term.trim() && e.word.chars().next().is_some_and(char::is_uppercase));
    found
}

/// Words that start with what was typed, in order.
pub fn suggest(prefix: &str, limit: usize) -> Vec<String> {
    let key = fold(prefix.trim());
    let Some(index) = index().filter(|_| !key.is_empty()) else { return vec![] };
    let start = index.blocks.partition_point(|b| b.0.as_str() < key.as_str()).saturating_sub(1);
    let mut words: Vec<String> = vec![];
    for n in start..(start + 3).min(index.blocks.len()) {
        for line in block(index, n).unwrap_or_default().lines() {
            let Some((word, _)) = line.split_once('\t') else { continue };
            if word.starts_with(&key) && words.last().is_none_or(|w| w != word) {
                words.push(word.into());
                if words.len() == limit {
                    return words;
                }
            } else if word > key.as_str() && !word.starts_with(&key) {
                return words;
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_words_and_their_forms() {
        let mango = look_up(" Mango ");
        assert_eq!(mango[0].word, "mango");
        assert!(mango[0].senses.iter().any(|s| s.part == "noun" && s.definition.contains("tree")));
        for (form, word) in [("ran", "run"), ("cities", "city"), ("hopped", "hop"), ("vexes", "vex"), ("zigzagged", "zigzag"), ("mice", "mouse"),
            ("biggest", "big"), ("cafe", "cafe"), ("café", "cafe")] {
            assert!(look_up(form).iter().any(|e| fold(&e.word) == word), "{form}");
        }
        assert!(look_up("happy")[0].senses.iter().any(|s| s.opposites.contains(&"unhappy".into())));
        assert!(look_up("xqzzy").is_empty() && look_up("").is_empty() && look_up("\u{10ffff}").is_empty() && look_up("!").is_empty());
        assert_eq!(look_up("may")[0].word, "may");
    }

    #[test]
    fn suggestions() {
        assert_eq!(suggest("mangos", 3)[0], "mangosteen");
        assert_eq!(suggest("a", 5).len(), 5);
        assert!(suggest("xqzz", 5).is_empty() && suggest(" ", 5).is_empty());
    }

    /// Every block must open, or some words would be missing without a word said.
    #[test]
    fn whole_file_is_readable() {
        let index = index().unwrap();
        let words: usize = (0..index.blocks.len()).map(|n| block(index, n).unwrap().lines().count()).sum();
        assert_eq!(words, 153_943);
    }
}
