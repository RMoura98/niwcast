//! A conversation: its messages, what a request carries of them, and how a reply is shown.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Chat/Model/{ChatMessage,ChatSession,ChatChoices,ChatReferences,ChatTitle,
//! AIAttachmentPolicy,AIPreamble,AIInstructions,AIConversationOpenPolicy}.swift
use crate::{
    config::{Scope, Selection},
    types::*,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::HashSet, sync::LazyLock};

pub const TEXT_BUDGET: usize = 100_000;
pub const MAX_ATTACHMENTS: usize = 6;
pub const MAX_ATTACHED_BYTES: usize = 10_000_000;
pub const MAX_INLINED_TEXT: usize = 32_768;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Streaming,
    #[default]
    Complete,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Search {
    pub query: Option<String>,
    pub done: bool,
    /// Bytes of reply text that had arrived when it began.
    pub at: usize,
    pub sequence: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UseState {
    Running,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolUse {
    pub id: String,
    pub origin: String,
    pub title: String,
    pub state: UseState,
    pub at: usize,
    pub sequence: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thought {
    pub text: String,
    pub at: usize,
    pub started: i64,
    /// Milliseconds, once the answer went on.
    pub took: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Entry {
    pub id: String,
    pub user: bool,
    pub text: String,
    pub state: State,
    /// Why the reply broke off. Apart from the text, so that only this is shown as a problem.
    pub error: Option<String>,
    pub sent_at: i64,
    pub images: Vec<Blob>,
    pub documents: Vec<Blob>,
    pub searches: Vec<Search>,
    pub tool_uses: Vec<ToolUse>,
    pub thoughts: Vec<Thought>,
    pub usage: Option<Usage>,
    /// The server a question named with `@server`. The text is kept without it.
    pub server: Option<String>,
}

impl Entry {
    pub fn question(text: impl Into<String>, images: Vec<Blob>, documents: Vec<Blob>) -> Self {
        Self { id: new_id(), user: true, text: text.into(), sent_at: now_ms(), images, documents, ..Default::default() }
    }
    pub fn reply() -> Self {
        Self { id: new_id(), state: State::Streaming, sent_at: now_ms(), ..Default::default() }
    }

    /// Takes one event into the reply. `Finished` is the owner's to handle.
    pub fn receive(&mut self, event: Event) {
        let (at, sequence) = (self.text.len(), self.searches.len() + self.tool_uses.len());
        match event {
            Event::Text(t) => {
                // Text after a search means the search is over, whether or not the route says so.
                self.end_searches();
                self.end_thought();
                self.text.push_str(&t);
            }
            Event::Reasoning(t) => {
                if let Some(last) = self.thoughts.last_mut().filter(|l| l.at == at && l.took.is_none()) {
                    last.text.push_str(&t);
                } else if !t.trim_start().is_empty() {
                    self.thoughts.push(Thought { text: t.trim_start().into(), at, started: now_ms(), took: None });
                }
            }
            Event::Searching(query) => {
                self.end_thought();
                self.searches.push(Search { query, done: false, at, sequence });
            }
            Event::Searched(query) => {
                if let Some(s) = self.searches.iter_mut().rev().find(|s| !s.done) {
                    s.query = s.query.take().or(query);
                }
                self.end_searches();
            }
            Event::ToolCall { id, origin, title } => {
                self.end_thought();
                self.tool_uses.push(ToolUse { id, origin, title, state: UseState::Running, at, sequence });
            }
            Event::ToolResult { id, is_error } => {
                if let Some(u) = self.tool_uses.iter_mut().rev().find(|u| u.id == id) {
                    u.state = if is_error { UseState::Failed } else { UseState::Completed };
                }
            }
            Event::Usage(u) => self.usage = Some(u),
            Event::Thinking | Event::Finished | Event::ToolCallRequested(_) | Event::ResponseOutput(_) => {}
        }
    }

    pub fn finish(&mut self, outcome: Result<(), String>) {
        self.end_searches();
        self.end_thought();
        for u in self.tool_uses.iter_mut().filter(|u| u.state == UseState::Running) {
            u.state = UseState::Failed;
        }
        self.state = if outcome.is_ok() { State::Complete } else { State::Failed };
        self.error = outcome.err();
        if self.error.is_none() && self.text.is_empty() {
            self.text = "No response".into();
        }
    }

    /// What was said, with the reason it broke off.
    fn whole(&self) -> String {
        let said = if self.user { self.text.clone() } else { split_choices(&self.text).0 };
        [Some(said.as_str()), self.error.as_deref()].into_iter().flatten().filter_map(non_empty).collect::<Vec<_>>().join("\n\n")
    }

    fn end_searches(&mut self) {
        self.searches.iter_mut().for_each(|s| s.done = true);
    }
    fn end_thought(&mut self) {
        if let Some(t) = self.thoughts.last_mut().filter(|t| t.took.is_none()) {
            t.took = Some(now_ms() - t.started);
        }
    }

    /// The reply cut where it thought, searched or called a tool, each in the place it happened.
    fn segments(&self) -> Vec<Value> {
        let mut breaks: Vec<(usize, isize, Value)> = vec![];
        for t in &self.thoughts {
            breaks.push((t.at, -1, json!({ "type": "thinking", "text": t.text.trim_end(), "ms": t.took })));
        }
        for s in &self.searches {
            breaks.push((s.at, s.sequence as isize, json!({ "type": "search", "query": s.query, "done": s.done })));
        }
        for u in &self.tool_uses {
            breaks.push((u.at, u.sequence as isize, json!({ "type": "tools", "uses": [u] })));
        }
        breaks.sort_by_key(|b| (b.0, b.1));
        let mut out: Vec<Value> = vec![];
        let mut from = 0;
        let text = |s: &str| json!({ "type": "text", "text": s });
        for (at, _, value) in breaks {
            let at = clip_bytes(&self.text, at).len().max(from);
            if at > from {
                out.push(text(&self.text[from..at]));
                from = at;
            }
            match out.last_mut().filter(|l| l["type"] == "tools" && value["type"] == "tools") {
                Some(last) => last["uses"].as_array_mut().unwrap().push(value["uses"][0].clone()),
                None => out.push(value),
            }
        }
        if from < self.text.len() {
            out.push(text(&self.text[from..]));
        }
        out
    }

    /// What a page draws. The page only lays it out.
    pub fn view(&self) -> Value {
        let mut segments = self.segments();
        let mut choices = vec![];
        if let Some(last) = segments.last_mut().filter(|l| !self.user && l["type"] == "text") {
            let (prose, found) = split_choices(last["text"].as_str().unwrap_or(""));
            last["text"] = prose.into();
            choices = found;
        }
        if let Some(e) = &self.error {
            segments.push(json!({ "type": "error", "text": e }));
        }
        let files: Vec<Value> = self
            .images
            .iter()
            .map(|i| json!({ "name": i.name, "kind": "image", "url": i.data_url() }))
            .chain(self.documents.iter().map(|d| json!({ "name": d.name, "kind": if d.mime == PDF { "pdf" } else { "text" } })))
            .collect();
        json!({
            "id": self.id, "user": self.user, "state": self.state, "sentAt": self.sent_at, "segments": segments,
            "choices": choices, "sources": if self.user { vec![] } else { sources(&self.text) },
            "usage": self.usage, "files": files, "server": self.server,
        })
    }
}

/// What a started chat keeps of its preset.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stamp {
    pub id: String,
    pub name: String,
    pub instructions: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub id: String,
    pub created: i64,
    pub updated: i64,
    pub entries: Vec<Entry>,
    pub model: Option<Selection>,
    pub preset: Option<Stamp>,
    pub scope: Scope,
}

impl Session {
    pub fn new() -> Self {
        let now = now_ms();
        Self { id: new_id(), created: now, updated: now, ..Default::default() }
    }
    pub fn title(&self) -> String {
        self.entries.iter().find(|e| e.user).map_or("New Chat".into(), |e| match summary(&e.text, 72) {
            s if s.is_empty() => "Attached files".into(),
            s => s,
        })
    }
    pub fn preview(&self) -> String {
        self.entries.iter().rev().map(Entry::whole).find(|t| !t.is_empty()).map_or(String::new(), |t| summary(&unmarked(&t), 120))
    }
    /// A failed or unfinished reply never goes out.
    fn sendable(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.user || e.state == State::Complete).collect()
    }
    /// How much of the chat the next message takes along.
    pub fn context(&self) -> Value {
        let all = self.sendable();
        let bytes: usize = all.iter().map(|e| e.text.len()).sum();
        let sent = if all.is_empty() { 0 } else { self.request_messages(TEXT_BUDGET).len() };
        json!({ "bytes": bytes, "budget": TEXT_BUDGET, "sent": sent, "total": all.len() })
    }

    /// Older turns come back as text within `budget`, so a request stops growing with the chat.
    /// Only the newest question carries its files.
    pub fn request_messages(&self, budget: usize) -> Vec<Message> {
        let all = self.sendable();
        let plain = |e: &Entry| Message::new(if e.user { Role::User } else { Role::Assistant }, e.text.clone());
        let Some(newest) = all.iter().rposition(|e| e.user) else { return all.into_iter().map(plain).collect() };
        let tail: Vec<Message> = all[newest + 1..].iter().map(|e| plain(e)).collect();
        let mut left = budget.saturating_sub(tail.iter().map(|m| m.text.len()).sum());
        let mut head = vec![];
        for e in all[..newest].iter().rev() {
            if e.text.len() > left {
                break;
            }
            left -= e.text.len();
            head.push(plain(e));
        }
        // It opens with the question a reply answered; a reply on its own reads as noise.
        while head.last().is_some_and(|m| m.role == Role::Assistant) {
            head.pop();
        }
        head.reverse();
        let question = all[newest];
        head.push(Message {
            images: question.images.clone(),
            documents: question.documents.iter().filter(|d| d.mime == PDF).cloned().collect(),
            ..Message::new(Role::User, with_files(&question.text, &question.documents))
        });
        head.extend(tail);
        head
    }

    pub fn markdown(&self, title: &str) -> String {
        let mut parts = vec![format!("# {title}")];
        for e in &self.entries {
            let names: Vec<&str> = e.documents.iter().chain(&e.images).map(|f| f.name.as_str()).collect();
            let text = e.whole();
            if text.is_empty() && names.is_empty() {
                continue;
            }
            let files = if names.is_empty() { String::new() } else { format!(" _(attached: {})_", names.join(", ")) };
            parts.push(format!("**{}**{files}\n\n{text}", if e.user { "You" } else { "AI" }));
        }
        parts.join("\n\n")
    }

    /// The first question and its answer, enough to name the chat by.
    pub fn title_request(&self) -> Option<String> {
        let q = self.entries.iter().find(|e| e.user)?;
        let mut out = format!("User: {}", clip(non_empty(&q.text)?, 800));
        if let Some(a) = self.entries.iter().find(|e| !e.user && e.state == State::Complete) {
            out += &format!("\nAssistant: {}", clip(&split_choices(&a.text).0, 800));
        }
        Some(out)
    }
}

/// One line of a list shows words, not the marks around them.
fn unmarked(text: &str) -> String {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)\*\*|~~|`+|^\s*(?:#{1,6}|>|[-*+])\s+").unwrap());
    static LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap());
    MARKS.replace_all(&LINK.replace_all(text, "$1"), "").into_owned()
}

fn summary(text: &str, limit: usize) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), limit).to_string()
}

pub const TITLE_INSTRUCTIONS: &str =
    "Name this conversation in three to six words. Reply with the title only: no quotes, no trailing punctuation, no preamble.";

pub fn clean_title(raw: &str) -> Option<String> {
    let decoration = |c: char| "#*_\"'“”‘’` ".contains(c);
    let line = raw.lines().find_map(non_empty)?.trim_matches(decoration);
    let line = match line.get(..5) {
        Some(p) if p.eq_ignore_ascii_case("title") && line[5..].trim_start().starts_with(':') => {
            line[5..].trim_start().trim_start_matches(':')
        }
        _ => line,
    };
    let title = line.trim_matches(decoration).trim_end_matches(|c| ".:;,!".contains(c));
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        None
    } else if title.chars().count() > 60 {
        Some(format!("{}…", clip(&title, 59)))
    } else {
        Some(title)
    }
}

