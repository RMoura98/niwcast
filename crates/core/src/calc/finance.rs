//! Ported from Tinycast: CalculatorEngine/Phrases/{CalcFinance,CalcGrowth,CalcRatePhrases}.swift.

use super::format::timespan;
use super::parser::{scalar, value, Kind, Value};
use super::phrases::{combined, grouped, phrase};
use super::token::{operands, Op, Token};
use super::units::{self, Category, UnitRef};
use super::{Answer, CalcResult};

const PERCENT: Token = Token::Op(Op::Percent);

fn quantity(query: &str, value: &Value, badge: &str) -> Option<CalcResult> {
    value.amount.is_finite().then(|| phrase(query, Answer::quantity(value), badge))
}

fn percentage(query: &str, value: f64, badge: &str) -> Option<CalcResult> {
    value.is_finite().then(|| phrase(query, Answer::number(value, "%"), badge))
}

/// `(a) / (b)` through the typed parser, so `5 years` over `year` cancels to 5.
fn ratio(a: &[Token], b: &[Token]) -> Option<f64> {
    scalar(&combined(a, Op::Divide, b))
}

/// `tokens` with every one of `from` replaced by the word `to`.
fn reworded(tokens: &[Token], from: &[&str], to: &str) -> Vec<Token> {
    let is = |t: &Token| from.iter().any(|word| t.is_word(word));
    tokens.iter().map(|t| if is(t) { Token::word(to) } else { t.clone() }).collect()
}

fn without_lead<'a>(tokens: &'a [Token], words: &str) -> Option<&'a [Token]> {
    let words: Vec<Token> = words.split(' ').map(Token::word).collect();
    tokens.strip_prefix(&words[..])
}

fn duration(tokens: &[Token]) -> Option<(f64, UnitRef)> {
    let value = value(tokens)?;
    match value.kind {
        Kind::Unit(unit) if unit.category == Category::Time => Some((value.amount, unit)),
        _ => None,
    }
}

fn years(tokens: &[Token]) -> Option<f64> {
    let (amount, unit) = duration(tokens)?;
    Some(amount * unit.factor / units::get("yr")?.factor)
}

// ---- Interest, loans and returns ----

/// Compound growth, loans and returns, such as `$1,000 after 3 years at 7%`.
pub fn finance(tokens: &[Token], query: &str) -> Option<CalcResult> {
    if let Some(investment) = investment_return(tokens, query) {
        return Some(investment);
    }
    if !tokens.iter().any(|t| t.is_word("at")) || !tokens.contains(&PERCENT) {
        return None;
    }
    investment_required(tokens, query).or_else(|| terms_answer(tokens, query))
}

#[derive(Clone, Copy)]
enum Question {
    FutureValue,
    Interest,
    PresentValue,
    /// Months each payment covers, or `None` for the whole term.
    Payment(Option<f64>),
    LoanInterest(Option<f64>),
}

fn terms_answer(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let (question, rest) = question(tokens);
    let (periods, rest) = compounding(rest);
    let (mut answer, years, rate) = terms(rest)?;
    let growth = (1.0 + rate / periods).powf(periods * years);
    let badge = match question {
        Question::FutureValue => {
            answer.amount *= growth;
            "Future Value"
        }
        Question::Interest => {
            answer.amount *= growth - 1.0;
            "Interest"
        }
        Question::PresentValue => {
            answer.amount /= growth;
            "Present Value"
        }
        Question::Payment(covered) | Question::LoanInterest(covered) => {
            let months = years * 12.0;
            let rate = rate / 12.0;
            let monthly = if rate == 0.0 { 1.0 / months } else { rate / (1.0 - (1.0 + rate).powf(-months)) };
            let covers = covered.unwrap_or(months);
            let is_interest = matches!(question, Question::LoanInterest(_));
            // Interest is what the payments add over the principal, spread like the payments are.
            answer.amount *= if is_interest { (monthly * months - 1.0) * covers / months } else { monthly * covers };
            match (is_interest, covered) {
                (false, None) => "Total Payment",
                (false, Some(1.0)) => "Monthly Payment",
                (false, Some(_)) => "Annual Payment",
                (true, None) => "Total Interest",
                (true, Some(1.0)) => "Monthly Interest",
                (true, Some(_)) => "Annual Interest",
            }
        }
    };
    quantity(query, &answer, badge)
}

