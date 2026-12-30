//! Ported from Tinycast: CalculatorEngine/Expressions/{CalcToken,CalcOperator,CalcTokenizer}.swift.

use super::{currency, format::Base, math, units};
use unicode_normalization::char::is_combining_mark;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    Factorial,
    Percent,
    Open,
    Close,
    BitAnd,
    BitOr,
    BitNot,
    BitXor,
    ShiftLeft,
    ShiftRight,
    Equal,
    NotEqual,
    Less,
    Greater,
    LessEqual,
    GreaterEqual,
}

impl Op {
    pub fn binding_power(self) -> Option<u8> {
        Some(match self {
            Op::Equal | Op::NotEqual | Op::Less | Op::Greater | Op::LessEqual | Op::GreaterEqual => 2,
            Op::BitOr => 5,
            Op::BitXor => 6,
            Op::BitAnd => 7,
            Op::ShiftLeft | Op::ShiftRight => 8,
            Op::Add | Op::Subtract => 10,
            Op::Multiply | Op::Divide => 20,
            Op::Power => 30,
            _ => return None,
        })
    }

    pub fn text(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Subtract => "-",
            Op::Multiply => "*",
            Op::Divide => "/",
            Op::Power => "^",
            Op::Factorial => "!",
            Op::Percent => "%",
            Op::Open => "(",
            Op::Close => ")",
            Op::BitAnd => "&",
            Op::BitOr => "|",
            Op::BitNot => "~",
            Op::BitXor => "xor",
            Op::ShiftLeft => "<<",
            Op::ShiftRight => ">>",
            Op::Equal => "==",
            Op::NotEqual => "≠",
            Op::Less => "<",
            Op::Greater => ">",
            Op::LessEqual => "≤",
            Op::GreaterEqual => "≥",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Number(f64),
    /// Shorthand (`10k`, `1e5`, `2 million`), kept distinct so a lone one still earns a card.
    Compact(f64),
    /// A radix-prefixed integer (0xff, 0b1010, 0o777), kept exact for base conversion.
    Int(u64, Base),
    Ident(String),
    Op(Op),
    Arrow,
    Comma,
}

impl Token {
    pub fn word(text: &str) -> Self {
        Token::Ident(text.to_owned())
    }

    pub fn is_word(&self, text: &str) -> bool {
        self.ident() == Some(text)
    }

    pub fn ident(&self) -> Option<&str> {
        if let Token::Ident(name) = self { Some(name) } else { None }
    }

    /// A plain decimal literal, `255` or `10k`.
    pub fn number(&self) -> Option<f64> {
        if let Token::Number(value) | Token::Compact(value) = self { Some(*value) } else { None }
    }

    /// `to`, `in`, `as` or an arrow.
    pub fn is_connector(&self) -> bool {
        matches!(self, Token::Arrow) || matches!(self.ident(), Some("to" | "in" | "as"))
    }
}

/// The runs a pattern leaves open, or `None` unless the whole query matches.
/// In a pattern `_` is an open run, `%` and `^` are operators, and anything else is a word.
pub fn operands<'a>(tokens: &'a [Token], pattern: &str) -> Option<Vec<&'a [Token]>> {
    let parts: Vec<&str> = pattern.split(' ').collect();
    let is = |token: &Token, part: &str| match part {
        "%" => *token == Token::Op(Op::Percent),
        "^" => *token == Token::Op(Op::Power),
        "/" => *token == Token::Op(Op::Divide),
        word => token.is_word(word),
    };
    let mut found = vec![];
    let mut cursor = 0;
    for (index, part) in parts.iter().enumerate() {
        if *part != "_" {
            if !tokens.get(cursor).is_some_and(|t| is(t, part)) {
                return None;
            }
            cursor += 1;
            continue;
        }
        let end = match parts.get(index + 1) {
            Some(next) => cursor + 1 + tokens.get(cursor + 1..)?.iter().position(|t| is(t, next))?,
            None => tokens.len(),
        };
        if end <= cursor {
            return None;
        }
        found.push(&tokens[cursor..end]);
        cursor = end;
    }
    (cursor == tokens.len()).then_some(found)
}

