//! Ported from Tinycast (AGPL-3.0): Features/MCP/Model/{MCPServer,MCPTool,MCPProtocol,MCPTrustPolicy}.swift
use crate::{
    connection::validate_url,
    types::{clip, new_id, non_empty, Tool},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

pub const PROTOCOL: &str = "2025-06-18";

/// How a server is reached. Only the names of its secrets are here, never the values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase", tag = "type")]
pub enum Transport {
    Http {
        #[serde(default)]
        url: String,
        #[serde(default)]
        header_name: String,
    },
    Command {
        #[serde(default)]
        command: String,
        #[serde(default)]
        arguments: Vec<String>,
        #[serde(default)]
        environment: Vec<String>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trust {
    /// The first call in each chat asks.
    #[default]
    Ask,
    Always,
    Never,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Server {
    pub id: String,
    pub name: String,
    /// What `@name` in a question means. Made from the name.
    pub slug: String,
    pub transport: Transport,
    pub enabled: bool,
    pub trust: Trust,
    pub oauth: bool,
}

impl Default for Server {
    fn default() -> Self {
        let transport = Transport::Http { url: String::new(), header_name: "Authorization".into() };
        Self { id: new_id(), name: String::new(), slug: String::new(), transport, enabled: true, trust: Trust::Ask, oauth: false }
    }
}

/// What is kept encrypted for a server.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Secrets {
    pub header_value: String,
    pub environment: BTreeMap<String, String>,
    pub oauth: Option<super::oauth::Credentials>,
}

impl Server {
    /// Trims, checks and gives it a slug no other server has.
    pub fn checked(mut self, others: &[Server]) -> Result<Self, String> {
        self.name = non_empty(&self.name).ok_or("Give the server a name.")?.into();
        match &mut self.transport {
            Transport::Http { url, header_name } => {
                *url = validate_url(url)?.into();
                *header_name = header_name.trim().into();
                crate::connection::validate_headers(&[(header_name.clone(), String::new())])?;
            }
            Transport::Command { command, arguments, environment } => {
                *command = non_empty(command).ok_or("Enter the command that starts this server.")?.into();
                arguments.retain(|a| !a.is_empty());
                if environment.iter().any(|n| n.is_empty() || n.contains(['=', '\0'])) {
                    return Err("An environment variable needs a name without “=”.".into());
                }
                self.oauth = false;
            }
        }
        let taken: HashSet<&str> = others.iter().filter(|s| s.id != self.id).map(|s| s.slug.as_str()).collect();
        let base = slug(&self.name);
        self.slug = std::iter::once(base.clone())
            .chain((2..).map(|n| format!("{}-{n}", clip(&base, 20))))
            .find(|s| !taken.contains(s.as_str()))
            .unwrap();
        Ok(self)
    }

    pub fn url(&self) -> Option<&str> {
        match &self.transport {
            Transport::Http { url, .. } => Some(url),
            Transport::Command { .. } => None,
        }
    }

    /// Its tools, without the ones too malformed to call.
    pub fn tools(&self, listed: &Value) -> Vec<ServerTool> {
        let mut seen = HashSet::new();
        listed["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let name = non_empty(t["name"].as_str()?)?;
                let schema = &t["inputSchema"];
                let offered = Tool {
                    name: wire_name(&self.slug, name),
                    description: t["description"].as_str().unwrap_or("").into(),
                    parameters: if schema.is_object() { schema.clone() } else { json!({ "type": "object" }) },
                    origin: clip(&self.name, 64).into(),
                    title: clip(name, 64).into(),
                };
                seen.insert(offered.name.clone()).then(|| ServerTool { slug: self.slug.clone(), name: name.into(), offered })
            })
            .collect()
    }
}

/// A tool with its server's own name for it, which the name a model sees may have shortened.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerTool {
    pub slug: String,
    pub name: String,
    pub offered: Tool,
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = clip(&out, 24).trim_matches('-').to_string();
    if out.is_empty() {
        "server".into()
    } else {
        out
    }
}

/// A name every provider accepts: at most 64 plain characters.
fn wire_name(slug: &str, tool: &str) -> String {
    let plain = |s: &str| s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect::<String>();
    let (slug, tool) = (plain(slug), plain(tool));
    let room = 62 - slug.len();
    format!("{slug}__{}", &tool[tool.len().saturating_sub(room)..])
}

/// What a tool answered, as text a model can read. Pictures are named, not carried.
pub fn flatten(result: &Value) -> (String, bool) {
    let blocks: Vec<String> = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|b| match b["type"].as_str()? {
            "text" => b["text"].as_str().map(Into::into),
            "resource" => match b["resource"]["text"].as_str() {
                Some(t) => Some(t.into()),
                None => b["resource"]["uri"].as_str().map(|u| format!("[resource {u}]")),
            },
            "resource_link" => b["uri"].as_str().map(|u| format!("[resource {u}]")),
            t @ ("image" | "audio") => Some(format!("[{t} content omitted]")),
            _ => None,
        })
        .collect();
    let text = if !blocks.is_empty() {
        blocks.join("\n")
    } else if !result["structuredContent"].is_null() {
        result["structuredContent"].to_string()
    } else {
        "The tool returned no content.".into()
    };
    (text, result["isError"] == true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_names() {
        let http = Transport::Http { url: "https://a.example/mcp".into(), header_name: String::new() };
        let make = |name: &str| Server { name: name.into(), transport: http.clone(), ..Default::default() };
        let a = make(" My Files! ").checked(&[]).unwrap();
        assert_eq!(a.slug, "my-files");
        let b = make("my files").checked(std::slice::from_ref(&a)).unwrap();
        assert_eq!(b.slug, "my-files-2");
        assert_eq!(a.clone().checked(std::slice::from_ref(&a)).unwrap().slug, "my-files", "saving again keeps the slug");
        assert!(make("").checked(&[]).is_err());
        let long = wire_name("a.b", &"x".repeat(99));
        assert!(long.len() == 64 && long.starts_with("a_b__x"));
    }

    #[test]
    fn tools_and_answers() {
        let s = Server { name: "S".into(), slug: "s".into(), ..Default::default() };
        let t = s.tools(&json!({ "tools": [{ "name": "a/b" }, { "name": "" }, { "x": 1 }, { "name": "a b" }] }));
        assert_eq!(t.len(), 1, "two names that become the same can't both be offered");
        assert_eq!((t[0].name.as_str(), t[0].offered.name.as_str()), ("a/b", "s__a_b"));
        assert_eq!(flatten(&json!({ "content": [{ "type": "text", "text": "a" }, { "type": "image" }] })).0, "a\n[image content omitted]");
        assert_eq!(flatten(&json!({ "structuredContent": { "a": 1 }, "isError": true })), ("{\"a\":1}".into(), true));
    }
}
