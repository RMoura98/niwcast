//! Runs a custom command without a console window and collects what it prints.
//! The contract follows Tinycast's `Tinycast/Features/CustomCommands/Service/ShellCommandRunner.swift`
//! (AGPL-3.0): values are passed as arguments and never put into the text, input is empty, and a command
//! ends early only when someone stops it.

use super::{CustomCommand, Shell};
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Older output is dropped past this.
const MAX_LOG: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum State {
    Running,
    Succeeded,
    Failed,
    Stopped,
}

/// The whole picture, for a view that has just opened.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub run: u64,
    pub command_id: String,
    pub name: String,
    pub command: String,
    pub state: State,
    pub exit_code: Option<i32>,
    pub millis: u64,
    /// Grows with every change, so a view knows if it missed one.
    pub revision: u64,
    pub log: String,
}

pub struct Run {
    pub values: Vec<String>,
    started: Instant,
    inner: Mutex<Snapshot>,
    process: Mutex<Option<process::Group>>,
}

pub enum Event<'a> {
    /// New text, with the revision it leads to. `trimmed` means the start of the log is gone.
    Output { run: u64, text: &'a str, revision: u64, trimmed: bool },
    Done(Snapshot),
}

impl Run {
    pub fn snapshot(&self) -> Snapshot {
        let mut s = self.lock().clone();
        if s.state == State::Running {
            s.millis = self.started.elapsed().as_millis() as u64;
        }
        s
    }

    /// Ends the command and everything it started.
    pub fn stop(&self) {
        let process = self.process.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(group) = process.as_ref() {
            let mut s = self.lock();
            if s.state == State::Running {
                s.state = State::Stopped;
                drop(s);
                group.kill();
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Snapshot> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, text: &str, tell: &dyn Fn(Event)) {
        let mut s = self.lock();
        s.log.push_str(text);
        let trimmed = s.log.len() > MAX_LOG;
        if trimmed {
            let cut = (s.log.len() - MAX_LOG * 3 / 4..).find(|i| s.log.is_char_boundary(*i)).unwrap_or(0);
            // From a whole line on, so no colour code is cut in two.
            let cut = s.log[cut..].find('\n').map_or(cut, |i| cut + i + 1);
            s.log.drain(..cut);
        }
        s.revision += 1;
        let (run, revision) = (s.run, s.revision);
        drop(s);
        tell(Event::Output { run, text, revision, trimmed });
    }
}

/// Starts it and returns at once. `tell` is called from another thread.
pub fn start(
    command: &CustomCommand,
    values: Vec<String>,
    home: &str,
    tell: impl Fn(Event) + Send + 'static,
) -> Result<Arc<Run>, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, SeqCst);
    let folder = crate::files::policy::expand(
        if command.working_directory.is_empty() { "~" } else { &command.working_directory },
        home,
    );
    // Running somewhere unexpected is worse than not running.
    if !Path::new(&folder).is_dir() {
        return Err(format!("The folder {folder} doesn't exist."));
    }
    let script = Script::write(command, id)?;
    let (mut reader, writer) = std::io::pipe().map_err(|e| e.to_string())?;
    let mut process = script.process(command, &values);
    process.current_dir(folder).env("NIWCAST", "1").env("PYTHONUNBUFFERED", "1").env("PYTHONIOENCODING", "utf-8");
    // One pipe for both, so errors stay in order with the rest.
    let errors = writer.try_clone().map_err(|e| e.to_string())?;
    process.stdin(Stdio::null()).stdout(writer).stderr(errors);
    let (mut child, group) = process::spawn(&mut process).map_err(|e| format!("{} didn't start: {e}", command.name))?;
    // Our copies of the writing end, or reading would never finish.
    drop(process);

