//! Ported from Tinycast: CalculatorEngine/Phrases/{CalcPercent,CalcSpokenMath,CalcStatistics,
//! CalcSplit}.swift, Formatting/{CalcRounding,CalcNumberForm}.swift, Expressions/CalcQuestion.swift.
//! In every pattern `_` stands for an operand; see `token::operands`.

use super::currency::{self, Rates};
use super::format::{collapse, display};
use super::parser::{scalar, value, Kind, Value};
use super::token::{operands, tokenize, Op, Token};
use super::units::{self, Category};
use super::{math, quantity, Answer, CalcResult};

pub fn phrase(query: &str, answer: Answer, badge: &str) -> CalcResult {
    CalcResult::new(&collapse(query), answer).badges("Expression", badge)
}

fn mentions(tokens: &[Token], words: &[&str]) -> bool {
    tokens.iter().filter_map(Token::ident).any(|name| words.contains(&name))
}

pub fn grouped(tokens: &[Token]) -> Vec<Token> {
    [&[Token::Op(Op::Open)], tokens, &[Token::Op(Op::Close)]].concat()
}

/// `(a) op (b)` through the parser, so units survive or cancel exactly as typed.
pub fn combined(a: &[Token], op: Op, b: &[Token]) -> Vec<Token> {
    [grouped(a), vec![Token::Op(op)], grouped(b)].concat()
}

fn is_whole(value: f64) -> bool {
    value.fract() == 0.0
}

const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

// ---- Questions ----

/// What follows a leading `what is` or `calculate`.
pub fn asked(query: &str) -> Option<&str> {
    ["what is ", "what's ", "whats ", "how much is ", "calculate ", "compute ", "evaluate "]
        .iter()
        .find_map(|lead| {
            let start = query.get(..lead.len())?;
            start.eq_ignore_ascii_case(lead).then(|| query[lead.len()..].trim())
        })
        .filter(|rest| !rest.is_empty())
}

/// The `amount to unit` conversion a worded one asks for.
pub fn worded_conversion(tokens: &[Token]) -> Option<Vec<Token>> {
    let lead = tokens.first().and_then(Token::ident).filter(|_| tokens.len() >= 3);
    match lead {
        Some("convert") => {
            let rest: Vec<Token> =
                tokens[1..].iter().map(|t| if t.is_word("into") { Token::word("to") } else { t.clone() }).collect();
            (rest.iter().any(Token::is_connector) || currency::is_pair(&rest)).then_some(rest)
        }
        Some("how") => {
            if !matches!(tokens[1].ident(), Some("many" | "much")) {
                return None;
            }
            let rest: Vec<Token> = tokens[2..]
                .iter()
                .filter(|t| !matches!(t.ident(), Some("are" | "is")))
                .map(|t| if t.is_word("per") || *t == Token::Op(Op::Divide) { Token::word("in") } else { t.clone() })
                .collect();
            unit_in(&rest)
        }
        Some("exchange" | "rate") => exchange_rate(tokens),
        Some(_) => unit_in(tokens).or_else(|| asked_what(tokens)),
        None => asked_what(tokens),
    }
}

fn asked_what(tokens: &[Token]) -> Option<Vec<Token>> {
    ["_ is what in _", "_ is what as _", "_ is how many _", "_ is how much in _"].iter().find_map(|pattern| {
        let parts = operands(tokens, pattern)?;
        Some([parts[0], &[Token::word("to")], parts[1]].concat())
    })
}

/// `feet in a mile`, `cm in 5 inches`: the amount comes after the unit asked about.
fn unit_in(tokens: &[Token]) -> Option<Vec<Token>> {
    let [target, connector, source @ ..] = tokens else { return None };
    let name = target.ident()?;
    if !connector.is_word("in") || (units::get(name).is_none() && currency::get(name).is_none()) {
        return None;
    }
    let mut source = source.to_vec();
    if source.len() < 2 {
        return None;
    }
    match &source[0] {
        Token::Ident(name) if matches!(name.as_str(), "a" | "an" | "one") => source[0] = Token::Number(1.0),
        Token::Number(_) | Token::Compact(_) | Token::Op(Op::Open) => {}
        _ => return None,
    }
    source.extend([Token::word("to"), target.clone()]);
    Some(source)
}

fn exchange_rate(tokens: &[Token]) -> Option<Vec<Token>> {
    let rest = tokens.strip_prefix(&[Token::word("exchange")]).unwrap_or(tokens);
    let mut rest = rest.strip_prefix(&[Token::word("rate")])?;
    if matches!(rest.first()?.ident(), Some("for" | "from" | "of")) {
        rest = &rest[1..];
    }
    let [from, connector, to] = rest else { return None };
    let known = |token: &Token| token.ident().is_some_and(|n| currency::get(n).is_some());
    (known(from) && known(to) && connector.is_connector())
        .then(|| [&[Token::Number(1.0)], rest].concat())
}

// ---- Percentages ----