fn question(tokens: &[Token]) -> (Question, &[Token]) {
    for (lead, question) in [
        ("interest on", Question::Interest),
        ("present value of", Question::PresentValue),
        ("interest repayment on", Question::LoanInterest(None)),
    ] {
        if let Some(rest) = without_lead(tokens, lead) {
            return (question, rest);
        }
    }
    let covered = match tokens.first().and_then(Token::ident) {
        Some("monthly") => Some(1.0),
        Some("annual" | "yearly") => Some(12.0),
        Some("total") => None,
        _ => return (Question::FutureValue, tokens),
    };
    let rest = &tokens[1..];
    for noun in ["payment", "payments", "repayment", "repayments"] {
        if let Some(rest) = without_lead(rest, &format!("{noun} on")) {
            return (Question::Payment(covered), rest);
        }
    }
    without_lead(rest, "interest on")
        .or_else(|| without_lead(rest, "interest repayment on"))
        .map_or((Question::FutureValue, tokens), |rest| (Question::LoanInterest(covered), rest))
}

fn periods_per_year(word: &str) -> Option<f64> {
    Some(match word {
        "daily" => 365.0,
        "weekly" => 52.0,
        "monthly" => 12.0,
        "quarterly" => 4.0,
        "yearly" | "annually" | "annual" | "annualized" => 1.0,
        _ => return None,
    })
}

/// A trailing `compounding monthly` sets how often interest is added; yearly otherwise.
fn compounding(tokens: &[Token]) -> (f64, &[Token]) {
    if let [rest @ .., Token::Ident(verb), Token::Ident(name)] = tokens {
        if matches!(verb.as_str(), "compounding" | "compounded") && !rest.is_empty() {
            if let Some(periods) = periods_per_year(name) {
                return (periods, rest);
            }
        }
    }
    (1.0, tokens)
}

/// The amount, years and yearly rate. The last two come in either order: `for 3 years at 7%` or
/// `at 7% for 3 years`.
fn terms(tokens: &[Token]) -> Option<(Value, f64, f64)> {
    let tokens = reworded(tokens, &["after", "over"], "for");
    let (principal, term, rate) = match operands(&tokens, "_ for _ at _ %") {
        Some(parts) => (parts[0], parts[1], parts[2]),
        None => {
            let parts = operands(&tokens, "_ at _ % for _")?;
            (parts[0], parts[2], parts[1])
        }
    };
    let amount = value(principal).filter(|v| !v.is_percent)?;
    let years = years(term).filter(|y| *y > 0.0 && *y <= 1000.0)?;
    Some((amount, years, scalar(rate)? / 100.0))
}

fn investment_return(tokens: &[Token], query: &str) -> Option<CalcResult> {
    if !tokens.iter().any(|t| t.is_word("invested") || t.is_word("grew")) {
        return None;
    }
    let (as_a, as_) = ([Token::word("as"), Token::word("a"), PERCENT], [Token::word("as"), PERCENT]);
    let tokens = tokens.strip_suffix(&as_a).or_else(|| tokens.strip_suffix(&as_)).unwrap_or(tokens);
    if let Some(gain) = operands(tokens, "_ invested _ returned").and_then(|p| ratio(p[1], p[0])) {
        return percentage(query, (gain - 1.0) * 100.0, "Return");
    }
    let periods = tokens.first()?.ident().filter(|w| *w != "annually").and_then(periods_per_year)?;
    let rest = reworded(without_lead(&tokens[1..], "return on")?, &["over"], "after");
    let parts = operands(&rest, "_ invested _ returned after _")
        .or_else(|| operands(&rest, "_ that grew to _ after _"))?;
    let gain = ratio(parts[1], parts[0]).filter(|g| *g > 0.0)?;
    let years = years(parts[2]).filter(|y| *y > 0.0)?;
    percentage(query, (gain.powf(1.0 / (years * periods)) - 1.0) * 100.0, "Return")
}

