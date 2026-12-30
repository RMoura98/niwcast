//! The launcher's two orderings.
//!
//! Ported from Tinycast: Features/Launcher/Model/{LauncherOrder,LauncherSuggestions,EntryNaming}.swift.

use crate::text::{align, fold, Outcome, SearchText, Sensitivity};
use crate::usage::Usage;
use std::cmp::Ordering;
use std::collections::HashSet;

/// How many characters a query may run past a stored term and still be read as it.
const OVERBOUNDS_REACH: usize = 3;
const OVERBOUNDS_FLOOR: usize = 3;

/// An entry's searchable names, folded once.
#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub(crate) title: SearchText,
    pub(crate) alternates: Vec<SearchText>,
    pub(crate) subtitle: Option<SearchText>,
    /// Match to appear, never to rank.
    pub(crate) keywords: Vec<SearchText>,
}

impl Profile {
    pub fn new(name: &str, alternate_titles: &[String], subtitle: Option<&str>, keywords: &[String]) -> Self {
        let title = SearchText::new(name, true);
        let own = [name.to_owned()];
        // Folded, never transliterated: these compare against the query as typed.
        let alternates =
            usable(alternate_titles, &own).iter().map(|t| SearchText::new(t, false)).collect();
        let subtitle = subtitle
            .map(|s| SearchText::new(s, true))
            .filter(|s| !s.is_empty() && s.units != title.units);
        let known: Vec<String> = own.iter().chain(alternate_titles).cloned().collect();
        let mut keywords: Vec<_> =
            usable(keywords, &known).iter().map(|k| SearchText::new(k, true)).collect();
        if let Some(subtitle) = &subtitle {
            keywords.push(title.joined(subtitle));
            keywords.push(subtitle.joined(&title));
        }
        Self { title, alternates, subtitle, keywords }
    }
}

/// Names worth indexing: no blanks, repeats or `ALTERNATE_NAME_1` placeholders.
fn usable(raw: &[String], existing: &[String]) -> Vec<String> {
    let key = |name: &str| fold(name.strip_suffix(".exe").or(name.strip_suffix(".lnk")).unwrap_or(name));
    let mut seen: HashSet<String> = existing.iter().map(|n| key(n)).collect();
    raw.iter()
        .map(|name| name.trim())
        .filter(|name| {
            let placeholder = name.contains('_') && !name.chars().any(|c| c.is_lowercase() || c.is_whitespace());
            let key = key(name);
            !placeholder && !key.is_empty() && seen.insert(key)
        })
        .map(str::to_owned)
        .collect()
}

#[derive(Debug, Clone, Default)]
pub struct Signals {
    pub(crate) alias: Option<SearchText>,
    pub(crate) usage: Usage,
    /// Which kind wins a full tie; higher first.
    pub(crate) priority: i32,
    pub(crate) title: String,
    /// Queries this entry wins until the user opens a rival more.
    pub(crate) boosted_terms: Vec<String>,
}

/// A query folded once per pass, in both forms the fields compare against.
pub struct Query {
    latin: SearchText,
    typed: SearchText,
    term: String,
}

