//! The calculator. Ported from Tinycast: CalculatorEngine/{CalcEngine,CalcResult}.swift.
//!
//! Not ported: dates, time zones, holidays, timestamps, finance, growth, science lookups, cooking
//! ingredients, pixel density, musical pitch, spoken rates and quoted-text tools.

pub mod currency;
mod format;
mod math;
mod parser;
mod phrases;
mod quantity;
mod token;
mod units;

pub use currency::{Feed, Rates, Snapshot};
pub use format::NumberFormat;

use format::{copy_text, display, feet_and_inches, grouped, money, to_radix, Base};
use parser::{Kind, Value};
use serde::Serialize;
use token::{Op, Token};
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Answer {
    /// `display` is grouped ("1,234,567"); `copy_text` is the same answer, ungrouped.
    Value { display: String, copy_text: String },
    /// A friendly error, only for a clear conversion attempt, never for something half typed.
    Error { message: String },
}

impl Answer {
    fn text(text: &str) -> Self {
        Self::Value { display: text.to_owned(), copy_text: text.to_owned() }
    }

    fn number(value: f64, suffix: &str) -> Self {
        let text = copy_text(value);
        Self::Value { display: grouped(&text) + suffix, copy_text: text + suffix }
    }

    /// CSS lengths copy unspaced ("24px") so the answer pastes straight into a stylesheet.
    fn measurement(value: f64, unit: &units::Unit) -> Self {
        let text = copy_text(value);
        let separator = if unit.category == units::Category::Pixels { "" } else { " " };
        Self::Value {
            display: format!("{} {}", grouped(&text), unit.symbol),
            copy_text: format!("{text}{separator}{}", unit.symbol),
        }
    }

    fn money(amount: f64, code: &str) -> Self {
        let text = money(amount);
        Self::Value { display: format!("{} {code}", grouped(&text)), copy_text: format!("{text} {code}") }
    }

    fn quantity(value: &Value) -> Self {
        match &value.kind {
            Kind::Scalar => Self::number(value.effective(), ""),
            Kind::Unit(unit) => Self::measurement(value.amount, unit),
            Kind::Money(currency) => Self::money(value.amount, &currency.code),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalcResult {
    /// What was evaluated, tidied up, for the left side of the card ("10 km").
    pub expression: String,
    /// Names for each side ("Kilometers", "Miles").
    pub source_badge: Option<String>,
    pub target_badge: Option<String>,
    pub answer: Answer,
    /// False when the copied text, typed back, is not this answer: ratios, yes or no.
    pub can_chain: bool,
    /// Which exchange rates the answer used, or wanted and didn't have.
    pub rate_feeds: Vec<Feed>,
}

impl CalcResult {
    fn new(expression: &str, answer: Answer) -> Self {
        Self {
            expression: expression.to_owned(),
            source_badge: None,
            target_badge: None,
            answer,
            can_chain: true,
            rate_feeds: vec![],
        }
    }

    fn badges(self, source: &str, target: &str) -> Self {
        Self { source_badge: Some(source.to_owned()), target_badge: Some(target.to_owned()), ..self }
    }

    fn unchained(self) -> Self {
        Self { can_chain: false, ..self }
    }

    fn echoing(self, expression: String) -> Self {
        Self { expression, ..self }
    }

    pub fn is_error(&self) -> bool {
        matches!(self.answer, Answer::Error { .. })
    }
}

/// What the calculator needs to know about the person using it.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub rates: Rates,
    /// Their currency code, such as "EUR": what a lone `20 usd` converts to.
    pub region: Option<String>,
    pub format: NumberFormat,
}

const MAX_LENGTH: usize = 256;
/// Phrases inside phrases, such as `what is what is …`. Not in Tinycast: past this the query gets no
/// answer, because every trailing operator can double the work.
const MAX_NESTING: u8 = 6;

/// The answer to a typed query, or `None` when it isn't a calculation.
pub fn calculate(query: &str, settings: &Settings) -> Option<CalcResult> {
    let trimmed = trimmed(query)?;
    let canonical = settings.format.canonical(&trimmed.nfc().collect::<String>())?;
    let context = Context { rates: &settings.rates, region: settings.region.as_deref() };
    let result = context.evaluate(&canonical, 0)?;
    let format = &settings.format;
    Some(CalcResult {
        expression: format.localized_expression(&result.expression),
        answer: match result.answer {
            Answer::Value { display, copy_text } => Answer::Value {
                display: format.localized(&display),
                copy_text: format.localized(&copy_text),
            },
            error => error,
        },
        ..result
    })
}

fn trimmed(query: &str) -> Option<&str> {
    let query = query.trim();
    let query = query.strip_suffix('?').map_or(query, str::trim_end);
    (!query.is_empty() && query.chars().count() <= MAX_LENGTH).then_some(query)
}

fn conversion(amount: f64, symbol: &str, from: &str, to: &str, answer: Answer) -> CalcResult {
    CalcResult::new(&format!("{} {symbol}", display(amount)), answer).badges(from, to)
}

fn mismatch(query: &str, from: &str, to: &str) -> CalcResult {
    CalcResult::new(query, Answer::Error { message: format!("Cannot convert {from} to {to}.") })
}

#[derive(Clone, Copy)]
struct Context<'a> {
    rates: &'a Rates,
    region: Option<&'a str>,
}

impl Context<'_> {
    fn evaluate(&self, query: &str, depth: u8) -> Option<CalcResult> {
        let query = trimmed(query).filter(|_| depth <= MAX_NESTING)?;
        self.solve(query, depth)
            .or_else(|| if query.contains('(') { self.solve_brackets(query, depth) } else { None })
    }

