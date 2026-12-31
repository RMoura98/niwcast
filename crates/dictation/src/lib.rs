//! Dictation for Niwcast: speech to text into the program in use, on the PC itself. See README.md.
//!
//! Parts are ported from Tinycast (https://github.com/abue-ammar/tinycast), Copyright (C) 2026 Abue Ammar,
//! AGPL-3.0. Each ported file names its source.
mod audio;
mod chunks;
#[cfg(any(windows, test))]
mod cues;
mod ducker;
mod hold;
mod models;
mod recorder;
mod session;
mod settings;
mod speech;
mod text;
#[cfg(windows)]
mod win;
#[cfg(not(windows))]
#[path = "stub.rs"]
mod win;
mod wire;

use audio::BARS;
use hold::{Hold, HoldKey};
use models::{Model, Progress, MODELS};
use niwcast_feature::*;
use niwcast_notes_snippets::text::{Insert, Target, TextBridge};
use session::{Ask, Cue, Outside, Phase};
use settings::{Mode, Settings};
use speech::Speech;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{channel, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread,
    time::{Duration, Instant},
};

const PANEL: &str = "panel";
/// The capsule is 144 x 44. The rest is room for its shadow.
const PANEL_SIZE: (f64, f64) = (176.0, 76.0);
const HELPER: &str = if cfg!(windows) { "niwcast-dictation-helper.exe" } else { "niwcast-dictation-helper" };

