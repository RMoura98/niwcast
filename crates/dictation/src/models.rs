//! The speech models: which there are, downloading them when asked, and removing them.
// Ported from Tinycast: Sources/DictationCore/DictationModel.swift and
// Tinycast/Features/Dictation/Service/DictationModelDownloader.swift
use crate::wire::Engine;
use niwcast_feature::Result;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};

pub struct Model {
    pub id: &'static str,
    pub engine: Engine,
    pub title: &'static str,
    pub summary: &'static str,
    pub languages: &'static str,
    /// The archive in the sherpa-onnx project's `asr-models` release, without `.tar.bz2`.
    archive: &'static str,
    pub download_bytes: u64,
    sha256: &'static str,
    /// What it takes on disk without the archive's sample recordings.
    pub installed_bytes: u64,
    pub licence: &'static str,
    /// The credit its licence asks for.
    pub credit: &'static str,
    /// Without these the model can't run.
    files: &'static [&'static str],
}

const REDUX_FILES: &[&str] =
    &["encoder.int4.onnx", "encoder.int4.weights", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
const ULTRA_FILES: &[&str] =
    &["encoder.int8.onnx", "encoder.int8.weights", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];

pub static MODELS: [Model; 3] = [
    Model {
        id: "redux",
        engine: Engine::Parakeet,
        title: "Redux",
        summary: "Lightweight and efficient.",
        languages: "25 languages",
        archive: "sherpa-onnx-nemo-parakeet-tdt-0.6b-redux-int4",
        download_bytes: 182_245_740,
        sha256: "0cc7fa4710d239af90ef0970e36e7fb3c217b5d9191e3592459121e4e2ef5bfe",
        installed_bytes: 388_541_000,
        licence: "CC BY 4.0",
        credit: "Parakeet Redux: Moondream, based on NVIDIA Parakeet TDT 0.6B v3",
        files: REDUX_FILES,
    },
    Model {
        id: "ultra",
        engine: Engine::Parakeet,
        title: "Ultra",
        summary: "Higher accuracy, larger download.",
        languages: "25 languages",
        archive: "sherpa-onnx-nemo-parakeet-tdt-0.6b-ultra-int8",
        download_bytes: 487_805_035,
        sha256: "daf0c8a415d98707b4d0815387d9fce02449725710f7447062578a5dd823d50b",
        installed_bytes: 671_770_000,
        licence: "CC BY 4.0",
        credit: "Parakeet Ultra: Moondream, based on NVIDIA Parakeet TDT 0.6B v3",
        files: ULTRA_FILES,
    },
    Model {
        id: "qwen-0.6b",
        engine: Engine::Qwen,
        title: "0.6B",
        summary: "Slower, and needs more memory.",
        languages: "30 languages and 22 Chinese dialects",
        archive: "sherpa-onnx-qwen3-asr-0.6B-int8-2026-03-25",
        download_bytes: 878_702_423,
        sha256: "393f8a14e2f5fb96746aaab342997a40641001fbd5bf9592a080a8329178ee96",
        installed_bytes: 987_015_000,
        licence: "Apache 2.0",
        credit: "Qwen3-ASR: Qwen team, Alibaba Cloud",
        files: &[
            "conv_frontend.onnx",
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "tokenizer/vocab.json",
            "tokenizer/merges.txt",
            "tokenizer/tokenizer_config.json",
        ],
    },
];

const RELEASE: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models";
const STAGING: &str = ".staging-";
pub const CANCELLED: &str = "The download was cancelled.";

pub fn model(id: &str) -> Result<&'static Model> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| "There is no such dictation model.".into())
}

impl Model {
    pub fn name(&self) -> String {
        let engine = if self.engine == Engine::Qwen { "Qwen" } else { "Parakeet" };
        format!("{engine} {}", self.title)
    }

    pub fn directory(&self, root: &Path) -> PathBuf {
        root.join(self.id)
    }

    pub fn installed(&self, root: &Path) -> bool {
        self.complete(&self.directory(root))
    }

    fn complete(&self, directory: &Path) -> bool {
        self.files.iter().all(|f| directory.join(f).is_file())
    }

    pub fn url(&self) -> String {
        format!("{RELEASE}/{}.tar.bz2", self.archive)
    }
}