fn is_letter(c: char) -> bool {
    c.is_alphabetic() || (!c.is_ascii() && is_combining_mark(c))
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// The end of the run of letters at `start`.
fn letters_end(chars: &[char], start: usize) -> usize {
    run_end(chars, start, is_letter)
}

fn run_end(chars: &[char], start: usize, keep: impl Fn(char) -> bool) -> usize {
    start + chars[start.min(chars.len())..].iter().take_while(|c| keep(**c)).count()
}

fn skip_spaces(chars: &[char], start: usize) -> usize {
    run_end(chars, start, char::is_whitespace)
}

/// `None` on any character that can't be calculator input: "not a calculation", not an error.
pub fn tokenize(input: &str) -> Option<Vec<Token>> {
    let chars: Vec<char> = input.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let digit_at = |i: usize| at(i).is_some_and(|c| c.is_ascii_digit());
    let mut tokens: Vec<Token> = vec![];
    let mut i = 0;
    let mut depth = 0i32;
    let mut function_depth: Option<i32> = None;

    while let Some(ch) = at(i) {
        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        // Radix literals need a digit after the prefix, else "0" is a plain number.
        if ch == '0' {
            if let Some(base) = at(i + 1).and_then(Base::from_prefix) {
                let end = run_end(&chars, i + 2, |c| c.is_ascii_hexdigit());
                if end > i + 2 {
                    if let Ok(value) = u64::from_str_radix(&text(&chars[i + 2..end]), base.radix()) {
                        tokens.push(Token::Int(value, base));
                        i = end;
                        continue;
                    }
                }
            }
        }

        if ch.is_ascii_digit() {
            if let Some((value, end)) = unit_fraction(&chars, i) {
                tokens.push(Token::Number(value));
                i = end;
                continue;
            }
        }

        if ch.is_ascii_digit() || (ch == '.' && digit_at(i + 1)) {
            let mut number = String::new();
            let mut seen_dot = false;
            while let Some(c) = at(i) {
                if c.is_ascii_digit() {
                    number.push(c);
                } else if c == '.' && !seen_dot {
                    seen_dot = true;
                    number.push(c);
                } else if !(c == ',' && function_depth.is_none() && digit_at(i + 1)) {
                    break;
                }
                i += 1;
            }
            // Only while the exponent hugs the mantissa: a spaced `2 e` stays 2 × e.
            let mut shorthand = false;
            if matches!(at(i), Some('e' | 'E')) {
                let digits = if matches!(at(i + 1), Some('+' | '-')) { i + 2 } else { i + 1 };
                let end = run_end(&chars, digits, |c| c.is_ascii_digit());
                if end > digits {
                    number += &text(&chars[i..end]);
                    i = end;
                    shorthand = true;
                }
            }
            // An overflowing literal ("1e400") isn't calculator input, so no card.
            let finite = |v: f64| v.is_finite().then_some(v);
            let value = finite(number.parse().ok()?)?;
            // An attached `k` is ×1,000; whitespace keeps Kelvin, and `10kg` stays a unit.
            if matches!(at(i), Some('k' | 'K')) && is_compact_suffix(&chars, i) {
                tokens.push(Token::Compact(finite(value * 1000.0)?));
                i += 1;
            } else if let Some((scale, end)) =
                magnitude_word(&chars, i).or_else(|| currency_magnitude(&chars, i, tokens.last()))
            {
                tokens.push(Token::Compact(finite(value * scale)?));
                i = end;
            } else if shorthand {
                tokens.push(Token::Compact(value));
            } else {
                tokens.push(Token::Number(value));
            }
            continue;
        }

        if matches!(ch, 'x' | 'X') && is_multiplication_x(&chars, i, tokens.last()) {
            tokens.push(Token::Op(Op::Multiply));
            i += 1;
            continue;
        }

        if is_letter(ch) || ch == '°' {
            let start = i;
            i = letters_end(&chars, i);
            let mut word = text(&chars[start..i]);
            if digit_at(i) {
                let prefix = word.to_lowercase();
                if units::get(&prefix).is_none() && currency::get(&prefix).is_some() {
                    tokens.push(Token::Ident(prefix));
                    continue;
                }
            }
            while let Some(c) = at(i) {
                match c {
                    '²' => word.push('2'),
                    '³' => word.push('3'),
                    c if is_letter(c) || c == '°' || c.is_ascii_digit() => word.push(c),
                    _ => break,
                }
                i += 1;
            }
            let lower = word.to_lowercase();
            if tokens.last().is_some_and(ends_operand) {
                if let Some((operator, end)) = word_operator(&lower, &chars, i) {
                    tokens.extend(operator);
                    i = end;
                    continue;
                }
            }
            let root = match lower.as_str() {
                "squared" => Some("square"),
                "cubed" => Some("cube"),
                _ => None,
            };
            if let Some(root) = root.filter(|_| following_words(&["root"], &chars, i).is_some()) {
                tokens.push(Token::word(root));
            } else if let Some((name, end)) = compound_unit(&chars, i, &word) {
                tokens.push(Token::Ident(name));
                i = end;
            } else {
                tokens.push(Token::Ident(if units::get(&word).is_some() { word } else { lower }));
            }
            continue;
        }

        // Signs are punctuation, so fold to ISO: `€20 to gbp` tokenizes as `20 eur to gbp`.
        if let Some(code) = currency::sign(ch) {
            tokens.push(Token::word(code));
            i += 1;
            continue;
        }

        if let Some(mark) = length_mark(ch).filter(|_| i > 0 && digit_at(i - 1)) {
            tokens.push(Token::word(mark));
            i += 1;
            continue;
        }

        let pair = at(i + 1).and_then(|next| {
            Some(match (ch, next) {
                ('*', '*') => Token::Op(Op::Power),
                ('<', '<') => Token::Op(Op::ShiftLeft),
                ('>', '>') => Token::Op(Op::ShiftRight),
                ('=', '=') => Token::Op(Op::Equal),
                ('!', '=') => Token::Op(Op::NotEqual),
                ('<', '=') => Token::Op(Op::LessEqual),
                ('>', '=') => Token::Op(Op::GreaterEqual),
                ('-', '>') => Token::Arrow,
                _ => return None,
            })
        });
        if let Some(token) = pair {
            tokens.push(token);
            i += 2;
            continue;
        }
        if ch == '(' {
            let calls = tokens.last().and_then(Token::ident).is_some_and(math::is_function);
            if function_depth.is_none() && calls {
                function_depth = Some(depth);
            }
            depth += 1;
        } else if ch == ')' {
            depth -= 1;
            if function_depth == Some(depth) {
                function_depth = None;
            }
        }
        tokens.push(match ch {
            '%' if is_spaced_remainder(&chars, i, tokens.last()) => Token::word("mod"),
            '%' => Token::Op(Op::Percent),
            '+' => Token::Op(Op::Add),
            '-' | '−' => Token::Op(Op::Subtract),
            '*' | '×' => Token::Op(Op::Multiply),
            '/' | '÷' => Token::Op(Op::Divide),
            '(' => Token::Op(Op::Open),
            ')' => Token::Op(Op::Close),
            '!' => Token::Op(Op::Factorial),
            '^' => Token::Op(Op::Power),
            '&' => Token::Op(Op::BitAnd),
            '|' => Token::Op(Op::BitOr),
            '~' => Token::Op(Op::BitNot),
            '⊻' => Token::Op(Op::BitXor),
            '<' => Token::Op(Op::Less),
            '>' => Token::Op(Op::Greater),
            '≤' => Token::Op(Op::LessEqual),
            '≥' => Token::Op(Op::GreaterEqual),
            '≠' => Token::Op(Op::NotEqual),
            ',' => Token::Comma,
            '→' => Token::Arrow,
            // Tolerate a trailing "=" ("2+2="); anywhere else it's not calculator input.
            '=' if i == chars.len() - 1 => break,
            _ => return None,
        });
        i += 1;
    }
    Some(tokens)
}

fn is_multiplication_x(chars: &[char], index: usize, previous: Option<&Token>) -> bool {
    if index == 0 || is_letter(chars[index - 1]) || !previous.is_some_and(ends_operand) {
        return false;
    }
    let end = letters_end(chars, index + 1);
    if end > index + 1 {
        let name = text(&chars[index..end]).to_lowercase();
        if name == "xor" || currency::get(&name).is_some() {
            return false;
        }
    }
    match chars.get(skip_spaces(chars, index + 1)) {
        None => chars[index - 1].is_whitespace(),
        Some(next) => !")!%^/,=*×÷−→".contains(*next),
    }
}

fn word_operator(word: &str, chars: &[char], index: usize) -> Option<(Vec<Token>, usize)> {
    if chars.get(index).is_some_and(|c| c.is_numeric() || is_combining_mark(*c)) {
        return None;
    }
    let op = |op| vec![Token::Op(op)];
    let after = |words: &[&str], from| following_words(words, chars, from);
    Some(match word {
        "per" => match after(&["cent"], index) {
            Some(end) => (op(Op::Percent), end),
            None => (op(Op::Divide), index),
        },
        "percent" | "percentage" => (op(Op::Percent), index),
        "exponent" => (op(Op::Power), index),
        "raised" => {
            let end = after(&["to"], index)?;
            (op(Op::Power), after(&["the", "power", "of"], end).unwrap_or(end))
        }
        "plus" => (op(Op::Add), index),
        "minus" => (op(Op::Subtract), index),
        "times" => (op(Op::Multiply), index),
        "squared" => (vec![Token::Op(Op::Power), Token::Number(2.0)], index),
        "cubed" => (vec![Token::Op(Op::Power), Token::Number(3.0)], index),
        "divided" => (op(Op::Divide), after(&["by"], index)?),
        "multiplied" => (op(Op::Multiply), after(&["by"], index)?),
        "to" => {
            if let Some(end) = after(&["the", "power", "of"], index) {
                return Some((op(Op::Power), end));
            }
            // `3 to the 9`: only a digit after `the`, so `to the nearest 10` keeps rounding.
            let end = after(&["the"], index)?;
            let next = skip_spaces(chars, end);
            if next == end || !chars.get(next).is_some_and(|c| c.is_numeric()) {
                return None;
            }
            (op(Op::Power), end)
        }
        _ => return None,
    })
}

fn following_words(expected: &[&str], chars: &[char], index: usize) -> Option<usize> {
    let mut end = index;
    for word in expected {
        let start = skip_spaces(chars, end);
        end = letters_end(chars, start);
        if text(&chars[start..end]).to_lowercase() != *word {
            return None;
        }
    }
    Some(end)
}

/// Only before a unit, so spaced `1 / 20ms` and a bare `5/2 - 1/2` keep dividing.
fn unit_fraction(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let first = integer(chars, start)?;
    let (mut whole, mut numerator) = (0.0, first);
    let next = skip_spaces(chars, first.1);
    if next > first.1 {
        numerator = integer(chars, next)?;
        whole = first.0;
    }
    if chars.get(numerator.1) != Some(&'/') {
        return None;
    }
    let denominator = integer(chars, numerator.1 + 1)?;
    (denominator.0 != 0.0 && names_unit(chars, denominator.1))
        .then(|| (whole + numerator.0 / denominator.0, denominator.1))
}

fn integer(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let end = run_end(chars, start, |c| c.is_ascii_digit());
    if end == start || end - start > 15 || chars.get(end) == Some(&'.') {
        return None;
    }
    Some((text(&chars[start..end]).parse().ok()?, end))
}

/// A percent hugs its number, so only `12 % 5` is a remainder; `12% 5` and `12 % 5%` stay percents.
fn is_spaced_remainder(chars: &[char], index: usize, previous: Option<&Token>) -> bool {
    let operand = matches!(
        previous,
        Some(Token::Number(_) | Token::Compact(_) | Token::Int(..) | Token::Op(Op::Close))
    );
    if index == 0 || !chars[index - 1].is_whitespace() || !operand {
        return false;
    }
    let start = skip_spaces(chars, index + 1);
    if !chars.get(start).is_some_and(char::is_ascii_digit) {
        return false;
    }
    let end = run_end(chars, start, |c| c.is_ascii_digit() || c == '.');
    chars.get(skip_spaces(chars, end)) != Some(&'%')
}

fn names_unit(chars: &[char], index: usize) -> bool {
    if chars.get(index).is_some_and(|c| length_mark(*c).is_some()) {
        return true;
    }
    let start = skip_spaces(chars, index);
    let mut end = letters_end(chars, start);
    if end > start {
        end = run_end(chars, end, |c| is_letter(c) || c.is_numeric());
    }
    let name = text(&chars[start.min(end)..end]);
    !name.is_empty()
        && (units::get(&name).is_some()
            || units::get(&name.to_lowercase()).is_some()
            || compound_unit(chars, end, &name).is_some())
}

fn length_mark(c: char) -> Option<&'static str> {
    match c {
        '"' | '″' | '”' => Some("inch"),
        '\'' | '′' | '’' => Some("ft"),
        _ => None,
    }
}

