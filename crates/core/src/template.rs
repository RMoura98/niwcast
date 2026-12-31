//! `{argument}`, `{clipboard}`, `{date}` and friends inside a quicklink.
//!
//! Ported from Tinycast: Features/Snippets/Model/SnippetTemplateEngine.swift, without snippet references.
//! Dates follow the region the caller supplies, or American English without one.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const DEFAULT_ARGUMENT: &str = "Argument";

/// The wall clock where the user is. The caller supplies it, so the crate never reads the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LocalTime {
    pub year: i32,
    /// 1 to 12.
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateStyle {
    Date,
    Time,
    DateTime,
    Weekday,
}

/// How dates are written where the user is.
pub trait DateWords: std::fmt::Debug + Send + Sync {
    /// The usual way to write it. `locale` is a tag such as `fr-FR`, or None for the user's own.
    fn style(&self, at: LocalTime, style: DateStyle, locale: Option<&str>) -> String;
    /// `month` is 1 to 12.
    fn month(&self, month: u32, short: bool) -> String;
    /// `day` is 0 to 6 from Sunday.
    fn weekday(&self, day: u32, short: bool) -> String;
    fn half(&self, afternoon: bool) -> String;
}

/// What placeholders can read.
#[derive(Debug, Clone, Default)]
pub struct Context {
    /// Most recent first: `{clipboard}` is the first one.
    pub clipboard: Vec<String>,
    pub selection: String,
    pub now: LocalTime,
    /// None writes American English.
    pub words: Option<Arc<dyn DateWords>>,
}

/// An `{argument}` a form asks for; an optional one still resolves when left empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Argument {
    pub name: String,
    pub options: Vec<String>,
    pub is_optional: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Expansion {
    pub text: String,
    pub missing: Vec<String>,
}

pub(crate) fn expand(text: &str, context: &Context, arguments: &HashMap<String, String>, encode: bool) -> Expansion {
    let mut out = Expansion { text: String::new(), missing: vec![] };
    for segment in parse(text) {
        let (value, modifiers) = match segment {
            Segment::Literal(value) => {
                out.text.push_str(&value);
                continue;
            }
            Segment::Cursor => continue,
            Segment::Clipboard(offset, m) => (context.clipboard.get(offset).cloned().unwrap_or_default(), m),
            Segment::Selection(m) => (context.selection.clone(), m),
            Segment::Date(token, m) => (token.format(context), m),
            Segment::Uuid(m) => (uuid(), m),
            Segment::Argument { name, default, source, modifiers, .. } => {
                match arguments.get(&name).cloned().or(default) {
                    Some(value) => (value, modifiers),
                    None => {
                        out.text.push_str(&source);
                        if !out.missing.contains(&name) {
                            out.missing.push(name);
                        }
                        continue;
                    }
                }
            }
        };
        out.text.push_str(&apply(&modifiers, value, encode));
    }
    out
}

/// The arguments a template declares, in written order.
pub fn arguments(text: &str) -> Vec<Argument> {
    let tokens: Vec<_> = parse(text)
        .into_iter()
        .filter_map(|segment| match segment {
            Segment::Argument { name, options, default, .. } => Some((name, options, default)),
            _ => None,
        })
        .collect();
    // Expansion falls back per occurrence, so one without a `default=` leaves the field owed.
    let owed: HashSet<String> =
        tokens.iter().filter(|(_, _, default)| default.is_none()).map(|(name, ..)| name.clone()).collect();
    let mut seen = HashSet::new();
    tokens
        .into_iter()
        .filter(|(name, ..)| seen.insert(name.clone()))
        .map(|(name, options, _)| Argument { is_optional: !owed.contains(&name), name, options })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Modifier {
    Uppercase,
    Lowercase,
    Trim,
    PercentEncode,
    JsonStringify,
    Raw,
}

enum Segment {
    Literal(String),
    Clipboard(usize, Vec<Modifier>),
    Selection(Vec<Modifier>),
    Date(DateToken, Vec<Modifier>),
    Uuid(Vec<Modifier>),
    Argument { name: String, options: Vec<String>, default: Option<String>, source: String, modifiers: Vec<Modifier> },
    Cursor,
}

fn apply(modifiers: &[Modifier], value: String, encode: bool) -> String {
    let modified = modifiers.iter().fold(value, |value, modifier| match modifier {
        Modifier::Uppercase => value.to_uppercase(),
        Modifier::Lowercase => value.to_lowercase(),
        Modifier::Trim => value.trim().to_owned(),
        Modifier::PercentEncode => percent_encode(&value),
        Modifier::JsonStringify => json_escape(&value),
        Modifier::Raw => value,
    });
    // Last, so `| uppercase` can't rewrite the `%xx`; skipped when the template spoke first.
    let spoken = modifiers.iter().any(|m| matches!(m, Modifier::Raw | Modifier::PercentEncode));
    if encode && !spoken { percent_encode(&modified) } else { modified }
}

/// Encodes everything outside RFC 3986's unreserved set, so it is safe in any part of a URL.
fn percent_encode(value: &str) -> String {
    value.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out
    })
}

