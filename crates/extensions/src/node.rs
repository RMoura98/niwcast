//! The blocking half of Node that extensions call: files, programs, hashing, compression, machine facts.
//! Ported from Tinycast's `Features/Extensions/Service/Runtime/ExtensionNodeShims.swift` and
//! `ExtensionFetcher.swift` (AGPL-3.0, commit c5328552^), rewritten for Windows. Every call that reaches
//! outside the extension's own folders asks [`Gate`] first, which Tinycast's JavaScript runtime did not do.

use crate::permissions::Permission;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    process::{Child, ChildStderr, ChildStdout, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex,
    },
    time::{Duration, Instant},
};

/// An error as Node words it: extensions compare `code`.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeError {
    pub message: String,
    pub code: &'static str,
}

impl NodeError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { message: message.into(), code }
    }
}

type Answer = Result<Value, NodeError>;

/// Decides whether the extension may do something. `need` may wait for the person's answer.
pub trait Gate: Send + Sync {
    fn need(&self, permission: Permission, detail: &str) -> Result<(), NodeError>;
}

/// The folders an extension may use without asking.
#[derive(Clone, Debug)]
pub struct Folders {
    /// Its installed files: read only.
    pub installed: PathBuf,
    /// Its own data, with its temporary folder inside.
    pub support: PathBuf,
}

const OPEN_FILES: usize = 256;
const READ_LIMIT: u64 = 128 << 20;
const OUTPUT_LIMIT: usize = 64 << 20;

pub struct Node {
    gate: Arc<dyn Gate>,
    folders: Folders,
    cancel: Arc<AtomicBool>,
    files: Mutex<(i32, HashMap<i32, File>)>,
    children: Mutex<HashMap<u32, Arc<Running>>>,
}

/// A started program whose output is still being read.
struct Running {
    stdout: Mutex<Option<ChildStdout>>,
    stderr: Mutex<Option<ChildStderr>>,
    exit: Mutex<Option<(Option<ExitStatus>, bool)>>,
    ended: Condvar,
}

fn text(args: &[Value], i: usize) -> &str {
    args.get(i).and_then(Value::as_str).unwrap_or("")
}
fn number(args: &[Value], i: usize) -> Option<f64> {
    args.get(i).and_then(Value::as_f64)
}
fn flag(args: &[Value], i: usize) -> bool {
    args.get(i).and_then(Value::as_bool).unwrap_or(false)
}
pub fn bytes(value: Option<&Value>) -> Vec<u8> {
    value.and_then(Value::as_str).and_then(|s| B64.decode(s).ok()).unwrap_or_default()
}
pub fn encoded(data: impl AsRef<[u8]>) -> Value {
    Value::String(B64.encode(data))
}

fn io_error(e: &std::io::Error, call: &str, path: &Path) -> NodeError {
    use std::io::ErrorKind::*;
    let (code, words) = match e.kind() {
        NotFound => ("ENOENT", "no such file or directory"),
        PermissionDenied => ("EACCES", "permission denied"),
        AlreadyExists => ("EEXIST", "file already exists"),
        NotADirectory => ("ENOTDIR", "not a directory"),
        IsADirectory => ("EISDIR", "illegal operation on a directory"),
        DirectoryNotEmpty => ("ENOTEMPTY", "directory not empty"),
        StorageFull => ("ENOSPC", "no space left on device"),
        InvalidInput | InvalidFilename => ("EINVAL", "invalid argument"),
        CrossesDevices => ("EXDEV", "cross-device link not permitted"),
        _ => return NodeError::new("EIO", format!("EIO: {e}, {call} '{}'", path.display())),
    };
    NodeError::new(code, format!("{code}: {words}, {call} '{}'", path.display()))
}

/// Without the `\\?\` that Windows puts in front of a resolved path.
pub fn plain(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => PathBuf::from(format!(r"\\{rest}")),
        None => PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s)),
    }
}

