//! One dictation from key press to inserted text. Everything runs in order on one thread; only
//! speech recognition runs beside it, so Esc works while the model is busy.
// Ported from Tinycast: Tinycast/Features/Dictation/Service/DictationCoordinator.swift
use crate::{
    audio::{has_sound, BARS},
    chunks,
    settings::Settings,
    text::{self, Context},
};
use niwcast_feature::{lang, tr, Result};
use std::{
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

const LIVE_EVERY: Duration = Duration::from_secs(2);
/// A Bluetooth headset's sound resumes up to a quarter second after its microphone delivers.
const BLUETOOTH_SETTLE: Duration = Duration::from_millis(500);
/// A tenth of a second. Anything shorter was a slip of the finger.
const SHORTEST: usize = 1_600;
const NO_SPEECH: &str = "No speech was recorded.";
pub const CANCELLED: &str = "Dictation was cancelled.";
pub const BUSY: &str = "Wait for the current dictation to finish.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Listening,
    Transcribing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cue {
    Start,
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MicEvent {
    First,
    Levels([f32; BARS]),
    /// The five minutes are up, or the microphone was unplugged.
    Ended,
}

pub type OnMic = Arc<dyn Fn(MicEvent) + Send + Sync>;

pub trait Microphone {
    /// Returns once sound is on its way. `id` is empty for the default microphone.
    fn start(&mut self, id: &str, on_event: OnMic) -> Result;
    /// Closes the microphone and hands over the recording.
    fn stop(&mut self) -> Vec<f32>;
    fn snapshot(&self) -> Vec<f32>;
    fn is_bluetooth(&self) -> bool;
}

/// Everything else a dictation touches.
pub trait Outside: Send + Sync + 'static {
    type Target: Clone + Send;
    fn settings(&self) -> Settings;
    fn target(&self) -> Option<Self::Target>;
    fn context(&self, target: &Self::Target) -> Option<Context>;
    fn insert(&self, target: &Self::Target, text: &str) -> Result;
    fn copy(&self, text: &str) -> Result;
    /// Blocks. An empty text means that no words were heard.
    fn recognise(&self, samples: &[f32], settings: &Settings) -> Result<String>;
    /// Makes a running `recognise` fail.
    fn abort(&self);
    /// Frees the model if it has been idle long enough. True while one is still loaded.
    fn housekeep(&self, settings: &Settings) -> bool;
    fn lower_volume(&self);
    fn restore_volume(&self, at_once: bool);
    fn cue(&self, cue: Cue);
    /// Shows, changes or hides the panel, and takes Enter and Esc while they mean something.
    fn phase(&self, phase: Phase);
    fn levels(&self, levels: [f32; BARS]);
    fn message(&self, message: &str);
}

pub enum Ask {
    /// Starts, or finishes what is running. With `reply` the text goes there and nowhere else.
    Press { reply: Option<Sender<Result<String>>> },
    /// The held shortcut was let go.
    Release,
    Cancel,
    /// Dictation was switched off.
    Off,
    Quit(Sender<()>),
    Mic(u64, MicEvent),
    Cue(u64),
    Heard { token: u64, piece: Piece, result: Result<String> },
}

#[derive(Clone, Copy)]
pub enum Piece {
    /// Live text up to this sample.
    Live(usize),
    Last,
}

pub struct Session<O: Outside, M> {
    outside: Arc<O>,
    mic: M,
    sender: Sender<Ask>,
    phase: Phase,
    /// Goes up with every session, so late events of an old one are recognised.
    token: u64,
    settings: Settings,
    target: Option<O::Target>,
    reply: Option<Sender<Result<String>>>,
    recording: Vec<f32>,
    /// How much of the recording is already text.
    done: usize,
    live_text: String,
    live_lost: bool,
    recognising: bool,
}

pub fn start<O: Outside, M: Microphone>(
    outside: Arc<O>,
    microphone: impl FnOnce() -> M + Send + 'static,
) -> Sender<Ask> {
    let (sender, asks) = channel();
    let own = sender.clone();
    thread::spawn(move || {
        let settings = outside.settings();
        let mut session = Session {
            outside,
            mic: microphone(),
            sender: own,
            phase: Phase::Idle,
            token: 0,
            settings,
            target: None,
            reply: None,
            recording: vec![],
            done: 0,
            live_text: String::new(),
            live_lost: false,
            recognising: false,
        };
        session.run(&asks);
    });
    sender
}

impl<O: Outside, M: Microphone> Session<O, M> {
    fn run(&mut self, asks: &Receiver<Ask>) {
        let mut live_due = Instant::now() + LIVE_EVERY;
        let mut loaded = false;
        loop {
            let live = self.phase == Phase::Listening && self.is_live();
            let next = if live {
                asks.recv_timeout(live_due.saturating_duration_since(Instant::now()))
            } else if loaded && self.phase == Phase::Idle {
                asks.recv_timeout(Duration::from_secs(5))
            } else {
                asks.recv().map_err(|_| RecvTimeoutError::Disconnected)
            };
            match next {
                Ok(Ask::Quit(done)) => {
                    self.cancel();
                    let _ = done.send(());
                    return;
                }
                Ok(ask) => {
                    let was = self.phase;
                    self.handle(ask);
                    if was != self.phase {
                        live_due = Instant::now() + LIVE_EVERY;
                        loaded = true;
                    }
                }
                Err(RecvTimeoutError::Timeout) if live => {
                    self.live_piece();
                    live_due = Instant::now() + LIVE_EVERY;
                }
                Err(RecvTimeoutError::Timeout) => loaded = self.outside.housekeep(&self.outside.settings()),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle(&mut self, ask: Ask) {
        match ask {
            Ask::Press { reply } => match self.phase {
                Phase::Idle => self.begin(reply),
                Phase::Listening if reply.is_none() => self.finish(),
                _ => {
                    if let Some(reply) = reply {
                        let _ = reply.send(Err(BUSY.into()));
                    }
                }
            },
            Ask::Release => self.finish(),
            Ask::Cancel => self.cancel(),
            Ask::Off => {
                self.cancel();
                self.outside.abort();
            }
            Ask::Mic(token, event) if token == self.token && self.phase == Phase::Listening => match event {
                MicEvent::First => self.first_sound(),
                MicEvent::Levels(levels) => self.outside.levels(levels),
                MicEvent::Ended => self.finish(),
            },
            Ask::Cue(token) if token == self.token && self.phase == Phase::Listening => {
                self.outside.cue(Cue::Start);
                self.outside.lower_volume();
            }
            Ask::Heard { token, piece, result } if token == self.token => {
                self.recognising = false;
                match piece {
                    Piece::Live(end) => self.live_heard(end, result),
                    Piece::Last => self.last_heard(result),
                }
            }
            Ask::Mic(..) | Ask::Cue(_) | Ask::Heard { .. } | Ask::Quit(_) => {}
        }
    }

    fn begin(&mut self, reply: Option<Sender<Result<String>>>) {
        self.token += 1;
        self.settings = self.outside.settings();
        self.target = self.outside.target();
        self.reply = reply;
        let (sender, token) = (self.sender.clone(), self.token);
        let on_event: OnMic = Arc::new(move |event| {
            let _ = sender.send(Ask::Mic(token, event));
        });
        if let Err(e) = self.mic.start(&self.settings.microphone, on_event) {
            return self.fail(&e);
        }
        self.phase = Phase::Listening;
        self.outside.phase(Phase::Listening);
        if !self.settings.play_sounds {
            self.outside.lower_volume();
        }
    }

    /// The start sound waits for the microphone, so nobody speaks before it listens.
    fn first_sound(&mut self) {
        if !self.settings.play_sounds {
            return;
        }
        let (sender, token) = (self.sender.clone(), self.token);
        let wait = if self.mic.is_bluetooth() { BLUETOOTH_SETTLE } else { Duration::ZERO };
        thread::spawn(move || {
            thread::sleep(wait);
            let _ = sender.send(Ask::Cue(token));
        });
    }

    fn finish(&mut self) {
        if self.phase != Phase::Listening {
            return;
        }
        self.recording = self.mic.stop();
        self.phase = Phase::Transcribing;
        self.outside.phase(Phase::Transcribing);
        self.outside.restore_volume(self.settings.play_sounds);
        if self.settings.play_sounds {
            self.outside.cue(Cue::Stop);
        }
        // A live piece that is still running lands first, then the rest follows it.
        if !self.recognising {
            self.last_piece();
        }
    }

    fn recognise(&mut self, samples: Vec<f32>, piece: Piece) {
        self.recognising = true;
        let (outside, sender) = (self.outside.clone(), self.sender.clone());
        let (settings, token) = (self.settings.clone(), self.token);
        thread::spawn(move || {
            let result = outside.recognise(&samples, &settings);
            let _ = sender.send(Ask::Heard { token, piece, result });
        });
    }

    fn last_piece(&mut self) {
        let rest = self.recording.get(self.done..).unwrap_or_default().to_vec();
        self.recording = vec![];
        if rest.len() < SHORTEST || !has_sound(&rest) {
            return self.deliver(String::new());
        }
        self.recognise(rest, Piece::Last);
    }

    fn last_heard(&mut self, result: Result<String>) {
        match result {
            Ok(transcript) => {
                let text = self.fit(&transcript);
                self.deliver(text);
            }
            Err(e) if self.live_text.is_empty() => self.fail(&e),
            Err(e) => {
                self.outside.message(&e);
                self.deliver(String::new());
            }
        }
    }

    fn fit(&self, transcript: &str) -> String {
        let context = match &self.target {
            _ if self.reply.is_some() => None,
            Some(target) if self.settings.destination.pastes() => self.outside.context(target),
            _ => None,
        };
        // Without a view of the text around the caret, what was already inserted is the next best thing.
        let context = context.or_else(|| (!self.live_text.is_empty()).then(|| Context::new(&self.live_text, "")));
        text::format(transcript, context.as_ref(), self.settings.adapt_capitalization)
    }

    /// The end of a session that went well. `text` is what live insertion has not inserted yet.
    fn deliver(&mut self, text: String) {
        let all = format!("{}{text}", self.live_text);
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(if all.is_empty() { Err(NO_SPEECH.into()) } else { Ok(all) });
            return self.reset();
        }
        if all.is_empty() {
            return self.fail(NO_SPEECH);
        }
        self.outside.phase(Phase::Idle); // Hides the panel and gives Esc back before text goes in.
        let destination = self.settings.destination;
        let mut problem = None;
        if destination.pastes() {
            let inserted = match &self.target {
                _ if text.is_empty() => Ok(()),
                Some(target) => self.outside.insert(target, &text),
                None => Err("There is no program to paste into.".into()),
            };
            problem = inserted.err().or_else(|| self.live_lost.then(|| "Some text couldn't be pasted.".into()));
        }
        if destination.copies() || problem.is_some() {
            // Tinycast drops the text when a paste fails. Here it is kept, so nobody has to say it again.
            match (self.outside.copy(&all), problem) {
                (Ok(()), Some(p)) => self.outside.message(&format!("{} {}", lang::tr(&p), tr!("Your dictation is on the clipboard."))),
                (Err(e), _) => self.outside.message(&e),
                (Ok(()), None) => {}
            }
        }
        self.reset();
    }

    fn is_live(&self) -> bool {
        self.settings.live_insertion && self.settings.destination.pastes() && self.reply.is_none() && self.target.is_some()
    }

    fn live_piece(&mut self) {
        if self.recognising {
            return;
        }
        let samples = self.mic.snapshot();
        let fresh = samples.len().saturating_sub(self.done);
        if fresh < chunks::MIN_LIVE || (fresh < chunks::MAX_LIVE && !chunks::ends_in_pause(&samples, self.done)) {
            return;
        }
        let end = chunks::live_cut(&samples, self.done);
        let piece = &samples[chunks::live_overlap_start(&samples, self.done)..end];
        if end > self.done && has_sound(piece) {
            self.recognise(piece.to_vec(), Piece::Live(end));
        }
    }

    fn live_heard(&mut self, end: usize, result: Result<String>) {
        // If it failed, `done` stays, so the last piece covers this audio too.
        if let Ok(transcript) = result {
            self.done = end;
            let text = text::strip_echo(&self.fit(&transcript), &self.live_text);
            if let (false, Some(target)) = (text.is_empty(), &self.target) {
                self.live_lost |= self.outside.insert(target, &text).is_err();
                self.live_text += &text;
            }
        }
        if self.phase == Phase::Transcribing {
            self.last_piece();
        }
    }

    fn cancel(&mut self) {
        if self.phase == Phase::Idle {
            return;
        }
        if self.phase == Phase::Listening {
            drop(self.mic.stop());
        }
        if self.recognising {
            self.outside.abort();
        }
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Err(CANCELLED.into()));
        }
        self.reset();
    }

    fn fail(&mut self, message: &str) {
        match self.reply.take() {
            Some(reply) => drop(reply.send(Err(message.into()))),
            None => self.outside.message(message),
        }
        self.reset();
    }

    fn reset(&mut self) {
        self.token += 1;
        self.phase = Phase::Idle;
        self.target = None;
        self.recording = vec![];
        self.done = 0;
        self.live_text.clear();
        self.live_lost = false;
        self.recognising = false;
        self.outside.restore_volume(false);
        self.outside.phase(Phase::Idle);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use niwcast_feature::{json, Value};
    use std::sync::{Condvar, Mutex};

    struct FakeMic {
        audio: Arc<Mutex<Vec<f32>>>,
        fail: bool,
    }
    impl Microphone for FakeMic {
        fn start(&mut self, _: &str, on_event: OnMic) -> Result {
            if self.fail {
                return Err("No microphone is available.".into());
            }
            on_event(MicEvent::First);
            Ok(())
        }
        fn stop(&mut self) -> Vec<f32> {
            self.audio.lock().unwrap().clone()
        }
        fn snapshot(&self) -> Vec<f32> {
            self.audio.lock().unwrap().clone()
        }
        fn is_bluetooth(&self) -> bool {
            false
        }
    }

    struct Fake {
        settings: Mutex<Value>,
        said: Mutex<Vec<Result<String>>>,
        log: Mutex<Vec<String>>,
        changed: Condvar,
        /// While true, recognition waits, until `abort`.
        busy: Mutex<bool>,
        paste_fails: Mutex<bool>,
        context: Option<(&'static str, &'static str)>,
    }
    impl Fake {
        fn note(&self, what: impl Into<String>) {
            self.log.lock().unwrap().push(what.into());
            self.changed.notify_all();
        }
        fn wait(&self, what: &str) {
            let log = self.log.lock().unwrap();
            let (log, timeout) = self
                .changed
                .wait_timeout_while(log, Duration::from_secs(20), |l| !l.iter().any(|x| x == what))
                .unwrap();
            assert!(!timeout.timed_out(), "never saw {what:?} in {log:?}");
        }
        fn has(&self, what: &str) -> bool {
            self.log.lock().unwrap().iter().any(|x| x.starts_with(what))
        }
    }
    impl Outside for Fake {
        type Target = ();
        fn settings(&self) -> Settings {
            Settings::read(&self.settings.lock().unwrap())
        }
        fn target(&self) -> Option<()> {
            Some(())
        }
        fn context(&self, _: &()) -> Option<Context> {
            self.context.map(|(b, a)| Context::new(b, a))
        }
        fn insert(&self, _: &(), text: &str) -> Result {
            if *self.paste_fails.lock().unwrap() {
                return Err("That program is closed.".into());
            }
            self.note(format!("insert {text}"));
            Ok(())
        }
        fn copy(&self, text: &str) -> Result {
            self.note(format!("copy {text}"));
            Ok(())
        }
        fn recognise(&self, samples: &[f32], _: &Settings) -> Result<String> {
            let answer = self.said.lock().unwrap().remove(0);
            self.note(format!("recognise {}", samples.len()));
            while *self.busy.lock().unwrap() {
                thread::sleep(Duration::from_millis(2));
            }
            answer
        }
        fn abort(&self) {
            *self.busy.lock().unwrap() = false;
            self.note("abort");
        }
        fn housekeep(&self, _: &Settings) -> bool {
            false
        }
        fn lower_volume(&self) {
            self.note("lower");
        }
        fn restore_volume(&self, _: bool) {
            self.note("restore");
        }
        fn cue(&self, cue: Cue) {
            self.note(format!("cue {cue:?}"));
        }
        fn phase(&self, phase: Phase) {
            self.note(format!("{phase:?}"));
        }
        fn levels(&self, _: [f32; BARS]) {}
        fn message(&self, message: &str) {
            self.note(format!("message {message}"));
        }
    }

    struct Rig {
        fake: Arc<Fake>,
        audio: Arc<Mutex<Vec<f32>>>,
        asks: Sender<Ask>,
    }
    fn loud(seconds: f32) -> Vec<f32> {
        (0..(seconds * 16_000.0) as usize).map(|i| (i as f32 * 0.2).sin() * 0.3).collect()
    }
    fn rig_with(settings: Value, said: &[&str], context: Option<(&'static str, &'static str)>, fail: bool) -> Rig {
        let fake = Arc::new(Fake {
            settings: Mutex::new(settings),
            said: Mutex::new(said.iter().map(|s| Ok(s.to_string())).collect()),
            log: Mutex::default(),
            changed: Condvar::new(),
            busy: Mutex::new(false),
            paste_fails: Mutex::new(false),
            context,
        });
        let audio = Arc::new(Mutex::new(loud(1.0)));
        let mic = FakeMic { audio: audio.clone(), fail };
        Rig { asks: start(fake.clone(), move || mic), fake, audio }
    }
    fn rig(settings: Value, said: &[&str]) -> Rig {
        rig_with(settings, said, None, false)
    }
    impl Rig {
        fn press(&self) {
            self.asks.send(Ask::Press { reply: None }).unwrap();
        }
        fn quit(self) -> Vec<String> {
            let (done, wait) = channel();
            self.asks.send(Ask::Quit(done)).unwrap();
            wait.recv_timeout(Duration::from_secs(20)).unwrap();
            let log = self.fake.log.lock().unwrap().clone();
            log
        }
    }

    #[test]
    fn a_dictation_from_press_to_text() {
        let r = rig_with(json!({}), &[" World. "], Some(("Hello", "")), false);
        r.press();
        r.fake.wait("lower");
        r.press();
        r.fake.wait("insert  world.");
        let log = r.quit();
        assert_eq!(
            log,
            [
                "Listening", "cue Start", "lower", "Transcribing", "restore", "cue Stop", "recognise 16000", "Idle",
                "insert  world.", "restore", "Idle"
            ]
        );
    }

    #[test]
    fn letting_go_finishes_and_copy_leaves_the_program_alone() {
        let r = rig(json!({ "mode": "pushToTalk", "destination": "copy", "playSounds": false }), &["Hello."]);
        r.press();
        r.asks.send(Ask::Release).unwrap();
        r.fake.wait("copy Hello.");
        assert!(!r.fake.has("insert") && !r.fake.has("cue"));
        let both = rig(json!({ "destination": "both" }), &["Hello."]);
        both.press();
        both.press();
        both.fake.wait("copy Hello.");
        both.fake.wait("insert Hello.");
    }

    #[test]
    fn text_that_cannot_be_pasted_is_kept() {
        let r = rig(json!({}), &["Hello."]);
        *r.fake.paste_fails.lock().unwrap() = true;
        r.press();
        r.press();
        r.fake.wait("copy Hello.");
        r.fake.wait("message That program is closed. Your dictation is on the clipboard.");
    }

    #[test]
    fn cancelling_never_inserts() {
        let r = rig(json!({}), &["Late.", "Second."]);
        r.press();
        r.asks.send(Ask::Cancel).unwrap();
        r.fake.wait("Idle");
        assert!(!r.fake.has("recognise"), "a cancelled recording is not transcribed");

        *r.fake.busy.lock().unwrap() = true;
        r.press();
        r.press();
        r.fake.wait("recognise 16000");
        r.asks.send(Ask::Cancel).unwrap();
        r.fake.wait("abort");
        r.press();
        r.press();
        r.fake.wait("insert Second.");
        assert!(!r.fake.has("insert Late."));
    }

    #[test]
    fn silence_and_slips_are_not_sent_to_the_model() {
        for audio in [vec![], vec![0.0; 32_000], loud(0.05)] {
            let r = rig(json!({}), &[]);
            *r.audio.lock().unwrap() = audio;
            r.press();
            r.press();
            r.fake.wait("message No speech was recorded.");
            assert!(!r.fake.has("recognise"));
        }
    }

    #[test]
    fn a_missing_microphone_is_explained() {
        let r = rig_with(json!({}), &[], None, true);
        r.press();
        r.fake.wait("message No microphone is available.");
        assert!(!r.fake.has("Listening"));
    }

    #[test]
    fn another_part_of_niwcast_can_ask_for_text() {
        let r = rig(json!({ "destination": "both" }), &["For the chat."]);
        let (reply, answer) = channel();
        r.asks.send(Ask::Press { reply: Some(reply) }).unwrap();
        let (second, refused) = channel();
        r.asks.send(Ask::Press { reply: Some(second) }).unwrap();
        assert_eq!(refused.recv().unwrap(), Err(BUSY.into()));
        r.press();
        assert_eq!(answer.recv().unwrap(), Ok("For the chat.".into()));
        let log = r.quit();
        assert!(!log.iter().any(|l| l.starts_with("insert") || l.starts_with("copy")), "{log:?}");
    }

    #[test]
    fn live_text_arrives_while_speaking_without_repeats() {
        let r = rig(json!({ "liveInsertion": true }), &["We are going to", "going to the market", "tomorrow."]);
        let mut audio = loud(3.0);
        audio.extend(vec![0.0; 12_000]);
        *r.audio.lock().unwrap() = audio.clone();
        r.press();
        r.fake.wait("insert We are going to");
        audio.extend(loud(3.0));
        audio.extend(vec![0.0; 12_000]);
        *r.audio.lock().unwrap() = audio.clone();
        r.fake.wait("insert  the market");
        audio.extend(loud(1.0));
        *r.audio.lock().unwrap() = audio;
        r.press();
        r.fake.wait("insert  tomorrow.");
    }

    #[test]
    fn switching_off_stops_a_recording() {
        let r = rig(json!({}), &[]);
        r.press();
        r.asks.send(Ask::Off).unwrap();
        r.fake.wait("abort");
        assert!(r.fake.has("Idle") && !r.fake.has("recognise"));
    }
}
