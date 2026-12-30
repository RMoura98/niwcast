//! One call that turns what was typed into a list of results. Written for Niwcast; the ranking,
//! calculator, emoji search and quicklinks it joins are ported from Tinycast.

use crate::calc::{calculate, CalcResult, Download, Feed, RateBook, RateStatus, Settings};
use crate::color::{Color, ColorText};
use crate::emoji::{Emoji, EmojiHistory, EmojiIndex, SkinTone};
use crate::lists::{fallback_heading, favorite_digit, Arranged, Builtin, CalcHistory, FallbackSettings};
use crate::order::{by_usage, ranked, suggestions, Profile, Query, Signals, Traits};
use crate::quicklinks::{Destination, Quicklink, QuicklinkError, QuicklinkLibrary};
use crate::template::{Argument, Context};
use crate::text::{fold, SearchText, Sensitivity};
use crate::usage::UsageStore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Something to find and open: an app, a command, a settings page.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    /// Stable between runs, since what the user opens is remembered by it.
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    /// Other names it goes by. They rank like the title.
    pub alternate_titles: Vec<String>,
    /// Words that find it without lifting its rank.
    pub keywords: Vec<String>,
    /// The user's own short name for it.
    pub alias: Option<String>,
    /// Which kind wins a tie, higher first. Tinycast gives apps 4 and commands 3.
    pub priority: i32,
    /// Queries it wins until the user opens a rival more often.
    pub boosted_terms: Vec<String>,
    /// Unix seconds. An app installed in the last five minutes leads the suggestions.
    pub installed_at: Option<f64>,
    /// It already has a shortcut of its own, so it isn't suggested.
    pub has_hot_key: bool,
    /// Worth suggesting to someone with no history yet, higher first.
    pub suggestion_priority: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Hit {
    Calculation { result: CalcResult },
    /// A typed colour. `css` paints the sample; the first of `formats` is what Enter copies.
    Color { css: String, formats: Vec<ColorText> },
    /// The typed text is a web address. It leads the results and is never ranked or a favorite.
    OpenInBrowser { url: String },
    Item { id: String, title: String, subtitle: Option<String> },
    Quicklink {
        id: String,
        name: String,
        icon: Option<String>,
        /// What it asks for, in order.
        arguments: Vec<Argument>,
        /// The text already typed for the first argument; empty when there is none.
        text: String,
    },
    /// `text` is what to show and paste, in the chosen skin tone. `glyph` is its id.
    Emoji { glyph: String, text: String, name: String },
    /// A file or folder the user made a favorite.
    File { path: String, title: String },
}

/// A row of the favorites, which show while nothing is typed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Favorite {
    /// Pass this to `Engine::favorites` to move or remove it.
    pub key: String,
    /// The digit that opens it with Ctrl, for the first ten.
    pub digit: Option<char>,
    pub hit: Hit,
}

/// A row under "Use … with". It takes the typed text whatever that is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fallback {
    /// For a quicklink, its own id.
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    /// `None` for a quicklink.
    pub builtin: Option<Builtin>,
    /// The checkbox in Settings.
    pub is_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EmojiSection {
    pub title: &'static str,
    /// All of them `Hit::Emoji`.
    pub emoji: Vec<Hit>,
}

/// What to write to disk: `Engine::memory` gives it and `Engine::restore` takes it back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Memory<'a> {
    usage: &'a UsageStore,
    emoji_history: &'a EmojiHistory,
    quicklinks: &'a QuicklinkLibrary,
    favorites: &'a Arranged,
    fallbacks: &'a FallbackSettings,
    emoji_pins: &'a Arranged,
    skin_tone: SkinTone,
    calculations: &'a CalcHistory,
    rates: &'a RateBook,
}

const FILE_PREFIX: &str = "file:";
const FREQUENT_ROWS: usize = 2;
const HEADING_LIMIT: usize = 72;

const QUICKLINK_PRIORITY: i32 = 2;

pub struct Engine {
    items: Vec<(Item, Profile, Option<SearchText>)>,
    emoji: EmojiIndex,
    pub usage: UsageStore,
    pub emoji_history: EmojiHistory,
    pub quicklinks: QuicklinkLibrary,
    /// Item ids, quicklink ids and `Engine::file_key`s.
    pub favorites: Arranged,
    pub fallback_settings: FallbackSettings,
    /// The built-in fallbacks whose feature exists and is on. Empty until the app fills it.
    pub builtin_fallbacks: Vec<Builtin>,
    pub emoji_pins: Arranged,
    pub skin_tone: SkinTone,
    pub calculations: CalcHistory,
    pub settings: Settings,
    pub sensitivity: Sensitivity,
    rate_book: RateBook,
}