    fn solve(&self, query: &str, depth: u8) -> Option<CalcResult> {
        if query.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        if let Some(answer) = phrases::asked(query).and_then(|asked| self.evaluate(asked, depth + 1)) {
            return Some(answer);
        }
        let typed = token::tokenize(&pace_in_minutes(query)).filter(|t| !t.is_empty())?;
        let tokens = &phrases::worded_conversion(&typed).unwrap_or(typed)[..];

        if let Some(share) = phrases::split(tokens, query, self.rates, self.region) {
            return Some(share);
        }
        if let Some(partial) = self.partial(tokens, query, depth) {
            return Some(partial);
        }
        // A lone literal reads as an app search, so no card, except a radix one ("0xff").
        if let [token] = tokens {
            return match token {
                Token::Int(value, base) => Some(
                    CalcResult::new(query, integer(&value.to_string())).badges(base.name(), "Decimal"),
                ),
                Token::Compact(value) => {
                    Some(CalcResult::new(query, Answer::number(*value, "")).badges("Expression", "Result"))
                }
                _ => None,
            };
        }
        if let Some(form) = base_conversion(tokens, query).or_else(|| phrases::number_form(tokens, query)) {
            return Some(form);
        }
        // Typed arithmetic first, so aliases such as `pounds` keep winning in longer expressions.
        if let Some(result) = quantity::evaluate(tokens, query, self.rates, self.region, false) {
            if !result.is_error() || !currency::is_pair(tokens) {
                return Some(result);
            }
        }
        match units::parse_conversion(tokens).or_else(|| units::parse_pair(tokens)) {
            Some(units::Conversion::Value { input, from, to, output }) => {
                let answer = Answer::measurement(output, &to);
                return Some(conversion(input, &from.symbol, &from.name, &to.name, answer));
            }
            Some(units::Conversion::Mismatch { from, to }) => {
                return Some(mismatch(query, from.category.label(), to.category.label()));
            }
            None => {}
        }
        // After units, so `10 pounds to kg` stays weight.
        match currency::parse_conversion(tokens) {
            Some(currency::Conversion::Pair { input, from, to }) => {
                let mut converter = currency::Converter::new(self.rates);
                let answer = converter.convert(input, &from, &to).map(|output| {
                    conversion(input, &from.code, &from.name, &to.name, Answer::money(output, &to.code))
                });
                return converter.result(answer, query);
            }
            Some(currency::Conversion::Mismatch { from, to }) => return Some(mismatch(query, from, to)),
            None => {}
        }
        if let Some(bare) = units::parse_bare(tokens) {
            let answer = if bare.feet_and_inches {
                Answer::text(&feet_and_inches(bare.output))
            } else {
                Answer::measurement(bare.output, &bare.to)
            };
            return Some(conversion(bare.input, &bare.from.symbol, &bare.from.name, &bare.to.name, answer));
        }
        [phrases::percent, phrases::rounding, phrases::spoken_math, phrases::statistics]
            .iter()
            .find_map(|solve| solve(tokens, query))
    }