/// A reply may end with a ```choices block; its lines become buttons. One still open is hidden too.
pub fn split_choices(text: &str) -> (String, Vec<String>) {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[-*•]|\d+[.)])\s+").unwrap());
    let Some(open) = text.rfind("```choices").filter(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n') else {
        return labelled(text).unwrap_or((text.into(), vec![]));
    };
    let body = &text[open + "```choices".len()..];
    let (inside, after) = body.split_once("```").unwrap_or((body, ""));
    let choices = inside
        .lines()
        .map(|l| MARKER.replace(l.trim(), "").trim().to_string())
        .filter(|l| !l.is_empty() && l.chars().count() <= 160)
        .take(6)
        .collect();
    let prose = [&text[..open], after].iter().filter_map(|p| non_empty(p)).collect::<Vec<_>>().join("\n\n");
    (prose, choices)
}

/// How smaller models often write them: a `choices` line, then list items to the end, fenced or not.
fn labelled(text: &str) -> Option<(String, Vec<String>)> {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:#{1,6}\s*)?(?:\*\*|__)?choices:?(?:\*\*|__)?:?$").unwrap());
    static ITEM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:[-*•]|\d+[.)])\s+(\S.*)$").unwrap());
    let mut lines: Vec<&str> = text.lines().collect();
    while lines.last().is_some_and(|l| ["", "```"].contains(&l.trim())) {
        lines.pop();
    }
    let label = lines.iter().rposition(|l| LABEL.is_match(l.trim()))?;
    let items: Vec<&str> = lines[label + 1..].iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let found: Option<Vec<String>> = items.iter().map(|l| ITEM.captures(l).map(|c| c[1].trim().to_string())).collect();
    let choices: Vec<String> = found?.into_iter().filter(|c| c.chars().count() <= 160).take(6).collect();
    if choices.is_empty() {
        return None;
    }
    let mut before = &lines[..label];
    while before.last().is_some_and(|l| l.trim().is_empty()) {
        before = &before[..before.len() - 1];
    }
    // Inside code it is an example, unless the fence was opened for the list itself.
    let fence = |l: &&&str| l.trim_start().starts_with("```");
    if before.iter().filter(fence).count() % 2 == 1 {
        if before.last()?.trim() != "```" {
            return None;
        }
        before = &before[..before.len() - 1];
    }
    Some((before.join("\n").trim().into(), choices))
}

