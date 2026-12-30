//! When to download exchange rates, from where, and how to read the answer. The app does the
//! download, since nothing in this crate goes online.
//!
//! The timing is Tinycast's (Features/Calculator/CurrencyRateStore.swift). The sources are Niwcast's
//! own: the European Central Bank for money and CoinGecko for coins. Both must be credited on screen.

use super::currency::{Feed, Rates, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

const ECB: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const LIFETIME: f64 = 24.0 * 3600.0;
const OFFLINE_DELAY: f64 = 60.0;
const RETRY_DELAY: f64 = 30.0 * 60.0;

/// CoinGecko's name for each coin the calculator knows.
const COINS: [(&str, &str); 23] = [
    ("ADA", "cardano"), ("AVAX", "avalanche-2"), ("BCH", "bitcoin-cash"), ("BNB", "binancecoin"),
    ("BSV", "bitcoin-cash-sv"), ("BTC", "bitcoin"), ("DASH", "dash"), ("DOGE", "dogecoin"), ("DOT", "polkadot"),
    ("EOS", "eos"), ("ETC", "ethereum-classic"), ("ETH", "ethereum"), ("LTC", "litecoin"), ("LUNA", "terra-luna-2"),
    ("NEO", "neo"), ("POL", "polygon-ecosystem-token"), ("SHIB", "shiba-inu"), ("SOL", "solana"), ("TRX", "tron"),
    ("USDT", "tether"), ("XLM", "stellar"), ("XMR", "monero"), ("XRP", "ripple"),
];

impl Feed {
    /// The address to download. Neither needs an account or a key.
    pub fn url(self) -> String {
        match self {
            Self::Fiat => ECB.to_owned(),
            Self::Crypto => {
                let ids: Vec<&str> = COINS.iter().map(|(_, id)| *id).collect();
                format!("https://api.coingecko.com/api/v3/simple/price?ids={}&vs_currencies=usd", ids.join(","))
            }
        }
    }

    /// Show this wherever the rates are used.
    pub fn credit(self) -> &'static str {
        match self {
            Self::Fiat => "European Central Bank reference rates, converted by Niwcast",
            Self::Crypto => "Price data by CoinGecko",
        }
    }

    /// Reads a download. Both feeds come out based on USD, because a mixed conversion needs one base.
    pub fn read(self, body: &str) -> Option<Snapshot> {
        let rates = match self {
            Self::Fiat => ecb(body)?,
            Self::Crypto => coins(body)?,
        };
        Some(Snapshot { base: "USD".to_owned(), rates })
    }
}

fn usable(value: f64) -> bool {
    value.is_finite() && value > 0.0
}

/// `<Cube currency="USD" rate="1.0662"/>`, one for each currency, per euro.
fn ecb(body: &str) -> Option<HashMap<String, f64>> {
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let rest = tag.split_once(name)?.1.trim_start().strip_prefix('=')?.trim_start();
        let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        Some(rest[1..].split_once(quote)?.0.to_owned())
    };
    let mut euro: HashMap<String, f64> = body
        .split('<')
        .filter_map(|tag| {
            let rate = attribute(tag, " rate")?.parse().ok().filter(|r| usable(*r))?;
            let code = attribute(tag, " currency")?;
            (code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())).then_some((code, rate))
        })
        .collect();
    let dollar = euro.remove("USD")?;
    euro.insert("EUR".to_owned(), 1.0);
    Some(euro.into_iter().map(|(code, rate)| (code, rate / dollar)).collect())
}

/// `{"bitcoin":{"usd":87000}}`: dollars for one coin, so it is turned around.
fn coins(body: &str) -> Option<HashMap<String, f64>> {
    let root: Value = serde_json::from_str(body).ok()?;
    let rates: HashMap<String, f64> = COINS
        .iter()
        .filter_map(|(code, id)| {
            let price = root.get(id)?.get("usd")?.as_f64().filter(|p| usable(*p))?;
            Some(((*code).to_owned(), 1.0 / price)).filter(|(_, r)| usable(*r))
        })
        .collect();
    (!rates.is_empty()).then_some(rates)
}

