//! One turn through Claude, Grok, OpenCode or Cursor: starts the app, reads its answer, and leaves nothing behind.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Installed/Service/InstalledCLIProvider.swift,
//! Features/AI/Providers/Installed/Model/{InstalledAIStream,ClaudeMCPLaunch,ClaudeControlProtocol}.swift
use super::{
    bridge::{Bridge, Said},
    open_code_config, plain, App, Launch, Phase, Tools,
};
use crate::{process, types::*};
use serde_json::{json, Value};
use std::{fs, path::PathBuf, sync::mpsc, time::Duration};

const NO_TOOLS: &str = "You are generating text inside Niwcast. Do not invoke tools, read files, inspect the environment, access \
external resources, or modify anything. Use only the conversation and instructions in this request.";
const ONLY_OURS: &str = "You are generating text inside Niwcast. The only tools you may use are the MCP tools supplied with this \
request, and you may use them for anything they offer. Do not run commands, read files, inspect the environment, access external \
resources, or modify anything except through them.";

pub struct AppProvider {
    pub app: App,
    pub launch: Launch,
    pub model: String,
    pub effort: Option<String>,
    pub tools: Option<Tools>,
}

/// Files that belong to one turn. They go when it ends, however it ends.
#[derive(Default)]
struct Private(Vec<PathBuf>);

impl Private {
    fn write(&mut self, launch: &Launch, ending: &str, bytes: &[u8]) -> Result<String, String> {
        let path = launch.workspace.join(format!("niwcast-{}.{ending}", new_id()));
        self.0.push(path.clone());
        fs::create_dir_all(&launch.workspace)
            .and_then(|_| fs::write(&path, bytes))
            .map_err(|_| "Niwcast could not write its private AI files.")?;
        Ok(path.to_string_lossy().into())
    }
}
impl Drop for Private {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = fs::remove_file(p);
        }
    }
}

/// Files a crash left behind. Called once at the start, before any turn.
pub fn sweep(workspace: &std::path::Path) {
    for f in fs::read_dir(workspace).into_iter().flatten().flatten() {
        if f.file_name().to_string_lossy().starts_with("niwcast-") {
            let _ = fs::remove_file(f.path());
        }
    }
}

enum Msg {
    Line(String),
    Closed,
    Said(Said),
}