impl Query {
    pub fn new(raw: &str) -> Self {
        let raw = raw.trim();
        let typed = SearchText::new(raw, false);
        Self { latin: SearchText::new(raw, true), term: typed.string(), typed }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindMatch {
    /// The name itself was typed, so only that kind is wanted.
    Whole,
    /// Three letters or more of one of its words.
    Start,
}

/// Whether a query names a kind of entry, such as `snippets` or `sett` for Windows Settings.
/// From Tinycast's LauncherOrder.CategoryQuery.
pub fn match_kind(query: &str, names: &[&str]) -> Option<KindMatch> {
    let typed = fold(&query.split_whitespace().collect::<Vec<_>>().join(" "));
    if typed.is_empty() {
        return None;
    }
    let names: Vec<String> = names.iter().map(|n| fold(n)).collect();
    if names.contains(&typed) {
        return Some(KindMatch::Whole);
    }
    let starts = |name: &String| {
        name.starts_with(&typed) || name.match_indices(' ').any(|(at, _)| name[at + 1..].starts_with(&typed))
    };
    (typed.chars().count() >= 3 && names.iter().any(starts)).then_some(KindMatch::Start)
}

struct Candidate {
    facts: Option<Facts>,
    signals: Signals,
    collation: Vec<Chunk>,
    index: usize,
}

/// Indexes of the matching entries, best first.
pub fn ranked<'a>(
    entries: impl Iterator<Item = (&'a Profile, Signals)>, query: &Query, sensitivity: Sensitivity, limit: usize,
) -> Vec<usize> {
    if query.typed.is_empty() {
        return vec![];
    }
    let length = query.latin.units.len();
    let found = entries
        .enumerate()
        .filter_map(|(index, (profile, signals))| {
            let facts = Facts::new(profile, &signals, query, sensitivity)?;
            Some(Candidate { facts: Some(facts), collation: chunks(&signals.title), signals, index })
        })
        .collect();
    let mut order: Vec<usize> =
        merge_sorted(found, &|a, b| compare(a, b, length)).into_iter().map(|c| c.index).collect();
    order.truncate(limit);
    order
}

/// The empty list: most used first, then aliased entries, then by kind and name.
pub fn by_usage(entries: impl Iterator<Item = Signals>) -> Vec<usize> {
    let all = entries
        .enumerate()
        .map(|(index, signals)| Candidate { facts: None, collation: chunks(&signals.title), signals, index })
        .collect();
    merge_sorted(all, &tiebreak).into_iter().map(|c| c.index).collect()
}

/// A stable sort. The rules below are not a strict total order, which the standard sort may panic on.
fn merge_sorted(mut items: Vec<Candidate>, compare: &dyn Fn(&Candidate, &Candidate) -> Ordering) -> Vec<Candidate> {
    if items.len() < 2 {
        return items;
    }
    let right = items.split_off(items.len() / 2);
    let mut left = merge_sorted(items, compare).into_iter().peekable();
    let mut right = merge_sorted(right, compare).into_iter().peekable();
    let mut out = vec![];
    while let (Some(a), Some(b)) = (left.peek(), right.peek()) {
        let take_right = compare(b, a) == Ordering::Less;
        out.extend(if take_right { right.next() } else { left.next() });
    }
    out.extend(left);
    out.extend(right);
    out
}

#[derive(Clone, Copy, PartialEq)]
enum AliasHit {
    None,
    Prefix,
    Exact,
}

/// How a past search term relates to the query; the number is the stored term's length.
#[derive(Clone, Copy, PartialEq)]
enum TermHit {
    None,
    Overbounds(usize),
    Prefix,
    Exact,
}

impl TermHit {
    fn strength(self) -> u8 {
        match self {
            TermHit::None => 0,
            TermHit::Overbounds(_) => 1,
            TermHit::Prefix => 2,
            TermHit::Exact => 3,
        }
    }

    fn is_long_overbounds(self) -> bool {
        matches!(self, TermHit::Overbounds(length) if length >= OVERBOUNDS_FLOOR)
    }
}

struct Facts {
    alias: AliasHit,
    boosted: bool,
    title_exact: bool,
    /// The best of the title and alternate titles; an exact hit is `i64::MAX`.
    title: i64,
    title_prefix: bool,
    subtitle_exact: bool,
    subtitle: i64,
    term: TermHit,
}

impl Facts {
    fn new(profile: &Profile, signals: &Signals, query: &Query, sensitivity: Sensitivity) -> Option<Self> {
        let alias = signals.alias.as_ref().map_or(AliasHit::None, |a| alias_hit(a, &query.typed));
        let title_match = align(&query.latin, &profile.title);
        let loose_alias = signals.alias.as_ref().filter(|_| alias == AliasHit::None);
        let titles: Vec<&SearchText> = profile.alternates.iter().chain(loose_alias).collect();
        let alternates: Vec<_> = titles.iter().map(|t| align(&query.typed, t)).collect();
        let subtitle_match = profile.subtitle.as_ref().and_then(|s| align(&query.latin, s));

        let passes = |outcome: Option<Outcome>, text: &SearchText| {
            outcome.is_some_and(|o| sensitivity.accepts(o, text.units.len()))
        };
        let matching = alias != AliasHit::None
            || passes(title_match, &query.latin)
            || alternates.iter().any(|o| passes(*o, &query.typed))
            || passes(subtitle_match, &query.latin)
            || profile.keywords.iter().any(|k| passes(align(&query.latin, k), &query.latin));
        if !matching {
            return None;
        }
        // A miss sorts below every alignment.
        let value = |outcome: Option<Outcome>| outcome.map_or(i64::MIN, Outcome::value);
        Some(Self {
            alias,
            boosted: signals.boosted_terms.contains(&query.term),
            title_exact: title_match == Some(Outcome::Exact) || alternates.contains(&Some(Outcome::Exact)),
            title: alternates.iter().fold(value(title_match), |best, o| best.max(value(*o))),
            title_prefix: profile.title.units.starts_with(&query.latin.units)
                || titles.iter().any(|t| t.units.starts_with(&query.typed.units)),
            subtitle_exact: subtitle_match == Some(Outcome::Exact),
            subtitle: value(subtitle_match),
            term: term_hit(&signals.usage.search_terms, &query.latin.units),
        })
    }
}

/// A prefix hit must leave some of the alias still untyped.
fn alias_hit(alias: &SearchText, query: &SearchText) -> AliasHit {
    if alias.units == query.units {
        AliasHit::Exact
    } else if alias.units.starts_with(&query.units) {
        AliasHit::Prefix
    } else {
        AliasHit::None
    }
}

/// Newest term first: an exact one wins outright, then the newest prefix.
fn term_hit(terms: &[String], query: &[char]) -> TermHit {
    let mut best = TermHit::None;
    for term in terms.iter().rev() {
        let stored: Vec<char> = term.chars().collect();
        if stored.is_empty() {
            continue;
        }
        if stored == query {
            return TermHit::Exact;
        }
        if stored.len() > query.len() {
            if stored.starts_with(query) {
                best = TermHit::Prefix;
            }
        } else if query.starts_with(&stored) && query.len() - stored.len() <= OVERBOUNDS_REACH {
            best = match best {
                TermHit::None => TermHit::Overbounds(stored.len()),
                TermHit::Overbounds(length) => TermHit::Overbounds(length.max(stored.len())),
                other => other,
            };
        }
    }
    best
}

/// `Less` puts `a` first; the first rule that separates the two decides.
fn compare(a: &Candidate, b: &Candidate, length: usize) -> Ordering {
    let (Some(x), Some(y)) = (&a.facts, &b.facts) else { return tiebreak(a, b) };
    if x.alias != y.alias && (x.alias == AliasHit::Exact || y.alias == AliasHit::Exact) {
        return first_if(x.alias == AliasHit::Exact);
    }
    if x.boosted != y.boosted {
        let (boosted, other) = if x.boosted { (a, b) } else { (b, a) };
        let used = other.signals.usage.frecency;
        if !(used > 1.0 && used > boosted.signals.usage.frecency) {
            return first_if(x.boosted);
        }
    }
    if length > 3 && (x.title_exact || y.title_exact) {
        if x.title_exact != y.title_exact {
            return first_if(x.title_exact);
        }
        return term_strength(x.term, y.term).then_with(|| tiebreak(a, b));
    }
    let exact = |term| term == TermHit::Exact;
    if exact(x.term) || exact(y.term) {
        return if exact(x.term) != exact(y.term) { first_if(exact(x.term)) } else { tiebreak(a, b) };
    }
    if x.subtitle_exact || y.subtitle_exact {
        if x.subtitle_exact != y.subtitle_exact {
            return first_if(x.subtitle_exact);
        }
        return frecency(a, b).then(y.title.cmp(&x.title)).then_with(|| tiebreak(a, b));
    }
    if (x.alias == AliasHit::Prefix) != (y.alias == AliasHit::Prefix) {
        return first_if(x.alias == AliasHit::Prefix);
    }
    let prefix = |term| term == TermHit::Prefix;
    if prefix(x.term) != prefix(y.term) {
        return first_if(prefix(x.term));
    }
    if prefix(x.term) && prefix(y.term) && frecency(a, b) != Ordering::Equal {
        return frecency(a, b);
    }
    if let (TermHit::Overbounds(left), TermHit::Overbounds(right)) = (x.term, y.term) {
        if left != right && left.max(right) >= OVERBOUNDS_FLOOR {
            return right.cmp(&left);
        }
    }
    if x.term.is_long_overbounds() != y.term.is_long_overbounds() {
        return first_if(x.term.is_long_overbounds());
    }
    y.title
        .max(y.subtitle)
        .cmp(&x.title.max(x.subtitle))
        .then(frecency(a, b))
        .then(y.title.cmp(&x.title))
        .then(y.title_prefix.cmp(&x.title_prefix))
        .then(b.signals.priority.cmp(&a.signals.priority))
        .then_with(|| a.collation.cmp(&b.collation))
}

/// What decides two entries the query cannot tell apart.
fn tiebreak(a: &Candidate, b: &Candidate) -> Ordering {
    frecency(a, b)
        .then(b.signals.alias.is_some().cmp(&a.signals.alias.is_some()))
        .then(b.signals.priority.cmp(&a.signals.priority))
        .then_with(|| a.collation.cmp(&b.collation))
}

fn term_strength(x: TermHit, y: TermHit) -> Ordering {
    match (x, y) {
        (TermHit::Overbounds(left), TermHit::Overbounds(right)) => right.cmp(&left),
        _ => y.strength().cmp(&x.strength()),
    }
}

fn frecency(a: &Candidate, b: &Candidate) -> Ordering {
    b.signals.usage.frecency.total_cmp(&a.signals.usage.frecency)
}

fn first_if(a_leads: bool) -> Ordering {
    if a_leads { Ordering::Less } else { Ordering::Greater }
}

/// Numeric and case-blind: `Item 2` before `Item 10`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Chunk {
    Number(usize, String),
    Text(String),
}

fn chunks(title: &str) -> Vec<Chunk> {
    let mut out = vec![];
    let folded = fold(title);
    let mut rest = folded.as_str();
    while let Some(c) = rest.chars().next() {
        let digits = c.is_ascii_digit();
        let end = rest.find(|c: char| c.is_ascii_digit() != digits).unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        out.push(if digits {
            let number = run.trim_start_matches('0');
            Chunk::Number(number.len(), number.to_owned())
        } else {
            Chunk::Text(run.to_owned())
        });
        rest = tail;
    }
    out
}

// ---- Suggestions for an empty search field ----

pub(crate) const SUGGESTION_LIMIT: usize = 5;
const RECENT_INSTALL_LIMIT: usize = 2;
const RECENT_INSTALL_WINDOW: f64 = 5.0 * 60.0;

pub struct Traits {
    pub(crate) signals: Signals,
    pub(crate) installed_at: Option<f64>,
    /// A bound shortcut is already a faster way in than this section.
    pub(crate) has_hot_key: bool,
    /// Worth offering someone with no history yet; higher first.
    pub(crate) suggestion_priority: Option<i32>,
}

/// Just-installed apps, then the most used, then the defaults, five in all.
pub fn suggestions(all: &[Traits], now: f64) -> Vec<usize> {
    let ordered = |indexes: Vec<usize>| -> Vec<usize> {
        by_usage(indexes.iter().map(|i| all[*i].signals.clone())).into_iter().map(|n| indexes[n]).collect()
    };
    let fresh = (0..all.len())
        .filter(|i| {
            all[*i].signals.usage.frecency <= 1.0
                && all[*i].installed_at.is_some_and(|at| now - at < RECENT_INSTALL_WINDOW)
        })
        .collect();
    let mut picked = ordered(fresh);
    picked.truncate(RECENT_INSTALL_LIMIT);
    let used = (0..all.len())
        .filter(|i| !picked.contains(i) && all[*i].signals.usage.frecency > 1.0 && !all[*i].has_hot_key)
        .collect();
    picked.extend(ordered(used));
    if picked.len() < SUGGESTION_LIMIT {
        let mut fill: Vec<(i32, usize)> = (0..all.len())
            .filter(|i| !picked.contains(i) && all[*i].signals.alias.is_none() && !all[*i].has_hot_key)
            .filter_map(|i| all[i].suggestion_priority.map(|p| (-p, i)))
            .collect();
        fill.sort_unstable();
        picked.extend(fill.into_iter().map(|(_, i)| i));
    }
    picked.truncate(SUGGESTION_LIMIT);
    picked
}

#[cfg(test)]
mod tests;
