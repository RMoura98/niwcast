//! Loads a speech model and turns audio into text for Niwcast. It has no window, opens no network
//! connection and writes no files. It ends when Niwcast closes its input.
// Ported from Tinycast: Helpers/DictationHelper/DictationHelper.swift. The recognisers are sherpa-onnx's.
#[path = "../../src/chunks.rs"]
mod chunks;
#[path = "../../src/wire.rs"]
mod wire;

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig};
use std::{
    io::{self, BufReader},
    path::{Path, PathBuf},
};
use wire::{Engine, Request, Response, Status};

struct Loaded {
    engine: Engine,
    directory: PathBuf,
    recognizer: OfflineRecognizer,
}

fn main() {
    if let Err(e) = serve() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn serve() -> io::Result<()> {
    let mut input = BufReader::new(io::stdin().lock());
    let mut output = io::stdout().lock();
    let mut loaded: Option<Loaded> = None;
    while let Some(request) = wire::read::<Request>(&mut input)? {
        let id = request.id;
        let reply = |status, text: String| Response { id, status, text };
        if !loaded.as_ref().is_some_and(|l| l.engine == request.engine && l.directory == request.directory) {
            drop(loaded.take()); // Frees the old model before the new one takes its memory.
            loaded = load(request.engine, &request.directory).map(|recognizer| Loaded {
                engine: request.engine,
                directory: request.directory.clone(),
                recognizer,
            });
        }
        let Some(model) = &loaded else {
            wire::write(&mut output, &reply(Status::Failed, "The model could not be loaded.".into()))?;
            continue;
        };
        wire::write(&mut output, &reply(Status::Ready, String::new()))?;
        let samples = wire::read_samples(&mut input, request.samples)?;
        let answer = if samples.iter().all(|s| s.is_finite()) {
            match transcribe(model, &samples, request.language.as_deref()) {
                Some(text) => reply(Status::Result, text),
                None => reply(Status::Failed, "The model gave no answer.".into()),
            }
        } else {
            reply(Status::Failed, "The recording is damaged.".into())
        };
        wire::write(&mut output, &answer)?;
    }
    Ok(())
}

/// The file in `directory` called `<stem>.onnx`, or `<stem>.int8.onnx` and the like.
fn model_file(directory: &Path, stem: &str) -> Option<String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.strip_prefix(stem).is_some_and(|rest| rest.starts_with('.')) && name.ends_with(".onnx")
        })
        .collect();
    found.sort();
    found.first().map(|p| p.to_string_lossy().into_owned())
}

fn load(engine: Engine, directory: &Path) -> Option<OfflineRecognizer> {
    let file = |stem: &str| model_file(directory, stem);
    let path = |name: &str| Some(directory.join(name).to_string_lossy().into_owned());
    let mut config = OfflineRecognizerConfig::default();
    let model = &mut config.model_config;
    match engine {
        Engine::Parakeet => {
            model.transducer.encoder = Some(file("encoder")?);
            model.transducer.decoder = Some(file("decoder")?);
            model.transducer.joiner = Some(file("joiner")?);
            model.tokens = path("tokens.txt");
            model.model_type = Some("nemo_transducer".into());
        }
        Engine::Qwen => {
            model.qwen3_asr.conv_frontend = Some(file("conv_frontend")?);
            model.qwen3_asr.encoder = Some(file("encoder")?);
            model.qwen3_asr.decoder = Some(file("decoder")?);
            model.qwen3_asr.tokenizer = path("tokenizer");
            model.tokens = Some(String::new());
        }
    }
    model.provider = Some("cpu".into());
    model.num_threads = std::thread::available_parallelism().map_or(4, |n| (n.get() / 2).clamp(2, 8)) as i32;
    if let Some(n) = std::env::var("NIWCAST_DICTATION_THREADS").ok().and_then(|n| n.parse().ok()) {
        model.num_threads = n;
    }
    OfflineRecognizer::create(&config)
}

fn transcribe(model: &Loaded, samples: &[f32], language: Option<&str>) -> Option<String> {
    let seconds = if model.engine == Engine::Qwen { 20 } else { 30 };
    let mut parts = vec![];
    for range in chunks::ranges(samples, seconds * wire::SAMPLE_RATE) {
        let stream = model.recognizer.create_stream();
        if let (Engine::Qwen, Some(language)) = (model.engine, language) {
            stream.set_option("language", language);
        }
        stream.accept_waveform(wire::SAMPLE_RATE as i32, &samples[range]);
        model.recognizer.decode(&stream);
        let text = stream.get_result()?.text.trim().to_owned();
        if !text.is_empty() {
            parts.push(text);
        }
    }
    Some(parts.join(" "))
}