impl Engine {
    /// `languages` such as `["pt-PT"]` add emoji words to the English ones.
    pub fn new(languages: &[&str]) -> Self {
        Self {
            items: vec![],
            emoji: EmojiIndex::new(languages),
            usage: UsageStore::default(),
            emoji_history: EmojiHistory::default(),
            quicklinks: QuicklinkLibrary::starter(),
            favorites: Arranged::default(),
            fallback_settings: FallbackSettings::default(),
            builtin_fallbacks: vec![],
            emoji_pins: Arranged::default(),
            skin_tone: SkinTone::default(),
            calculations: CalcHistory::default(),
            settings: Settings::default(),
            sensitivity: Sensitivity::default(),
            rate_book: RateBook::default(),
        }
    }

    /// Replaces the whole list of apps and commands.
    pub fn set_items(&mut self, items: Vec<Item>) {
        self.items = items
            .into_iter()
            .map(|item| {
                let profile =
                    Profile::new(&item.title, &item.alternate_titles, item.subtitle.as_deref(), &item.keywords);
                let alias = alias_text(item.alias.as_deref());
                (item, profile, alias)
            })
            .collect();
    }

    /// Replaces the quicklinks. A deleted one takes its favorite slot and its learned ranking with it.
    pub fn set_quicklinks(&mut self, library: QuicklinkLibrary) {
        let old = std::mem::replace(&mut self.quicklinks, library);
        for link in old.links().iter().filter(|l| self.quicklinks.get(&l.id).is_none()) {
            self.usage.reset(&link.id);
            if self.favorites.contains(&link.id) {
                self.favorites.toggle(&link.id);
            }
        }
    }

    /// Results for what is typed, best first. `now` is Unix seconds.
    pub fn query(&self, input: &str, now: f64, limit: usize) -> Vec<Hit> {
        let input = input.trim();
        if limit == 0 {
            return vec![];
        }
        if let Some(query) = emoji_query(input) {
            return self.search_emoji(query, limit);
        }
        if input.is_empty() {
            let items = self.unpinned();
            let order = by_usage(items.iter().map(|entry| self.item_signals(entry, now)));
            return order.into_iter().take(limit).map(|i| item_hit(&items[i].0)).collect();
        }
        let mut hits: Vec<Hit> =
            calculate(input, &self.settings, now).into_iter().map(|result| Hit::Calculation { result }).collect();
        if let Some(color) = Color::parse(input).filter(|_| hits.is_empty()) {
            hits.push(Hit::Color { css: crate::color::ColorFormat::Rgba.text(&color), formats: color.formats() });
        }
        if let Some(Destination::Web(url)) = Destination::detect(input, "~") {
            hits.push(Hit::OpenInBrowser { url });
        }
        let filled = self.filled_quicklink(input);
        hits.extend(filled.map(|link| quicklink_hit(link, input.split_once(char::is_whitespace).map_or("", |s| s.1))));

        let links: Vec<(&Quicklink, Profile)> = self
            .quicklinks
            .links()
            .iter()
            .filter(|l| l.is_enabled && l.shows_in_root_search && filled.is_none_or(|f| f.id != l.id))
            .map(|l| (l, Profile::new(&l.name, &[], None, &[])))
            .collect();
        let items = self.items.iter().map(|entry| (&entry.1, self.item_signals(entry, now)));
        let entries = items.chain(links.iter().map(|(link, profile)| (profile, self.quicklink_signals(link, now))));
        for index in ranked(entries, &Query::new(input), self.sensitivity, limit) {
            hits.push(match self.items.get(index) {
                Some((item, ..)) => item_hit(item),
                None => quicklink_hit(links[index - self.items.len()].0, ""),
            });
        }
        hits.truncate(limit);
        hits
    }

