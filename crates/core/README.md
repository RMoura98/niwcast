# niwcast-core

The logic behind Niwcast: search and ranking, calculator, colours, emoji, quicklinks, favorites and fallbacks. It is a plain Rust
library with no window and no network. The caller passes the time in; the one thing it reads from the
computer is its time zone, unless `settings.clock.zone` names one.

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
let json = engine.memory();                        // everything learned and arranged

let place = engine.open_quicklink(id, "rust traits", &Context::default(), home)?;
```

`Item` has optional `subtitle`, `alternate_titles`, `keywords`, `alias` and more; see `src/engine.rs`.

### What can be typed

| Input | Result |
|---|---|
| nothing | everything but the favorites, most used first. `suggestions(now)` gives the short list of five |
| `vsc`, `chrme` | matching items and quicklinks, ranked by match, then by use |
| `2+2*3`, `20% off 50`, `5 km in miles` | a `calculation` first, then any matches |
| `:rocket`, `emoji foguete` | emoji only. A lone `:` gives the ones used most |
| `g rust traits` | the quicklink with alias `g`, holding that text |
| `time in tokyo`, `days until christmas` | a `calculation` too; see Dates below |
| `#FF5733`, `rgb()`, `hsl()`, `oklch()` | a `color` card first, if there is no calculation |
| `github.com` | `openInBrowser`, above the matches |

### What a hit looks like in the UI

```ts
type Hit =
  | { type: "calculation"; result: {
        expression: string;                        // left side of the card, "5 km"
        sourceBadge: string | null; targetBadge: string | null;   // "Kilometers", "Miles"
        answer: { type: "value"; display: string; copyText: string }
              | { type: "error"; message: string };
        canChain: boolean; usesCalendar: boolean; rateFeeds: ("fiat" | "crypto")[] } }
  | { type: "color"; css: string; formats: { format: string; title: string; text: string }[] }
  | { type: "openInBrowser"; url: string }
  | { type: "file"; path: string; title: string }              // only among the favorites
  | { type: "item"; id: string; title: string; subtitle: string | null }
  | { type: "quicklink"; id: string; name: string; icon: string | null; text: string;
      arguments: { name: string; options: string[]; isOptional: boolean }[] }
  | { type: "emoji"; glyph: string; text: string; name: string };   // show and paste text, record glyph
```

If a quicklink has a required argument and `text` is empty, ask for it before opening. For links with
several arguments call `open_quicklink_with`. Both return a `Destination`:
`{ kind: "web" | "network" | "deeplink" | "path", target: string }`. An `open_url` that takes only
http and https covers `web`; the other three need a shell open. Consider confirming a `deeplink` or
`path` from an imported file the first time. `javascript:`, `vbscript:` and `data:` are refused.

### Favorites, fallbacks, pins and history

| Feature | Calls |
|---|---|
| Favorites | `favorite_rows()` gives `{ key, digit, hit }`. Draw them only while nothing is typed; Ctrl+`digit` opens one. Arrange with `favorites.toggle(key)` and `favorites.swap(key, neighbour)`. A file's key is `Engine::file_key(path)`. After removing one, select the row above. |
| "Use … with" | `fallbacks(query)` gives the heading and rows to draw under **every** search. Fill `builtin_fallbacks` with the built-in ones that work. Settings uses `all_fallbacks()`, `swap_fallbacks(a, b)` and `fallback_settings.set_enabled(id, on)`. Don't call `record_use` for these. |
| Emoji | `emoji_sections(columns)` is the whole grid: Pinned, Frequently Used, then categories. Tinycast has 6 to 10 columns, 8 at first. `emoji_pins.toggle(glyph)` and `.swap(a, b)`; set `skin_tone`. |
| Calculator history | `calculations.record(&result, now)` when an answer is copied or put in the search bar; then `.search(text)`, `.remove(id)`, `.clear()`. Ask before clearing. Offer the search bar only when `canChain`. |
| Colours | The first of `formats` is what Enter copies; the rest are the Ctrl+K menu. |

Open a quicklink fallback with `open_quicklink(id, query, …)`.

### Saved data

`memory()` is one JSON object: `usage`, `emojiHistory`, `quicklinks`, `favorites`, `fallbacks`,
`emojiPins`, `skinTone`, `calculations` and `rates`. Files saved by the first version still load.
Leave `fallbacks` and `rates` out of a backup; Tinycast doesn't back up either.

