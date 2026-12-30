//! Niwcast's own: the one call the app makes, end to end.

use niwcast_core::calc::Answer;
use niwcast_core::quicklinks::Destination;
use niwcast_core::{Context, Engine, Hit, Item};

const NOW: f64 = 1_800_000_000.0;

fn engine() -> Engine {
    let mut engine = Engine::new(&["pt-PT"]);
    let apps = ["Visual Studio Code", "Google Chrome", "Calculator", "Slack", "Spotify", "Paint", "Steam"];
    engine.set_items(
        apps.iter()
            .map(|title| Item { id: format!("app:{title}"), title: (*title).into(), priority: 4, ..Item::default() })
            .collect(),
    );
    engine
}

fn labels(hits: &[Hit]) -> Vec<String> {
    hits.iter()
        .map(|hit| match hit {
            Hit::Calculation { result } => match &result.answer {
                Answer::Value { display, .. } => format!("= {display}"),
                Answer::Error { message } => message.clone(),
            },
            Hit::Item { title, .. } => title.clone(),
            Hit::Quicklink { name, text, .. } => format!("{name}({text})"),
            Hit::Emoji { glyph, .. } => glyph.clone(),
        })
        .collect()
}

fn ask(engine: &Engine, query: &str) -> Vec<String> {
    labels(&engine.query(query, NOW, 8))
}

#[test]
fn each_kind_of_result_is_found() {
    let engine = engine();
    assert_eq!(ask(&engine, "vsc"), ["Visual Studio Code"]);
    assert_eq!(ask(&engine, "2+2*3")[0], "= 8");
    assert_eq!(ask(&engine, "g rust traits")[0], "Search Google(rust traits)");
    assert_eq!(ask(&engine, "youtube")[0], "Search YouTube()");
    assert_eq!(ask(&engine, ":rocket")[0], "🚀");
    assert_eq!(ask(&engine, "emoji foguete")[0], "🚀");
    assert_eq!(ask(&engine, "qqzzqq"), ["Search Google(qqzzqq)"]);
    assert_eq!(ask(&engine, "").len(), 7);
    assert!(engine.query("s", NOW, 0).is_empty());
}

#[test]
fn opening_something_teaches_the_ranking() {
    let mut engine = engine();
    assert_eq!(ask(&engine, "s")[0], "Slack");
    engine.record_use("s", "app:Steam", NOW);
    assert_eq!(ask(&engine, "s")[0], "Steam");
    assert_eq!(labels(&engine.suggestions(NOW)), ["Steam"]);

    engine.record_use(":rocket", "🚀", NOW);
    assert_eq!(ask(&engine, ":"), ["🚀"]);

    let mut fresh = self::engine();
    fresh.restore(&engine.memory(), NOW).unwrap();
    assert_eq!(ask(&fresh, "s")[0], "Steam");
    assert_eq!(ask(&fresh, ":"), ["🚀"]);
    assert_eq!(fresh.quicklinks, engine.quicklinks);
    assert!(fresh.restore("broken", NOW).is_err());
    assert_eq!(ask(&fresh, "s")[0], "Steam");
}

#[test]
fn a_quicklink_opens_with_its_text_encoded() {
    let engine = engine();
    let Some(Hit::Quicklink { id, text, .. }) = engine.query("g c++ & rust", NOW, 1).pop() else {
        panic!("expected a quicklink");
    };
    let opened = engine.open_quicklink(&id, &text, &Context::default(), r"C:\Users\x");
    assert_eq!(opened, Ok(Destination::Web("https://www.google.com/search?q=c%2B%2B%20%26%20rust".into())));
    assert!(engine.open_quicklink("missing", "", &Context::default(), "").is_err());
}

#[test]
fn hits_cross_to_the_ui_as_camel_case_json() {
    let engine = engine();
    let json = |query: &str| serde_json::to_value(&engine.query(query, NOW, 1)[0]).unwrap();
    let calculation = json("1200 * 3");
    assert_eq!(calculation["type"], "calculation");
    assert_eq!(calculation["result"]["answer"]["display"], "3,600");
    assert_eq!(calculation["result"]["answer"]["copyText"], "3600");
    assert_eq!(json("slack")["type"], "item");
    assert_eq!(json("g x")["arguments"][0]["isOptional"], false);
}

/// Nothing typed may panic, hang or overflow the stack: Windows gives the main thread only 1 MB.
#[test]
fn hostile_input_is_harmless() {
    let run = || {
        let mut engine = engine();
        for piece in [
            "(", ")", "-", "+ ", "~", "!", "%", "((", "()", "sqrt ", "square root of ", "what is ", "1/", "2^",
            "{", "{argument", "\u{301}", "é", "👨‍👦", "0x", "1e", "5 usd ", "to ", "(5 usd in eur) + ", "\\", "\0", ":",
            "(20% off 50) ", "kg/", "9", "1,", "max(", "a.b", "7:30 min/",
        ] {
            for count in [1, 2, 7, 40, 128, 4000] {
                let text = piece.repeat(count);
                for query in [text.clone(), format!("1{text}"), format!("(1+2){text}"), format!("{text}1")] {
                    engine.query(&query, NOW, 5);
                    engine.record_use(&query, "app:Slack", NOW);
                }
            }
        }
    };
    let started = std::time::Instant::now();
    std::thread::Builder::new().stack_size(1 << 20).spawn(run).unwrap().join().unwrap();
    println!("hostile input took {:?}", started.elapsed());
}