pub fn create(host: HostRef) -> Result<Box<dyn Feature>> {
    let program = std::env::current_exe().map_err(|e| format!("Niwcast can't find its own folder: {e}."))?;
    let test_file = std::env::var_os("NIWCAST_DICTATION_TEST_WAV").map(PathBuf::from);
    Ok(Box::new(Dictation::new(host, program.with_file_name(HELPER), test_file)))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Dictation {
    app: Arc<App>,
    asks: Sender<Ask>,
    /// Goes up when the watched key changes, which ends the old watcher.
    watcher: Arc<AtomicU64>,
    watched: Mutex<Option<u16>>,
    was_enabled: Mutex<bool>,
}

/// What the session thread and the interface share.
struct App {
    host: HostRef,
    speech: Speech,
    models: PathBuf,
    volume: Sender<ducker::Ask>,
    text: TextBridge,
    phase: Mutex<Phase>,
    keys: Mutex<Option<win::Keys>>,
    /// Set once, right after the session starts.
    asks: Mutex<Option<Sender<Ask>>>,
    download: Mutex<Option<(&'static Model, Arc<Progress>)>>,
}

impl Dictation {
    fn new(host: HostRef, helper: PathBuf, test_file: Option<PathBuf>) -> Self {
        let data = host.data_dir();
        let models = data.join("models");
        let app = Arc::new(App {
            speech: Speech::new(helper, models.clone()),
            volume: ducker::start(data.join("volume.json"), Duration::from_millis(30), win::Speakers::new),
            models,
            host,
            text: TextBridge::new(),
            phase: Mutex::new(Phase::Idle),
            keys: Mutex::new(None),
            asks: Mutex::new(None),
            download: Mutex::new(None),
        });
        let asks = session::start(app.clone(), move || recorder::Recorder::new(test_file));
        *lock(&app.asks) = Some(asks.clone());
        let settings = app.settings();
        let this = Self {
            app,
            asks,
            watcher: Arc::default(),
            watched: Mutex::new(None),
            was_enabled: Mutex::new(settings.enabled),
        };
        this.watch_hold_key(&settings);
        this
    }

    fn ask(&self, ask: Ask) -> Result {
        self.asks.send(ask).map_err(|_| "Dictation has stopped. Restart Niwcast.".into())
    }

    /// Why dictation can't start yet, if so.
    fn obstacle(&self, settings: &Settings) -> Option<&'static str> {
        if !settings.enabled {
            Some("Turn on Dictation first.")
        } else if !settings.model().installed(&self.app.models) {
            Some("Download the dictation model first.")
        } else {
            None
        }
    }

    fn toggle(&self) -> Result {
        let held = win::held_keys();
        let hold = !held.is_empty() && self.app.settings().mode == Mode::PushToTalk && *lock(&self.app.phase) == Phase::Idle;
        self.ask(Ask::Press { reply: None })?;
        if hold {
            let asks = self.asks.clone();
            thread::spawn(move || {
                while held.iter().all(|k| win::is_down(*k)) {
                    thread::sleep(win::POLL);
                }
                let _ = asks.send(Ask::Release);
            });
        }
        Ok(())
    }

    fn watch_hold_key(&self, settings: &Settings) {
        let key = settings.hold_key().and_then(win::hold_key);
        let mut watched = lock(&self.watched);
        if *watched == key {
            return;
        }
        *watched = key;
        let turn = self.watcher.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(key) = key else { return };
        let (current, asks, app) = (self.watcher.clone(), self.asks.clone(), self.app.clone());
        thread::spawn(move || {
            let (mut state, started, mut ours) = (HoldKey::default(), Instant::now(), false);
            while current.load(Ordering::SeqCst) == turn {
                let ask = match state.update(started.elapsed(), win::is_down(key), || win::others_down(key)) {
                    Some(Hold::Start) if *lock(&app.phase) == Phase::Idle => {
                        ours = true;
                        Some(Ask::Press { reply: None })
                    }
                    Some(Hold::Finish) if std::mem::take(&mut ours) => Some(Ask::Release),
                    Some(Hold::Cancel) if std::mem::take(&mut ours) => Some(Ask::Cancel),
                    _ => None,
                };
                if ask.is_some_and(|ask| asks.send(ask).is_err()) {
                    return;
                }
                thread::sleep(win::POLL);
            }
        });
    }

    fn save(&self, change: impl FnOnce(&mut Value)) -> Result {
        let mut settings = self.app.host.settings();
        change(&mut settings);
        self.app.host.save_settings(settings)
    }

    fn remove(&self, model: &'static Model) -> Result {
        if *lock(&self.app.phase) != Phase::Idle {
            return Err(session::BUSY.into());
        }
        if self.app.speech.loaded() == Some(model.id) {
            self.app.speech.release();
        }
        models::remove(model, &self.app.models)?;
        self.app.models_changed();
        Ok(())
    }
}

impl App {
    fn models_json(&self) -> Value {
        let settings = self.settings();
        let download = lock(&self.download).clone();
        let list: Vec<Value> = MODELS
            .iter()
            .map(|m| {
                let progress = download.as_ref().filter(|(d, _)| d.id == m.id).map(|(_, p)| {
                    json!({
                        "received": p.received.load(Ordering::Relaxed),
                        "unpacking": p.unpacking.load(Ordering::Relaxed),
                    })
                });
                json!({
                    "id": m.id,
                    "name": m.name(),
                    "summary": m.summary,
                    "languages": m.languages,
                    "downloadBytes": m.download_bytes,
                    "installedBytes": m.installed_bytes,
                    "licence": m.licence,
                    "credit": m.credit,
                    "installed": m.installed(&self.models),
                    "chosen": settings.model().id == m.id,
                    "progress": progress,
                })
            })
            .collect();
        json!({ "enabled": settings.enabled, "models": list })
    }

    fn models_changed(&self) {
        self.host.emit("models", self.models_json());
    }

    fn start_download(self: &Arc<Self>, model: &'static Model, url: String) -> Result {
        if model.installed(&self.models) {
            return Ok(());
        }
        let progress = {
            let mut download = lock(&self.download);
            if download.is_some() {
                return Err("Wait for the current download to finish.".into());
            }
            let progress = Arc::new(Progress::default());
            *download = Some((model, progress.clone()));
            progress
        };
        let (app, done) = (self.clone(), channel::<()>());
        let (finished, running) = done;
        thread::spawn(move || {
            let result = models::install(model, &app.models, &url, &progress);
            drop(finished);
            let mut download = lock(&app.download);
            let ours = download.as_ref().is_some_and(|(_, p)| Arc::ptr_eq(p, &progress));
            if ours {
                *download = None;
            }
            drop(download);
            if ours {
                match result {
                    Ok(()) => app.host.toast(&format!("{} is ready for dictation.", model.name())),
                    Err(e) => app.host.toast(&e),
                }
            }
            app.models_changed();
        });
        let app = self.clone();
        thread::spawn(move || {
            while running.recv_timeout(Duration::from_millis(200)) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                app.models_changed();
            }
        });
        self.models_changed();
        Ok(())
    }

    /// The download's thread cleans up when it notices.
    fn cancel_download(&self) {
        if let Some((_, progress)) = lock(&self.download).take() {
            progress.cancel.store(true, Ordering::Relaxed);
        }
        self.models_changed();
    }
}

impl Outside for App {
    type Target = Target;

