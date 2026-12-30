//! What a copied text is: a colour, a link, an email address or plain text.
//! Ported from Tinycast's `Features/Clipboard/Model/ClipboardFilter.swift` (AGPL-3.0).

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextForm {
    Plain,
    Color,
    Link,
    Email,
}

/// A link or an address is one short token, so anything longer is prose.
const DETECTION_LIMIT: usize = 2048;

/// Without a scheme a link needs a common ending, or every `report.pdf` reads as one.
const COMMON_TLDS: &[&str] = &[
    "com", "org", "net", "edu", "gov", "io", "co", "ai", "app", "dev", "me", "info", "biz", "xyz", "tv", "ly", "gg",
    "to", "uk", "us", "eu", "de", "fr", "es", "pt", "it", "nl", "se", "no", "fi", "dk", "ch", "at", "be", "ie", "cz",
    "ru", "ua", "tr", "cn", "jp", "kr", "hk", "sg", "au", "nz", "ca", "mx", "br", "ar", "za",
];

pub(crate) fn classify(text: &str) -> TextForm {
    if text.len() > DETECTION_LIMIT {
        return TextForm::Plain;
    }
    let token = text.trim();
    if token.is_empty() {
        return TextForm::Plain;
    }
    // Before the whitespace check: `rgb(255, 87, 51)` is one value written with spaces.
    if is_color(token) {
        return TextForm::Color;
    }
    if token.contains(char::is_whitespace) {
        return TextForm::Plain;
    }
    if token.to_ascii_lowercase().starts_with("mailto:") {
        return TextForm::Email;
    }
    if let Some((scheme, _)) = token.split_once("://") {
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphabetic() || "+-.".contains(c)) {
            return TextForm::Link;
        }
    }
    if let Some((local, domain)) = token.split_once('@') {
        if !local.is_empty() && !domain.contains('@') && top_level_label(domain).is_some() {
            return TextForm::Email;
        }
    }
    if is_bare_domain(token) {
        TextForm::Link
    } else {
        TextForm::Plain
    }
}

fn is_bare_domain(token: &str) -> bool {
    let host = token.split(['/', '?', '#', ':']).next().unwrap_or("");
    if host.to_ascii_lowercase().starts_with("www.") {
        return true;
    }
    !host.contains(char::is_uppercase) && top_level_label(host).is_some_and(|t| COMMON_TLDS.contains(&t))
}

fn top_level_label(host: &str) -> Option<&str> {
    let labels: Vec<&str> = host.split('.').collect();
    let valid = |l: &&str| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let tld = *labels.last()?;
    (labels.len() >= 2 && labels.iter().all(valid) && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
        .then_some(tld)
}

/// Colours follow Tinycast's `Features/Clipboard/Model/ColorValue.swift`.
fn is_color(token: &str) -> bool {
    let is_hex = |t: &str| t.bytes().all(|b| b.is_ascii_hexdigit());
    if let Some(hex) = token.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8) && is_hex(hex);
    }
    // Without the `#` it needs a letter, or every six-digit number would be a colour.
    if token.len() == 6 && is_hex(token) {
        return token.contains(|c: char| c.is_ascii_alphabetic());
    }
    if token.len() > 64 {
        return false;
    }
    let lower = token.to_ascii_lowercase();
    let Some((name, args)) = lower.strip_suffix(')').and_then(|t| t.split_once('(')) else {
        return false;
    };
    if !["rgb", "rgba", "hsl", "hsla"].contains(&name) {
        return false;
    }
    let parts: Vec<&str> = args.split([',', '/', ' ']).filter(|p| !p.is_empty()).collect();
    let number = |p: &&str| {
        p.trim_end_matches('%').trim_end_matches("deg").parse::<f64>().is_ok_and(f64::is_finite)
    };
    matches!(parts.len(), 3 | 4) && parts.iter().all(number)
}

#[cfg(test)]
mod tests {
    use super::{classify, TextForm::*};

    #[test]
    fn forms() {
        for (text, form) in [
            ("#ff5733", Color),
            ("rgb(255, 87, 51)", Color),
            ("hsl(120deg 50% 50% / 0.5)", Color),
            ("#hello", Plain),
            ("#12345", Plain),
            ("FF5733", Color),
            ("645075", Plain),
            ("FF573", Plain),
            ("follow", Plain),
            ("https://example.com/a?b", Link),
            ("vscode://file/x", Link),
            ("example.com/path", Link),
            (" www.foo.whatever ", Link),
            ("report.pdf", Plain),
            ("Safari.app", Plain),
            ("ana@example.org", Email),
            ("mailto:ana@example.org", Email),
            ("@example.com", Plain),
            ("see example.com", Plain),
            ("", Plain),
        ] {
            assert_eq!(classify(text), form, "{text}");
        }
    }
}