type Scale = fn(f64) -> f64;

/// Pattern, badge, which operand keeps its unit, and what the percentage makes of it.
const ADJUSTMENTS: &[(&str, &str, usize, Scale)] = &[
    ("_ % tip on _", "Tip", 1, |p| p / 100.0),
    ("_ % tip of _", "Tip", 1, |p| p / 100.0),
    ("_ % off _", "Discounted", 1, |p| 1.0 - p / 100.0),
    ("_ % off of _", "Discounted", 1, |p| 1.0 - p / 100.0),
    ("take _ % off _", "Discounted", 1, |p| 1.0 - p / 100.0),
    ("_ % of _", "Result", 1, |p| p / 100.0),
    ("_ % from _", "Result", 1, |p| p / 100.0),
    ("_ % on _", "Increased", 1, |p| 1.0 + p / 100.0),
    ("_ is _ % of what", "Total", 0, |p| 100.0 / p),
    ("_ is _ % off what", "Total", 0, |p| 1.0 / (1.0 - p / 100.0)),
    ("_ is _ % on what", "Total", 0, |p| 1.0 / (1.0 + p / 100.0)),
    ("_ % of what is _", "Total", 1, |p| 100.0 / p),
    ("_ % off what is _", "Total", 1, |p| 1.0 / (1.0 - p / 100.0)),
    ("_ % on what is _", "Total", 1, |p| 1.0 / (1.0 + p / 100.0)),
    // The tax already inside a price: `20% vat in 120` is 20.
    ("_ % tax in _", "Tax", 1, |p| p / (100.0 + p)),
    ("_ % vat in _", "Tax", 1, |p| p / (100.0 + p)),
    ("_ % gst in _", "Tax", 1, |p| p / (100.0 + p)),
    ("_ % increase from _", "Increased", 1, |p| 1.0 + p / 100.0),
    ("_ % decrease from _", "Decreased", 1, |p| 1.0 - p / 100.0),
    ("_ % increase on _", "Increased", 1, |p| 1.0 + p / 100.0),
    ("_ % decrease on _", "Decreased", 1, |p| 1.0 - p / 100.0),
    ("_ % increase of _", "Increased", 1, |p| 1.0 + p / 100.0),
    ("_ % decrease of _", "Decreased", 1, |p| 1.0 - p / 100.0),
];

type Share = fn(&[&[Token]]) -> Option<f64>;

const RATIOS: &[(&str, &str, Share)] = &[
    ("_ as % of _", "Percentage", |p| share(p[0], p[1])),
    ("_ as a % of _", "Percentage", |p| share(p[0], p[1])),
    ("_ is what % of _", "Percentage", |p| share(p[0], p[1])),
    ("_ is what % off _", "Percent Change", discount),
    ("_ is what % on _", "Percent Change", |p| Some(share(p[0], p[1])? - 100.0)),
    ("_ to _ is what %", "Percent Change", change),
    ("_ to _ as %", "Percent Change", change),
    ("what % is _ of _", "Percentage", |p| share(p[0], p[1])),
    ("_ is % of _", "Percentage", |p| share(p[0], p[1])),
    ("_ is what % _", "Percentage", |p| share(p[0], p[1])),
    ("_ as % _", "Percentage", |p| share(p[0], p[1])),
    ("_ is what % with _", "Percentage", |p| share(p[0], &combined(p[0], Op::Add, p[1]))),
    ("_ as % with _", "Percentage", |p| share(p[0], &combined(p[0], Op::Add, p[1]))),
    ("_ out of _", "Percentage", |p| share(p[0], p[1])),
    ("_ as discount off _", "Percent Change", discount),
    ("_ is what discount off _", "Percent Change", discount),
    ("% change from _ to _", "Percent Change", change),
    ("% increase from _ to _", "Percent Change", change),
    ("% decrease from _ to _", "Percent Change", change),
    ("what % change is _ to _", "Percent Change", change),
    ("_ as % after adding _", "Percent Change", growth),
    ("_ as % after _", "Percent Change", growth),
    ("_ is what % after adding _", "Percent Change", growth),
    ("_ is what % after _", "Percent Change", growth),
    ("_ as %", "Percentage", |p| Some(scalar(p[0])? * 100.0)),
    ("_ is what %", "Percentage", |p| Some(scalar(p[0])? * 100.0)),
];

/// Divided by the parser so compatible units cancel: `500 m as % of 2 km` is 25%.
fn share(part: &[Token], whole: &[Token]) -> Option<f64> {
    scalar(&combined(part, Op::Divide, whole)).map(|v| v * 100.0)
}

fn discount(parts: &[&[Token]]) -> Option<f64> {
    share(parts[0], parts[1]).map(|v| 100.0 - v)
}

fn change(parts: &[&[Token]]) -> Option<f64> {
    share(parts[1], parts[0]).map(|v| v - 100.0)
}