    fn settings(&self) -> Settings {
        Settings::read(&self.host.settings())
    }
    fn target(&self) -> Option<Target> {
        self.text.target().or_else(|| self.text.target_from(self.host.target_window()))
    }
    fn context(&self, target: &Target) -> Option<text::Context> {
        self.text.caret_context(target).map(|(before, after)| text::Context::new(&before, &after))
    }
    fn insert(&self, target: &Target, text: &str) -> Result {
        Ok(self.text.insert(target, &Insert::new(text))?)
    }
    fn copy(&self, text: &str) -> Result {
        self.host.copy_text(text)
    }
    fn recognise(&self, samples: &[f32], settings: &Settings) -> Result<String> {
        let started = Instant::now();
        let result = self.speech.transcribe(samples, settings.model(), settings.language());
        let (heard, took) = (samples.len() as f32 / wire::SAMPLE_RATE as f32, started.elapsed().as_secs_f32());
        let outcome = if result.is_ok() { "done" } else { "failed" };
        self.host.log(&format!("{} {outcome}: {heard:.1} s of audio in {took:.1} s", settings.model().id));
        result
    }
    fn abort(&self) {
        self.speech.release();
    }
    fn housekeep(&self, settings: &Settings) -> bool {
        self.speech.release_if_idle(settings.idle_release())
    }
    fn lower_volume(&self) {
        let _ = self.volume.send(ducker::Ask::Lower);
    }
    fn restore_volume(&self, at_once: bool) {
        let _ = self.volume.send(if at_once { ducker::Ask::RestoreNow(None) } else { ducker::Ask::Restore });
    }
    fn cue(&self, cue: Cue) {
        win::play(cue);
    }

    fn phase(&self, phase: Phase) {
        *lock(&self.phase) = phase;
        // Enter goes back to the program as soon as recording ends. Esc still cancels until there is text.
        let mut keys = lock(&self.keys);
        *keys = None;
        if let (true, Some(asks)) = (phase != Phase::Idle, lock(&self.asks).clone()) {
            *keys = Some(win::Keys::take(phase == Phase::Listening, move |enter| {
                let _ = asks.send(if enter { Ask::Press { reply: None } } else { Ask::Cancel });
            }));
        }
        drop(keys);
        match phase {
            Phase::Idle => self.host.close_window(PANEL),
            Phase::Transcribing => self.host.emit("phase", json!(phase_name(phase))),
            Phase::Listening => {
                let window = Window {
                    name: PANEL.into(),
                    page: "panel.html".into(),
                    title: "Dictation".into(),
                    width: PANEL_SIZE.0,
                    height: PANEL_SIZE.1,
                    position: win::panel_position(self.host.target_window(), PANEL_SIZE.0, PANEL_SIZE.1),
                    resizable: false,
                    always_on_top: true,
                    focus: false,
                    transparent: true,
                    decorations: false,
                    ..Default::default()
                };
                if let Err(e) = self.host.open_window(window) {
                    self.host.log(&format!("the dictation panel did not open: {e}"));
                }
            }
        }
    }
    fn levels(&self, levels: [f32; BARS]) {
        self.host.emit("levels", json!(levels));
    }
    fn message(&self, message: &str) {
        self.host.toast(message);
    }
}

fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Idle => "idle",
        Phase::Listening => "listening",
        Phase::Transcribing => "transcribing",
    }
}

fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1_000_000))
}