/// `\\server\share`, in any mix of slashes, and the `\\?\` forms that can hide one.
pub fn is_network(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let mut chars = text.chars();
    cfg!(windows) && matches!((chars.next(), chars.next()), (Some('\\' | '/'), Some('\\' | '/')))
}

/// The real location of a path that may not exist yet: links resolved as far as it does exist.
/// `None` when that can't be told, so the caller treats it as outside.
fn resolve(path: &Path) -> Option<PathBuf> {
    // Only looking at a network path signs this PC in to that server, so it counts as outside unseen.
    if !path.is_absolute() || is_network(path) {
        return None;
    }
    let mut missing = Vec::new();
    let mut at = path.to_path_buf();
    loop {
        match fs::canonicalize(&at) {
            Ok(real) => {
                return Some(missing.iter().rev().fold(real, |p: PathBuf, part| p.join(part)));
            }
            Err(_) => {
                // A dangling link: writing to it would create its target.
                if fs::symlink_metadata(&at).is_ok() {
                    return None;
                }
                match at.components().next_back() {
                    Some(Component::Normal(name)) => missing.push(name.to_owned()),
                    // `..` behind a folder that doesn't exist.
                    _ => return None,
                }
                at.pop();
            }
        }
    }
}

fn within(path: &Path, folder: &Path) -> bool {
    match (resolve(path), fs::canonicalize(folder)) {
        (Some(path), Ok(folder)) => path.starts_with(folder),
        _ => false,
    }
}

impl Folders {
    pub fn may_read(&self, path: &Path) -> bool {
        within(path, &self.installed) || within(path, &self.support)
    }
    pub fn may_write(&self, path: &Path) -> bool {
        within(path, &self.support)
    }
}

impl Node {
    pub fn new(gate: Arc<dyn Gate>, folders: Folders, cancel: Arc<AtomicBool>) -> Self {
        Self { gate, folders, cancel, files: Mutex::new((3, HashMap::new())), children: Mutex::default() }
    }

    pub fn perform(&self, api: &str, method: &str, args: &[Value]) -> Answer {
        match api {
            "fs" => self.files(method, args),
            "os" => machine(method),
            "proc" => self.process(method, args),
            "crypto" => crate::crypto::perform(method, args),
            "zlib" => compression(method, args),
            "sqlite" => {
                let path = self.read_path(args, 0, "sqlite")?;
                crate::sqlite::query(&path, text(args, 1), args.get(2).unwrap_or(&Value::Null), flag(args, 3), &self.cancel)
            }
            "intl" => offset(text(args, 0), number(args, 1).unwrap_or(0.0)),
            "atomics" if method == "wait" => {
                let ms = number(args, 0).filter(|ms| *ms >= 0.0 && ms.is_finite());
                let ms = ms.ok_or_else(|| NodeError::new("EINVAL", "Atomics.wait needs a finite timeout."))?;
                let until = Instant::now() + Duration::from_secs_f64((ms / 1000.0).min(3600.0));
                while Instant::now() < until && !self.cancel.load(Ordering::Relaxed) {
                    std::thread::sleep((until - Instant::now().min(until)).min(Duration::from_millis(50)));
                }
                Ok(Value::Null)
            }
            _ => Err(NodeError::new("ENOSYS", format!("Unknown host module '{api}'."))),
        }
    }

    // ── Files ──

    fn path(&self, args: &[Value], i: usize, method: &str) -> Result<PathBuf, NodeError> {
        let raw = text(args, i);
        if raw.is_empty() || raw.contains('\0') {
            return Err(NodeError::new("EINVAL", format!("fs.{method} needs a path.")));
        }
        let path = Path::new(raw);
        // Relative paths start at the working folder the extension was told: its own data.
        Ok(if path.is_absolute() { path.to_path_buf() } else { self.folders.support.join(path) })
    }

    fn read_path(&self, args: &[Value], i: usize, method: &str) -> Result<PathBuf, NodeError> {
        let path = self.path(args, i, method)?;
        if !self.folders.may_read(&path) {
            self.gate.need(Permission::Files, &path.to_string_lossy())?;
        }
        Ok(path)
    }

