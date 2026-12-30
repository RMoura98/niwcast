//! Ported from Tinycast: CalculatorEngine/Units/CalcQuantity.swift.

use super::currency::{self, Currency, Rates};
use super::format::{copy_text, display, expression as spaced, timespan};
use super::parser::{Kind, Parser, Value};
use super::token::{Op, Token};
use super::units::{self, Category, Unit};
use super::{math, Answer, CalcResult};
use std::sync::Arc;

pub fn evaluate(
    tokens: &[Token],
    query: &str,
    rates: &Rates,
    region: Option<&str>,
    keep_lone_unit: bool,
) -> Option<CalcResult> {
    if matches!(tokens, [Token::Int(..)]) {
        return None;
    }
    let target = conversion_target(tokens, 0, tokens.len());
    let source = &tokens[..target.as_ref().map_or(tokens.len(), |t| t.0)];
    let target = target.map(|t| t.1);
    if let Some(name) = target.as_deref().filter(|n| !is_timespan(n)) {
        // Left to the plain conversions, which name both units.
        if is_simple_source(source) && (units::get(name).is_some() || currency::get(name).is_some()) {
            return None;
        }
    }
    let mut parser = Parser::new(source, rates);
    let result = solve(&mut parser, query, target.as_deref(), region, keep_lone_unit);
    if let Some(message) = parser.issue {
        return Some(CalcResult::new(query, Answer::Error { message }));
    }
    parser.converter.result(result, query)
}

fn is_timespan(name: &str) -> bool {
    matches!(name, "timespan" | "duration")
}

fn solve(
    parser: &mut Parser,
    query: &str,
    target: Option<&str>,
    region: Option<&str>,
    keep_lone_unit: bool,
) -> Option<CalcResult> {
    let tokens = parser.tokens;
    let value = parser.parse()?;
    let card = |answer, badge: &str| {
        Some(CalcResult::new(&expression_text(tokens), answer).badges("Expression", badge))
    };
    if parser.dimensions == 0 && !value.is_boolean {
        if target.is_some() || (parser.operations == 0 && (keep_lone_unit || tokens.len() < 2)) {
            return None;
        }
        let answer = Answer::number(value.effective(), "");
        return Some(CalcResult::new(&spaced(query), answer).badges("Expression", "Result"));
    }
    if value.is_boolean {
        if target.is_some() {
            return None;
        }
        let answer = Answer::text(if value.amount == 0.0 { "false" } else { "true" });
        return card(answer, "Boolean").map(CalcResult::unchained);
    }
    if let Some(target) = target {
        return in_target(parser, &value, target);
    }
    match &value.kind {
        Kind::Scalar if parser.operations > 0 => card(Answer::quantity(&value), "Result"),
        Kind::Scalar => None,
        Kind::Unit(unit) => {
            // A bare `50cm` converts later; with an operator the typed units are kept.
            let lone = parser.operations == 0 && parser.dimensions == 1;
            if !keep_lone_unit {
                if lone {
                    return None;
                }
                if let Some(rate) = region_rate(parser, unit, &value, region) {
                    return Some(rate);
                }
            }
            card(Answer::quantity(&value), &unit.name)
        }
        Kind::Money(money) if parser.operations > 0 => card(Answer::quantity(&value), &money.name),
        Kind::Money(money) => {
            let expression = format!("{} {}", display(value.amount), money.code);
            // A bare amount names no target, so the region's own currency becomes one.
            let regional = region_target(region, money).filter(|_| !keep_lone_unit).and_then(|to| {
                Some((parser.converter.convert(value.amount, money, to)?, to.clone()))
            });
            Some(match regional {
                Some((amount, to)) => CalcResult::new(&expression, Answer::money(amount, &to.code))
                    .badges(&money.name, &to.name),
                None => CalcResult::new(&expression, Answer::quantity(&value)).badges("Expression", &money.name),
            })
        }
    }
}

fn in_target(parser: &mut Parser, value: &Value, target: &str) -> Option<CalcResult> {
    let text = expression_text(parser.tokens);
    let source = |unit: &Unit| {
        if parser.operations == 0 { unit.name.clone() } else { "Expression".to_owned() }
    };
    if is_timespan(target) {
        let Kind::Unit(unit) = &value.kind else { return None };
        let seconds = value.amount * unit.factor;
        if unit.category != Category::Time || !seconds.is_finite() {
            return None;
        }
        return Some(CalcResult::new(&text, Answer::text(&timespan(seconds))).badges(&source(unit), "Timespan"));
    }
    if let Some((larger, smaller)) = units::mixed_pair(target) {
        let Kind::Unit(unit) = &value.kind else { return None };
        if unit.category != larger.category {
            return None;
        }
        let answer = Answer::text(&units::format_mixed(value.amount, unit, &larger, &smaller)?);
        let badge = match unit.category {
            Category::Time => "Timespan".to_owned(),
            _ => format!("{} and {}", larger.name, smaller.name),
        };
        return Some(CalcResult::new(&text, answer).badges(&source(unit), &badge));
    }
    converted_result(&parser.converted(value, target)?, &text)
}

fn converted_result(value: &Value, expression: &str) -> Option<CalcResult> {
    let name = match &value.kind {
        Kind::Scalar => return None,
        Kind::Unit(unit) => &unit.name,
        Kind::Money(currency) => &currency.name,
    };
    Some(CalcResult::new(expression, Answer::quantity(value)).badges("Expression", name))
}

