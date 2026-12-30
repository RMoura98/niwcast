//! One call that turns what was typed into a list of results. Written for Niwcast; the ranking,
//! calculator, emoji search and quicklinks it joins are ported from Tinycast.

use crate::calc::{calculate, CalcResult, Settings};
use crate::emoji::{EmojiHistory, EmojiIndex};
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
    Emoji { glyph: String, name: String },
}

/// What to write to disk: `Engine::memory` gives it and `Engine::restore` takes it back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Memory<'a> {
    usage: &'a UsageStore,
    emoji_history: &'a EmojiHistory,
    quicklinks: &'a QuicklinkLibrary,
}

const QUICKLINK_PRIORITY: i32 = 2;

pub struct Engine {
    items: Vec<(Item, Profile, Option<SearchText>)>,
    emoji: EmojiIndex,
    pub usage: UsageStore,
    pub emoji_history: EmojiHistory,
    pub quicklinks: QuicklinkLibrary,
    pub settings: Settings,
    pub sensitivity: Sensitivity,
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
            settings: Settings::default(),
            sensitivity: Sensitivity::default(),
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
            let order = by_usage(self.items.iter().map(|entry| self.item_signals(entry, now)));
            return order.into_iter().take(limit).map(|i| item_hit(&self.items[i].0)).collect();
        }
        let mut hits: Vec<Hit> =
            calculate(input, &self.settings).into_iter().map(|result| Hit::Calculation { result }).collect();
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
        let entries = items.chain(links.iter().map(|(link, profile)| {
            let signals = Signals {
                alias: alias_text(link.alias.as_deref()),
                usage: self.usage.usage(&link.id, now),
                priority: QUICKLINK_PRIORITY,
                title: link.name.clone(),
                boosted_terms: vec![],
            };
            (profile, signals)
        }));
        for index in ranked(entries, &Query::new(input), self.sensitivity, limit) {
            hits.push(match self.items.get(index) {
                Some((item, ..)) => item_hit(item),
                None => quicklink_hit(links[index - self.items.len()].0, ""),
            });
        }
        if hits.is_empty() {
            let fallbacks = self.quicklinks.links().iter().filter(|l| l.is_enabled && l.is_fallback);
            hits.extend(fallbacks.map(|link| quicklink_hit(link, input)));
        }
        hits.truncate(limit);
        hits
    }

    /// Up to five items for the empty search field: just installed, most used, then the defaults.
    pub fn suggestions(&self, now: f64) -> Vec<Hit> {
        let traits: Vec<Traits> = self
            .items
            .iter()
            .map(|entry| Traits {
                signals: self.item_signals(entry, now),
                installed_at: entry.0.installed_at,
                has_hot_key: entry.0.has_hot_key,
                suggestion_priority: entry.0.suggestion_priority,
            })
            .collect();
        suggestions(&traits, now).into_iter().map(|i| item_hit(&self.items[i].0)).collect()
    }

    /// A blank query gives the emoji used most.
    pub fn search_emoji(&self, query: &str, limit: usize) -> Vec<Hit> {
        let found = if query.trim().is_empty() {
            self.emoji_history.top(limit).into_iter().filter_map(|glyph| self.emoji.get(glyph)).collect()
        } else {
            self.emoji.search(query, &self.emoji_history, limit)
        };
        found.into_iter().map(|e| Hit::Emoji { glyph: e.glyph.clone(), name: e.name.clone() }).collect()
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
        let memory =
            Memory { usage: &self.usage, emoji_history: &self.emoji_history, quicklinks: &self.quicklinks };
        serde_json::to_string(&memory).unwrap_or_default()
    }

    /// Takes back what `memory` gave. On an error nothing has changed.
    pub fn restore(&mut self, json: &str, now: f64) -> Result<(), String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Saved {
            #[serde(default)]
            usage: UsageStore,
            #[serde(default)]
            emoji_history: EmojiHistory,
        }
        let saved: Saved = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let quicklinks = QuicklinkLibrary::from_json(json).map_err(|e| e.to_string())?;
        self.usage = saved.usage;
        self.usage.prune(now);
        self.emoji_history = saved.emoji_history;
        self.quicklinks = quicklinks;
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