    fn write_path(&self, args: &[Value], i: usize, method: &str) -> Result<PathBuf, NodeError> {
        let path = self.path(args, i, method)?;
        // Not even with permission: changing its own code would outlive an update or a review.
        if within(&path, &self.folders.installed) {
            return Err(NodeError::new("EROFS", format!("EROFS: read-only file system, {method} '{}'", path.display())));
        }
        if !self.folders.may_write(&path) {
            self.gate.need(Permission::Files, &path.to_string_lossy())?;
        }
        Ok(path)
    }

    fn files(&self, method: &str, args: &[Value]) -> Answer {
        match method {
            "open" => {
                // The numbers are the runtime's own `fs.constants`, the same on every system.
                let flags = number(args, 1).unwrap_or(0.0) as u32;
                let writes = flags & 3 != 0 || flags & (8 | 512 | 1024) != 0;
                let path = if writes { self.write_path(args, 0, method)? } else { self.read_path(args, 0, method)? };
                let mut files = self.files.lock().unwrap();
                if files.1.len() >= OPEN_FILES {
                    return Err(NodeError::new("EMFILE", format!("EMFILE: too many open files, open '{}'", path.display())));
                }
                let (append, create, truncate, exclusive) = (flags & 8 != 0, flags & 512 != 0, flags & 1024 != 0, flags & 2048 != 0);
                let file = OpenOptions::new()
                    .read(flags & 3 != 1)
                    .write(flags & 3 != 0 && !append)
                    .append(append)
                    .create(create && !exclusive)
                    .create_new(create && exclusive)
                    .truncate(truncate && !append && !exclusive)
                    .open(&path)
                    .map_err(|e| io_error(&e, "open", &path))?;
                let id = files.0;
                files.0 += 1;
                files.1.insert(id, file);
                Ok(json!(id))
            }
            "close" | "read" | "write" => self.descriptor(method, args),
            "readFile" => {
                let path = self.read_path(args, 0, method)?;
                if path.is_dir() {
                    return Err(NodeError::new("EISDIR", "EISDIR: illegal operation on a directory, read"));
                }
                let file = File::open(&path).map_err(|e| io_error(&e, "open", &path))?;
                let mut data = Vec::new();
                file.take(READ_LIMIT + 1).read_to_end(&mut data).map_err(|e| io_error(&e, "read", &path))?;
                if data.len() as u64 > READ_LIMIT {
                    return Err(NodeError::new("ERR_FS_FILE_TOO_LARGE", "The file is too large to read at once."));
                }
                Ok(encoded(data))
            }
            "writeFile" => {
                let path = self.write_path(args, 0, method)?;
                let data = bytes(args.get(1));
                let result = if flag(args, 2) {
                    OpenOptions::new().append(true).create(true).open(&path).and_then(|mut f| f.write_all(&data))
                } else {
                    fs::write(&path, data)
                };
                result.map(|_| Value::Null).map_err(|e| io_error(&e, "open", &path))
            }
            "readRange" => {
                let path = self.read_path(args, 0, method)?;
                let (start, count) = (number(args, 1).unwrap_or(0.0).max(0.0), number(args, 2).unwrap_or(0.0).max(0.0));
                let read = || {
                    let mut file = File::open(&path)?;
                    file.seek(SeekFrom::Start(start as u64))?;
                    let mut data = Vec::new();
                    file.take((count as u64).min(READ_LIMIT)).read_to_end(&mut data)?;
                    Ok(data)
                };
                read().map(encoded).map_err(|e| io_error(&e, "open", &path))
            }
            "exists" => Ok(json!(self.read_path(args, 0, method)?.exists())),
            "stat" => {
                let path = self.read_path(args, 0, method)?;
                let found = if flag(args, 1) { fs::symlink_metadata(&path) } else { fs::metadata(&path) };
                found.map(|m| stats(&m)).map_err(|e| io_error(&e, "stat", &path))
            }
            "readdir" => {
                let path = self.read_path(args, 0, method)?;
                if path.is_file() {
                    return Err(NodeError::new("ENOTDIR", format!("ENOTDIR: not a directory, scandir '{}'", path.display())));
                }
                let entries = fs::read_dir(&path).map_err(|e| io_error(&e, "scandir", &path))?;
                let list = entries.flatten().map(|entry| {
                    let kind = entry.file_type().ok();
                    json!({
                        "name": entry.file_name().to_string_lossy(),
                        "parentPath": path.to_string_lossy(),
                        "_isFile": kind.is_some_and(|k| k.is_file()),
                        "_isDirectory": kind.is_some_and(|k| k.is_dir()),
                        "_isSymbolicLink": kind.is_some_and(|k| k.is_symlink()),
                    })
                });
                Ok(Value::Array(list.collect()))
            }
            "mkdir" => {
                let path = self.write_path(args, 0, method)?;
                if flag(args, 1) {
                    fs::create_dir_all(&path).map_err(|e| io_error(&e, "mkdir", &path))?;
                    return Ok(json!(path.to_string_lossy()));
                }
                fs::create_dir(&path).map(|_| Value::Null).map_err(|e| io_error(&e, "mkdir", &path))
            }
            "utimes" => {
                let path = self.write_path(args, 0, method)?;
                let time = |i| {
                    number(args, i)
                        .and_then(|s| Duration::try_from_secs_f64(s).ok())
                        .and_then(|d| std::time::UNIX_EPOCH.checked_add(d))
                        .ok_or_else(|| NodeError::new("EINVAL", "fs.utimes needs valid timestamps."))
                };
                let times = fs::FileTimes::new().set_accessed(time(1)?).set_modified(time(2)?);
                let set = OpenOptions::new().write(true).open(&path).and_then(|f| f.set_times(times));
                set.map(|_| Value::Null).map_err(|e| io_error(&e, "utime", &path))
            }
            "remove" => {
                let path = self.write_path(args, 0, method)?;
                let (recursive, force) = (flag(args, 1), flag(args, 2));
                let result = match fs::symlink_metadata(&path) {
                    Ok(m) if m.is_dir() && recursive => fs::remove_dir_all(&path),
                    Ok(m) if m.is_dir() => fs::remove_dir(&path),
                    // On Windows a link to a folder is removed as a folder.
                    Ok(m) if m.is_symlink() => fs::remove_file(&path).or_else(|_| fs::remove_dir(&path)),
                    Ok(_) => fs::remove_file(&path),
                    Err(e) => Err(e),
                };
                match result {
                    Err(e) if force && e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
                    other => other.map(|_| Value::Null).map_err(|e| io_error(&e, "unlink", &path)),
                }
            }
            "rename" => {
                let (from, to) = (self.write_path(args, 0, method)?, self.write_path(args, 1, method)?);
                fs::rename(&from, &to).map(|_| Value::Null).map_err(|e| io_error(&e, "rename", &from))
            }
            "copyFile" => {
                let (from, to) = (self.read_path(args, 0, method)?, self.write_path(args, 1, method)?);
                fs::copy(&from, &to).map(|_| Value::Null).map_err(|e| io_error(&e, "copyfile", &from))
            }
            "realpath" => {
                let path = self.read_path(args, 0, method)?;
                let real = fs::canonicalize(&path).map_err(|e| io_error(&e, "realpath", &path))?;
                Ok(json!(plain(&real).to_string_lossy()))
            }
            "chmod" => {
                let path = self.write_path(args, 0, method)?;
                let mode = number(args, 1).ok_or_else(|| NodeError::new("EINVAL", "fs.chmod needs a mode."))?;
                set_mode(&path, mode as u32).map(|_| Value::Null).map_err(|e| io_error(&e, "chmod", &path))
            }
            "mkdtemp" => {
                let mut random = [0u8; 4];
                fill(&mut random)?;
                let name = format!("{}{:08x}", text(args, 0), u32::from_le_bytes(random));
                let path = self.write_path(&[json!(name)], 0, method)?;
                fs::create_dir(&path).map_err(|e| io_error(&e, "mkdtemp", &path))?;
                Ok(json!(path.to_string_lossy()))
            }
            _ => Err(NodeError::new("ENOSYS", format!("fs.{method} is not supported."))),
        }
    }

