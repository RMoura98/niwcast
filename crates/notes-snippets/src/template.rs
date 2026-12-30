//! Snippet placeholders such as `{date}`, `{argument name="Who"}` and `{cursor}`.
//! Ported from Tinycast (AGPL-3.0): Tinycast/Features/Snippets/Model/SnippetTemplateEngine.swift
use crate::dates::{self, Locales, Moment, Style, Unit};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use unicode_segmentation::UnicodeSegmentation;

const MAX_DEPTH: usize = 5;
pub const DEFAULT_ARGUMENT: &str = "Argument";

/// What the template engine needs to know about a snippet. `id` decides ties and stops loops.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub keyword: Option<&'a str>,
    pub text: &'a str,
    pub enabled: bool,
}

/// Captured once, so nothing changes while the person fills in arguments.
pub struct Context<'a> {
    /// Newest first.
    pub clipboard: Vec<String>,
    pub selection: String,
    pub now: Moment,
    pub locales: &'a dyn Locales,
    pub uuid: &'a dyn Fn() -> String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Argument {
    pub name: String,
    pub options: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Expansion {
    pub text: String,
    /// Characters between the caret and the end.
    pub caret_from_end: Option<usize>,
    pub missing: Vec<Argument>,
}

#[derive(Default)]
struct Output {
    text: String,
    /// A byte offset into `text`.
    caret: Option<usize>,
    missing: Vec<Argument>,
}

pub fn expand(snippet: &Source, all: &[Source], context: &Context, arguments: &HashMap<String, String>) -> Expansion {
    let mut all = all.to_vec();
    all.sort_by_key(|s| s.id);
    let mut out = Output::default();
    let mut visited = vec![snippet.id];
    Run { all: &all, context, arguments }.write(snippet.text, &mut visited, &mut out);
    Expansion {
        caret_from_end: out.caret.map(|at| out.text[at..].graphemes(true).count()),
        text: out.text,
        missing: out.missing,
    }
}

/// Whether the template, or one it includes, uses the selected text. Asked before the text is read.
pub fn reads_selection(snippet: &Source, all: &[Source]) -> bool {
    fn look(text: &str, all: &[Source], seen: &mut HashSet<String>) -> bool {
        parse(text).into_iter().any(|segment| match segment {
            Segment::Selection(_) => true,
            Segment::Snippet(key, _) => {
                seen.insert(key.to_lowercase()) && find(&key, all).is_some_and(|s| look(s.text, all, seen))
            }
            _ => false,
        })
    }
    look(snippet.text, all, &mut HashSet::new())
}

fn find<'a, 'b>(key: &str, all: &'b [Source<'a>]) -> Option<&'b Source<'a>> {
    let key = key.to_lowercase();
    // A disabled snippet doesn't expand alone, so including it must not make it.
    let enabled = || all.iter().filter(|s| s.enabled);
    enabled()
        .find(|s| s.name.to_lowercase() == key)
        .or_else(|| enabled().find(|s| s.keyword.is_some_and(|k| k.to_lowercase() == key)))
}

struct Run<'a> {
    all: &'a [Source<'a>],
    context: &'a Context<'a>,
    arguments: &'a HashMap<String, String>,
}

impl<'a> Run<'a> {
    fn write(&self, text: &'a str, visited: &mut Vec<&'a str>, out: &mut Output) {
        for segment in parse(text) {
            match segment {
                Segment::Literal(s) => out.text += s,
                Segment::Clipboard(n, m) => {
                    out.text += &apply(&m, self.context.clipboard.get(n).map_or("", String::as_str))
                }
                Segment::Selection(m) => out.text += &apply(&m, &self.context.selection),
                Segment::Uuid(m) => out.text += &apply(&m, &(self.context.uuid)()),
                Segment::Date(date, m) => out.text += &apply(&m, &self.date(&date)),
                Segment::Argument { argument, default, source, modifiers } => {
                    match self.arguments.get(&argument.name).or(default.as_ref()) {
                        Some(value) => out.text += &apply(&modifiers, value),
                        None => {
                            out.text += source;
                            if out.missing.iter().all(|a| a.name != argument.name) {
                                out.missing.push(argument);
                            }
                        }
                    }
                }
                Segment::Cursor => {
                    out.caret.get_or_insert(out.text.len());
                }
                Segment::Snippet(key, source) => match find(&key, self.all) {
                    Some(target) if visited.len() <= MAX_DEPTH && !visited.contains(&target.id) => {
                        visited.push(target.id);
                        self.write(target.text, visited, out);
                        visited.pop();
                    }
                    _ => out.text += source,
                },
            }
        }
    }

