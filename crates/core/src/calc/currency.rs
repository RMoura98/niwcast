//! Ported from Tinycast: CalculatorEngine/Currency/*.swift. Nothing here goes online: the caller
//! supplies the rates. The currency table is `data/currencies.txt`.

use super::token::Token;
use super::{parser, units, Answer, CalcResult};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};

#[derive(Debug, PartialEq)]
pub struct Currency {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Feed {
    Fiat,
    Crypto,
}

/// One download of prices: how many of each currency one unit of `base` buys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub base: String,
    pub rates: HashMap<String, f64>,
}

impl Snapshot {
    fn rate(&self, code: &str) -> Option<f64> {
        if code == self.base {
            return Some(1.0);
        }
        self.rates.get(code).copied().filter(|r| *r > 0.0 && r.is_finite())
    }
}

/// Exchange rates. Without them currency answers say that rates are unavailable.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    #[serde(default)]
    pub fiat: Option<Snapshot>,
    #[serde(default)]
    pub crypto: Option<Snapshot>,
}

const CRYPTO: [(&str, &str, &[&str]); 23] = [
    ("ADA", "Cardano", &["cardano"]), ("AVAX", "Avalanche", &["avalanche"]), ("BCH", "Bitcoin Cash", &[]),
    ("BNB", "BNB", &["binance"]), ("BSV", "Bitcoin SV", &[]), ("BTC", "Bitcoin", &["bitcoin"]),
    ("DASH", "Dash", &[]), ("DOGE", "Dogecoin", &["dogecoin"]), ("DOT", "Polkadot", &["polkadot"]),
    ("EOS", "EOS", &[]), ("ETC", "Ethereum Classic", &[]), ("ETH", "Ethereum", &["ethereum", "ether"]),
    ("LTC", "Litecoin", &["litecoin"]), ("LUNA", "Terra", &["terra"]), ("NEO", "Neo", &[]),
    ("POL", "Polygon", &["polygon"]), ("SHIB", "Shiba Inu", &["shiba"]), ("SOL", "Solana", &["solana"]),
    ("TRX", "TRON", &["tron"]), ("USDT", "Tether", &["tether"]), ("XLM", "Stellar", &["stellar"]),
    ("XMR", "Monero", &["monero"]), ("XRP", "XRP", &["ripple"]),
];

/// Nouns several currencies share, given to the one most people mean, and other daily spellings.
const NOUNS: [(&str, &[&str]); 13] = [
    ("USD", &["dollar", "dollars"]), ("CHF", &["franc", "francs"]), ("GBP", &["pound", "pounds"]),
    ("MXN", &["peso", "pesos"]), ("INR", &["rupee", "rupees"]), ("KES", &["shilling", "shillings"]),
    ("AED", &["dirham", "dirhams"]), ("KRW", &["won"]), ("RON", &["leu", "lei"]),
    ("RUB", &["ruble", "rubles"]), ("SAR", &["riyal", "riyals"]), ("CNY", &["rmb", "renminbi"]),
    ("TWD", &["ntd"]),
];

struct Tables {
    names: HashMap<String, Arc<Currency>>,
    signs: HashMap<char, &'static str>,
}

static TABLES: LazyLock<Tables> = LazyLock::new(|| {
    let mut names: HashMap<String, Arc<Currency>> = HashMap::new();
    let mut signs = HashMap::new();
    let mut section = "";
    let add = |names: &mut HashMap<_, _>, code: &str, name: &str| {
        names.insert(code.to_lowercase(), Arc::new(Currency { code: code.to_owned(), name: name.to_owned() }));
    };
    for line in include_str!("../../data/currencies.txt").lines() {
        match (line.split_once('|'), section) {
            (None, _) => section = line,
            (Some((code, name)), "currencies") => add(&mut names, code, name),
            (Some((sign, code)), "signs") => {
                signs.extend(sign.chars().next().map(|sign| (sign, code)));
            }
            (Some((word, code)), _) => {
                if let Some(currency) = names.get(&code.to_lowercase()).cloned() {
                    names.insert(word.to_owned(), currency);
                }
            }
        }
    }
    // After the generated nouns, so a ticker beats one: `sol` is Solana, `soles` stays PEN.
    for (code, name, _) in CRYPTO {
        add(&mut names, code, name);
    }
    add(&mut names, "SATS", "Satoshi");
    for (code, words) in CRYPTO.iter().map(|(code, _, words)| (code, words)).chain(NOUNS.iter().map(|(c, w)| (c, w))) {
        if let Some(currency) = names.get(&code.to_lowercase()).cloned() {
            names.extend(words.iter().map(|word| ((*word).to_owned(), currency.clone())));
        }
    }
    Tables { names, signs }
});

pub fn get(name: &str) -> Option<&'static Arc<Currency>> {
    TABLES.names.get(name)
}

pub fn sign(c: char) -> Option<&'static str> {
    if c.is_ascii() && c != '$' { None } else { TABLES.signs.get(&c).copied() }
}

pub enum Conversion {
    Pair { input: f64, from: Arc<Currency>, to: Arc<Currency> },
    /// One side is a currency, the other a measurement unit: `10 usd to kg`.
    Mismatch { from: &'static str, to: &'static str },
}