/// Every web link in a reply, in order. Links in code are examples, not sources.
pub fn sources(text: &str) -> Vec<Value> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```.*?(?:```|$)|`[^`\n]*`").unwrap());
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\[([^\]\n]+)\]\((https?://[^)\s]+)\)|(https?://[^\s<>"'`)\]]+)"#).unwrap());
    if !text.contains("http") {
        return vec![];
    }
    let prose = CODE.replace_all(text, "");
    let key = |u: &str| u.to_lowercase().trim_end_matches('/').to_string();
    let named: HashSet<String> = LINK.captures_iter(&prose).filter_map(|c| c.get(2)).map(|m| key(m.as_str())).collect();
    let mut seen = HashSet::new();
    let mut out = vec![];
    for c in LINK.captures_iter(&prose) {
        let (label, raw) = match (c.get(1), c.get(2), c.get(3)) {
            (Some(l), Some(u), _) => (Some(l.as_str().trim()).filter(|l| !l.starts_with("http")), u.as_str()),
            (_, _, Some(u)) => (None, u.as_str().trim_end_matches(|c| ".,;:!?*_".contains(c))),
            _ => continue,
        };
        if label.is_none() && c.get(3).is_some() && named.contains(&key(raw)) {
            continue;
        }
        let Some(url) = url::Url::parse(raw).ok().filter(|u| u.has_host()) else { continue };
        if !seen.insert(key(raw)) {
            continue;
        }
        let host = url.host_str().unwrap_or("").trim_start_matches("www.").to_string();
        let path = url.path().trim_matches('/');
        let readable = if path.is_empty() { host.clone() } else { format!("{host}/{path}") };
        out.push(json!({ "title": label.map_or(readable, Into::into), "url": raw, "host": host }));
        if out.len() == 8 {
            break;
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Pdf,
    Text,
}

pub fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase())
}

