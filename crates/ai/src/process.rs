//! Finds and runs commands on this PC without a console window, and ends everything they started.
//! After Tinycast (AGPL-3.0): Core/ExecutableLocator.swift and Features/MCP/Service/MCPStdioTransport.swift
use crate::types::lock;
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const MAX_LINE: u64 = 8 << 20;
const MAX_STDERR: usize = 8 << 10;

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default()
}

/// A full path as it is, or a bare name looked for on PATH and in the places installers use.
pub fn locate(command: &str) -> Option<PathBuf> {
    let command = command.trim().trim_matches('"');
    if command.is_empty() {
        return None;
    }
    let path = Path::new(command);
    if path.components().count() > 1 {
        // A relative path would depend on where Niwcast was started from.
        return path.is_absolute().then(|| candidates(path)).and_then(|c| c.into_iter().find(|p| p.is_file()));
    }
    let from = |name: &str, tail: &str| std::env::var_os(name).map(|v| PathBuf::from(v).join(tail));
    let extra = [
        Some(home().join(".local/bin")),
        Some(home().join(".claude/local")),
        Some(home().join(".bun/bin")),
        Some(home().join(".grok/bin")),
        Some(home().join(".opencode/bin")),
        Some(home().join(".cargo/bin")),
        from("APPDATA", "npm"),
        from("LOCALAPPDATA", "Microsoft/WinGet/Links"),
        from("LOCALAPPDATA", "cursor-agent"),
        from("ProgramFiles", "nodejs"),
    ];
    let on_path = std::env::var_os("PATH").unwrap_or_default();
    let dirs: Vec<PathBuf> = std::env::split_paths(&on_path).chain(extra.into_iter().flatten()).collect();
    dirs.iter().filter(|d| d.is_absolute()).flat_map(|d| candidates(&d.join(command))).find(|p| p.is_file())
}

/// Windows adds the extension itself only for .exe, so the script wrappers npm makes are spelled out.
fn candidates(path: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) || path.extension().is_some_and(|e| ["exe", "cmd", "bat", "com"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
        return vec![path.into()];
    }
    ["exe", "cmd", "bat"]
        .iter()
        .map(|e| {
            let mut name = path.as_os_str().to_owned();
            name.push(format!(".{e}"));
            name.into()
        })
        .collect()
}

#[derive(Default)]
pub struct Spec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub remove_env: Vec<&'static str>,
    pub dir: Option<PathBuf>,
}

pub struct Proc {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    stderr: Arc<Mutex<Vec<u8>>>,
    job: Mutex<Option<tree::Tree>>,
}

/// Starts it. Its output arrives line by line; the channel closes when the output does.
pub fn spawn(spec: &Spec) -> Result<(Arc<Proc>, mpsc::Receiver<String>), String> {
    let mut command = Command::new(&spec.program);
    command.args(&spec.args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command.current_dir(spec.dir.clone().unwrap_or_else(home));
    // The command's own folder comes first on PATH: npm's wrappers look for node beside themselves.
    if let Some(dir) = spec.program.parent() {
        let old = std::env::var_os("PATH").unwrap_or_default();
        if let Ok(path) = std::env::join_paths(std::iter::once(dir.to_path_buf()).chain(std::env::split_paths(&old))) {
            command.env("PATH", path);
        }
    }
    for name in &spec.remove_env {
        command.env_remove(name);
    }
    command.envs(&spec.env);
    tree::prepare(&mut command);
    let mut child = command.spawn().map_err(|e| {
        let name = spec.program.file_name().unwrap_or_default().to_string_lossy();
        match e.kind() {
            std::io::ErrorKind::InvalidInput => format!("{name} can't be given one of its arguments safely."),
            _ => format!("{name} could not be started."),
        }
    })?;
    let job = tree::Tree::of(&child);
    let (stdout, mut errors) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let stderr = Arc::new(Mutex::new(vec![]));
    let tail = stderr.clone();
    thread::spawn(move || {
        let mut buffer = [0; 2048];
        while let Ok(n @ 1..) = errors.read(&mut buffer) {
            let mut tail = lock(&tail);
            tail.extend(&buffer[..n]);
            let extra = tail.len().saturating_sub(MAX_STDERR);
            tail.drain(..extra);
        }
    });
    let (tx, rx) = mpsc::sync_channel(256);
    thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        loop {
            let mut line = vec![];
            match (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(1..) if line.len() < MAX_LINE as usize => {
                    let text = String::from_utf8_lossy(&line).trim().to_string();
                    if !text.is_empty() && tx.send(text).is_err() {
                        return;
                    }
                }
                _ => return,
            }
        }
    });
    let stdin = Mutex::new(child.stdin.take());
    Ok((Arc::new(Proc { child: Mutex::new(child), stdin, stderr, job: Mutex::new(job) }), rx))
}

impl Proc {
    pub fn write(&self, line: &str) -> Result<(), String> {
        let mut stdin = lock(&self.stdin);
        let pipe = stdin.as_mut().ok_or("The command is not running.")?;
        pipe.write_all(line.as_bytes())
            .and_then(|_| pipe.write_all(b"\n"))
            .and_then(|_| pipe.flush())
            .map_err(|_| "The command stopped listening.".into())
    }
    /// The polite way to ask a command to leave.
    pub fn close_input(&self) {
        lock(&self.stdin).take();
    }
    /// Ends it and everything it started.
    pub fn kill(&self) {
        lock(&self.job).take();
        let _ = lock(&self.child).kill();
    }
    /// What it last said on its error output.
    pub fn complaint(&self) -> String {
        String::from_utf8_lossy(&lock(&self.stderr)).trim().to_string()
    }
    /// The exit code, or `None` if it is still running after `wait`.
    pub fn wait(&self, wait: Duration) -> Option<i32> {
        let until = Instant::now() + wait;
        loop {
            if let Ok(Some(status)) = lock(&self.child).try_wait() {
                return Some(status.code().unwrap_or(-1));
            }
            if Instant::now() >= until {
                return None;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        self.kill();
        let _ = lock(&self.child).wait();
    }
}

#[cfg(windows)]
mod tree {
    use std::{
        os::windows::{io::AsRawHandle, process::CommandExt},
        process::{Child, Command},
    };
    use windows::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{JobObjects::*, Threading::CREATE_NO_WINDOW},
    };

    pub fn prepare(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW.0);
    }

    /// Closing the job ends every process in it, also if Niwcast itself crashes.
    pub struct Tree(HANDLE);
    // A job handle belongs to the process, not to a thread.
    unsafe impl Send for Tree {}

    impl Tree {
        pub fn of(child: &Child) -> Option<Self> {
            // SAFETY: the job handle is checked and owned by `Tree`; the child's handle is open for the call.
            unsafe {
                let tree = Tree(CreateJobObjectW(None, None).ok()?);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let size = size_of_val(&limits) as u32;
                SetInformationJobObject(tree.0, JobObjectExtendedLimitInformation, &raw const limits as _, size).ok()?;
                AssignProcessToJobObject(tree.0, HANDLE(child.as_raw_handle())).ok()?;
                Some(tree)
            }
        }
    }
    impl Drop for Tree {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

#[cfg(not(windows))]
mod tree {
    use std::process::{Child, Command};
    pub fn prepare(_: &mut Command) {}
    pub struct Tree;
    impl Tree {
        pub fn of(_: &Child) -> Option<Self> {
            Some(Self)
        }
    }
}