    fn descriptor(&self, method: &str, args: &[Value]) -> Answer {
        let id = number(args, 0).unwrap_or(-1.0) as i32;
        let mut files = self.files.lock().unwrap();
        if method == "close" {
            return files.1.remove(&id).map(|_| Value::Null).ok_or_else(|| bad_descriptor(method));
        }
        let file = files.1.get_mut(&id).ok_or_else(|| bad_descriptor(method))?;
        let failed = |e: std::io::Error| NodeError::new("EIO", format!("EIO: {e}, {method}"));
        // Node leaves the file's own position alone when one is given.
        let before = match number(args, 2) {
            Some(at) if at >= 0.0 => {
                let before = file.stream_position().map_err(failed)?;
                file.seek(SeekFrom::Start(at as u64)).map_err(failed)?;
                Some(before)
            }
            _ => None,
        };
        let answer = if method == "read" {
            let count = (number(args, 1).unwrap_or(0.0).max(0.0) as u64).min(READ_LIMIT);
            let mut data = Vec::new();
            file.take(count).read_to_end(&mut data).map(|_| encoded(data))
        } else {
            let data = bytes(args.get(1));
            file.write_all(&data).map(|_| json!(data.len()))
        };
        if let Some(before) = before {
            file.seek(SeekFrom::Start(before)).map_err(failed)?;
        }
        answer.map_err(failed)
    }