    let run = Arc::new(Run {
        values,
        started: Instant::now(),
        process: Mutex::new(Some(group)),
        inner: Mutex::new(Snapshot {
            run: id,
            command_id: command.id.clone(),
            name: command.name.clone(),
            command: command.command.clone(),
            state: State::Running,
            exit_code: None,
            millis: 0,
            revision: 0,
            log: String::new(),
        }),
    });
    let shared = run.clone();
    std::thread::spawn(move || {
        let run = shared.clone();
        // Behind a lock, so "done" is never told in the middle of some output.
        let tell = Arc::new(Mutex::new(tell));
        let tell_output = tell.clone();
        let (closed_tx, closed_rx) = std::sync::mpsc::channel::<()>();
        // Never joined: a program left running in the background may hold the pipe open.
        std::thread::spawn(move || {
            let mut buffer = [0u8; 16 * 1024];
            let mut text = Decoder::default();
            while let Ok(n @ 1..) = reader.read(&mut buffer) {
                let new = text.push(&buffer[..n]);
                if !new.is_empty() {
                    shared.add(&new, &|e| tell_output.lock().unwrap_or_else(|e| e.into_inner())(e));
                }
            }
            drop(closed_tx);
        });
        let status = child.wait();
        let _ = closed_rx.recv_timeout(std::time::Duration::from_millis(500));
        drop(script);
        *run.process.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let done = {
            let mut s = run.lock();
            s.millis = run.started.elapsed().as_millis() as u64;
            s.exit_code = status.ok().and_then(|s| s.code());
            if s.state == State::Running {
                s.state = if s.exit_code == Some(0) { State::Succeeded } else { State::Failed };
            }
            s.revision += 1;
            s.clone()
        };
        tell.lock().unwrap_or_else(|e| e.into_inner())(Event::Done(done));
    });
    Ok(run)
}

/// The log as it reads on screen: without colours, and with only the last state of a line that was redrawn.
/// `output.js` draws it by the same rules.
pub fn plain(log: &str) -> String {
    let mut out = String::new();
    for line in log.split_inclusive('\n') {
        let (text, end) = line.strip_suffix('\n').map_or((line, ""), |l| (l, "\n"));
        let text = text.trim_end_matches('\r');
        let mut parts = text[text.rfind('\r').map_or(0, |i| i + 1)..].split('\u{1b}');
        out.push_str(parts.next().unwrap_or(""));
        for part in parts {
            out.push_str(part.split_once('m').map_or("", |p| p.1));
        }
        out.push_str(end);
    }
    out
}

/// What a finished command has to say in one line.
pub fn last_line(text: &str) -> Option<&str> {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty())
}

/// The end of a long text, from a whole line on.
pub fn tail(text: &str, limit: usize) -> &str {
    let text = text.trim();
    if text.len() <= limit {
        return text;
    }
    let from = (text.len() - limit..).find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let end = &text[from..];
    end.split_once('\n').map_or(end, |e| e.1)
}

/// The command's text in files of its own, deleted afterwards. As a file it needs no quoting at all.
struct Script {
    folder: PathBuf,
}

/// Runs the real script with UTF-8 output. The profile's own output settings can't undo it.
const WRAPPER: &str = "try { [Console]::OutputEncoding = $OutputEncoding = New-Object System.Text.UTF8Encoding $false } catch {}\r\n\
    $global:LASTEXITCODE = 0\r\n\
    & (Join-Path $PSScriptRoot 'command.ps1') @args\r\n\
    if ($global:NiwcastOk) { exit 0 }\r\n\
    if ($global:NiwcastOk -eq $false -and $LASTEXITCODE -eq 0 -and $Error.Count -and \
        $Error[0].FullyQualifiedErrorId -eq 'CommandNotFoundException') { exit 127 }\r\n\
    if ($global:NiwcastOk -eq $false -and $LASTEXITCODE -eq 0) { exit 1 }\r\n\
    exit $LASTEXITCODE\r\n";