    /// A trailing operator keeps the last complete prefix on the card while the user still types.
    fn partial(&self, tokens: &[Token], query: &str, depth: u8) -> Option<CalcResult> {
        let [prefix @ .., Token::Op(trailing)] = tokens else { return None };
        let sign = match trailing {
            Op::Multiply => "×",
            Op::Divide => "÷",
            Op::Add | Op::Subtract | Op::Power => trailing.text(),
            _ => return None,
        };
        let echo = format::expression(query);
        let number = |v| Some(CalcResult::new(&echo, Answer::number(v, "")).badges("Expression", "Result"));
        if let [token] = prefix {
            if let Some(value) = token.number() {
                return number(value);
            }
        }
        if prefix.is_empty() {
            return None;
        }
        let text = token_query(prefix);
        if let Some(quantity) = quantity::evaluate(prefix, &text, self.rates, self.region, true) {
            let expression = format!("{} {sign}", quantity.expression);
            return Some(quantity.echoing(expression));
        }
        // A conversion's echo drops its target, so echo the typed text; the badges name both.
        if let Some(complete) = self.evaluate(&text, depth + 1) {
            return Some(complete.echoing(echo));
        }
        number(parser::scalar(prefix)?)
    }

    /// Solves phrases inside brackets, `(20% off 50) + 3`, and reads `(2m)` as `2 m`.
    fn solve_brackets(&self, query: &str, depth: u8) -> Option<CalcResult> {
        let mut text = query.to_owned();
        let mut feeds = vec![];
        let mut from = 0;
        let mut changed = false;
        while let Some(close) = text[from..].find(')').map(|c| c + from) {
            from = close + 1;
            let Some(open) = text[..close].rfind('(') else { continue };
            let inner = &text[open + 1..close];
            if !is_phrase(inner) {
                continue;
            }
            let Some(result) = self.evaluate(inner, depth + 1) else { continue };
            let copy = match &result.answer {
                Answer::Value { copy_text, .. } if result.can_chain => copy_text.replace(',', ""),
                Answer::Error { .. } if !result.rate_feeds.is_empty() => {
                    return Some(result.echoing(query.to_owned()));
                }
                _ => continue,
            };
            feeds.extend(result.rate_feeds);
            let answer = match copy.strip_prefix('-') {
                Some(positive) => format!("(-({positive}))"),
                None => format!("({copy})"),
            };
            text.replace_range(open..=close, &answer);
            from = open + answer.len();
            changed = true;
        }
        let mut result = self
            .wrapped_quantity(&text)
            .or_else(|| if changed { self.solve(&text, depth + 1) } else { None })?;
        result.rate_feeds.extend(feeds);
        result.rate_feeds.sort_unstable();
        result.rate_feeds.dedup();
        Some(result.echoing(format::expression(query)))
    }

