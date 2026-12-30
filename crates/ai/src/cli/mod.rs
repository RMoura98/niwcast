//! Installed AI apps: Claude, Codex, Grok, OpenCode and Cursor, each with the account it is signed in to.
//! Nothing here runs until a person switches one on.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Providers/Installed/Model/{InstalledAI,InstalledAILaunch}.swift,
//! Features/AI/Providers/Installed/Service/{InstalledAIManager,InstalledAIProbe,OpenCodeServer}.swift
pub mod bridge;
pub mod codex;
pub mod turn;

use crate::{
    connection::Efforts,
    http,
    process::{self, Spec},
    types::*,
};
use regex::Regex;
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{mpsc::RecvTimeoutError, Arc, LazyLock},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum App {
    Codex,
    Claude,
    Grok,
    OpenCode,
    Cursor,
}

impl App {
    pub const ALL: [App; 5] = [App::Codex, App::Claude, App::Grok, App::OpenCode, App::Cursor];

    pub fn id(self) -> &'static str {
        match self {
            App::Codex => "codex",
            App::Claude => "claude",
            App::Grok => "grok",
            App::OpenCode => "openCode",
            App::Cursor => "cursor",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.id() == id)
    }
    pub fn title(self) -> &'static str {
        match self {
            App::Codex => "Codex",
            App::Claude => "Claude",
            App::Grok => "Grok",
            App::OpenCode => "OpenCode",
            App::Cursor => "Cursor",
        }
    }
    fn commands(self) -> &'static [&'static str] {
        match self {
            App::Codex => &["codex"],
            App::Claude => &["claude"],
            App::Grok => &["grok"],
            App::OpenCode => &["opencode"],
            App::Cursor => &["cursor-agent", "agent"],
        }
    }
    pub fn install_url(self) -> &'static str {
        match self {
            App::Codex => "https://developers.openai.com/codex/cli",
            App::Claude => "https://code.claude.com/docs/en/setup",
            App::Grok => "https://x.ai/cli",
            App::OpenCode => "https://opencode.ai/v2/docs",
            App::Cursor => "https://cursor.com/docs/cli/overview",
        }
    }
    pub fn sign_in(self) -> &'static str {
        match self {
            App::Codex => "codex login",
            App::Claude => "claude auth login",
            App::Grok => "grok login",
            App::OpenCode => "opencode auth login",
            App::Cursor => "agent login",
        }
    }
    /// Set on every launch to keep the app inside the chat. A person's own value never wins.
    fn environment(self) -> Vec<(&'static str, String)> {
        match self {
            App::Claude => vec![("CLAUDE_CODE_SKIP_PROMPT_HISTORY", "1".into()), ("ENABLE_CLAUDEAI_MCP_SERVERS", "false".into())],
            App::OpenCode => vec![("OPENCODE_CONFIG_CONTENT", open_code_config(None))],
            App::Grok => vec![("GROK_DISABLE_AUTOUPDATER", "1".into()), ("GROK_AGENT_DASHBOARD", "0".into())],
            App::Cursor | App::Codex => vec![],
        }
    }
}

/// Tools a turn may call, whoever runs the loop.
#[derive(Clone)]
pub struct Tools {
    pub list: Vec<Tool>,
    /// `None` for no limit.
    pub rounds: Option<u32>,
    pub invoke: Arc<dyn Fn(&ToolCall, &Cancel) -> ToolResult + Send + Sync>,
}

/// How a person set an app up, and the empty folder it runs in.
#[derive(Clone, Debug, Default)]
pub struct Launch {
    /// Empty to find it.
    pub path: String,
    pub env: BTreeMap<String, String>,
    pub workspace: PathBuf,
}

impl Launch {
    /// A path that was set wins or fails. Falling back would hide the mistake it was set to fix.
    pub fn program(&self, app: App) -> Result<PathBuf, Phase> {
        match non_empty(&self.path) {
            Some(p) => process::locate(p)
                .filter(|_| Path::new(p.trim_matches('"')).is_absolute())
                .ok_or_else(|| Phase::Failed(format!("Nothing can be run at {p}. Check the command path."))),
            None => app.commands().iter().find_map(|c| process::locate(c)).ok_or(Phase::NotInstalled),
        }
    }