/// Follows the command, on a line of its own. As in other shells, the last step decides whether it worked.
/// Not reached after `exit`, whose code then counts.
const LAST: &str = "\r\n$global:NiwcastOk = $?";
/// What other shells answer when a command isn't found. PowerShell has no code of its own for it.
pub const NOT_FOUND: i32 = 127;
/// `@values` in a command: the same values as `@args`, for programs that aren't PowerShell. Before 7.3 PowerShell
/// drops empty values and breaks quotes on the way to them, so there each value is quoted as Windows programs read it.
const VALUES: &str = r#"$global:values = $args
if ($PSNativeCommandArgumentPassing -notin 'Windows', 'Standard') {
  $global:values = @($args | ForEach-Object { '"' + ("$_" -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"' })
}
"#;
/// `$python` in a command. Without Python, `python` is often only a link to the Microsoft Store.
const PYTHON: &str = r#"$global:python = 'python'
$NiwcastFound = Get-Command python -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
if ((-not $NiwcastFound -or $NiwcastFound.Source -like '*\WindowsApps\*') -and (Get-Command py -CommandType Application -ErrorAction SilentlyContinue)) {
  $global:python = 'py'
}
"#;

impl Script {
    fn write(command: &CustomCommand, id: u64) -> Result<Self, String> {
        let folder = std::env::temp_dir().join(format!("niwcast-{}-{id}", std::process::id()));
        // `create_dir` fails if someone else made it first.
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir(&folder).map_err(|e| format!("The command couldn't be prepared: {e}"))?;
        let script = Self { folder };
        // Windows PowerShell reads a script without this mark in the old code page.
        let bom = |text: &str| format!("\u{feff}{text}\r\n");
        let files = match command.shell {
            Shell::Cmd => vec![("command.cmd", format!("@echo off\r\nchcp 65001 >nul\r\n{}\r\n", crlf(&command.command)))],
            _ => {
                let mut run = String::new();
                for (word, text) in [("@values", VALUES), ("$python", PYTHON)] {
                    if command.command.contains(word) {
                        run.push_str(&crlf(text));
                    }
                }
                run.push_str(WRAPPER);
                vec![("command.ps1", bom(&format!("{}{LAST}", command.command))), ("run.ps1", bom(&run))]
            }
        };
        for (name, text) in files {
            std::fs::write(script.folder.join(name), text).map_err(|e| format!("The command couldn't be prepared: {e}"))?;
        }
        Ok(script)
    }

    fn process(&self, command: &CustomCommand, values: &[String]) -> Command {
        if command.shell == Shell::Cmd {
            let mut p = Command::new(system_program("cmd.exe"));
            p.args(["/d", "/c"]).arg(self.folder.join("command.cmd"));
            return p;
        }
        let mut p = Command::new(match command.shell {
            Shell::Pwsh => std::env::var_os("NIWCAST_TEST_PWSH").map_or("pwsh".into(), PathBuf::from),
            _ => system_program(r"WindowsPowerShell\v1.0\powershell.exe"),
        });
        p.args(["-NoLogo", "-NonInteractive"]);
        if !command.loads_shell_environment {
            p.arg("-NoProfile");
        }
        // For this one file, which Niwcast just wrote. The PC's own policy doesn't change.
        p.args(["-ExecutionPolicy", "Bypass", "-File"]).arg(self.folder.join("run.ps1")).args(values);
        p
    }
}

fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// By full path, so a program of the same name elsewhere can't take its place.
fn system_program(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32").join(name)
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// UTF-8 that may be cut anywhere. Of a terminal's codes only whole colours and `\r` are kept.
#[derive(Default)]
struct Decoder {
    held: Vec<u8>,
    code: String,
    escape: Escape,
}

#[derive(Default, PartialEq)]
enum Escape {
    #[default]
    None,
    Start,
    Csi,
    Osc,
    OscEnd,
}

impl Decoder {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.held.extend(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.held) {
                Ok(text) => {
                    out.push_str(text);
                    self.held.clear();
                    break;
                }
                Err(e) => {
                    let good = e.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&self.held[..good]));
                    match e.error_len() {
                        Some(bad) => {
                            out.push('\u{fffd}');
                            self.held.drain(..good + bad);
                        }
                        // The rest of this character comes with the next read.
                        None => {
                            self.held.drain(..good);
                            break;
                        }
                    }
                }
            }
        }
        let mut kept = String::with_capacity(out.len());
        for c in out.chars() {
            if self.keep(c) {
                kept.push(c);
            } else if c == 'm' && self.code.ends_with('m') {
                kept.push_str("\u{1b}[");
                kept.push_str(&std::mem::take(&mut self.code));
            }
        }
        kept
    }

    fn keep(&mut self, c: char) -> bool {
        match (&self.escape, c) {
            (Escape::Start, _) => self.code.clear(),
            (Escape::Csi, '0'..='9' | ';' | 'm') if self.code.len() < 40 => self.code.push(c),
            // Something else than a colour. This mark keeps it from ending like one.
            (Escape::Csi, _) => self.code = " ".repeat(40),
            _ => {}
        }
        self.escape = match (&self.escape, c) {
            (Escape::None, '\u{1b}') => Escape::Start,
            (Escape::None, _) => return matches!(c, '\n' | '\r' | '\t') || !c.is_control(),
            (Escape::Start, '[') => Escape::Csi,
            (Escape::Start, ']') => Escape::Osc,
            (Escape::Csi, '\u{40}'..='\u{7e}') | (Escape::Osc, '\u{7}') => Escape::None,
            (Escape::Csi, _) => Escape::Csi,
            (Escape::Osc, '\u{1b}') => Escape::OscEnd,
            (Escape::Osc, _) => Escape::Osc,
            (Escape::Start | Escape::OscEnd, _) => Escape::None,
        };
        false
    }
}