fn json_escape(value: &str) -> String {
    let quoted = serde_json::to_string(value).unwrap_or_default();
    quoted.get(1..quoted.len().saturating_sub(1)).unwrap_or_default().to_owned()
}

fn uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let random = || std::collections::hash_map::RandomState::new().build_hasher().finish();
    let (a, b) = (random(), random());
    format!(
        "{:08X}-{:04X}-4{:03X}-{:04X}-{:012X}",
        a >> 32, (a >> 16) & 0xFFFF, a & 0xFFF, 0x8000 | ((b >> 48) & 0x3FFF), b & 0xFFFF_FFFF_FFFF
    )
}

// ---- Parsing ----

fn parse(source: &str) -> Vec<Segment> {
    let mut segments = vec![];
    let mut rest = source;
    while let Some(open) = rest.find('{') {
        if open > 0 {
            segments.push(Segment::Literal(rest[..open].to_owned()));
        }
        rest = &rest[open..];
        let Some(close) = rest.find('}') else { break };
        if let Some(segment) = segment(&rest[1..close], &rest[..=close]) {
            segments.push(segment);
            rest = &rest[close + 1..];
        } else {
            segments.push(Segment::Literal("{".to_owned()));
            rest = &rest[1..];
        }
    }
    if !rest.is_empty() {
        segments.push(Segment::Literal(rest.to_owned()));
    }
    segments
}

