//! Which windows come first, and which ones match what was typed.
//! Ported from Tinycast (AGPL-3.0): Features/WindowSwitcher/Model/{WindowSwitchEntry,WindowSwitchOrder,WindowSwitchQuery}.swift
use crate::desk::Open;
use niwcast_core::{
    order::{ranked, Profile, Query, Signals},
    text::Sensitivity,
};
use std::collections::HashMap;

pub const LIMIT: usize = 200;

/// A window with no title yet reads as its app rather than as a blank row.
pub fn title(window: &Open) -> &str {
    let title = window.title.trim();
    if title.is_empty() { &window.app } else { title }
}

/// Most recently used app first, its windows together, and minimized windows last. `all` is front to back, and
/// `front` is the window that was active, which another one may cover if that is always on top.
pub fn sorted(mut all: Vec<Open>, front: isize) -> Vec<Open> {
    all.sort_by_key(|w| w.handle != front);
    let mut ranks = HashMap::new();
    for window in all.iter().filter(|w| !w.minimized) {
        let next = ranks.len();
        ranks.entry(window.key.clone()).or_insert(next);
    }
    all.sort_by_cached_key(|w| (w.minimized, ranks.get(&w.key).copied().unwrap_or(usize::MAX), w.app.to_lowercase(), w.key.clone()));
    all
}

/// Best match first. Equally good ones keep their order.
pub fn matching<'a>(all: &'a [Open], query: &str) -> Vec<&'a Open> {
    if query.trim().is_empty() {
        return all.iter().take(LIMIT).collect();
    }
    let profiles: Vec<Profile> = all.iter().map(|w| Profile::new(title(w), &[], Some(&w.app), &[])).collect();
    let found = ranked(profiles.iter().map(|p| (p, Signals::default())), &Query::new(query), Sensitivity::default(), LIMIT);
    found.into_iter().map(|i| &all[i]).collect()
}