### Exchange rates

The app downloads and this crate decides when, so nothing is fetched until a currency is typed.

1. When an answer has `rateFeeds`, call `rate_downloads(&feeds, now, false)`. Pass `true` for a refresh
   the user asked for.
2. Download each `url`, then call `rates_received(feed, &body, now)` or `rates_failed(feed, offline, now)`.
3. Ask the query again, and save `memory()`.

Rates are reused for 24 hours. A failure waits 1 minute when offline and 30 minutes otherwise.
`rate_status` gives the line for the card. Old rates stay in use while new ones load; Tinycast hides them.

- **Money** is the European Central Bank's daily feed: about 30 currencies, updated on working days.
  Any other currency answers "No exchange rate for AED."
- **Crypto** is CoinGecko, and is off until `set_crypto_enabled(true)`. The reader is tested on a made-up
  answer only: the real address and the coin names in it have **not been tried**.
- Show `feed.credit()` beside the answer. Both sources ask to be named.

`engine.settings.region = Some("EUR".into())` makes a lone `20 usd` convert.

### Dates and the Windows settings

`settings.clock` is a `Clock`: `zone` (`None` uses the computer's), `hour24`, `first_weekday` (1 is Sunday)
and `min_days_in_first_week`. It starts as US English, so fill it from Windows. `settings.format` takes the
separators, such as `NumberFormat::new(',', Some('.'), 3, None)`. A decimal comma changes how input is read
too: `1.5 + 1` then has no answer and `1,5 + 1` is 2,5.

When a result has `usesCalendar`, its answer moves with the clock, so ask again now and then.

## Changed since the first version

- `calc::calculate` takes `now` as a third argument. `Engine::query` already passes it.
- Third version, for the quicklinks feature: `Quicklink::created_at`, `QuicklinkLibrary::put` (adds or replaces by id),
  `Engine::set_quicklinks` (a deleted one loses its favorite slot and ranking), `quicklinks::has_placeholder`. Nothing was removed.
- `Quicklink::is_fallback` is gone, and `query` no longer adds fallbacks. Call `fallbacks(query)`.
- `Hit::Emoji` has `text`, and there are three new kinds of hit.

## Differences from the first README

There are no `highlights` or `score` on hits (Tinycast has neither), `calculation` holds a `result`,
quicklinks give arguments rather than a ready URL, and the UI opens them through `open_quicklink`.

## Try it in the app

Nothing here moves windows, makes sound or touches the clipboard until a result is opened.

1. Type `2+2*3`. The first row is `8`; Enter copies `8`.
2. Type `5 km in miles`, then `20% off 50`. The answers are `3.106855961 mi` and `40`.
3. Type `chrme`. Google Chrome is listed, if installed.
4. Type `s`, open the second app, reopen the launcher and type `s`. That app now comes first.
5. Type `#FF5733`, then `github.com`, then `time in tokyo`. Each first row answers it.
6. Type `:rocket`. The first row is 🚀.
7. Type `g rust traits` and press Enter. The browser opens a Google search for it.

Everything above is tested on Linux through `Engine`. For Windows the crate has only been compiled
(`x86_64-pc-windows-gnu`, no warnings).

Direct dependencies: serde, serde_json and unicode-segmentation (MIT or Apache-2.0), unicode-normalization
(the same, plus Unicode-3.0), jiff for time zones (MIT or Unlicense) and icu_calendar for the Chinese, Hebrew
and Islamic calendars (Unicode-3.0). Everything they bring in is under these licences, Apache-2.0 or Zlib.

## Not ported from Tinycast

- Lowercase `pm` for British 12-hour clocks. It is always `PM` here.
- Finding Chinese and Japanese app names by their Latin spelling. Typing the name itself works.
- Dates inside quicklinks are always written in English.

Different here: only quicklinks with an `{argument}` are fallbacks, since others would ignore the text.

Added here: Windows drive and share paths, aliases on quicklinks, `alias text`,
a local emoji name ranking before words others share, and limits on deeply nested input.

## Test it

```
cargo test
cargo run --release --example try -- 15% of 80
```

`tests/tinycast/calculator.txt` is every ported row of Tinycast's own calculator tests;
`dates.txt` is its date and time zone tests, and `calculator-not-ported.txt` is the one row left out. [test-log.txt](test-log.txt) is the last run.
Set `CARGO_TARGET_DIR` to a local folder when the crate sits on a network drive.