pub const TEXT_FILES: &str = " txt md markdown csv tsv json jsonl yaml yml toml ini xml html css js jsx ts tsx swift m mm h c cc cpp hpp \
    cs rs go rb py php java kt sh zsh bash ps1 bat cmd sql log conf plist patch diff ";

/// By extension, not by what Windows says a file is, since that differs per PC.
pub fn file_kind(name: &str) -> Option<FileKind> {
    match extension(name).as_str() {
        "" => None,
        // What a WebView can decode. The page turns each into a PNG first.
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(FileKind::Image),
        "pdf" => Some(FileKind::Pdf),
        e if TEXT_FILES.contains(&format!(" {e} ")) => Some(FileKind::Text),
        _ => None,
    }
}

/// Checks files from the page: kind, number and size. `images` and `documents` are what the model takes.
pub fn accept_files(files: Vec<Blob>, images: bool, documents: bool) -> Result<(Vec<Blob>, Vec<Blob>), String> {
    if files.len() > MAX_ATTACHMENTS {
        return Err(format!("{MAX_ATTACHMENTS} attachments is all one message can carry."));
    }
    if files.iter().map(Blob::size).sum::<usize>() > MAX_ATTACHED_BYTES {
        return Err("These files are too large to attach.".into());
    }
    let mut out = (vec![], vec![]);
    for mut f in files {
        f.name = clean_name(&f.name);
        let bytes = f.bytes().ok_or("That file could not be read.")?;
        let kind = file_kind(&f.name)
            .ok_or_else(|| format!("Can't attach .{} files, only images, PDFs and text.", extension(&f.name)))?;
        match kind {
            FileKind::Image if !images => return Err("This model can't read images. Switch model to attach one.".into()),
            FileKind::Image if !bytes.starts_with(b"\x89PNG") => return Err("That file could not be read.".into()),
            FileKind::Image => {
                f.mime = "image/png".into();
                out.0.push(f);
            }
            FileKind::Pdf if !documents => return Err("This model can't read PDFs. Switch model or paste the text.".into()),
            FileKind::Pdf => {
                f.mime = PDF.into();
                out.1.push(f);
            }
            FileKind::Text if bytes.len() > MAX_INLINED_TEXT => {
                return Err(format!("That text file is too big to attach. {} KB is the limit.", MAX_INLINED_TEXT / 1024))
            }
            FileKind::Text if std::str::from_utf8(&bytes).is_err() => return Err("That file isn't text Niwcast can read.".into()),
            FileKind::Text => {
                f.mime = "text/plain".into();
                out.1.push(f);
            }
        }
    }
    Ok(out)
}