/// `expr currency [to|in|->] currency`, tried after units.
pub fn parse_conversion(tokens: &[Token]) -> Option<Conversion> {
    let mut tokens = tokens.to_vec();
    // Money is written sign-first (`€20`), so swap it back into the `amount currency` order.
    if tokens.len() >= 2 && tokens[0].ident().is_some_and(|n| get(n).is_some()) && tokens[1].number().is_some() {
        tokens.swap(0, 1);
    }
    let pair = |value: &[Token], from: &Arc<Currency>, to: &Arc<Currency>| {
        let input = if value.is_empty() { 1.0 } else { parser::scalar(value)? };
        Some(Conversion::Pair { input, from: from.clone(), to: to.clone() })
    };
    if let [value @ .., from, connector, to] = &tokens[..] {
        if connector.is_connector() {
            let (from, to) = (from.ident()?, to.ident()?);
            return match (get(from), get(to)) {
                (Some(from), Some(to)) => pair(value, from, to),
                (Some(_), None) => {
                    Some(Conversion::Mismatch { from: "Currency", to: units::get(to)?.category.label() })
                }
                (None, Some(_)) => {
                    Some(Conversion::Mismatch { from: units::get(from)?.category.label(), to: "Currency" })
                }
                (None, None) => None,
            };
        }
    }
    // `100 usd nzd`: the amount is required, as codes double as words and `try all` is a search.
    let [value @ .., from, to] = &tokens[..] else { return None };
    if value.is_empty() {
        return None;
    }
    pair(value, get(from.ident()?)?, get(to.ident()?)?)
}

pub fn is_pair(tokens: &[Token]) -> bool {
    matches!(parse_conversion(tokens), Some(Conversion::Pair { .. }))
}

enum Failure {
    Unavailable,
    Unquoted { code: String, target: bool },
}

pub struct Converter<'a> {
    rates: &'a Rates,
    feeds: BTreeSet<Feed>,
    failure: Option<Failure>,
}

impl<'a> Converter<'a> {
    pub fn new(rates: &'a Rates) -> Self {
        Self { rates, feeds: BTreeSet::new(), failure: None }
    }

    pub fn convert(&mut self, amount: f64, from: &Currency, to: &Currency) -> Option<f64> {
        // A satoshi is priced off bitcoin and never fetched as a coin of its own.
        let priced = |c: &Currency| if c.code == "SATS" { ("BTC".to_owned(), 1e8) } else { (c.code.clone(), 1.0) };
        let ((source, source_units), (target, target_units)) = (priced(from), priced(to));
        let finite = |v: f64| v.is_finite().then_some(v);
        if source == target {
            return finite(amount * (target_units / source_units));
        }
        let feed_of = |code: &str| if CRYPTO.iter().any(|c| c.0 == code) { Feed::Crypto } else { Feed::Fiat };
        let (mut source_feed, mut target_feed) = (feed_of(&source), feed_of(&target));
        if source_feed != target_feed {
            // The crypto feed quotes its base directly.
            let base = self.rates.crypto.as_ref().map_or("USD", |c| &c.base);
            if source == base {
                source_feed = Feed::Crypto;
            }
            if target == base {
                target_feed = Feed::Crypto;
            }
        }
        self.feeds.extend([source_feed, target_feed]);
        let snapshot = |feed| if feed == Feed::Fiat { &self.rates.fiat } else { &self.rates.crypto };
        let (Some(first), Some(second)) = (snapshot(source_feed), snapshot(target_feed)) else {
            self.failure = Some(Failure::Unavailable);
            return None;
        };
        if first.base != second.base {
            self.failure = Some(Failure::Unavailable);
            return None;
        }
        let Some(source_rate) = first.rate(&source) else {
            self.failure = Some(Failure::Unquoted { code: source, target: false });
            return None;
        };
        let Some(target_rate) = second.rate(&target) else {
            self.failure = Some(Failure::Unquoted { code: target, target: true });
            return None;
        };
        finite(amount / (source_rate * source_units) * (target_rate * target_units))
    }

    /// The answer, or why there is none.
    pub fn result(&self, answer: Option<CalcResult>, query: &str) -> Option<CalcResult> {
        let rate_feeds: Vec<Feed> = self.feeds.iter().copied().collect();
        let message = match (&self.failure, answer) {
            (None, answer) => return answer.map(|a| CalcResult { rate_feeds, ..a }),
            // Only an implicit regional target can fall back to the amount as typed.
            (Some(Failure::Unquoted { target: true, .. }), Some(answer)) => return Some(answer),
            (Some(Failure::Unquoted { code, .. }), _) => format!("No exchange rate for {code}."),
            (Some(Failure::Unavailable), _) if self.rates.crypto.is_none() && self.feeds.contains(&Feed::Crypto) => {
                "Crypto prices aren't available yet.".to_owned()
            }
            (Some(Failure::Unavailable), _) => "Exchange rates haven't loaded yet.".to_owned(),
        };
        Some(CalcResult { rate_feeds, ..CalcResult::new(query, Answer::Error { message }) })
    }
}
