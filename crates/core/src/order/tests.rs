//! Tinycast's Tests/TinycastTests/Features/Launcher/{FuzzTests,RankingTests}.swift. Left out: the
//! Chinese and Japanese names, which this port doesn't romanise, and window categories.

use super::*;
use crate::text::{align, tier_match, Tier};
use crate::usage::{normalize, UsageStore};

const NOW: f64 = 2_000_000_000.0;
const DAY: f64 = 86_400.0;

#[derive(Clone)]
struct Entry {
    name: String,
    profile: Profile,
    signals: Signals,
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

fn full(name: &str, alternates: &[&str], subtitle: Option<&str>, keywords: &[&str]) -> Entry {
    Entry {
        name: name.to_owned(),
        profile: Profile::new(name, &strings(alternates), subtitle, &strings(keywords)),
        signals: Signals { title: name.to_owned(), priority: 3, ..Signals::default() },
    }
}

fn entry(name: &str) -> Entry {
    full(name, &[], None, &[])
}

impl Entry {
    fn alias(mut self, alias: &str) -> Self {
        self.signals.alias = Some(SearchText::new(alias, false));
        self
    }
    fn used(mut self, frecency: f64, terms: &[&str]) -> Self {
        self.signals.usage = Usage { frecency, search_terms: strings(terms) };
        self
    }
    fn priority(mut self, priority: i32) -> Self {
        self.signals.priority = priority;
        self
    }
    fn boosts(mut self, terms: &[&str]) -> Self {
        self.signals.boosted_terms = strings(terms);
        self
    }
}

fn names(query: &str, entries: &[Entry]) -> Vec<String> {
    let found = entries.iter().map(|e| (&e.profile, e.signals.clone()));
    ranked(found, &Query::new(query), Sensitivity::High, 200)
        .into_iter()
        .map(|i| entries[i].name.clone())
        .collect()
}

fn outcome(query: &str, title: &str) -> Option<Outcome> {
    align(&SearchText::new(query, true), &SearchText::new(title, true))
}

#[test]
fn the_alignment_produces_the_pinned_score() {
    for (query, title, expected) in [
        ("s", "Safari", 4), ("s", "Clipboard History", 2), ("sa", "Safari", 6), ("sa", "Slack", 5),
        ("vsc", "Visual Studio Code", 8), ("gc", "Google Chrome", 6), ("ss", "System Settings", 6),
        ("settings", "System Settings", 17), ("settings", "Tinycast Settings", 17),
        ("sett", "System Settings", 9), ("chrome", "Google Chrome", 13),
        ("chrome", "Chrome Remote Desktop", 14), ("olu", "Set Volume", 6), ("code", "Xcode", 8),
        ("code", "Visual Studio Code", 9), ("sfr", "Safari", 6), ("notes", "Search Notes", 11),
        ("google chrome", "Google-Chrome", 28), ("vs code", "Visual Studio Code", 16),
        ("p", "TablePlus", 3), ("p", "1Password", 3), ("e", "HTMLEditor", 3), ("l", "HTMLEditor", 2),
        ("s", "CaféStack", 2),
    ] {
        let score = match outcome(query, title) {
            Some(Outcome::Scored { score, .. }) => Some(score),
            _ => None,
        };
        assert_eq!(score, Some(expected), "{query} in {title}");
    }
}

#[test]
fn alignment_distinguishes_exact_names_missing_letters_and_separators() {
    for (query, title, expected) in [
        ("brew", "Brew", Some(Outcome::Exact)),
        ("微信", "微信", Some(Outcome::Exact)),
        ("xyz", "Safari", None),
        ("safarix", "Safari", None),
        ("", "Safari", None),
        ("vs-code", "vscode", Some(Outcome::Scored { score: 14, skipped: 1 })),
        ("a--", "a---", Some(Outcome::Scored { score: 8, skipped: 0 })),
    ] {
        assert_eq!(outcome(query, title), expected, "{query} in {title}");
    }
}

#[test]
fn joining_search_text_preserves_camel_case_word_starts() {
    let joined = SearchText::new("Search", true).joined(&SearchText::new("OrbStack", true));
    assert_eq!(joined.humps.to_vec(), [10]);
}

#[test]
fn sensitivity_filters_the_alignment() {
    use Sensitivity::{High, Low, Medium};
    for (query, title, level, accepted) in [
        ("olu", "Set Volume", High, false), ("olu", "Set Volume", Medium, true),
        ("code", "Xcode", High, false), ("code", "Xcode", Medium, true),
        ("pec", "Accessibility Inspector", Sensitivity::default(), true),
        ("vsc", "Visual Studio Code", High, true), ("chrome", "Google Chrome", High, true),
        ("stack", "OrbStack", High, true), ("password", "1Password", High, true),
        ("edit", "BBEdit", High, true), ("s", "Clipboard History", Medium, false),
        ("s", "Clipboard History", Low, true), ("sfr", "Safari", Low, true),
    ] {
        let length = SearchText::new(query, true).units.len();
        let passes = outcome(query, title).is_some_and(|o| level.accepts(o, length));
        assert_eq!(passes, accepted, "{query} in {title}");
    }
    assert!(High.accepts(Outcome::Exact, 99));
}

#[test]
fn search_text_folds_names() {
    for (name, expected) in [
        ("Телеграм", "telegram"), ("Café Noir", "cafe noir"), ("ｃａｆｅ", "cafe"),
        ("Visual Studio Code", "visual studio code"), ("\u{200E}Safari", "safari"),
    ] {
        assert_eq!(SearchText::new(name, true).string(), expected);
    }
}

#[test]
fn a_profile_drops_repeated_names_and_placeholders() {
    let settings = full(
        "System Settings",
        &["System Settings", "系统设置"],
        None,
        &["ALTERNATE_NAME_1", "System Settings", "Preferences"],
    )
    .profile;
    let text = |all: &[SearchText]| all.iter().map(SearchText::string).collect::<Vec<_>>();
    assert_eq!(text(&settings.alternates), ["系统设置"]);
    assert_eq!(text(&settings.keywords), ["preferences"]);

    let command = full("Search", &[], Some("Brew"), &[]).profile;
    assert_eq!(command.subtitle.map(|s| s.string()).as_deref(), Some("brew"));
    assert_eq!(text(&command.keywords), ["search brew", "brew search"]);
    assert!(full("Zed", &[], Some("zed"), &[]).profile.subtitle.is_none());
}

#[test]
fn the_expected_entry_wins() {
    let sub = |name, subtitle| full(name, &[], Some(subtitle), &[]);
    let fantastical = || full("Fantastical", &[], None, &["calendar"]);
    for (query, entries, first) in [
        // Aliases and subtitles.
        ("fig", vec![entry("Fig"), entry("Figma").alias("fig")], "Figma"),
        ("brew", vec![entry("Brewer"), sub("Search", "Brew")], "Search"),
        ("sp", vec![entry("Spotify"), entry("Arc").alias("spaces")], "Arc"),
        ("ma", vec![sub("Search", "Maps"), entry("Maps")], "Maps"),
        // Boosts and learned terms.
        ("chat", vec![entry("ChatGPT"), entry("AI Chat").boosts(&["ai", "chat"])], "AI Chat"),
        (
            "chat",
            vec![entry("ChatGPT").used(300.0, &[]), entry("AI Chat").used(101.0, &[]).boosts(&["chat"])],
            "ChatGPT",
        ),
        ("notes", vec![entry("Search Notes").used(900.0, &["notes"]), entry("Notes")], "Notes"),
        ("not", vec![entry("Not"), entry("Notes").used(200.0, &["not"])], "Notes"),
        ("sa", vec![entry("Safari"), entry("Slack").used(150.0, &["sa"])], "Slack"),
        ("s", vec![entry("Slack").used(400.0, &[]), entry("Safari").used(101.0, &["safari"])], "Safari"),
        ("cale", vec![entry("Calendar"), fantastical().used(150.0, &["cal"])], "Fantastical"),
        ("cale", vec![entry("Calendar"), fantastical().used(150.0, &["ca"])], "Calendar"),
        // Alignment, then frecency, then kind.
        (
            "chrome",
            vec![entry("Google Chrome").used(800.0, &[]), entry("Chrome Remote Desktop")],
            "Chrome Remote Desktop",
        ),
        ("s", vec![entry("Safari"), entry("Slack").used(200.0, &[])], "Slack"),
        ("ap", vec![entry("AirPort Utility"), entry("App Store")], "App Store"),
        ("dev", vec![entry("Desk View").priority(4), entry("Device Hub").priority(1)], "Device Hub"),
        ("ap", vec![entry("App Store"), entry("AirPort Utility").used(200.0, &[])], "AirPort Utility"),
        (
            "settings",
            vec![entry("Tinycast Settings"), entry("System Settings").priority(4)],
            "System Settings",
        ),
    ] {
        assert_eq!(names(query, &entries).first().map(String::as_str), Some(first), "{query}");
    }
}

#[test]
fn a_later_alias_word_helps_only_when_its_score_is_strong_enough() {
    let appearance = entry("Toggle System Appearance").alias("toggle light / dark");
    assert_eq!(names("dark", &[entry("Safari"), appearance.clone()]), ["Toggle System Appearance"]);
    assert_eq!(names("dark", &[appearance, entry("Darkroom")]), ["Darkroom", "Toggle System Appearance"]);
    assert!(names("term", &[entry("Ghostty").alias("myterm")]).is_empty());
}

#[test]
fn names_and_alternate_titles_rank_while_keywords_only_find() {
    assert_eq!(names("item", &[entry("Item 10"), entry("Item 2")]), ["Item 2", "Item 10"]);
    let calendar = full("Calendar", &[], None, &["iCal"]);
    assert_eq!(names("ical", &[calendar, entry("iCal Import")]), ["iCal Import", "Calendar"]);
    let utility = full("Utility", &[], None, &["sysadmin"]);
    let settings = full("系统设置", &["System Settings"], None, &[]);
    assert_eq!(names("sys", &[utility, settings]), ["系统设置", "Utility"]);
}

#[test]
fn browse_order_prefers_usage_then_alias_then_kind_then_title() {
    let entries = [
        entry("Zed"), entry("Arc").alias("a"), entry("Maps").used(300.0, &[]), entry("Mail").priority(4),
    ];
    let order: Vec<&str> =
        by_usage(entries.iter().map(|e| e.signals.clone())).into_iter().map(|i| &entries[i].name[..]).collect();
    assert_eq!(order, ["Maps", "Arc", "Mail", "Zed"]);
}

fn launcher_index() -> Vec<Entry> {
    let app = |name: &str, alternates: &[&str]| full(name, alternates, None, &[]).priority(4);
    let mut index: Vec<Entry> = [
        "Screen Sharing", "Calculator", "Xcode", "Google Chrome", "AirPort Utility", "Notes", "微信",
        "网易云音乐", "Телеграм", "Café Noir",
    ]
    .iter()
    .map(|name| app(name, &[]))
    .collect();
    index.extend([
        app("Safari", &["浏览器"]),
        app("Slack", &["Work Chat"]),
        app("System Settings", &["System Preferences", "Preferences", "Settings"]),
        app("Calendar", &["iCal"]),
        app("Contacts", &["Address Book"]),
        full("Visual Studio Code", &[], None, &["Code"]).priority(4),
        entry("Game Center").priority(1),
        entry("Sound").priority(1),
        entry("Tinycast Settings"),
        entry("Calculator History"),
        entry("AI Chat").boosts(&["ai", "chat"]),
        entry("Search Files"),
        entry("Switch Windows"),
        entry("Search Notes"),
        entry("Show Notes"),
        entry("Set Volume"),
        full("Search", &[], Some("Brew"), &[]),
        full("Upgrade", &[], Some("Brew"), &[]),
        full("Signature Block", &["sig"], None, &[]),
    ]);
    index
}

#[test]
fn a_dense_index_finds_what_was_meant() {
    let index = launcher_index();
    for (query, expected) in [
        ("settings", "System Settings"), ("sett", "System Settings"), ("preferences", "System Settings"),
        ("ical", "Calendar"), ("address book", "Contacts"), ("work chat", "Slack"),
        ("vsc", "Visual Studio Code"), ("code", "Visual Studio Code"), ("gc", "Google Chrome"),
        ("calcu", "Calculator"), ("ai", "AI Chat"), ("notes", "Notes"), ("cafe", "Café Noir"),
        ("ｃａｆｅ", "Café Noir"), ("微信", "微信"), ("telegram", "Телеграм"), ("sig", "Signature Block"),
        ("brew", "Search"), ("window", "Switch Windows"),
    ] {
        assert_eq!(names(query, &index).first().map(String::as_str), Some(expected), "{query}");
    }
    assert!(!names("ll", &index).contains(&"Safari".to_owned()));
    assert!(!names("olu", &index).contains(&"Set Volume".to_owned()));
}

#[test]
fn a_recent_pick_learns_the_typed_query_and_shorter_prefixes() {
    for (query, visited, typed, days_ago, expected) in [
        ("sa", "Slack", "sa", 0.0, "Slack"), ("s", "Slack", "sa", 0.0, "Slack"),
        ("sa", "Slack", "sa", 18.0, "Safari"), ("ss", "System Settings", "ss", 0.0, "System Settings"),
        ("c", "Contacts", "", 0.0, "Contacts"),
    ] {
        let mut store = UsageStore::default();
        store.visit(visited, Some(typed), NOW - days_ago * DAY);
        let mut index = launcher_index();
        for entry in index.iter_mut().filter(|e| e.name == visited) {
            entry.signals.usage = store.usage(visited, NOW);
        }
        assert_eq!(names(query, &index).first().map(String::as_str), Some(expected), "{query}");
    }
}

struct Suggested(Entry, Option<i32>, Option<f64>, bool);

fn suggested(all: &[Suggested]) -> Vec<String> {
    let traits: Vec<Traits> = all
        .iter()
        .map(|Suggested(entry, priority, minutes, has_hot_key)| Traits {
            signals: entry.signals.clone(),
            installed_at: minutes.map(|m| NOW - m * 60.0),
            has_hot_key: *has_hot_key,
            suggestion_priority: *priority,
        })
        .collect();
    suggestions(&traits, NOW).into_iter().map(|i| all[i].0.name.clone()).collect()
}

fn defaults() -> Vec<Suggested> {
    [
        ("Search Files", 70), ("Clipboard History", 80), ("My Schedule", 60),
        ("Search Emoji & Symbols", 50), ("Create Snippet", 30),
    ]
    .map(|(name, priority)| Suggested(entry(name), Some(priority), None, false))
    .into()
}

fn used(name: &str, frecency: f64) -> Suggested {
    Suggested(entry(name).used(frecency, &[]), None, None, false)
}

#[test]
fn suggestions_fill_with_defaults_after_frequently_used_apps() {
    let order = ["Clipboard History", "Search Files", "My Schedule", "Search Emoji & Symbols", "Create Snippet"];
    assert_eq!(suggested(&defaults()), order);
    let mut all = vec![used("Safari", 40.0), used("Slack", 300.0)];
    all.extend(defaults());
    assert_eq!(suggested(&all)[..3], ["Slack", "Safari", "Clipboard History"]);

    let mut many: Vec<_> = (1..=8).map(|n| used(&format!("App {n}"), 100.0 + f64::from(n))).collect();
    many.extend(defaults());
    assert_eq!(suggested(&many).len(), SUGGESTION_LIMIT);

    let mut bound = vec![Suggested(entry("Slack").used(300.0, &[]), None, None, true)];
    bound.extend(defaults());
    assert!(!suggested(&bound).contains(&"Slack".to_owned()));
    assert!(suggested(&[Suggested(entry("Clipboard History").alias("cb"), Some(80), None, false)]).is_empty());
}

#[test]
fn fresh_installs_come_before_frequently_used_apps() {
    let fresh = |name, minutes| Suggested(entry(name), None, Some(minutes), false);
    let all = [
        fresh("New One", 1.0), fresh("New Two", 2.0), fresh("New Three", 3.0), fresh("Old", 30.0),
        used("Safari", 40.0), used("Slack", 300.0),
    ];
    assert_eq!(suggested(&all), ["New One", "New Three", "Slack", "Safari"]);
}

#[test]
fn the_shared_matcher_classifies_each_alignment() {
    for (query, title, tier) in [
        ("chess", "chess", Tier::Exact), ("che", "chess", Tier::Prefix),
        ("chr", "google chrome", Tier::WordStart), ("hes", "chess", Tier::Substring),
        ("css", "chess", Tier::Subsequence),
    ] {
        assert_eq!(tier_match(query, title).map(|m| m.tier), Some(tier), "{query}");
    }
}

#[test]
fn extending_a_query_narrows_matches_and_keeps_scores_bounded() {
    for title in [
        "Safari", "System Settings", "Visual Studio Code", "Google Chrome", "Clipboard History",
        "Search Emoji & Symbols", "Tinycast Settings", "Activity Monitor", "Wi-Fi", "Date & Time",
        "Move to Next Display", "1Password 7", "Set Volume to 25%", "微信", "Телеграм",
    ] {
        let lower = title.to_lowercase();
        let initials: String = lower.split(' ').filter_map(|w| w.chars().next()).collect();
        for query in [&lower[..], &initials, "qz", "saf", "vs-code"] {
            let mut missed = false;
            let length = query.chars().count();
            for count in 1..=length {
                let prefix: String = query.chars().take(count).collect();
                let result = outcome(&prefix, title);
                if prefix == lower {
                    assert_eq!(result, Some(Outcome::Exact), "{prefix}");
                }
                assert!(!missed || result.is_none(), "{prefix} in {title}");
                if let Some(Outcome::Scored { score, .. }) = result {
                    let units = SearchText::new(&prefix, true).units.len() as i64;
                    assert!((1..=4 + 3 * (units - 1)).contains(&{ score }), "{prefix}");
                }
                missed = result.is_none();
            }
        }
    }
}

#[test]
fn visits_add_one_hundred_and_decay_with_a_ten_day_half_life() {
    let mut store = UsageStore::default();
    let close = |a: f64, b: f64| (a - b).abs() < 0.001;
    assert_eq!(store.usage("safari", NOW), Usage::default());
    store.visit("safari", Some("saf"), NOW);
    assert!(close(store.usage("safari", NOW).frecency, 101.0));
    let later = NOW + 10.0 * DAY;
    assert!(close(store.usage("safari", later).frecency, 50.5));
    store.visit("safari", None, later);
    assert!(close(store.usage("safari", later).frecency, 150.5));
    assert_eq!(store.usage("safari", later + 200.0 * DAY).frecency, 1.0);
    store.prune(later + 200.0 * DAY);
    assert!(store.is_empty());
}

#[test]
fn the_newest_three_distinct_terms_stay_until_the_visit_ages_out() {
    let mut store = UsageStore::default();
    for term in [" Sa ", "sl", "slack", "sa", "s", "", &"x".repeat(65)] {
        store.visit("slack", Some(term), NOW);
    }
    assert_eq!(store.usage("slack", NOW).search_terms, ["slack", "sa", "s"]);
    let later = NOW + 18.0 * DAY;
    assert!(store.usage("slack", later).search_terms.is_empty());
    assert!(store.usage("slack", later).frecency > 1.0);
    store.visit("slack", Some("sl"), later);
    assert_eq!(store.usage("slack", later).search_terms, ["sa", "s", "sl"]);

    let json = serde_json::to_string(&store).unwrap();
    assert_eq!(serde_json::from_str::<UsageStore>(&json).unwrap(), store);
    store.reset("slack");
    assert!(store.is_empty());
}

#[test]
fn learned_terms_use_the_same_fold_as_matching() {
    for (query, term) in [(" wha \n", "wha"), ("WhA", "wha"), ("Café", "cafe"), ("ｃａｆｅ", "cafe"), ("I", "i")] {
        assert_eq!(normalize(query), term);
    }
}