/// What adding a part grew by, given the total it reached: `15 as % after adding 3` is 25%.
fn growth(parts: &[&[Token]]) -> Option<f64> {
    share(parts[1], &combined(parts[0], Op::Subtract, parts[1]))
}

pub fn percent(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let tokens = without_comment(tokens);
    let amount = adjusted(&tokens).or_else(|| rule_of_three_amount(&tokens)).or_else(|| with_tax(&tokens));
    if let Some((value, badge)) = amount {
        return Some(phrase(query, Answer::quantity(&value), badge));
    }
    let percentage = RATIOS
        .iter()
        .find_map(|(pattern, badge, share)| {
            let value = share(&operands(&tokens, pattern)?).filter(|v| v.is_finite())?;
            Some((value, *badge))
        })
        .or_else(|| Some((rule_of_three_percentage(&tokens)?, "Percentage")));
    if let Some((value, badge)) = percentage {
        return Some(phrase(query, Answer::number(value, "%"), badge));
    }
    ratio(&tokens, query)
}

const TAXES: [&str; 3] = ["tax", "vat", "gst"];

/// Drops words that name a percentage without changing it: `20% discount off 100` is `20% off 100`.
fn without_comment(tokens: &[Token]) -> Vec<Token> {
    let mut tokens = tokens.to_vec();
    if let Some(sales) = tokens.iter().position(|t| t.is_word("sales")) {
        if tokens.get(sales + 1).is_some_and(|t| t.is_word("tax")) {
            tokens.remove(sales);
        }
    }
    let Some(index) = tokens.iter().position(|t| *t == Token::Op(Op::Percent)) else { return tokens };
    let (Some(name), Some(relation)) = (
        tokens.get(index + 1).and_then(Token::ident),
        tokens.get(index + 2).and_then(Token::ident).filter(|r| ["of", "on", "off", "in"].contains(r)),
    ) else {
        return tokens;
    };
    // Words with a meaning of their own: a tip is the tip alone.
    let kept = [
        "tip", "of", "on", "off", "is", "what", "with", "change", "increase", "decrease", "after",
    ];
    let has_meaning = kept.contains(&name) || units::get(name).is_some() || currency::get(name).is_some();
    if !has_meaning && !(TAXES.contains(&name) && relation == "in") {
        tokens.remove(index + 1);
    }
    tokens
}

fn with_tax(tokens: &[Token]) -> Option<(Value, &'static str)> {
    let [rest @ .., last] = tokens else { return None };
    if rest.len() < 3 || !TAXES.contains(&last.ident()?) || rest.last() != Some(&Token::Op(Op::Percent)) {
        return None;
    }
    Some((value(rest).filter(|v| !v.is_percent)?, "Total"))
}

fn adjusted(tokens: &[Token]) -> Option<(Value, &'static str)> {
    let (mut value, percentage, badge, scale) =
        ADJUSTMENTS.iter().find_map(|(pattern, badge, amount, scale)| {
            let parts = operands(tokens, pattern)?;
            let value = value(parts[*amount]).filter(|v| !v.is_percent)?;
            Some((value, scalar(parts[1 - amount])?, *badge, scale))
        })?;
    value.amount *= scale(percentage);
    value.amount.is_finite().then_some((value, badge))
}

fn rule_of_three_words(tokens: &[Token]) -> Vec<Token> {
    let rest = tokens.strip_prefix(&[Token::word("if")]).unwrap_or(tokens);
    rest.iter().filter(|t| **t != Token::Comma).cloned().collect()
}

/// The known amount, its percentage, and what is asked.
fn rule_of_three_parts<'a>(words: &'a [Token], ask: &str) -> Option<[&'a [Token]; 3]> {
    if let Some(parts) = operands(words, &format!("_ is _ % {ask}")) {
        return Some([parts[0], parts[1], parts[2]]);
    }
    operands(words, &format!("_ % is _ {ask}")).map(|parts| [parts[1], parts[0], parts[2]])
}

fn rule_of_three_amount(tokens: &[Token]) -> Option<(Value, &'static str)> {
    let words = rule_of_three_words(tokens);
    let [known, given, asked] = rule_of_three_parts(&words, "what is _ %")?;
    let mut value = value(known).filter(|v| !v.is_percent)?;
    let given = scalar(given).filter(|g| *g != 0.0)?;
    value.amount *= scalar(asked)? / given;
    value.amount.is_finite().then_some((value, "Proportion"))
}

fn rule_of_three_percentage(tokens: &[Token]) -> Option<f64> {
    let words = rule_of_three_words(tokens);
    let [known, given, asked] = rule_of_three_parts(&words, "what is _")?;
    Some(share(asked, known)? / 100.0 * scalar(given)?).filter(|v| v.is_finite())
}