/// `$5M`, `€2bn`: only right after a currency, where `m` and `b` can't mean metre or byte.
fn currency_magnitude(chars: &[char], index: usize, previous: Option<&Token>) -> Option<(f64, usize)> {
    currency::get(previous?.ident()?)?;
    let end = letters_end(chars, index);
    if chars.get(end).is_some_and(|c| c.is_numeric()) {
        return None;
    }
    let scale = match text(&chars[index..end]).as_str() {
        "m" | "M" => 1e6,
        "b" | "B" | "bn" => 1e9,
        "t" | "T" | "tn" => 1e12,
        _ => return None,
    };
    Some((scale, end))
}

fn ends_operand(token: &Token) -> bool {
    match token {
        Token::Number(_) | Token::Compact(_) | Token::Int(..) => true,
        Token::Op(op) => matches!(op, Op::Close | Op::Factorial | Op::Percent),
        Token::Ident(name) => !["to", "in", "of", "mod", "power", "and"].contains(&name.as_str()),
        Token::Arrow | Token::Comma => false,
    }
}

/// Only a spelling the table resolves, so `6/2(1+2)` keeps dividing.
fn compound_unit(chars: &[char], index: usize, prefix: &str) -> Option<(String, usize)> {
    let first = chars.get(index)?;
    if *first != '/' && !first.is_whitespace() {
        return None;
    }
    let separator = if *first == '/' { "/" } else { " " };
    let start = skip_spaces(chars, index + 1);
    let end = run_end(chars, start, |c| is_letter(c) || c.is_numeric());
    if end == start {
        return None;
    }
    let right = text(&chars[start..end]).replace('²', "2").replace('³', "3");
    let spelling = format!("{prefix}{separator}{right}");
    let name = if units::get(&spelling).is_some() { spelling } else { spelling.to_lowercase() };
    units::get(&name).is_some().then_some((name, end))
}

