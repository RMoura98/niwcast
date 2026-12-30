//! `cargo run --release --example try` runs a tour; add words to ask for something else:
//! `cargo run --release --example try -- 15% of 80`.

use niwcast_core::calc::{Answer, Snapshot};
use niwcast_core::{Engine, Hit, Item};
use std::time::Instant;

fn main() {
    let apps = [
        "Visual Studio Code", "Google Chrome", "Calculator", "Slack", "Spotify", "Paint", "Steam", "Notepad",
        "File Explorer", "Task Manager", "Windows Terminal", "Microsoft Edge", "Settings", "Snipping Tool",
    ];
    let mut items: Vec<Item> = apps.iter().map(|title| item(title)).collect();
    // Padding, so the times below are for a full Start menu.
    items.extend((0..500).map(|n| item(&format!("Sample Program {n}"))));
    let mut engine = Engine::new(&["pt-PT"]);
    engine.set_items(items);
    // Made-up rates; the app has to fetch real ones.
    let rates = [("EUR", 0.92), ("GBP", 0.79)].map(|(code, rate)| (code.to_owned(), rate)).into();
    engine.settings.rates.fiat = Some(Snapshot { base: "USD".into(), rates });

    let now = 1_800_000_000.0;
    let typed = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let tour = [
        "vsc", "chrme", "2+2*3", "15% of 80", "20% off 50", "5 km in miles", "72 f to c", "100 usd to eur",
        "255 to hex", "average of 10, 20 and 30", "120 split 4", "g rust traits", "yt", ":foguete", "#FF5733", "github.com", "12 days before christmas",
        "time in tokyo", "3pm london to lisbon", "monthly payment on 200k at 4% for 30 years",
    ];
    for query in if typed.is_empty() { tour.to_vec() } else { vec![typed.as_str()] } {
        let started = Instant::now();
        let hits = engine.query(query, now, 3);
        let took = started.elapsed();
        println!("{query:<26}{:>6.2} ms", took.as_secs_f64() * 1000.0);
        for hit in hits {
            println!("    {}", describe(&hit));
        }
    }
}

fn item(title: &str) -> Item {
    Item { id: format!("app:{title}"), title: title.to_owned(), priority: 4, ..Item::default() }
}

fn describe(hit: &Hit) -> String {
    match hit {
        Hit::Calculation { result } => match &result.answer {
            Answer::Value { display, .. } => format!("{} = {display}", result.expression),
            Answer::Error { message } => message.clone(),
        },
        Hit::Item { title, .. } => title.clone(),
        Hit::Quicklink { name, text, .. } if text.is_empty() => format!("{name} …"),
        Hit::Quicklink { name, text, .. } => format!("{name}: {text}"),
        Hit::Emoji { text, name, .. } => format!("{text} {name}"),
        Hit::Color { formats, .. } => formats.iter().map(|f| f.text.as_str()).collect::<Vec<_>>().join("  "),
        Hit::OpenInBrowser { url } => format!("Open in Browser: {url}"),
        Hit::File { title, .. } => title.clone(),
    }
}