/// A child process together with everything it starts.
#[cfg(windows)]
mod process {
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::process::{Child, Command};
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;

    /// A Windows job. Closing the handle leaves the processes running.
    pub struct Group(HANDLE);
    // SAFETY: a job handle can be used from any thread.
    unsafe impl Send for Group {}

    impl Group {
        pub fn kill(&self) {
            // SAFETY: the handle is open until Drop.
            let _ = unsafe { TerminateJobObject(self.0, 1) };
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            // SAFETY: closed once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    pub fn spawn(command: &mut Command) -> std::io::Result<(Child, Group)> {
        // SAFETY: a new job without a name.
        let group = Group(unsafe { CreateJobObjectW(None, None) }?);
        let child = command.creation_flags(CREATE_NO_WINDOW.0).spawn()?;
        // PowerShell takes far longer to start its first program than this takes.
        // SAFETY: both handles are open.
        unsafe { AssignProcessToJobObject(group.0, HANDLE(child.as_raw_handle())) }?;
        Ok((child, group))
    }
}

#[cfg(not(windows))]
mod process {
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};

    pub struct Group(u32);

    impl Group {
        pub fn kill(&self) {
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", self.0)]).status();
        }
    }

    pub fn spawn(command: &mut Command) -> std::io::Result<(Child, Group)> {
        let child = command.process_group(0).spawn()?;
        let group = Group(child.id());
        Ok((child, group))
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn decoder() {
        let mut d = Decoder::default();
        let euro = "€".as_bytes();
        assert_eq!(d.push(&euro[..1]), "");
        assert_eq!(d.push(&[&euro[1..], b"\xff!"].concat()), "€\u{fffd}!");
        assert_eq!(d.push(b"\x1b[31mred\x1b"), "\x1b[31mred");
        assert_eq!(d.push(b"[0m\r\n\x1b]0;title\x07x"), "\x1b[0m\r\nx");
        assert_eq!(d.push(b"\x1b[2K\x1b[?25l\x1b[1;3"), "");
        assert_eq!(d.push(b"2m!\x1b[?1m."), "\x1b[1;32m!.");
    }

    #[test]
    fn plain_text() {
        assert_eq!(plain("\x1b[31mred\x1b[0m\r\n10%\r50%\r\nup \x1b[1mm\r"), "red\n50%\nup m");
        assert_eq!(last_line("a\nb \n\n"), Some("b"));
        assert_eq!((tail("one\ntwo\nthree\n", 8), tail("é", 1), tail(" x ", 9)), ("three", "", "x"));
    }

    /// These need PowerShell 7: set NIWCAST_TEST_PWSH to its path. On Windows they use the built-in one.
    pub fn shell() -> Option<Shell> {
        if std::env::var_os("NIWCAST_TEST_PWSH").is_some() {
            Some(Shell::Pwsh)
        } else {
            // Wine has an empty stand-in for powershell.exe, without this file beside it.
            (cfg!(windows) && system_program(r"WindowsPowerShell\v1.0\types.ps1xml").exists())
                .then_some(Shell::PowerShell)
        }
    }

    fn run(text: &str, values: &[&str], stop_after: Option<&str>) -> Option<Snapshot> {
        let Some(shell) = shell() else {
            eprintln!("skipped: no PowerShell here");
            return None;
        };
        let command = CustomCommand { name: "t".into(), command: text.into(), shell, ..Default::default() };
        let (tx, rx) = std::sync::mpsc::channel();
        let home = std::env::temp_dir();
        let run = start(&command, values.iter().map(|v| v.to_string()).collect(), home.to_str().unwrap(), move |e| {
            let _ = tx.send(match e {
                Event::Output { text, .. } => Err(text.to_owned()),
                Event::Done(s) => Ok(s),
            });
        })
        .unwrap();
        loop {
            match rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap() {
                Ok(done) => return Some(done),
                Err(text) if stop_after.is_some_and(|s| text.contains(s)) => run.stop(),
                Err(_) => {}
            }
        }
    }

    #[test]
    fn values_are_data() {
        let nasty = "a b; Write-Output HACKED $(1+1) `n \"q\" 'x' & |";
        let Some(done) = run("foreach ($a in $args) { \"[$a]\" }; \"ü $($args.Count)\"", &[nasty, "", "é"], None) else { return };
        assert_eq!(done.log.replace('\r', ""), format!("[{nasty}]\n[]\n[é]\nü 3\n"));
        assert_eq!((done.state, done.exit_code), (State::Succeeded, Some(0)));
    }

    /// `sh` stands for any program that isn't PowerShell. `Legacy` is how every PowerShell before 7.3 passes values.
    #[test]
    #[cfg(unix)]
    fn values_reach_other_programs() {
        // No `*`: only outside Windows does PowerShell turn that into file names.
        let list = ["", "a b", "say \"hi\"", r"C:\a b\", r#"\"x\\"#, "$HOME; `n", "é"];
        let script = crate::testing::temp_dir("sh").join("list.sh");
        std::fs::write(&script, "for a; do printf '[%s]' \"$a\"; done").unwrap();
        for old in ["", "$PSNativeCommandArgumentPassing = 'Legacy'\n"] {
            // After choosing the old way, the wrapper's lines have to run again.
            let again = if old.is_empty() { "" } else { VALUES };
            let Some(done) = run(&format!("{old}{again}& /bin/sh '{}' @values", script.display()), &list, None) else { return };
            assert_eq!(done.log, list.map(|v| format!("[{v}]")).concat(), "{old}");
        }
    }

    #[test]
    fn exit_codes() {
        for (text, code) in [("exit 3", 3), ("throw 'no'", 1), ("'x'; exit 0", 0), ("nosuchprogram", 127), ("nosuchprogram; 'x' # y", 0)] {
            let Some(done) = run(text, &[], None) else { return };
            assert_eq!(done.exit_code, Some(code), "{text}: {}", done.log);
        }
    }

    #[test]
    fn output_is_live_and_stop_works() {
        let start = Instant::now();
        let Some(done) = run("Write-Output one; Start-Sleep 30; Write-Output two", &[], Some("one")) else { return };
        assert!(start.elapsed().as_secs() < 25 && done.state == State::Stopped);
        assert_eq!(last_line(&done.log), Some("one"));
    }

    #[test]
    fn missing_folder_is_an_error() {
        let command = CustomCommand { working_directory: "/no/such/folder".into(), ..Default::default() };
        assert!(start(&command, vec![], "/", |_| {}).is_err());
    }
}
