//! The microphone, and a stand-in that plays a WAV file for tests on a real PC.
use crate::{
    audio::{read_wav, Collector},
    session::{MicEvent, Microphone, OnMic},
};
use niwcast_feature::Result;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Sender},
        Arc, Mutex, MutexGuard,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

pub type Shared = Arc<Mutex<Collector>>;

/// Adds sound to the recording and passes on what follows from it.
pub fn collect(shared: &Mutex<Collector>, samples: &[f32], channels: usize, on_event: &OnMic) {
    let heard = lock(shared).push(samples, channels);
    if heard.first {
        on_event(MicEvent::First);
    }
    if let Some(levels) = heard.levels {
        on_event(MicEvent::Levels(levels));
    }
    if heard.full {
        on_event(MicEvent::Ended);
    }
}

fn lock(m: &Mutex<Collector>) -> MutexGuard<'_, Collector> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a source thread reports once sound is coming.
pub struct Ready {
    pub shared: Shared,
    pub bluetooth: bool,
}

/// Records on a thread of its own, which owns the device and closes it.
pub struct Recorder {
    /// Plays this file instead of opening a microphone.
    test_file: Option<PathBuf>,
    running: Option<(Sender<()>, JoinHandle<()>, Ready)>,
}

impl Recorder {
    pub fn new(test_file: Option<PathBuf>) -> Self {
        Self { test_file, running: None }
    }
}

impl Microphone for Recorder {
    fn start(&mut self, id: &str, on_event: OnMic) -> Result {
        self.stop();
        let (stop, stopped) = channel::<()>();
        let (ready, is_ready) = channel::<Result<Ready>>();
        let (id, file) = (id.to_owned(), self.test_file.clone());
        let thread = thread::spawn(move || match file {
            Some(file) => {
                let Some((samples, rate, channels)) = std::fs::read(file).ok().and_then(|b| read_wav(&b)) else {
                    let _ = ready.send(Err("The test recording can't be read.".into()));
                    return;
                };
                let shared = Arc::new(Mutex::new(Collector::new(rate)));
                let _ = ready.send(Ok(Ready { shared: shared.clone(), bluetooth: false }));
                for piece in samples.chunks((rate / 50).max(1) * channels) {
                    collect(&shared, piece, channels, &on_event);
                    if stopped.recv_timeout(Duration::from_millis(20)) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                        return;
                    }
                }
                let _ = stopped.recv();
            }
            None => crate::win::record(&id, on_event, &ready, &stopped),
        });
        match is_ready.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(state)) => {
                self.running = Some((stop, thread, state));
                Ok(())
            }
            Ok(Err(e)) => Err(e),
            // The thread lets go of the device when it notices that `stop` is gone.
            Err(_) => Err("Couldn't start recording from this microphone.".into()),
        }
    }

    fn stop(&mut self) -> Vec<f32> {
        let Some((stop, thread, state)) = self.running.take() else { return vec![] };
        drop(stop);
        let _ = thread.join();
        let samples = lock(&state.shared).take();
        samples
    }

    fn snapshot(&self) -> Vec<f32> {
        self.running.as_ref().map(|(_, _, s)| lock(&s.shared).samples().to_vec()).unwrap_or_default()
    }

    fn is_bluetooth(&self) -> bool {
        self.running.as_ref().is_some_and(|(_, _, s)| s.bluetooth)
    }
}
