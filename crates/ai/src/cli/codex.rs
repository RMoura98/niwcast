//! Codex through its app server, with the ChatGPT account it is signed in to.
//! Each question starts a server of its own, so nothing stays running and chats can't mix.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Installed/Service/{CodexAppServerClient,CodexTurnRunner}.swift,
//! Features/AI/Providers/Installed/Model/{CodexAppServerProtocol,CodexMCPLaunch}.swift, Features/AI/Providers/Service/ChatGPTSubscriptionManager.swift
use super::{
    bridge::{Bridge, Said},
    efforts, App, AppModel, Launch, Phase, Status, Tools,
};
use crate::{
    process::{self, Proc},
    types::*,
};
use serde_json::{json, Value};
use std::{
    sync::{
        mpsc::{self, RecvTimeoutError},
        Arc,
    },
    time::{Duration, Instant},
};

/// Everything Codex could do besides answering is switched off.
const FLAGS: [&str; 15] = [
    "check_for_update_on_startup=false",
    "features.apps=false",
    "features.plugins=false",
    "features.remote_plugin=false",
    "features.plugin_sharing=false",
    "features.shell_tool=false",
    "features.unified_exec=false",
    "features.browser_use=false",
    "features.in_app_browser=false",
    "features.computer_use=false",
    "features.image_generation=false",
    "features.multi_agent=false",
    "features.hooks=false",
    "features.workspace_dependencies=false",
    "memories.use_memories=false",
];

const SAFETY: &str = "You are providing text generation inside Niwcast. Never execute commands, read local files, inspect the \
environment, or modify files.";
const TOOL_SAFETY: &str = "You are providing text generation inside Niwcast. You may use the MCP tools supplied with this request \
for anything they offer. Never execute commands, read local files, inspect the environment, or modify files except through them.";
const SEARCH: &str = "You may use web search when the answer depends on current or external information. For a follow-up, use the \
sources already in this conversation and search again when more detail or verification is needed. Find the source yourself rather \
than asking the user for a link you can search for. Cite a source as a markdown link whose text is the publication's name, never \
\"Read more\" or a URL.";

pub struct Codex {
    proc: Arc<Proc>,
    lines: mpsc::Receiver<String>,
    next: u64,
    /// Notifications that arrived while a request was waiting for its answer.
    early: Vec<Value>,
}

impl Codex {
    pub fn start(launch: &Launch, bridge: Option<&Bridge>, cancel: &Cancel) -> Result<Self, String> {
        let program = launch.program(App::Codex).map_err(|p| match p {
            Phase::Failed(m) => m,
            _ => "Install the Codex CLI to use your Codex account.".into(),
        })?;
        let mut args: Vec<String> = FLAGS.iter().flat_map(|f| ["-c".to_string(), f.to_string()]).collect();
        // The person's own servers would otherwise start inside the chat, so Codex doesn't start if they can't be read.
        let list = [args.clone(), ["mcp", "list", "--json"].map(String::from).to_vec()].concat();
        let (out, code) = super::run(&launch.spec(App::Codex, &program, list)?, None, Duration::from_secs(30), cancel, |_| false)?;
        let names = serde_json::from_str::<Vec<Value>>(out.trim())
            .ok()
            .filter(|_| code == Some(0))
            .and_then(|l| l.iter().map(|e| e["name"].as_str().map(String::from)).collect::<Option<Vec<_>>>())
            .ok_or(
                "Niwcast could not read which MCP servers your Codex setup runs, so it could not keep them out of the chat. \
                 Run “codex mcp list” in a terminal to see why.",
            )?;
        for name in names {
            if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || (name == "niwcast" && bridge.is_some()) {
                return Err(format!("Your Codex MCP server “{name}” can't be kept out of a Niwcast chat. Rename it in your Codex setup."));
            }
            args.extend(["-c".into(), format!("mcp_servers.{name}.enabled=false")]);
        }
        if let Some(b) = bridge {
            for (key, value) in [
                ("enabled", "true".to_string()),
                // Niwcast answers this question at once and then asks the person itself.
                ("default_tools_approval_mode", "'prompt'".into()),
                ("tool_timeout_sec", "3600".into()),
                ("url", format!("'{}'", b.url)),
                ("bearer_token_env_var", "'NIWCAST_MCP_TOKEN'".into()),
            ] {
                args.extend(["-c".into(), format!("mcp_servers.niwcast.{key}={value}")]);
            }
        }
        args.push("app-server".into());
        let mut spec = launch.spec(App::Codex, &program, args)?;
        if let Some(b) = bridge {
            spec.env.insert("NIWCAST_MCP_TOKEN".into(), b.bearer.clone());
        }
        let (proc, lines) = process::spawn(&spec)?;
        let killer = proc.clone();
        cancel.on_cancel(move || killer.kill());
        let mut me = Self { proc, lines, next: 1, early: vec![] };
        let client = json!({ "name": "niwcast", "title": "Niwcast", "version": env!("CARGO_PKG_VERSION") });
        me.request("initialize", json!({ "clientInfo": client, "capabilities": { "experimentalApi": false } }), cancel)?;
        me.proc.write(&json!({ "method": "initialized", "params": {} }).to_string())?;
        Ok(me)
    }