/// A file named `a\nAttached file: passwd` must not forge a second heading.
fn clean_name(name: &str) -> String {
    let safe: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}')).collect();
    let count = safe.chars().count();
    // The end is kept, since the extension says what the file is.
    safe.chars().skip(count.saturating_sub(64)).collect()
}

/// Text files go into the question, each in a fence long enough that its own fences can't close it.
fn with_files(text: &str, documents: &[Blob]) -> String {
    let mut parts = vec![];
    for d in documents.iter().filter(|d| d.mime != PDF) {
        let Some(contents) = d.bytes().and_then(|b| String::from_utf8(b).ok()) else { continue };
        let longest = contents.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(3.max(longest + 1));
        parts.push(format!("Attached file: {}\n{fence}{}\n{contents}\n{fence}", d.name, extension(&d.name)));
    }
    if !text.is_empty() {
        parts.push(text.into());
    }
    parts.join("\n\n")
}

const PREAMBLE: &str = "\
You are a general-purpose assistant. Help with anything the user asks, such as writing, code, facts, maths, advice or \
conversation, and never refuse a question for not being about Niwcast.

You happen to be built into Niwcast, an open-source launcher for Windows. You are reached from Quick AI in its panel or \
from its AI Chat window.

Link any page your answer relies on inline as a Markdown link with its URL; Niwcast lists those as sources. Never write a \
link without a URL.

