//! The JSON body each kind of provider expects.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIRequestBody.swift
use crate::{
    connection::{Endpoint, Kind, Shape},
    types::*,
};
use serde_json::{json, Map, Value};

pub fn make(input: &Request, to: &Endpoint) -> Value {
    match to.shape() {
        Shape::Responses => responses(input, to),
        Shape::Compatible => compatible(input, to),
        Shape::Anthropic => anthropic(input, to),
    }
}

fn responses(input: &Request, to: &Endpoint) -> Value {
    let items: Vec<Value> = input.messages.iter().flat_map(response_items).collect();
    let mut body = json!({ "model": to.model, "input": items, "stream": true, "store": false });
    if let Some(text) = input.instructions.as_deref().and_then(non_empty) {
        body["instructions"] = text.into();
    }
    if let Some(effort) = to.requested_effort() {
        body["reasoning"] = json!({ "effort": effort });
    }
    let mut tools: Vec<Value> = input
        .tools
        .iter()
        .map(|t| json!({ "type": "function", "name": t.name, "description": t.description, "parameters": t.parameters, "strict": false }))
        .collect();
    if input.web_search {
        tools.push(json!({ "type": "web_search" }));
    }
    if !tools.is_empty() {
        body["tools"] = tools.into();
    }
    body
}

fn response_items(m: &Message) -> Vec<Value> {
    if !m.response_items.is_empty() {
        return m.response_items.clone();
    }
    if let Some(r) = &m.tool_result {
        return vec![json!({ "type": "function_call_output", "call_id": r.call_id, "output": r.content })];
    }
    let mut items = vec![];
    let text = non_empty(&m.text);
    if !m.images.is_empty() || !m.documents.is_empty() {
        let mut parts: Vec<Value> = text.iter().map(|t| json!({ "type": "input_text", "text": t })).collect();
        parts.extend(m.images.iter().map(|i| json!({ "type": "input_image", "image_url": i.data_url() })));
        parts.extend(m.documents.iter().map(|d| json!({ "type": "input_file", "filename": d.name, "file_data": d.data_url() })));
        items.push(json!({ "role": m.role.wire(), "content": parts }));
    } else if let Some(text) = text {
        items.push(json!({ "role": m.role.wire(), "content": text }));
    }
    items.extend(
        m.tool_calls.iter().map(|c| json!({ "type": "function_call", "call_id": c.id, "name": c.name, "arguments": c.arguments })),
    );
    items
}

fn compatible(input: &Request, to: &Endpoint) -> Value {
    let mut messages: Vec<Value> = vec![];
    if let Some(text) = input.instructions.as_deref().and_then(non_empty) {
        messages.push(json!({ "role": "system", "content": text }));
    }
    messages.extend(input.messages.iter().filter_map(compatible_message));
    let mut body = json!({ "model": to.model, "messages": messages, "stream": true });
    if input.web_search && to.provider == Kind::OpenRouter {
        body["plugins"] = json!([{ "id": "web" }]);
    }
    if let Some(effort) = to.requested_effort() {
        if to.provider == Kind::OpenRouter {
            body["reasoning"] = json!({ "effort": effort });
        } else if !to.disables_thinking {
            body["reasoning_effort"] = effort.into();
        }
    }
    if to.disables_thinking {
        body["thinking"] = json!({ "type": "disabled" });
    }
    if !input.tools.is_empty() {
        body["tools"] = input
            .tools
            .iter()
            .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
            .collect();
    }
    // Only where the usage field is known to exist: an unknown field is a 400 on some gateways.
    if matches!(to.provider, Kind::OpenRouter | Kind::Gemini) {
        body["stream_options"] = json!({ "include_usage": true });
    }
    body
}

