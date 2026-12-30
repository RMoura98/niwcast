//! Saved links with placeholders, such as `https://google.com/search?q={argument}`.
//!
//! Ported from Tinycast: Features/Quicklinks/Model/{Quicklink,QuicklinkDestination,QuicklinkStore,
//! QuicklinkArchive,RaycastQuicklinkImport}.swift. Changed for Windows: drive and share paths are recognised.

use crate::template::{self, Argument, Context};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fmt;

pub const ID_PREFIX: &str = "quicklink:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Quicklink {
    /// Left empty for a new one; the library gives it an id.
    #[serde(default)]
    pub id: String,
    pub name: String,
    /// May contain placeholders: `{argument}`, `{query}`, `{clipboard}`, `{selection}`, `{date}`…
    pub link: String,
    /// A short word that finds it first, and that takes text after it: `g rust traits`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    /// A program to open it with, or the system default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_with: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default = "yes")]
    pub is_enabled: bool,
    #[serde(default = "yes")]
    pub shows_in_root_search: bool,
    /// A time rather than a flag, so pins stay in the order they were made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<f64>,
    /// Unix seconds. Missing on links made before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<f64>,
}

fn yes() -> bool {
    true
}

impl Quicklink {
    pub fn new(name: &str, link: &str) -> Self {
        Self {
            id: String::new(),
            name: name.to_owned(),
            link: link.to_owned(),
            alias: None,
            open_with: None,
            icon: None,
            is_enabled: true,
            shows_in_root_search: true,
            pinned_at: None,
            created_at: None,
        }
    }

    pub fn arguments(&self) -> Vec<Argument> {
        template::arguments(&self.link)
    }

    /// Fills the placeholders and says what to open.
    pub fn resolve(
        &self, arguments: &HashMap<String, String>, context: &Context, home: &str,
    ) -> Result<Destination, QuicklinkError> {
        let encode = absolute_path(self.link.trim(), home).is_none();
        let filled = template::expand(&self.link, context, arguments, encode);
        if !filled.missing.is_empty() {
            return Err(QuicklinkError::MissingArguments(filled.missing));
        }
        Destination::detect(&filled.text, home).ok_or(QuicklinkError::UnresolvableLink)
    }

    /// `resolve` with one piece of text, which goes to the first argument.
    pub fn resolve_text(&self, text: &str, context: &Context, home: &str) -> Result<Destination, QuicklinkError> {
        let first = self.arguments().into_iter().next();
        let arguments = first.filter(|_| !text.is_empty()).map(|a| (a.name, text.to_owned())).into_iter().collect();
        self.resolve(&arguments, context, home)
    }

    /// Pins first in pin order, then by name.
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.pinned_at, other.pinned_at) {
            (Some(a), Some(b)) => a.total_cmp(&b).then_with(|| self.id.cmp(&other.id)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => {
                self.name.to_lowercase().cmp(&other.name.to_lowercase()).then_with(|| self.id.cmp(&other.id))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum QuicklinkError {
    EmptyName,
    EmptyLink,
    DuplicateName,
    UnresolvableLink,
    InvalidCharacter,
    NotFound,
    Unreadable,
    MissingArguments(Vec<String>),
}

impl fmt::Display for QuicklinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyName => f.write_str("Enter a name for the quicklink."),
            Self::EmptyLink => f.write_str("Enter a link to open."),
            Self::DuplicateName => f.write_str("A quicklink with this name already exists."),
            Self::UnresolvableLink => f.write_str("This doesn't look like a URL, file path, or deeplink."),
            Self::InvalidCharacter => f.write_str("Names and links cannot contain null characters."),
            Self::NotFound => f.write_str("This quicklink no longer exists."),
            Self::Unreadable => f.write_str("This file doesn't contain any quicklinks."),
            Self::MissingArguments(names) => write!(f, "Fill in {}.", names.join(", ")),
        }
    }
}