    /// Up to five items and quicklinks for the empty search field: just installed, most used, then the defaults.
    pub fn suggestions(&self, now: f64) -> Vec<Hit> {
        let items = self.unpinned();
        let links = self.listed_links();
        let linked = links.iter().map(|link| Traits {
            signals: self.quicklink_signals(link, now),
            installed_at: None,
            has_hot_key: false,
            suggestion_priority: None,
        });
        let traits: Vec<Traits> = items
            .iter()
            .map(|entry| Traits {
                signals: self.item_signals(entry, now),
                installed_at: entry.0.installed_at,
                has_hot_key: entry.0.has_hot_key,
                suggestion_priority: entry.0.suggestion_priority,
            })
            .chain(linked)
            .collect();
        let hit = |i: usize| items.get(i).map_or_else(|| quicklink_hit(links[i - items.len()], ""), |entry| item_hit(&entry.0));
        suggestions(&traits, now).into_iter().map(hit).collect()
    }

    fn listed_links(&self) -> Vec<&Quicklink> {
        let links = self.quicklinks.links().iter();
        links.filter(|l| l.is_enabled && l.shows_in_root_search && !self.favorites.contains(&l.id)).collect()
    }

    /// The items that are not favorites, which have their own rows while nothing is typed.
    fn unpinned(&self) -> Vec<&(Item, Profile, Option<SearchText>)> {
        self.items.iter().filter(|(item, ..)| !self.favorites.contains(&item.id)).collect()
    }

    /// What a file or folder goes by in `favorites`.
    pub fn file_key(path: &str) -> String {
        format!("{FILE_PREFIX}{path}")
    }