/// Whole numbers only, so the reduced pair stays exact.
fn ratio(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let rest = tokens.strip_prefix(&[Token::word("ratio"), Token::word("of")])?;
    let to = rest.iter().position(|t| t.is_word("to"))?;
    let (a, b) = (scalar(&rest[..to])?, scalar(&rest[to + 1..])?);
    if !is_whole(a) || !is_whole(b) || a.abs() > 1e15 || b.abs() > 1e15 {
        return None;
    }
    let (mut divisor, mut rest) = (a.abs(), b.abs());
    while rest > 0.0 {
        (divisor, rest) = (rest, divisor % rest);
    }
    if divisor == 0.0 {
        return None;
    }
    let text = format!("{} : {}", display(a / divisor), display(b / divisor));
    Some(phrase(query, Answer::text(&text), "Ratio").unchained())
}

// ---- Rounding and fractions ----

#[derive(Clone, Copy, PartialEq)]
enum Rule {
    Up,
    Down,
    Nearest,
}

impl Rule {
    fn apply(self, value: f64) -> f64 {
        match self {
            Rule::Up => value.ceil(),
            Rule::Down => value.floor(),
            Rule::Nearest => value.round(),
        }
    }
}

enum Precision {
    Step(f64),
    Decimals(i32),
}

pub fn rounding(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let words = [
        "round", "rounded", "nearest", "dp", "decimal", "decimals", "digit", "digits", "places", "fraction",
        "frac", "improper", "mixed",
    ];
    if !mentions(tokens, &words) {
        return None;
    }
    fraction(tokens, query).or_else(|| rounded(tokens, query))
}

fn direction(rest: &mut &[Token]) -> Option<Rule> {
    let rule = match rest.first()?.ident()? {
        "up" => Rule::Up,
        "down" => Rule::Down,
        _ => return None,
    };
    *rest = &rest[1..];
    Some(rule)
}

fn rounded(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let mut rest = tokens;
    let mut rule = None;
    let leads = rest.first()?.is_word("round");
    if leads {
        rest = &rest[1..];
        rule = direction(&mut rest);
    }
    let stops: &[&str] = if leads { &["rounded", "to", "up", "down"] } else { &["rounded", "to"] };
    let end = rest.iter().position(|t| t.ident().is_some_and(|n| stops.contains(&n)))?;
    let mut amount = value(&rest[..end]).filter(|v| !v.is_percent)?;
    rest = &rest[end..];
    let named = rest[0].is_word("rounded");
    if named || (leads && !rest[0].is_word("to")) {
        if rule.is_some() {
            return None;
        }
        if named {
            rest = &rest[1..];
        }
        rule = direction(&mut rest);
    }
    let precision = match rest {
        [] if rule.is_some() || named => Precision::Step(1.0),
        [to, target @ ..] if to.is_word("to") => precision(target, &mut rule)?,
        _ => return None,
    };
    let rule = rule.unwrap_or(Rule::Nearest);
    amount.amount = match precision {
        Precision::Step(step) => rule.apply(amount.amount / step) * step,
        Precision::Decimals(places) => {
            let scale = 10f64.powi(places);
            rule.apply(amount.amount * scale) / scale
        }
    };
    amount.amount.is_finite().then(|| phrase(query, Answer::quantity(&amount), "Rounded"))
}

/// `nearest 5`, `next 10`, `nearest 8th`, `2 dp`; a bare `10` is a step only after `up` or `down`.
fn precision(tokens: &[Token], rule: &mut Option<Rule>) -> Option<Precision> {
    let step = |tokens: &[Token]| scalar(tokens).filter(|s| *s > 0.0).map(Precision::Step);
    let target = tokens.strip_prefix(&[Token::word("the")]).unwrap_or(tokens);
    let implied = match target.first()?.ident() {
        Some("nearest") => None,
        Some("next") => Some(Rule::Up),
        Some("last") => Some(Rule::Down),
        _ => {
            if let Some(step) = step(target).filter(|_| rule.is_some()) {
                return Some(step);
            }
            let places = target[0].number().filter(|p| is_whole(*p) && (0.0..=15.0).contains(p))?;
            let words: Option<Vec<&str>> = target[1..].iter().map(Token::ident).collect();
            let is_places = matches!(
                words?.as_slice(),
                ["dp" | "digit" | "digits" | "decimal" | "decimals" | "places"]
                    | ["decimal", "places" | "place" | "point" | "points"]
            );
            return is_places.then_some(Precision::Decimals(places as i32));
        }
    };
    if let Some(implied) = implied {
        if rule.is_some_and(|r| r != implied) {
            return None;
        }
        *rule = Some(implied);
    }
    match &target[1..] {
        [Token::Ident(name)] => {
            let named = match name.as_str() {
                "ten" => 10.0,
                "hundred" => 100.0,
                "thousand" => 1e3,
                "million" => 1e6,
                "half" => 0.5,
                "third" => 1.0 / 3.0,
                "quarter" => 0.25,
                "tenth" => 0.1,
                "hundredth" => 0.01,
                "thousandth" => 0.001,
                _ => return step(&target[1..]),
            };
            Some(Precision::Step(named))
        }
        [Token::Number(denominator) | Token::Compact(denominator), Token::Ident(suffix)]
            if *denominator >= 2.0 && ["st", "nd", "rd", "th"].contains(&suffix.as_str()) =>
        {
            Some(Precision::Step(1.0 / denominator))
        }
        other => step(other),
    }
}