fn compatible_message(m: &Message) -> Option<Value> {
    let role = m.role.wire();
    if let Some(r) = &m.tool_result {
        return Some(json!({ "role": "tool", "tool_call_id": r.call_id, "content": r.content }));
    }
    let text = non_empty(&m.text);
    if !m.tool_calls.is_empty() {
        let calls: Vec<Value> = m
            .tool_calls
            .iter()
            .map(|c| {
                let mut call = json!({ "id": c.id, "type": "function", "function": { "name": c.name, "arguments": c.arguments } });
                if let Some(s) = &c.thought_signature {
                    call["extra_content"] = json!({ "google": { "thought_signature": s } });
                }
                call
            })
            .collect();
        return Some(json!({ "role": role, "content": text.unwrap_or(""), "tool_calls": calls }));
    }
    if m.images.is_empty() && m.documents.is_empty() {
        return text.map(|t| json!({ "role": role, "content": t }));
    }
    let mut parts: Vec<Value> = text.iter().map(|t| json!({ "type": "text", "text": t })).collect();
    parts.extend(m.images.iter().map(|i| json!({ "type": "image_url", "image_url": { "url": i.data_url() } })));
    parts.extend(m.documents.iter().map(|d| json!({ "type": "file", "file": { "filename": d.name, "file_data": d.data_url() } })));
    Some(json!({ "role": role, "content": parts }))
}

fn anthropic(input: &Request, to: &Endpoint) -> Value {
    let system: Vec<&str> = input
        .instructions
        .as_deref()
        .into_iter()
        .chain(input.messages.iter().filter(|m| m.role == Role::System).map(|m| m.text.as_str()))
        .filter_map(non_empty)
        .collect();
    let mut body = json!({
        "model": to.model,
        "messages": anthropic_messages(&input.messages),
        "max_tokens": to.max_output_tokens.unwrap_or(input.max_output_tokens),
        "stream": true,
    });
    if !system.is_empty() {
        body["system"] = system.join("\n\n").into();
    }
    if let Some(effort) = to.requested_effort() {
        body["output_config"] = json!({ "effort": effort });
    }
    let mut tools: Vec<Value> = input
        .tools
        .iter()
        .map(|t| json!({ "name": t.name, "description": t.description, "input_schema": t.parameters }))
        .collect();
    if input.web_search {
        // The basic version: later ones filter through code execution, which not every model runs.
        tools.push(json!({ "type": "web_search_20250305", "name": "web_search", "max_uses": 5 }));
    }
    if !tools.is_empty() {
        body["tools"] = tools.into();
    }
    body
}

/// Tool results go in as user content, and a run of them has to arrive as one turn.
fn anthropic_messages(messages: &[Message]) -> Vec<Value> {
    let mut out = vec![];
    let mut results: Vec<Value> = vec![];
    for m in messages {
        if let Some(r) = &m.tool_result {
            results.push(json!({ "type": "tool_result", "tool_use_id": r.call_id, "content": r.content, "is_error": r.is_error }));
            continue;
        }
        if !results.is_empty() {
            out.push(json!({ "role": "user", "content": std::mem::take(&mut results) }));
        }
        out.extend(anthropic_message(m));
    }
    if !results.is_empty() {
        out.push(json!({ "role": "user", "content": results }));
    }
    out
}

pub fn anthropic_source(b: &Blob, kind: &str) -> Value {
    json!({ "type": kind, "source": { "type": "base64", "media_type": b.mime, "data": b.data } })
}