/// Something to download, then hand to `RateBook::received` or `RateBook::failed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Download {
    pub feed: Feed,
    pub url: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Entry {
    fetched_at: Option<f64>,
    retry_at: Option<f64>,
    #[serde(skip)]
    is_loading: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RateStatus {
    Loading,
    Updated { at: f64 },
    /// More than a day old, and a newer one could not be had.
    Saved { at: f64 },
    Unavailable,
}

/// The rates and when they came. Saved with the rest of the engine's memory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RateBook {
    /// `false` until the app turns coins on; money never depends on it.
    pub crypto_enabled: bool,
    rates: Rates,
    fiat: Entry,
    crypto: Entry,
}

impl RateBook {
    pub fn rates(&self) -> &Rates {
        &self.rates
    }

    fn entry(&self, feed: Feed) -> &Entry {
        if feed == Feed::Fiat { &self.fiat } else { &self.crypto }
    }

    fn entry_mut(&mut self, feed: Feed) -> &mut Entry {
        if feed == Feed::Fiat { &mut self.fiat } else { &mut self.crypto }
    }

    /// What to download for an answer's `rate_feeds`; empty when the saved rates still do. `force`
    /// is for a refresh the user asked for.
    pub fn wanted(&mut self, feeds: &[Feed], now: f64, force: bool) -> Vec<Download> {
        let mut downloads = vec![];
        for feed in [Feed::Fiat, Feed::Crypto] {
            if !feeds.contains(&feed) || (feed == Feed::Crypto && !self.crypto_enabled) {
                continue;
            }
            let entry = self.entry_mut(feed);
            if !entry.is_loading && (force || !(entry.is_fresh(now) || entry.is_waiting(now))) {
                entry.is_loading = true;
                downloads.push(Download { feed, url: feed.url() });
            }
        }
        downloads
    }

    /// Takes a download in. An answer that can't be read counts as a failure and returns `false`.
    pub fn received(&mut self, feed: Feed, body: &str, now: f64) -> bool {
        let Some(snapshot) = feed.read(body) else {
            self.failed(feed, false, now);
            return false;
        };
        match feed {
            Feed::Fiat => self.rates.fiat = Some(snapshot),
            Feed::Crypto => self.rates.crypto = Some(snapshot),
        }
        *self.entry_mut(feed) = Entry { fetched_at: Some(now), ..Entry::default() };
        true
    }

    pub fn failed(&mut self, feed: Feed, offline: bool, now: f64) {
        let entry = self.entry_mut(feed);
        entry.is_loading = false;
        entry.retry_at = Some(now + if offline { OFFLINE_DELAY } else { RETRY_DELAY });
    }

    /// For the line under a currency answer. Several feeds give the oldest.
    pub fn status(&self, feeds: &[Feed], now: f64) -> RateStatus {
        let entries: Vec<&Entry> = feeds.iter().map(|f| self.entry(*f)).collect();
        if entries.iter().any(|e| e.is_loading) {
            return RateStatus::Loading;
        }
        let oldest = entries.iter().map(|e| e.fetched_at).collect::<Option<Vec<f64>>>();
        match oldest.and_then(|times| times.into_iter().min_by(f64::total_cmp)) {
            None => RateStatus::Unavailable,
            Some(at) if entries.iter().all(|e| e.is_fresh(now)) => RateStatus::Updated { at },
            Some(at) => RateStatus::Saved { at },
        }
    }
}

impl Entry {
    fn is_fresh(&self, now: f64) -> bool {
        // A clock set back must not keep rates forever.
        self.fetched_at.is_some_and(|at| (0.0..LIFETIME).contains(&(now - at)))
    }