    pub fn spec(&self, app: App, program: &Path, args: Vec<String>) -> Result<Spec, String> {
        std::fs::create_dir_all(&self.workspace).map_err(|_| "Niwcast could not prepare its private AI folder.")?;
        let mut env: BTreeMap<String, String> = self.env.iter().filter(|(k, _)| is_name(k)).map(|(k, v)| (k.clone(), v.clone())).collect();
        env.insert("NO_COLOR".into(), "1".into());
        // OpenCode takes its folder from PWD ahead of the real one.
        env.insert("PWD".into(), self.workspace.to_string_lossy().into());
        env.extend(app.environment().into_iter().map(|(k, v)| (k.to_string(), v)));
        Ok(Spec { program: program.into(), args, env, dir: Some(self.workspace.clone()), ..Default::default() })
    }
}

pub fn is_name(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "phase", content = "message")]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    Ready,
    SignInRequired,
    NotInstalled,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppModel {
    pub id: String,
    pub name: String,
    pub efforts: Efforts,
    pub images: bool,
    pub tools: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    #[serde(flatten)]
    pub phase: Phase,
    pub version: Option<String>,
    pub models: Vec<AppModel>,
    /// Which account answers, so a person knows what is used up.
    pub account: Option<String>,
    pub plan: Option<String>,
}

/// Runs a command to its end, or until `enough` has what it needs. Returns what it printed and its exit code.
pub fn run(
    spec: &Spec,
    input: Option<&str>,
    timeout: Duration,
    cancel: &Cancel,
    enough: impl Fn(&str) -> bool,
) -> Result<(String, Option<i32>), String> {
    let (proc, lines) = process::spawn(spec)?;
    if let Some(input) = input {
        proc.write(input)?;
    } else {
        proc.close_input();
    }
    let until = Instant::now() + timeout;
    let mut out = String::new();
    loop {
        match lines.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                out += &line;
                out.push('\n');
                if enough(&line) {
                    return Ok((out, None));
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                proc.close_input();
                return Ok((out, proc.wait(Duration::from_secs(5))));
            }
            Err(RecvTimeoutError::Timeout) => cancel.check()?,
        }
        if Instant::now() > until {
            return Err("The command did not answer in time.".into());
        }
    }
}

pub fn plain(output: &str) -> String {
    static ESCAPE: LazyLock<Regex> = LazyLock::new(|| Regex::new("\x1b\\[[0-9;]*[A-Za-z]").unwrap());
    ESCAPE.replace_all(output, "").into_owned()
}

/// Asks an app who is signed in and which models it has. No model is called.
pub fn check(app: App, launch: &Launch, cancel: &Cancel) -> Status {
    let mut status = Status::default();
    status.phase = match probe(app, launch, cancel, &mut status) {
        Ok(phase) | Err(phase) => phase,
    };
    status
}

