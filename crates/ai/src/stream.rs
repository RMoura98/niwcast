//! Turns a provider's streamed answer into events.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIStreamDecoder.swift, AIResponsesDecoder.swift, AIThinkTagDecoder.swift
use crate::{
    connection::Shape,
    failure::{kept, provider_message, with_detail, STOPPED},
    types::{Event, ToolCall, Usage},
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub const MALFORMED: &str = "The provider returned streaming data Niwcast can't read.";

/// Server-sent events: feed bytes, get each `data:` payload.
#[derive(Default)]
pub struct Sse {
    line: Vec<u8>,
    data: Vec<String>,
}

impl Sse {
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut out = vec![];
        for &b in bytes {
            if b != b'\n' {
                self.line.push(b);
                continue;
            }
            self.end_line();
            if self.line.is_empty() && !self.data.is_empty() {
                out.push(std::mem::take(&mut self.data).join("\n"));
            }
            self.line.clear();
        }
        out
    }

    pub fn finish(&mut self) -> Option<String> {
        self.end_line();
        self.line.clear();
        (!self.data.is_empty()).then(|| std::mem::take(&mut self.data).join("\n"))
    }

    fn end_line(&mut self) {
        if self.line.last() == Some(&b'\r') {
            self.line.pop();
        }
        let line = String::from_utf8_lossy(&self.line);
        if line == "data" {
            self.data.push(String::new());
        } else if let Some(value) = line.strip_prefix("data:") {
            self.data.push(value.strip_prefix(' ').unwrap_or(value).to_string());
        }
    }
}

/// Reads a `<think>` block that opens an answer as thinking. Later ones stay text.
#[derive(Default)]
struct ThinkTags {
    phase: Phase,
    buffer: String,
    has_reasoning: bool,
    blank: String,
    trimming: bool,
}

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    Undecided,
    Reasoning,
    Answer,
}

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

impl ThinkTags {
    fn feed(&mut self, text: &str) -> Vec<Event> {
        if self.phase == Phase::Answer {
            return self.answer(text);
        }
        self.buffer.push_str(text);
        if self.phase == Phase::Undecided {
            let candidate = self.buffer.trim_start();
            if let Some(rest) = candidate.strip_prefix(OPEN) {
                self.buffer = rest.to_string();
                self.phase = Phase::Reasoning;
            } else if OPEN.starts_with(candidate) {
                return vec![];
            } else {
                self.phase = Phase::Answer;
                let text = std::mem::take(&mut self.buffer);
                return self.answer(&text);
            }
        }
        if let Some(at) = self.buffer.find(CLOSE) {
            let buffer = std::mem::take(&mut self.buffer);
            let mut events = self.reasoning(&buffer[..at]);
            self.phase = Phase::Answer;
            self.trimming = true;
            events.extend(self.answer(&buffer[at + CLOSE.len()..]));
            return events;
        }
        // Hold back a tail that may be the start of the closing tag.
        let hold = (1..CLOSE.len()).rev().find(|n| self.buffer.ends_with(&CLOSE[..*n])).unwrap_or(0);
        let tail = self.buffer.split_off(self.buffer.len() - hold);
        let thought = std::mem::replace(&mut self.buffer, tail);
        self.reasoning(&thought)
    }

    fn finish(&mut self) -> Vec<Event> {
        let rest = std::mem::take(&mut self.buffer);
        match std::mem::replace(&mut self.phase, Phase::Answer) {
            Phase::Undecided if !rest.is_empty() => vec![Event::Text(rest)],
            Phase::Reasoning => self.reasoning(&rest),
            _ => vec![],
        }
    }

    fn reasoning(&mut self, text: &str) -> Vec<Event> {
        if text.is_empty() {
            return vec![];
        }
        if self.has_reasoning {
            return vec![Event::Thinking, Event::Reasoning(text.into())];
        }
        self.blank.push_str(text);
        if self.blank.trim().is_empty() {
            return vec![];
        }
        self.has_reasoning = true;
        vec![Event::Thinking, Event::Reasoning(std::mem::take(&mut self.blank))]
    }

    fn answer(&mut self, text: &str) -> Vec<Event> {
        let text = if self.trimming { text.trim_start() } else { text };
        if text.is_empty() {
            return vec![];
        }
        self.trimming = false;
        vec![Event::Text(text.into())]
    }
}

/// Pages an API cites beside its text, written into it as Markdown links.
#[derive(Default)]
struct Citations {
    text: String,
    linked: HashSet<String>,
}