fn segment(body: &str, source: &str) -> Option<Segment> {
    let parts = split_on_pipes(body)?;
    let (head, rest) = parts.split_first()?;
    let modifiers = rest
        .iter()
        .map(|raw| {
            Some(match raw.as_str() {
                "uppercase" => Modifier::Uppercase,
                "lowercase" => Modifier::Lowercase,
                "trim" => Modifier::Trim,
                "percent-encode" => Modifier::PercentEncode,
                "json-stringify" => Modifier::JsonStringify,
                "raw" => Modifier::Raw,
                _ => return None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    if head == "cursor" {
        return modifiers.is_empty().then_some(Segment::Cursor);
    }
    let (command, parameters) = parse_token(head)?;
    let has_only = |allowed: &[&str]| parameters.keys().all(|key| allowed.contains(&key.as_str()));
    match command.as_str() {
        "clipboard" if has_only(&["offset"]) => {
            let offset = parameters.get("offset").map_or(Some(0), |raw| raw.parse().ok())?;
            Some(Segment::Clipboard(offset, modifiers))
        }
        "selection" | "selectedtext" if parameters.is_empty() => Some(Segment::Selection(modifiers)),
        "uuid" if parameters.is_empty() => Some(Segment::Uuid(modifiers)),
        "date" | "time" | "datetime" | "day" if has_only(&["offset", "format", "locale"]) => {
            let format = parameters.get("format").cloned();
            let locale = parameters.get("locale");
            let blank = |value: Option<&String>| value.is_some_and(String::is_empty);
            if (format.is_some() && locale.is_some()) || blank(format.as_ref()) || blank(locale) {
                return None;
            }
            let locale = locale.cloned();
            let style = match command.as_str() {
                "date" => DateStyle::Date,
                "time" => DateStyle::Time,
                "datetime" => DateStyle::DateTime,
                _ => DateStyle::Weekday,
            };
            let offsets = parameters.get("offset").map_or(Some(vec![]), |raw| parse_offsets(raw))?;
            Some(Segment::Date(DateToken { style, offsets, format, locale }, modifiers))
        }
        // `query` is Raycast's spelling of the same token.
        "argument" | "query" if has_only(&["name", "default", "options"]) => {
            let name = parameters.get("name").map_or(DEFAULT_ARGUMENT, |name| name.trim()).to_owned();
            let raw = parameters.get("options");
            let options: Vec<String> = raw
                .map(|raw| raw.split(',').map(str::trim).filter(|o| !o.is_empty()).map(str::to_owned).collect())
                .unwrap_or_default();
            if name.is_empty() || (raw.is_some() && options.is_empty()) {
                return None;
            }
            let default = parameters.get("default").cloned();
            Some(Segment::Argument { name, options, default, source: source.to_owned(), modifiers })
        }
        _ => None,
    }
}

/// Curly quotes count too: a template written in a text editor gets them by substitution.
fn closing_quote(opening: char) -> Option<char> {
    match opening {
        '"' => Some('"'),
        '\u{201C}' => Some('\u{201D}'),
        _ => None,
    }
}

/// Splits on pipes outside a quoted value, trimming each part.
fn split_on_pipes(body: &str) -> Option<Vec<String>> {
    let mut parts = vec![String::new()];
    let mut quote_end = None;
    let mut escaped = false;
    for c in body.chars() {
        if escaped {
            escaped = false;
        } else if let Some(end) = quote_end {
            if c == '\\' {
                escaped = true;
            } else if c == end {
                quote_end = None;
            }
        } else if c == '|' {
            parts.push(String::new());
            continue;
        } else {
            quote_end = closing_quote(c);
        }
        parts.last_mut()?.push(c);
    }
    let parts: Vec<String> = parts.iter().map(|p| p.trim().to_owned()).collect();
    (quote_end.is_none() && !escaped && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

/// Splits off the leading run up to a space or `=`.
fn take_key(text: &str) -> (&str, &str) {
    text.split_at(text.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(text.len()))
}

/// `date offset="+1d"` becomes a command plus parameters. Values may be quoted or bare.
fn parse_token(head: &str) -> Option<(String, HashMap<String, String>)> {
    let (command, mut rest) = take_key(head.trim_start());
    if command.is_empty() {
        return None;
    }
    let mut parameters = HashMap::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return Some((command.to_lowercase(), parameters));
        }
        let (key, tail) = take_key(rest);
        if key.is_empty() {
            return None;
        }
        rest = tail.trim_start().strip_prefix('=')?.trim_start();
        let first = rest.chars().next()?;
        let value;
        (value, rest) = match closing_quote(first) {
            Some(closing) => decode_quoted(&rest[first.len_utf8()..], closing)?,
            None => take_bare_value(rest)?,
        };
        if parameters.insert(key.to_owned(), value).is_some() {
            return None;
        }
    }
}

/// Runs to the next `key=`, so an unquoted `format=MMM d, yyyy` keeps its spaces.
fn take_bare_value(text: &str) -> Option<(String, &str)> {
    let starts_parameter = |text: &str| {
        let (key, tail) = take_key(text);
        !key.is_empty() && tail.trim_start().starts_with('=')
    };
    let mut end = 0;
    let mut index = 0;
    while let Some(c) = text[index..].chars().next() {
        if c.is_whitespace() {
            index = text.len() - text[index..].trim_start().len();
            if starts_parameter(&text[index..]) {
                break;
            }
        } else {
            index += c.len_utf8();
            end = index;
        }
    }
    (end > 0).then(|| (text[..end].to_owned(), &text[end..]))
}

fn decode_quoted(text: &str, closing: char) -> Option<(String, &str)> {
    let mut decoded = String::new();
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        if escaped {
            decoded.push(match c {
                '\\' | '"' => c,
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                _ => return None,
            });
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == closing {
            return Some((decoded, &text[index + c.len_utf8()..]));
        } else {
            decoded.push(c);
        }
    }
    None
}

// ---- Dates ----

struct DateToken {
    style: DateStyle,
    /// Signed amounts, applied in written order.
    offsets: Vec<(i64, char)>,
    format: Option<String>,
    locale: Option<String>,
}

/// `"+2y +5M"` or `"-3d"`.
fn parse_offsets(raw: &str) -> Option<Vec<(i64, char)>> {
    let pieces: Vec<_> = raw
        .split_whitespace()
        .map(|piece| {
            let unit = piece.chars().last().filter(|c| "mhdMy".contains(*c))?;
            let amount: i32 = piece[..piece.len() - 1].parse().ok()?;
            Some((amount as i64, unit))
        })
        .collect::<Option<_>>()?;
    (!pieces.is_empty()).then_some(pieces)
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];
const WEEKDAYS: [&str; 7] =
    ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// Days since 1970-01-01 in the proleptic Gregorian calendar.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

impl DateToken {
    fn format(&self, context: &Context) -> String {
        let now = context.now;
        let month = i64::from(now.month.clamp(1, 12));
        let mut days = days_from_civil(now.year.into(), month, now.day.into());
        let mut minutes = i64::from(now.hour) * 60 + i64::from(now.minute);
        for &(amount, unit) in &self.offsets {
            match unit {
                'm' => minutes += amount,
                'h' => minutes += amount * 60,
                'd' => days += amount,
                _ => {
                    let (y, m, d) = civil_from_days(days + minutes.div_euclid(1440));
                    minutes = minutes.rem_euclid(1440);
                    let months = y * 12 + m - 1 + if unit == 'y' { amount * 12 } else { amount };
                    let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
                    // 31 January plus a month is the last day of February.
                    let first = days_from_civil(y, m, 1);
                    let next = days_from_civil(y + m / 12, m % 12 + 1, 1);
                    days = first + (d - 1).min(next - first - 1);
                }
            }
        }
        days += minutes.div_euclid(1440);
        let minutes = minutes.rem_euclid(1440);
        let (year, month, day) = civil_from_days(days);
        let at = LocalTime {
            year: year.clamp(i32::MIN.into(), i32::MAX.into()) as i32,
            month: month as u32,
            day: day as u32,
            hour: (minutes / 60) as u32,
            minute: (minutes % 60) as u32,
            second: now.second,
        };
        let words = context.words.as_deref();
        match &self.format {
            Some(format) => write_date(format, at, words.unwrap_or(&English)),
            None => words.unwrap_or(&English).style(at, self.style, self.locale.as_deref()),
        }
    }
}

#[derive(Debug)]
struct English;

impl DateWords for English {
    fn style(&self, at: LocalTime, style: DateStyle, _: Option<&str>) -> String {
        let pattern = match style {
            DateStyle::Date => "MMM d, yyyy",
            DateStyle::Time => "h:mm\u{202F}a",
            DateStyle::DateTime => "MMM d, yyyy 'at' h:mm\u{202F}a",
            DateStyle::Weekday => "EEEE",
        };
        write_date(pattern, at, self)
    }
    fn month(&self, month: u32, short: bool) -> String {
        let name = MONTHS[(month as usize + 11) % 12];
        if short { &name[..3] } else { name }.into()
    }
    fn weekday(&self, day: u32, short: bool) -> String {
        let name = WEEKDAYS[day as usize % 7];
        if short { &name[..3] } else { name }.into()
    }
    fn half(&self, afternoon: bool) -> String {
        if afternoon { "PM" } else { "AM" }.into()
    }
}

/// The common letters of Unicode's date patterns; any other text is written as it is.
fn write_date(pattern: &str, at: LocalTime, words: &dyn DateWords) -> String {
    let (year, hour) = (i64::from(at.year), i64::from(at.hour));
    let weekday = (days_from_civil(year, at.month.into(), at.day.into()) + 4).rem_euclid(7) as u32;
    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut index = 0;
    let mut quoted = false;
    while index < chars.len() {
        let c = chars[index];
        if c == '\'' {
            if chars.get(index + 1) == Some(&'\'') {
                out.push('\'');
                index += 1;
            } else {
                quoted = !quoted;
            }
            index += 1;
            continue;
        }
        let count = if quoted { 1 } else { chars[index..].iter().take_while(|x| **x == c).count() };
        index += count;
        let number = |value: i64| format!("{value:0count$}");
        match c {
            _ if quoted => out.push(c),
            'y' if count == 2 => out.push_str(&format!("{:02}", year.rem_euclid(100))),
            'y' => out.push_str(&number(year)),
            'M' | 'L' if count > 2 => out.push_str(&words.month(at.month, count == 3)),
            'M' | 'L' => out.push_str(&number(at.month.into())),
            'd' => out.push_str(&number(at.day.into())),
            'E' => out.push_str(&words.weekday(weekday, count < 4)),
            'H' => out.push_str(&number(hour)),
            'h' => out.push_str(&number((hour + 11) % 12 + 1)),
            'm' => out.push_str(&number(at.minute.into())),
            's' => out.push_str(&number(at.second.into())),
            'a' => out.push_str(&words.half(hour >= 12)),
            _ => out.extend(std::iter::repeat_n(c, count)),
        }
    }
    out
}

#[cfg(test)]
mod tests;