    fn send(&mut self, method: &str, params: Value) -> Result<u64, String> {
        let id = self.next;
        self.next += 1;
        self.proc.write(&json!({ "id": id, "method": method, "params": params }).to_string())?;
        Ok(id)
    }

    /// The next message, with whatever Codex asks for already answered. `None` if it stays quiet.
    fn next(&mut self, wait: Duration) -> Result<Option<Value>, String> {
        let line = match self.lines.recv_timeout(wait) {
            Ok(l) => l,
            Err(RecvTimeoutError::Timeout) => return Ok(None),
            Err(RecvTimeoutError::Disconnected) => {
                let said = super::plain(&self.proc.complaint());
                return Err(non_empty(&said).map_or("Codex stopped.".into(), |s| clip(s, 1000).into()));
            }
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else { return Ok(None) };
        if v["method"].is_string() && !v["id"].is_null() {
            self.proc.write(&answer(&v).to_string())?;
            return Ok(None);
        }
        Ok(Some(v))
    }

    pub fn request(&mut self, method: &str, params: Value, cancel: &Cancel) -> Result<Value, String> {
        let id = self.send(method, params)?;
        let until = Instant::now() + Duration::from_secs(30);
        while Instant::now() < until {
            cancel.check()?;
            let Some(v) = self.next(Duration::from_millis(50))? else { continue };
            if v["id"] == id {
                return match v.get("result") {
                    Some(r) => Ok(r.clone()),
                    None => Err(clip(v["error"]["message"].as_str().unwrap_or("Codex returned an error."), 1000).into()),
                };
            }
            self.early.push(v);
        }
        Err("Codex did not respond in time.".into())
    }

    pub fn check(&mut self, status: &mut Status, cancel: &Cancel) -> Result<Phase, Phase> {
        let account = self.request("account/read", json!({ "refreshToken": false }), cancel).map_err(Phase::Failed)?;
        let who = &account["account"];
        if who.is_object() {
            status.account = who["email"].as_str().map(Into::into);
            status.plan = Some(plan(who["planType"].as_str().or(who["type"].as_str()).unwrap_or("")).into());
        } else if account["requiresOpenaiAuth"] != false {
            return Ok(Phase::SignInRequired);
        }
        let list = self.request("model/list", json!({ "includeHidden": false, "limit": 100 }), cancel).map_err(Phase::Failed)?;
        status.models = list["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|m| {
                let id = m["model"].as_str()?;
                let levels = m["supportedReasoningEfforts"].as_array().into_iter().flatten();
                let levels = levels.filter_map(|e| e["reasoningEffort"].as_str().map(Into::into)).collect();
                Some(AppModel {
                    id: id.into(),
                    name: m["displayName"].as_str().unwrap_or(id).into(),
                    efforts: efforts(levels, m["defaultReasoningEffort"].as_str().map(Into::into)),
                    images: true,
                    tools: true,
                })
            })
            .collect();
        Ok(if status.models.is_empty() { Phase::Failed("Codex listed no models.".into()) } else { Phase::Ready })
    }
}

