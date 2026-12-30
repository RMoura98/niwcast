//! Asks a provider which models it offers.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIModelDiscovery.swift
use crate::{
    connection::{with_path, Connection, Efforts, Kind, LADDER},
    http,
    types::{non_empty, Cancel},
};
use serde::Serialize;
use serde_json::Value;
use std::{collections::BTreeMap, collections::HashSet, time::Duration};

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    /// `None` when the catalog doesn't say.
    pub images: Option<bool>,
    pub efforts: Option<Efforts>,
    pub max_output_tokens: Option<u64>,
}

pub fn models(connection: &Connection, key: &str, headers: &BTreeMap<String, String>) -> Result<Vec<Model>, String> {
    let base = crate::connection::validate_url(&connection.base_url)?;
    let provider = connection.provider;
    let native_gemini = provider == Kind::Gemini && base.host_str() == Some("generativelanguage.googleapis.com");
    let mut send = vec![("Accept".to_string(), "application/json".to_string())];
    if native_gemini {
        if !key.is_empty() {
            send.push(("x-goog-api-key".into(), key.into()));
        }
    } else {
        send.extend(http::auth_headers(provider, provider.shape(base.as_str()), key));
    }
    send.extend(headers.clone());
    let reply = http::fetch(&catalog_url(provider, &base, native_gemini), send, None, Duration::from_secs(20), 16 << 20, &Cancel::default())?;
    match reply.status {
        200 => decode(&reply.body).ok_or_else(|| "The provider returned an unreadable model list.".into()),
        401 | 403 => Err("The API key was rejected. Check it and try again.".into()),
        404 | 405 | 501 => Err("This address has no model list. Type a model ID instead.".into()),
        s => Err(format!("The provider could not list its models right now (HTTP {s}).")),
    }
}

fn catalog_url(provider: Kind, base: &url::Url, native_gemini: bool) -> String {
    let mut path = base.path().trim_end_matches('/');
    for tail in ["/chat/completions", "/responses", "/v1/messages", "/messages"] {
        if let Some(cut) = path.strip_suffix(tail) {
            path = cut;
            break;
        }
    }
    if native_gemini {
        with_path(base, &format!("{}/models", path.trim_end_matches("/openai"))) + "?pageSize=1000"
    } else {
        match provider {
            Kind::Anthropic => with_path(base, &format!("{path}/v1/models")) + "?limit=1000",
            Kind::OpenRouter => with_path(base, &format!("{path}/models/user")),
            _ => with_path(base, &format!("{path}/models")),
        }
    }
}

fn decode(body: &[u8]) -> Option<Vec<Model>> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let mut seen = HashSet::new();
    let models: Vec<Model> = if let Some(list) = v["models"].as_array() {
        // Gemini's own list.
        list.iter()
            .filter(|m| m["supportedGenerationMethods"].as_array().is_some_and(|a| a.iter().any(|x| x == "generateContent")))
            .filter_map(|m| {
                let id = m["name"].as_str()?;
                let id = id.strip_prefix("models/").unwrap_or(id);
                Some(Model { id: id.into(), name: m["displayName"].as_str().unwrap_or(id).into(), ..Default::default() })
            })
            .collect()
    } else {
        v["data"].as_array()?.iter().filter_map(openai_entry).collect()
    };
    Some(models.into_iter().filter(|m| seen.insert(m.id.clone())).collect())
}

fn openai_entry(m: &Value) -> Option<Model> {
    let id = non_empty(m["id"].as_str()?)?;
    let name = m["name"].as_str().or(m["display_name"].as_str()).and_then(non_empty).unwrap_or(id);
    let words = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(Into::into).collect() };
    let reasoning = &m["reasoning"];
    let effort = &m["capabilities"]["effort"];
    let efforts = if reasoning.is_object() {
        Some(Efforts { levels: words(&reasoning["supported_efforts"]), default: reasoning["default_effort"].as_str().map(Into::into) })
    } else {
        effort.is_object().then(|| Efforts {
            levels: LADDER.iter().filter(|l| effort[**l]["supported"] == true).map(|l| l.to_string()).collect(),
            default: None,
        })
    };
    Some(Model {
        id: id.into(),
        name: name.into(),
        images: m["architecture"]["input_modalities"].as_array().map(|a| a.iter().any(|x| x == "image")),
        efforts: efforts.filter(|e| !e.levels.is_empty()),
        max_output_tokens: m["max_tokens"].as_u64(),
    })
}

/// Keeps what the catalog says about the models a connection uses. A person's own choice of levels wins.
pub fn adopt(connection: &mut Connection, catalog: &[Model]) {
    for m in catalog.iter().filter(|m| connection.models.contains(&m.id)).collect::<Vec<_>>() {
        if let Some(limit) = m.max_output_tokens {
            connection.output_limits.insert(m.id.clone(), limit);
        }
        if m.images == Some(true) && !connection.vision_models.contains(&m.id) {
            connection.vision_models.push(m.id.clone());
        }
        if let (Some(e), false) = (&m.efforts, connection.efforts.contains_key(&m.id)) {
            if connection.declarable().is_empty() {
                connection.efforts.insert(m.id.clone(), e.clone());
            } else {
                connection.declare(&m.id, &e.levels);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        let url = |k: Kind, u: &str, g| catalog_url(k, &url::Url::parse(u).unwrap(), g);
        assert_eq!(url(Kind::Gemini, Kind::Gemini.default_url(), true), "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1000");
        assert_eq!(url(Kind::Anthropic, "https://api.anthropic.com", false), "https://api.anthropic.com/v1/models?limit=1000");
        assert_eq!(url(Kind::OpenAI, "https://x.example/v1/chat/completions", false), "https://x.example/v1/models");
    }

    #[test]
    fn catalogs() {
        let gemini = br#"{"models":[{"name":"models/a","displayName":"A","supportedGenerationMethods":["generateContent"]},{"name":"models/b"}]}"#;
        assert_eq!(decode(gemini).unwrap().len(), 1);
        let router = br#"{"data":[{"id":"x/y","name":"Y","architecture":{"input_modalities":["text","image"]},"reasoning":{"supported_efforts":["low","high"],"default_effort":"low"}},{"id":"x/y"},{"id":" "}]}"#;
        let list = decode(router).unwrap();
        assert_eq!((list.len(), list[0].images), (1, Some(true)));
        let mut c = Connection { provider: Kind::OpenRouter, base_url: Kind::OpenRouter.default_url().into(), models: vec!["x/y".into()], ..Default::default() };
        adopt(&mut c, &list);
        assert!(c.capabilities("x/y").images);
        assert_eq!(c.offered_effort(Some("high"), "x/y").as_deref(), Some("high"));
        let claude = br#"{"data":[{"id":"c","display_name":"C","max_tokens":64000,"capabilities":{"effort":{"low":{"supported":true},"max":{"supported":false}}}}]}"#;
        let list = decode(claude).unwrap();
        assert_eq!(list[0].efforts.as_ref().unwrap().levels, ["low"]);
        assert_eq!(list[0].max_output_tokens, Some(64000));
        assert!(decode(b"nope").is_none());
    }
}