impl std::error::Error for QuicklinkError {}

/// What a link points at, detected by shape alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "target", rename_all = "camelCase")]
pub enum Destination {
    Web(String),
    /// A share: `smb:`, `afp:`, `nfs:`, `ftp:`, `sftp:` or `ftps:`.
    Network(String),
    /// Any other registered scheme, such as `mailto:` or `ms-settings:`.
    Deeplink(String),
    /// A local or shared path, `~` already expanded.
    Path(String),
}

impl Destination {
    pub fn detect(link: &str, home: &str) -> Option<Self> {
        let link = link.trim();
        if let Some(path) = absolute_path(link, home) {
            return Some(Self::Path(path));
        }
        if let Some(scheme) = scheme(link) {
            return match scheme.as_str() {
                // These run code or show made-up pages rather than name a place.
                "javascript" | "vbscript" | "data" => None,
                "file" => file_path(link).map(Self::Path),
                "http" | "https" => {
                    let host = link[scheme.len() + 1..].strip_prefix("//")?;
                    (!host.is_empty() && !host.starts_with(['/', '?', '#'])).then(|| Self::Web(tidy(link)))
                }
                "smb" | "afp" | "nfs" | "ftp" | "sftp" | "ftps" => Some(Self::Network(tidy(link))),
                _ => Some(Self::Deeplink(tidy(link))),
            };
        }
        // A bare host is how people write a website down, so it reads as https.
        looks_like_bare_host(link).then(|| Self::Web(tidy(&format!("https://{link}"))))
    }
}

/// Characters a URL can't hold are encoded; an existing `%xx` is left alone.
fn tidy(url: &str) -> String {
    url.chars()
        .map(|c| match c {
            ' ' | '"' | '<' | '>' | '`' | '{' | '}' | '|' | '\\' | '^' => format!("%{:02X}", c as u32),
            c if c.is_ascii_control() => format!("%{:02X}", c as u32),
            c => c.to_string(),
        })
        .collect()
}

fn absolute_path(value: &str, home: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    if drive || value.starts_with('/') || value.starts_with("\\\\") {
        return Some(value.to_owned());
    }
    let rest = value.strip_prefix('~')?;
    (rest.is_empty() || rest.starts_with(['/', '\\'])).then(|| format!("{}{rest}", home.trim_end_matches(['/', '\\'])))
}

fn file_path(url: &str) -> Option<String> {
    let rest = url.get(5..)?.strip_prefix("//")?;
    let bytes = rest.as_bytes();
    let mut decoded = vec![];
    let mut index = 0;
    while index < bytes.len() {
        let hex = rest.get(index + 1..index + 3).filter(|_| bytes[index] == b'%');
        match hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    let path = String::from_utf8(decoded).ok()?;
    let local = path.strip_prefix("localhost").unwrap_or(&path);
    match local.strip_prefix('/') {
        // `file:///C:/Users/x` names a drive.
        Some(inner) if inner.as_bytes().get(1) == Some(&b':') => Some(inner.to_owned()),
        Some(_) => Some(local.to_owned()),
        // `file://server/share` is a network path.
        None => (!local.is_empty()).then(|| format!("\\\\{}", local.replace('/', "\\"))),
    }
}

fn scheme(value: &str) -> Option<String> {
    let (candidate, rest) = value.split_once(':')?;
    let valid = candidate.starts_with(|c: char| c.is_ascii_alphabetic())
        && candidate.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
    // A dot before `:8080` is a host and port; a single letter is a drive.
    let port = rest.split(['/', '?', '#']).next().is_some_and(|p| p.chars().all(|c| c.is_ascii_digit()));
    (valid && candidate.len() > 1 && !rest.is_empty() && !(port && !rest.starts_with('/')))
        .then(|| candidate.to_ascii_lowercase())
}

fn looks_like_bare_host(value: &str) -> bool {
    if value.contains(char::is_whitespace) {
        return false;
    }
    let mut host = value.split(['/', '?', '#']).next().unwrap_or("");
    if let Some((name, port)) = host.split_once(':') {
        if port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()) {
            return false;
        }
        host = name;
    }
    let labels: Vec<&str> = host.split('.').collect();
    // An all-letter last label keeps version numbers and decimals out.
    let ending = labels.last().is_some_and(|l| l.chars().count() >= 2 && l.chars().all(char::is_alphabetic));
    labels.len() >= 2 && ending && labels.iter().all(|l| !l.is_empty())
}

