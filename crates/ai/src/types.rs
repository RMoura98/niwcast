//! What a turn carries, whichever provider answers it.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Model/AIRequest.swift, Features/AI/Tools/Model/AITool.swift
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

pub const PDF: &str = "application/pdf";
/// The highest every Claude model accepts, for one whose own ceiling the catalog never named.
pub const MAX_OUTPUT_TOKENS: u64 = 32_000;

/// An attached file, already base64 for the wire.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Blob {
    pub name: String,
    pub mime: String,
    pub data: String,
}

impl Blob {
    pub fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.mime, self.data)
    }
    pub fn bytes(&self) -> Option<Vec<u8>> {
        STANDARD.decode(&self.data).ok()
    }
    pub fn size(&self) -> usize {
        self.data.len() / 4 * 3
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

impl Role {
    pub fn wire(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub role: Role,
    pub text: String,
    pub images: Vec<Blob>,
    /// Only PDFs: a text file is inlined into `text` before any provider sees it.
    pub documents: Vec<Blob>,
    pub tool_calls: Vec<ToolCall>,
    pub tool_result: Option<ToolResult>,
    /// Opaque Responses API output. It lives inside one tool turn, never in saved history.
    pub response_items: Vec<Value>,
}

impl Message {
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            images: vec![],
            documents: vec![],
            tool_calls: vec![],
            tool_result: None,
            response_items: vec![],
        }
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub instructions: Option<String>,
    pub messages: Vec<Message>,
    pub max_output_tokens: u64,
    pub web_search: bool,
    pub tools: Vec<Tool>,
}

impl Request {
    pub fn new(instructions: Option<String>, messages: Vec<Message>) -> Self {
        Self { instructions, messages, max_output_tokens: MAX_OUTPUT_TOKENS, web_search: false, tools: vec![] }
    }
    /// The question the turn is about.
    pub fn prompt_index(&self) -> Option<usize> {
        self.messages
            .iter()
            .rposition(|m| m.role == Role::User && (!m.images.is_empty() || !m.text.trim().is_empty()))
    }
}

/// A tool offered to the model. `parameters` is the server's schema, untouched.
#[derive(Clone, Debug, PartialEq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub parameters: Value,
    /// What the transcript says the tool belongs to, and what it calls the tool.
    pub origin: String,
    pub title: String,
}

/// `arguments` stays raw JSON text that only the executor parses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
    /// Gemini 3 rejects the next request unless the call echoes this back.
    pub thought_signature: Option<String>,
}

/// A failure is text the model can read and recover from, never an error that ends the turn.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn failure(call_id: &str, message: impl Into<String>) -> Self {
        Self { call_id: call_id.into(), content: message.into(), is_error: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    /// Anthropic counts these outside `input_tokens`.
    pub cached_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Text(String),
    Thinking,
    /// Reasoning text, where a provider shares it. Never sent back as context.
    Reasoning(String),
    Searching(Option<String>),
    Searched(Option<String>),
    /// From a provider. The tool loop takes it and never passes it on.
    ToolCallRequested(ToolCall),
    ResponseOutput(Vec<Value>),
    /// From the loop, or from a command that runs its own tools.
    ToolCall { id: String, origin: String, title: String },
    ToolResult { id: String, is_error: bool },
    Usage(Usage),
    Finished,
}

pub const CANCELLED: &str = "Cancelled";

/// Stops a turn from another thread. Hooks end child processes at once.
#[derive(Clone, Default)]
pub struct Cancel(Arc<CancelState>);

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct CancelState {
    flag: AtomicBool,
    hooks: Mutex<Vec<Hook>>,
}

impl Cancel {
    pub fn cancel(&self) {
        self.0.flag.store(true, Ordering::SeqCst);
        let hooks = std::mem::take(&mut *lock(&self.0.hooks));
        for hook in hooks {
            hook();
        }
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.flag.load(Ordering::SeqCst)
    }
    pub fn check(&self) -> Result<(), String> {
        if self.is_cancelled() {
            Err(CANCELLED.into())
        } else {
            Ok(())
        }
    }
    pub fn on_cancel(&self, hook: impl FnOnce() + Send + 'static) {
        lock(&self.0.hooks).push(Box::new(hook));
        // Cancelled between the caller's check and here.
        if self.is_cancelled() {
            self.cancel();
        }
    }
}

/// A route that can answer. `stream` blocks until the turn ends and calls `on` as text arrives.
/// It ends with `Event::Finished` and `Ok`, or with a sentence for the person.
pub trait Provider: Send + Sync {
    fn stream(&self, request: &Request, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String>;
}

/// A poisoned lock only means another thread panicked; the data is still usable.
pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn non_empty(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty()).then_some(s)
}

/// At most `max` characters, never cutting one in half.
pub fn clip(s: &str, max: usize) -> &str {
    s.char_indices().nth(max).map_or(s, |(i, _)| &s[..i])
}

/// At most `max` bytes, never cutting a character in half.
pub fn clip_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}