    fn date(&self, date: &Date) -> String {
        let at = date.offsets.iter().fold(self.context.now, |at, (unit, n)| at.plus(*unit, *n).unwrap_or(at));
        match &date.format {
            Some(format) => dates::format(&at, format, self.context.locales),
            None => self.context.locales.style(&at, date.style, date.locale.as_deref()),
        }
    }
}

#[derive(Clone, Copy)]
enum Modifier {
    Uppercase,
    Lowercase,
    Trim,
    PercentEncode,
    JsonStringify,
    /// Turns off automatic formatting. Snippets have none, so it does nothing.
    Raw,
}

fn apply(modifiers: &[Modifier], value: &str) -> String {
    modifiers.iter().fold(value.to_owned(), |v, m| match m {
        Modifier::Uppercase => v.to_uppercase(),
        Modifier::Lowercase => v.to_lowercase(),
        Modifier::Trim => v.trim().into(),
        Modifier::Raw => v,
        Modifier::PercentEncode => v
            .bytes()
            .map(|b| match b {
                b'-' | b'.' | b'_' | b'~' => char::from(b).to_string(),
                b if b.is_ascii_alphanumeric() => char::from(b).to_string(),
                b => format!("%{b:02X}"),
            })
            .collect(),
        // The quotes are the template's job.
        Modifier::JsonStringify => {
            let quoted = serde_json::Value::from(v).to_string();
            quoted[1..quoted.len() - 1].into()
        }
    })
}

struct Date {
    style: Style,
    offsets: Vec<(Unit, i64)>,
    format: Option<String>,
    locale: Option<String>,
}

enum Segment<'a> {
    Literal(&'a str),
    Clipboard(usize, Vec<Modifier>),
    Selection(Vec<Modifier>),
    Date(Date, Vec<Modifier>),
    Uuid(Vec<Modifier>),
    Argument { argument: Argument, default: Option<String>, source: &'a str, modifiers: Vec<Modifier> },
    Cursor,
    Snippet(String, &'a str),
}

/// Anything that isn't a valid placeholder stays as it was written.
fn parse(source: &str) -> Vec<Segment<'_>> {
    let mut segments = vec![];
    let mut rest = source;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|i| i + open) else { break };
        if open > 0 {
            segments.push(Segment::Literal(&rest[..open]));
        }
        match placeholder(&rest[open + 1..close], &rest[open..=close]) {
            Some(segment) => {
                segments.push(segment);
                rest = &rest[close + 1..];
            }
            None => {
                segments.push(Segment::Literal("{"));
                rest = &rest[open + 1..];
            }
        }
    }
    if !rest.is_empty() {
        segments.push(Segment::Literal(rest));
    }
    segments
}

