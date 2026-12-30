//! Reads a folder of Raycast script commands into custom commands.
//! Ported from Tinycast: `Tinycast/Features/CustomCommands/Model/RaycastScriptImport.swift` (AGPL-3.0).
//! On Windows the file's extension names the program, since scripts there often have no `#!` line.

use super::{Argument, CustomCommand};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

const HEAD: u64 = 8 * 1024;

#[derive(Default)]
pub struct Scan {
    pub commands: Vec<CustomCommand>,
    /// Script commands that can't run here: the file's name and why.
    pub skipped: Vec<(String, String)>,
}

/// Not recursive. Files that aren't script commands are left out without a word.
pub fn scan(folder: &Path) -> Scan {
    let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    let bash = git_bash();
    let mut found = Scan::default();
    for path in files.iter().filter(|p| p.is_file()) {
        match read(path, bash.as_deref()) {
            Some(Ok(command)) => found.commands.push(command),
            Some(Err(why)) => found.skipped.push((path.file_name().unwrap_or_default().to_string_lossy().into(), why)),
            None => {}
        }
    }
    found
}

fn read(path: &Path, bash: Option<&Path>) -> Option<Result<CustomCommand, String>> {
    let mut head = vec![];
    std::fs::File::open(path).ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    parse(path, &String::from_utf8_lossy(&head), bash)
}

/// The Bash that comes with Git for Windows. The `bash` in System32 is Linux's, which has no `C:\`.
fn git_bash() -> Option<PathBuf> {
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut places: Vec<_> = ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"].iter().filter_map(|n| folder(n)).map(|p| p.join("Git")).collect();
    places.extend(folder("LOCALAPPDATA").map(|p| p.join("Programs").join("Git")));
    // Installed elsewhere, `git` is still found, in Git's `cmd` or `bin` folder.
    let path = std::env::var_os("PATH").unwrap_or_default();
    places.extend(std::env::split_paths(&path).filter(|p| p.is_absolute() && p.join("git.exe").is_file()).filter_map(|p| p.parent().map(Path::to_owned)));
    places.into_iter().map(|p| p.join("bin").join("bash.exe")).find(|p| p.is_file())
}

/// The program a `#!` line names: `#!/usr/bin/env -S python3 -u` means `python3`.
fn shebang(source: &str) -> &str {
    let Some(line) = source.lines().next().and_then(|l| l.strip_prefix("#!")) else { return "" };
    let mut words = line.split_whitespace().map(|w| w.rsplit('/').next().unwrap_or(w));
    match words.next() {
        Some("env") => words.find(|w| !w.starts_with('-') && !w.contains('=')).unwrap_or(""),
        first => first.unwrap_or(""),
    }
}

/// `None` if it isn't a script command, and an error if it is one that can't run here.
fn parse(path: &Path, source: &str, bash: Option<&Path>) -> Option<Result<CustomCommand, String>> {
    let source = source.trim_start_matches('\u{feff}');
    let file = path.to_str()?;
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let batch = matches!(extension.as_str(), "cmd" | "bat");
    let directives = directives(source, batch);
    let name = directives.get("title")?.clone();
    let arguments: Vec<_> = (1..=3).filter_map(|n| argument(directives.get(&format!("argument{n}"))?)).collect();

    let named = shebang(source);
    let kind = match extension.as_str() {
        "ps1" | "cmd" | "bat" | "py" | "rb" | "php" => extension.as_str(),
        "js" | "mjs" => "js",
        _ if named.starts_with("python") => "py",
        "sh" | "bash" if named.is_empty() => "sh",
        _ => match named {
            "node" => "js",
            "ruby" => "rb",
            "php" => "php",
            "sh" | "bash" => "sh",
            // PowerShell only runs files that end in .ps1.
            "" => return Some(Err("nothing says which program runs it".into())),
            other => return Some(Err(format!("needs {other}"))),
        },
    };
    let quoted_file = format!("'{}'", quoted(file));
    // `@args` and `@values` pass the values on, each still one word.
    let command = match kind {
        "ps1" => format!("& {quoted_file} @args"),
        // Command Prompt reads values as code, so one with `&` in it would run.
        "cmd" | "bat" if !arguments.is_empty() => return Some(Err("batch files can't take arguments safely".into())),
        "cmd" | "bat" => format!("& {quoted_file}"),
        "py" => format!("& $python {quoted_file} @values"),
        "js" => format!("& node {quoted_file} @values"),
        "rb" => format!("& ruby {quoted_file} @values"),
        "php" => format!("& php {quoted_file} @values"),
        _ => {
            let Some(bash) = bash.and_then(Path::to_str) else { return Some(Err("needs Git for Windows, which has Bash".into())) };
            format!("& '{}' '{}' @values", quoted(bash), quoted(&file.replace('\\', "/")))
        }
    };
    let on = |key: &str| directives.get(key).is_some_and(|v| v == "true");
    let folder = path.parent().and_then(Path::to_str).unwrap_or("");
    Some(Ok(CustomCommand {
        name,
        command,
        requires_confirmation: on("needsConfirmation"),
        shows_output: directives.get("mode").is_some_and(|m| m == "compact" || m == "fullOutput"),
        arguments,
        working_directory: directives.get("currentDirectoryPath").cloned().unwrap_or_else(|| folder.into()),
        ..CustomCommand::default()
    }))
}