impl Feature for Dictation {
    fn id(&self) -> &'static str {
        "dictation"
    }

    fn commands(&self) -> Vec<Command> {
        vec![
            Command::new("dictate", "Start Dictation", "mic").keywords(["dictate", "speech", "voice", "transcribe"]),
            Command::new("models", "Dictation Models", "mic").keywords(["speech", "voice", "download", "parakeet", "qwen"]),
        ]
    }

    fn run(&self, id: &str, action: &str, _query: &str) -> Result<Outcome> {
        match id {
            "models" => Ok(Outcome::View("models".into())),
            "dictate" => {
                if let Some(reason) = self.obstacle(&self.app.settings()) {
                    // From a shortcut the panel is closed, so say it there too.
                    self.app.host.toast(reason);
                    self.app.host.show_view("models");
                    return Ok(Outcome::View("models".into()));
                }
                self.toggle()?;
                Ok(Outcome::Close)
            }
            _ => {
                // A row of the plain list, for when the custom view can't load.
                let model = models::model(id)?;
                match action {
                    "remove" => self.remove(model)?,
                    "cancel" => self.app.cancel_download(),
                    _ if model.installed(&self.app.models) => self.save(|s| choose(s, model))?,
                    _ => self.app.start_download(model, model.url())?,
                }
                Ok(Outcome::Refresh)
            }
        }
    }

    fn rows(&self, view: &str, query: &str) -> Result<Vec<Row>> {
        if view != "models" {
            return Ok(vec![]);
        }
        let (chosen, query) = (self.app.settings().model().id, query.to_lowercase());
        let loading = lock(&self.app.download).as_ref().map(|(m, _)| m.id);
        Ok(MODELS
            .iter()
            .filter(|m| m.name().to_lowercase().contains(&query))
            .map(|m| {
                let installed = m.installed(&self.app.models);
                let (accessory, actions) = if loading == Some(m.id) {
                    ("Downloading".into(), vec![Action::new("cancel", "Cancel Download", "")])
                } else if installed {
                    let state = if m.id == chosen { "In use" } else { "Installed" };
                    let remove = Action::new("remove", "Remove Model", "Ctrl+Shift+X");
                    (state.into(), vec![Action::new("choose", "Use This Model", ""), remove])
                } else {
                    (megabytes(m.download_bytes), vec![Action::new("download", "Download Model", "")])
                };
                Row {
                    id: m.id.into(),
                    title: m.name(),
                    subtitle: format!("{}. {}", lang::tr(m.languages), lang::tr(m.summary)),
                    accessory,
                    symbol: "mic".into(),
                    actions,
                    ..Row::default()
                }
            })
            .collect())
    }

    fn call(&self, method: &str, args: Value) -> Result<Value> {
        let model = || models::model(args["id"].as_str().unwrap_or_default());
        match method {
            "state" => Ok(json!(phase_name(*lock(&self.app.phase)))),
            "models" => Ok(self.app.models_json()),
            // For the settings page's warning. It only looks at Windows' privacy switches.
            "microphoneBlocked" => Ok(json!(win::is_blocked())),
            "download" => {
                let model = model()?;
                self.app.start_download(model, model.url()).map(|()| Value::Null)
            }
            "cancelDownload" => {
                self.app.cancel_download();
                Ok(Value::Null)
            }
            "remove" => self.remove(model()?).map(|()| Value::Null),
            "choose" => {
                let model = model()?;
                self.save(|s| choose(s, model))?;
                self.app.models_changed();
                Ok(Value::Null)
            }
            "setEnabled" => {
                let on = args["on"].as_bool().ok_or("Say whether dictation should be on.")?;
                self.save(|s| s["enabled"] = json!(on))?;
                self.app.models_changed();
                Ok(Value::Null)
            }
            "finish" if *lock(&self.app.phase) == Phase::Listening => {
                self.ask(Ask::Press { reply: None }).map(|()| Value::Null)
            }
            "finish" => Ok(Value::Null),
            "cancel" => self.ask(Ask::Cancel).map(|()| Value::Null),
            // For other areas, such as a microphone button in AI chat: the text comes back as the answer.
            "listen" => {
                if let Some(reason) = self.obstacle(&self.app.settings()) {
                    return Err(reason.into());
                }
                let (reply, answer) = channel();
                self.ask(Ask::Press { reply: Some(reply) })?;
                answer.recv().map_err(|_| session::CANCELLED.to_string())?.map(|text| json!(text))
            }
            _ => Err(format!("Unknown call {method}.")),
        }
    }

    fn default_settings(&self) -> Value {
        settings::defaults()
    }

    fn settings_schema(&self) -> Vec<Field> {
        let settings = self.app.settings();
        // As in Tinycast, the microphones are not even listed while dictation is off.
        let microphones = if settings.enabled { win::microphones() } else { vec![] };
        settings::schema(&settings, microphones)
    }

    fn settings_changed(&self, value: &Value) {
        let settings = Settings::read(value);
        let was_enabled = std::mem::replace(&mut *lock(&self.was_enabled), settings.enabled);
        if was_enabled && !settings.enabled {
            let _ = self.asks.send(Ask::Off);
        }
        self.watch_hold_key(&settings);
    }

    fn stop(&self) {
        self.watcher.fetch_add(1, Ordering::SeqCst);
        self.app.cancel_download();
        let (done, wait) = channel();
        if self.asks.send(Ask::Quit(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_millis(400));
        }
        let (done, wait) = channel();
        if self.app.volume.send(ducker::Ask::RestoreNow(Some(done))).is_ok() {
            let _ = wait.recv_timeout(Duration::from_millis(300));
        }
        self.app.speech.release();
    }
}

fn choose(settings: &mut Value, model: &Model) {
    settings["engine"] = json!(model.engine);
    settings["model"] = json!(model.id);
}

#[cfg(test)]
mod tests;