fn fraction(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let mixed = mentions(tokens, &["mixed"]);
    let targets: &[&str] = if mixed {
        &["mixed", "mixed number", "a mixed number", "mixed fraction", "a mixed fraction"]
    } else {
        &["fraction", "a fraction", "frac", "improper", "improper fraction", "an improper fraction"]
    };
    let parts = ["as", "to", "in"]
        .iter()
        .flat_map(|connector| targets.iter().map(move |target| format!("_ {connector} {target}")))
        .find_map(|pattern| operands(tokens, &pattern))?;
    let value = scalar(parts[0])?;
    let (numerator, denominator) = simplest_fraction(value.abs())?;
    let sign = if value < 0.0 && numerator > 0 { "-" } else { "" };
    let text = if denominator == 1 {
        format!("{sign}{numerator}")
    } else if mixed && numerator > denominator {
        format!("{sign}{} {}/{denominator}", numerator / denominator, numerator % denominator)
    } else {
        format!("{sign}{numerator}/{denominator}")
    };
    Some(phrase(query, Answer::text(&text), "Fraction"))
}

/// The continued-fraction convergent within a billionth, kept to readable denominators.
fn simplest_fraction(target: f64) -> Option<(u64, u64)> {
    if target >= 1e9 || target.is_nan() {
        return None;
    }
    let (mut last_top, mut top, mut last_bottom, mut bottom) = (0.0, 1.0, 1.0, 0.0);
    let mut rest = target;
    for _ in 0..32 {
        let whole = rest.floor();
        (last_top, top) = (top, whole * top + last_top);
        (last_bottom, bottom) = (bottom, whole * bottom + last_bottom);
        if bottom > 10_000.0 {
            return None;
        }
        if (top / bottom - target).abs() <= 1e-9 * target.max(1.0) {
            return Some((top as u64, bottom as u64));
        }
        rest = 1.0 / (rest - whole);
        if !rest.is_finite() {
            return None;
        }
    }
    None
}

// ---- Other notations ----

/// `1234567 to sci`, `51.4772° to dms`, `5400 s to hms`.
pub fn number_form(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let forms = [
        ("scientific notation", "sci"), ("sci not", "sci"), ("scientific", "sci"), ("sci", "sci"),
        ("dms", "dms"), ("hms", "hms"), ("laptime", "lap"), ("lap time", "lap"), ("multiplier", "multiplier"),
        ("multiple", "multiplier"), ("plain number", "plain"), ("number", "plain"), ("num", "plain"),
    ];
    let last = tokens.last()?.ident()?;
    let (value, form) = forms.iter().filter(|(words, _)| words.ends_with(last)).find_map(|(words, form)| {
        let words: Vec<Token> = words.split(' ').map(Token::word).collect();
        let (connector, amount) = tokens.strip_suffix(&words[..])?.split_last()?;
        Some((value(amount).filter(|_| connector.is_connector())?, *form))
    })?;
    let seconds = match &value.kind {
        Kind::Unit(unit) if unit.category == Category::Time => Some(value.amount * unit.factor),
        _ => None,
    };
    let text = |text: String, badge| Some(phrase(query, Answer::text(&text), badge));
    match form {
        "dms" => {
            let degrees = match &value.kind {
                Kind::Scalar => value.effective(),
                Kind::Unit(unit) if unit.category == Category::Angle => {
                    value.amount * unit.factor / units::get("deg")?.factor
                }
                _ => return None,
            };
            text(sexagesimal(degrees, ["° ", "′ ", "″"]), "Degrees, Minutes, Seconds").map(CalcResult::unchained)
        }
        "hms" => text(sexagesimal(seconds? / 3600.0, ["h ", "m ", "s"]), "Hours, Minutes, Seconds")
            .map(CalcResult::unchained),
        "lap" => text(lap_time(seconds.filter(|s| *s >= 0.0)?), "Lap Time").map(CalcResult::unchained),
        _ if !value.is_scalar() => None,
        "sci" => text(scientific(value.effective()), "Scientific"),
        "multiplier" => multiplier_card(value.effective(), query),
        _ => Some(phrase(query, Answer::number(value.effective(), ""), "Result")),
    }
}

/// `1.234567e6`: up to ten significant digits, which the tokenizer reads back as the same number.
fn scientific(value: f64) -> String {
    let text = format!("{:.9e}", value + 0.0);
    match text.split_once('e') {
        Some((mantissa, exponent)) => {
            format!("{}e{exponent}", mantissa.trim_end_matches('0').trim_end_matches('.'))
        }
        None => text,
    }
}

