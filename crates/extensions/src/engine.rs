//! One extension command in its own JavaScript engine, on its own thread.
//! The message flow follows Tinycast's `Features/Extensions/Service/Runtime/ExtensionRuntime.swift`
//! (AGPL-3.0, commit c5328552^), with QuickJS in place of JavaScriptCore.
//!
//! The engine has no file, network or process access. Whatever an extension does outside its own
//! memory goes through [`EngineHost`].

use crate::node::NodeError;
use rquickjs::{
    context::EvalOptions,
    function::Func,
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    CatchResultExt, Context, Ctx, Function, Module, Object, Runtime, Value as Js,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    time::{Duration, Instant},
};

const RUNTIME: &str = include_str!("runtime.generated.js");
/// An extension that needs more than this gets an out-of-memory error.
pub const MEMORY_LIMIT: usize = 256 << 20;
/// How long JavaScript may run without a pause before the command is stopped.
pub const BUSY_LIMIT: Duration = Duration::from_secs(10);
/// How long an action may go on after its view closed, such as a copy that hides the panel first.
const ACTION_GRACE: Duration = Duration::from_secs(30);
const DRAIN_GRACE: Duration = Duration::from_secs(2);
const SESSION: &str = "s";

/// Where the engine's output lands and what answers its calls. Methods run on the engine's thread.
pub trait EngineHost: Send + Sync {
    fn log(&self, level: &str, message: &str);
    fn render(&self, tree: String);
    fn failed(&self, message: String);
    fn depth(&self, depth: usize);
    /// Starts the work and returns; the answer goes through `settle`.
    fn invoke(&self, api: &str, method: &str, args: Vec<Value>, settle: Settle);
    /// Blocks until the answer is there.
    fn invoke_sync(&self, api: &str, method: &str, args: Vec<Value>) -> Result<Value, NodeError>;
    /// The command is over and its engine is gone. Called once, last.
    fn ended(&self);
}

pub struct Start {
    /// JSON for the runtime's `boot`.
    pub boot: String,
    pub code: String,
    pub file: String,
    pub dir: String,
    pub mode: &'static str,
    /// JSON with preferences, caches and launch properties.
    pub context: String,
}

enum Msg {
    Dispatch { handler: String, args: String },
    Pop,
    ToastAction(String),
    Settled { call: String, ok: bool, payload: String },
    Leave,
    Stop,
}

/// The answer to one asynchronous call. Dropping it unanswered rejects the call.
pub struct Settle {
    call: String,
    tx: Option<Sender<Msg>>,
}

impl Settle {
    pub fn done(mut self, result: Result<Value, String>) {
        self.send(result);
    }
    fn send(&mut self, result: Result<Value, String>) {
        let Some(tx) = self.tx.take() else { return };
        let (ok, payload) = match result {
            // The runtime reads an empty payload as `undefined`.
            Ok(Value::Null) => (true, String::new()),
            Ok(v) => (true, v.to_string()),
            Err(e) => (false, e),
        };
        let _ = tx.send(Msg::Settled { call: std::mem::take(&mut self.call), ok, payload });
    }
}

impl Drop for Settle {
    fn drop(&mut self) {
        self.send(Err("The call was cancelled.".into()));
    }
}

#[derive(Clone)]
pub struct Engine {
    tx: Sender<Msg>,
    cancel: Arc<AtomicBool>,
}

impl Engine {
    pub fn start(start: Start, host: Arc<dyn EngineHost>, cancel: Arc<AtomicBool>) -> Result<Engine, String> {
        let (tx, rx) = channel();
        let engine = Engine { tx: tx.clone(), cancel: cancel.clone() };
        std::thread::Builder::new()
            .name("extension".into())
            // React recurses once per nested element, and QuickJS uses the thread's own stack.
            .stack_size(16 << 20)
            .spawn(move || {
                let view = start.mode != "no-view";
                if let Err(e) = run(start, view, &host, &cancel, tx, rx) {
                    host.failed(e);
                }
                cancel.store(true, Ordering::Relaxed);
                host.ended();
            })
            .map_err(|e| format!("The extension could not start: {e}"))?;
        Ok(engine)
    }

    pub fn dispatch(&self, handler: &str, args: &Value) {
        let _ = self.tx.send(Msg::Dispatch { handler: handler.into(), args: args.to_string() });
    }
    pub fn pop(&self) {
        let _ = self.tx.send(Msg::Pop);
    }
    pub fn toast_action(&self, token: &str) {
        let _ = self.tx.send(Msg::ToastAction(token.into()));
    }
    /// The view closed: running actions may finish, then the engine ends.
    pub fn leave(&self) {
        let _ = self.tx.send(Msg::Leave);
    }
    /// Ends it now, also in the middle of a script.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        let _ = self.tx.send(Msg::Stop);
    }
}

struct Timer {
    due: Instant,
    every: Option<Duration>,
}

/// What the JavaScript callbacks and the loop share. All on one thread.
struct Shared {
    host: Arc<dyn EngineHost>,
    tx: Sender<Msg>,
    timers: RefCell<HashMap<String, Timer>>,
    pending: Cell<usize>,
    actions: Cell<usize>,
    finished: Cell<bool>,
    failed: Cell<bool>,
    deadline: Cell<Instant>,
    view: bool,
}