    /// The favorites to draw while nothing is typed. One whose app is gone is skipped here but
    /// keeps its place, so it returns with the app.
    pub fn favorite_rows(&self) -> Vec<Favorite> {
        let found = self.favorites.ids().iter().filter_map(|key| {
            let hit = if let Some(path) = key.strip_prefix(FILE_PREFIX) {
                let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path);
                Hit::File { path: path.to_owned(), title: name.to_owned() }
            } else if let Some(link) = self.quicklinks.get(key) {
                link.is_enabled.then(|| quicklink_hit(link, ""))?
            } else {
                item_hit(&self.items.iter().find(|(item, ..)| item.id == *key)?.0)
            };
            Some((key.clone(), hit))
        });
        found.enumerate().map(|(i, (key, hit))| Favorite { key, digit: favorite_digit(i), hit }).collect()
    }

    /// The quicklinks that search can find and that aren't favorites, the most used first.
    pub fn quicklink_rows(&self, now: f64) -> Vec<Hit> {
        let links = self.listed_links();
        let order = by_usage(links.iter().map(|link| self.quicklink_signals(link, now)));
        order.into_iter().map(|i| quicklink_hit(links[i], "")).collect()
    }

    /// One quicklink, also when search would not list it.
    pub fn quicklink_row(&self, id: &str) -> Option<Hit> {
        self.quicklinks.get(id).map(|link| quicklink_hit(link, ""))
    }

    /// Every item and every quicklink that search can find, favorites included, the most used first.
    pub fn everything(&self, now: f64) -> Vec<Hit> {
        let links: Vec<&Quicklink> =
            self.quicklinks.links().iter().filter(|l| l.is_enabled && l.shows_in_root_search).collect();
        let items = self.items.iter().map(|entry| self.item_signals(entry, now));
        let order = by_usage(items.chain(links.iter().map(|link| self.quicklink_signals(link, now))));
        let hit = |i: usize| self.items.get(i).map_or_else(|| quicklink_hit(links[i - self.items.len()], ""), |(item, ..)| item_hit(item));
        order.into_iter().map(hit).collect()
    }

    fn quicklink_signals(&self, link: &Quicklink, now: f64) -> Signals {
        Signals {
            alias: alias_text(link.alias.as_deref()),
            usage: self.usage.usage(&link.id, now),
            priority: QUICKLINK_PRIORITY,
            title: link.name.clone(),
            boosted_terms: vec![],
        }
    }

    /// Every fallback there is, in the user's order, for the list in Settings.
    pub fn all_fallbacks(&self) -> Vec<Fallback> {
        let row = |id: &str, title: &str, icon: Option<String>, builtin| Fallback {
            id: id.to_owned(),
            title: title.to_owned(),
            icon,
            builtin,
            is_enabled: self.fallback_settings.is_enabled(id),
        };
        let builtins = Builtin::ALL.into_iter().filter(|b| self.builtin_fallbacks.contains(b));
        let mut rows: Vec<Fallback> = builtins.map(|b| row(b.id(), b.title(), None, Some(b))).collect();
        let links = self.quicklinks.links().iter().filter(|l| l.is_enabled && !l.arguments().is_empty());
        rows.extend(links.map(|l| row(&l.id, &l.name, l.icon.clone(), None)));
        self.fallback_settings.arrange(rows, |r| &r.id)
    }

    /// The rows to draw under every search, with their heading. `None` when there are none.
    pub fn fallbacks(&self, query: &str) -> Option<(String, Vec<Fallback>)> {
        let query = query.trim();
        let rows: Vec<Fallback> = self.all_fallbacks().into_iter().filter(|f| f.is_enabled).collect();
        (!query.is_empty() && !rows.is_empty()).then(|| (fallback_heading(query, HEADING_LIMIT), rows))
    }

    /// Swaps two rows of the list in Settings and saves the whole order.
    pub fn swap_fallbacks(&mut self, first: &str, second: &str) {
        let mut order: Vec<String> = self.all_fallbacks().into_iter().map(|f| f.id).collect();
        let at = |id: &str| order.iter().position(|o| o == id);
        if let (Some(a), Some(b)) = (at(first), at(second)) {
            order.swap(a, b);
            self.fallback_settings.order = order;
        }
    }

    /// Call this when a currency answer is on screen, with its `rate_feeds`. Download each result and
    /// pass it to `rates_received` or `rates_failed`. Empty when the saved rates still do.
    pub fn rate_downloads(&mut self, feeds: &[Feed], now: f64, force: bool) -> Vec<Download> {
        self.rate_book.wanted(feeds, now, force)
    }

    /// `false` when the download could not be read. Older rates stay in use then.
    pub fn rates_received(&mut self, feed: Feed, body: &str, now: f64) -> bool {
        let read = self.rate_book.received(feed, body, now);
        self.settings.rates = self.rate_book.rates().clone();
        read
    }

    pub fn rates_failed(&mut self, feed: Feed, offline: bool, now: f64) {
        self.rate_book.failed(feed, offline, now);
    }

    pub fn rate_status(&self, feeds: &[Feed], now: f64) -> RateStatus {
        self.rate_book.status(feeds, now)
    }

    /// Coins come from a separate source, which is off at first.
    pub fn set_crypto_enabled(&mut self, enabled: bool) {
        self.rate_book.crypto_enabled = enabled;
    }

    /// The emoji grid: pins, Frequently Used (two rows at most), then each category.
    pub fn emoji_sections(&self, columns: usize) -> Vec<EmojiSection> {
        let known = |glyph: &str| self.emoji.get(glyph).map(|e| self.emoji_hit(e));
        let pinned = self.emoji_pins.ids().iter().filter_map(|g| known(g)).collect();
        let frequent = self.emoji_history.recent().filter_map(known).take(columns * FREQUENT_ROWS).collect();
        let mut sections = vec![
            EmojiSection { title: "Pinned", emoji: pinned },
            EmojiSection { title: "Frequently Used", emoji: frequent },
        ];
        for emoji in self.emoji.all() {
            if sections.iter().all(|s| s.title != emoji.category) {
                sections.push(EmojiSection { title: emoji.category, emoji: vec![] });
            }
            if let Some(section) = sections.iter_mut().find(|s| s.title == emoji.category) {
                section.emoji.push(self.emoji_hit(emoji));
            }
        }
        sections.retain(|s| !s.emoji.is_empty());
        sections
    }

    fn emoji_hit(&self, emoji: &Emoji) -> Hit {
        Hit::Emoji { glyph: emoji.glyph.clone(), text: emoji.with_tone(self.skin_tone), name: emoji.name.clone() }
    }

    /// A blank query gives the emoji used most.
    pub fn search_emoji(&self, query: &str, limit: usize) -> Vec<Hit> {
        let found = if query.trim().is_empty() {
            self.emoji_history.top(limit).into_iter().filter_map(|glyph| self.emoji.get(glyph)).collect()
        } else {
            self.emoji.search(query, &self.emoji_history, limit)
        };
        found.into_iter().map(|e| self.emoji_hit(e)).collect()
    }

    /// The whole emoji catalog, for a grid.
    pub fn emoji(&self) -> &EmojiIndex {
        &self.emoji
    }

    /// Call this whenever a result is opened: it is how the ranking learns. `id` is an item's or a
    /// quicklink's id, or the emoji itself.
    pub fn record_use(&mut self, query: &str, id: &str, now: f64) {
        if self.emoji.get(id).is_some() {
            return self.emoji_history.record(id, now);
        }
        // `g rust traits` was typed for the link, not to find it, so only its alias is learned.
        let alias = self.filled_quicklink(query.trim()).filter(|l| l.id == id).and_then(|l| l.alias.clone());
        self.usage.visit(id, Some(alias.as_deref().unwrap_or(query)), now);
    }

    /// What a quicklink opens with `text` as its first argument. `home` is the user's folder.
    pub fn open_quicklink(
        &self, id: &str, text: &str, context: &Context, home: &str,
    ) -> Result<Destination, QuicklinkError> {
        self.quicklinks.get(id).ok_or(QuicklinkError::NotFound)?.resolve_text(text, context, home)
    }

    /// `open_quicklink` with every argument named, for links that ask for more than one.
    pub fn open_quicklink_with(
        &self, id: &str, arguments: &HashMap<String, String>, context: &Context, home: &str,
    ) -> Result<Destination, QuicklinkError> {
        self.quicklinks.get(id).ok_or(QuicklinkError::NotFound)?.resolve(arguments, context, home)
    }

    /// Everything learned and saved, as JSON.
    pub fn memory(&self) -> String {
        let memory = Memory {
            usage: &self.usage,
            emoji_history: &self.emoji_history,
            quicklinks: &self.quicklinks,
            favorites: &self.favorites,
            fallbacks: &self.fallback_settings,
            emoji_pins: &self.emoji_pins,
            skin_tone: self.skin_tone,
            calculations: &self.calculations,
            rates: &self.rate_book,
        };
        serde_json::to_string(&memory).unwrap_or_default()
    }

    /// Takes back what `memory` gave. On an error nothing has changed.
    pub fn restore(&mut self, json: &str, now: f64) -> Result<(), String> {
        #[derive(Default, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        struct Saved {
            usage: UsageStore,
            emoji_history: EmojiHistory,
            favorites: Arranged,
            fallbacks: FallbackSettings,
            emoji_pins: Arranged,
            skin_tone: SkinTone,
            calculations: CalcHistory,
            rates: RateBook,
        }
        let saved: Saved = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let quicklinks = QuicklinkLibrary::from_json(json).map_err(|e| e.to_string())?;
        self.usage = saved.usage;
        self.usage.prune(now);
        self.emoji_history = saved.emoji_history;
        self.quicklinks = quicklinks;
        self.favorites = saved.favorites;
        self.fallback_settings = saved.fallbacks;
        self.emoji_pins = saved.emoji_pins;
        self.skin_tone = saved.skin_tone;
        self.calculations = saved.calculations;
        self.settings.rates = saved.rates.rates().clone();
        self.rate_book = saved.rates;
        Ok(())
    }

    fn item_signals(&self, (item, _, alias): &(Item, Profile, Option<SearchText>), now: f64) -> Signals {
        Signals {
            alias: alias.clone(),
            usage: self.usage.usage(&item.id, now),
            priority: item.priority,
            title: item.title.clone(),
            boosted_terms: item.boosted_terms.clone(),
        }
    }

    /// The quicklink that `g rust traits` fills: its alias, a space, then the text.
    fn filled_quicklink(&self, input: &str) -> Option<&Quicklink> {
        let alias = fold(input.split_once(char::is_whitespace)?.0);
        self.quicklinks.links().iter().find(|link| {
            link.is_enabled
                && link.alias.as_deref().is_some_and(|a| fold(a) == alias)
                && !link.arguments().is_empty()
        })
    }
}

fn alias_text(alias: Option<&str>) -> Option<SearchText> {
    alias.map(|a| SearchText::new(a, false)).filter(|a| !a.is_empty())
}

/// What follows `:` or `emoji `, the two ways to ask for emoji only.
fn emoji_query(input: &str) -> Option<&str> {
    if let Some(rest) = input.strip_prefix(':') {
        return Some(rest.strip_suffix(':').unwrap_or(rest));
    }
    let (word, rest) = input.split_once(char::is_whitespace)?;
    word.eq_ignore_ascii_case("emoji").then_some(rest)
}

fn item_hit(item: &Item) -> Hit {
    Hit::Item { id: item.id.clone(), title: item.title.clone(), subtitle: item.subtitle.clone() }
}

fn quicklink_hit(link: &Quicklink, text: &str) -> Hit {
    Hit::Quicklink {
        id: link.id.clone(),
        name: link.name.clone(),
        icon: link.icon.clone(),
        arguments: link.arguments(),
        text: text.trim().to_owned(),
    }
}