    fn wrapped_quantity(&self, text: &str) -> Option<CalcResult> {
        if !text.starts_with('(') || !text.ends_with(')') || !text.contains(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let tokens = token::tokenize(text)?;
        quantity::evaluate(&tokens, text, self.rates, self.region, true)
            .filter(|q| !q.is_error() || !q.rate_feeds.is_empty())
    }
}

/// Not a lone quantity (`2m`) nor a half-typed `2 +`.
fn is_phrase(inner: &str) -> bool {
    match token::tokenize(inner) {
        None => true,
        Some(tokens) => tokens.len() > 2 && !matches!(tokens.last(), Some(Token::Op(_))),
    }
}

/// `4:30 min/km` as `4.5 min/km`.
fn pace_in_minutes(query: &str) -> String {
    let rewrite = || {
        let colon = query.find(':')?;
        let (before, after) = (&query[..colon], &query[colon + 1..]);
        let minutes = &before[before.trim_end_matches(|c: char| c.is_ascii_digit()).len()..];
        let seconds = after.get(..2)?;
        let lead = &before[..before.len() - minutes.len()];
        let unit = after[2..].trim_start().strip_prefix("min")?;
        if !(1..=2).contains(&minutes.len()) || lead.ends_with(':') || !unit.trim_start().starts_with('/') {
            return None;
        }
        let seconds = seconds.bytes().all(|b| b.is_ascii_digit()).then(|| seconds.parse::<f64>().ok())??;
        let minutes = minutes.parse::<f64>().ok()?;
        (seconds < 60.0).then(|| format!("{lead}{}{}", copy_text(minutes + seconds / 60.0), &after[2..]))
    };
    rewrite().unwrap_or_else(|| query.to_owned())
}

fn token_query(tokens: &[Token]) -> String {
    let words: Vec<String> = tokens
        .iter()
        .map(|token| match token {
            Token::Number(value) | Token::Compact(value) => value.to_string(),
            // Keep the prefix so `0xff -` still reports a hex source, not a decimal one.
            Token::Int(value, base) => format!("{}{}", base.prefix(), to_radix(*value, base.radix())),
            Token::Ident(name) => name.clone(),
            Token::Op(op) => op.text().to_owned(),
            Token::Arrow => "->".to_owned(),
            Token::Comma => ",".to_owned(),
        })
        .collect();
    words.join(" ")
}

fn integer(digits: &str) -> Answer {
    Answer::Value { display: grouped(digits), copy_text: digits.to_owned() }
}

/// `255 to hex`, `2*128 to hex`, `10 in base 3`.
fn base_conversion(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let (value, radix) = match tokens {
        [value @ .., connector, base, Token::Number(radix)]
            if connector.is_connector() && base.is_word("base") && radix.fract() == 0.0 =>
        {
            (value, *radix as u32)
        }
        [value @ .., connector, Token::Ident(name)] if connector.is_connector() => {
            (value, Base::from_name(name)?.radix())
        }
        _ => return None,
    };
    if !(2..=36).contains(&radix) {
        return None;
    }
    let target = Base::from_radix(radix);
    let literal = query.split_whitespace().next().unwrap_or(query);
    let whole = |v: f64| (v.fract() == 0.0 && (0.0..=9_007_199_254_740_992.0).contains(&v)).then_some(v as u64);
    let (source, badge, text) = match value {
        [Token::Int(value, base)] => (*value, base.name(), literal.to_owned()),
        _ => {
            let source = whole(parser::scalar(value)?)?;
            let is_literal = matches!(value, [token] if token.number().is_some());
            let text = if is_literal { literal.to_owned() } else { grouped(&source.to_string()) };
            (source, "Decimal", text)
        }
    };
    let answer = match radix {
        10 => integer(&source.to_string()),
        _ => Answer::text(&format!("{}{}", target.map_or("", Base::prefix), to_radix(source, radix))),
    };
    let name = target.map_or_else(|| format!("Base {radix}"), |b| b.name().to_owned());
    Some(CalcResult::new(&text, answer).badges(badge, &name))
}