/// PowerShell also ends a '...' string at curly quotes, so those are doubled too.
fn quoted(text: &str) -> String {
    text.chars().flat_map(|c| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) { 2 } else { 1 })).collect()
}

fn argument(text: &str) -> Option<Argument> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let name = value["placeholder"].as_str().filter(|n| !n.is_empty())?;
    Some(Argument { name: name.into(), is_optional: value["optional"].as_bool().unwrap_or(false) })
}

/// The block ends where the code starts. After that `@raycast.` is the script's own text.
fn directives(source: &str, batch: bool) -> HashMap<String, String> {
    // Batch files have comments of their own, often after a first `@echo off`.
    let markers: &[&str] = if batch { &["::", "rem ", "REM ", "Rem ", "@rem ", "@REM "] } else { &["#", "//", "--"] };
    let mut found = HashMap::new();
    for line in source.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if (batch && line.eq_ignore_ascii_case("@echo off")) || line == "<?php" {
            continue;
        }
        let Some(body) = markers.iter().find_map(|m| line.strip_prefix(m)) else { break };
        let Some(field) = body.trim().strip_prefix("@raycast.") else { continue };
        if let Some((key, value)) = field.split_once(char::is_whitespace) {
            if !value.trim().is_empty() {
                found.insert(key.to_owned(), value.trim().to_owned());
            }
        }
    }
    found
}

#[test]
fn raycast_scripts() {
    let source = "# @raycast.title Say hi\n# @raycast.mode fullOutput\n# @raycast.needsConfirmation true\n\
        # @raycast.argument1 {\"type\":\"text\",\"placeholder\":\"Who\",\"optional\":true}\n\nWrite-Host 1\n# @raycast.title No\n";
    let bash = Path::new("/Git/bin/bash.exe");
    let read = |file: &str, source: &str| parse(Path::new(file), source, Some(bash));
    let c = read("/s/it's.ps1", source).unwrap().unwrap();
    assert_eq!(c.command, "& '/s/it''s.ps1' @args");
    assert_eq!((c.name.as_str(), c.working_directory.as_str()), ("Say hi", "/s"));
    assert!(c.shows_output && c.requires_confirmation && c.arguments[0].is_optional);
    assert!(read("/s/a.ps1", "Write-Host 1").is_none() && read("/s/README", "# About").is_none());

    let with = |line: &str| format!("{line}\n{source}");
    for (file, line, command) in [
        ("/s/a.py", "", "& $python '/s/a.py' @values"),
        ("/s/a", "#!/usr/bin/env -S python3 -u", "& $python '/s/a' @values"),
        ("/s/a.mjs", "", "& node '/s/a.mjs' @values"),
        ("/s/a.rb", "#!/usr/bin/ruby", "& ruby '/s/a.rb' @values"),
        ("/s/a.php", "#!/usr/bin/env php\n<?php", "& php '/s/a.php' @values"),
        ("/s/a.sh", "#!/bin/sh -e", "& '/Git/bin/bash.exe' '/s/a.sh' @values"),
        ("/s/a", "#!/bin/bash", "& '/Git/bin/bash.exe' '/s/a' @values"),
    ] {
        assert_eq!(read(file, &with(line)).unwrap().unwrap().command, command);
    }
    assert_eq!(read("/s/a.bat", "@echo off\nrem @raycast.title Hi\necho 1").unwrap().unwrap().command, "& '/s/a.bat'");
    let batch = "@ECHO OFF\r\n:: @raycast.title Hi\r\n:: @raycast.argument1 {\"placeholder\":\"Who\"}\r\necho %1";
    assert!(read("/s/a.cmd", batch).unwrap().unwrap_err().contains("safely"));
    assert_eq!(read("/s/a.sh", &with("#!/bin/zsh")).unwrap().unwrap_err(), "needs zsh");
    assert_eq!(read("/s/a.applescript", &with("#!/usr/bin/osascript")).unwrap().unwrap_err(), "needs osascript");
    assert!(parse(Path::new("/s/a.sh"), source, None).unwrap().unwrap_err().contains("Git"));
}