fn lap_time(seconds: f64) -> String {
    let milliseconds = (seconds * 1000.0).round();
    let whole = (milliseconds / 1000.0) as u64;
    let text = format!("{:02}:{:02}:{:02}", whole / 3600, whole / 60 % 60, whole % 60);
    let fraction = milliseconds % 1000.0;
    if fraction == 0.0 {
        return text;
    }
    format!("{text}.{}", format!("{fraction:03.0}").trim_end_matches('0'))
}

/// A whole unit, then sixtieths and their sixtieths, the last kept to two decimals.
fn sexagesimal(value: f64, marks: [&str; 3]) -> String {
    let hundredths = (value.abs() * 360_000.0).round();
    let whole = (hundredths / 360_000.0).floor();
    let minutes = ((hundredths - whole * 360_000.0) / 6_000.0).floor();
    let seconds = (hundredths - whole * 360_000.0 - minutes * 6_000.0) / 100.0;
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{}{}{minutes}{}{}{}", display(whole), marks[0], marks[1], display(seconds), marks[2])
}

// ---- Math asked in words ----

pub fn spoken_math(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let words = [
        "remainder", "prime", "clamp", "root", "to", "choose", "combination", "combinations", "permutation",
        "permutations", "logarithm", "log", "what", "multiplier",
    ];
    if !mentions(tokens, &words) {
        return None;
    }
    [remainder, prime, clamp, root, proportion, combinatorics, logarithm, multiplier]
        .iter()
        .find_map(|solve| solve(tokens, query))
}

fn first_match<'a>(tokens: &'a [Token], patterns: &[&str]) -> Option<Vec<&'a [Token]>> {
    patterns.iter().find_map(|pattern| operands(tokens, pattern))
}

fn remainder(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = operands(tokens, "remainder of _ / _")?;
    let result = scalar(parts[0])? % scalar(parts[1])?;
    result.is_finite().then(|| phrase(query, Answer::number(result, ""), "Remainder"))
}

fn prime(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = first_match(tokens, &["is _ a prime number", "is _ a prime", "is _ prime", "is prime _"])?;
    let value = scalar(parts[0]).filter(|v| is_whole(*v) && (0.0..=MAX_EXACT).contains(v))?;
    let answer = Answer::text(if is_prime(value as u64) { "true" } else { "false" });
    Some(phrase(query, answer, "Prime Number").unchained())
}

/// Miller-Rabin with the bases that are deterministic for every 64-bit integer.
fn is_prime(n: u64) -> bool {
    let bases = [2u64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37];
    if n < 2 {
        return false;
    }
    if let Some(base) = bases.iter().find(|b| n.is_multiple_of(**b)) {
        return n == *base;
    }
    let times = |a: u64, b: u64| (u128::from(a) * u128::from(b) % u128::from(n)) as u64;
    let power = |mut base: u64, mut exponent: u64| {
        let mut result = 1;
        while exponent > 0 {
            if exponent & 1 == 1 {
                result = times(result, base);
            }
            base = times(base, base);
            exponent >>= 1;
        }
        result
    };
    let twos = (n - 1).trailing_zeros();
    bases.iter().all(|base| {
        let mut x = power(base % n, (n - 1) >> twos);
        if x == 1 || x == n - 1 {
            return true;
        }
        (1..twos).any(|_| {
            x = times(x, x);
            x == n - 1
        })
    })
}

fn clamp(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let rest = tokens.strip_prefix(&[Token::word("clamp")])?;
    let numbers: Vec<&[Token]> = rest.chunks(1).filter(|t| t[0].number().is_some()).collect();
    let parts = first_match(tokens, &["clamp _ between _ and _", "clamp _ from _ to _"])
        .or_else(|| (rest.len() == 3 && numbers.len() == 3).then_some(numbers))?;
    let [amount, low, high] = parts[..] else { return None };
    value(&combined(high, Op::Subtract, low)).filter(|span| span.amount >= 0.0)?;
    let call = |name: &str, a: &[Token], b: &[Token]| {
        [&[Token::word(name), Token::Op(Op::Open)], a, &[Token::Comma], b, &[Token::Op(Op::Close)]].concat()
    };
    let clamped = value(&call("max", low, &call("min", amount, high)))?;
    Some(phrase(query, Answer::quantity(&clamped), "Clamped"))
}

/// `5 root of 100` is the fifth root; the parser already reads the `root 5 of 100` order.
fn root(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = operands(tokens, "_ root of _")?;
    let degree = scalar(parts[0]).filter(|d| *d >= 2.0 && is_whole(*d))?;
    let result = math::evaluate("root", &[scalar(parts[1])?, degree])?;
    Some(phrase(query, Answer::number(result, ""), "Root"))
}