impl Drop for Codex {
    fn drop(&mut self) {
        self.proc.close_input();
        self.proc.wait(Duration::from_millis(500));
        self.proc.kill();
    }
}

/// What Niwcast says when Codex asks for something. Only its own tools are let through, and those ask the person.
fn answer(v: &Value) -> Value {
    let params = &v["params"];
    let ours = params["serverName"] == "niwcast" && params["_meta"]["codex_approval_kind"] == "mcp_tool_call";
    let result = match v["method"].as_str().unwrap_or("") {
        "mcpServer/elicitation/request" => json!({ "action": if ours { "accept" } else { "decline" } }),
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => json!({ "decision": "cancel" }),
        "item/permissions/requestApproval" => json!({ "permissions": { "fileSystem": { "entries": [] }, "network": { "enabled": false } } }),
        "tool/requestUserInput" => json!({ "answers": {} }),
        _ => return json!({ "id": v["id"], "error": { "code": -32601, "message": "Niwcast does not expose Codex tools." } }),
    };
    json!({ "id": v["id"], "result": result })
}

pub fn plan(id: &str) -> &'static str {
    match id {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro 20x",
        "prolite" => "Pro 5x",
        "team" => "Team",
        "self_serve_business_prolite" | "self_serve_business_usage_based" | "business" => "Business",
        "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" | "enterprise" => "Enterprise",
        "edu" | "edu_plus" | "edu_pro" => "Edu",
        "apiKey" | "api_key" | "apikey" => "API key",
        _ => "Account",
    }
}

pub struct CodexProvider {
    pub launch: Launch,
    pub model: String,
    pub effort: Option<String>,
    pub tools: Option<Tools>,
}

impl Provider for CodexProvider {
    fn stream(&self, request: &Request, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
        let at = request.prompt_index().ok_or("There is no user message to send.")?;
        let (said, heard) = mpsc::channel();
        let tools = self.tools.clone().filter(|t| !t.list.is_empty());
        let bridge = tools.map(|t| Bridge::start(t, cancel, said)).transpose()?;
        let mut codex = Codex::start(&self.launch, bridge.as_ref(), cancel)?;
        let policy = if bridge.is_some() { "untrusted" } else { "never" };
        let thread = codex.request(
            "thread/start",
            json!({
                "model": self.model, "cwd": self.launch.workspace, "approvalPolicy": policy, "sandbox": "read-only", "ephemeral": true,
                "config": { "web_search": if request.web_search { "live" } else { "disabled" } },
                "developerInstructions": instructions(request, bridge.is_some()),
            }),
            cancel,
        )?;
        let thread = thread["thread"]["id"].as_str().ok_or("Codex returned no generation thread.")?.to_string();
        let history: Vec<Value> = request.messages[..at].iter().filter_map(history_item).collect();
        if !history.is_empty() {
            codex.request("thread/inject_items", json!({ "threadId": thread, "items": history }), cancel)?;
        }
        let question = &request.messages[at];
        let mut input = vec![];
        if !question.text.is_empty() {
            input.push(json!({ "type": "text", "text": question.text }));
        }
        input.extend(question.images.iter().map(|i| json!({ "type": "image", "url": i.data_url() })));
        let mut turn = json!({
            "threadId": thread, "model": self.model, "approvalPolicy": policy,
            "sandboxPolicy": { "type": "readOnly", "networkAccess": false }, "input": input,
        });
        if let Some(e) = &self.effort {
            turn["effort"] = json!(e);
        }
        codex.request("turn/start", turn, cancel)?;
        let mut part = None;
        let mut waiting: std::collections::VecDeque<Value> = std::mem::take(&mut codex.early).into();
        loop {
            cancel.check()?;
            for s in heard.try_iter() {
                match s {
                    Said::Event(e) => on(e),
                    Said::Fail(why) => return Err(why),
                }
            }
            let next = match waiting.pop_front() {
                Some(v) => Some(v),
                None => codex.next(Duration::from_millis(50))?,
            };
            let Some(v) = next.filter(|v| v["params"]["threadId"] == thread.as_str()) else { continue };
            if handle(&v, &mut part, on)? {
                // A tool's last row may still be on its way.
                heard.try_iter().for_each(|s| if let Said::Event(e) = s { on(e) });
                on(Event::Finished);
                return Ok(());
            }
        }
    }
}

