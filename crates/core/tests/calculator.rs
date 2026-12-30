//! Runs Tinycast's own calculator cases against the port. `tinycast/calculator.txt` holds every
//! row of its Arithmetic, Units, Currency, Phrases, Wording and NumberFormat tests, one per line:
//! kind, query, expected answer, options.

use niwcast_core::calc::{calculate, Answer, NumberFormat, Rates, Settings, Snapshot};

fn rates() -> Rates {
    let snapshot = |rates: &[(&str, f64)]| {
        let rates = rates.iter().map(|(code, rate)| ((*code).to_owned(), *rate)).collect();
        Some(Snapshot { base: "USD".to_owned(), rates })
    };
    Rates {
        fiat: snapshot(&[
            ("USD", 1.0), ("EUR", 0.92), ("GBP", 0.79), ("JPY", 157.0), ("INR", 83.5), ("CAD", 1.36),
            ("KRW", 1330.0), ("IDR", 18053.0), ("CHF", 0.81), ("AED", 3.6725), ("SGD", 1.35), ("XOF", 603.48),
        ]),
        crypto: snapshot(&[
            ("XRP", 2.0), ("BTC", 1.0 / 60_000.0), ("ETH", 1.0 / 2_000.0), ("SOL", 0.01), ("DOGE", 10.0),
        ]),
    }
}

fn format(name: &str) -> NumberFormat {
    let (decimal, grouping, secondary) = match name {
        "italian" => (',', Some('.'), None),
        "french" => (',', Some('\u{202F}'), None),
        "swiss" => ('.', Some('\u{2019}'), None),
        "ungrouped" => (',', None, None),
        "indian" => ('.', Some(','), Some(2)),
        "indianComma" => (',', Some('.'), Some(2)),
        _ => return NumberFormat::ENGLISH,
    };
    NumberFormat::new(decimal, grouping, 3, secondary).expect("a readable format")
}

/// `None` when the row passes, else what the port answered.
fn check(line: &str) -> Option<String> {
    let mut fields = line.split('\t');
    let (kind, query) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
    let (expected, options) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
    let mut settings = Settings { rates: rates(), ..Settings::default() };
    for option in options.split(' ') {
        match option.split_once('=') {
            Some(("region", code)) => settings.region = Some(code.to_owned()),
            Some(("format", name)) => settings.format = format(name),
            _ if option == "offline" => settings.rates = Rates::default(),
            _ => {}
        }
    }
    let actual = match calculate(query, &settings) {
        None => "no result".to_owned(),
        Some(result) => match (kind, &result.answer) {
            ("expression", _) => result.expression,
            ("badges", _) => {
                [result.source_badge, result.target_badge].map(Option::unwrap_or_default).join(" | ")
            }
            ("copy", Answer::Value { copy_text, .. }) => copy_text.clone(),
            (_, Answer::Value { display, .. }) => display.clone(),
            (_, Answer::Error { message }) => format!("error: {message}"),
        },
    };
    let expected = match kind {
        "noResult" => "no result".to_owned(),
        "error" => format!("error: {expected}"),
        _ => expected.to_owned(),
    };
    (actual != expected).then(|| format!("{kind} {query:?} expected {expected:?}, got {actual:?}"))
}

#[test]
fn tinycast_cases() {
    let mut heading = "";
    let mut failures = vec![];
    let mut passed = 0;
    for line in include_str!("tinycast/calculator.txt").lines() {
        if let Some(name) = line.strip_prefix("# ") {
            heading = name;
            continue;
        }
        match check(line) {
            None => passed += 1,
            Some(failure) => failures.push(format!("{heading}: {failure}")),
        }
    }
    println!("{passed} Tinycast calculator cases passed");
    assert!(failures.is_empty(), "{} failed:\n{}", failures.len(), failures.join("\n"));
}

/// Dates, finance, science and the rest that wasn't ported: they must give no card, never a wrong one.
#[test]
fn unported_phrases_give_no_answer() {
    for line in include_str!("tinycast/calculator-not-ported.txt").lines().filter(|l| !l.starts_with("# ")) {
        let query = line.split('\t').nth(1).unwrap_or("");
        let settings = Settings { rates: rates(), ..Settings::default() };
        assert_eq!(calculate(query, &settings), None, "{query}");
    }
}
