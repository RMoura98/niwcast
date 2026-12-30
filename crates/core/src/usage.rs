//! What the user opens, and by which query, as a bounded decaying score.
//!
//! Ported from Tinycast: Features/Launcher/Model/LauncherRankingStore.swift. Times are Unix seconds.

use crate::text::SearchText;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Each visit adds 100 to a score that halves every ten days and never drops below 1.
const HALF_LIFE: f64 = 10.0 * 86_400.0;
const VISIT_WEIGHT: f64 = 100.0;
/// Past this since the last open, an entry's search terms stop steering the ranking.
const TERM_WINDOW: f64 = 408.0 * 3_600.0;
const TERM_LIMIT: usize = 3;
/// Caps pasted input, so one visit cannot store a paragraph as a term.
const QUERY_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visit {
    /// When the decayed score falls back to 1, so a later anchor is always the higher score.
    pub anchor: f64,
    pub opened_at: f64,
    /// Distinct and folded, most recent last.
    #[serde(default)]
    pub search_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Usage {
    /// 1 for an entry never opened, or opened too long ago to count.
    pub frecency: f64,
    pub search_terms: Vec<String>,
}

impl Default for Usage {
    fn default() -> Self {
        Self { frecency: 1.0, search_terms: vec![] }
    }
}

/// Save this to disk as JSON; it is the launcher's memory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UsageStore {
    visits: HashMap<String, Visit>,
}

impl UsageStore {
    /// `query` is `None` when the text was no search for the entry.
    pub fn visit(&mut self, id: &str, query: Option<&str>, now: f64) {
        if id.is_empty() {
            return;
        }
        let previous = self.visits.get(id);
        let score = previous.map_or(1.0, |v| frecency(v.anchor, now));
        let mut search_terms = previous.map(|v| v.search_terms.clone()).unwrap_or_default();
        if let Some(term) = query.map(normalize) {
            if !term.is_empty() && term.chars().count() <= QUERY_LIMIT {
                search_terms.retain(|t| *t != term);
                search_terms.push(term);
                let extra = search_terms.len().saturating_sub(TERM_LIMIT);
                search_terms.drain(..extra);
            }
        }
        let anchor = anchor(score, now);
        self.visits.insert(id.to_owned(), Visit { anchor, opened_at: now, search_terms });
    }

    pub fn usage(&self, id: &str, now: f64) -> Usage {
        let Some(visit) = self.visits.get(id) else { return Usage::default() };
        let frecency = frecency(visit.anchor, now);
        let recent = frecency > 1.0 && now - visit.opened_at < TERM_WINDOW;
        Usage { frecency, search_terms: if recent { visit.search_terms.clone() } else { vec![] } }
    }

    /// Drops entries that have decayed to nothing. Worth calling once after loading.
    pub fn prune(&mut self, now: f64) {
        self.visits.retain(|id, visit| !id.is_empty() && visit.anchor > now);
    }

    pub fn reset(&mut self, id: &str) {
        self.visits.remove(id);
    }

    pub fn reset_all(&mut self) {
        self.visits.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.visits.is_empty()
    }
}

/// The form a query is matched in, so a term is stored as the ranking will compare it.
pub fn normalize(query: &str) -> String {
    SearchText::new(query.trim(), true).string()
}

fn decay() -> f64 {
    std::f64::consts::LN_2 / HALF_LIFE
}

fn frecency(anchor: f64, now: f64) -> f64 {
    let score = (decay() * (anchor - now)).min(709.78).exp();
    if score.is_finite() { score.max(1.0) } else { 1.0 }
}

fn anchor(score: f64, now: f64) -> f64 {
    now + (score + VISIT_WEIGHT).ln() / decay()
}