    fn is_waiting(&self, now: f64) -> bool {
        self.retry_at.is_some_and(|at| at > now && at - now <= RETRY_DELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The feed's documented shape, with made-up numbers.
    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<gesmes:Envelope xmlns:gesmes="http://www.gesmes.org/xml/2002-08-01"><gesmes:subject>Reference rates</gesmes:subject>
<Cube><Cube time='2026-12-29'><Cube currency='USD' rate='1.25'/><Cube currency="GBP" rate="0.80"/>
<Cube currency='JPY' rate='N/A'/></Cube></Cube></gesmes:Envelope>"#;
    const NOW: f64 = 1_800_000_000.0;

    #[test]
    fn both_feeds_are_read_in_dollars() {
        let money = Feed::Fiat.read(XML).unwrap();
        assert_eq!(money.base, "USD");
        assert_eq!(money.rates, [("EUR".to_owned(), 0.8), ("GBP".to_owned(), 0.64)].into());
        let coins = Feed::Crypto.read(r#"{"bitcoin":{"usd":20000},"ethereum":{},"solana":{"usd":0}}"#).unwrap();
        assert_eq!(coins.rates, [("BTC".to_owned(), 0.00005)].into());
        for body in ["", "<html>Blocked</html>", "{}", "<Cube currency='GBP' rate='0.8'/>", "<Cube currency='é' rate='"] {
            assert!(Feed::Fiat.read(body).is_none() && Feed::Crypto.read(body).is_none(), "{body}");
        }
    }

    #[test]
    fn rates_are_reused_for_a_day() {
        let mut book = RateBook::default();
        assert!(book.wanted(&[], NOW, false).is_empty());
        assert_eq!(book.wanted(&[Feed::Fiat], NOW, false)[0].url, ECB);
        assert!(book.wanted(&[Feed::Fiat], NOW, true).is_empty(), "one download at a time");
        assert_eq!(book.status(&[Feed::Fiat], NOW), RateStatus::Loading);
        assert!(book.received(Feed::Fiat, XML, NOW));
        assert_eq!(book.status(&[Feed::Fiat], NOW), RateStatus::Updated { at: NOW });

        let mut reopened: RateBook = serde_json::from_str(&serde_json::to_string(&book).unwrap()).unwrap();
        assert_eq!(reopened, book);
        assert!(reopened.wanted(&[Feed::Fiat], NOW + LIFETIME - 1.0, false).is_empty());
        assert_eq!(reopened.wanted(&[Feed::Fiat], NOW + LIFETIME, false).len(), 1);
        reopened.failed(Feed::Fiat, true, NOW + LIFETIME);
        assert_eq!(reopened.status(&[Feed::Fiat], NOW + LIFETIME), RateStatus::Saved { at: NOW });
        assert!(reopened.rates().fiat.is_some(), "old rates beat none");
        assert_eq!(book.wanted(&[Feed::Fiat], NOW + 5.0, true).len(), 1);
    }

    #[test]
    fn a_failure_waits_before_the_next_try() {
        for (offline, delay) in [(true, 60.0), (false, 1800.0)] {
            let mut book = RateBook::default();
            book.wanted(&[Feed::Fiat], NOW, false);
            book.failed(Feed::Fiat, offline, NOW);
            assert_eq!(book.status(&[Feed::Fiat], NOW), RateStatus::Unavailable);
            assert!(book.wanted(&[Feed::Fiat], NOW + delay - 1.0, false).is_empty());
            assert_eq!(book.wanted(&[Feed::Fiat], NOW + delay, false).len(), 1);
        }
    }

    #[test]
    fn coins_wait_until_they_are_turned_on() {
        let mut book = RateBook::default();
        assert!(book.wanted(&[Feed::Crypto], NOW, true).is_empty());
        book.crypto_enabled = true;
        assert!(book.wanted(&[Feed::Crypto, Feed::Fiat], NOW, false).iter().any(|d| d.feed == Feed::Crypto));
        assert!(!book.received(Feed::Crypto, "oops", NOW));
        assert!(book.received(Feed::Crypto, r#"{"bitcoin":{"usd":20000}}"#, NOW));
        for (code, _) in COINS {
            assert!(super::super::currency::get(&code.to_lowercase()).is_some(), "{code}");
        }
    }
}