fn anthropic_message(m: &Message) -> Option<Value> {
    if m.role == Role::System {
        return None;
    }
    let role = m.role.wire();
    let text = non_empty(&m.text);
    let text_part = text.map(|t| json!({ "type": "text", "text": t }));
    if !m.tool_calls.is_empty() {
        let mut parts: Vec<Value> = text_part.into_iter().collect();
        parts.extend(m.tool_calls.iter().map(|c| {
            let input = serde_json::from_str::<Value>(&c.arguments).ok().filter(Value::is_object);
            json!({ "type": "tool_use", "id": c.id, "name": c.name, "input": input.unwrap_or(Value::Object(Map::new())) })
        }));
        return Some(json!({ "role": role, "content": parts }));
    }
    if m.images.is_empty() && m.documents.is_empty() {
        return text.map(|t| json!({ "role": role, "content": t }));
    }
    let mut parts: Vec<Value> = m.images.iter().map(|i| anthropic_source(i, "image")).collect();
    parts.extend(m.documents.iter().map(|d| anthropic_source(d, "document")));
    // Text stays last: a document has to come before the instruction that refers to it.
    parts.extend(text_part);
    Some(json!({ "role": role, "content": parts }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    pub fn to(provider: Kind) -> Endpoint {
        Endpoint {
            provider,
            base_url: url::Url::parse(provider.default_url()).unwrap(),
            model: "m".into(),
            effort: Some("high".into()),
            disables_thinking: false,
            max_output_tokens: Some(9),
            headers: BTreeMap::new(),
            key: "k".into(),
        }
    }

    fn turn() -> Request {
        let mut ask = Message::new(Role::User, "look");
        ask.images.push(Blob { name: "a.png".into(), mime: "image/png".into(), data: "QUJD".into() });
        ask.documents.push(Blob { name: "b.pdf".into(), mime: PDF.into(), data: "QUJD".into() });
        let mut call = Message::new(Role::Assistant, "");
        call.tool_calls = vec![
            ToolCall { id: "1".into(), name: "s__a".into(), arguments: r#"{"q":1}"#.into(), thought_signature: Some("sig".into()) },
            ToolCall { id: "2".into(), name: "s__b".into(), arguments: "not json".into(), thought_signature: None },
        ];
        let result = |id: &str| Message {
            tool_result: Some(ToolResult { call_id: id.into(), content: "ok".into(), is_error: false }),
            ..Message::new(Role::Tool, "")
        };
        let mut r = Request::new(Some("be brief".into()), vec![ask, call, result("1"), result("2")]);
        r.web_search = true;
        r.tools = vec![Tool { name: "s__a".into(), description: "d".into(), parameters: json!({"type":"object"}), origin: "S".into(), title: "a".into() }];
        r
    }

    #[test]
    fn anthropic_shape() {
        let b = make(&turn(), &to(Kind::Anthropic));
        assert_eq!(b["system"], "be brief");
        assert_eq!(b["max_tokens"], 9);
        assert_eq!(b["output_config"]["effort"], "high");
        let kinds: Vec<_> = b["messages"][0]["content"].as_array().unwrap().iter().map(|p| p["type"].clone()).collect();
        assert_eq!(kinds, ["image", "document", "text"]);
        assert_eq!(b["messages"][1]["content"][1]["input"], json!({}));
        assert_eq!(b["messages"].as_array().unwrap().len(), 3, "both results share one user turn");
        assert_eq!(b["tools"][1]["type"], "web_search_20250305");
    }

    #[test]
    fn compatible_shape() {
        let b = make(&turn(), &to(Kind::OpenRouter));
        assert_eq!(b["messages"][0]["role"], "system");
        assert_eq!(b["messages"][1]["content"][1]["image_url"]["url"], "data:image/png;base64,QUJD");
        assert_eq!(b["messages"][2]["tool_calls"][0]["extra_content"]["google"]["thought_signature"], "sig");
        assert_eq!(b["messages"][4]["tool_call_id"], "2");
        assert_eq!(b["plugins"][0]["id"], "web");
        assert_eq!(b["reasoning"]["effort"], "high");
        assert!(b.get("reasoning_effort").is_none());
        assert_eq!(make(&turn(), &to(Kind::Gemini))["reasoning_effort"], "high");
    }

    #[test]
    fn responses_shape() {
        let mut turn = turn();
        turn.messages[1].response_items = vec![json!({"type":"reasoning","encrypted_content":"x"})];
        let b = make(&turn, &to(Kind::OpenAI));
        assert_eq!(b["store"], false);
        assert_eq!(b["instructions"], "be brief");
        assert_eq!(b["input"][1]["encrypted_content"], "x");
        assert_eq!(b["input"][2]["type"], "function_call_output");
        assert_eq!(b["tools"][1]["type"], "web_search");
    }
}