impl Citations {
    /// `None` for a page the reply already links.
    fn link(&mut self, url: &str) -> Option<String> {
        let parsed = url::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https"))?;
        if self.text.contains(url) || !self.linked.insert(url.into()) {
            return None;
        }
        let host = parsed.host_str().unwrap_or(url);
        let host = host.strip_prefix("www.").unwrap_or(host);
        Some(format!(" ([{host}]({}))", url.replace('(', "%28").replace(')', "%29")))
    }
}

pub struct Decoder {
    shape: Shape,
    /// What an error's text must never show.
    secrets: Vec<String>,
    sse: Sse,
    think: ThinkTags,
    usage: Usage,
    calls: BTreeMap<u64, ToolCall>,
    call_index: HashMap<String, u64>,
    citations: Citations,
    cited: HashMap<u64, Vec<String>>,
    search: Option<u64>,
    search_input: String,
    pub done: bool,
}

type Decoded = Result<Vec<Event>, String>;

impl Decoder {
    pub fn new(shape: Shape, secrets: Vec<String>) -> Self {
        Self {
            shape,
            secrets,
            sse: Sse::default(),
            think: ThinkTags::default(),
            usage: Usage::default(),
            calls: BTreeMap::new(),
            call_index: HashMap::new(),
            citations: Citations::default(),
            cited: HashMap::new(),
            search: None,
            search_input: String::new(),
            done: false,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Decoded {
        let payloads = self.sse.feed(bytes);
        self.decode(payloads)
    }

    pub fn finish(&mut self) -> Decoded {
        let last = self.sse.finish();
        let mut events = self.decode(last)?;
        if self.shape == Shape::Compatible && !self.done {
            events.extend(self.think.finish());
        }
        Ok(events)
    }

    fn decode(&mut self, payloads: impl IntoIterator<Item = String>) -> Decoded {
        let mut events = vec![];
        for payload in payloads {
            if self.done {
                break;
            }
            if payload == "[DONE]" && self.shape != Shape::Responses {
                self.done = true;
                events.extend(self.think.finish());
                events.extend(self.flush_calls());
                events.push(Event::Finished);
                break;
            }
            let decoded = match serde_json::from_str::<Value>(&payload) {
                Ok(v) if v.is_object() => match self.shape {
                    Shape::Responses => self.responses(&v),
                    Shape::Compatible => self.compatible(&v),
                    Shape::Anthropic => self.anthropic(&v),
                },
                _ => Err(MALFORMED.into()),
            };
            match decoded {
                Ok(more) => events.extend(more),
                Err(e) => {
                    self.done = true;
                    return Err(e);
                }
            }
        }
        Ok(events)
    }

    fn flush_calls(&mut self) -> Vec<Event> {
        self.call_index.clear();
        std::mem::take(&mut self.calls)
            .into_values()
            .filter(|c| !c.name.is_empty())
            .map(Event::ToolCallRequested)
            .collect()
    }

    fn compatible(&mut self, v: &Value) -> Decoded {
        // OpenRouter reports a failure mid-stream as a 200 payload.
        if v["error"]["message"].is_string() {
            return Err(provider_message(v.to_string().as_bytes()).map_or(STOPPED.into(), |m| kept(&m, &self.secrets)));
        }
        let mut events = vec![];
        let choice = &v["choices"][0];
        let delta = &choice["delta"];
        if let Some(text) = delta["content"].as_str().filter(|t| !t.is_empty()) {
            events.extend(self.think.feed(text));
        } else if let Some(text) = reasoning(delta) {
            events.extend([Event::Thinking, Event::Reasoning(text)]);
        }
        for fragment in delta["tool_calls"].as_array().into_iter().flatten() {
            self.absorb(fragment)?;
        }
        if choice["finish_reason"] == "tool_calls" {
            events.extend(self.flush_calls());
        }
        if let Some(u) = v["usage"].as_object() {
            let get = |k: &str| u.get(k).and_then(Value::as_u64);
            self.usage.input_tokens = get("prompt_tokens").or(self.usage.input_tokens);
            self.usage.output_tokens = get("completion_tokens").or(self.usage.output_tokens);
            self.usage.reasoning_tokens =
                v["usage"]["completion_tokens_details"]["reasoning_tokens"].as_u64().or(self.usage.reasoning_tokens);
            self.usage.cost_usd = v["usage"]["cost"].as_f64().or(self.usage.cost_usd);
            events.push(Event::Usage(self.usage.clone()));
        }
        Ok(events)
    }

    /// Some gateways leave out the index, even for parallel calls to the same function.
    fn index_for(&self, supplied: Option<u64>, id: &str) -> Option<u64> {
        if let Some(&known) = self.call_index.get(id) {
            return supplied.is_none_or(|s| s == known).then_some(known);
        }
        if let Some(s) = supplied {
            let taken = !id.is_empty() && self.calls.get(&s).is_some_and(|c| !c.id.is_empty());
            return (!taken).then_some(s);
        }
        let Some((&first, call)) = self.calls.iter().next() else { return Some(0) };
        if self.calls.len() == 1 && (id.is_empty() || call.id.is_empty()) {
            return Some(first);
        }
        if id.is_empty() {
            return None;
        }
        (self.calls.len() as u64..).find(|i| !self.calls.contains_key(i))
    }

    fn absorb(&mut self, f: &Value) -> Result<(), String> {
        let id = f["id"].as_str().unwrap_or("");
        let index = self.index_for(f["index"].as_u64(), id).ok_or(MALFORMED)?;
        if !id.is_empty() {
            self.call_index.insert(id.into(), index);
        }
        let call = self.calls.entry(index).or_default();
        if !id.is_empty() {
            call.id = id.into();
        }
        if let Some(name) = f["function"]["name"].as_str().filter(|n| !n.is_empty()) {
            call.name = name.into();
        }
        call.arguments.push_str(f["function"]["arguments"].as_str().unwrap_or(""));
        if let Some(s) = f["extra_content"]["google"]["thought_signature"].as_str() {
            call.thought_signature = Some(s.into());
        }
        Ok(())
    }

    fn anthropic(&mut self, v: &Value) -> Decoded {
        let index = v["index"].as_u64().unwrap_or(0);
        let delta = &v["delta"];
        Ok(match v["type"].as_str().ok_or(MALFORMED)? {
            "content_block_start" => {
                let block = &v["content_block"];
                match block["type"].as_str() {
                    Some("tool_use") => {
                        let text = |k: &str| block[k].as_str().unwrap_or("").to_string();
                        self.calls.insert(index, ToolCall { id: text("id"), name: text("name"), ..Default::default() });
                        vec![]
                    }
                    Some("server_tool_use") if block["name"] == "web_search" => {
                        self.search = Some(index);
                        self.search_input.clear();
                        vec![Event::Searching(None)]
                    }
                    Some("web_search_tool_result") => {
                        self.search = None;
                        let input = serde_json::from_str::<Value>(&self.search_input).unwrap_or_default();
                        vec![Event::Searched(input["query"].as_str().map(Into::into))]
                    }
                    _ => vec![],
                }
            }
            "content_block_delta" => match delta["type"].as_str() {
                Some("text_delta") => match delta["text"].as_str().filter(|t| !t.is_empty()) {
                    Some(text) => {
                        self.citations.text.push_str(text);
                        vec![Event::Text(text.into())]
                    }
                    None => vec![],
                },
                Some("input_json_delta") => {
                    let part = delta["partial_json"].as_str().unwrap_or("");
                    if self.search == Some(index) {
                        self.search_input.push_str(part);
                    } else if let Some(call) = self.calls.get_mut(&index) {
                        call.arguments.push_str(part);
                    }
                    vec![]
                }
                Some("citations_delta") => {
                    if let Some(url) = delta["citation"]["url"].as_str() {
                        self.cited.entry(index).or_default().push(url.into());
                    }
                    vec![]
                }
                Some("thinking_delta") => match delta["thinking"].as_str().filter(|t| !t.is_empty()) {
                    Some(text) => vec![Event::Thinking, Event::Reasoning(text.into())],
                    None => vec![Event::Thinking],
                },
                _ => vec![],
            },
            "content_block_stop" => {
                let cited = self.cited.remove(&index).unwrap_or_default();
                let links: String = cited.iter().filter_map(|u| self.citations.link(u)).collect();
                if links.is_empty() {
                    vec![]
                } else {
                    vec![Event::Text(links)]
                }
            }
            "message_start" => {
                let u = &v["message"]["usage"];
                self.usage.input_tokens = u["input_tokens"].as_u64().or(self.usage.input_tokens);
                let cached = [&u["cache_read_input_tokens"], &u["cache_creation_input_tokens"]];
                if cached.iter().any(|c| c.is_u64()) {
                    self.usage.cached_input_tokens = Some(cached.iter().filter_map(|c| c.as_u64()).sum());
                }
                vec![Event::Usage(self.usage.clone())]
            }
            "message_delta" => {
                self.usage.output_tokens = v["usage"]["output_tokens"].as_u64().or(self.usage.output_tokens);
                let mut events = vec![Event::Usage(self.usage.clone())];
                // The calls are complete here, and `message_stop` may never arrive on a tool turn.
                if delta["stop_reason"] == "tool_use" {
                    events.extend(self.flush_calls());
                }
                events
            }
            "message_stop" => {
                self.done = true;
                let mut events = self.flush_calls();
                events.push(Event::Finished);
                events
            }
            "error" => {
                let line = match v["error"]["type"].as_str() {
                    Some("authentication_error") => "API key rejected. Check it in AI Settings.",
                    Some("rate_limit_error") => "Rate limit reached. Try again later.",
                    _ => STOPPED,
                };
                return Err(with_detail(line, v["error"]["message"].as_str(), &self.secrets));
            }
            _ => vec![],
        })
    }

    fn responses(&mut self, v: &Value) -> Decoded {
        Ok(match v["type"].as_str().ok_or(MALFORMED)? {
            "response.output_text.delta" | "response.refusal.delta" => {
                let text = v["delta"].as_str().ok_or(MALFORMED)?;
                if text.is_empty() {
                    return Ok(vec![]);
                }
                self.citations.text.push_str(text);
                vec![Event::Text(text.into())]
            }
            "response.output_item.added" => match v["item"]["type"].as_str() {
                Some("reasoning") => vec![Event::Thinking],
                Some("web_search_call") => vec![Event::Searching(None)],
                _ => vec![],
            },
            "response.output_item.done" if v["item"]["type"] == "web_search_call" => {
                let action = &v["item"]["action"];
                let query = action["query"].as_str().or(action["queries"][0].as_str());
                vec![Event::Searched(query.map(Into::into))]
            }
            "response.output_text.annotation.added" if v["annotation"]["type"] == "url_citation" => {
                let link = v["annotation"]["url"].as_str().and_then(|u| self.citations.link(u));
                link.map(Event::Text).into_iter().collect()
            }
            "response.completed" => {
                let output = v["response"]["output"].as_array().ok_or(MALFORMED)?;
                let mut events = vec![];
                for item in output.iter().filter(|i| i["type"] == "function_call") {
                    let text = |k: &str| item[k].as_str().map(String::from).ok_or(MALFORMED);
                    let call =
                        ToolCall { id: text("call_id")?, name: text("name")?, arguments: text("arguments")?, thought_signature: None };
                    if call.id.is_empty() || call.name.is_empty() {
                        return Err(MALFORMED.into());
                    }
                    events.push(Event::ToolCallRequested(call));
                }
                if !events.is_empty() {
                    events.insert(0, Event::ResponseOutput(output.clone()));
                }
                let u = &v["response"]["usage"];
                if u.is_object() {
                    events.push(Event::Usage(Usage {
                        input_tokens: u["input_tokens"].as_u64(),
                        output_tokens: u["output_tokens"].as_u64(),
                        reasoning_tokens: u["output_tokens_details"]["reasoning_tokens"].as_u64(),
                        ..Default::default()
                    }));
                }
                self.done = true;
                events.push(Event::Finished);
                events
            }
            "response.failed" | "response.incomplete" | "error" => {
                let r = if v["response"].is_object() { &v["response"] } else { v };
                let said = [&r["error"]["message"], &r["message"], &r["incomplete_details"]["reason"]];
                return Err(with_detail(STOPPED, said.iter().find_map(|s| s.as_str()), &self.secrets));
            }
            _ => vec![],
        })
    }
}

/// OpenRouter says `reasoning`, DeepSeek and its copies `reasoning_content`.
fn reasoning(delta: &Value) -> Option<String> {
    let plain = ["reasoning", "reasoning_content"].iter().find_map(|k| delta[*k].as_str().filter(|t| !t.is_empty()));
    let text = match plain {
        Some(t) => t.to_string(),
        None => delta["reasoning_details"].as_array()?.iter().filter_map(|d| d["text"].as_str()).collect(),
    };
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(events: &[Event]) -> String {
        events.iter().filter_map(|e| if let Event::Text(t) = e { Some(t.as_str()) } else { None }).collect()
    }
    fn thought(events: &[Event]) -> String {
        events.iter().filter_map(|e| if let Event::Reasoning(t) = e { Some(t.as_str()) } else { None }).collect()
    }
    /// One byte at a time, which is the worst a network can do.
    fn slowly(shape: Shape, stream: &str) -> Decoded {
        let mut d = Decoder::new(shape, vec!["topsecret".into()]);
        let mut events = vec![];
        for b in stream.as_bytes() {
            events.extend(d.feed(&[*b])?);
        }
        events.extend(d.finish()?);
        Ok(events)
    }
    fn sse(items: &[&str]) -> String {
        items.iter().map(|i| format!("event: x\r\ndata: {i}\r\n\r\n")).collect()
    }

    #[test]
    fn compatible_text_thinking_and_usage() {
        let events = slowly(
            Shape::Compatible,
            &sse(&[
                r#"{"choices":[{"delta":{"content":"<thi"}}]}"#,
                r#"{"choices":[{"delta":{"content":"nk>\nhm </th"}}]}"#,
                r#"{"choices":[{"delta":{"content":"ink>\n\nHé"}}]}"#,
                r#"{"choices":[{"delta":{"content":"llo <think>"}}]}"#,
                r#"{"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":4,"cost":0.5}}"#,
                "[DONE]",
            ]),
        )
        .unwrap();
        assert_eq!(text(&events), "Héllo <think>");
        assert_eq!(thought(&events), "\nhm ");
        assert_eq!(events.last(), Some(&Event::Finished));
        assert!(events.iter().any(|e| matches!(e, Event::Usage(u) if u.cost_usd == Some(0.5) && u.input_tokens == Some(3))));
    }

    #[test]
    fn compatible_parallel_calls_without_an_index() {
        let events = slowly(
            Shape::Compatible,
            &sse(&[
                r#"{"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"f","arguments":"{\"x\""}}]}}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"function":{"arguments":":1}"}}]}}]}"#,
                r#"{"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"f","arguments":"{}"}}]}}]}"#,
                r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
                "[DONE]",
            ]),
        )
        .unwrap();
        let calls: Vec<_> = events
            .iter()
            .filter_map(|e| if let Event::ToolCallRequested(c) = e { Some((c.id.as_str(), c.arguments.as_str())) } else { None })
            .collect();
        assert_eq!(calls, [("a", r#"{"x":1}"#), ("b", "{}")]);
    }

    #[test]
    fn anthropic_search_citation_and_tool() {
        let events = slowly(
            Shape::Anthropic,
            &sse(&[
                r#"{"type":"message_start","message":{"usage":{"input_tokens":5,"cache_read_input_tokens":2}}}"#,
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"server_tool_use","name":"web_search"}}"#,
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"query\":\"cats\"}"}}"#,
                r#"{"type":"content_block_start","index":1,"content_block":{"type":"web_search_tool_result"}}"#,
                r#"{"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Cats sleep."}}"#,
                r#"{"type":"content_block_delta","index":2,"delta":{"type":"citations_delta","citation":{"url":"https://www.cats.example/a(b)"}}}"#,
                r#"{"type":"content_block_stop","index":2}"#,
                r#"{"type":"content_block_start","index":3,"content_block":{"type":"tool_use","id":"t1","name":"s__go"}}"#,
                r#"{"type":"content_block_delta","index":3,"delta":{"type":"input_json_delta","partial_json":"{}"}}"#,
                r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":7}}"#,
                r#"{"type":"message_stop"}"#,
            ]),
        )
        .unwrap();
        assert_eq!(text(&events), "Cats sleep. ([cats.example](https://www.cats.example/a%28b%29))");
        assert!(events.contains(&Event::Searched(Some("cats".into()))));
        assert_eq!(events.iter().filter(|e| matches!(e, Event::ToolCallRequested(_))).count(), 1);
        assert_eq!(events.last(), Some(&Event::Finished));
    }

    #[test]
    fn responses_calls_carry_their_output_items() {
        let events = slowly(
            Shape::Responses,
            &sse(&[
                r#"{"type":"response.output_text.delta","delta":"Hi"}"#,
                r#"{"type":"response.completed","response":{"output":[{"type":"reasoning","encrypted_content":"e"},{"type":"function_call","call_id":"c","name":"n","arguments":"{}"}],"usage":{"input_tokens":1,"output_tokens":2}}}"#,
            ]),
        )
        .unwrap();
        assert!(matches!(&events[1], Event::ResponseOutput(items) if items.len() == 2));
        assert!(matches!(&events[2], Event::ToolCallRequested(c) if c.id == "c"));
    }

    #[test]
    fn errors_mid_stream_hide_the_key() {
        let e = slowly(Shape::Compatible, &sse(&[r#"{"error":{"message":"bad topsecret"}}"#])).unwrap_err();
        assert_eq!(e, "bad [redacted]");
        let e = slowly(Shape::Anthropic, &sse(&[r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#]));
        assert_eq!(e.unwrap_err(), format!("{STOPPED}\n\nOverloaded"));
        assert_eq!(slowly(Shape::Responses, &sse(&["nope"])).unwrap_err(), MALFORMED);
    }
}
