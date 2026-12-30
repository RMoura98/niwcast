//! Reads a folder of Raycast script commands into custom commands.
//! Ported from Tinycast: `Tinycast/Features/CustomCommands/Model/RaycastScriptImport.swift` (AGPL-3.0).
//! On Windows the file's extension names the program, since scripts there often have no `#!` line.

use super::{Argument, CustomCommand};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

const HEAD: u64 = 8 * 1024;

/// Not recursive. Files that aren't script commands are skipped.
pub fn scan(folder: &Path) -> Vec<CustomCommand> {
    let mut files: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect();
    files.sort();
    files.iter().filter(|p| p.is_file()).filter_map(|p| read(p)).collect()
}

fn read(path: &Path) -> Option<CustomCommand> {
    let mut head = vec![];
    std::fs::File::open(path).ok()?.take(HEAD).read_to_end(&mut head).ok()?;
    parse(path, &String::from_utf8_lossy(&head))
}

fn parse(path: &Path, source: &str) -> Option<CustomCommand> {
    let source = source.trim_start_matches('\u{feff}');
    let file = path.to_str()?;
    let shebang = source.lines().next().unwrap_or("").strip_prefix("#!").unwrap_or("");
    let program = match path.extension()?.to_str()?.to_lowercase().as_str() {
        "ps1" => "",
        "py" => "python ",
        "js" | "mjs" => "node ",
        _ if shebang.contains("python") => "python ",
        _ if shebang.contains("node") => "node ",
        // Shell and AppleScript files have nothing to run them here.
        _ => return None,
    };
    let directives = directives(source);
    let on = |key: &str| directives.get(key).is_some_and(|v| v == "true");
    let folder = path.parent().and_then(Path::to_str).unwrap_or("");
    Some(CustomCommand {
        name: directives.get("title")?.clone(),
        // `@args` passes the values on, each still one word.
        command: format!("& {program}'{}' @args", quoted(file)),
        requires_confirmation: on("needsConfirmation"),
        shows_output: directives.get("mode").is_some_and(|m| m == "compact" || m == "fullOutput"),
        arguments: (1..=3).filter_map(|n| argument(directives.get(&format!("argument{n}"))?)).collect(),
        working_directory: directives.get("currentDirectoryPath").cloned().unwrap_or_else(|| folder.into()),
        ..CustomCommand::default()
    })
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
fn directives(source: &str) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for line in source.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some(body) = ["#", "//", "--"].iter().find_map(|m| line.strip_prefix(m)) else { break };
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
    let c = parse(Path::new("/s/it's.ps1"), source).unwrap();
    assert_eq!(c.command, "& '/s/it''s.ps1' @args");
    assert_eq!((c.name.as_str(), c.working_directory.as_str()), ("Say hi", "/s"));
    assert!(c.shows_output && c.requires_confirmation && c.arguments[0].is_optional);
    assert_eq!(parse(Path::new("/s/a.py"), source).unwrap().command, "& python '/s/a.py' @args");
    assert!(parse(Path::new("/s/a.sh"), &format!("#!/bin/bash\n{source}")).is_none());
    assert!(parse(Path::new("/s/a.ps1"), "Write-Host 1").is_none());
}