fn probe(app: App, launch: &Launch, cancel: &Cancel, status: &mut Status) -> Result<Phase, Phase> {
    let program = launch.program(app)?;
    let run = |args: &[&str], input: Option<&str>, enough: &dyn Fn(&str) -> bool| {
        let args = args.iter().map(|a| a.to_string()).collect();
        let spec = launch.spec(app, &program, args).map_err(Phase::Failed)?;
        run(&spec, input, Duration::from_secs(30), cancel, enough).map_err(Phase::Failed)
    };
    let (out, code) = run(&["--version"], None, &|_| false)?;
    if code != Some(0) {
        return Err(Phase::Failed("The installed command could not run.".into()));
    }
    status.version = Regex::new(r"\d+\.\d+(?:\.\d+)?(?:-[0-9A-Za-z.-]+)?").unwrap().find(&out).map(|m| m.as_str().into());
    let ready = |models: &[AppModel], otherwise: Phase| if models.is_empty() { otherwise } else { Phase::Ready };
    match app {
        App::Codex => {
            let mut codex = codex::Codex::start(launch, None, cancel).map_err(Phase::Failed)?;
            codex.check(status, cancel)
        }
        App::Claude => {
            let (out, code) = run(&["auth", "status", "--json"], None, &|_| false)?;
            if code != Some(0) || !logged_in(&out) {
                return Ok(Phase::SignInRequired);
            }
            let request = control("niwcast-models", json!({ "subtype": "initialize" }));
            let args: Vec<&str> = CLAUDE_CONTROL.to_vec();
            let (out, _) = run(&args, Some(&request), &|l| l.contains("niwcast-models"))?;
            let answer = control_answer(&out, "niwcast-models").unwrap_or_default();
            status.models = claude_models(&answer);
            let account = &answer["account"];
            status.account = account["email"].as_str().map(Into::into);
            status.plan = account["subscriptionType"].as_str().and_then(plan_title);
            Ok(ready(&status.models, Phase::Failed("Claude listed no models. Update Claude Code, then Check Again.".into())))
        }
        App::Grok => {
            let (out, code) = run(&["models"], None, &|_| false)?;
            let low = plain(&out).to_lowercase();
            if code == Some(0) && !low.contains("not authenticated") && !low.contains("not signed in") {
                status.models = grok_models(&out);
            }
            Ok(ready(&status.models, Phase::SignInRequired))
        }
        App::Cursor => {
            let (out, code) = run(&["status", "--format", "json"], None, &|_| false)?;
            if code != Some(0) || !logged_in(&out) {
                return Ok(Phase::SignInRequired);
            }
            let (out, _) = run(&["--list-models"], None, &|_| false)?;
            status.models = cursor_models(&out);
            Ok(ready(&status.models, Phase::Failed("Cursor returned no models.".into())))
        }
        App::OpenCode => {
            let major = status.version.as_deref().and_then(|v| v.split('.').next()?.parse::<u32>().ok());
            if major.is_none_or(|m| m < 2) {
                return Err(Phase::Failed("Niwcast needs OpenCode 2. Update OpenCode, then Check Again.".into()));
            }
            status.models = open_code_catalog(launch, &program, cancel).map_err(|_| {
                Phase::Failed("OpenCode could not list its models. Update OpenCode, then Check Again.".into())
            })?;
            Ok(ready(&status.models, Phase::SignInRequired))
        }
    }
}

/// A control request is answered without a prompt, so no model is called and nothing is used up.
pub const CLAUDE_CONTROL: [&str; 10] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--no-session-persistence",
    "--strict-mcp-config",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
];

pub fn control(id: &str, request: Value) -> String {
    json!({ "type": "control_request", "request_id": id, "request": request }).to_string()
}

pub fn control_answer(output: &str, id: &str) -> Option<Value> {
    output
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["type"] == "control_response" && v["response"]["request_id"] == id)
        .map(|mut v| v["response"]["response"].take())
}

/// Sends Claude one control request.
pub fn ask_claude(launch: &Launch, id: &str, request: Value, cancel: &Cancel) -> Result<Value, String> {
    let program = launch.program(App::Claude).map_err(|_| "Install Claude before using this.")?;
    let spec = launch.spec(App::Claude, &program, CLAUDE_CONTROL.map(String::from).to_vec())?;
    let (out, _) = run(&spec, Some(&control(id, request)), Duration::from_secs(30), cancel, |l| l.contains(id))?;
    control_answer(&out, id).ok_or("Claude did not answer.".into())
}

fn logged_in(output: &str) -> bool {
    let v: Value = serde_json::from_str(output.trim()).unwrap_or_default();
    ["loggedIn", "authenticated", "isAuthenticated"].iter().any(|k| v[*k] == true)
}