/// `a : b = x : d` solved for the missing term, units and all.
fn proportion(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let third = ["_ is to _ as what is to _", "_ to _ as what to _", "_ to _ is what to _"];
    let fourth = ["_ is to _ as _ is to what", "_ to _ as _ to what", "_ to _ is _ to what"];
    let product = if let Some(p) = first_match(tokens, &third) {
        combined(&combined(p[0], Op::Multiply, p[2]), Op::Divide, p[1])
    } else {
        let p = first_match(tokens, &fourth)?;
        combined(&combined(p[1], Op::Multiply, p[2]), Op::Divide, p[0])
    };
    Some(phrase(query, Answer::quantity(&value(&product)?), "Proportion"))
}

fn combinatorics(tokens: &[Token], query: &str) -> Option<CalcResult> {
    // Pattern, whether it counts combinations, and whether it names `k` before `n`.
    let shapes = [
        ("_ combinations of _", true, true),
        ("_ combination of _", true, true),
        ("_ permutations of _", false, true),
        ("_ permutation of _", false, true),
        ("_ choose _", true, false),
        ("_ combination _", true, false),
        ("_ permutation _", false, false),
    ];
    let (parts, combination, count_first) =
        shapes.iter().find_map(|(pattern, c, k)| Some((operands(tokens, pattern)?, *c, *k)))?;
    let (first, second) = (scalar(parts[0])?, scalar(parts[1])?);
    let (n, k) = if count_first { (second, first) } else { (first, second) };
    let count = arrangements(n, k, combination)?;
    let badge = if combination { "Combinations" } else { "Permutations" };
    Some(phrase(query, Answer::number(count, ""), badge))
}

/// By running product, so neither ever forms a factorial larger than its answer.
fn arrangements(n: f64, k: f64, combination: bool) -> Option<f64> {
    if !is_whole(n) || !is_whole(k) || k < 0.0 || n < k || n > 1e15 {
        return None;
    }
    let steps = if combination { k.min(n - k) } else { k };
    // Not in Tinycast: `1e15 choose 5e14` would otherwise multiply for a very long time.
    let (mut result, mut step) = (1.0, 0.0);
    while step < steps {
        if step > 100_000.0 {
            return None;
        }
        result *= n - step;
        if combination {
            result /= step + 1.0;
        }
        if !result.is_finite() {
            return None;
        }
        step += 1.0;
    }
    Some(if combination { result.round() } else { result })
}

fn logarithm(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let value_first = [
        "logarithm _ base _", "logarithm of _ to base _", "logarithm of _ with base _", "_ is _ ^ what",
        "_ is _ to what power",
    ];
    let base_first = [
        "logarithm base _ of _", "log base _ of _", "logarithm _ of _", "_ to what power is _",
        "_ to what ^ is _", "_ with what power is _", "_ with what ^ is _",
    ];
    let value_first = value_first.iter().filter_map(|p| operands(tokens, p)).map(|p| (p[0], p[1]));
    let base_first = base_first.iter().filter_map(|p| operands(tokens, p)).map(|p| (p[1], p[0]));
    let result = value_first
        .chain(base_first)
        .find_map(|(value, base)| math::evaluate("log", &[scalar(value)?, scalar(base)?]))?;
    Some(phrase(query, Answer::number(result, ""), "Logarithm"))
}

fn multiplier(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let ratio = |a: &[Token], b: &[Token]| scalar(&combined(a, Op::Divide, b));
    let result = ["as multiplier", "as a multiplier", "is what multiplier"].iter().find_map(|lead| {
        let of = |relation: &str| {
            let parts = operands(tokens, &format!("_ {lead} {relation} _"))?;
            ratio(parts[0], parts[1])
        };
        of("of")
            .or_else(|| of("on").map(|r| r - 1.0))
            .or_else(|| of("off").map(|r| 1.0 - r))
            .or_else(|| operands(tokens, &format!("_ to _ {lead}")).and_then(|p| ratio(p[1], p[0])))
    })?;
    multiplier_card(result, query)
}

fn multiplier_card(value: f64, query: &str) -> Option<CalcResult> {
    value.is_finite().then(|| phrase(query, Answer::number(value, "x"), "Multiplier").unchained())
}

// ---- Lists ----

const STATISTICS: &[(&str, &str, &str)] = &[
    ("average of", "average", "Average"),
    ("avg of", "average", "Average"),
    ("mean of", "average", "Average"),
    ("midpoint between", "average", "Average"),
    ("midpoint of", "average", "Average"),
    ("halfway between", "average", "Average"),
    ("sum of", "sum", "Sum"),
    ("total of", "sum", "Sum"),
    ("min of", "min", "Minimum"),
    ("smaller of", "min", "Minimum"),
    ("lesser of", "min", "Minimum"),
    ("max of", "max", "Maximum"),
    ("larger of", "max", "Maximum"),
    ("greater of", "max", "Maximum"),
    ("median of", "median", "Median"),
    ("count of", "count", "Count"),
    ("standard deviation of", "stddev", "Standard Deviation"),
    ("std dev of", "stddev", "Standard Deviation"),
    ("stddev of", "stddev", "Standard Deviation"),
    ("gcd of", "gcd", "Result"),
    ("gcf of", "gcd", "Result"),
    ("greatest common divisor of", "gcd", "Result"),
    ("greatest common factor of", "gcd", "Result"),
    ("lcm of", "lcm", "Result"),
    ("lowest common multiple of", "lcm", "Result"),
    ("least common multiple of", "lcm", "Result"),
];

