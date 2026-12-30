//! Saved API connections. A key is never here: it lives in the app's encrypted store, by connection id.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIConnection.swift, AIConnectionKeyPolicy.swift, AIRequestHeaders.swift
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use url::Url;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    #[default]
    OpenAI,
    Anthropic,
    Gemini,
    OpenRouter,
    Compatible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Compatible,
    Responses,
    Anthropic,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::OpenAI, Kind::Anthropic, Kind::Gemini, Kind::OpenRouter, Kind::Compatible];

    pub fn title(self) -> &'static str {
        match self {
            Kind::OpenAI => "OpenAI API",
            Kind::Anthropic => "Anthropic Claude",
            Kind::Gemini => "Google Gemini",
            Kind::OpenRouter => "OpenRouter",
            Kind::Compatible => "OpenAI Compatible",
        }
    }
    pub fn default_url(self) -> &'static str {
        match self {
            Kind::OpenAI | Kind::Compatible => "https://api.openai.com/v1",
            Kind::Anthropic => "https://api.anthropic.com",
            Kind::Gemini => "https://generativelanguage.googleapis.com/v1beta/openai",
            Kind::OpenRouter => "https://openrouter.ai/api/v1",
        }
    }
    pub fn shape(self, url: &str) -> Shape {
        match self {
            Kind::Anthropic => Shape::Anthropic,
            Kind::OpenAI if host(url).as_deref() == Some("api.openai.com") => Shape::Responses,
            _ => Shape::Compatible,
        }
    }
    /// A vendor's search tool exists only on its own endpoint. OpenRouter's works with any model.
    pub fn web_search(self, url: &str) -> bool {
        match self {
            Kind::OpenRouter => true,
            Kind::OpenAI => self.shape(url) == Shape::Responses,
            Kind::Anthropic => host(url).as_deref() == Some("api.anthropic.com"),
            Kind::Gemini | Kind::Compatible => false,
        }
    }
}

pub const NO_EFFORT: &str = "none";
pub const DEFAULT_EFFORT: &str = "default";
pub const LADDER: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Efforts {
    pub levels: Vec<String>,
    pub default: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub provider: Kind,
    pub base_url: String,
    /// Turned off: it keeps its key, and no picker or chat uses it.
    pub off: bool,
    pub models: Vec<String>,
    /// Models a catalog marked as taking images. Only OpenRouter's says, so only it is limited by this.
    pub vision_models: Vec<String>,
    pub efforts: BTreeMap<String, Efforts>,
    pub output_limits: BTreeMap<String, u64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub images: bool,
    /// A PDF as it is. Where a route has no field for one it is refused, never dropped.
    pub documents: bool,
    pub web_search: bool,
    pub tools: bool,
}

impl Connection {
    pub fn title(&self) -> &str {
        let name = self.name.trim();
        if name.is_empty() {
            self.provider.title()
        } else {
            name
        }
    }

    /// A preset pointed away from its own API is a gateway, and only a gateway takes a thinking field.
    pub fn takes_thinking_field(&self) -> bool {
        self.provider.shape(&self.base_url) == Shape::Compatible && self.base_url.trim() != self.provider.default_url()
    }

    /// Effort levels a person may tick for a model whose catalog names none.
    pub fn declarable(&self) -> Vec<&'static str> {
        let with_none = |levels: &[&'static str]| levels.iter().copied().chain([NO_EFFORT]).collect();
        match self.provider {
            Kind::OpenRouter => vec![],
            _ if self.takes_thinking_field() => LADDER.to_vec(),
            Kind::Anthropic => LADDER[1..].to_vec(),
            Kind::Gemini => with_none(&LADDER[..4]),
            Kind::OpenAI | Kind::Compatible => with_none(&LADDER),
        }
    }

    pub fn declare(&mut self, model: &str, levels: &[String]) {
        let mut chosen: Vec<String> =
            self.declarable().into_iter().filter(|l| levels.iter().any(|x| x == l)).map(String::from).collect();
        if chosen.is_empty() {
            self.efforts.remove(model);
            return;
        }
        if self.takes_thinking_field() {
            chosen.push(NO_EFFORT.into());
        }
        chosen.insert(0, DEFAULT_EFFORT.into());
        self.efforts.insert(model.into(), Efforts { levels: chosen, default: Some(DEFAULT_EFFORT.into()) });
    }