pub fn plan_title(plan: &str) -> Option<String> {
    let plan = plan.trim();
    let plan = if plan.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("claude ")) { &plan[7..] } else { plan };
    let mut c = plan.chars();
    Some(c.next()?.to_uppercase().chain(c).collect())
}

fn efforts(levels: Vec<String>, default: Option<String>) -> Efforts {
    let default = default.filter(|d| levels.contains(d)).or_else(|| levels.iter().find(|l| *l == "high").or(levels.first()).cloned());
    Efforts { levels, default }
}

fn claude_models(answer: &Value) -> Vec<AppModel> {
    let mut seen = HashSet::new();
    let entries = answer["models"].as_array().into_iter().flatten();
    entries
        .filter_map(|e| {
            // `default` only repeats another entry.
            let id = e["value"].as_str().filter(|v| !v.is_empty() && *v != "default")?;
            if !seen.insert(e["resolvedModel"].as_str().unwrap_or(id).to_string()) {
                return None;
            }
            // An older version starts the description with the version: "Opus 5.5 · Best…".
            let versioned = e["description"].as_str().and_then(|d| d.split_once(" · ")).and_then(|(v, _)| non_empty(v));
            let name = versioned.or(e["displayName"].as_str().and_then(non_empty)).unwrap_or(id);
            let levels = e["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(Into::into)).collect();
            Some(AppModel {
                id: id.into(),
                name: if name.starts_with("Claude") { name.into() } else { format!("Claude {name}") },
                efforts: efforts(levels, None),
                images: true,
                tools: true,
            })
        })
        .collect()
}

fn grok_models(output: &str) -> Vec<AppModel> {
    let mut seen = HashSet::new();
    plain(output)
        .lines()
        .filter_map(|l| l.trim().strip_prefix(['*', '-']))
        .filter_map(|l| l.trim_start_matches(['*', '-', ' ']).split([' ', '(', '\t']).next().and_then(non_empty).map(String::from))
        .filter(|id| seen.insert(id.clone()))
        .map(|id| AppModel {
            name: id.clone(),
            id,
            efforts: efforts(["low", "medium", "high", "xhigh"].map(Into::into).to_vec(), None),
            ..Default::default()
        })
        .collect()
}

fn cursor_models(output: &str) -> Vec<AppModel> {
    let mut seen = HashSet::new();
    plain(output)
        .lines()
        .filter_map(|l| l.split_once(" - "))
        .filter_map(|(id, name)| Some((non_empty(id)?.to_string(), non_empty(name)?.to_string())))
        .filter(|(id, _)| seen.insert(id.clone()))
        .map(|(id, name)| AppModel { id, name, ..Default::default() })
        .collect()
}

/// OpenCode lists its models only through a server of its own, which leaves when its input closes.
fn open_code_catalog(launch: &Launch, program: &Path, cancel: &Cancel) -> Result<Vec<AppModel>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let password = new_id() + &new_id();
    let mut spec = launch.spec(App::OpenCode, program, ["serve", "--stdio", "--port", "0"].map(String::from).to_vec())?;
    spec.env.insert("OPENCODE_PASSWORD".into(), password.clone());
    let (proc, lines) = process::spawn(&spec)?;
    let until = Instant::now() + Duration::from_secs(30);
    let url = loop {
        match lines.recv_timeout(Duration::from_millis(50)) {
            Ok(l) => {
                if let Some(u) = serde_json::from_str::<Value>(&l).ok().and_then(|v| v["url"].as_str().map(String::from)) {
                    break u;
                }
            }
            Err(RecvTimeoutError::Timeout) if Instant::now() < until => cancel.check()?,
            Err(_) => return Err("OpenCode did not start.".into()),
        }
    };
    if !crate::connection::is_loopback(&url) {
        return Err("OpenCode gave an address that is not on this PC.".into());
    }
    let get = |path: &str| {
        let auth = format!("Basic {}", STANDARD.encode(format!("opencode:{password}")));
        let headers = vec![("Authorization".to_string(), auth)];
        let r = http::fetch(&format!("{}{path}", url.trim_end_matches('/')), headers, None, Duration::from_secs(20), 32 << 20, cancel)?;
        serde_json::from_slice::<Value>(&r.body).ok().filter(|_| r.ok()).ok_or("OpenCode did not answer.".to_string())
    };
    // It answers before its plugins load, and the models come from those.
    while get("/api/plugin")?["data"].as_array().is_none_or(|a| a.is_empty()) {
        if Instant::now() > until {
            return Err("OpenCode did not get ready.".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let models = open_code_models(&get("/api/model")?);
    proc.close_input();
    proc.wait(Duration::from_secs(1));
    Ok(models)
}

fn open_code_models(v: &Value) -> Vec<AppModel> {
    const ORDER: [&str; 7] = ["none", "minimal", "low", "medium", "high", "xhigh", "max"];
    let mut out: Vec<AppModel> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let id = format!("{}/{}", e["providerID"].as_str()?, e["id"].as_str()?);
            let mut levels: Vec<String> =
                e["variants"].as_array().into_iter().flatten().filter_map(|v| v["id"].as_str().map(Into::into)).collect();
            levels.sort_by_key(|l| (ORDER.iter().position(|o| o == l).unwrap_or(99), l.clone()));
            let can = &e["capabilities"];
            Some(AppModel {
                name: id.clone(),
                id,
                efforts: efforts(levels, None),
                images: can["input"].as_array().is_some_and(|a| a.iter().any(|x| x == "image")),
                tools: can["tools"] == true,
            })
        })
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Refuses every tool of OpenCode's own. With a bridge, only the bridge's tools are let through.
pub fn open_code_config(bridge: Option<&bridge::Bridge>) -> String {
    let mut permissions = vec![json!({ "action": "*", "resource": "*", "effect": "deny" })];
    let mut system = "You are generating text inside Niwcast. Use only the conversation in this request.";
    let mut config = json!({ "share": "disabled", "snapshots": false });
    if let Some(b) = bridge {
        system = "You are generating text inside Niwcast. Use only the supplied MCP tools.";
        permissions.extend(b.names().map(|n| json!({ "action": format!("niwcast_{n}"), "resource": "*", "effect": "allow" })));
        config["mcp"]["servers"]["niwcast"] = json!({
            "type": "remote", "url": b.url, "oauth": false, "codemode": false,
            "headers": { "Authorization": format!("Bearer {}", b.bearer) },
        });
    }
    config["agents"]["niwcast"] = json!({ "system": system, "permissions": permissions });
    config.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogs() {
        let claude = json!({ "models": [
            { "value": "default", "resolvedModel": "a" },
            { "value": "opus", "resolvedModel": "a", "description": "Opus 5.5 · Best", "supportedEffortLevels": ["low", "high"] },
            { "value": "opus2", "resolvedModel": "a" },
            { "value": "haiku", "displayName": "Haiku" },
        ]});
        let m = claude_models(&claude);
        assert_eq!(m.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Claude Opus 5.5", "Claude Haiku"]);
        assert_eq!(m[0].efforts.default.as_deref(), Some("high"));
        assert_eq!(grok_models("\x1b[1mModels\x1b[0m\n * grok-9 (default)\n - grok-9\n - grok-8").len(), 2);
        assert_eq!(cursor_models("Models\ncomposer-2.5 - Composer 2.5\n")[0].name, "Composer 2.5");
        let open = open_code_models(&json!({ "data": [{ "providerID": "p", "id": "m", "variants": [{ "id": "max" }, { "id": "low" }], "capabilities": { "input": ["image"], "tools": true } }] }));
        assert_eq!((open[0].id.as_str(), open[0].efforts.levels.len(), open[0].images), ("p/m", 2, true));
        assert_eq!(open[0].efforts.levels[0], "low");
        assert_eq!(plan_title("Claude max").as_deref(), Some("Max"));
        assert!(is_name("A_1") && !is_name("1A") && !is_name("A-B"));
    }
}