    // ── Programs ──

    fn process(&self, method: &str, args: &[Value]) -> Answer {
        if method == "kill" {
            let (pid, signal) = (number(args, 0).unwrap_or(0.0), number(args, 1).unwrap_or(15.0));
            if pid < 1.0 || pid > u32::MAX as f64 || pid as u32 == std::process::id() {
                return Err(NodeError::new("EPERM", "kill EPERM"));
            }
            self.gate.need(Permission::Programs, &format!("End process {pid}"))?;
            return if kill(pid as u32, signal as i32) { Ok(Value::Null) } else { Err(NodeError::new("ESRCH", "kill ESRCH")) };
        }
        let spec = args.first().filter(|s| s.is_object()).ok_or_else(|| NodeError::new("EINVAL", "No command given."))?;
        let timeout = spec["timeout"].as_f64().filter(|t| *t > 0.0).map(|t| Duration::from_secs_f64((t / 1000.0).min(86400.0)));
        let (pid, running) = self.launch(spec, timeout)?;
        match method {
            "run" => Ok(running.collect(&self.cancel)),
            "start" => {
                if !spec["detached"].as_bool().unwrap_or(false) {
                    self.children.lock().unwrap().insert(pid, running);
                }
                Ok(json!(pid))
            }
            _ => Err(NodeError::new("ENOSYS", format!("child_process.{method} is not supported."))),
        }
    }