impl Provider for AppProvider {
    fn stream(&self, request: &Request, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
        let app = self.app;
        let question = &request.messages[request.prompt_index().ok_or("There is no user message to send.")?];
        let program = self.launch.program(app).map_err(|p| match p {
            Phase::Failed(m) => m,
            _ => format!("Install {} before using this model.", app.title()),
        })?;
        let mut files = Private::default();
        let (tx, rx) = mpsc::channel();
        let tools = self.tools.clone().filter(|t| !t.list.is_empty() && matches!(app, App::Claude | App::OpenCode));
        let bridge = match tools {
            Some(t) => {
                let (said, heard) = mpsc::channel();
                let tx = tx.clone();
                std::thread::spawn(move || heard.into_iter().try_for_each(|s| tx.send(Msg::Said(s))));
                Some(Bridge::start(t, cancel, said)?)
            }
            None => None,
        };
        let prompt = prompt(request, bridge.is_some());
        let mut args = self.arguments(bridge.as_ref(), &mut files)?;
        match app {
            App::Grok => args.splice(0..0, ["--prompt-file".to_string(), files.write(&self.launch, "txt", prompt.as_bytes())?]).for_each(drop),
            App::OpenCode => {
                for image in &question.images {
                    let bytes = image.bytes().ok_or("An attached image could not be read.")?;
                    args.extend(["--file".to_string(), files.write(&self.launch, "png", &bytes)?]);
                }
            }
            _ => {}
        }
        let mut spec = self.launch.spec(app, &program, args)?;
        if let (App::OpenCode, Some(b)) = (app, &bridge) {
            spec.env.insert("OPENCODE_CONFIG_CONTENT".into(), open_code_config(Some(b)));
        }
        let (proc, lines) = process::spawn(&spec)?;
        let killer = proc.clone();
        cancel.on_cancel(move || killer.kill());
        std::thread::spawn(move || {
            let _ = lines.into_iter().try_for_each(|l| tx.send(Msg::Line(l)));
            let _ = tx.send(Msg::Closed);
        });
        match app {
            App::Grok => {}
            App::Claude => proc.write(&claude_message(&prompt, &question.images))?,
            _ => proc.write(&prompt)?,
        }
        proc.close_input();

        let mut session = None;
        let result = loop {
            if let Err(e) = cancel.check() {
                break Err(e);
            }
            let line = match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::Line(l)) => l,
                Ok(Msg::Said(Said::Event(e))) => {
                    on(e);
                    continue;
                }
                Ok(Msg::Said(Said::Fail(why))) => break Err(why),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Ok(Msg::Closed) | Err(_) => {
                    let code = proc.wait(Duration::from_secs(5));
                    let said = plain(&proc.complaint());
                    break match code {
                        // OpenCode's answer has no last line; a clean exit is its end.
                        Some(0) if app == App::OpenCode => Ok(()),
                        _ if !said.is_empty() => Err(clip(&said, 1000).into()),
                        code => Err(format!("{} exited with status {}.", app.title(), code.unwrap_or(-1))),
                    };
                }
            };
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let frame = decode(app, &v);
            session = frame.session.or(session);
            frame.events.into_iter().for_each(&mut *on);
            if let Some(end) = frame.end {
                break end;
            }
        };
        if result.is_ok() {
            on(Event::Finished);
            proc.wait(Duration::from_secs(2));
        }
        proc.kill();
        drop(files);
        if let Some(id) = session {
            self.forget(&id, &program);
        }
        result
    }
}

