//! Tinycast's Tests/TinycastTests/Features/Emoji/{EmojiSearchTests,EmojiTests}.swift, without the
//! ones about its grid, pins and settings.

use super::*;

fn search<'a>(index: &'a EmojiIndex, query: &str) -> Vec<&'a str> {
    index.search(query, &EmojiHistory::default(), 100).into_iter().map(|e| e.glyph.as_str()).collect()
}

fn history(records: &[(&str, u32, f64)]) -> EmojiHistory {
    let records = records
        .iter()
        .map(|(glyph, count, last_used)| EmojiUse {
            glyph: (*glyph).to_owned(),
            count: *count,
            last_used: *last_used,
        })
        .collect();
    EmojiHistory { records }
}

#[test]
fn catalog_names_and_aliases_reach_their_expected_rank() {
    let index = EmojiIndex::new(&[]);
    for (query, glyph, rank) in [
        ("pray", "🙏", 5), (":+1:", "👍", 1), (":-1:", "👎", 1), (":rocket:", "🚀", 1),
        ("hand waving", "👋", 1), ("face joy", "😂", 1), ("tears joy", "😂", 1), ("birthday", "🎂", 1),
        ("party", "🎉", 1), ("states united", "🇺🇸", 1),
        ("face screaming in fear", "😱", 1), ("leaf fluttering in wind", "🍃", 1),
        ("family: man boy", "👨‍👦", 1), ("family: man  girl", "👨‍👧", 1),
        ("couple with heart: woman man", "👩‍❤️‍👨", 1),
    ] {
        assert!(search(&index, query).iter().take(rank).any(|g| *g == glyph), "{query}");
    }
}

#[test]
fn other_languages_rank_in_the_first_three() {
    for (languages, query, glyph) in [
        (&["fr-FR", "ja-JP", "en-US"][..], "poulet", "🐔"),
        (&["fr-FR", "ja-JP", "en-US"], "gateau", "🎂"),
        (&["fr-FR", "ja-JP", "en-US"], "gâteau d'anniversaire", "🎂"),
        (&["fr-FR", "ja-JP", "en-US"], "allemagne", "🇩🇪"),
        (&["fr-FR", "ja-JP", "en-US"], "ねこ", "🐱"),
        (&["fr-FR", "ja-JP", "en-US"], "寿司", "🍣"),
        (&["zh-Hans-CN", "en-US"], "猫", "🐱"),
        (&["zh-Hans-CN", "en-US"], "汉堡", "🍔"),
        (&["zh-Hans-CN", "en-US"], "cat", "🐱"),
        // Niwcast's own: Portuguese.
        (&["pt-PT"], "foguete", "🚀"),
    ] {
        let index = EmojiIndex::new(languages);
        assert!(search(&index, query).iter().take(3).any(|g| *g == glyph), "{query}");
    }
}

#[test]
fn adding_localized_terms_preserves_the_english_top_five() {
    let english = EmojiIndex::new(&["en-US"]);
    let multilingual = EmojiIndex::new(&["fr-FR", "ja-JP", "en-US"]);
    assert!(search(&multilingual, "poulet").contains(&"🍗"));
    for query in ["chicken", "birthday", "party", "pray", "red heart", "hand waving", "cat"] {
        let top = |index| search(index, query).into_iter().take(5).collect::<Vec<_>>();
        assert_eq!(top(&english), top(&multilingual), "{query}");
    }
}

#[test]
fn queries_fold_and_match_word_starts_in_any_order() {
    let index = EmojiIndex::new(&[]);
    for (query, found) in [("hand waving", true), ("and waving", false), ("hello missing", false)] {
        assert_eq!(search(&index, query).contains(&"👋"), found, "{query}");
    }
    assert_eq!(search(&index, "  RED\t HEART\n"), search(&index, "red heart"));
    assert_eq!(search(&index, "piñata"), search(&index, "ＰＩＮＡＴＡ"));
    assert!(search(&index, " ").is_empty());
    assert!(search(&index, "quuxxyz").is_empty());
}

#[test]
fn terms_respect_keyword_boundaries_and_phrase_order() {
    let index = EmojiIndex::parse("A|zebra|ob|0|red,blue\nB|ladybug bug|ob|0|red", &[]);
    assert!(!search(&index, "db").contains(&"A"));
    assert!(!search(&index, "red,blue zebra").contains(&"A"));
    assert_eq!(search(&index, "red blue")[0], "A");
    assert_eq!(search(&index, "bug red")[0], "B");

    let index = EmojiIndex::parse("A|zebra|ob|0|red blue\nB|blue red|ob|0|\nC|zebra|ob|0|red,blue", &[]);
    assert_eq!(search(&index, "red blue"), ["A", "B", "C"]);
    assert_eq!(search(&index, "blue red")[0], "B");

    let index = EmojiIndex::parse("A|red balloon|ob|0|\nB|zebra|ob|0|red\nC|redwood|ob|0|\nD|red|ob|0|", &[]);
    assert_eq!(search(&index, "red"), ["D", "A", "B", "C"]);
}

#[test]
fn use_breaks_ties_but_never_outranks_a_better_match() {
    let index = EmojiIndex::new(&[]);
    let mut used = EmojiHistory::default();
    used.record("🙏", 1.0);
    assert_eq!(index.search("pray", &used, 1)[0].glyph, "🙏");
    assert_eq!(index.search("face", &used, 12).len(), 12);
    assert!(index.search("face", &used, 0).is_empty());

    let index = EmojiIndex::parse("A|alpha|ob|0|\nB|beta|ob|0|alpha", &[]);
    assert_eq!(index.search("alpha", &history(&[("B", 1, 1.0)]), 1)[0].glyph, "A");

    let index = EmojiIndex::parse("A|alpha|ob|0|red\nB|beta|ob|0|red", &[]);
    let first = |history| index.search("red", &history, 1)[0].glyph.clone();
    assert_eq!(first(history(&[("A", 2, 100.0), ("B", 1, 200.0)])), "A");
    assert_eq!(first(history(&[("A", 2, 100.0), ("B", 2, 200.0)])), "B");
    assert_eq!(first(history(&[])), "A");
}

#[test]
fn a_new_use_in_a_full_history_evicts_its_oldest_glyph() {
    let mut used = EmojiHistory::default();
    for n in 0..300 {
        used.record(&n.to_string(), f64::from(n));
    }
    used.record("new", 300.0);
    assert_eq!(used.records[0].glyph, "new");
    assert_eq!(used.records.len(), 300);
    assert!(!used.records.iter().any(|r| r.glyph == "0"));
}

#[test]
fn the_catalog_is_whole_and_takes_skin_tones() {
    let index = EmojiIndex::new(&[]);
    let glyphs: std::collections::HashSet<_> = index.all().map(|e| &e.glyph).collect();
    assert_eq!(glyphs.len(), index.all().count());
    for (_, category) in CATEGORIES {
        assert!(index.all().any(|e| e.category == category), "{category}");
    }
    let wave = index.get("👋").unwrap();
    assert!(wave.supports_skin_tone);
    assert_eq!(wave.with_tone(SkinTone::Dark), "👋🏿");
    assert_eq!(index.get("☝️").unwrap().with_tone(SkinTone::Light), "☝🏻");
    assert_eq!(index.get("👨‍👦").unwrap().with_tone(SkinTone::Dark), "👨‍👦");
}