fn run(
    start: Start,
    view: bool,
    host: &Arc<dyn EngineHost>,
    cancel: &Arc<AtomicBool>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
) -> Result<(), String> {
    let problem = |e: rquickjs::Error| format!("The extension engine failed: {e}");
    let runtime = Runtime::new().map_err(problem)?;
    runtime.set_memory_limit(MEMORY_LIMIT);
    runtime.set_max_stack_size(8 << 20);
    runtime.set_loader(Imports, Imports);
    let context = Context::full(&runtime).map_err(problem)?;
    let shared = Rc::new(Shared {
        host: host.clone(),
        tx,
        timers: RefCell::default(),
        pending: Cell::new(0),
        actions: Cell::new(0),
        finished: Cell::new(false),
        failed: Cell::new(false),
        deadline: Cell::new(Instant::now() + BUSY_LIMIT),
        view,
    });
    let busy = Rc::new(Cell::new(false));
    {
        let (shared, cancel, busy) = (shared.clone(), cancel.clone(), busy.clone());
        runtime.set_interrupt_handler(Some(Box::new(move || {
            let late = Instant::now() > shared.deadline.get();
            busy.set(busy.get() || late);
            late || cancel.load(Ordering::Relaxed)
        })));
    }

    // Runs one entry point, then every promise job it left behind.
    let enter = |name: &str, args: &[&str]| -> Result<String, String> {
        shared.deadline.set(Instant::now() + BUSY_LIMIT);
        let answer = context.with(|ctx| call(&ctx, name, args));
        while !cancel.load(Ordering::Relaxed) && !busy.get() {
            match context.with(|ctx| ctx.drain_jobs().map_err(|e| e.to_string())) {
                Ok(()) => break,
                // The job is off the queue, so the rest still runs.
                Err(e) => host.log("error", &format!("A background task failed: {e}")),
            }
        }
        if busy.get() {
            return Err(format!(
                "The extension was stopped because it kept the processor busy for {} seconds.",
                BUSY_LIMIT.as_secs()
            ));
        }
        answer
    };

    context.with(|ctx| install(&ctx, &shared).catch(&ctx).map_err(|e| format!("The extension engine failed: {e}")))?;
    shared.deadline.set(Instant::now() + BUSY_LIMIT);
    context.with(|ctx| {
        let options = script("niwcast-runtime.js");
        ctx.eval_with_options::<(), _>(RUNTIME, options).catch(&ctx).map_err(|e| format!("The extension engine failed: {e}"))
    })?;
    enter("boot", &[&start.boot])?;
    enter("start", &[SESSION, &start.code, &start.file, &start.dir, start.mode, &start.context])?;
    drop(start);

    let mut leaving: Option<Instant> = None;
    let mut drained: Option<Instant> = None;
    loop {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        // A command without a view is over when its function returned or threw.
        if !view && leaving.is_none() && (shared.finished.get() || shared.failed.get()) {
            leaving = Some(Instant::now());
        }
        let now = Instant::now();
        if let Some(since) = leaving {
            if shared.actions.get() == 0 {
                let quiet = *drained.get_or_insert(now);
                if shared.pending.get() == 0 || now - quiet > DRAIN_GRACE {
                    break;
                }
            }
            if now - since > ACTION_GRACE {
                break;
            }
        }

        let due = shared.timers.borrow().iter().min_by_key(|(_, t)| t.due).map(|(id, t)| (id.clone(), t.due));
        if let Some((id, at)) = &due {
            if *at <= now {
                {
                    let mut timers = shared.timers.borrow_mut();
                    match timers.get_mut(id) {
                        Some(Timer { due, every: Some(every) }) => *due = now + *every,
                        _ => {
                            timers.remove(id);
                        }
                    }
                }
                enter("fireTimer", &[id])?;
                // Messages get their turn even when a timer is always due.
                match rx.try_recv() {
                    Ok(Msg::Stop) => break,
                    Ok(msg) => handle(msg, &shared, &mut leaving, &enter)?,
                    Err(_) => {}
                }
                continue;
            }
        }
        let mut wait = due.map_or(Duration::from_secs(60), |(_, at)| at - now);
        if leaving.is_some() {
            wait = wait.min(Duration::from_millis(100));
        }
        match rx.recv_timeout(wait) {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(msg) => handle(msg, &shared, &mut leaving, &enter)?,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    if !cancel.load(Ordering::Relaxed) {
        let _ = enter("stop", &[SESSION]);
    }
    Ok(())
}

fn handle(
    msg: Msg,
    shared: &Shared,
    leaving: &mut Option<Instant>,
    enter: &impl Fn(&str, &[&str]) -> Result<String, String>,
) -> Result<(), String> {
    match msg {
        Msg::Dispatch { handler, args } => {
            shared.actions.set(shared.actions.get() + 1);
            // The last argument asks for `finished` once the handler's promise settled.
            enter("dispatch", &[SESSION, &handler, &args, "1"])?;
        }
        Msg::Pop => {
            enter("popNavigation", &[SESSION])?;
        }
        Msg::ToastAction(token) => {
            enter("runToastAction", &[&token])?;
        }
        Msg::Settled { call, ok, payload } => {
            shared.pending.set(shared.pending.get().saturating_sub(1));
            // An empty string is how the runtime reads "false" here.
            enter("settle", &[&call, if ok { "1" } else { "" }, &payload])?;
        }
        Msg::Leave => {
            leaving.get_or_insert(Instant::now());
        }
        Msg::Stop => {}
    }
    Ok(())
}

fn script(name: &str) -> EvalOptions {
    let mut options = EvalOptions::default();
    options.global = true;
    options.strict = false;
    options.filename = Some(name.into());
    options
}

fn call(ctx: &Ctx, name: &str, args: &[&str]) -> Result<String, String> {
    let run = || -> rquickjs::Result<Option<String>> {
        let runtime: Object = ctx.globals().get("__niwcast")?;
        let function: Function = runtime.get(name)?;
        let mut list = rquickjs::function::Args::new(ctx.clone(), args.len());
        list.this(runtime)?;
        list.push_args(args.iter().copied())?;
        let value: Js = function.call_arg(list)?;
        Ok(value.as_string().and_then(|s| s.to_string().ok()))
    };
    run().catch(ctx).map(Option::unwrap_or_default).map_err(|e| format!("The extension stopped: {e}"))
}

/// What `import()` finds: the modules `require` knows by name, and nothing from the disk.
struct Imports;
impl Resolver for Imports {
    fn resolve<'js>(&mut self, _: &Ctx<'js>, _: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
        Ok(name.into())
    }
}
impl Loader for Imports {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, Declared>> {
        let source = call(ctx, "importSource", &[name]).unwrap_or_default();
        if source.is_empty() {
            return Err(rquickjs::Error::new_loading(name));
        }
        Module::declare(ctx.clone(), name, source)
    }
}

fn compile<'js>(ctx: Ctx<'js>, code: String, file: String) -> rquickjs::Result<Js<'js>> {
    // Global scope, so an extension never sees the runtime's own variables.
    let code = format!("(function (exports, require, module, __filename, __dirname) {{{code}\n}})");
    ctx.eval_with_options(code, script(&file.replace('\0', "")))
}