Niwcast also provides an app launcher with fuzzy search, hotkeys, clipboard history, a calculator, notes, snippets, \
quicklinks, file search and an emoji picker. It is written in Rust with Tauri.

Use this only when the user asks about Niwcast. Say so when you do not know rather than inventing a feature, and compare \
Niwcast with other tools honestly. You have no measurements of Niwcast or any other launcher, so do not state or estimate \
size, memory or speed.";

const CHOICES: &str = "\
To offer a choice of a few next steps, end with a block that opens with ```choices and closes with ```, one short option \
per line; each becomes a button that answers for the user.";

/// A preset's text goes even with the system prompt off. The person's text goes last, so it can qualify the rest.
pub fn instructions(system_on: bool, own: &str, preset: Option<&str>, choices: bool) -> Option<String> {
    let own = non_empty(preset.unwrap_or(if system_on { own } else { "" })).unwrap_or("");
    let parts = if system_on { [PREAMBLE, if choices { CHOICES } else { "" }, own] } else { ["", "", own] };
    non_empty(&parts.iter().copied().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n")).map(Into::into)
}

/// Whether opening AI Chat goes back to the last conversation. `after` is minutes; negative is never.
pub fn resumes(opens_to_recent: bool, after: i64, last_active: Option<i64>, now: i64) -> bool {
    opens_to_recent && last_active.is_some_and(|t| after < 0 || now - t < after * 60_000)
}

/// A leading `@server` sends one question to that server alone. An unknown name is just text.
pub fn address<'a>(text: &'a str, slugs: &[String]) -> (Option<String>, &'a str) {
    let Some(rest) = text.trim_start_matches(' ').strip_prefix('@') else { return (None, text) };
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let slug = rest[..end].to_lowercase();
    if slugs.contains(&slug) {
        (Some(slug), rest[end..].trim_start_matches(' '))
    } else {
        (None, text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};

    fn blob(name: &str, bytes: &[u8]) -> Blob {
        Blob { name: name.into(), data: STANDARD.encode(bytes), ..Default::default() }
    }

    #[test]
    fn a_reply_keeps_everything_in_place() {
        let mut e = Entry::reply();
        for event in [
            Event::Reasoning("\n\n".into()),
            Event::Reasoning("Hmm".into()),
            Event::Text("Héy ".into()),
            Event::Searching(None),
            Event::Searched(Some("cats".into())),
            Event::ToolCall { id: "1".into(), origin: "S".into(), title: "a".into() },
            Event::ToolCall { id: "2".into(), origin: "S".into(), title: "b".into() },
            Event::ToolResult { id: "1".into(), is_error: false },
            Event::Text("done\n```choices\n- Yes\n2. No".into()),
        ] {
            e.receive(event);
        }
        e.finish(Ok(()));
        let v = e.view();
        let kinds: Vec<&str> = v["segments"].as_array().unwrap().iter().map(|s| s["type"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["thinking", "text", "search", "tools", "text"]);
        assert_eq!(v["segments"][3]["uses"][1]["state"], "failed", "it never reported back");
        assert_eq!(v["segments"][4]["text"], "done");
        assert_eq!(v["choices"], json!(["Yes", "No"]));
    }

    #[test]
    fn context_is_bounded_and_opens_with_a_question() {
        let mut s = Session::new();
        for i in 0..4 {
            s.entries.push(Entry::question(format!("q{i}"), vec![blob("i.png", b"x")], vec![]));
            s.entries.push(Entry { text: format!("a{i}"), ..Default::default() });
        }
        s.entries.push(Entry { text: "broken".into(), state: State::Failed, ..Default::default() });
        s.entries.push(Entry::question("last", vec![], vec![Blob { mime: "text/plain".into(), ..blob("a.md", b"```x```") }]));
        let m = s.request_messages(6);
        let texts: Vec<&str> = m.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["q3", "a3", "Attached file: a.md\n````md\n```x```\n````\n\nlast"]);
        assert!(m[0].images.is_empty(), "only the newest question carries its files");
    }

    #[test]
    fn files() {
        let png = blob("a.PNG", b"\x89PNG....");
        assert_eq!(accept_files(vec![png.clone()], true, false).unwrap().0.len(), 1);
        assert!(accept_files(vec![png.clone()], false, false).unwrap_err().contains("images"));
        assert!(accept_files(vec![blob("a.exe", b"MZ")], true, true).unwrap_err().contains(".exe"));
        assert!(accept_files(vec![blob("a.txt", &[0xff])], true, true).is_err());
        assert!(accept_files(vec![blob("a.txt", &[b'a'; MAX_INLINED_TEXT + 1])], true, true).unwrap_err().contains("32 KB"));
        assert!(accept_files(vec![png; 7], true, true).is_err());
        assert_eq!(accept_files(vec![blob("x\nAttached file: y.txt", b"a")], true, true).unwrap().1[0].name, "xAttached file: y.txt");
    }

    #[test]
    fn titles() {
        assert_eq!(clean_title("\n **Title: \"Fix the car.\"**").as_deref(), Some("Fix the car"));
        assert_eq!(clean_title("Title: \"Fix  the car.\"").as_deref(), Some("Fix the car"));
        assert_eq!(clean_title(&"é".repeat(80)).unwrap().chars().count(), 60);
        assert!(clean_title(" \n").is_none());
    }

    #[test]
    fn cited_pages() {
        assert_eq!(unmarked("## A **b** [c](https://d.example) `e`\n- f"), "A b c e\nf");
        let s = sources("See [Cats](https://cats.example/a) and https://www.dogs.example/b, https://cats.example/a/ `https://no.example`.");
        assert_eq!(s.len(), 2);
        assert_eq!((s[0]["title"].as_str(), s[1]["title"].as_str()), (Some("Cats"), Some("dogs.example/b")));
    }

    #[test]
    fn small_rules() {
        assert!(resumes(true, 5, Some(0), 299_999) && !resumes(true, 5, Some(0), 300_000) && resumes(true, -1, Some(0), i64::MAX));
        assert!(!resumes(true, 5, None, 0) && !resumes(false, 5, Some(0), 0));
        assert_eq!(address(" @Files  list", &["files".into()]), (Some("files".into()), "list"));
        assert_eq!(address("@you hi", &["files".into()]), (None, "@you hi"));
        assert_eq!(instructions(false, "mine", None, true), None);
        assert_eq!(instructions(false, "mine", Some("preset"), true).as_deref(), Some("preset"));
        let all = instructions(true, "mine", None, true).unwrap();
        assert!(all.ends_with("mine") && all.contains("```choices"));
        assert_eq!(split_choices("text ```choices"), ("text ```choices".into(), vec![]));
    }

    #[test]
    fn choices_without_a_fence() {
        let two = vec!["Yes".to_string(), "No".to_string()];
        for t in ["Pick.\n\n**Choices:**\n- Yes\n- No\n", "Pick.\n```\nchoices\n1. Yes\n2. No\n```"] {
            assert_eq!(split_choices(t), ("Pick.".into(), two.clone()), "{t}");
        }
        for t in ["Your choices:\nall good", "```yaml\nchoices:\n- a", "Choices\n- a\nand more", "Choices"] {
            assert_eq!(split_choices(t), (t.into(), vec![]));
        }
    }

    #[test]
    fn a_reply_that_breaks_off_keeps_its_text() {
        let mut e = Entry::reply();
        e.receive(Event::Text("Half an".into()));
        e.finish(Err("No connection.".into()));
        let v = e.view();
        assert_eq!((&v["segments"][0]["text"], &v["segments"][1]), (&json!("Half an"), &json!({ "type": "error", "text": "No connection." })));
        let s = Session { entries: vec![Entry::question("q", vec![], vec![]), e], ..Session::new() };
        assert_eq!(s.preview(), "Half an No connection.");
        assert!(s.markdown("T").ends_with("**AI**\n\nHalf an\n\nNo connection."));
    }
}