fn placeholder<'a>(body: &str, source: &'a str) -> Option<Segment<'a>> {
    let mut parts = split_pipes(body)?.into_iter();
    let head = parts.next()?;
    let modifiers = parts
        .map(|m| {
            Some(match m {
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

    // These two make no text of their own, so they take no modifiers.
    if head == "cursor" {
        return modifiers.is_empty().then_some(Segment::Cursor);
    }
    if let Some(key) = head.strip_prefix("snippet:") {
        let key = key.trim();
        return (!key.is_empty() && modifiers.is_empty()).then(|| Segment::Snippet(key.into(), source));
    }

    let (command, mut values) = token(head)?;
    let mut take = |key: &str| values.remove(key);
    let segment = match command.as_str() {
        "clipboard" => {
            let offset = take("offset").map_or(Some(0), |o| o.parse().ok())?;
            Segment::Clipboard(offset, modifiers)
        }
        // `selectedText` and `query` are spellings from imported snippets.
        "selection" | "selectedtext" => Segment::Selection(modifiers),
        "uuid" => Segment::Uuid(modifiers),
        "date" | "time" | "datetime" | "day" => {
            let style = match command.as_str() {
                "date" => Style::Date,
                "time" => Style::Time,
                "datetime" => Style::DateTime,
                _ => Style::Weekday,
            };
            let (format, locale) = (take("format"), take("locale"));
            // Asking for both is ambiguous.
            if format.is_some() && locale.is_some() || [&format, &locale].iter().any(|v| v.as_deref() == Some("")) {
                return None;
            }
            let offsets = take("offset").map_or(Some(vec![]), |o| offsets(&o))?;
            Segment::Date(Date { style, offsets, format, locale }, modifiers)
        }
        "argument" | "query" => {
            let name = take("name").map_or(DEFAULT_ARGUMENT.into(), |n| n.trim().to_owned());
            let options: Option<Vec<String>> = take("options")
                .map(|o| o.split(',').map(str::trim).filter(|o| !o.is_empty()).map(String::from).collect());
            if name.is_empty() || options.as_ref().is_some_and(Vec::is_empty) {
                return None;
            }
            let argument = Argument { name, options: options.unwrap_or_default() };
            Segment::Argument { argument, default: take("default"), source, modifiers }
        }
        "snippet" => {
            let name = take("name")?.trim().to_owned();
            if name.is_empty() || !modifiers.is_empty() {
                return None;
            }
            Segment::Snippet(name, source)
        }
        _ => return None,
    };
    // Anything left is a setting this placeholder doesn't have.
    values.is_empty().then_some(segment)
}

/// `+2y -3d`, applied in the order written.
fn offsets(raw: &str) -> Option<Vec<(Unit, i64)>> {
    let parsed = raw
        .split_whitespace()
        .map(|piece| {
            let unit = piece.chars().next_back()?;
            let amount = piece[..piece.len() - unit.len_utf8()].parse().ok()?;
            let unit = match unit {
                'm' => Unit::Minute,
                'h' => Unit::Hour,
                'd' => Unit::Day,
                'M' => Unit::Month,
                'y' => Unit::Year,
                _ => return None,
            };
            Some((unit, amount))
        })
        .collect::<Option<Vec<_>>>()?;
    (!parsed.is_empty()).then_some(parsed)
}

/// Curly quotes count too: text editors put them in.
fn closing_quote(open: char) -> Option<char> {
    match open {
        '"' => Some('"'),
        '\u{201C}' => Some('\u{201D}'),
        _ => None,
    }
}

/// Splits on pipes outside quotes.
fn split_pipes(body: &str) -> Option<Vec<&str>> {
    let (mut parts, mut start, mut quote, mut escaped) = (vec![], 0, None, false);
    for (i, c) in body.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(end) = quote {
            escaped = c == '\\';
            if c == end {
                quote = None;
            }
        } else if c == '|' {
            parts.push(body[start..i].trim());
            start = i + 1;
        } else {
            quote = closing_quote(c);
        }
    }
    parts.push(body[start..].trim());
    (quote.is_none() && !escaped && parts.iter().all(|p| !p.is_empty())).then_some(parts)
}

fn word(s: &str) -> (&str, &str) {
    s.split_at(s.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(s.len()))
}

/// `date offset="+1d"` becomes the command and its settings. Values may go without quotes.
fn token(head: &str) -> Option<(String, HashMap<String, String>)> {
    let (command, mut rest) = word(head.trim_start());
    if command.is_empty() {
        return None;
    }
    let mut values = HashMap::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return Some((command.to_lowercase(), values));
        }
        let (key, after) = word(rest);
        rest = after.trim_start().strip_prefix('=').filter(|_| !key.is_empty())?.trim_start();
        let value = match rest.chars().next().and_then(closing_quote) {
            Some(end) => {
                let open = rest.chars().next()?.len_utf8();
                quoted(&mut rest, open, end)?
            }
            None => bare(&mut rest)?,
        };
        if values.insert(key.to_owned(), value).is_some() {
            return None;
        }
    }
}

