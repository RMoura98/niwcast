//! Starts the helper program, hands it audio, and ends it when idle so its memory comes back.
// Ported from Tinycast: Tinycast/Features/Dictation/Service/DictationWorker.swift and DictationModelStore.swift
use crate::models::Model;
use crate::wire::{self, Request, Response, Status, MAX_SAMPLES, SAMPLE_RATE};
use niwcast_feature::Result;
use std::{
    io::{self, BufReader},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{mpsc, Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

const FAILED: &str = "The dictation model couldn't process the recording.";

pub struct Speech {
    program: PathBuf,
    models: PathBuf,
    state: Mutex<State>,
    /// Held for as long as one transcription takes.
    turn: Mutex<()>,
}

#[derive(Default)]
struct State {
    worker: Option<Worker>,
    model: Option<&'static str>,
    /// Kept apart from the worker so a cancel can end it while its pipes are in use.
    process: Option<Arc<Mutex<Child>>>,
    used: Option<Instant>,
    next_id: u64,
}

struct Worker {
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn kill(child: &Mutex<Child>) {
    let mut child = lock(child);
    let _ = child.kill();
    let _ = child.wait();
}

impl Speech {
    /// `program` is the helper, `models` the folder with one folder per model.
    pub fn new(program: PathBuf, models: PathBuf) -> Self {
        Self { program, models, state: Mutex::default(), turn: Mutex::new(()) }
    }

    /// Blocks until there is text, which is empty if the model heard none.
    pub fn transcribe(&self, samples: &[f32], model: &'static Model, language: Option<String>) -> Result<String> {
        let _turn = lock(&self.turn);
        if samples.is_empty() || samples.len() > MAX_SAMPLES {
            return Err(FAILED.into());
        }
        if !model.installed(&self.models) {
            return Err("Download the selected dictation model first.".into());
        }
        if lock(&self.state).model.is_some_and(|m| m != model.id) {
            self.release(); // Two models at once would need twice the memory.
        }
        let (mut worker, process, id) = {
            let mut state = lock(&self.state);
            if state.worker.is_none() {
                let (worker, child) = self.start()?;
                state.worker = Some(worker);
                state.process = Some(Arc::new(Mutex::new(child)));
            }
            state.next_id += 1;
            state.model = Some(model.id);
            let (Some(worker), Some(process)) = (state.worker.take(), state.process.clone()) else {
                return Err(FAILED.into());
            };
            (worker, process, state.next_id)
        };
        let request =
            Request { id, engine: model.engine, directory: model.directory(&self.models), samples: samples.len(), language };
        // A model that hangs would otherwise block dictation for good.
        let (done, waiting) = mpsc::channel::<()>();
        let limit = Duration::from_secs(60 + (samples.len() / SAMPLE_RATE) as u64 * 2);
        let watched = process.clone();
        thread::spawn(move || {
            if waiting.recv_timeout(limit) == Err(mpsc::RecvTimeoutError::Timeout) {
                kill(&watched);
            }
        });
        let answer = exchange(&mut worker, &request, samples);
        drop(done);
        let mut state = lock(&self.state);
        match answer {
            Ok(text) if state.process.as_ref().is_some_and(|p| Arc::ptr_eq(p, &process)) => {
                state.worker = Some(worker);
                state.used = Some(Instant::now());
                Ok(text.trim().to_owned())
            }
            _ => {
                drop(state);
                self.release();
                Err(FAILED.into())
            }
        }
    }

    fn start(&self) -> Result<(Worker, Child)> {
        let mut command = Command::new(&self.program);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        if let Some(folder) = self.program.parent() {
            command.current_dir(folder);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let mut child = command.spawn().map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => {
                "Dictation is missing a part of its installation: niwcast-dictation-helper.exe.".to_string()
            }
            _ => format!("Dictation could not start: {e}."),
        })?;
        match (child.stdin.take(), child.stdout.take()) {
            (Some(input), Some(output)) => Ok((Worker { input, output: BufReader::new(output) }, child)),
            _ => Err(FAILED.into()),
        }
    }

    /// Ends the helper, also in the middle of a transcription, which then fails.
    pub fn release(&self) {
        let process = {
            let mut state = lock(&self.state);
            state.worker = None;
            state.model = None;
            state.used = None;
            state.process.take()
        };
        if let Some(process) = process {
            kill(&process);
        }
    }

    /// Ends the helper if it has been idle for this long. Returns whether one is still running.
    pub fn release_if_idle(&self, after: Option<Duration>) -> bool {
        let idle = {
            let state = lock(&self.state);
            // `worker` is away while it transcribes.
            state.worker.is_some() && after.is_some_and(|a| state.used.is_some_and(|u| u.elapsed() >= a))
        };
        if idle {
            self.release();
        }
        lock(&self.state).process.is_some()
    }

    pub fn loaded(&self) -> Option<&'static str> {
        lock(&self.state).model
    }
}

impl Drop for Speech {
    fn drop(&mut self) {
        self.release();
    }
}

fn exchange(worker: &mut Worker, request: &Request, samples: &[f32]) -> io::Result<String> {
    let expect = |worker: &mut Worker, status: Status| match wire::read::<Response>(&mut worker.output)? {
        Some(r) if r.id == request.id && r.status == status => Ok(r.text),
        _ => Err(io::Error::from(io::ErrorKind::InvalidData)),
    };
    wire::write(&mut worker.input, request)?;
    expect(worker, Status::Ready)?;
    wire::write_samples(&mut worker.input, samples)?;
    expect(worker, Status::Result)
}