/// `investment required for $50,000/year at 4%`: the capital whose yield pays that rate forever.
fn investment_required(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = operands(tokens, "investment required for _ at _ %")?;
    let rate = scalar(parts[1]).filter(|r| *r > 0.0)?;
    let mut yearly = value(&combined(parts[0], Op::Multiply, &[Token::word("yr")])).filter(|v| !v.is_percent)?;
    yearly.amount /= rate / 100.0;
    quantity(query, &yearly, "Investment")
}

// ---- Steady growth ----

/// Change at a steady rate: `20 after 5 years at 5% every year`, `time from 20 to 30 at 5% every year`.
pub fn growth(tokens: &[Token], query: &str) -> Option<CalcResult> {
    if !tokens.iter().any(|t| t.is_word("every")) {
        return None;
    }
    compounded(tokens, query).or_else(|| time_to_reach(tokens, query)).or_else(|| rate_over(tokens, query))
}

/// The operands of `<start> % [growth|decay] every _` and the change each period makes.
fn at_rate<'a>(tokens: &'a [Token], start: &str) -> impl Iterator<Item = (Vec<&'a [Token]>, f64)> {
    let start = start.to_owned();
    ["", "growth ", "decay "].into_iter().filter_map(move |modifier| {
        let parts = operands(tokens, &format!("{start} at _ % {modifier}every _"))?;
        let rate = scalar(parts[2])? / 100.0;
        Some((parts, match modifier {
            "" => rate,
            "growth " => rate.abs(),
            _ => -rate.abs(),
        }))
    })
}

fn compounded(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let (mut start, rate, periods) = at_rate(tokens, "_ after _").find_map(|(parts, rate)| {
        let start = value(parts[0]).filter(|v| !v.is_percent)?;
        Some((start, rate, ratio(parts[1], parts[3]).filter(|p| *p >= 0.0)?))
    })?;
    start.amount *= (1.0 + rate).powf(periods);
    quantity(query, &start, "Future Value")
}

fn time_to_reach(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let [Token::Ident(lead), from, rest @ ..] = tokens else { return None };
    let unit = units::get(lead);
    if !from.is_word("from") || (lead != "time" && unit.is_none_or(|u| u.category != Category::Time)) {
        return None;
    }
    let (periods, period) = compounded_periods(rest).or_else(|| linear_periods(rest))?;
    if !periods.is_finite() || periods < 0.0 {
        return None;
    }
    let (amount, period_unit) = duration(&grouped(period))?;
    let unit = unit.unwrap_or(&period_unit);
    let amount = units::convert(amount * periods, &period_unit, unit);
    quantity(query, &Value::new(amount, Kind::Unit(unit.clone())), "Duration")
}

fn compounded_periods(tokens: &[Token]) -> Option<(f64, &[Token])> {
    at_rate(tokens, "_ to _").find_map(|(parts, rate)| {
        let growth = ratio(parts[1], parts[0]).filter(|g| *g > 0.0 && rate > -1.0 && rate != 0.0)?;
        Some((growth.ln() / (1.0 + rate).ln(), parts[3]))
    })
}

fn linear_periods(tokens: &[Token]) -> Option<(f64, &[Token])> {
    let parts = operands(tokens, "_ to _ at _ every _")?;
    Some((ratio(&combined(parts[1], Op::Subtract, parts[0]), parts[2])?, parts[3]))
}

/// The rate that explains a change: `growth every year from 20 to 30 over 5 years`.
fn rate_over(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let lead = tokens.first()?.ident().filter(|w| ["growth", "decay"].contains(w))?;
    let parts = operands(&tokens[1..], "every _ from _ to _ over _")?;
    let change = ratio(parts[2], parts[1]).filter(|c| *c > 0.0)?;
    let periods = ratio(parts[3], parts[0]).filter(|p| *p > 0.0)?;
    let rate = change.powf(1.0 / periods) - 1.0;
    percentage(query, if lead == "decay" { -rate } else { rate } * 100.0, "Growth Rate")
}

