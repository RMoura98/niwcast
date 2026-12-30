//! The words in a copy that holds only formatted text. When to use it, and how much, follow Tinycast's
//! `Features/Clipboard/Service/ClipboardManager.swift` (AGPL-3.0). There the Mac turns the formats into text;
//! this small reader is new, and drops everything it doesn't know.
#![cfg_attr(not(windows), allow(dead_code))]

pub(crate) const MAX_HTML_BYTES: usize = 256 * 1024;
pub(crate) const MAX_RTF_BYTES: usize = 4 << 20;

/// Collects words, with one space at most between them and one line break where a block ends.
#[derive(Default)]
struct Words {
    out: String,
    /// What goes before the next word: a space, a tab or a line break.
    gap: Option<char>,
}

impl Words {
    fn space(&mut self) {
        self.gap.get_or_insert(' ');
    }
    fn tab(&mut self) {
        if self.gap != Some('\n') {
            self.gap = Some('\t');
        }
    }
    fn line(&mut self) {
        self.gap = Some('\n');
    }
    fn push(&mut self, c: char) {
        if let Some(gap) = self.gap.take().filter(|_| !self.out.is_empty()) {
            self.out.push(gap);
        }
        self.out.push(c);
    }
}

fn finish(text: String) -> Option<String> {
    let text = text.trim_matches(['\n', '\r', ' ']).to_owned();
    (!text.trim().is_empty()).then_some(text)
}

/// The clipboard's `HTML Format`: a header of `Name:value` lines, then the page with what was copied inside.
pub(crate) fn from_html(copied: &[u8]) -> Option<String> {
    let whole = String::from_utf8_lossy(copied);
    let offset = |name: &str| {
        let line = whole.lines().take(12).find_map(|l| l.strip_prefix(name))?;
        line.trim().parse::<usize>().ok()
    };
    let part = offset("StartFragment:").zip(offset("EndFragment:")).and_then(|(from, to)| copied.get(from..to));
    let html = match part {
        Some(part) => String::from_utf8_lossy(part),
        None => whole.find('<').map(|at| whole[at..].to_owned().into())?,
    };
    let mut words = Words::default();
    let mut rest: &str = html.trim_end_matches('\0');
    let mut verbatim = 0usize;
    while let Some(c) = rest.chars().next() {
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let is_tag = c == '<' && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || "/!?".contains(c));
        if is_tag {
            let end = tag_end(rest);
            let name: String =
                rest[1..end].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '/').collect::<String>().to_ascii_lowercase();
            rest = rest.get(end + 1..).unwrap_or("");
            match name.trim_end_matches('/') {
                // Their content is never shown.
                hidden @ ("script" | "style" | "head" | "title" | "template" | "noscript") => {
                    let close = format!("</{hidden}");
                    let at = rest.to_ascii_lowercase().find(&close).unwrap_or(rest.len());
                    rest = &rest[at..];
                }
                "br" => words.out.extend(words.gap.take().filter(|g| *g == '\n').into_iter().chain(['\n'])),
                "td" | "th" => words.tab(),
                "pre" | "textarea" => {
                    verbatim += 1;
                    words.line();
                }
                "/pre" | "/textarea" => {
                    verbatim = verbatim.saturating_sub(1);
                    words.line();
                }
                "li" => {
                    words.line();
                    words.push('•');
                    words.space();
                }
                other if BLOCKS.contains(&other.trim_start_matches('/')) => words.line(),
                _ => {}
            }
            continue;
        }
        if c == '&' {
            if let Some((found, len)) = entity(rest) {
                found.chars().for_each(|c| words.push(c));
                rest = &rest[len..];
                continue;
            }
        }
        rest = &rest[c.len_utf8()..];
        if verbatim > 0 && c != '\r' {
            words.push(c);
        } else if c.is_ascii_whitespace() {
            words.space();
        } else {
            words.push(c);
        }
    }
    finish(words.out)
}

const BLOCKS: &[&str] = &[
    "address", "article", "aside", "blockquote", "body", "dd", "div", "dl", "dt", "figcaption", "figure", "footer", "form", "h1",
    "h2", "h3", "h4", "h5", "h6", "header", "hr", "li", "main", "nav", "ol", "p", "section", "table", "tr", "ul",
];