/// Short scale only: the engine reads canonical English, where a billion is 10⁹.
fn magnitude_word(chars: &[char], index: usize) -> Option<(f64, usize)> {
    let start = skip_spaces(chars, index);
    let end = letters_end(chars, start);
    if chars.get(end).is_some_and(|c| c.is_numeric()) {
        return None;
    }
    let scale = match text(&chars[start.min(end)..end]).to_lowercase().as_str() {
        "thousand" => 1e3,
        "million" => 1e6,
        "billion" => 1e9,
        "trillion" => 1e12,
        "quadrillion" => 1e15,
        _ => return None,
    };
    Some((scale, end))
}

/// Whether the `k` at `index` is a thousands suffix rather than Kelvin or a unit's head.
fn is_compact_suffix(chars: &[char], index: usize) -> bool {
    let next = index + 1;
    if next >= chars.len() {
        return true;
    }
    let rest = text(&chars[next..]).trim().to_lowercase();
    let to_temperature = ["to", "in", "->", "→"].iter().filter_map(|c| rest.strip_prefix(c)).any(|target| {
        units::get(target.trim()).is_some_and(|u| u.category == units::Category::Temperature)
    });
    if to_temperature {
        return false;
    }
    !is_letter(chars[next])
        || currency::get(&text(&chars[next..letters_end(chars, next)]).to_lowercase()).is_some()
}