fn arguments(json: &str) -> Vec<Value> {
    serde_json::from_str(json).unwrap_or_default()
}

fn install(ctx: &Ctx, shared: &Rc<Shared>) -> rquickjs::Result<()> {
    let host = Object::new(ctx.clone())?;
    let s = shared.clone();
    host.set("log", Func::from(move |level: String, text: String| s.host.log(&level, &text)))?;
    let s = shared.clone();
    host.set("render", Func::from(move |_: String, tree: String| s.host.render(tree)))?;
    let s = shared.clone();
    host.set("failed", Func::from(move |_: String, message: String| {
        s.failed.set(true);
        s.host.failed(message);
    }))?;
    let s = shared.clone();
    host.set("navigationDepthChanged", Func::from(move |_: String, depth: String| s.host.depth(depth.parse().unwrap_or(1))))?;
    let s = shared.clone();
    host.set("finished", Func::from(move |_: String| {
        s.actions.set(s.actions.get().saturating_sub(1));
        if !s.view {
            s.finished.set(true);
        }
    }))?;
    host.set("fieldCommand", Func::from(|_: String, _: String| {}))?;
    let s = shared.clone();
    host.set("invoke", Func::from(move |call: String, api: String, method: String, args: String| {
        s.pending.set(s.pending.get() + 1);
        let settle = Settle { call, tx: Some(s.tx.clone()) };
        s.host.invoke(&api, &method, arguments(&args), settle);
    }))?;
    let s = shared.clone();
    host.set("invokeSync", Func::from(move |api: String, method: String, args: String| -> String {
        let began = Instant::now();
        let answer = match s.host.invoke_sync(&api, &method, arguments(&args)) {
            Ok(value) => serde_json::json!({ "ok": true, "value": value }),
            Err(e) => serde_json::json!({ "ok": false, "error": e.message, "code": e.code }),
        };
        // Waiting for a disk, a program or the person is not JavaScript being busy.
        s.deadline.set(s.deadline.get() + began.elapsed());
        answer.to_string()
    }))?;
    let s = shared.clone();
    host.set("startTimer", Func::from(move |id: String, ms: f64, repeats: bool| {
        let ms = if ms.is_finite() { ms.clamp(0.0, 1e12) } else { 0.0 };
        let every = repeats.then(|| Duration::from_secs_f64(ms.max(4.0) / 1000.0));
        s.timers.borrow_mut().insert(id, Timer { due: Instant::now() + Duration::from_secs_f64(ms / 1000.0), every });
    }))?;
    let s = shared.clone();
    host.set("clearTimer", Func::from(move |id: String| {
        s.timers.borrow_mut().remove(&id);
    }))?;
    ctx.globals().set("__niwcastHost", host)?;
    ctx.globals().set("__niwcastCompile", Func::from(compile))
}