/// What the link opens is only known once its placeholders are filled.
pub fn has_placeholder(link: &str) -> bool {
    link.split_once('{').is_some_and(|(_, rest)| rest.contains('}'))
}

/// The user's quicklinks, always valid and in display order. Save it as JSON.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct QuicklinkLibrary {
    links: Vec<Quicklink>,
}

impl QuicklinkLibrary {
    /// Something useful for a first run.
    pub fn starter() -> Self {
        let mut library = Self::default();
        for (name, link, alias) in [
            ("Search Google", "https://www.google.com/search?q={argument}", "g"),
            ("Search YouTube", "https://www.youtube.com/results?search_query={argument}", "yt"),
            ("Search GitHub", "https://github.com/search?q={argument}", "gh"),
            ("Search Wikipedia", "https://en.wikipedia.org/w/index.php?search={argument}", "w"),
        ] {
            let mut draft = Quicklink::new(name, link);
            draft.alias = Some(alias.to_owned());
            let _ = library.add(draft);
        }
        library
    }

    pub fn links(&self) -> &[Quicklink] {
        &self.links
    }

    pub fn get(&self, id: &str) -> Option<&Quicklink> {
        self.links.iter().find(|l| l.id == id)
    }

    pub fn add(&mut self, mut draft: Quicklink) -> Result<Quicklink, QuicklinkError> {
        draft.id = String::new();
        let mut value = self.validated(draft)?;
        value.id = self.unused_id(&value.name);
        self.insert(value.clone());
        Ok(value)
    }

    pub fn update(&mut self, draft: Quicklink) -> Result<(), QuicklinkError> {
        self.get(&draft.id).ok_or(QuicklinkError::NotFound)?;
        let value = self.validated(draft)?;
        self.links.retain(|l| l.id != value.id);
        self.insert(value);
        Ok(())
    }

    /// Adds or replaces the one with this id, for a backup or another PC's copy.
    pub fn put(&mut self, value: Quicklink) -> Result<(), QuicklinkError> {
        if !value.id.starts_with(ID_PREFIX) {
            return Err(QuicklinkError::NotFound);
        }
        let value = self.validated(value)?;
        self.links.retain(|l| l.id != value.id);
        self.insert(value);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) {
        self.links.retain(|l| l.id != id);
    }

    pub fn duplicate(&mut self, id: &str) -> Result<Quicklink, QuicklinkError> {
        let mut copy = self.get(id).ok_or(QuicklinkError::NotFound)?.clone();
        let base = format!("{} Copy", copy.name);
        copy.name = base.clone();
        let mut suffix = 2;
        while self.is_taken(&copy.name, "") {
            copy.name = format!("{base} {suffix}");
            suffix += 1;
        }
        copy.pinned_at = None;
        copy.alias = None;
        copy.created_at = None;
        self.add(copy)
    }

    /// Adds what is new; a name or link already here is skipped. Returns how many were added.
    pub fn merge(&mut self, incoming: Vec<Quicklink>) -> usize {
        let before = self.links.len();
        for draft in incoming {
            if !self.links.iter().any(|l| l.link == draft.link.trim()) {
                let _ = self.add(draft);
            }
        }
        self.links.len() - before
    }