/// `average of 10, 20 and 30`, `median of 3 km, 1 km, 2 km`.
pub fn statistics(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let (list, function, badge) = STATISTICS.iter().find_map(|(head, function, badge)| {
        let head: Vec<Token> = head.split(' ').map(Token::word).collect();
        Some((tokens.strip_prefix(&head[..])?, *function, *badge))
    })?;
    // Lowered to the function call, so a list keeps units exactly as `sum(…)` does. Split on
    // top-level commas and `and`, so `sum of 2*3, 4` stays two operands.
    let mut call = vec![Token::word(function), Token::Op(Op::Open)];
    let (mut depth, mut separators, mut item) = (0, 0, 0);
    for token in list {
        depth += match token {
            Token::Op(Op::Open) => 1,
            Token::Op(Op::Close) => -1,
            _ => 0,
        };
        if depth == 0 && (*token == Token::Comma || token.is_word("and")) {
            if item == 0 {
                return None;
            }
            (separators, item) = (separators + 1, 0);
            call.push(Token::Comma);
        } else {
            item += 1;
            call.push(token.clone());
        }
    }
    if separators == 0 || item == 0 {
        return None;
    }
    call.push(Token::Op(Op::Close));
    Some(phrase(query, Answer::quantity(&value(&call)?), badge))
}

// ---- Shared amounts ----

const HEADCOUNTS: [&str; 8] = ["people", "persons", "person", "ways", "way", "guests", "friends", "diners"];

/// `85 + 20% split 3`, `split $120 between 4`, `120 / 4 people`.
pub fn split(tokens: &[Token], query: &str, rates: &Rates, region: Option<&str>) -> Option<CalcResult> {
    if !mentions(tokens, &["split", "between", "among"]) && !mentions(tokens, &HEADCOUNTS) {
        return None;
    }
    let (amount, count) = parse_split(query)?;
    let count = f64::from(count);
    let tokens = tokenize(&amount)?;
    let card = |answer, source: &str| CalcResult::new(&collapse(query), answer).badges(source, "Per Person");
    if let Some((mut share, _)) = adjusted(&without_comment(&tokens)) {
        share.amount /= count;
        return Some(card(Answer::quantity(&share), "Expression"));
    }
    // Divides before rounding and before any `to`, so `$1 / 6 split 2` matches `$1 / 6 / 2`.
    let end = quantity::conversion_target(&tokens, 0, tokens.len()).map_or(tokens.len(), |t| t.0);
    let divided = [&combined(&tokens[..end], Op::Divide, &[Token::Number(count)]), &tokens[end..]].concat();
    let each = quantity::evaluate(&divided, &amount, rates, region, true)?;
    if !each.can_chain || (each.is_error() && each.rate_feeds.is_empty()) {
        return None;
    }
    let source = each.source_badge.clone().unwrap_or_default();
    Some(CalcResult { rate_feeds: each.rate_feeds, ..card(each.answer, &source) })
}

fn parse_split(query: &str) -> Option<(String, u32)> {
    let words: Vec<&str> = query.split_whitespace().collect();
    let lower: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    if words.len() < 3 || query.chars().count() > 128 {
        return None;
    }
    let is_joiner = |w: &String| ["between", "among", "by", "into", "in"].contains(&w.as_str());
    let phrase = |amount: &[&str], tail: &[String]| {
        let tail = match tail {
            [rest @ .., last] if HEADCOUNTS.contains(&last.as_str()) => rest,
            tail => tail,
        };
        let [count] = tail else { return None };
        let count = count.parse().ok().filter(|c| (1..=10_000).contains(c))?;
        (!amount.is_empty()).then(|| (amount.join(" "), count))
    };
    if lower[0] == "split" {
        if let Some(joiner) = lower[2..].iter().position(is_joiner) {
            return phrase(&words[1..joiner + 2], &lower[joiner + 3..]);
        }
    }
    let is_marker = |w: &String| ["split", "between", "among"].contains(&w.as_str());
    if let Some(marker) = lower[1..].iter().position(is_marker) {
        let tail = &lower[marker + 2..];
        return phrase(&words[..=marker], if tail.first().is_some_and(is_joiner) { &tail[1..] } else { tail });
    }
    // `120 / 4 people`: the divide is already there, so only the trailing noun is dropped.
    let [.., slash, count, noun] = &lower[..] else { return None };
    if !HEADCOUNTS.contains(&noun.as_str()) || !["/", "÷"].contains(&slash.as_str()) {
        return None;
    }
    phrase(&words[..words.len() - 3], std::slice::from_ref(count))
}