// ---- Rates over time ----

/// Rates spoken over time: `$50/hr for 3 hours`, `download 20 GB at 10 MB/s`, `1 hour at 1.5x`.
pub fn rates(tokens: &[Token], query: &str) -> Option<CalcResult> {
    if !tokens.iter().any(|t| matches!(t.ident(), Some("for" | "at" | "is" | "as"))) {
        return None;
    }
    [transfer, playback, per_unit, accrued].iter().find_map(|solve| solve(tokens, query))
}

fn is_rate(tokens: &[Token]) -> bool {
    match value(tokens).map(|v| v.kind) {
        Some(Kind::Unit(unit)) => unit.dimension().is_some_and(|d| d.time() < 0.0),
        _ => false,
    }
}

/// `$50/hr for 3 hours` and `60 km/h for 30 min` accrue the rate's own numerator.
fn accrued(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = operands(tokens, "_ for _")?;
    if !is_rate(parts[0]) || duration(parts[1]).is_none() {
        return None;
    }
    quantity(query, &value(&combined(parts[0], Op::Multiply, parts[1]))?, "Total")
}

const TRANSFERS: [&str; 8] =
    ["download", "downloading", "upload", "uploading", "transfer", "transferring", "send", "sending"];

fn transfer(tokens: &[Token], query: &str) -> Option<CalcResult> {
    tokens.first()?.ident().filter(|verb| TRANSFERS.contains(verb))?;
    let parts = operands(&tokens[1..], "_ at _")?;
    let (amount, unit) = duration(&combined(parts[0], Op::Divide, parts[1]))?;
    let seconds = Some(amount * unit.factor).filter(|s| s.is_finite() && *s >= 0.0)?;
    Some(phrase(query, Answer::text(&timespan(seconds)), "Duration"))
}

fn playback(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let at = tokens.iter().rposition(|t| t.is_word("at"))?;
    let speed = &tokens[at + 1..];
    let speed = speed.strip_suffix(&[Token::word("speed")]).unwrap_or(speed);
    // The tokenizer reads a trailing `x` as a word or a product.
    let speed = match speed {
        [factor, x] if x.is_word("x") || *x == Token::Op(Op::Multiply) => factor.number().filter(|f| *f > 0.0)?,
        _ => return None,
    };
    let saved = without_lead(&tokens[..at], "time saved");
    let length = match saved {
        Some([first, rest @ ..]) if first.is_word("for") || first.is_word("on") => rest,
        Some(rest) => rest,
        None => &tokens[..at],
    };
    let (amount, unit) = duration(length)?;
    let (share, badge) =
        if saved.is_some() { (1.0 - 1.0 / speed, "Time Saved") } else { (1.0 / speed, "Duration") };
    quantity(query, &Value::new(amount * share, Kind::Unit(unit)), badge)
}

/// `$50/hr is what per day`: the same rate over another stretch of time.
fn per_unit(tokens: &[Token], query: &str) -> Option<CalcResult> {
    let parts = ["_ is what / _", "_ is how much / _", "_ as / _"].iter().find_map(|p| operands(tokens, p))?;
    let [Token::Ident(name)] = parts[1] else { return None };
    let per = units::get(name).filter(|u| u.category == Category::Time)?;
    if !is_rate(parts[0]) {
        return None;
    }
    let amount = value(&combined(parts[0], Op::Multiply, parts[1]))?;
    let Answer::Value { display, copy_text } = Answer::quantity(&amount) else { return None };
    let with_unit = |text: String| format!("{text}/{}", per.symbol);
    let answer = Answer::Value { display: with_unit(display), copy_text: with_unit(copy_text) };
    Some(phrase(query, answer, "Rate").unchained())
}
