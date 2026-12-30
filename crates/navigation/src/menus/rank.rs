//! Which entries a search finds, best first.
//! Ported from Tinycast (AGPL-3.0): Features/MenuSearch/Model/MenuSearchQuery.swift and
//! {SearchRelevance,FuzzyMatch}.swift. The title may match loosely, the path only literally: every
//! entry below a menu shares that menu's name.

use super::menu::Item;
use niwcast_core::text::{fold, tier_match, Tier};
use std::cmp::Reverse;

pub const LIMIT: usize = 200;

/// An entry's texts, folded once for each time a menu is read.
pub struct Texts {
    title: String,
    path: String,
}

impl Texts {
    pub fn new(item: &Item) -> Self {
        Self { title: fold(&item.title), path: fold(&item.path()) }
    }
}

/// Positions in `all`, best first.
pub fn rank(all: &[Texts], query: &str) -> Vec<usize> {
    let whole = fold(query.trim());
    if whole.is_empty() {
        return vec![];
    }
    let terms: Vec<&str> = whole.split_whitespace().collect();
    let mut found: Vec<_> = all
        .iter()
        .enumerate()
        .filter_map(|(index, it)| {
            let quality = quality(&whole, &it.title, true).max(quality(&whole, &it.path, false));
            let by_term: i64 = terms.iter().filter_map(|t| tier_match(t, &it.title)).map(|m| m.score()).sum();
            (quality.is_some() || by_term > 0).then_some((Reverse((quality, by_term)), &it.path, index))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().take(LIMIT).map(|(_, _, index)| index).collect()
}

fn quality(query: &str, text: &str, is_title: bool) -> Option<i64> {
    let hit = tier_match(query, text)?;
    let cell = match (is_title, hit.tier) {
        (true, Tier::Exact) => 6_500,
        (true, Tier::Prefix) => 3_000,
        (false, Tier::Exact) => 2_500,
        (true, Tier::WordStart) => 2_400,
        (false, Tier::Prefix) => 2_000,
        (true, Tier::Substring) => 1_800,
        (false, Tier::WordStart) => 1_500,
        (false, Tier::Substring) => 1_100,
        (true, Tier::Subsequence) => 1_000,
        (false, Tier::Subsequence) => return None,
    };
    let (length, wanted) = (hit.candidate_length.max(1) as f64, hit.query_length as f64);
    let position = if hit.tier == Tier::Subsequence {
        // Against what the same letters in one run at the start would score.
        let run = 13.0 + (wanted - 1.0) + 3.0 * wanted * (wanted - 1.0) / 2.0;
        (hit.score() as f64 / run).min(1.0)
    } else {
        let before = text.find(query).map_or(0, |at| text[..at].chars().count());
        1.0 / (1.0 + before as f64 / 4.0)
    };
    Some(cell + (99.0 * (0.6 * (wanted / length).min(1.0) + 0.4 * position)).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(items: &[(&[&str], &str)], query: &str) -> Vec<String> {
        let items: Vec<Item> = items
            .iter()
            .map(|(parents, title)| Item {
                title: title.to_string(),
                parents: parents.iter().map(|p| p.to_string()).collect(),
                keys: vec![],
                opens: false,
            })
            .collect();
        let texts: Vec<Texts> = items.iter().map(Texts::new).collect();
        rank(&texts, query).into_iter().map(|i| items[i].path()).collect()
    }

    // These follow Tinycast's MenuSearchTests.swift.
    #[test]
    fn title_loosely_and_path_literally() {
        let pdf: &[(&[&str], &str)] = &[(&["File", "Export as"], "PDF")];
        assert_eq!(found(pdf, "pd").len(), 1);
        assert_eq!(found(pdf, "exp").len(), 1);
        assert!(found(pdf, "fxa").is_empty());
    }

    #[test]
    fn a_title_beats_a_path() {
        let items: &[(&[&str], &str)] = &[(&["File", "Export as"], "PDF"), (&["View"], "Export Panel")];
        assert_eq!(found(items, "export"), ["View → Export Panel", "File → Export as → PDF"]);
    }

    #[test]
    fn exact_and_prefix_lead_and_reversed_words_still_match() {
        let f: &[&str] = &["File"];
        let items = [(f, "Report Annual"), (f, "My Annual Report"), (f, "Annual Report"), (f, "Annual Reporting Notes")];
        assert_eq!(
            found(&items, "annual report"),
            ["Annual Report", "Annual Reporting Notes", "My Annual Report", "Report Annual"].map(|t| format!("File → {t}"))
        );
        assert!(found(&items, "   ").is_empty());
    }

    #[test]
    fn equal_titles_go_by_path() {
        assert_eq!(found(&[(&["Format"], "Copy"), (&["Edit"], "Copy")], "copy"), ["Edit → Copy", "Format → Copy"]);
    }

    #[test]
    fn accents_and_the_limit() {
        assert_eq!(found(&[(&["Ficheiro"], "Impressão")], "impressao").len(), 1);
        let names: Vec<String> = (0..205).map(|n| format!("Report {n}")).collect();
        let items: Vec<(&[&str], &str)> = names.iter().map(|n| (&["File"][..], n.as_str())).collect();
        assert_eq!(found(&items, "report").len(), LIMIT);
    }
}