/// Where a tag closes, past any `>` inside quotes.
fn tag_end(tag: &str) -> usize {
    let mut quote = None;
    for (at, c) in tag.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if q == c => quote = None,
            (None, '>') => return at,
            _ => {}
        }
    }
    // A stray quote. The first `>` it is, then.
    tag.find('>').unwrap_or(tag.len())
}

/// The characters behind `&…;` at the start of `text`, and how long that was.
fn entity(text: &str) -> Option<(String, usize)> {
    let end = text.bytes().take(12).position(|b| b == b';')?;
    let name = &text[1..end];
    let found = if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        char::from_u32(code).filter(|c| *c != '\0')?
    } else {
        match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => ' ',
            "ndash" => '–',
            "mdash" => '—',
            "hellip" => '…',
            "lsquo" => '‘',
            "rsquo" => '’',
            "ldquo" => '“',
            "rdquo" => '”',
            "laquo" => '«',
            "raquo" => '»',
            "bull" => '•',
            "middot" => '·',
            "copy" => '©',
            "reg" => '®',
            "trade" => '™',
            "deg" => '°',
            "euro" => '€',
            "pound" => '£',
            "times" => '×',
            _ => return None,
        }
    };
    Some((if found == '\u{a0}' { ' ' } else { found }.into(), end + 1))
}

/// Windows' Western characters from 0x80 to 0x9f. The rest are the same in Unicode.
const WESTERN: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•',
    '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

#[derive(Clone, Copy)]
struct Group {
    /// Fonts, colours, pictures and other parts that aren't the text.
    hidden: bool,
    /// How many characters stand in for one `\u` in programs that don't know it.
    stand_ins: usize,
}

