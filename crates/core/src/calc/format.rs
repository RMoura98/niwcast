//! Ported from Tinycast: CalculatorEngine/Formatting/{CalcFormatter,CalcNumberBase,CalcNumberFormat}.swift.

use super::math;
use serde::{Deserialize, Serialize};

const MAX_EXACT: f64 = 9_007_199_254_740_992.0;

/// Whitespace collapsed to single spaces.
pub fn collapse(query: &str) -> String {
    query.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn expression(query: &str) -> String {
    collapse(query).replace('*', "×").replace('/', "÷")
}

/// At most 10 significant digits, trailing zeros trimmed, thousands separators.
pub fn display(value: f64) -> String {
    grouped(&copy_text(value))
}

/// Same rounding, no grouping: what lands on the clipboard.
pub fn copy_text(value: f64) -> String {
    let value = value + 0.0; // -0 becomes 0
    if value.fract() == 0.0 && value.abs() <= MAX_EXACT {
        return (value as i64).to_string();
    }
    general(value)
}

/// C's `%.10g`.
fn general(value: f64) -> String {
    let scientific = format!("{value:.9e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else { return scientific };
    let Ok(exponent) = exponent.parse::<i32>() else { return scientific };
    let trim = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => text.to_owned(),
    };
    if (-4..10).contains(&exponent) {
        return trim(&format!("{value:.*}", (9 - exponent) as usize));
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
}

/// Money: two decimals, widening below a cent.
pub fn money(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude < 1e-9 {
        return "0.00".to_owned();
    }
    if magnitude >= 0.01 {
        return format!("{value:.2}");
    }
    let places = (3.0 - magnitude.log10().floor()) as usize;
    format!("{value:.places$}").trim_end_matches('0').to_owned()
}

pub fn feet_and_inches(feet: f64) -> String {
    let sign = if feet < 0.0 { "-" } else { "" };
    let whole = feet.abs().trunc();
    let inches = display((feet.abs() - whole) * 12.0);
    let inches = format!("{inches} {}", if inches == "1" { "inch" } else { "inches" });
    if whole == 0.0 {
        return format!("{sign}{inches}");
    }
    format!("{sign}{} {} {inches}", display(whole), if whole == 1.0 { "foot" } else { "feet" })
}

/// Seconds as the largest units that fit: `8,700` becomes `2 hr 25 min`.
pub fn timespan(seconds: f64) -> String {
    let mut rest = seconds.abs().round();
    let mut parts = vec![];
    for (size, symbol) in [(604800.0, "wk"), (86400.0, "day"), (3600.0, "hr"), (60.0, "min"), (1.0, "s")] {
        if rest >= size {
            let count = (rest / size).trunc();
            rest -= count * size;
            parts.push(format!("{} {symbol}", grouped(&format!("{count:.0}"))));
        }
    }
    if parts.is_empty() {
        return format!("{} s", display(seconds));
    }
    format!("{}{}", if seconds < 0.0 { "-" } else { "" }, parts.join(" "))
}

/// A comma every three integer digits. Exponent-form text passes through untouched.
pub fn grouped(text: &str) -> String {
    if text.contains(['e', 'E']) {
        return text.to_owned();
    }
    let sign = usize::from(text.starts_with('-'));
    let integer = text.find('.').unwrap_or(text.len());
    let mut output = String::with_capacity(text.len() + 4);
    for (index, c) in text.char_indices() {
        if index > sign && index < integer && (integer - index).is_multiple_of(3) {
            output.push(',');
        }
        output.push(c);
    }
    output
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    Binary,
    Octal,
    Decimal,
    Hexadecimal,
}

impl Base {
    pub fn from_prefix(c: char) -> Option<Self> {
        match c {
            'x' | 'X' => Some(Self::Hexadecimal),
            'b' | 'B' => Some(Self::Binary),
            'o' | 'O' => Some(Self::Octal),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bin" | "binary" => Some(Self::Binary),
            "oct" | "octal" => Some(Self::Octal),
            "dec" | "decimal" => Some(Self::Decimal),
            "hex" | "hexadecimal" => Some(Self::Hexadecimal),
            _ => None,
        }
    }

    pub fn from_radix(radix: u32) -> Option<Self> {
        [Self::Binary, Self::Octal, Self::Decimal, Self::Hexadecimal].into_iter().find(|b| b.radix() == radix)
    }

    pub fn radix(self) -> u32 {
        match self {
            Self::Binary => 2,
            Self::Octal => 8,
            Self::Decimal => 10,
            Self::Hexadecimal => 16,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Binary => "Binary",
            Self::Octal => "Octal",
            Self::Decimal => "Decimal",
            Self::Hexadecimal => "Hexadecimal",
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Binary => "0b",
            Self::Octal => "0o",
            Self::Decimal => "",
            Self::Hexadecimal => "0x",
        }
    }
}

pub fn to_radix(mut value: u64, radix: u32) -> String {
    let mut digits = vec![];
    loop {
        digits.extend(char::from_digit((value % u64::from(radix)) as u32, radix));
        value /= u64::from(radix);
        if value == 0 {
            return digits.iter().rev().collect::<String>().to_uppercase();
        }
    }
}

/// The separators the user writes. The calculator itself only reads English ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NumberFormat {
    decimal: char,
    grouping: Option<char>,
    primary: usize,
    secondary: Option<usize>,
}

impl Default for NumberFormat {
    fn default() -> Self {
        Self::ENGLISH
    }
}

impl NumberFormat {
    pub const ENGLISH: Self = Self { decimal: '.', grouping: Some(','), primary: 3, secondary: None };

    /// `None` for a decimal separator other than `.` or `,`. Group widths count from the right:
    /// 3 then 2 writes `1,00,000`.
    pub fn new(decimal: char, grouping: Option<char>, primary: usize, secondary: Option<usize>) -> Option<Self> {
        if !matches!(decimal, '.' | ',') {
            return None;
        }
        let allowed = ['.', ',', '\'', '\u{2019}', '\u{A0}', '\u{202F}', '\u{2009}'];
        let grouping = grouping.filter(|g| *g != decimal && allowed.contains(g));
        // Only English separators read any grouping back, so other formats keep threes.
        let regroups = decimal == '.' && grouping == Some(',') && (1..=3).contains(&primary);
        let primary = if regroups { primary } else { 3 };
        let secondary = secondary.filter(|s| regroups && (1..=3).contains(s) && *s != primary);
        Some(Self { decimal, grouping, primary, secondary })
    }

    pub fn secondary_grouping(&self) -> Option<usize> {
        self.secondary
    }

    pub fn primary_grouping(&self) -> usize {
        self.primary
    }

    pub fn grouping(&self) -> Option<char> {
        self.grouping
    }

    /// A decimal comma can't also split arguments, so `;` does, as in spreadsheets.
    pub fn argument_separator(&self) -> char {
        if self.decimal == ',' { ';' } else { ',' }
    }

    /// The query in English syntax, or `None` when a number in it has no single reading.
    pub fn canonical(&self, query: &str) -> Option<String> {
        if self.decimal == '.' && self.grouping == Some(',') {
            return Some(query.to_owned());
        }
        let chars: Vec<char> = query.chars().collect();
        let mut output = String::new();
        let mut index = 0;
        while index < chars.len() {
            if self.decimal == ',' && chars[index] == ';' {
                output += ", ";
                index += 1;
            } else if !starts_number(&chars, index, self.decimal) {
                output.push(chars[index]);
                index += 1;
            } else {
                let end = number_end(&chars, index, self.decimal, self.grouping);
                let run = &chars[index..end];
                if is_clock_fragment(&chars, index, end) || is_day_and_month(&chars, index, end) {
                    output.extend(run);
                } else {
                    output += &self.canonical_number(run)?;
                }
                index = end;
            }
        }
        Some(output)
    }

    fn canonical_number(&self, run: &[char]) -> Option<String> {
        let is_grouping = |c: &char| Some(*c) == self.grouping;
        let parts: Vec<&[char]> = run.split(|c| *c == self.decimal).collect();
        // Where the dot is the decimal, `19.2.27` is a date exactly as English reads it.
        if parts.len() > 2 {
            return (self.decimal != ',' && !run.iter().any(is_grouping)).then(|| run.iter().collect());
        }
        if parts.get(1).is_some_and(|p| p.iter().any(is_grouping)) {
            return None;
        }
        let groups: Vec<&[char]> = parts[0].split(is_grouping).collect();
        if groups.len() > 1 && !is_valid_grouping(&groups) {
            let is_dotted_date = self.grouping == Some('.') && parts.len() == 1 && groups.len() > 2;
            return is_dotted_date.then(|| run.iter().collect());
        }
        let mut number: String = groups.concat().iter().collect();
        if let Some(decimals) = parts.get(1) {
            number.push('.');
            number.extend(decimals.iter());
        }
        Some(number)
    }

    /// An answer's numbers in this format; any other text is left as written.
    pub fn localized(&self, text: &str) -> String {
        self.rewrite(text, false)
    }

    /// An echoed expression, whose argument commas also take this format's separator.
    pub fn localized_expression(&self, text: &str) -> String {
        self.rewrite(text, true)
    }

    fn rewrite(&self, text: &str, arguments: bool) -> String {
        if *self == Self::ENGLISH {
            return text.to_owned();
        }
        let chars: Vec<char> = text.chars().collect();
        let mut output = String::new();
        let mut depth = 0;
        let mut function_depth = None;
        let mut index = 0;
        while index < chars.len() {
            let c = chars[index];
            if !starts_number(&chars, index, '.') {
                if c == '(' {
                    if function_depth.is_none() && names_function(&chars, index) {
                        function_depth = Some(depth);
                    }
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if function_depth == Some(depth) {
                        function_depth = None;
                    }
                }
                output.push(if arguments && c == ',' { self.argument_separator() } else { c });
                index += 1;
                continue;
            }
            // Inside a call every comma separates arguments, as the tokenizer reads it.
            let end = number_end(&chars, index, '.', if function_depth.is_none() { Some(',') } else { None });
            let run = &chars[index..end];
            let verbatim = is_clock_fragment(&chars, index, end) || is_day_and_month(&chars, index, end);
            match self.localized_number(run).filter(|_| !verbatim) {
                Some(number) => output += &number,
                None => output.extend(run),
            }
            index = end;
        }
        output
    }

    fn localized_number(&self, run: &[char]) -> Option<String> {
        let parts: Vec<&[char]> = run.split(|c| *c == '.').collect();
        if parts.len() > 2 || parts.get(1).is_some_and(|p| p.contains(&',')) {
            return None;
        }
        let groups: Vec<&[char]> = parts[0].split(|c| *c == ',').collect();
        if groups.len() > 1 && !is_valid_grouping(&groups) {
            return None;
        }
        let digits = groups.concat();
        let mut number = match self.grouping.filter(|_| groups.len() > 1) {
            Some(separator) => self.regroup(&digits, separator),
            None => digits.iter().collect(),
        };
        if let Some(decimals) = parts.get(1) {
            number.push(self.decimal);
            number.extend(decimals.iter());
        }
        Some(number)
    }

    fn regroup(&self, digits: &[char], separator: char) -> String {
        let mut output = String::new();
        for (index, digit) in digits.iter().enumerate() {
            let left = digits.len() - index;
            let boundary = left >= self.primary
                && (left - self.primary).is_multiple_of(self.secondary.unwrap_or(self.primary));
            if index > 0 && boundary {
                output.push(separator);
            }
            output.push(*digit);
        }
        output
    }
}

fn starts_number(chars: &[char], index: usize, decimal: char) -> bool {
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    digit(index) || (chars[index] == decimal && digit(index + 1) && (index == 0 || !digit(index - 1)))
}

/// Digits and the separators between them; a trailing decimal stays, so `2,` still answers.
fn number_end(chars: &[char], start: usize, decimal: char, grouping: Option<char>) -> usize {
    let mut end = start;
    while let Some(c) = chars.get(end) {
        if !c.is_ascii_digit() {
            if *c != decimal && Some(*c) != grouping {
                break;
            }
            if !chars.get(end + 1).is_some_and(char::is_ascii_digit) {
                return if *c == decimal && end + 1 == chars.len() && end > start { end + 1 } else { end };
            }
        }
        end += 1;
    }
    end
}

/// `00:18:00.123` belongs to a clock, whose fractional seconds are always written with a dot.
fn is_clock_fragment(chars: &[char], start: usize, end: usize) -> bool {
    (start > 0 && chars[start - 1] == ':') || chars.get(end) == Some(&':')
}

/// The word before `index`, spaces allowed.
fn word_before(chars: &[char], index: usize, keep: impl Fn(char) -> bool) -> String {
    let before: String = chars[..index].iter().collect();
    let before = before.trim_end();
    before[before.trim_end_matches(keep).len()..].to_lowercase()
}

/// `29.10` and `29.10.` after `until`: the dot there is not grouping.
fn is_day_and_month(chars: &[char], start: usize, end: usize) -> bool {
    let mut parts: Vec<&[char]> = chars[start..end].split(|c| *c == '.').collect();
    if parts.len() == 3 && parts[2].is_empty() {
        parts.pop();
    }
    parts.len() == 2
        && parts.iter().all(|p| (1..=2).contains(&p.len()))
        && matches!(word_before(chars, start, char::is_alphabetic).as_str(), "until" | "till" | "til" | "since")
}

/// Whether the word before `index` is a function; `2max(` is `2 × max(`.
fn names_function(chars: &[char], index: usize) -> bool {
    let word = word_before(chars, index, |c| c.is_alphabetic() || c.is_ascii_digit());
    math::is_function(word.trim_start_matches(|c: char| c.is_ascii_digit()))
}

fn is_valid_grouping(groups: &[&[char]]) -> bool {
    (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3)
}
