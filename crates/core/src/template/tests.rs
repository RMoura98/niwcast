//! Tinycast's Tests/TinycastTests/Features/Snippets/SnippetsTests+Templates.swift, without snippet
//! references, cursor positions.

use super::*;

fn context(clipboard: &[&str], selection: &str) -> Context {
    Context {
        clipboard: clipboard.iter().map(|c| (*c).to_owned()).collect(),
        selection: selection.to_owned(),
        now: LocalTime { year: 2026, month: 7, day: 24, hour: 13, minute: 5, second: 0 },
        words: None,
    }
}

fn standard() -> Context {
    context(&["  newest  ", "older", "oldest"], "picked")
}

fn values(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

fn check(template: &str, expected: &str) {
    assert_eq!(expand(template, &standard(), &HashMap::new(), false).text, expected, "{template}");
}

#[test]
fn dates_use_the_requested_style_and_offset() {
    check("{date}|{time}", "Jul 24, 2026|1:05\u{202F}PM");
    check("{datetime}", "Jul 24, 2026 at 1:05\u{202F}PM");
    check("{day}", "Friday");
    check(r#"{date offset="+1d"}"#, "Jul 25, 2026");
    check("{day offset=-3d}", "Tuesday");
    check(r#"{date offset="+2y +5M"}"#, "Dec 24, 2028");
    check(r#"{time offset="+3h +30m"}"#, "4:35\u{202F}PM");
    check(r#"{date offset="-1d" format="yyyy-MM-dd"}"#, "2026-07-23");
    check("{date format=yyyy-MM-dd}", "2026-07-24");
    check("{date format=MMMM d, yyyy}", "July 24, 2026");
    check("{date format=MMM d offset=+1d}", "Jul 25");
    check("{date offset=+1d format=MMM d}", "Jul 25");
    check(r#"{date format="yyyy|MM"}"#, "2026|07");
    check("{date format=\u{201C}yyyy|MM\u{201D}}", "2026|07");
    check(
        r#"{"generated":"{date}"}|struct { value: {time} }"#,
        "{\"generated\":\"Jul 24, 2026\"}|struct { value: 1:05\u{202F}PM }",
    );
}

#[derive(Debug)]
struct Portuguese;
impl DateWords for Portuguese {
    fn style(&self, at: LocalTime, style: DateStyle, locale: Option<&str>) -> String {
        format!("{style:?} {}/{} {}", at.day, at.month, locale.unwrap_or("own"))
    }
    fn month(&self, month: u32, short: bool) -> String {
        format!("mês{month}{}", if short { "." } else { "" })
    }
    fn weekday(&self, day: u32, short: bool) -> String {
        format!("dia{day}{}", if short { "." } else { "" })
    }
    fn half(&self, afternoon: bool) -> String {
        if afternoon { "tarde" } else { "manhã" }.into()
    }
}

#[test]
fn dates_follow_the_region() {
    let context = Context { words: Some(Arc::new(Portuguese)), ..standard() };
    for (template, expected) in [
        ("{date}", "Date 24/7 own"),
        (r#"{time locale="fr-FR"}"#, "Time 24/7 fr-FR"),
        (r#"{datetime offset="+8d" locale=fr-FR}"#, "DateTime 1/8 fr-FR"),
        ("{day}", "Weekday 24/7 own"),
        ("{date format=EEE EEEE d MMM MMMM MM h a}", "dia5. dia5 24 mês7. mês7 07 1 tarde"),
    ] {
        assert_eq!(expand(template, &context, &HashMap::new(), false).text, expected, "{template}");
    }
}

#[test]
fn an_invalid_placeholder_stays_literal() {
    for template in [
        r#"{date offset="+1w"}"#, r#"{date offset="d"}"#, r#"{date format="yyyy" locale="fr-FR"}"#,
        "{date format=}", "{clipboard offset=-1}", "{clipboard | shout}", "{cursor | uppercase}",
        r#"{argument name="Tone" options=", "}"#, "{date format=\u{201C}yyyy}", "{weather}",
        r#"{date style="long"}"#, r#"{date offset="+1d" offset="+2d"}"#, r#"{date format="yyyy}"#,
        "{uuid offset=1}", "{selectedText offset=1}",
    ] {
        check(template, template);
    }
}

#[test]
fn clipboard_and_selection_support_modifier_pipelines() {
    check("{clipboard}", "  newest  ");
    check("{clipboard offset=1}|{clipboard offset=2}", "older|oldest");
    check("{clipboard offset=9}", "");
    check("{selection | uppercase}|{selection | lowercase}", "PICKED|picked");
    check("{clipboard | trim | uppercase}", "NEWEST");
    check("{clipboard | raw}", "  newest  ");
    check("{SelectedText | trim | uppercase}", "PICKED");
    assert_eq!(expand("[{clipboard}]", &context(&[], ""), &HashMap::new(), false).text, "[]");
}

#[test]
fn argument_values_are_encoded_by_modifiers() {
    for (template, name, value, expected) in [
        (r#"{argument name="U" | percent-encode}"#, "U", "a b/c?d&e=f~g-h", "a%20b%2Fc%3Fd%26e%3Df~g-h"),
        (r#"{argument name="J" | json-stringify}"#, "J", "a\"b\\c\nd", "a\\\"b\\\\c\\nd"),
        ("{query}", "Argument", "hi", "hi"),
        ("{Query}", "Argument", "hi", "hi"),
        (r#"{query name="Keyword"}"#, "Keyword", "x", "x"),
        (r#"{argument name="query"}"#, "query", "kept", "kept"),
        (r#"{argument name="Tone" default="happy"}"#, "Tone", "sad", "sad"),
        (r#"{argument name="Tone" default="happy"}"#, "Other", "sad", "happy"),
    ] {
        assert_eq!(expand(template, &standard(), &values(&[(name, value)]), false).text, expected);
    }
}

#[test]
fn percent_encoding_runs_after_modifiers_and_targets_values() {
    let context = context(&["a b&c"], "a b&c");
    for (template, expected) in [
        ("https://x.com/?q={clipboard}", "https://x.com/?q=a%20b%26c"),
        ("https://x.com/a b?q={selection}", "https://x.com/a b?q=a%20b%26c"),
        ("{clipboard | uppercase}", "A%20B%26C"),
        ("{clipboard | raw}", "a b&c"),
        ("{clipboard | percent-encode}", "a%20b%26c"),
        (r#"{argument name="A"}"#, "x%20y"),
        ("{selectedText}", "a%20b%26c"),
    ] {
        assert_eq!(expand(template, &context, &values(&[("A", "x y")]), true).text, expected, "{template}");
    }
}

#[test]
fn missing_arguments_stay_literal_and_supplied_values_do_not_become_tokens() {
    let template = r#"C:{clipboard}|S:{selection}|D:{date format="yyyy-MM-dd HH:mm"}|{argument name="First"}|{argument}|{argument name="First"}"#;
    let context = context(&["{date} 📋"], "{cursor} selected");
    let missing = expand(template, &context, &HashMap::new(), false);
    assert_eq!(missing.missing, ["First", "Argument"]);
    assert!(missing.text.ends_with(r#"{argument name="First"}|{argument}|{argument name="First"}"#));
    let supplied =
        expand(template, &context, &values(&[("First", "{clipboard}"), ("Argument", "{cursor}")]), false);
    assert_eq!(
        supplied.text,
        "C:{date} 📋|S:{cursor} selected|D:2026-07-24 13:05|{clipboard}|{cursor}|{clipboard}"
    );
    assert!(supplied.missing.is_empty());
}

#[test]
fn declarations_give_names_choices_and_requiredness() {
    let one = |name: &str, options: &[&str], is_optional| {
        vec![Argument {
            name: name.to_owned(),
            options: options.iter().map(|o| (*o).to_owned()).collect(),
            is_optional,
        }]
    };
    for (template, expected) in [
        (r#"{argument name="Tone" default="happy"}"#, one("Tone", &[], true)),
        (r#"{argument name="Tone" default="happy"}/{argument name="Tone"}"#, one("Tone", &[], false)),
        (r#"{argument name="Tone" options="happy, sad"}"#, one("Tone", &["happy", "sad"], false)),
        ("{argument options=\u{201C}a@x.dev, b@x.dev\u{201D}}", one("Argument", &["a@x.dev", "b@x.dev"], false)),
        ("{argument name=\u{201C}Say \"hi\"\u{201D}}", one("Say \"hi\"", &[], false)),
        ("https://x.dev/?q={clipboard}", vec![]),
    ] {
        assert_eq!(arguments(template), expected, "{template}");
    }
    let many = arguments(r#"{argument name="Repo"}/{argument name="Branch"}?q={argument name="Repo"}"#);
    assert_eq!(many.iter().map(|a| &a.name[..]).collect::<Vec<_>>(), ["Repo", "Branch"]);
}

#[test]
fn each_uuid_is_its_own() {
    let text = expand("{uuid}|{uuid}", &standard(), &HashMap::new(), false).text;
    let (a, b) = text.split_once('|').unwrap();
    assert_eq!((a.len(), b.len()), (36, 36));
    assert_ne!(a, b);
}
