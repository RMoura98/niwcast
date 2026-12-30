//! `niwcast://` links and which of them ask first.
//! Ported from Tinycast (AGPL-3.0): Features/DeepLinks/Model/{DeepLink,DeepLinkInput,DeepLinkConsentPolicy}.swift
use niwcast_feature::Value;
use url::{form_urlencoded, Url};

pub const SCHEME: &str = "niwcast";
/// Bytes, for each parameter.
const LIMIT: usize = 64 * 1024;
const SUMMARY: usize = 160;

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// `niwcast://` or `niwcast://search?text=2%2B2`
    Panel(String),
    /// `niwcast://settings/backup`
    Settings(String),
    /// `niwcast://command/<area>/<id>?text=..`, with the key as `area:id`
    Command { key: String, text: String },
}

/// A link that can't be read whole is refused, never run without the missing part.
pub fn parse(raw: &str) -> Option<Link> {
    if raw.len() > 4 * LIMIT {
        return None;
    }
    let url = Url::parse(raw.trim()).ok().filter(|u| u.scheme() == SCHEME)?;
    let mut text = String::new();
    for (name, value) in url.query_pairs() {
        if value.len() > LIMIT || value.contains('\0') {
            return None;
        }
        // `fallbackText` is the name Raycast and Tinycast links use.
        if matches!(name.to_lowercase().as_str(), "text" | "fallbacktext") {
            text = value.into_owned();
        }
    }
    let parts: Vec<String> = url
        .path()
        .split('/')
        .filter(|p| !p.is_empty())
        .map(|p| form_urlencoded::parse(format!("x={}", p.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.into_owned()))
        .collect::<Option<_>>()?;
    let host = url.host_str().unwrap_or_default().to_lowercase();
    match (host.as_str(), parts.as_slice()) {
        ("" | "search", []) => Some(Link::Panel(text)),
        ("settings", []) => Some(Link::Settings("general".into())),
        ("settings", [tab]) if is_slug(tab) => Some(Link::Settings(tab.clone())),
        ("command", [area, id @ ..]) if is_slug(area) && !id.is_empty() => {
            Some(Link::Command { key: format!("{area}:{}", id.join("/")), text })
        }
        _ => None,
    }
}

fn is_slug(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The link a person copies for a command. `None` for one a link may not run.
pub fn url_for(key: &str) -> Option<String> {
    let (area, id) = key.split_once(':').filter(|(area, id)| is_slug(area) && !id.is_empty())?;
    if may_never_run(key) {
        return None;
    }
    let mut url = Url::parse(&format!("{SCHEME}://command")).ok()?;
    url.path_segments_mut().ok()?.push(area).extend(id.split('/'));
    let text = url.to_string();
    (parse(&text) == Some(Link::Command { key: key.into(), text: String::new() })).then_some(text)
}

/// Quitting from a web page helps nobody.
pub fn may_never_run(key: &str) -> bool {
    key == "niwcast:quit"
}

/// What Always Allow remembers: the command with this exact text, so it never covers other text.
pub fn consent_key(key: &str, text: &str) -> String {
    let encode = |t: &str| form_urlencoded::byte_serialize(t.as_bytes()).collect::<String>();
    if text.is_empty() { encode(key) } else { format!("{}?{}", encode(key), encode(text)) }
}

pub fn consent_parts(consent: &str) -> (String, String) {
    let decode = |t: &str| {
        form_urlencoded::parse(format!("x={t}").as_bytes()).next().map_or(String::new(), |(_, v)| v.into_owned())
    };
    let (key, text) = consent.split_once('?').unwrap_or((consent, ""));
    (decode(key), decode(text))
}

pub fn summary(text: &str) -> Value {
    let short: String = text.chars().take(SUMMARY).collect();
    Value::from(if short.len() < text.len() { short + "…" } else { short })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_links() {
        assert_eq!(parse("niwcast://"), Some(Link::Panel(String::new())));
        assert_eq!(parse("niwcast://search?fallbackText=2%2B2"), Some(Link::Panel("2+2".into())));
        assert_eq!(parse("NIWCAST://settings/backup"), Some(Link::Settings("backup".into())));
        assert_eq!(
            parse("niwcast://command/notes/create?text=a%20b"),
            Some(Link::Command { key: "notes:create".into(), text: "a b".into() })
        );
        for bad in ["https://x", "niwcast://nope/x", "niwcast://command/notes", "niwcast://settings/a/b", "", "niwcast"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse(&format!("niwcast://search?text={}", "a".repeat(LIMIT + 1))), None);
    }

    #[test]
    fn copied_links_always_read_back() {
        for key in ["notes:create", "app:C:\\Pro gram\\ü+?#%.lnk", "snippets:a/b"] {
            let link = url_for(key).unwrap();
            assert_eq!(parse(&link), Some(Link::Command { key: key.into(), text: String::new() }), "{link}");
        }
        assert_eq!(url_for("niwcast:quit"), None);
        assert_eq!(url_for("nocolon"), None);
        assert_eq!(url_for("notes:a//b"), None);
    }

    #[test]
    fn consent_is_for_that_text_only() {
        let key = consent_key("snippets:what?", "a&b");
        assert_eq!(consent_parts(&key), ("snippets:what?".into(), "a&b".into()));
        assert_ne!(key, consent_key("snippets:what?", ""));
    }
}