    /// Reads a saved library, a bare list, or a Raycast quicklinks export.
    pub fn parse(json: &str) -> Result<Vec<Quicklink>, QuicklinkError> {
        let root: Value = serde_json::from_str(json).map_err(|_| QuicklinkError::Unreadable)?;
        let rows = root.get("quicklinks").unwrap_or(&root).as_array().ok_or(QuicklinkError::Unreadable)?;
        let links: Vec<Quicklink> = rows
            .iter()
            .filter_map(|row| {
                let mut link: Quicklink = serde_json::from_value(row.clone()).ok()?;
                link.name = link.name.trim().to_owned();
                link.link = rewritten_link(link.link.trim());
                (!link.name.is_empty() && !link.link.is_empty()).then_some(link)
            })
            .collect();
        if links.is_empty() && !rows.is_empty() { Err(QuicklinkError::Unreadable) } else { Ok(links) }
    }

    /// Loads what was saved, keeping ids so that usage history still applies. Invalid rows are dropped.
    pub fn from_json(json: &str) -> Result<Self, QuicklinkError> {
        let mut library = Self::default();
        for draft in Self::parse(json)? {
            let id = draft.id.clone();
            let keeps_id = id.starts_with(ID_PREFIX) && library.get(&id).is_none();
            if let Ok(added) = library.add(draft) {
                if keeps_id {
                    if let Some(link) = library.links.iter_mut().find(|l| l.id == added.id) {
                        link.id = id;
                    }
                }
            }
        }
        Ok(library)
    }

    fn insert(&mut self, value: Quicklink) {
        self.links.push(value);
        self.links.sort_by(Quicklink::cmp);
    }

    fn is_taken(&self, name: &str, id: &str) -> bool {
        self.links.iter().any(|l| l.id != id && l.name.to_lowercase() == name.to_lowercase())
    }

    fn unused_id(&self, name: &str) -> String {
        let slug: String =
            name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
        (1..)
            .map(|n| if n == 1 { format!("{ID_PREFIX}{slug}") } else { format!("{ID_PREFIX}{slug}-{n}") })
            .find(|id| self.get(id).is_none())
            .unwrap_or_default()
    }

    fn validated(&self, draft: Quicklink) -> Result<Quicklink, QuicklinkError> {
        let tidy = |text: Option<String>| text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let value = Quicklink {
            name: draft.name.trim().to_owned(),
            link: draft.link.trim().to_owned(),
            alias: tidy(draft.alias),
            open_with: tidy(draft.open_with),
            icon: tidy(draft.icon),
            ..draft
        };
        if value.name.is_empty() {
            return Err(QuicklinkError::EmptyName);
        }
        if value.link.is_empty() {
            return Err(QuicklinkError::EmptyLink);
        }
        if value.name.contains('\0') || value.link.contains('\0') {
            return Err(QuicklinkError::InvalidCharacter);
        }
        // A link with placeholders is only knowable once filled, so it is reported when opened.
        if !has_placeholder(&value.link) && Destination::detect(&value.link, "~").is_none() {
            return Err(QuicklinkError::UnresolvableLink);
        }
        if self.is_taken(&value.name, &value.id) {
            return Err(QuicklinkError::DuplicateName);
        }
        Ok(value)
    }
}

/// `{Query}` is Raycast's argument token; everything else is left as written.
fn rewritten_link(link: &str) -> String {
    let mut out = String::new();
    let mut rest = link;
    while let Some((before, after)) = rest.split_once('{') {
        let Some((body, tail)) = after.split_once('}') else { break };
        let token = body.trim();
        let end = token.find(|c: char| c.is_whitespace() || c == '=' || c == '|').unwrap_or(token.len());
        out.push_str(before);
        if token[..end].eq_ignore_ascii_case("query") {
            out.push_str(&format!("{{argument{}}}", &token[end..]));
        } else {
            out.push_str(&format!("{{{body}}}"));
        }
        rest = tail;
    }
    out + rest
}