/// How far a download is, and the way to stop it.
#[derive(Default)]
pub struct Progress {
    pub received: AtomicU64,
    /// The archive has arrived and is being checked and unpacked.
    pub unpacking: AtomicBool,
    pub cancel: AtomicBool,
}

impl Progress {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Relaxed) { Err(io::Error::other(CANCELLED)) } else { Ok(()) }
    }
}

/// Downloads into a staging folder and moves it into place only when the checksum matches and every file is there.
pub fn install(model: &Model, root: &Path, url: &str, progress: &Progress) -> Result {
    fs::create_dir_all(root).map_err(disk)?;
    clean_staging(root);
    let staging = root.join(format!("{STAGING}{}-{}", model.id, std::process::id()));
    let result = fetch(model, &staging, url, progress).and_then(|unpacked| {
        let target = model.directory(root);
        if target.exists() {
            fs::remove_dir_all(&target).map_err(disk)?; // Left incomplete, or it would count as installed.
        }
        fs::rename(unpacked, target).map_err(disk)
    });
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Removes what a crash or a forced quit left behind.
pub fn clean_staging(root: &Path) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(STAGING) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn disk(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => "There isn't enough free disk space for the model.".into(),
        io::ErrorKind::PermissionDenied => "A model file is in use or can't be changed. Try again in a moment.".into(),
        _ => format!("The model could not be saved: {e}."),
    }
}

fn fetch(model: &Model, staging: &Path, url: &str, progress: &Progress) -> Result<PathBuf> {
    let offline = |e: &dyn std::fmt::Display| format!("The model could not be downloaded: {e}.");
    fs::create_dir_all(staging).map_err(disk)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent.get(url).call().map_err(|e| offline(&e))?;
    let mut body = response.body_mut().with_config().limit(model.download_bytes + 1).reader();
    let archive = staging.join("model.tar.bz2");
    let mut file = File::create(&archive).map_err(disk)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 256 * 1024];
    loop {
        progress.check().map_err(|e| e.to_string())?;
        let n = body.read(&mut buffer).map_err(|e| offline(&e))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        file.write_all(&buffer[..n]).map_err(disk)?;
        progress.received.fetch_add(n as u64, Ordering::Relaxed);
    }
    file.flush().map_err(disk)?;
    drop(file);
    let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sum != model.sha256 {
        return Err("The download is incomplete or damaged, so it was thrown away. Try again.".into());
    }
    progress.unpacking.store(true, Ordering::Relaxed);
    let unpacked = staging.join("model");
    unpack(&archive, &unpacked, progress).map_err(|e| if e.to_string() == CANCELLED { CANCELLED.into() } else { disk(e) })?;
    if !model.complete(&unpacked) {
        return Err("The downloaded model is missing files.".into());
    }
    Ok(unpacked)
}

/// Stops a long read when the download is cancelled.
struct Checked<'a, R>(R, &'a Progress);
impl<R: Read> Read for Checked<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.1.check()?;
        self.0.read(buffer)
    }
}

/// Drops the archive's top folder and its sample recordings. Only plain files inside the target are written.
fn unpack(archive: &Path, target: &Path, progress: &Progress) -> io::Result<()> {
    let input = Checked(io::BufReader::new(File::open(archive)?), progress);
    let mut tar = tar::Archive::new(bzip2::read::BzDecoder::new(input));
    for entry in tar.entries()? {
        let mut entry = entry?;
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path: PathBuf = entry.path()?.components().filter(|c| *c != Component::CurDir).skip(1).collect();
        let safe = path.components().all(|c| matches!(c, Component::Normal(_)));
        if !safe || path.as_os_str().is_empty() || path.starts_with("test_wavs") {
            continue;
        }
        let path = target.join(path);
        fs::create_dir_all(path.parent().unwrap_or(target))?;
        io::copy(&mut entry, &mut File::create(path)?)?;
    }
    Ok(())
}