/// Runs to the next `key=`, so `format=MMM d, yyyy` keeps its spaces.
fn bare(rest: &mut &str) -> Option<String> {
    let mut end = 0;
    let mut at = 0;
    while at < rest.len() {
        let tail = &rest[at..];
        let c = tail.chars().next()?;
        if c.is_whitespace() {
            let next = tail.trim_start();
            let (key, after) = word(next);
            if !key.is_empty() && after.trim_start().starts_with('=') {
                break;
            }
            at = rest.len() - next.len();
        } else {
            at += c.len_utf8();
            end = at;
        }
    }
    let value = rest[..end].to_owned();
    *rest = &rest[end..];
    (!value.is_empty()).then_some(value)
}

fn quoted(rest: &mut &str, open: usize, end: char) -> Option<String> {
    let mut value = String::new();
    let mut escaped = false;
    for (i, c) in rest.char_indices().skip_while(|(i, _)| *i < open) {
        if escaped {
            value.push(match c {
                '\\' | '"' => c,
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                _ => return None,
            });
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == end {
            *rest = &rest[i + c.len_utf8()..];
            return Some(value);
        } else {
            value.push(c);
        }
    }
    None
}

/// Cases from Tinycast's SnippetsTests+Templates.swift.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::dates::English;

    fn snippet<'a>(id: &'a str, name: &'a str, text: &'a str) -> Source<'a> {
        Source { id, name, keyword: None, text, enabled: true }
    }

    fn run(text: &str, all: &[Source], arguments: &[(&str, &str)]) -> Expansion {
        run_from_link(text, all, arguments, &["  newest  ", "older", "oldest"], "Picked")
    }

    fn run_from_link(text: &str, all: &[Source], arguments: &[(&str, &str)], clips: &[&str], selection: &str) -> Expansion {
        let context = Context {
            clipboard: clips.iter().map(|s| s.to_string()).collect(),
            selection: selection.into(),
            now: Moment { year: 2026, month: 7, day: 24, hour: 13, minute: 5, second: 0 },
            locales: &English,
            uuid: &|| "id".into(),
        };
        let arguments = arguments.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        expand(&snippet("root", "Root", text), all, &context, &arguments)
    }

    #[test]
    fn dates() {
        for (template, expected) in [
            ("{datetime}", "Jul 24, 2026 at 1:05 PM"),
            ("{day}", "Friday"),
            (r#"{date offset="+1d"}"#, "Jul 25, 2026"),
            ("{day offset=-3d}", "Tuesday"),
            (r#"{date offset="+2y +5M"}"#, "Dec 24, 2028"),
            (r#"{time offset="+3h +30m"}"#, "4:35 PM"),
            (r#"{date offset="-1d" format="yyyy-MM-dd"}"#, "2026-07-23"),
            ("{date format=MMMM d, yyyy}", "July 24, 2026"),
            ("{date format=MMM d offset=+1d}", "Jul 25"),
            ("{date offset=+1d format=MMM d}", "Jul 25"),
            (r#"{date format="yyyy|MM"}"#, "2026|07"),
            ("{date format=\u{201C}yyyy|MM\u{201D}}", "2026|07"),
            (r#"{"generated":"{date}"}"#, r#"{"generated":"Jul 24, 2026"}"#),
        ] {
            assert_eq!(run(template, &[], &[]).text, expected, "{template}");
        }
    }

    #[test]
    fn invalid_placeholders_stay_as_written() {
        for template in [
            r#"{date offset="+1w"}"#, r#"{date offset="d"}"#, r#"{date format="yyyy" locale="fr-FR"}"#,
            "{date format=}", "{clipboard offset=-1}", "{clipboard | shout}", "{cursor | uppercase}",
            r#"{argument name="Tone" options=", "}"#, "{date format=\u{201C}yyyy}", "{weather}", "{}", "{", "a } {b",
            r#"{date style="long"}"#, r#"{date offset="+1d" offset="+2d"}"#, r#"{date format="yyyy}"#,
            "{uuid offset=1}", "{selection offset=1}", "{ | }", "{date é=1}", "{date offset=é}",
        ] {
            assert_eq!(run(template, &[], &[]).text, template);
        }
    }

    #[test]
    fn values_and_modifiers() {
        for (template, expected) in [
            ("{clipboard}", "  newest  "),
            ("{clipboard offset=1}|{clipboard offset=2}|{clipboard offset=9}", "older|oldest|"),
            ("{selection | uppercase}|{SelectedText | lowercase}", "PICKED|picked"),
            ("{clipboard | trim | uppercase}", "NEWEST"),
            ("{clipboard | raw}", "  newest  "),
            ("{uuid}", "id"),
        ] {
            assert_eq!(run(template, &[], &[]).text, expected, "{template}");
        }
        assert_eq!(run(r#"{argument name="U" | percent-encode}"#, &[], &[("U", "a b/c?é~g-h")]).text, "a%20b%2Fc%3F%C3%A9~g-h");
        assert_eq!(run(r#"{argument name="J" | json-stringify}"#, &[], &[("J", "a\"b\\c\nd")]).text, r#"a\"b\\c\nd"#);
    }

    #[test]
    fn arguments() {
        let tone = r#"{argument name="Tone" default="happy"}"#;
        assert_eq!(run(tone, &[], &[]).text, "happy");
        assert_eq!(run(tone, &[], &[("Tone", "sad")]).text, "sad");
        let result = run("{argument options=\u{201C}a@x.dev, b@x.dev\u{201D}}{query}{argument name=Who}", &[], &[]);
        assert_eq!(result.missing.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Argument", "Who"]);
        assert_eq!(result.missing[0].options, ["a@x.dev", "b@x.dev"]);
        // Placeholder-shaped values are text.
        let result = run_from_link("{clipboard}|{argument}", &[], &[("Argument", "{cursor}")], &["{date} 📋"], "");
        assert_eq!((result.text.as_str(), result.caret_from_end), ("{date} 📋|{cursor}", None));
        assert_eq!(run("{argument name=\u{201C}Say \"hi\"\u{201D} default=x}", &[], &[]).text, "x");
    }

    #[test]
    fn references() {
        let z = snippet("z", "Child", "Z");
        let a = Source { keyword: Some("!CHILD"), ..snippet("a", "Child", "A") };
        let k = Source { keyword: Some("!Key"), ..snippet("k", "Other", "K") };
        let off = Source { enabled: false, ..snippet("o", "Off", "Secret") };
        let all = [z, k, a, off];
        assert_eq!(run("{snippet:cHiLd}|{snippet:!kEy}|{snippet:missing}", &all, &[]).text, "A|K|{snippet:missing}");
        assert_eq!(run(r#"{snippet name="Off"}{snippet:Off}"#, &all, &[]).text, r#"{snippet name="Off"}{snippet:Off}"#);

        let loops = [snippet("root", "Root", "{snippet:B}"), snippet("b", "B", "b{snippet:Root}")];
        assert_eq!(run("{snippet:B}", &loops, &[]).text, "b{snippet:Root}");
        let names: Vec<(String, String)> = (0..8).map(|i| (format!("S{i}"), format!("{{snippet:S{}}}", i + 1))).collect();
        let deep: Vec<Source> = names.iter().map(|(n, t)| snippet(n, n, t)).collect();
        assert_eq!(run("{snippet:S1}", &deep, &[]).text, "{snippet:S6}");

        let quoting = [snippet("q", "Quoting", "> {selection}")];
        assert!(reads_selection(&snippet("r", "R", "{snippet:Quoting}"), &quoting));
        assert!(!reads_selection(&snippet("r", "R", "{clipboard}{selection offset=1}"), &quoting));
        assert!(!reads_selection(&loops[0], &loops));
    }

    #[test]
    fn caret() {
        let child = snippet("c", "Cursor Child", "👨‍👩‍👧‍👦{cursor}é{cursor}");
        let result = run("🙂{snippet:Cursor Child}終{cursor}", &[child], &[]);
        assert_eq!((result.text.as_str(), result.caret_from_end), ("🙂👨‍👩‍👧‍👦é終", Some(2)));
    }
}
