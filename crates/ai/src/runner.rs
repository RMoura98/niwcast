//! Runs one quick action at a time, from the selection to the replaced text.
//! Ported from Tinycast (AGPL-3.0): Features/QuickActions/Service/QuickActionRunner.swift, Features/QuickActions/UI/QuickActionCoordinator.swift
use crate::{
    config::Selection,
    engine::Engine,
    quick::{self, Action, Text},
    types::*,
};
use niwcast_feature::Window;
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

struct Run {
    number: u64,
    action: Action,
    window: isize,
    original: String,
    answer: String,
    error: Option<String>,
    language: String,
    busy: bool,
    cancel: Cancel,
}

#[derive(Default)]
struct State {
    count: u64,
    run: Option<Run>,
}

pub struct Runner {
    me: Weak<Runner>,
    engine: Arc<Engine>,
    text: Box<dyn Text>,
    state: Mutex<State>,
}

impl Runner {
    pub fn new(engine: Arc<Engine>, text: Box<dyn Text>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self { me: me.clone(), engine, text, state: Default::default() })
    }

    pub fn actions(&self) -> Vec<Action> {
        let prefs = self.engine.prefs();
        if !(prefs.enabled && prefs.quick_enabled) {
            return vec![];
        }
        quick::actions(&lock(&self.engine.config).now, &prefs.target_language)
    }

    /// Returns at once; the rest happens on a thread. A run still going is stopped first.
    pub fn start(&self, id: &str) -> Result<(), String> {
        let action = self.actions().into_iter().find(|a| a.id == id).ok_or("Quick Actions are off. Turn them on in Settings.")?;
        // Read before the panel closes, while it still knows what was active.
        let window = self.engine.host.target_window();
        self.stop();
        self.engine.host.close_window("result");
        self.engine.host.hide_panel();
        let number = {
            let mut s = lock(&self.state);
            s.count += 1;
            s.count
        };
        let me = self.me.upgrade().ok_or("Niwcast is closing.")?;
        thread::spawn(move || {
            let host = &me.engine.host;
            let original = match me.text.read(window).and_then(quick::accepted) {
                Ok(t) => t,
                Err(e) => return host.toast(&e),
            };
            let run = Run {
                number,
                window,
                original,
                answer: String::new(),
                error: None,
                language: me.engine.prefs().target_language,
                busy: false,
                cancel: Cancel::default(),
                action,
            };
            let (title, preview) = (run.action.title.clone(), run.action.preview);
            {
                let mut s = lock(&me.state);
                if s.count != number {
                    return;
                }
                s.run = Some(run);
            }
            if preview {
                let shown = host.open_window(Window {
                    name: "result".into(),
                    page: "result.html".into(),
                    title: title.clone(),
                    width: 560.0,
                    height: 380.0,
                    always_on_top: true,
                    ..Default::default()
                });
                if let Err(e) = shown {
                    lock(&me.state).run = None;
                    return host.toast(&e);
                }
            } else {
                host.toast(&progress(&title));
            }
            me.ask(number);
        });
        Ok(())
    }

    fn ask(&self, number: u64) {
        let prefs = self.engine.prefs();
        let (action, original, cancel) = {
            let mut s = lock(&self.state);
            let Some(run) = s.run.as_mut().filter(|r| r.number == number) else { return };
            run.answer.clear();
            run.error = None;
            run.busy = true;
            run.cancel = Cancel::default();
            (run.action.clone(), run.original.clone(), run.cancel.clone())
        };
        self.changed();
        let quick_model = Selection::parse(&prefs.quick_model, &prefs.quick_effort);
        let wanted = action.model.clone().or(quick_model);
        let mut drawn = Instant::now();
        let outcome = self.engine.resolve(wanted.as_ref()).ok_or("Choose a model first. AI Settings adds providers.".to_string()).and_then(|m| {
            // An effort chosen for quick actions holds for the model they fall back to as well.
            let m = Selection { effort: action.model.as_ref().and_then(|a| a.effort.clone()).or(non_empty(&prefs.quick_effort).map(Into::into)).or(m.effort.clone()), ..m };
            self.engine.once(&m, &quick::request(&action, &original), &cancel, &mut |e| {
                if let Event::Text(t) = e {
                    if let Some(run) = lock(&self.state).run.as_mut().filter(|r| r.number == number) {
                        run.answer += &t;
                    }
                    if action.preview && drawn.elapsed() > Duration::from_millis(60) {
                        drawn = Instant::now();
                        self.changed();
                    }
                }
            })
        });
        let answer = {
            let mut s = lock(&self.state);
            let Some(run) = s.run.as_mut().filter(|r| r.number == number && !r.cancel.is_cancelled()) else { return };
            run.busy = false;
            match outcome {
                Ok(()) if run.answer.trim().is_empty() => run.error = Some("The model returned nothing.".into()),
                Ok(()) => run.answer = quick::fitted(&run.original, &run.answer),
                Err(e) => run.error = Some(e),
            }
            if !action.preview {
                let run = s.run.take().unwrap();
                match run.error {
                    Some(e) => {
                        drop(s);
                        return self.engine.host.toast(&format!("{}: {e}", action.title));
                    }
                    None => Some(run),
                }
            } else {
                None
            }
        };
        match answer {
            Some(run) => self.put_back(run),
            None => self.changed(),
        }
    }

    /// Never loses the answer: where it can't be put back it is copied.
    fn put_back(&self, run: Run) {
        let host = &self.engine.host;
        let title = &run.action.title;
        match self.text.replace(run.window, &run.answer) {
            Ok(()) => host.toast(&format!("{title} applied")),
            Err(_) => match host.copy_text(&run.answer) {
                Ok(()) => host.toast(&format!("{title} couldn't replace the selection, so the result was copied instead")),
                Err(e) => host.toast(&e),
            },
        }
    }

    fn changed(&self) {
        self.engine.host.emit("quick", self.view());
    }

    pub fn view(&self) -> Value {
        let s = lock(&self.state);
        let Some(r) = &s.run else { return Value::Null };
        let done = !r.busy && r.error.is_none();
        json!({
            "id": r.action.id, "title": r.action.title, "progress": progress(&r.action.title), "busy": r.busy, "error": r.error,
            "text": r.answer, "markdown": r.action.markdown, "language": (r.action.id == "translate").then_some(&r.language),
            "diff": (r.action.diff && done).then(|| quick::diff(&r.original, &r.answer)), "same": done && r.answer == r.original,
        })
    }

    /// Puts the shown answer in place of the selection.
    pub fn replace(&self) -> Result<Value, String> {
        let run = {
            let mut s = lock(&self.state);
            s.run.take_if(|r| !r.busy && r.error.is_none()).ok_or("There is nothing to replace with yet.")?
        };
        self.engine.host.close_window("result");
        let me = self.me.upgrade().ok_or("Niwcast is closing.")?;
        thread::spawn(move || me.put_back(run));
        Ok(Value::Null)
    }

    pub fn copy(&self) -> Result<Value, String> {
        let text = lock(&self.state).run.as_ref().filter(|r| !r.answer.is_empty()).map(|r| r.answer.clone());
        self.engine.host.copy_text(&text.ok_or("There is nothing to copy yet.")?).map(|_| Value::Null)
    }

    pub fn retry(&self, language: Option<&str>) -> Result<Value, String> {
        let number = {
            let mut s = lock(&self.state);
            let run = s.run.as_mut().ok_or("That result is gone.")?;
            run.cancel.cancel();
            if let Some(l) = language {
                let all = quick::actions(&lock(&self.engine.config).now, l);
                run.action.instructions = all.into_iter().find(|a| a.id == run.action.id).ok_or("That action is gone.")?.instructions;
                run.language = l.into();
            }
            s.count += 1;
            let n = s.count;
            let run = s.run.as_mut().unwrap();
            run.number = n;
            // Said here, so the old answer can't be put back while the new one is on its way.
            run.busy = true;
            n
        };
        let me = self.me.upgrade().ok_or("Niwcast is closing.")?;
        thread::spawn(move || me.ask(number));
        Ok(Value::Null)
    }

    /// Stops and forgets the run, and with it the text that was read.
    pub fn stop(&self) {
        let mut s = lock(&self.state);
        s.count += 1;
        if let Some(r) = s.run.take() {
            r.cancel.cancel();
        }
    }
}

fn progress(title: &str) -> String {
    match title {
        "Fix Grammar" => "Fixing Grammar…".into(),
        "Rewrite" => "Rewriting…".into(),
        "Translate" => "Translating…".into(),
        "Summarize" => "Summarizing…".into(),
        t => format!("Running {t}…"),
    }
}