/// True when the turn is complete.
fn handle(v: &Value, part: &mut Option<String>, on: &mut dyn FnMut(Event)) -> Result<bool, String> {
    let p = &v["params"];
    let delta = p["delta"].as_str().filter(|d| !d.is_empty());
    let item = &p["item"];
    let query = || item["query"].as_str().map(String::from);
    match v["method"].as_str().unwrap_or("") {
        "item/agentMessage/delta" => {
            if let Some(d) = delta {
                on(Event::Text(d.into()));
            }
        }
        "item/reasoning/summaryTextDelta" => {
            if let Some(d) = delta {
                let now = format!("{}:{}", p["itemId"], p["summaryIndex"]);
                if part.as_ref().is_some_and(|x| *x != now) {
                    on(Event::Reasoning("\n\n".into()));
                }
                *part = Some(now);
                on(Event::Thinking);
                on(Event::Reasoning(d.into()));
            }
        }
        // Tool rows come from the bridge, which knows the server's real name.
        "item/started" if item["type"] == "webSearch" => on(Event::Searching(query())),
        "item/started" if item["type"] == "reasoning" => on(Event::Thinking),
        "item/completed" if item["type"] == "webSearch" => on(Event::Searched(query())),
        "thread/tokenUsage/updated" => {
            let u = &p["tokenUsage"]["last"];
            let cached = u["cachedInputTokens"].as_u64();
            on(Event::Usage(Usage {
                // Codex counts cached tokens inside the input.
                input_tokens: u["inputTokens"].as_u64().map(|n| n.saturating_sub(cached.unwrap_or(0))),
                output_tokens: u["outputTokens"].as_u64(),
                cached_input_tokens: cached,
                reasoning_tokens: u["reasoningOutputTokens"].as_u64(),
                context_window: p["tokenUsage"]["modelContextWindow"].as_u64(),
                cost_usd: None,
            }));
        }
        "turn/completed" => {
            return match p["turn"]["status"].as_str() {
                Some("completed") => Ok(true),
                Some("failed") => Err(p["turn"]["error"]["message"].as_str().unwrap_or("Codex could not finish the response.").into()),
                _ => Err("The response was interrupted.".into()),
            }
        }
        "error" if p["willRetry"] != true => return Err(p["error"]["message"].as_str().unwrap_or("Codex returned an error.").into()),
        _ => {}
    }
    Ok(false)
}

fn instructions(request: &Request, tools: bool) -> String {
    let allowed = match (tools, request.web_search) {
        (false, false) => "Never invoke tools or access external resources. Use only the request content supplied by Niwcast.",
        (true, false) => "The only tools you may use are the MCP tools supplied with this request.",
        (false, true) => "The only tools you may use are web search.",
        (true, true) => "The only tools you may use are the MCP tools supplied with this request and web search.",
    };
    let search = if request.web_search { SEARCH } else { "Do not use web search." };
    let mut parts = vec![if tools { TOOL_SAFETY } else { SAFETY }, allowed, search];
    parts.extend(request.instructions.as_deref().and_then(non_empty));
    parts.join("\n\n")
}

fn history_item(m: &Message) -> Option<Value> {
    let (role, kind) = match m.role {
        Role::User => ("user", "input_text"),
        Role::Assistant => ("assistant", "output_text"),
        _ => return None,
    };
    let text = non_empty(&m.text)?;
    Some(json!({ "type": "message", "role": role, "content": [{ "type": kind, "text": text }] }))
}
