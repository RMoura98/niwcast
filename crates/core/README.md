# niwcast-core

The logic behind Niwcast: search and ranking, calculator, emoji and quicklinks. It is a plain Rust
library with no window, operating system calls, clock or network, so it behaves the same everywhere.

Most of it is a Rust port of [Tinycast](https://github.com/abue-ammar/tinycast), so it is licensed
**AGPL-3.0-only**. See [NOTICE.md](NOTICE.md) and [LICENSE](LICENSE).

## Use it

Keep one `Engine` in Tauri state behind a `Mutex`. `now` is always Unix seconds as `f64`.

```rust
use niwcast_core::{Context, Engine, Item};

let mut engine = Engine::new(&["pt-PT"]);          // emoji words besides English
engine.set_items(vec![Item {
    id: "app:code".into(),                         // must stay the same between runs
    title: "Visual Studio Code".into(),
    priority: 4,                                   // apps 4, commands 3; settles ties
    ..Item::default()
}]);
if let Err(e) = engine.restore(&saved_json, now) { /* keep the bad file, start fresh */ }

let hits = engine.query("vsc", now, 20);           // best first
engine.record_use("vsc", "app:code", now);         // whenever a result is opened, then save:
let json = engine.memory();                        // what was learned, plus the quicklinks

let place = engine.open_quicklink(id, "rust traits", &Context::default(), home)?;
```

`Item` has optional `subtitle`, `alternate_titles`, `keywords`, `alias` and more; see `src/engine.rs`.

### What can be typed

| Input | Result |
|---|---|
| nothing | everything, most used first. `suggestions(now)` gives the short list of five |
| `vsc`, `chrme` | matching items and quicklinks, ranked by match, then by use |
| `2+2*3`, `20% off 50`, `5 km in miles` | a `calculation` first, then any matches |
| `:rocket`, `emoji foguete` | emoji only. A lone `:` gives the ones used most |
| `g rust traits` | the quicklink with alias `g`, holding that text |
| something nothing matches | the fallback quicklinks (Google at first), holding what was typed |

### What a hit looks like in the UI

```ts
type Hit =
  | { type: "calculation"; result: {
        expression: string;                        // left side of the card, "5 km"
        sourceBadge: string | null; targetBadge: string | null;   // "Kilometers", "Miles"
        answer: { type: "value"; display: string; copyText: string }
              | { type: "error"; message: string };
        canChain: boolean; rateFeeds: ("fiat" | "crypto")[] } }
  | { type: "item"; id: string; title: string; subtitle: string | null }
  | { type: "quicklink"; id: string; name: string; icon: string | null; text: string;
      arguments: { name: string; options: string[]; isOptional: boolean }[] }
  | { type: "emoji"; glyph: string; name: string };
```

If a quicklink has a required argument and `text` is empty, ask for it before opening. For links with
several arguments call `open_quicklink_with`. Both return a `Destination`:
`{ kind: "web" | "network" | "deeplink" | "path", target: string }`. An `open_url` that takes only
http and https covers `web`; the other three need a shell open. Consider confirming a `deeplink` or
`path` from an imported file the first time. `javascript:`, `vbscript:` and `data:` are refused.

### Currency

`100 usd to eur` works once the app fills `engine.settings.rates`. Until then the answer is an error
card saying rates are unavailable. `engine.settings.region = Some("EUR".into())` makes a lone `20 usd`
convert, and `settings.format` takes the user's separators, such as `NumberFormat::new(',', Some('.'), 3, None)`.
A decimal comma changes how input is read too: `1.5 + 1` then has no answer and `1,5 + 1` is 2,5.

## Differences from the first README

There are no `highlights` or `score` on hits (Tinycast has neither), `calculation` holds a `result`,
quicklinks give arguments rather than a ready URL, and the UI opens them through `open_quicklink`.

## Try it in the app

Nothing here moves windows, makes sound or touches the clipboard until a result is opened.

1. Type `2+2*3`. The first row is `8`; Enter copies `8`.
2. Type `5 km in miles`, then `20% off 50`. The answers are `3.106855961 mi` and `40`.
3. Type `chrme`. Google Chrome is listed, if installed.
4. Type `s`, open the second app, reopen the launcher and type `s`. That app now comes first.
5. Type `:rocket`. The first row is 🚀.
6. Type `g rust traits` and press Enter. The browser opens a Google search for it.

Everything above is tested on Linux through `Engine`. For Windows the crate has only been compiled
(`x86_64-pc-windows-gnu`, no warnings). Dependencies: serde, serde_json and unicode-normalization, all
MIT or Apache-2.0.

## Not ported from Tinycast

- Calculator: dates, time zones, holidays, finance and growth, spoken rates (`$50/hr for 3 hours`),
  chemistry and constants, cooking ingredients, screen density, musical pitch, quoted-text tools.
  These give no card rather than a wrong one, which is tested.
- Finding Chinese and Japanese app names by their Latin spelling. Typing the name itself works.
- Dates inside quicklinks are always written in English.

Added here: Windows drive and share paths, aliases on quicklinks, `alias text`, fallback quicklinks,
a local emoji name ranking before words others share, and limits on deeply nested input.

## Test it

```
cargo test
cargo run --release --example try -- 15% of 80
```

`tests/tinycast/calculator.txt` is every ported row of Tinycast's own calculator tests;
`calculator-not-ported.txt` is the rest. [test-log.txt](test-log.txt) is the last run.
Set `CARGO_TARGET_DIR` to a local folder when the crate sits on a network drive.