    fn launch(&self, spec: &Value, timeout: Option<Duration>) -> Result<(u32, Arc<Running>), NodeError> {
        let name = spec["command"].as_str().unwrap_or("");
        if name.is_empty() || name.contains('\0') {
            return Err(NodeError::new("EINVAL", "No command given."));
        }
        let args: Vec<&str> = spec["args"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        self.gate.need(Permission::Programs, &std::iter::once(name).chain(args.iter().copied()).collect::<Vec<_>>().join(" "))?;

        let shell = match &spec["shell"] {
            Value::Bool(true) => Some(default_shell()),
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            _ => None,
        };
        let missing = |what: &str| NodeError::new("ENOENT", format!("spawn {what} ENOENT"));
        let mut command = match shell {
            Some(shell) => {
                let line = std::iter::once(name).chain(args.iter().copied()).collect::<Vec<_>>().join(" ");
                shell_command(&shell, &line).ok_or_else(|| missing(&shell))?
            }
            None => {
                let mut c = Command::new(find_program(name).ok_or_else(|| missing(name))?);
                c.args(&args);
                c
            }
        };
        match spec["cwd"].as_str().filter(|d| !d.is_empty()) {
            Some(dir) => command.current_dir(dir),
            None => command.current_dir(&self.folders.support),
        };
        if let Some(env) = spec["env"].as_object() {
            command.env_clear().envs(env.iter().filter_map(|(k, v)| Some((k, v.as_str()?))));
            // Programs on Windows don't start without these.
            for key in ["SystemRoot", "ComSpec", "PATHEXT"] {
                if let (false, Some(value)) = (env.keys().any(|k| k.eq_ignore_ascii_case(key)), std::env::var_os(key)) {
                    command.env(key, value);
                }
            }
        }
        hide_window(&mut command);

        let redirect = |i: usize| -> Option<Stdio> {
            let id = spec["stdio"].get(i)?.as_i64()? as i32;
            Some(self.files.lock().unwrap().1.get(&id)?.try_clone().ok()?.into())
        };
        let input = spec["input"].as_str().map(|_| bytes(spec.get("input")));
        let (stdin, writes) = match (redirect(0), &input) {
            (Some(file), _) => (file, false),
            (None, Some(_)) => (Stdio::piped(), true),
            (None, None) => (Stdio::null(), false),
        };
        command.stdin(stdin);
        command.stdout(redirect(1).unwrap_or_else(Stdio::piped)).stderr(redirect(2).unwrap_or_else(Stdio::piped));
        let mut child = command.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => missing(name),
            std::io::ErrorKind::PermissionDenied => NodeError::new("EACCES", format!("spawn {name} EACCES")),
            _ => NodeError::new("EIO", format!("Could not run '{name}': {e}")),
        })?;
        if let (true, Some(input), Some(mut pipe)) = (writes, input, child.stdin.take()) {
            // On its own thread: a pipe holds little, and the program may write before it reads.
            std::thread::spawn(move || pipe.write_all(&input));
        }
        let running = Arc::new(Running {
            stdout: Mutex::new(child.stdout.take()),
            stderr: Mutex::new(child.stderr.take()),
            exit: Mutex::default(),
            ended: Condvar::new(),
        });
        let pid = child.id();
        watch(child, timeout, running.clone());
        Ok((pid, running))
    }

    fn child(&self, pid: Option<&Value>) -> Result<(u32, Arc<Running>), String> {
        let pid = pid.and_then(Value::as_u64).unwrap_or(0) as u32;
        let children = self.children.lock().unwrap();
        children.get(&pid).map(|c| (pid, c.clone())).ok_or_else(|| "No running child process with that pid.".into())
    }

    /// The next piece of output, or null at its end. Blocks.
    pub fn read_child(&self, args: &[Value]) -> Result<Value, String> {
        let (_, child) = self.child(args.first())?;
        let mut data = vec![0; 64 << 10];
        let count = if number(args, 1) == Some(2.0) {
            child.stderr.lock().unwrap().as_mut().map_or(0, |p| p.read(&mut data).unwrap_or(0))
        } else {
            child.stdout.lock().unwrap().as_mut().map_or(0, |p| p.read(&mut data).unwrap_or(0))
        };
        Ok(if count == 0 { Value::Null } else { encoded(&data[..count]) })
    }

    /// Blocks until the program ended.
    pub fn wait_child(&self, args: &[Value]) -> Result<Value, String> {
        let (pid, child) = self.child(args.first())?;
        let result = child.collect(&self.cancel);
        self.children.lock().unwrap().remove(&pid);
        Ok(result)
    }
}

fn bad_descriptor(method: &str) -> NodeError {
    NodeError::new("EBADF", format!("EBADF: bad file descriptor, {method}"))
}