    pub fn efforts_for(&self, model: &str) -> Option<Efforts> {
        self.efforts.get(model).cloned().or_else(|| {
            self.takes_thinking_field().then(|| Efforts {
                levels: vec![DEFAULT_EFFORT.into(), NO_EFFORT.into()],
                default: Some(DEFAULT_EFFORT.into()),
            })
        })
    }

    /// A chat keeps the effort it was given, so one this model no longer offers is never sent.
    pub fn offered_effort(&self, effort: Option<&str>, model: &str) -> Option<String> {
        let effort = effort?;
        self.efforts_for(model)?.levels.into_iter().find(|l| l == effort)
    }

    pub fn capabilities(&self, model: &str) -> Capabilities {
        Capabilities {
            images: self.provider != Kind::OpenRouter || self.vision_models.iter().any(|m| m == model),
            documents: matches!(self.provider, Kind::OpenAI | Kind::Anthropic),
            web_search: self.provider.web_search(&self.base_url),
            tools: true,
        }
    }

    pub fn same_destination(&self, other: &Connection) -> bool {
        self.provider == other.provider && self.base_url == other.base_url
    }
}

fn host(url: &str) -> Option<String> {
    Url::parse(url.trim()).ok()?.host_str().map(str::to_lowercase)
}

/// https anywhere, or http on this PC only.
pub fn validate_url(value: &str) -> Result<Url, String> {
    let url = Url::parse(value.trim()).ok().filter(|u| u.has_host() && matches!(u.scheme(), "http" | "https"));
    let Some(url) = url else { return Err("Enter a full web address, such as https://api.example.com/v1.".into()) };
    if url.scheme() == "http" && !is_loopback(url.as_str()) {
        return Err("Only an address on this PC may use http. Use https for this one.".into());
    }
    Ok(url)
}

pub fn is_loopback(url: &str) -> bool {
    host(url).is_some_and(|h| matches!(h.as_str(), "localhost" | "127.0.0.1" | "[::1]"))
}

#[derive(Debug, PartialEq)]
pub enum KeyAction {
    Store(String),
    Remove,
    Keep,
}

/// What saving does to the stored key. A key never follows a connection pointed at another address.
pub fn key_action(
    entered: &str,
    connection: &Connection,
    saved: Option<&Connection>,
    has_key: bool,
    has_headers: bool,
) -> Result<KeyAction, String> {
    let entered = entered.trim();
    if !entered.is_empty() {
        return Ok(KeyAction::Store(entered.into()));
    }
    let optional = has_headers || is_loopback(&connection.base_url);
    if has_key && saved.is_some_and(|s| !s.same_destination(connection)) {
        return if optional {
            Ok(KeyAction::Remove)
        } else {
            Err("Enter an API key for this address. The saved key stays with the old one.".into())
        };
    }
    if optional || has_key {
        Ok(KeyAction::Keep)
    } else {
        Err("Enter an API key for this provider.".into())
    }
}

/// Blank rows are dropped. HTTP names ignore case, so a repeat in any case is refused.
pub fn validate_headers(rows: &[(String, String)]) -> Result<BTreeMap<String, String>, String> {
    let mut headers = BTreeMap::new();
    let mut seen = HashSet::new();
    for (name, value) in rows {
        let (name, value) = (name.trim(), value.trim());
        if name.is_empty() && value.is_empty() {
            continue;
        }
        let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        if name.is_empty() || !name.chars().all(token) {
            return Err(format!("“{name}” is not a valid header name."));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(format!("The header “{name}” is listed more than once."));
        }
        if value.chars().any(|c| c.is_control() && c != '\t') {
            return Err(format!("The value of “{name}” contains a line break or control character."));
        }
        headers.insert(name.to_string(), value.to_string());
    }
    Ok(headers)
}

/// Everything one HTTP turn needs, resolved from a connection.
#[derive(Clone, Debug)]
pub struct Endpoint {
    pub provider: Kind,
    pub base_url: Url,
    pub model: String,
    pub effort: Option<String>,
    pub disables_thinking: bool,
    pub max_output_tokens: Option<u64>,
    pub headers: BTreeMap<String, String>,
    pub key: String,
}

