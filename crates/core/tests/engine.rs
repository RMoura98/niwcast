//! Niwcast's own: the one call the app makes, end to end.

use niwcast_core::calc::{Answer, Feed, RateStatus};
use niwcast_core::emoji::SkinTone;
use niwcast_core::lists::Builtin;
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
            Hit::Emoji { text, .. } => text.clone(),
            Hit::Color { formats, .. } => formats[0].text.clone(),
            Hit::OpenInBrowser { url } => format!("Open {url}"),
            Hit::File { title, .. } => title.clone(),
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
    // Not the corner brackets, which only have the letters somewhere.
    assert!(ask(&engine, "emoji rocket").len() < 6, "{:?}", ask(&engine, "emoji rocket"));
    assert!(ask(&engine, "emoji rokt").contains(&"🚀".to_owned()), "{:?}", ask(&engine, "emoji rokt"));
    assert_eq!(ask(&engine, "emoji foguete")[0], "🚀");
    assert!(ask(&engine, "qqzzqq").is_empty());
    assert_eq!(ask(&engine, "#ff5733"), ["#FF5733"]);
    assert_eq!(ask(&engine, "github.com/rust-lang")[0], "Open https://github.com/rust-lang");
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

#[test]
fn favorites_lead_the_empty_search() {
    let mut engine = engine();
    let file = Engine::file_key(r"C:\Users\me\Plans\");
    for key in ["app:Steam", &file, "app:Gone", "quicklink:search-youtube"] {
        assert!(engine.favorites.toggle(key));
    }
    let rows = |engine: &Engine| -> Vec<(Option<char>, String)> {
        engine.favorite_rows().into_iter().map(|f| (f.digit, labels(&[f.hit]).remove(0))).collect()
    };
    let row = |digit, title: &str| (Some(digit), title.to_owned());
    assert_eq!(rows(&engine), [row('1', "Steam"), row('2', "Plans"), row('3', "Search YouTube()")]);
    assert_eq!(engine.query("", NOW, 20).len(), 6, "not listed twice");
    engine.record_use("", "app:Steam", NOW);
    assert!(engine.suggestions(NOW).is_empty());
    assert_eq!(ask(&engine, "steam"), ["Steam"], "typing ranks it as usual");
    engine.favorites.swap("app:Steam", "quicklink:search-youtube");

    let mut reopened = self::engine();
    reopened.restore(&engine.memory(), NOW).unwrap();
    assert_eq!(rows(&reopened), [row('1', "Search YouTube()"), row('2', "Plans"), row('3', "Steam")]);
    assert_eq!(reopened.favorites.ids()[2], "app:Gone");
}

#[test]
fn use_with_rows_follow_the_settings() {
    let mut engine = engine();
    let titles = |engine: &Engine| -> Vec<String> {
        engine.fallbacks(" todo ").map_or(vec![], |(_, rows)| rows.into_iter().map(|r| r.title).collect())
    };
    assert_eq!(engine.fallbacks(" todo ").unwrap().0, "Use “todo” with…");
    assert!(engine.fallbacks("  ").is_none());
    assert_eq!(titles(&engine), ["Search GitHub", "Search Google", "Search Wikipedia", "Search YouTube"]);
    engine.builtin_fallbacks = vec![Builtin::SearchFiles, Builtin::QuickAi];
    assert_eq!(titles(&engine)[..2], ["Quick AI", "Search Files"]);
    engine.swap_fallbacks("fallback:quick-ai", "quicklink:search-google");
    engine.fallback_settings.set_enabled("quicklink:search-github", false);
    assert_eq!(titles(&engine), ["Search Google", "Search Files", "Quick AI", "Search Wikipedia", "Search YouTube"]);
    assert_eq!(engine.all_fallbacks().len(), 6);

    let mut reopened = self::engine();
    reopened.restore(&engine.memory(), NOW).unwrap();
    assert_eq!(titles(&reopened), ["Search Google", "Search Wikipedia", "Search YouTube"]);
}

#[test]
fn emoji_take_the_skin_tone_and_pins_lead_the_grid() {
    let mut engine = engine();
    engine.skin_tone = SkinTone::Medium;
    assert_eq!(ask(&engine, ":waving hand")[0], "👋🏽");
    engine.emoji_pins.toggle("🚀");
    engine.record_use(":wave", "👋", NOW);
    let sections = engine.emoji_sections(8);
    assert_eq!((sections[0].title, labels(&sections[0].emoji)), ("Pinned", vec!["🚀".to_owned()]));
    assert_eq!((sections[1].title, labels(&sections[1].emoji)), ("Frequently Used", vec!["👋🏽".to_owned()]));
    assert_eq!(sections.len(), 16);

    let mut reopened = self::engine();
    reopened.restore(&engine.memory(), NOW).unwrap();
    assert_eq!(reopened.emoji_sections(8), sections);
}

#[test]
fn rates_arrive_and_are_remembered() {
    let mut engine = engine();
    assert_eq!(ask(&engine, "10 usd to eur"), ["Exchange rates haven't loaded yet."]);
    assert_eq!(ask(&engine, "1 btc to usd"), ["Crypto prices aren't available yet."]);
    assert_eq!(engine.rate_downloads(&[Feed::Fiat, Feed::Crypto], NOW, false).len(), 1);
    assert!(engine.rates_received(Feed::Fiat, "<Cube currency='USD' rate='1.25'/><Cube currency='GBP' rate='0.8'/>", NOW));
    assert_eq!(ask(&engine, "10 usd to eur"), ["= 8.00 EUR"]);
    assert_eq!(ask(&engine, "10 aed to eur"), ["No exchange rate for AED."]);

    let mut reopened = self::engine();
    reopened.restore(&engine.memory(), NOW).unwrap();
    assert_eq!(ask(&reopened, "10 eur to gbp"), ["= 8.00 GBP"]);
    assert_eq!(reopened.rate_status(&[Feed::Fiat], NOW), RateStatus::Updated { at: NOW });
    reopened.set_crypto_enabled(true);
    assert_eq!(reopened.rate_downloads(&[Feed::Crypto], NOW, false).len(), 1);
    assert!(reopened.rates_received(Feed::Crypto, r#"{"bitcoin":{"usd":20000}}"#, NOW));
    assert_eq!(ask(&reopened, "1 btc to eur"), ["= 16,000.00 EUR"]);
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