/// `5 usd per gallon` names no target, so its currency becomes the region's and the unit stays.
fn region_rate(parser: &mut Parser, unit: &Unit, value: &Value, region: Option<&str>) -> Option<CalcResult> {
    let source = unit.currency.as_ref()?;
    let [first, second, Token::Op(Op::Divide), per @ ..] = parser.tokens else { return None };
    let ((Token::Number(_), Token::Ident(name)) | (Token::Ident(name), Token::Number(_))) = (first, second) else {
        return None;
    };
    let rest = unit.symbol.strip_prefix(&source.code)?.strip_prefix('/')?;
    if units::get(name).is_some() || currency::get(name).is_none() {
        return None;
    }
    units::parse_expression(per)?;
    let target = region_target(region, source)?;
    let converted = parser.converted(value, &format!("{} / {rest}", target.code))?;
    converted_result(&converted, &expression_text(parser.tokens))
}

/// Converting is the only reason to type a lone amount, so it pairs with the region's own.
fn region_target(region: Option<&str>, from: &Currency) -> Option<&'static Arc<Currency>> {
    let regional = currency::get(&region?.to_lowercase())?;
    if regional.code != from.code {
        return Some(regional);
    }
    currency::get(if from.code == "USD" { "eur" } else { "usd" })
}

/// Where a trailing conversion starts within `start..end`, and what it converts to.
pub fn conversion_target(tokens: &[Token], start: usize, end: usize) -> Option<(usize, String)> {
    let mut depth = 0;
    for index in start..end {
        match tokens[index] {
            Token::Op(Op::Open) => depth += 1,
            Token::Op(Op::Close) => depth -= 1,
            _ => {}
        }
        if depth != 0 || index + 1 >= end || !tokens[index].is_connector() {
            continue;
        }
        let target = &tokens[index + 1..end];
        if let [Token::Ident(name)] = target {
            return Some((index, name.clone()));
        }
        let name = target_name(target);
        let mixed = matches!(target.len(), 2 | 3) && units::mixed_pair(&name).is_some();
        if mixed || units::parse_expression(target).is_some() {
            return Some((index, name));
        }
    }
    None
}

pub fn conversion_prefix(tokens: &[Token], start: usize) -> Option<(String, usize)> {
    let (_, end) = units::expression_prefix(tokens, start)?;
    Some((target_name(&tokens[start..end]), end))
}

fn target_name(tokens: &[Token]) -> String {
    let names: Vec<String> = tokens
        .iter()
        .map(|token| match token {
            Token::Ident(name) => name.clone(),
            Token::Op(op) => op.text().to_owned(),
            Token::Number(value) => copy_text(*value),
            _ => String::new(),
        })
        .collect();
    names.join(" ")
}

fn is_simple_source(tokens: &[Token]) -> bool {
    match tokens {
        [Token::Ident(_)] => true,
        [a, b] => (a.number().is_some() && b.ident().is_some()) || (a.ident().is_some() && b.number().is_some()),
        _ => false,
    }
}

/// The echo for the card: unit symbols, `×` and `÷`, and money as amount then code.
fn expression_text(tokens: &[Token]) -> String {
    let mut text = String::new();
    let mut attach_next = true;
    let mut add = |piece: &str, attached: bool, next: bool| {
        if !attach_next && !attached && !text.is_empty() {
            text.push(' ');
        }
        text += piece;
        attach_next = next;
    };
    let mut index = 0;
    while index < tokens.len() {
        let next = tokens.get(index + 1);
        let is_call = |name: &str| next == Some(&Token::Op(Op::Open)) && math::is_function(name);
        match &tokens[index] {
            Token::Number(value) | Token::Compact(value) => add(&copy_text(*value), false, false),
            Token::Int(value, _) => add(&value.to_string(), false, false),
            Token::Ident(name) => match (units::get(name), currency::get(name)) {
                (Some(unit), _) => add(&unit.symbol, false, is_call(name)),
                (None, Some(currency)) => {
                    if let Some(amount) = next.and_then(Token::number) {
                        add(&copy_text(amount), false, false);
                        index += 1;
                    }
                    add(&currency.code, false, false);
                }
                (None, None) => add(name, false, is_call(name)),
            },
            Token::Op(op) => match op {
                Op::Open => add("(", false, true),
                Op::Close | Op::Percent | Op::Factorial => add(op.text(), true, false),
                Op::Multiply => add("×", false, false),
                Op::Divide => add("÷", false, false),
                Op::Add | Op::Subtract => add(op.text(), false, is_sign(tokens, index)),
                _ => add(op.text(), false, false),
            },
            Token::Arrow => add("→", false, false),
            Token::Comma => add(",", true, false),
        }
        index += 1;
    }
    text
}

/// True when `+` or `-` signs the operand that follows rather than joining two of them.
fn is_sign(tokens: &[Token], index: usize) -> bool {
    match index.checked_sub(1).map(|i| &tokens[i]) {
        None => true,
        Some(Token::Op(op)) => !matches!(op, Op::Close | Op::Percent | Op::Factorial),
        Some(Token::Ident(name)) => {
            units::get(name).is_none() && currency::get(name).is_none() && math::constant(name).is_none()
        }
        Some(_) => false,
    }
}
