//! A refused turn's text: our own line for the status, then what the provider itself said, with keys taken out.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIProviderFailure.swift
use crate::types::{clip, non_empty};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const STOPPED: &str = "The provider stopped the response with an error.";
pub const BODY_LIMIT: usize = 8_000;
const MESSAGE_LIMIT: usize = 600;
const SHORT_SECRET: usize = 8;
const KEYS: [&str; 4] = ["message", "detail", "msg", "error_message"];

pub fn describe(status: u16, body: &[u8], retry_after: Option<&str>, secrets: &[String]) -> String {
    with_detail(&status_line(status, retry_after), provider_message(body).as_deref(), secrets)
}

pub fn with_detail(line: &str, said: Option<&str>, secrets: &[String]) -> String {
    match said.and_then(sentence) {
        Some(said) => format!("{line}\n\n{}", kept(&said, secrets)),
        None => line.into(),
    }
}

/// Keys out first, so the cut cannot leave half of one.
pub fn kept(said: &str, secrets: &[String]) -> String {
    let safe = redacted(said, secrets);
    let cut = clip(&safe, MESSAGE_LIMIT);
    if cut.len() < safe.len() {
        format!("{cut}…")
    } else {
        safe
    }
}

pub fn status_line(status: u16, retry_after: Option<&str>) -> String {
    match status {
        401 | 403 => "API key rejected. Check it in AI Settings.".into(),
        429 => match retry_after.and_then(|r| r.trim().parse::<u32>().ok()) {
            Some(s) => format!("Rate limit reached. Try again in {s} seconds."),
            None => "Rate limit reached. Try again later.".into(),
        },
        500..=599 => format!("The provider is temporarily unavailable (HTTP {status})."),
        _ => format!("The provider rejected the model or request (HTTP {status})."),
    }
}

/// Reads the shapes of OpenAI and its copies, Anthropic, Gemini's array, vLLM and OpenRouter.
pub fn provider_message(body: &[u8]) -> Option<String> {
    if let Ok(json) = serde_json::from_slice::<Value>(body) {
        return message_in(&json, 0);
    }
    let body = &body[..body.len().min(BODY_LIMIT)];
    // The cut can fall inside a character.
    let text = match std::str::from_utf8(body) {
        Ok(t) => t,
        Err(e) if e.error_len().is_none() => std::str::from_utf8(&body[..e.valid_up_to()]).ok()?,
        Err(_) => return None,
    };
    sentence(text)
}

fn message_in(json: &Value, depth: u8) -> Option<String> {
    if depth >= 8 {
        return None;
    }
    match json {
        Value::Array(list) => list.iter().find_map(|v| message_in(v, depth + 1)),
        // OpenRouter nests the upstream provider's own body as a JSON string in `raw`.
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(inner) if inner.is_object() || inner.is_array() => message_in(&inner, depth + 1),
            _ => sentence(text),
        },
        Value::Object(object) => {
            if let Some(error) = object.get("error") {
                let raw = error.get("metadata").and_then(|m| m.get("raw"));
                if let Some(found) = raw.and_then(|r| message_in(r, depth + 1)).or_else(|| message_in(error, depth + 1)) {
                    return Some(found);
                }
            }
            KEYS.iter().find_map(|k| object.get(*k).and_then(|v| message_in(v, depth + 1)))
        }
        _ => None,
    }
}

/// Neither an HTML page nor JSON that never parsed is a sentence.
fn sentence(text: &str) -> Option<String> {
    let text = non_empty(text)?;
    if text.starts_with('<') {
        return None;
    }
    if text.starts_with('{') || (text.starts_with('[') && text.contains('"')) {
        return salvaged(text);
    }
    Some(text.into())
}

/// A body the size limit cut is no longer JSON, but a message near its start may still be whole.
fn salvaged(text: &str) -> Option<String> {
    static RE: OnceLock<[Regex; 2]> = OnceLock::new();
    let patterns = RE.get_or_init(|| {
        [r"message|detail|msg|error_message", "error"]
            .map(|names| Regex::new(&format!(r#""(?:{names})"\s*:\s*("(?:[^"\\]|\\.)*")"#)).expect("fixed pattern"))
    });
    patterns.iter().find_map(|p| {
        p.captures_iter(text).find_map(|c| {
            let said: String = serde_json::from_str(&c[1]).ok()?;
            let said = non_empty(&said)?;
            (!said.starts_with(['<', '{', '['])).then(|| said.to_string())
        })
    })
}

/// A provider sometimes echoes the request, so the key itself and anything key-shaped goes.
pub fn redacted(text: &str, secrets: &[String]) -> String {
    const MASK: &str = "[redacted]";
    let mut result = text.to_string();
    for secret in secrets.iter().filter(|s| !s.trim().is_empty()) {
        if secret.chars().count() >= SHORT_SECRET {
            result = result.replace(secret.as_str(), MASK);
        } else {
            result = replace_word(&result, secret, MASK);
        }
    }
    static SHAPES: OnceLock<Regex> = OnceLock::new();
    SHAPES
        .get_or_init(|| {
            Regex::new(r"Bearer\s+[A-Za-z0-9._~+/=-]{8,}|\b(?:sk|fw|gsk|xai|pk)[-_][A-Za-z0-9_-]{12,}|AIza[0-9A-Za-z_-]{20,}")
                .expect("fixed pattern")
        })
        .replace_all(&result, MASK)
        .into_owned()
}

/// A short key goes only as a whole word: inside a longer one it is just letters.
fn replace_word(text: &str, word: &str, with: &str) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (i, _) in text.match_indices(word) {
        let edge = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
        if i >= at && edge(text[..i].chars().next_back()) && edge(text[i + word.len()..].chars().next()) {
            out.push_str(&text[at..i]);
            out.push_str(with);
            at = i + word.len();
        }
    }
    out + &text[at..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_providers_own_words() {
        let cases: [(&str, Option<&str>); 8] = [
            (r#"{"error":{"message":"No such model"}}"#, Some("No such model")),
            (r#"{"type":"error","error":{"type":"x","message":"Overloaded"}}"#, Some("Overloaded")),
            (r#"[{"error":{"code":400,"message":"Bad key"}}]"#, Some("Bad key")),
            (r#"{"error":{"message":"Provider returned error","metadata":{"raw":"{\"error\":{\"message\":\"upstream\"}}"}}}"#, Some("upstream")),
            ("plain words", Some("plain words")),
            ("<html>502</html>", None),
            (r#"{"error":{"message":"whole","request":"cut he"#, Some("whole")),
            (r#"{"error":{"message":"not who"#, None),
        ];
        for (body, want) in cases {
            assert_eq!(provider_message(body.as_bytes()).as_deref(), want, "{body}");
        }
    }

    #[test]
    fn keys_never_show() {
        let secrets = ["super-secret-value".to_string(), "abc".to_string()];
        let text = redacted("key super-secret-value and abc in abcdef, Bearer abcdefgh123, sk-abcdefghijklmnop", &secrets);
        assert_eq!(text, "key [redacted] and [redacted] in abcdef, [redacted], [redacted]");
        let long = "x".repeat(700);
        assert_eq!(kept(&long, &[]).chars().count(), 601);
    }

    #[test]
    fn statuses() {
        assert!(status_line(429, Some("12")).contains("12 seconds"));
        assert!(describe(401, b"{}", None, &[]).starts_with("API key rejected"));
    }
}
