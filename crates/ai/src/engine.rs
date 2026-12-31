//! Live chats, the route each one goes to, and what the installed apps report.
//! Ported from Tinycast (AGPL-3.0): Features/AI/Chat/UI/{AIChatState,AIChatSurfacesState,AIChatCoordinator}.swift,
//! Features/AI/Providers/Service/AIProviderFactory.swift, Features/AI/PlanUsage/Service/PlanUsageMonitor.swift
use crate::{
    chat::*,
    cli::{self, codex::CodexProvider, turn, turn::AppProvider, App, Launch, Phase, Status, Tools},
    config::*,
    connection::{Capabilities, Efforts, Endpoint, DEFAULT_EFFORT, NO_EFFORT},
    history::History,
    http::HttpProvider,
    mcp::manager::Manager,
    prefs::Prefs,
    tool_loop,
    types::*,
    usage::{self, Plan},
};
use niwcast_feature::HostRef;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock, Weak,
    },
    thread,
    time::{Duration, Instant},
};

const MAX_QUESTION: usize = 100_000;
const POLL: Duration = Duration::from_secs(180);
const POLL_GAP: Duration = Duration::from_secs(30);

struct Live {
    session: Session,
    turn: Option<Cancel>,
    /// Counts turns, so a reply that was stopped can't write into the next one.
    generation: u64,
    dirty: bool,
}

#[derive(Clone, Default)]
pub struct Reading {
    pub plan: Option<Plan>,
    pub error: Option<String>,
    /// The account pays per use, so there is no plan to show.
    pub no_limits: bool,
    pub at: Option<Instant>,
    pub busy: bool,
}

/// How one turn reaches its model.
struct Route {
    provider: Box<dyn Provider>,
    /// Ours to run. An app with a loop of its own gets the tools through the provider instead.
    looped: bool,
}

pub struct Engine {
    me: Weak<Engine>,
    pub host: HostRef,
    pub config: Arc<Mutex<ConfigFile>>,
    pub mcp: Arc<Manager>,
    prefs: Mutex<Prefs>,
    // Lock order: chats, then history.
    chats: Mutex<HashMap<String, Live>>,
    history: Mutex<Option<History>>,
    /// Which chat each surface shows.
    shown: Mutex<HashMap<String, String>>,
    /// The chat a surface shows next, with an unsent line for it.
    next: Mutex<HashMap<String, (String, String)>>,
    /// Text and files a chat has waiting to be sent. In memory only.
    unsent: Mutex<HashMap<String, (String, Vec<Blob>)>>,
    /// Chats being given a name now.
    naming: Mutex<HashSet<String>>,
    apps: Mutex<BTreeMap<App, Status>>,
    plans: Mutex<BTreeMap<App, Reading>>,
    polling: AtomicBool,
    /// Told after each reading, for the icon next to the clock.
    pub on_usage: OnceLock<Box<dyn Fn() + Send + Sync>>,
    closed: AtomicBool,
}