impl Running {
    fn collect(self: &Arc<Self>, cancel: &AtomicBool) -> Value {
        fn drain(pipe: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<Vec<u8>> {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut data = Vec::new();
                if let Some(mut pipe) = pipe {
                    let _ = pipe.by_ref().take(OUTPUT_LIMIT as u64).read_to_end(&mut data);
                    // Read on, or a program with more to say would never end.
                    let _ = std::io::copy(&mut pipe, &mut std::io::sink());
                }
                let _ = tx.send(data);
            });
            rx
        }
        let out = drain(self.stdout.lock().unwrap().take());
        let err = drain(self.stderr.lock().unwrap().take());
        let mut exit = self.exit.lock().unwrap();
        while exit.is_none() && !cancel.load(Ordering::Relaxed) {
            exit = self.ended.wait_timeout(exit, Duration::from_millis(100)).unwrap().0;
        }
        let (status, killed) = exit.unwrap_or((None, true));
        drop(exit);
        // A program left running in the background can keep the pipe open after the shell ended.
        let output = |rx: std::sync::mpsc::Receiver<Vec<u8>>| {
            let wait = if cancel.load(Ordering::Relaxed) || killed { Duration::from_millis(200) } else { Duration::from_secs(5) };
            encoded(rx.recv_timeout(wait).unwrap_or_default())
        };
        json!({
            "stdout": output(out),
            "stderr": output(err),
            "status": status.and_then(|s| s.code()).unwrap_or(1),
            "signal": if killed { json!("SIGTERM") } else { Value::Null },
        })
    }
}

fn watch(mut child: Child, timeout: Option<Duration>, running: Arc<Running>) {
    std::thread::spawn(move || {
        let end = timeout.map(|t| Instant::now() + t);
        let mut killed = false;
        let mut pause = Duration::from_millis(2);
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) => {}
                Err(_) => break None,
            }
            if !killed && end.is_some_and(|end| Instant::now() > end) {
                killed = true;
                kill(child.id(), 15);
                let _ = child.kill();
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(Duration::from_millis(50));
        };
        *running.exit.lock().unwrap() = Some((status, killed));
        running.ended.notify_all();
    });
}

#[cfg(windows)]
fn default_shell() -> String {
    std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into())
}
#[cfg(not(windows))]
fn default_shell() -> String {
    "/bin/sh".into()
}

/// As Node does it: cmd gets the line untouched, every other shell gets `-c`.
fn shell_command(shell: &str, line: &str) -> Option<Command> {
    let program = find_program(shell)?;
    let stem = program.file_stem()?.to_string_lossy().to_lowercase();
    let mut command = Command::new(&program);
    if stem == "cmd" {
        #[cfg(windows)]
        std::os::windows::process::CommandExt::raw_arg(&mut command, format!("/d /s /c \"{line}\""));
    } else {
        command.arg("-c").arg(line);
    }
    Some(command)
}

#[cfg(windows)]
pub fn hide_window(command: &mut Command) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::os::windows::process::CommandExt::creation_flags(command, CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub fn hide_window(_: &mut Command) {}

#[cfg(windows)]
fn kill(pid: u32, signal: i32) -> bool {
    crate::win::end_process(pid, signal)
}
#[cfg(not(windows))]
fn kill(pid: u32, signal: i32) -> bool {
    Command::new("kill").arg(format!("-{signal}")).arg(pid.to_string()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// Finds a program the way a command line does. The current folder is never searched.
pub fn find_program(name: &str) -> Option<PathBuf> {
    find_program_in(name, std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))
}

pub fn find_program_in(name: &str, folders: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    let endings: Vec<String> = if cfg!(windows) {
        let known = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let known: Vec<String> = known.split(';').filter(|e| !e.is_empty()).map(str::to_lowercase).collect();
        let lower = name.to_lowercase();
        // A bare `npm` is a shell script next to `npm.cmd`, which Windows can't start.
        if known.iter().any(|e| lower.ends_with(e)) { vec![String::new()] } else { known }
    } else {
        vec![String::new()]
    };
    let try_at = |base: &Path| {
        endings.iter().map(|e| PathBuf::from(format!("{}{e}", base.display()))).find(|p| p.is_file())
    };
    if name.contains(['/', '\\']) {
        return try_at(Path::new(name)).filter(|p| p.is_absolute());
    }
    folders.filter(|f| f.is_absolute()).find_map(|folder| try_at(&folder.join(name)))
}

// ── Facts and small services ──

fn stats(m: &fs::Metadata) -> Value {
    let ms = |t: std::io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    };
    #[cfg(unix)]
    let (mode, uid, gid) = {
        use std::os::unix::fs::MetadataExt;
        (m.mode(), m.uid(), m.gid())
    };
    #[cfg(not(unix))]
    let (mode, uid, gid) = {
        let kind = if m.is_dir() { 0o040000 } else if m.is_symlink() { 0o120000 } else { 0o100000 };
        (kind | if m.permissions().readonly() { 0o444 } else { 0o666 }, 0, 0)
    };
    json!({
        "size": m.len(), "mode": mode, "uid": uid, "gid": gid,
        "mtimeMs": ms(m.modified()), "atimeMs": ms(m.accessed()),
        "ctimeMs": ms(m.modified()), "birthtimeMs": ms(m.created()),
        "_isFile": m.is_file(), "_isDirectory": m.is_dir(), "_isSymbolicLink": m.is_symlink(),
    })
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode & 0o777))
}
/// Windows only has "read-only", which Node maps to the owner's write bit.
#[cfg(not(unix))]
fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    fs::set_permissions(path, permissions)
}