fn write(out: &mut Vec<u16>, c: char, now: Group, skip: &mut usize) {
    if *skip > 0 {
        *skip -= 1;
    } else if !now.hidden {
        out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
}

/// Rich Text Format, as `Rich Text Format` on the clipboard.
pub(crate) fn from_rtf(copied: &[u8]) -> Option<String> {
    if !copied.starts_with(b"{\\rtf") {
        return None;
    }
    // Units, because `\u` writes an emoji as two halves.
    let mut out: Vec<u16> = vec![];
    let mut groups = vec![];
    let mut now = Group { hidden: false, stand_ins: 1 };
    let mut skip = 0;
    let mut at = 0;
    while let Some(&byte) = copied.get(at) {
        at += 1;
        match byte {
            b'{' => {
                groups.push(now);
                skip = 0;
            }
            b'}' => {
                now = groups.pop()?;
                skip = 0;
            }
            b'\r' | b'\n' | 0 => {}
            b'\\' => {
                let Some(&next) = copied.get(at) else { break };
                if !next.is_ascii_alphabetic() {
                    at += 1;
                    match next {
                        b'\'' => {
                            let code = copied.get(at..at + 2).and_then(|h| std::str::from_utf8(h).ok());
                            let code = code.and_then(|h| u8::from_str_radix(h, 16).ok());
                            at += 2;
                            if let Some(code) = code {
                                write(&mut out, western(code), now, &mut skip);
                            }
                        }
                        b'*' => now.hidden = true,
                        b'~' => write(&mut out, ' ', now, &mut skip),
                        b'_' => write(&mut out, '-', now, &mut skip),
                        b'\r' | b'\n' => write(&mut out, '\n', now, &mut skip),
                        b'{' | b'}' | b'\\' => write(&mut out, next.into(), now, &mut skip),
                        _ => {}
                    }
                    continue;
                }
                let from = at;
                while copied.get(at).is_some_and(u8::is_ascii_alphabetic) {
                    at += 1;
                }
                let word = std::str::from_utf8(&copied[from..at]).ok()?;
                let digits = at;
                if copied.get(at) == Some(&b'-') {
                    at += 1;
                }
                while copied.get(at).is_some_and(u8::is_ascii_digit) {
                    at += 1;
                }
                let number: Option<i64> = std::str::from_utf8(&copied[digits..at]).ok()?.parse().ok();
                if copied.get(at) == Some(&b' ') {
                    at += 1;
                }
                match word {
                    "par" | "line" | "row" | "sect" | "page" => write(&mut out, '\n', now, &mut skip),
                    "tab" | "cell" => write(&mut out, '\t', now, &mut skip),
                    "emdash" => write(&mut out, '—', now, &mut skip),
                    "endash" => write(&mut out, '–', now, &mut skip),
                    "lquote" => write(&mut out, '‘', now, &mut skip),
                    "rquote" => write(&mut out, '’', now, &mut skip),
                    "ldblquote" => write(&mut out, '“', now, &mut skip),
                    "rdblquote" => write(&mut out, '”', now, &mut skip),
                    "bullet" => write(&mut out, '•', now, &mut skip),
                    "uc" => now.stand_ins = number.unwrap_or(1).clamp(0, 16) as usize,
                    "u" => {
                        // Written as a signed number of 16 bits.
                        if let (Some(n), false) = (number, now.hidden) {
                            out.push((n & 0xffff) as u16);
                        }
                        skip = now.stand_ins;
                    }
                    "bin" => at += number.unwrap_or(0).max(0) as usize,
                    "fonttbl" | "colortbl" | "stylesheet" | "info" | "pict" | "object" | "header" | "headerl" | "headerr" | "headerf"
                    | "footer" | "footerl" | "footerr" | "footerf" | "footnote" | "fldinst" | "listtable" | "listoverridetable" | "themedata" => {
                        now.hidden = true
                    }
                    _ => {}
                }
            }
            _ => write(&mut out, western(byte), now, &mut skip),
        }
    }
    finish(String::from_utf16_lossy(&out))
}

fn western(byte: u8) -> char {
    if (0x80..0xa0).contains(&byte) { WESTERN[usize::from(byte) - 0x80] } else if byte == 0xa0 { ' ' } else { byte.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copied(fragment: &str) -> Vec<u8> {
        let page = |from: usize, to: usize| {
            format!("Version:0.9\r\nStartHTML:00000000\r\nEndHTML:00000000\r\nStartFragment:{from:08}\r\nEndFragment:{to:08}\r\n<html><head><title>No</title></head><body>not this<!--StartFragment-->{fragment}<!--EndFragment--></body></html>")
        };
        let from = page(0, 0).find(fragment).unwrap();
        page(from, from + fragment.len()).into_bytes()
    }

    #[test]
    fn html_becomes_its_words() {
        for (html, text) in [
            ("<p>Olá <b>you</b>,\n  and&nbsp;all</p><p>second &amp; last &#8364;&#x2713;</p>", "Olá you, and all\nsecond & last €✓"),
            ("<style>p > b {}</style><script>if (a < b) {}</script>only", "only"),
            ("one<br>two<br/><br>three", "one\ntwo\n\nthree"),
            ("<ul><li>a</li><li>b</li></ul>", "• a\n• b"),
            ("<table><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></table>", "1\t2\n3\t4"),
            ("<pre>a\n  b</pre>", "a\n  b"),
            ("<a title=\"x > y\">link</a> a < b &unknown; &", "link a < b &unknown; &"),
        ] {
            assert_eq!(from_html(&copied(html)).as_deref(), Some(text), "{html}");
        }
        assert_eq!(from_html(&copied("<img src='a.png'>")), None);
        assert_eq!(from_html(b"<b>no header</b>\0").as_deref(), Some("no header"));
        for broken in [&b""[..], b"StartFragment:9\r\nEndFragment:5\r\n<b", b"<!-- open", b"<style>x", b"&#xffffffff;", b"<\xff&\xc3;"] {
            let _ = from_html(broken);
        }
    }

    #[test]
    fn rtf_becomes_its_words() {
        let rtf = br"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fnil Segoe UI;}}{\colortbl;\red0\green0\blue0;}{\*\generator Riched20;}\uc1\pard\f0 Ol\'e1 \b you\b0\par
second \u8364?\u-10179?\u-8704? \{x\}\tab end\'97{\pict\wmetafile8 0102}\par}";
        assert_eq!(from_rtf(rtf).as_deref(), Some("Olá you\nsecond €😀 {x}\tend—"));
        assert_eq!(from_rtf(br"{\rtf1 {\pict 00}}"), None);
        assert_eq!(from_rtf(b"plain"), None);
        for broken in [&br"{\rtf1 a\"[..], br"{\rtf1 }}}", br"{\rtf1\bin99999999999 x", br"{\rtf1 \'z", br"{\rtf1 \u"] {
            let _ = from_rtf(broken);
        }
    }
}