pub fn remove(model: &Model, root: &Path) -> Result {
    match fs::remove_dir_all(model.directory(root)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(disk(e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    pub fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("niwcast-dictation-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn archive(files: &[&str]) -> Vec<u8> {
        let mut tar = tar::Builder::new(bzip2::write::BzEncoder::new(vec![], bzip2::Compression::fast()));
        for name in files.iter().chain(&["test_wavs/en.wav"]) {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, format!("top/{name}"), b"data".as_slice()).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// Answers one request with `body`, but announces `length` bytes.
    fn serve(body: Vec<u8>, length: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/m.tar.bz2", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = socket.read(&mut [0; 4096]);
            let _ = write!(socket, "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
            let _ = socket.write_all(&body);
        });
        url
    }

    fn test_model(body: &[u8]) -> Model {
        let sum: String = Sha256::digest(body).iter().map(|b| format!("{b:02x}")).collect();
        Model { sha256: sum.leak(), download_bytes: body.len() as u64, ..copy(&MODELS[0]) }
    }

    fn copy(m: &Model) -> Model {
        Model { ..*m }
    }

    #[test]
    fn a_good_download_is_installed_without_samples() {
        let root = temp("good");
        fs::create_dir_all(root.join(".staging-redux-1")).unwrap();
        let body = archive(REDUX_FILES);
        let model = test_model(&body);
        assert!(!model.installed(&root));
        let progress = Progress::default();
        let url = serve(body.clone(), body.len());
        install(&model, &root, &url, &progress).unwrap();
        assert!(model.installed(&root));
        assert_eq!(progress.received.load(Ordering::Relaxed), body.len() as u64);
        assert!(!root.join("redux/test_wavs").exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "staging folders are gone");
        remove(&model, &root).unwrap();
        remove(&model, &root).unwrap();
        assert!(!model.installed(&root));
    }

    #[test]
    fn a_bad_download_leaves_nothing() {
        let body = archive(REDUX_FILES);
        let mut damaged = body.clone();
        damaged[20] ^= 1;
        let short = archive(&["tokens.txt"]);
        let cancelled = Progress::default();
        cancelled.cancel.store(true, Ordering::Relaxed);
        for (model, sent, length, progress, message) in [
            (test_model(&body), damaged, body.len(), Progress::default(), "damaged"),
            (test_model(&body), body[..body.len() / 2].to_vec(), body.len(), Progress::default(), ""),
            (test_model(&short), short.clone(), short.len(), Progress::default(), "missing files"),
            (test_model(&body), body.clone(), body.len(), cancelled, CANCELLED),
        ] {
            let root = temp("bad");
            let url = serve(sent, length);
            let error = install(&model, &root, &url, &progress).unwrap_err();
            assert!(error.contains(message), "{error}");
            assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "{error}");
        }
    }

    /// Set NIWCAST_DICTATION_ARCHIVES to an address that serves the real archives.
    #[test]
    #[ignore = "needs the real archives, 183 MB to 879 MB each"]
    fn the_real_archives_install() {
        let base = std::env::var("NIWCAST_DICTATION_ARCHIVES").expect("NIWCAST_DICTATION_ARCHIVES is not set");
        thread::scope(|scope| {
            for m in &MODELS {
                let url = format!("{base}/{}.tar.bz2", m.archive);
                scope.spawn(move || {
                    let root = temp(m.id);
                    install(m, &root, &url, &Progress::default()).unwrap();
                    let mut size = 0;
                    let mut folders = vec![m.directory(&root)];
                    while let Some(folder) = folders.pop() {
                        for entry in fs::read_dir(folder).unwrap().flatten() {
                            let meta = entry.metadata().unwrap();
                            if meta.is_dir() { folders.push(entry.path()) } else { size += meta.len() }
                        }
                    }
                    assert!(size.abs_diff(m.installed_bytes) < 1_000_000, "{}: {size}", m.id);
                    fs::remove_dir_all(root).unwrap();
                });
            }
        });
    }

    #[test]
    fn the_list_is_complete() {
        for m in &MODELS {
            assert_eq!(m.sha256.len(), 64);
            assert!(m.url().starts_with("https://github.com/k2-fsa/"));
            assert!(!m.licence.is_empty() && !m.credit.is_empty() && m.installed_bytes > m.download_bytes);
            assert!(std::ptr::eq(model(m.id).unwrap(), m));
        }
        assert!(model("../x").is_err());
    }
}
