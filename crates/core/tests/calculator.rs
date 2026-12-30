//! Runs Tinycast's own calculator cases against the port. `tinycast/calculator.txt` holds every
//! row of its Arithmetic, Units, Currency, Phrases, Wording and NumberFormat tests and
//! `tinycast/dates.txt` its Dates and TimeZones tests, one per line: kind, query, expected answer,
//! options. A `same` row names two queries that must give the same card.

use niwcast_core::calc::{calculate, Answer, CalcResult, Clock, NumberFormat, Rates, Settings, Snapshot};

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

/// The moment every case is asked at unless it names one: a Friday, just after midnight.
const NOW: &str = "2026-07-24T00:18:00Z";

fn settings() -> Settings {
    let clock = Clock { zone: Some("UTC".to_owned()), ..Clock::default() };
    Settings { rates: rates(), clock, ..Settings::default() }
}

fn ask(query: &str, settings: &Settings, now: &str) -> Option<CalcResult> {
    let now: jiff::Timestamp = now.parse().expect("a time");
    calculate(query, settings, now.as_second() as f64)
}

/// `None` when the row passes, else what the port answered.
fn check(line: &str) -> Option<String> {
    let mut fields = line.split('\t');
    let (kind, query) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
    let query = &query.replace("\\t", "\t").replace("\\n", "\n");
    let (expected, options) = (fields.next().unwrap_or(""), fields.next().unwrap_or(""));
    let mut settings = settings();
    let mut now = NOW.to_owned();
    for option in options.split(' ') {
        match option.split_once('=') {
            Some(("region", code)) => settings.region = Some(code.to_owned()),
            Some(("format", name)) => settings.format = format(name),
            Some(("now", time)) => now = time.to_owned(),
            Some(("zone", zone)) => settings.clock.zone = Some(zone.to_owned()),
            Some(("locale", "en_GB" | "en_US@hours=h23")) => settings.clock.hour24 = true,
            _ if option == "offline" => settings.rates = Rates::default(),
            _ => {}
        }
    }
    let answer = |query: &str| ask(query, &settings, &now);
    if kind == "same" {
        let (first, second) = (answer(query), answer(expected));
        return (first.is_none() || first != second)
            .then(|| format!("{query:?} gave {first:?}, but {expected:?} gave {second:?}"));
    }
    let actual = match answer(query) {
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
    let files = [include_str!("tinycast/calculator.txt"), include_str!("tinycast/dates.txt")];
    for line in files.iter().flat_map(|file| file.lines()) {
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
