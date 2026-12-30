//! Fits a transcript to the text around the caret.
// Ported from Tinycast: Tinycast/Features/Dictation/Model/DictationTextFormatter.swift

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Context {
    trailing: Option<char>,
    last_visible: Option<char>,
    new_paragraph: bool,
    following: Option<char>,
}

impl Context {
    pub fn new(before: &str, after: &str) -> Self {
        let tail = before.trim_end();
        Self {
            trailing: before.chars().next_back(),
            last_visible: tail.chars().next_back(),
            new_paragraph: before[tail.len()..].contains(['\n', '\r', '\u{2028}', '\u{2029}']),
            following: after.chars().next(),
        }
    }
}

/// Drops words at the start of `text` that repeat the end of `previous`. Live pieces overlap, so they often do.
pub fn strip_echo(text: &str, previous: &str) -> String {
    let plain = |w: &str| w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
    let mut tail: Vec<String> = previous.split_whitespace().rev().take(8).map(plain).collect();
    tail.reverse();
    let head: Vec<String> = text.split_whitespace().map(plain).collect();
    let mut drop = 0;
    for skip in 0..head.len().min(3) {
        let least = if skip == 0 { 1 } else { skip + 1 };
        for run in (least..=tail.len().min(head.len() - skip)).rev() {
            if head[skip..skip + run] == tail[tail.len() - run..] {
                drop = drop.max(skip + run);
                break;
            }
        }
    }
    let mut rest = text;
    for _ in 0..drop {
        rest = rest.trim_start();
        rest = &rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..];
    }
    if rest.trim().is_empty() { String::new() } else { rest.to_owned() }
}

pub fn format(transcript: &str, context: Option<&Context>, adapt_capitalization: bool) -> String {
    let mut text = transcript.trim().to_owned();
    let (Some(context), Some(first)) = (context, text.chars().next()) else { return text };
    if adapt_capitalization && first.is_alphabetic() {
        let starts_sentence = context.new_paragraph || context.last_visible.is_none_or(|c| ".!?".contains(c));
        let rest = &text[first.len_utf8()..];
        text = if starts_sentence {
            first.to_uppercase().chain(rest.chars()).collect()
        } else {
            first.to_lowercase().chain(rest.chars()).collect()
        };
    }
    let closing = ".,!?;:)]}/\"'”";
    if context.trailing.is_some_and(|c| !c.is_whitespace() && !"([{/\"'‘’“—-".contains(c))
        && text.chars().next().is_some_and(|c| !closing.contains(c))
    {
        text.insert(0, ' ');
    }
    if context.following.is_some_and(|c| !c.is_whitespace() && !closing.contains(c)) {
        text.push(' ');
    }
    text
}

// The cases are from Tinycast: Tests/TinycastTests/Features/Dictation/DictationTests.swift
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_context_only_the_outer_space_goes() {
        assert_eq!(format("  Hello. \n", None, true), "Hello.");
        assert_eq!(format("  ", Some(&Context::default()), true), "");
    }

    #[test]
    fn capitals_and_spaces_follow_the_text() {
        for (text, before, after, expected) in [
            ("hello", "", "", "Hello"),
            ("World", "Hello", "", " world"),
            ("world", "Hello.", "", " World"),
            ("hello", "Wait. ", "", "Hello"),
            ("hello", "Wait\n  ", "", "Hello"),
            ("World", "Hello ", "again", "world "),
            ("hello", "(", ")", "hello"),
            ("application", "l’", "", "application"),
        ] {
            assert_eq!(format(text, Some(&Context::new(before, after)), true), expected, "{text:?} after {before:?}");
        }
        for (text, before, after, expected) in [
            ("Tinycast", "Use", "again", " Tinycast "),
            ("world", "Hello.", "", " world"),
            ("hello", "", "", "hello"),
            ("World.", "Hello ", ")", "World."),
        ] {
            assert_eq!(format(text, Some(&Context::new(before, after)), false), expected, "{text:?} after {before:?}");
        }
    }

    #[test]
    fn echoes_are_stripped() {
        for (text, previous, expected) in [
            (" world peace", "Hello world", " peace"),
            ("theatre tickets", "said the", "theatre tickets"),
            (" world", "Hello world", ""),
            ("good morning", "Hello world", "good morning"),
            (" hello", "", " hello"),
            ("Für, Jonathan", "kein kuchen für", " Jonathan"),
            ("ein Kuchen für Jonathan", "aber kein Kuchen für", " Jonathan"),
            ("äh also weiter gehts", "und dann", "äh also weiter gehts"),
        ] {
            assert_eq!(strip_echo(text, previous), expected, "{text:?} after {previous:?}");
        }
    }
}