impl AppProvider {
    fn arguments(&self, bridge: Option<&Bridge>, files: &mut Private) -> Result<Vec<String>, String> {
        let mut args: Vec<String> = match self.app {
            App::Claude => [
                "-p", "--model", &self.model, "--input-format", "stream-json", "--output-format", "stream-json",
                // Without this a `-p` run leaves its thinking out.
                "--thinking-display", "summarized",
                "--verbose", "--include-partial-messages", "--no-session-persistence", "--disable-slash-commands",
                "--tools", "", "--no-chrome", "--system-prompt", if bridge.is_some() { ONLY_OURS } else { NO_TOOLS },
                "--strict-mcp-config", "--mcp-config",
            ]
            .map(String::from)
            .to_vec(),
            App::Grok => [
                "--output-format", "streaming-messages-json", "--include-partial-messages", "--model", &self.model, "--max-turns", "1",
                "--no-subagents", "--disable-web-search", "--no-plan", "--permission-mode", "dontAsk", "--tools", "", "--deny", "*",
                "--disallowed-tools", "Agent", "--sandbox", "workspace", "--verbatim", "--cwd", &self.launch.workspace.to_string_lossy(),
                "--rules", NO_TOOLS,
            ]
            .map(String::from)
            .to_vec(),
            App::OpenCode => {
                let model = self.effort.as_ref().map_or(self.model.clone(), |e| format!("{}#{e}", self.model));
                // A title saves the turn a second model call to name its session.
                ["run", "--standalone", "--format", "json", "--thinking", "--agent", "niwcast", "--model", &model, "--title", "Niwcast"]
                    .map(String::from)
                    .to_vec()
            }
            App::Cursor => [
                "-p", "--mode", "ask", "--trust", "--workspace", &self.launch.workspace.to_string_lossy(), "--model", &self.model,
                "--output-format", "stream-json", "--stream-partial-output",
            ]
            .map(String::from)
            .to_vec(),
            App::Codex => return Err("Codex is reached another way.".into()),
        };
        if self.app == App::Claude {
            match bridge {
                Some(b) => {
                    // In a file, since other programs can see a command's arguments.
                    let config = json!({ "mcpServers": { "niwcast": {
                        "type": "http", "url": b.url, "headers": { "Authorization": format!("Bearer {}", b.bearer) },
                    } } });
                    args.push(files.write(&self.launch, "json", config.to_string().as_bytes())?);
                    // Niwcast asks the person itself before it runs anything.
                    args.extend(["--allowedTools", "mcp__niwcast", "--permission-mode", "default"].map(String::from));
                }
                None => args.extend([r#"{"mcpServers":{}}"#, "--disallowedTools", "*", "--max-turns", "1"].map(String::from)),
            }
        }
        if let (Some(e), App::Claude | App::Grok) = (&self.effort, self.app) {
            args.extend(["--effort".into(), e.clone()]);
        }
        Ok(args)
    }

    /// Takes the turn out of the app's own history.
    fn forget(&self, session: &str, program: &std::path::Path) {
        // It becomes part of a path and of a command.
        if session.is_empty() || session.len() > 128 || !session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return;
        }
        let args = match self.app {
            App::Grok => vec!["sessions", "delete", session],
            App::OpenCode => vec!["session", "delete", session, "--standalone"],
            App::Cursor => {
                for w in fs::read_dir(process::home().join(".cursor/chats")).into_iter().flatten().flatten() {
                    let _ = fs::remove_dir_all(w.path().join(session));
                }
                return;
            }
            _ => return,
        };
        if let Ok(spec) = self.launch.spec(self.app, program, args.into_iter().map(Into::into).collect()) {
            std::thread::spawn(move || super::run(&spec, None, Duration::from_secs(20), &Cancel::default(), |_| false));
        }
    }
}

fn prompt(request: &Request, tools: bool) -> String {
    let mut parts = vec![if tools { ONLY_OURS } else { NO_TOOLS }.to_string()];
    parts.extend(request.instructions.as_deref().and_then(non_empty).map(|i| format!("Instructions:\n{i}")));
    for m in &request.messages {
        let Some(text) = non_empty(&m.text) else { continue };
        let who = match m.role {
            Role::System => "System instructions",
            Role::User => "User",
            Role::Assistant => "Assistant",
            Role::Tool => "Tool result",
        };
        parts.push(format!("{who}:\n{text}"));
    }
    parts.join("\n\n")
}

/// The one message a turn is made of. Pictures ride beside the text.
fn claude_message(text: &str, images: &[Blob]) -> String {
    let mut content: Vec<Value> = images.iter().map(|i| crate::body::anthropic_source(i, "image")).collect();
    content.push(json!({ "type": "text", "text": text }));
    json!({ "type": "user", "message": { "role": "user", "content": content } }).to_string()
}

#[derive(Default)]
struct Frame {
    events: Vec<Event>,
    session: Option<String>,
    end: Option<Result<(), String>>,
}

fn decode(app: App, v: &Value) -> Frame {
    let kind = v["type"].as_str().unwrap_or("");
    let own_words = || v["message"].as_str().or(v["error"]["message"].as_str()).map(String::from);
    let mut f = Frame::default();
    match app {
        App::OpenCode => {
            f.session = v["sessionID"].as_str().map(Into::into);
            let part = &v["part"];
            let text = part["text"].as_str().unwrap_or("");
            match kind {
                "step_start" => f.events.push(Event::Thinking),
                "reasoning" if !text.is_empty() => f.events.push(Event::Reasoning(format!("\n\n{text}"))),
                "text" if !text.is_empty() => f.events.push(Event::Text(text.into())),
                "step_finish" => {
                    let t = &part["tokens"];
                    let some = |n: u64| (n > 0).then_some(n);
                    let reasoning = t["reasoning"].as_u64().unwrap_or(0);
                    f.events.push(Event::Usage(Usage {
                        input_tokens: t["input"].as_u64(),
                        // OpenCode counts reasoning beside the output.
                        output_tokens: t["output"].as_u64().map(|o| o + reasoning),
                        cached_input_tokens: some(t["cache"]["read"].as_u64().unwrap_or(0) + t["cache"]["write"].as_u64().unwrap_or(0)),
                        reasoning_tokens: some(reasoning),
                        cost_usd: part["cost"].as_f64().filter(|c| *c > 0.0),
                        ..Default::default()
                    }));
                }
                "error" => f.end = Some(Err(own_words().unwrap_or("OpenCode could not finish the response.".into()))),
                _ => {}
            }
        }
        App::Cursor => {
            f.session = v["session_id"].as_str().map(Into::into);
            match kind {
                // Live pieces carry a time; the summaries that repeat them don't, or carry a call id.
                "assistant" if !v["timestamp_ms"].is_null() && v["model_call_id"].is_null() => {
                    let parts = v["message"]["content"].as_array().into_iter().flatten();
                    let text: String = parts.filter(|p| p["type"] == "text" || p["type"].is_null()).filter_map(|p| p["text"].as_str()).collect();
                    if !text.is_empty() {
                        f.events.push(Event::Text(text));
                    }
                }
                "result" if v["is_error"] == true || v["subtype"] == "error" => {
                    let why = v["result"].as_str().map(String::from).or_else(own_words);
                    f.end = Some(Err(why.unwrap_or("Cursor could not finish the response.".into())));
                }
                "result" => f.end = Some(Ok(())),
                _ => {}
            }
        }
        App::Claude | App::Grok => {
            if app == App::Grok {
                f.session = v["session_id"].as_str().map(Into::into);
            }
            let event = &v["event"];
            let delta = &event["delta"];
            match kind {
                // Several thinking blocks follow each other; the break keeps them apart.
                "stream_event" if event["type"] == "content_block_start" && event["content_block"]["type"] == "thinking" => {
                    f.events = vec![Event::Thinking, Event::Reasoning("\n\n".into())];
                }
                "stream_event" => match delta["type"].as_str() {
                    Some("text_delta") => f.events.extend(delta["text"].as_str().filter(|t| !t.is_empty()).map(|t| Event::Text(t.into()))),
                    Some("thinking_delta") => {
                        f.events.push(Event::Thinking);
                        f.events.extend(delta["thinking"].as_str().filter(|t| !t.is_empty()).map(|t| Event::Reasoning(t.into())));
                    }
                    _ => {}
                },
                "result" if v["is_error"] == true || v["subtype"].as_str().is_some_and(|s| s.starts_with("error")) => {
                    let listed: Vec<&str> = v["errors"].as_array().into_iter().flatten().filter_map(|e| non_empty(e.as_str()?)).collect();
                    let why = non_empty(v["result"].as_str().unwrap_or("")).map_or(listed.join("\n"), Into::into);
                    f.end = Some(Err(if why.is_empty() { format!("{} could not finish the response.", app.title()) } else { why }));
                }
                "result" => {
                    if v["usage"].is_object() {
                        f.events.push(Event::Usage(claude_usage(v)));
                    }
                    f.end = Some(Ok(()));
                }
                _ => {}
            }
        }
        App::Codex => {}
    }
    f
}

fn claude_usage(v: &Value) -> Usage {
    let u = &v["usage"];
    let n = |v: &Value| v.as_u64().unwrap_or(0);
    // A small side model may share the turn. The chat's own read the most.
    let main = v["modelUsage"].as_object().and_then(|m| {
        m.values().max_by_key(|m| n(&m["inputTokens"]) + n(&m["cacheReadInputTokens"]) + n(&m["cacheCreationInputTokens"]))
    });
    Usage {
        input_tokens: u["input_tokens"].as_u64(),
        output_tokens: u["output_tokens"].as_u64(),
        cached_input_tokens: Some(n(&u["cache_read_input_tokens"]) + n(&u["cache_creation_input_tokens"])).filter(|n| *n > 0),
        reasoning_tokens: u["output_tokens_details"]["thinking_tokens"].as_u64(),
        context_window: main.and_then(|m| m["contextWindow"].as_u64()),
        cost_usd: v["total_cost_usd"].as_f64(),
    }
}