impl Engine {
    pub fn new(host: HostRef, config: Arc<Mutex<ConfigFile>>, mcp: Arc<Manager>) -> Arc<Self> {
        turn::sweep(&host.data_dir().join("workspace"));
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            host,
            config,
            mcp,
            prefs: Default::default(),
            chats: Default::default(),
            history: Mutex::new(None),
            shown: Default::default(),
            next: Default::default(),
            unsent: Default::default(),
            naming: Default::default(),
            apps: Default::default(),
            plans: Default::default(),
            polling: AtomicBool::new(false),
            on_usage: OnceLock::new(),
            closed: AtomicBool::new(false),
        })
    }

    pub fn prefs(&self) -> Prefs {
        lock(&self.prefs).clone()
    }

    /// Off means nothing is open, running or asked.
    pub fn apply(&self, new: Prefs) {
        let old = std::mem::replace(&mut *lock(&self.prefs), new.clone());
        self.mcp.on.store(new.enabled && new.mcp_enabled, Ordering::SeqCst);
        if !(new.enabled && new.mcp_enabled) {
            self.mcp.stop();
        }
        if !new.any_on() {
            lock(&self.apps).clear();
        }
        if !new.enabled {
            self.stop_all();
            lock(&self.chats).clear();
            lock(&self.shown).clear();
            lock(&self.unsent).clear();
            *lock(&self.history) = None;
            lock(&self.plans).clear();
        } else {
            if !old.enabled || old.retention != new.retention {
                self.prune();
            }
            self.watch_plans();
        }
        self.host.emit("prefs", json!(new));
    }

    pub fn require_on(&self) -> Result<(), String> {
        lock(&self.prefs).enabled.then_some(()).ok_or("AI is off. Turn it on in Settings.".into())
    }

    fn history<T>(&self, use_it: impl FnOnce(&mut History) -> Result<T, String>) -> Result<T, String> {
        let mut history = lock(&self.history);
        if history.is_none() {
            self.require_on()?;
            let (h, problem) = History::open(&self.host.data_dir())?;
            if let Some(p) = problem {
                self.host.toast(&p);
            }
            *history = Some(h);
        }
        use_it(history.as_mut().unwrap())
    }

    fn prune(&self) {
        let Some(days) = self.prefs().keep_days() else { return };
        let _ = self.history(|h| h.prune(now_ms() - days * 86_400_000));
    }

    // Routes

    fn launch(&self, app: App) -> Launch {
        let installed = lock(&self.config).now.installed.get(app.id()).cloned().unwrap_or_default();
        Launch { path: installed.path, env: self.map_secret(&format!("env.{}", app.id())), workspace: self.host.data_dir().join("workspace") }
    }
    pub fn map_secret(&self, name: &str) -> BTreeMap<String, String> {
        self.host.secret(name).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn status(&self, app: App) -> Status {
        lock(&self.apps).get(&app).cloned().unwrap_or_default()
    }

    /// Asks an app who is signed in, on a thread. `force` asks again.
    pub fn check(&self, app: App, force: bool) {
        if !self.prefs().any_on() || !lock(&self.config).now.is_on(app.id()) {
            lock(&self.apps).remove(&app);
            return;
        }
        {
            let mut apps = lock(&self.apps);
            let s = apps.entry(app).or_default();
            if s.phase == Phase::Checking || (!force && s.phase != Phase::Idle) {
                return;
            }
            s.phase = Phase::Checking;
        }
        self.host.emit("setup", json!({}));
        let (me, launch) = (self.me.clone(), self.launch(app));
        thread::spawn(move || {
            let status = cli::check(app, &launch, &Cancel::default());
            let Some(me) = me.upgrade() else { return };
            if let Some(s) = lock(&me.apps).get_mut(&app) {
                *s = status;
            }
            me.host.emit("setup", json!({}));
            me.host.commands_changed();
        });
    }
    pub fn check_apps(&self) {
        App::ALL.into_iter().for_each(|a| self.check(a, false));
    }

    /// Every model a chat can pick, by route.
    pub fn models(&self) -> Vec<Value> {
        let config = lock(&self.config).now.clone();
        let prefs = self.prefs();
        let efforts = |e: Option<Efforts>| {
            json!(e.map_or(vec![], |e| e.levels).iter().map(|l| json!({ "id": l, "title": effort_title(l) })).collect::<Vec<_>>())
        };
        let mut out = vec![];
        for app in App::ALL.into_iter().filter(|a| config.is_on(a.id())) {
            // A picker must be able to show what it holds, so the chosen models are always listed.
            let shown = config.installed.get(app.id()).and_then(|i| i.shown.clone());
            let listed = |id: &str| {
                let key = format!("{}/{id}", app.id());
                shown.as_ref().is_none_or(|s| s.iter().any(|m| m == id)) || key == prefs.default_model || key == prefs.quick_model
            };
            let models: Vec<Value> = self
                .status(app)
                .models
                .iter()
                .filter(|m| listed(&m.id))
                .map(|m| json!({ "key": format!("{}/{}", app.id(), m.id), "name": m.name, "efforts": efforts(Some(m.efforts.clone())) }))
                .collect();
            out.push(json!({ "route": app.id(), "title": app.title(), "models": models }));
        }
        for c in config.connections.iter().filter(|c| !c.off) {
            let models: Vec<Value> = c
                .models
                .iter()
                .map(|m| json!({ "key": format!("api:{}/{m}", c.id), "name": m, "efforts": efforts(c.efforts_for(m)) }))
                .collect();
            out.push(json!({ "route": format!("api:{}", c.id), "title": c.title(), "models": models }));
        }
        out.retain(|g| !g["models"].as_array().unwrap().is_empty());
        out
    }

    /// The chat's own model where it can still be reached, else the default, else the first there is.
    pub fn resolve(&self, wanted: Option<&Selection>) -> Option<Selection> {
        let config = lock(&self.config).now.clone();
        let default = self.prefs().default_selection();
        if let Some(s) = [wanted, default.as_ref()].into_iter().flatten().find(|s| config.reaches(s)) {
            return Some(s.clone());
        }
        let first = self.models().first()?["models"][0]["key"].as_str()?.to_string();
        Selection::parse(&first, "")
    }

    pub fn capabilities(&self, s: &Selection) -> Capabilities {
        if let Some(id) = s.connection() {
            return lock(&self.config).now.connection(id).map(|c| c.capabilities(&s.model)).unwrap_or_default();
        }
        let app = App::from_id(&s.route);
        let model = app.and_then(|a| self.status(a).models.into_iter().find(|m| m.id == s.model));
        let model = model.as_ref();
        match app {
            Some(App::Codex) => Capabilities { images: model.is_none_or(|m| m.images), documents: false, web_search: true, tools: true },
            Some(App::Claude) => Capabilities { images: true, documents: false, web_search: false, tools: true },
            Some(App::OpenCode) => {
                Capabilities { images: model.is_some_and(|m| m.images), tools: model.is_some_and(|m| m.tools), ..Default::default() }
            }
            _ => Capabilities::default(),
        }
    }

    fn route(&self, s: &Selection, tools: Option<Tools>) -> Result<Route, String> {
        if let Some(id) = s.connection() {
            let c = lock(&self.config).now.connection(id).cloned().ok_or("Choose a model first.")?;
            if c.off {
                return Err(format!("{} is turned off in AI Settings.", c.title()));
            }
            let effort = c.offered_effort(s.effort.as_deref(), &s.model);
            let key = self.host.secret(&format!("key.{id}")).unwrap_or_default();
            let headers = self.map_secret(&format!("headers.{id}"));
            crate::connection::key_action("", &c, Some(&c), !key.is_empty(), !headers.is_empty())
                .map_err(|_| format!("{} has no API key yet. Add it in AI Settings.", c.title()))?;
            let endpoint = Endpoint {
                provider: c.provider,
                base_url: crate::connection::validate_url(&c.base_url)?,
                model: s.model.clone(),
                disables_thinking: c.takes_thinking_field() && effort.as_deref() == Some(NO_EFFORT),
                effort,
                max_output_tokens: c.output_limits.get(&s.model).copied(),
                headers,
                key,
            };
            return Ok(Route { provider: Box::new(HttpProvider(endpoint)), looped: true });
        }
        let app = App::from_id(&s.route).ok_or("Choose a model first.")?;
        let offered = self.status(app).models.into_iter().find(|m| m.id == s.model).map(|m| m.efforts.levels).unwrap_or_default();
        let effort = s.effort.clone().filter(|e| e != DEFAULT_EFFORT && offered.contains(e));
        let (launch, model) = (self.launch(app), s.model.clone());
        let provider: Box<dyn Provider> = match app {
            App::Codex => Box::new(CodexProvider { launch, model, effort, tools }),
            _ => Box::new(AppProvider { app, launch, model, effort, tools }),
        };
        Ok(Route { provider, looped: false })
    }

    /// One answer to one request, without a chat, tools or web search.
    pub fn once(&self, s: &Selection, request: &Request, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
        self.route(s, None)?.provider.stream(request, cancel, on)
    }

    // Chats

    fn insert(&self, chats: &mut HashMap<String, Live>, session: Session) -> String {
        let id = session.id.clone();
        chats.entry(id.clone()).or_insert(Live { session, turn: None, generation: 0, dirty: false });
        id
    }

    /// Shows a chat on a surface: the one asked for, or the one its open policy picks.
    pub fn open(&self, surface: &str, id: Option<&str>, new: bool) -> Result<Value, String> {
        self.require_on()?;
        self.check_apps();
        self.mcp.warm_up();
        let prefs = self.prefs();
        let mut chats = lock(&self.chats);
        let resident = lock(&self.shown).get(surface).cloned().filter(|r| chats.contains_key(r));
        let (next, draft) = lock(&self.next).remove(surface).unzip();
        // Without a chat, the draft is for whichever one this surface shows.
        let joins = next.as_ref().is_some_and(String::is_empty);
        let next = next.filter(|id| !id.is_empty());
        let wanted = match id.map(String::from).or(next) {
            Some(id) => Some(id),
            None if new => None,
            None => {
                // Unsent work stays where it is, and so does a reply on its way.
                let busy = resident.clone().filter(|r| chats[r].turn.is_some() || lock(&self.unsent).contains_key(r));
                let last = resident.map(|r| (r.clone(), chats[&r].session.updated)).or_else(|| self.history(|h| Ok(h.latest())).ok()?);
                let after = prefs.new_after();
                let elsewhere: Vec<String> = lock(&self.shown).iter().filter(|(k, _)| *k != surface).map(|(_, v)| v.clone()).collect();
                // One place at a time: a chat the other surface has is not taken from it.
                let last = last.filter(|l| !elsewhere.contains(&l.0));
                busy.or(last.filter(|l| resumes(prefs.opens_to == "recent", after, Some(l.1), now_ms())).map(|l| l.0))
            }
        };
        let id = match wanted {
            Some(id) if chats.contains_key(&id) => id,
            Some(id) => match self.history(|h| h.load(&id))? {
                Some(s) => self.insert(&mut chats, s),
                None => return Err("That chat is gone.".into()),
            },
            None => self.insert(&mut chats, Session::new()),
        };
        let mut shown = lock(&self.shown);
        shown.insert(surface.into(), id.clone());
        let kept: HashSet<String> = shown.values().cloned().collect();
        drop(shown);
        chats.retain(|i, l| kept.contains(i) || l.turn.is_some());
        let mut view = self.view(&chats[&id]);
        let mut unsent = lock(&self.unsent);
        unsent.retain(|i, _| chats.contains_key(i) || self.history(|h| Ok(h.item(i).is_some())).unwrap_or(false));
        let (text, files) = unsent.get(&id).cloned().unwrap_or_default();
        let (draft, text) = (draft.filter(|d| !d.is_empty()), Some(text).filter(|t| !t.is_empty()));
        view["draft"] = json!(match (text, draft) {
            // A link's text never takes the place of what the person typed.
            (Some(text), Some(draft)) if joins => Some(format!("{text}\n{draft}")),
            (text, draft) => draft.or(text),
        });
        view["unsent"] = json!(files);
        Ok(view)
    }

    /// Keeps what a chat has waiting, for when its page is gone. What is left out stays as it was.
    pub fn keep_unsent(&self, id: &str, text: Option<&str>, files: Option<Vec<Blob>>) {
        if !lock(&self.chats).contains_key(id) {
            return;
        }
        let mut unsent = lock(&self.unsent);
        let (mut old_text, mut old_files) = unsent.remove(id).unwrap_or_default();
        if let Some(t) = text.filter(|t| t.len() <= MAX_QUESTION) {
            old_text = t.into();
        }
        if let Some(f) = files.filter(|f| f.len() <= MAX_ATTACHMENTS && f.iter().map(Blob::size).sum::<usize>() <= MAX_ATTACHED_BYTES) {
            old_files = f;
        }
        if !old_text.trim().is_empty() || !old_files.is_empty() {
            unsent.insert(id.into(), (old_text, old_files));
        }
    }

    /// A chat to look at, without opening it.
    pub fn peek(&self, id: &str) -> Result<Value, String> {
        if let Some(l) = lock(&self.chats).get(id) {
            return Ok(self.view(l));
        }
        let session = self.history(|h| h.load(id))?.ok_or("That chat is gone.")?;
        Ok(self.view(&Live { session, turn: None, generation: 0, dirty: false }))
    }

    pub fn next(&self, surface: &str, id: &str, draft: &str) {
        lock(&self.next).insert(surface.into(), (id.into(), draft.into()));
    }

    /// A link's text joins the window's unsent line, and is never sent. A window that is only just opening
    /// reads it with `open`, and one that is there already takes it when it hears `draft`.
    pub fn draft_for_window(&self, draft: &str) {
        self.next("window", "", draft);
        self.host.emit("draft", json!({}));
    }

    pub fn take_draft(&self, surface: &str) -> Option<String> {
        let mut next = lock(&self.next);
        next.get(surface).is_some_and(|(id, _)| id.is_empty()).then(|| next.remove(surface)).flatten().map(|(_, draft)| draft)
    }

    pub fn has(&self, id: &str) -> bool {
        lock(&self.chats).contains_key(id) || self.history(|h| Ok(h.item(id).is_some())).unwrap_or(false)
    }

    /// Asks in a new chat, which Quick AI shows next.
    pub fn ask(&self, text: &str) -> Result<(), String> {
        self.require_on()?;
        self.check_apps();
        let id = self.insert(&mut lock(&self.chats), Session::new());
        self.next("quick", &id, "");
        self.send(&id, text, vec![]).map(drop).inspect_err(|_| self.next("quick", &id, text))
    }

    /// Moves a chat and its unsent line to the window. Quick AI starts empty next time.
    pub fn to_window(&self, id: &str, draft: &str) {
        self.next("window", id, draft);
        lock(&self.shown).retain(|surface, shown| surface == "window" || shown != id);
        self.host.emit("continue", json!({ "id": id }));
    }

    /// The window closed. A reply on its way still finishes.
    pub fn leave(&self, surface: &str) {
        let mut chats = lock(&self.chats);
        let mut shown = lock(&self.shown);
        if shown.get(surface).is_none_or(|id| !lock(&self.unsent).contains_key(id)) {
            shown.remove(surface);
        }
        chats.retain(|i, l| l.turn.is_some() || shown.values().any(|s| s == i));
    }

    fn view(&self, l: &Live) -> Value {
        let s = &l.session;
        let item = lock(&self.history).as_ref().and_then(|h| h.item(&s.id));
        json!({
            "id": s.id, "title": item.as_ref().map_or(s.title(), |i| i.title.clone()), "saved": item.is_some(),
            "pinned": item.is_some_and(|i| i.pinned), "streaming": l.turn.is_some(),
            "entries": s.entries.iter().map(Entry::view).collect::<Vec<_>>(), "scope": s.scope, "preset": s.preset, "context": s.context(),
            "model": self.model_view(s.model.as_ref()),
        })
    }

    fn model_view(&self, wanted: Option<&Selection>) -> Value {
        let Some(s) = self.resolve(wanted) else { return Value::Null };
        let key = s.key();
        let groups = self.models();
        let found = groups.iter().find_map(|g| {
            let m = g["models"].as_array()?.iter().find(|m| m["key"] == key.as_str())?;
            Some((g["title"].clone(), m.clone()))
        });
        let (route, model) = found.unwrap_or((json!(App::from_id(&s.route).map(App::title)), json!({ "name": s.model, "efforts": [] })));
        json!({ "key": key, "name": model["name"], "route": route, "effort": s.effort, "efforts": model["efforts"], "can": self.capabilities(&s) })
    }

    fn with<T>(&self, id: &str, edit: impl FnOnce(&mut Live) -> Result<T, String>) -> Result<T, String> {
        edit(lock(&self.chats).get_mut(id).ok_or("That chat is no longer open.")?)
    }

    pub fn show(&self, id: &str) -> Result<Value, String> {
        lock(&self.chats).get(id).map(|l| self.view(l)).ok_or("That chat is no longer open.".into())
    }

    /// Writes a chat that has something in it.
    fn save(&self, l: &Live) {
        if l.session.entries.is_empty() {
            return;
        }
        if let Err(e) = self.history(|h| h.save(&l.session)) {
            self.host.toast(&e);
        }
    }

    pub fn set_model(&self, id: &str, key: &str, effort: &str) -> Result<Value, String> {
        let s = Selection::parse(key, effort).ok_or("Choose a model first.")?;
        if !lock(&self.config).now.reaches(&s) {
            return Err("That model is no longer set up.".into());
        }
        let view = self.with(id, |l| {
            l.session.model = Some(s.clone());
            self.save(l);
            Ok(self.view(l))
        })?;
        // The next new chat starts with it too.
        let new = Prefs { default_model: s.key(), default_effort: s.effort.unwrap_or_default(), ..self.prefs() };
        if new != self.prefs() {
            if let Err(e) = self.host.save_settings(json!(new)) {
                self.host.toast(&e);
            }
        }
        Ok(view)
    }

    pub fn set_scope(&self, id: &str, scope: Scope) -> Result<Value, String> {
        self.with(id, |l| {
            l.session.scope = scope;
            self.save(l);
            Ok(self.view(l))
        })
    }

    /// Only a chat without messages takes a preset. It keeps the text it was given.
    pub fn set_preset(&self, id: &str, preset: Option<&str>) -> Result<Value, String> {
        let found = match preset {
            Some(p) => Some(lock(&self.config).now.presets.iter().find(|x| x.id == p).cloned().ok_or("That preset is gone.")?),
            None => None,
        };
        self.with(id, |l| {
            if !l.session.entries.is_empty() {
                return Err("A preset can only be chosen before the first message.".into());
            }
            let p = found.unwrap_or_default();
            l.session.preset = preset.map(|_| Stamp { id: p.id, name: p.name, instructions: p.instructions });
            l.session.model = p.model;
            l.session.scope = p.scope;
            Ok(self.view(l))
        })
    }

    pub fn send(&self, id: &str, text: &str, files: Vec<Blob>) -> Result<Value, String> {
        self.require_on()?;
        let (server, text) = address(text, &self.mcp.slugs());
        let text = text.trim();
        if text.is_empty() && files.is_empty() {
            return Err("Type a message first.".into());
        }
        if text.len() > MAX_QUESTION {
            return Err("That message is too long. Attach it as a file or shorten it.".into());
        }
        let (view, session) = self.with(id, |l| {
            if l.turn.is_some() {
                return Err("Wait for the reply, or stop it first.".into());
            }
            let model = self.resolve(l.session.model.as_ref()).ok_or("Choose a model first. AI Settings adds providers.")?;
            let can = self.capabilities(&model);
            let (images, documents) = accept_files(files, can.images, can.documents)?;
            let mut question = Entry::question(text, images, documents);
            question.server = server;
            l.session.model = Some(model.clone());
            l.session.entries.push(question);
            self.begin(l, model);
            lock(&self.unsent).remove(id);
            Ok((self.view(l), l.session.clone()))
        })?;
        // While the answer is written, so the list has a name before it ends.
        self.name(session);
        Ok(view)
    }

    /// Answers the last question again.
    pub fn regenerate(&self, id: &str) -> Result<Value, String> {
        self.require_on()?;
        self.with(id, |l| {
            if l.turn.is_some() {
                return Err("Wait for the reply, or stop it first.".into());
            }
            let last = l.session.entries.iter().rposition(|e| e.user).ok_or("There is nothing to answer again.")?;
            let model = self.resolve(l.session.model.as_ref()).ok_or("Choose a model first. AI Settings adds providers.")?;
            let can = self.capabilities(&model);
            let q = &l.session.entries[last];
            if (!can.images && !q.images.is_empty()) || (!can.documents && q.documents.iter().any(|d| d.mime == PDF)) {
                return Err("This model can't read the attached files. Switch model first.".into());
            }
            l.session.entries.truncate(last + 1);
            self.begin(l, model);
            Ok(self.view(l))
        })
    }

    fn begin(&self, l: &mut Live, model: Selection) {
        l.session.entries.push(Entry::reply());
        l.session.updated = now_ms();
        l.generation += 1;
        l.dirty = false;
        let cancel = Cancel::default();
        l.turn = Some(cancel.clone());
        self.save(l);
        let (me, session, generation) = (self.me.clone(), l.session.clone(), l.generation);
        let ticking = (me.clone(), session.id.clone());
        thread::spawn(move || {
            let Some(me) = me.upgrade() else { return };
            let id = session.id.clone();
            let outcome = me.answer(&session, &model, &cancel, &mut |event| {
                if let Some(l) = lock(&me.chats).get_mut(&id).filter(|l| l.generation == generation && l.turn.is_some()) {
                    l.session.entries.last_mut().unwrap().receive(event);
                    l.dirty = true;
                }
            });
            me.finish(&id, generation, outcome);
        });
        // Draws on a clock of its own, so the last words show without waiting for more.
        thread::spawn(move || {
            let (me, id) = ticking;
            let mut pause = 40;
            loop {
                thread::sleep(Duration::from_millis(pause));
                let Some(me) = me.upgrade() else { return };
                let mut chats = lock(&me.chats);
                let Some(l) = chats.get_mut(&id).filter(|l| l.generation == generation && l.turn.is_some()) else { return };
                if std::mem::take(&mut l.dirty) {
                    let entry = l.session.entries.last().unwrap();
                    // A long reply costs more to draw.
                    pause = 40 + (entry.text.len() as u64 / 200).min(260);
                    let view = entry.view();
                    drop(chats);
                    me.host.emit("chat", json!({ "id": id, "entry": view, "streaming": true }));
                }
            }
        });
    }

    fn answer(&self, session: &Session, model: &Selection, cancel: &Cancel, on: &mut dyn FnMut(Event)) -> Result<(), String> {
        let prefs = self.prefs();
        let can = self.capabilities(model);
        let preset = session.preset.as_ref().map(|p| p.instructions.as_str());
        let mut request = Request::new(
            instructions(prefs.system_prompt_enabled, &prefs.system_prompt, preset, prefs.choices),
            session.request_messages(TEXT_BUDGET),
        );
        request.web_search = prefs.web_search && can.web_search;
        let only = session.entries.iter().rev().find(|e| e.user).and_then(|e| e.server.clone());
        if only.is_some() && !can.tools {
            return Err("This model can't use MCP servers. Switch model to ask one.".into());
        }
        if can.tools {
            // Naming a server is asking for it, whatever the chat has switched off.
            let all = Scope::default();
            request.tools = self.mcp.tools(only.as_deref(), if only.is_some() { &all } else { &session.scope }, cancel);
        }
        cancel.check()?;
        let (mcp, chat) = (self.mcp.clone(), session.id.clone());
        let invoke = move |call: &ToolCall, cancel: &Cancel| mcp.invoke(&chat, call, cancel);
        let tools = Tools { list: request.tools.clone(), rounds: prefs.rounds(), invoke: Arc::new(invoke.clone()) };
        let route = self.route(model, Some(tools))?;
        if route.looped && !request.tools.is_empty() {
            tool_loop::stream(&*route.provider, &request, prefs.rounds(), &invoke, cancel, on)
        } else {
            route.provider.stream(&request, cancel, on)
        }
    }

    fn finish(&self, id: &str, generation: u64, outcome: Result<(), String>) {
        let mut chats = lock(&self.chats);
        let Some(l) = chats.get_mut(id).filter(|l| l.generation == generation && l.turn.is_some()) else { return };
        let ok = outcome.is_ok();
        l.session.entries.last_mut().unwrap().finish(outcome);
        l.session.updated = now_ms();
        l.turn = None;
        self.save(l);
        let entry = l.session.entries.last().unwrap().view();
        let session = l.session.clone();
        if !lock(&self.shown).values().any(|s| s == id) {
            chats.remove(id);
        }
        drop(chats);
        self.host.emit("chat", json!({ "id": id, "entry": entry, "streaming": false }));
        self.host.emit("chats", json!({}));
        if ok && session.model.as_ref().is_some_and(|m| m.route == App::Claude.id()) && self.prefs().watches_plans() {
            // Claude says nothing about its limits during a chat.
            self.read_plan(App::Claude, true);
        }
        if ok {
            self.name(session);
        }
    }

    pub fn stop(&self, id: &str) {
        let turn = lock(&self.chats).get(id).and_then(|l| l.turn.clone().map(|t| (t, l.generation)));
        if let Some((cancel, generation)) = turn {
            // The reply ends now, however long the route takes to notice.
            self.finish(id, generation, Err(CANCELLED.into()));
            cancel.cancel();
        }
    }
    fn stop_all(&self) {
        let ids: Vec<String> = lock(&self.chats).keys().cloned().collect();
        ids.iter().for_each(|id| self.stop(id));
    }

    /// Names a chat after its first question, with the model it asks. Tried again after an answer if that failed.
    fn name(&self, session: Session) {
        let named = self.history(|h| Ok(h.item(&session.id).is_none_or(|i| i.named))).unwrap_or(true);
        let (Some(about), Some(model), false) = (session.title_request(), session.model.clone(), named) else { return };
        if !lock(&self.naming).insert(session.id.clone()) {
            return;
        }
        let me = self.me.clone();
        thread::spawn(move || {
            let Some(me) = me.upgrade() else { return };
            let cancel = Cancel::default();
            let raw = if model.route == App::Claude.id() {
                let ask = json!({ "subtype": "generate_session_title", "description": about, "persist": false });
                let answer = cli::ask_claude(&me.launch(App::Claude), "niwcast-title", ask, &cancel);
                answer.ok().and_then(|a| a["title"].as_str().map(String::from))
            } else {
                let mut text = String::new();
                let request = Request::new(Some(TITLE_INSTRUCTIONS.into()), vec![Message::new(Role::User, about)]);
                let done = me.once(&Selection { effort: None, ..model }, &request, &cancel, &mut |e| {
                    if let Event::Text(t) = e {
                        text += &t;
                    }
                });
                done.ok().map(|_| text)
            };
            lock(&me.naming).remove(&session.id);
            let Some(title) = raw.as_deref().and_then(clean_title) else { return };
            if me.history(|h| h.set_generated(&session.id, &title)).is_ok() {
                me.host.emit("chats", json!({}));
            }
        });
    }

    pub fn list(&self, query: &str) -> Result<Value, String> {
        let items = self.history(|h| h.list(query, 300))?;
        let chats = lock(&self.chats);
        let out: Vec<Value> = items
            .into_iter()
            .map(|i| {
                let streaming = chats.get(&i.id).is_some_and(|l| l.turn.is_some());
                let mut v = json!(i);
                v["streaming"] = json!(streaming);
                v
            })
            .collect();
        Ok(json!(out))
    }

    pub fn change_saved(&self, change: impl FnOnce(&mut History) -> Result<(), String>) -> Result<Value, String> {
        self.history(change)?;
        self.host.emit("chats", json!({}));
        Ok(Value::Null)
    }

    pub fn delete(&self, id: &str) -> Result<Value, String> {
        {
            let mut chats = lock(&self.chats);
            if let Some(cancel) = chats.remove(id).and_then(|l| l.turn) {
                cancel.cancel();
            }
            lock(&self.unsent).remove(id);
            self.history(|h| h.delete(id))?;
        }
        self.mcp.forget_chat(id);
        self.host.emit("deleted", json!({ "id": id }));
        self.host.emit("chats", json!({}));
        Ok(Value::Null)
    }

    /// Every chat that isn't pinned.
    pub fn delete_all(&self) -> Result<Value, String> {
        let pinned: HashSet<String> = self.history(|h| Ok(h.list("", 100_000)?.into_iter().filter(|i| i.pinned).map(|i| i.id).collect()))?;
        let count = {
            let mut chats = lock(&self.chats);
            chats.retain(|id, l| {
                let keep = pinned.contains(id);
                if let (false, Some(c)) = (keep, &l.turn) {
                    c.cancel();
                }
                keep
            });
            self.history(|h| h.delete_all())?
        };
        self.host.emit("deleted", json!({ "all": true }));
        self.host.emit("chats", json!({}));
        Ok(json!(count))
    }

    fn markdown(&self, id: &str) -> Result<(String, String), String> {
        let open = lock(&self.chats).get(id).map(|l| l.session.clone());
        let session = match open {
            Some(s) => s,
            None => self.history(|h| h.load(id))?.ok_or("That chat is gone.")?,
        };
        let title = self.history(|h| Ok(h.item(id).map(|i| i.title)))?.unwrap_or(session.title());
        Ok((session.markdown(&title), title))
    }
    pub fn copy(&self, id: &str) -> Result<Value, String> {
        self.host.copy_text(&self.markdown(id)?.0).map(|_| Value::Null)
    }
    /// Writes the chat where `pick` says, given a name to suggest. Nothing happens if it picks no place.
    pub fn export(&self, id: &str, pick: impl FnOnce(&str) -> Result<Option<PathBuf>, String>) -> Result<Value, String> {
        let (text, title) = self.markdown(id)?;
        let safe: String = title.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
        let safe = safe.split_whitespace().collect::<Vec<_>>().join(" ");
        let name = format!("{}.md", format!("Chat {}", clip(&safe, 80)).trim_end_matches(['.', ' ']));
        let Some(path) = pick(&name)? else { return Ok(Value::Null) };
        std::fs::write(&path, text).map_err(|_| "Niwcast couldn't write the file.")?;
        Ok(json!(path.file_name().map(|n| n.to_string_lossy())))
    }

    // Backup

    pub fn export_chats(&self) -> Result<BTreeMap<String, Value>, String> {
        self.history(|h| h.export())
    }
    pub fn import_chat(&self, id: &str, value: Option<&Value>) -> Result<(), String> {
        let mut chats = lock(&self.chats);
        if chats.get(id).is_some_and(|l| l.turn.is_some()) {
            return Err("That chat is being answered. Try again when it is done.".into());
        }
        chats.remove(id);
        self.history(|h| match value {
            Some(v) => h.import(id, v),
            None => h.delete(id),
        })?;
        drop(chats);
        self.host.emit("chats", json!({}));
        Ok(())
    }

    // Plan usage

    fn plan_apps(&self) -> Vec<App> {
        if !self.prefs().enabled {
            return vec![];
        }
        let config = lock(&self.config);
        [App::Claude, App::Codex].into_iter().filter(|a| config.now.is_on(a.id())).collect()
    }

    /// What is known now, for each app that is on.
    pub fn plans(&self) -> Vec<(App, Reading)> {
        let plans = lock(&self.plans);
        let unread = || Reading { busy: true, ..Default::default() };
        self.plan_apps().into_iter().map(|a| (a, plans.get(&a).cloned().unwrap_or_else(unread))).collect()
    }

    /// Asks again on threads, unless the last answer is younger than half a minute.
    pub fn read_plans(&self) {
        self.plan_apps().into_iter().for_each(|a| self.read_plan(a, false));
    }

    /// For a page: what is known now, while newer readings are on their way.
    pub fn usage(&self) -> Value {
        self.read_plans();
        let view = |(a, r): (App, Reading)| {
            json!({
                "id": a.id(), "title": plan_name(a), "plan": r.plan.map(|p| p.view(now_ms())), "error": r.error, "noLimits": r.no_limits, "busy": r.busy,
                "seconds": r.at.map(|t| t.elapsed().as_secs()),
            })
        };
        self.plans().into_iter().map(view).collect()
    }

    fn read_plan(&self, app: App, now: bool) {
        {
            let mut plans = lock(&self.plans);
            let r = plans.entry(app).or_default();
            if r.busy || !now && r.at.is_some_and(|t| t.elapsed() < POLL_GAP) {
                return;
            }
            r.busy = true;
        }
        let (me, launch) = (self.me.clone(), self.launch(app));
        thread::spawn(move || {
            let cancel = Cancel::default();
            let read = if app == App::Claude { usage::read_claude(&launch, &cancel) } else { usage::read_codex(&launch, &cancel) };
            let Some(me) = me.upgrade() else { return };
            let mut alert = None;
            if let Some(r) = lock(&me.plans).get_mut(&app) {
                r.busy = false;
                r.at = Some(Instant::now());
                match read {
                    Ok(plan) => {
                        alert = plan.as_ref().and_then(|p| usage::alert(plan_name(app), r.plan.as_ref(), p));
                        r.no_limits = plan.is_none();
                        r.error = plan.is_none().then(|| "This account has no plan limits.".into());
                        r.plan = plan;
                    }
                    // The last reading stays, with the reason it is old.
                    Err(e) => r.error = Some(e),
                }
            }
            if let Some(text) = alert.filter(|_| me.prefs().usage_alerts) {
                me.host.toast(&text);
            }
            me.usage_changed();
        });
    }

    fn usage_changed(&self) {
        self.host.emit("usage", json!({}));
        if let Some(tell) = self.on_usage.get() {
            tell();
        }
    }

    /// Reads now and then while an app with a plan is on, for the alerts and for the icon.
    pub fn watch_plans(&self) {
        if !self.prefs().watches_plans() || self.plan_apps().is_empty() || self.polling.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.me.clone();
        thread::spawn(move || loop {
            {
                let Some(me) = me.upgrade() else { return };
                let apps = me.plan_apps();
                if me.closed.load(Ordering::SeqCst) || !me.prefs().watches_plans() || apps.is_empty() {
                    me.polling.store(false, Ordering::SeqCst);
                    return;
                }
                apps.into_iter().for_each(|a| me.read_plan(a, false));
            }
            thread::sleep(POLL);
        });
    }

    /// Only after the person confirmed it.
    pub fn use_reset(&self) -> Result<Value, String> {
        let credit = lock(&self.plans).get(&App::Codex).and_then(|r| r.plan.as_ref()?.credit.clone());
        let Some((id, _)) = credit else { return Ok(json!("No resets available")) };
        let said = usage::use_reset(&self.launch(App::Codex), &id, &Cancel::default())?;
        if let Some(r) = lock(&self.plans).get_mut(&App::Codex) {
            r.at = None;
        }
        self.read_plan(App::Codex, false);
        Ok(json!(said))
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.stop_all();
        self.mcp.close();
    }
}

pub fn plan_name(app: App) -> &'static str {
    if app == App::Claude {
        "Claude"
    } else {
        "ChatGPT"
    }
}

pub fn effort_title(level: &str) -> String {
    match level {
        "xhigh" => "Extra high".into(),
        other => {
            let mut c = other.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}