fn machine(method: &str) -> Answer {
    match method {
        "cpus" => {
            let count = std::thread::available_parallelism().map_or(1, |n| n.get());
            let one = json!({ "model": "CPU", "speed": 0, "times": { "user": 0, "nice": 0, "sys": 0, "idle": 0, "irq": 0 } });
            Ok(Value::Array(vec![one; count]))
        }
        "freemem" => Ok(json!(crate::win::memory().1)),
        "uptime" => Ok(json!(crate::win::uptime())),
        // What Node answers on Windows.
        "loadavg" => Ok(json!([0, 0, 0])),
        "networkInterfaces" => Ok(json!([])),
        _ => Err(NodeError::new("ENOSYS", format!("os.{method} is not supported."))),
    }
}

/// Minutes that a named time zone is ahead of UTC at a moment.
fn offset(zone: &str, ms: f64) -> Answer {
    let unknown = || NodeError::new("ERR_INVALID_TIME_ZONE", format!("Unknown time zone '{zone}'."));
    let zone = jiff::tz::TimeZone::get(zone).map_err(|_| unknown())?;
    let at = jiff::Timestamp::from_millisecond(ms as i64).map_err(|_| unknown())?;
    Ok(json!(zone.to_offset(at).seconds() / 60))
}

pub fn fill(buffer: &mut [u8]) -> Result<(), NodeError> {
    getrandom::fill(buffer).map_err(|e| NodeError::new("EIO", format!("No random data: {e}")))
}

fn compression(method: &str, args: &[Value]) -> Answer {
    use flate2::{bufread::*, Compression};
    let data = bytes(args.first());
    let level = Compression::default();
    let mut out = Vec::new();
    let input = &data[..];
    // A small download can unpack to gigabytes.
    let limit = READ_LIMIT + 1;
    let result = match method {
        "gunzip" => MultiGzDecoder::new(input).take(limit).read_to_end(&mut out),
        "inflate" => ZlibDecoder::new(input).take(limit).read_to_end(&mut out),
        "inflateRaw" => DeflateDecoder::new(input).take(limit).read_to_end(&mut out),
        "gzip" => GzEncoder::new(input, level).read_to_end(&mut out),
        "deflate" => ZlibEncoder::new(input, level).read_to_end(&mut out),
        "deflateRaw" => DeflateEncoder::new(input, level).read_to_end(&mut out),
        _ => return Err(NodeError::new("ENOSYS", format!("zlib.{method} is not supported."))),
    };
    result.map_err(|e| NodeError::new("Z_DATA_ERROR", e.to_string()))?;
    if out.len() as u64 > READ_LIMIT {
        return Err(NodeError::new("ERR_BUFFER_TOO_LARGE", "The data is too large to unpack."));
    }
    Ok(encoded(out))
}