impl Endpoint {
    pub fn shape(&self) -> Shape {
        self.provider.shape(self.base_url.as_str())
    }
    pub fn requested_effort(&self) -> Option<&str> {
        self.effort.as_deref().filter(|e| *e != DEFAULT_EFFORT)
    }
    pub fn url(&self) -> String {
        let path = self.base_url.path().trim_end_matches('/');
        let new = match self.shape() {
            Shape::Responses if path.ends_with("/responses") => path.to_string(),
            Shape::Responses => format!("{}/responses", path.trim_end_matches("/chat/completions")),
            Shape::Compatible if path.ends_with("/chat/completions") => path.to_string(),
            Shape::Compatible => format!("{path}/chat/completions"),
            Shape::Anthropic if path.ends_with("/messages") => path.to_string(),
            Shape::Anthropic => format!("{path}/v1/messages"),
        };
        with_path(&self.base_url, &new)
    }
    pub fn secrets(&self) -> Vec<String> {
        std::iter::once(self.key.clone()).chain(self.headers.values().cloned()).collect()
    }
}

pub fn with_path(url: &Url, path: &str) -> String {
    let mut url = url.clone();
    url.set_path(path);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(provider: Kind, url: &str) -> String {
        Endpoint {
            provider,
            base_url: Url::parse(url).unwrap(),
            model: "m".into(),
            effort: None,
            disables_thinking: false,
            max_output_tokens: None,
            headers: BTreeMap::new(),
            key: String::new(),
        }
        .url()
    }

    #[test]
    fn endpoints() {
        assert_eq!(endpoint(Kind::OpenAI, Kind::OpenAI.default_url()), "https://api.openai.com/v1/responses");
        assert_eq!(endpoint(Kind::OpenAI, "https://api.openai.com/v1/chat/completions"), "https://api.openai.com/v1/responses");
        assert_eq!(endpoint(Kind::OpenAI, "https://gw.example/v1/"), "https://gw.example/v1/chat/completions");
        assert_eq!(endpoint(Kind::Anthropic, Kind::Anthropic.default_url()), "https://api.anthropic.com/v1/messages");
        assert_eq!(endpoint(Kind::Gemini, Kind::Gemini.default_url()), "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions");
    }

    #[test]
    fn plain_http_is_for_this_pc_only() {
        assert!(validate_url("http://localhost:11434/v1").is_ok());
        assert!(validate_url("http://[::1]:1/v1").is_ok());
        for bad in ["http://example.com", "ftp://localhost", "nonsense", "", "http://localhost.evil.com"] {
            assert!(validate_url(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_key_stays_with_its_address() {
        let old = Connection { base_url: "https://a.example/v1".into(), ..Default::default() };
        let mut new = old.clone();
        assert_eq!(key_action("", &new, Some(&old), true, false), Ok(KeyAction::Keep));
        new.base_url = "https://b.example/v1".into();
        assert!(key_action("", &new, Some(&old), true, false).is_err());
        assert_eq!(key_action("", &new, Some(&old), true, true), Ok(KeyAction::Remove));
        assert_eq!(key_action(" k ", &new, Some(&old), true, false), Ok(KeyAction::Store("k".into())));
        assert!(key_action("", &new, None, false, false).is_err());
        new.base_url = "http://localhost:1/v1".into();
        assert_eq!(key_action("", &new, None, false, false), Ok(KeyAction::Keep));
    }

    #[test]
    fn headers() {
        let row = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(validate_headers(&[row(" X-A ", " 1 "), row("", "")]).unwrap().len(), 1);
        assert!(validate_headers(&[row("X-A", "1"), row("x-a", "2")]).is_err());
        assert!(validate_headers(&[row("X A", "1")]).is_err());
        assert!(validate_headers(&[row("X", "a\r\nb")]).is_err());
    }

    #[test]
    fn efforts() {
        let mut c = Connection { base_url: Kind::OpenAI.default_url().into(), models: vec!["m".into()], ..Default::default() };
        assert_eq!(c.efforts_for("m"), None);
        c.declare("m", &["high".into(), "bogus".into()]);
        assert_eq!(c.offered_effort(Some("high"), "m").as_deref(), Some("high"));
        assert_eq!(c.offered_effort(Some("bogus"), "m"), None);
        c.base_url = "https://gw.example/v1".into();
        assert_eq!(c.offered_effort(Some("none"), "other").as_deref(), Some("none"));
    }
}
