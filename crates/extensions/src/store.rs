//! Finding, building, installing and removing extensions.
//! Ported from Tinycast's `Service/ExtensionInstaller.swift`, `Service/ExtensionCatalog.swift`,
//! `Model/Catalog/ExtensionGitHubSource.swift` and `Model/Catalog/ExtensionPackageManager.swift`
//! (AGPL-3.0, commit c5328552^). The list of extensions comes from the public repository
//! raycast/extensions, not from Raycast's store service.

use crate::{
    manifest::{is_device, Manifest},
    net,
    node::{find_program_in, hide_window},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        LazyLock, Mutex,
    },
    time::{Duration, Instant},
};

// ── The list ──

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listing {
    pub folder: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub author: String,
    pub license: String,
    pub icon: String,
    pub commands: Vec<String>,
    pub categories: Vec<String>,
}

#[derive(Deserialize)]
pub struct Listings {
    pub commit: String,
    pub extensions: Vec<Listing>,
}

/// Made by `tools/catalog.py`: every extension that says it supports Windows.
pub static LISTINGS: LazyLock<Listings> = LazyLock::new(|| {
    let mut json = Vec::new();
    let packed: &[u8] = include_bytes!("catalog.json.gz");
    flate2::read::GzDecoder::new(packed).read_to_end(&mut json).expect("the list is part of the program");
    serde_json::from_slice(&json).expect("the list is part of the program")
});

impl Listing {
    pub fn source(&self) -> GitHub {
        GitHub { owner: "raycast".into(), repository: "extensions".into(), path: format!("extensions/{}", self.folder), at: "HEAD".into() }
    }
}

/// Every word must appear somewhere; matches in the title come first.
pub fn search(query: &str, limit: usize) -> Vec<&'static Listing> {
    let query = query.trim().to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, &Listing)> = LISTINGS
        .extensions
        .iter()
        .filter_map(|l| {
            let title = l.title.to_lowercase();
            if title == query {
                return Some((0, l));
            }
            if title.starts_with(&query) {
                return Some((1, l));
            }
            if words.iter().all(|w| title.contains(w)) {
                return Some((2, l));
            }
            let all = format!("{title} {} {} {} {} {}", l.name, l.author, l.commands.join(" "), l.categories.join(" "), l.description).to_lowercase();
            words.iter().all(|w| all.contains(w)).then_some((3, l))
        })
        .collect();
    found.sort_by_key(|(rank, l)| (*rank, l.title.to_lowercase()));
    found.into_iter().map(|(_, l)| l).take(limit).collect()
}

// ── GitHub ──

/// A repository, or one folder of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GitHub {
    pub owner: String,
    pub repository: String,
    /// Empty for the whole repository.
    pub path: String,
    /// A branch, tag or commit; `HEAD` is the default branch.
    pub at: String,
}

fn escaped(path: &str) -> String {
    path.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

impl GitHub {
    /// `owner/repo`, a clone address, or the `/tree/<ref>/<path>` link a browser copies.
    pub fn parse(text: &str) -> Option<Self> {
        let mut rest = text.trim().split(['?', '#']).next()?;
        for prefix in ["https://", "http://", "git@github.com:", "www.github.com/", "github.com/"] {
            rest = rest.strip_prefix(prefix).unwrap_or(rest);
        }
        let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        let (owner, repository) = (*parts.first()?, parts.get(1)?.trim_end_matches(".git"));
        let fine = |s: &str, more: &str| !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
        if !fine(owner, "-") || !fine(repository, "-_.") || parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
            return None;
        }
        let (at, path) = match parts.get(2) {
            None => ("HEAD".into(), String::new()),
            Some(&"tree") if parts.len() >= 4 => (parts[3].to_owned(), parts[4..].join("/")),
            _ => return None,
        };
        Some(Self { owner: owner.into(), repository: repository.into(), path, at })
    }

    pub fn summary(&self) -> String {
        let place = [&self.owner, &self.repository, &self.path].into_iter().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join("/");
        if self.at == "HEAD" { place } else { format!("{place} at {}", self.at) }
    }

    fn api(&self, rest: &str) -> Result<Value, String> {
        let url = format!("https://api.github.com/repos/{}/{}/{rest}", self.owner, self.repository);
        let data = net::download(&url, "application/vnd.github+json", 32 << 20)?;
        serde_json::from_slice(&data).map_err(|_| "GitHub's answer couldn't be read.".into())
    }

    /// The last commit that changed this folder.
    pub fn version(&self) -> Result<String, String> {
        let list = self.api(&format!("commits?per_page=1&sha={}&path={}", escaped(&self.at).replace('/', "%2F"), escaped(&self.path)))?;
        let sha = list[0]["sha"].as_str().filter(|s| s.len() >= 40 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        sha.map(String::from).ok_or_else(|| "That folder doesn't exist in the repository.".into())
    }

    /// Downloads the folder as it was at one commit, and checks each file against GitHub's own checksum.
    fn download(&self, commit: &str, to: &Path, cancel: &AtomicBool) -> Result<(), String> {
        let mut tree = commit.to_owned();
        for part in self.path.split('/').filter(|p| !p.is_empty()) {
            let level = self.api(&format!("git/trees/{tree}"))?;
            let entry = level["tree"].as_array().into_iter().flatten().find(|e| e["path"] == part && e["type"] == "tree");
            tree = entry.and_then(|e| e["sha"].as_str()).ok_or("That folder doesn't exist in the repository.")?.to_owned();
        }
        let all = self.api(&format!("git/trees/{tree}?recursive=1"))?;
        let mut files = Vec::new();
        let mut size = 0;
        for entry in all["tree"].as_array().into_iter().flatten() {
            let path = entry["path"].as_str().unwrap_or("");
            // Links are left out, and so are the store's screenshots.
            if entry["type"] != "blob" || entry["mode"] == "120000" || path.starts_with("metadata/") {
                continue;
            }
            if !safe_path(path) {
                return Err("The extension has a file name that Windows doesn't allow.".into());
            }
            size += entry["size"].as_u64().unwrap_or(0);
            files.push((path.to_owned(), entry["sha"].as_str().unwrap_or("").to_owned()));
        }
        if all["truncated"].as_bool() == Some(true) || files.len() > 3000 || size > 200 << 20 {
            return Err("The extension is too large. Link to its own folder, not to the whole repository.".into());
        }
        if !files.iter().any(|(p, _)| p == "package.json") {
            return Err("That folder doesn't contain an extension: it has no package.json.".into());
        }
        let next = AtomicUsize::new(0);
        let problem = Mutex::new(None);
        let one = |(path, sha): &(String, String)| -> Result<(), String> {
            let full = if self.path.is_empty() { path.clone() } else { format!("{}/{path}", self.path) };
            let url = format!("https://raw.githubusercontent.com/{}/{}/{commit}/{}", self.owner, self.repository, escaped(&full));
            let data = net::download(&url, "*/*", 64 << 20)?;
            if git_hash(&data) != *sha {
                return Err(format!("{path} arrived damaged. Try again."));
            }
            let target = to.join(path);
            fs::create_dir_all(target.parent().unwrap_or(to)).and_then(|_| fs::write(&target, data)).map_err(|e| format!("Couldn't save {path}: {e}"))
        };
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        if cancel.load(Ordering::Relaxed) || problem.lock().unwrap().is_some() {
                            return;
                        }
                        if let Err(e) = one(file) {
                            problem.lock().unwrap().get_or_insert(e);
                        }
                    }
                });
            }
        });
        match problem.into_inner().unwrap() {
            Some(e) => Err(e),
            None => stopped(cancel),
        }
    }
}

fn git_hash(data: &[u8]) -> String {
    let hash = Sha1::new().chain_update(format!("blob {}\0", data.len())).chain_update(data).finalize();
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

/// A relative path whose every part is an ordinary Windows file name.
fn safe_path(path: &str) -> bool {
    path.len() < 220
        && path.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control)
                && !is_device(part)
        })
}

fn stopped(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) { Err("Stopped.".into()) } else { Ok(()) }
}

// ── Building ──

/// Value and title, in Tinycast's order.
pub const MANAGERS: [(&str, &str); 5] = [("automatic", "Automatic"), ("pnpm", "pnpm"), ("npm", "npm"), ("yarn", "Yarn"), ("bun", "Bun")];

pub struct Tools {
    pub manager: String,
    /// The person's own folders, looked at first.
    pub folders: Vec<PathBuf>,
}

impl Tools {
    fn find(&self, name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let known = [("ProgramFiles", "nodejs"), ("APPDATA", "npm"), ("LOCALAPPDATA", "pnpm"), ("LOCALAPPDATA", r"Volta\bin"), ("USERPROFILE", r".bun\bin")];
        let known = known.iter().filter_map(|(var, folder)| Some(PathBuf::from(std::env::var_os(var)?).join(folder)));
        find_program_in(name, self.folders.iter().cloned().chain(std::env::split_paths(&path)).chain(known))
    }

    pub fn node(&self) -> Option<PathBuf> {
        self.find("node")
    }

    /// The program and its title. Automatic takes the fastest that is there.
    pub fn manager(&self) -> Option<(PathBuf, &'static str)> {
        let order: &[&str] = if self.manager == "automatic" { &["pnpm", "bun", "yarn", "npm"] } else { &[&self.manager] };
        order.iter().find_map(|name| {
            let title = MANAGERS.iter().find(|m| m.0 == *name && m.0 != "automatic")?.1;
            Some((self.find(name)?, title))
        })
    }
}

/// Runs a build tool and returns the end of its output if it fails.
fn run(program: &Path, args: &[&str], folder: &Path, node: &Path, cancel: &AtomicBool) -> Result<(), String> {
    let log_path = folder.with_extension("log");
    let log = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let mut path = vec![node.parent().unwrap_or(Path::new("")).to_path_buf()];
    path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    let mut command = Command::new(program);
    command.args(args).current_dir(folder);
    command.env("PATH", std::env::join_paths(path).map_err(|e| e.to_string())?).env("CI", "1").env("NO_COLOR", "1");
    command.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
    hide_window(&mut command);
    let mut child = command.spawn().map_err(|e| format!("Couldn't start {}: {e}", program.display()))?;
    let end = Instant::now() + Duration::from_secs(300);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break Some(status);
        }
        if Instant::now() > end || cancel.load(Ordering::Relaxed) {
            end_tree(&mut child);
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    stopped(cancel)?;
    match status {
        Some(status) if status.success() => Ok(()),
        Some(_) => {
            let output = fs::read(&log_path).unwrap_or_default();
            let output = String::from_utf8_lossy(&output);
            let lines: Vec<&str> = output.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            Err(lines[lines.len().saturating_sub(6)..].join("\n"))
        }
        None => Err("It took longer than 5 minutes.".into()),
    }
}

/// Ends a program with everything it started.
fn end_tree(child: &mut std::process::Child) {
    if cfg!(windows) {
        let mut command = Command::new("taskkill");
        command.args(["/T", "/F", "/PID", &child.id().to_string()]).stdout(Stdio::null()).stderr(Stdio::null());
        hide_window(&mut command);
        let _ = command.status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Builds source with Raycast's own tool and returns the folder with the result.
fn build(source: &Path, output: &Path, tools: &Tools, cancel: &AtomicBool, say: &dyn Fn(String)) -> Result<(), String> {
    let node = tools.node().ok_or("Building an extension needs Node.js, which isn't installed. You can get it from nodejs.org.")?;
    let (manager, title) = tools.manager().ok_or("No package manager was found. Install Node.js, which includes npm.")?;
    let manifest: Value = fs::read(source.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("Couldn't read package.json.")?;
    let api = manifest["dependencies"]["@raycast/api"].as_str().unwrap_or("");
    // A version, not an address: this package is the build tool that is about to run.
    if !api.starts_with(|c: char| c.is_ascii_digit() || "^~>=*".contains(c)) && api != "latest" {
        return Err("The extension doesn't use the usual build tool.".into());
    }
    // Files that would let the download steer or replace the package manager.
    for name in [".npmrc", ".yarnrc", ".yarnrc.yml", ".pnpmfile.cjs", ".pnpmfile.mjs", "bunfig.toml", ".yarn"] {
        let path = source.join(name);
        let _ = if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) };
    }
    say(format!("Installing dependencies with {title}…"));
    let mut args = vec!["install", "--ignore-scripts"];
    if title == "npm" {
        args.extend(["--no-audit", "--no-fund"]);
    }
    run(&manager, &args, source, &node, cancel).map_err(|e| format!("Installing its dependencies failed.\n{e}"))?;
    say("Building…".into());
    let ray = source.join("node_modules/@raycast/api/bin/run.js");
    if !ray.is_file() {
        return Err("The extension doesn't use the usual build tool.".into());
    }
    let (ray, out) = (ray.to_string_lossy().into_owned(), output.to_string_lossy().into_owned());
    let attempt = |kind| run(&node, &[&ray, "build", "-e", kind, "-o", &out, "--non-interactive"], source, &node, cancel);
    // `dist` also checks types and compiles helper programs; `dev` leaves both out.
    attempt("dist").or_else(|first| {
        stopped(cancel)?;
        let _ = fs::remove_dir_all(output);
        attempt("dev").map_err(|_| format!("Building failed.\n{first}"))
    })
}

// ── Installing ──

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", tag = "kind", content = "value")]
pub enum Source {
    GitHub(GitHub),
    Folder(PathBuf),
}

pub struct Prepared {
    pub manifest: Manifest,
    pub folder: PathBuf,
    /// The commit, for telling later whether there is an update.
    pub version: Option<String>,
    /// Holds the download and its build until the copy is made.
    _workspace: Option<Workspace>,
}

struct Workspace(PathBuf);
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Everything up to the point where the extension would replace an installed one.
pub fn prepare(source: &Source, scratch: &Path, tools: &Tools, cancel: &AtomicBool, say: &dyn Fn(String)) -> Result<Prepared, String> {
    let ready = |folder: PathBuf, version, workspace| {
        let manifest = check(&folder)?;
        Ok(Prepared { manifest, folder, version, _workspace: workspace })
    };
    let workspace = || -> Result<Workspace, String> {
        // Short, because Windows has a limit on path lengths and node_modules is deep.
        let mut id = [0u8; 4];
        crate::node::fill(&mut id).map_err(|e| e.message)?;
        let workspace = Workspace(scratch.join(format!("b{:08x}", u32::from_le_bytes(id))));
        fs::create_dir_all(workspace.0.join("s")).map_err(|e| format!("Couldn't make a folder for the build: {e}"))?;
        Ok(workspace)
    };
    let from_source = |workspace: Workspace, version| {
        let (checkout, output) = (workspace.0.join("s"), workspace.0.join("o"));
        let manifest = Manifest::load(&checkout)?;
        if !manifest.for_windows() {
            return Err(format!("{} doesn't support Windows.", manifest.title));
        }
        build(&checkout, &output, tools, cancel, say)?;
        // `dev` builds may leave these out.
        if !output.join("package.json").exists() {
            fs::copy(checkout.join("package.json"), output.join("package.json")).map_err(|e| e.to_string())?;
        }
        if !output.join("assets").exists() && checkout.join("assets").is_dir() {
            copy_folder(&checkout.join("assets"), &output.join("assets"), &[]).map_err(|e| e.to_string())?;
        }
        ready(output, version, Some(workspace))
    };
    match source {
        Source::Folder(folder) if is_source(folder) => {
            let workspace = workspace()?;
            // A copy, so that building changes nothing in the person's own folder.
            copy_folder(folder, &workspace.0.join("s"), &["node_modules", ".git"]).map_err(|e| format!("Couldn't copy the folder: {e}"))?;
            from_source(workspace, None)
        }
        Source::Folder(folder) => ready(folder.clone(), None, None),
        Source::GitHub(place) => {
            let workspace = workspace()?;
            say("Downloading…".into());
            let version = place.version()?;
            place.download(&version, &workspace.0.join("s"), cancel)?;
            from_source(workspace, Some(version))
        }
    }
}

/// Source that still has to be built.
pub fn is_source(folder: &Path) -> bool {
    folder.join("src").is_dir() && Manifest::load(folder).is_ok_and(|m| !built(&m, folder))
}

fn built(manifest: &Manifest, folder: &Path) -> bool {
    manifest.commands.iter().any(|c| folder.join(format!("{}.js", c.name)).is_file())
}

/// An extension that is built and says it runs on Windows.
pub fn check(folder: &Path) -> Result<Manifest, String> {
    let manifest = Manifest::load(folder)?;
    if !manifest.for_windows() {
        return Err(format!("{} doesn't support Windows.", manifest.title));
    }
    if !built(&manifest, folder) {
        return Err(format!("{} isn't built yet. Run its build command first, then add the folder again.", manifest.title));
    }
    Ok(manifest)
}

/// Copies files and folders, never links.
fn copy_folder(from: &Path, to: &Path, skip: &[&str]) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if skip.iter().any(|s| entry.file_name() == *s) {
            continue;
        }
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &target, &[])?;
        } else if kind.is_file() && !entry.file_name().to_string_lossy().ends_with(".map") {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Puts a prepared extension in place. The old version stays until the new one is complete.
pub fn install(prepared: &Prepared, root: &Path) -> Result<PathBuf, String> {
    let name = &prepared.manifest.name;
    let (staging, old, target) = (root.join(format!(".new-{name}")), root.join(format!(".old-{name}")), root.join(name));
    let copy = || -> std::io::Result<()> {
        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_dir_all(&old);
        fs::create_dir_all(&staging)?;
        fs::copy(prepared.folder.join("package.json"), staging.join("package.json"))?;
        for command in &prepared.manifest.commands {
            let file = format!("{}.js", command.name);
            if prepared.folder.join(&file).is_file() {
                fs::copy(prepared.folder.join(&file), staging.join(&file))?;
            }
        }
        for folder in ["assets", "node_modules"] {
            if prepared.folder.join(folder).is_dir() {
                copy_folder(&prepared.folder.join(folder), &staging.join(folder), &[])?;
            }
        }
        if target.exists() {
            fs::rename(&target, &old)?;
        }
        fs::rename(&staging, &target).inspect_err(|_| {
            let _ = fs::rename(&old, &target);
        })
    };
    let result = copy().map_err(|e| format!("Couldn't install the extension: {e}"));
    let _ = fs::remove_dir_all(&staging);
    if result.is_ok() {
        let _ = fs::remove_dir_all(&old);
    }
    result.map(|_| target)
}

/// Built extensions a Raycast install on this PC holds.
pub fn from_raycast() -> Vec<(PathBuf, Manifest)> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_default();
    let mut found: Vec<(PathBuf, Manifest)> = Vec::new();
    for root in [".config/raycast/extensions", ".config/raycast-x/extensions"] {
        for entry in fs::read_dir(home.join(root)).into_iter().flatten().flatten() {
            if let Ok(manifest) = check(&entry.path()) {
                if !found.iter().any(|(_, m)| m.name == manifest.name) {
                    found.push((entry.path(), manifest));
                }
            }
        }
    }
    found.sort_by_key(|(_, m)| m.title.to_lowercase());
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_addresses() {
        let folder = GitHub::parse("https://github.com/raycast/extensions/tree/main/extensions/base64/?tab=x").unwrap();
        assert_eq!((folder.owner.as_str(), folder.at.as_str(), folder.path.as_str()), ("raycast", "main", "extensions/base64"));
        assert_eq!(GitHub::parse("git@github.com:a/b.git").unwrap().summary(), "a/b");
        for bad in ["", "a", "https://evil.com/a/b/c", "a/b/blob/main/x", "a/../b", "a/b/tree/main/../../c", "a b/c"] {
            assert_eq!(GitHub::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn file_names_windows_would_misread_are_refused() {
        assert!(safe_path("src/a-b (1).tsx"));
        for bad in ["../a", "a/../b", "/a", "a\\b", "c:x", "nul", "src/con.js", "a.", "a /b", "a:stream", "", "a//b"] {
            assert!(!safe_path(bad), "{bad}");
        }
        assert_eq!(git_hash(b""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn the_list_is_there_and_searchable() {
        assert!(LISTINGS.extensions.len() > 1000);
        assert_eq!(search("hacker news", 5)[0].folder, "hacker-news");
        assert!(search("zzzz nothing", 5).is_empty());
        assert!(LISTINGS.extensions.iter().all(|l| safe_path(&l.folder)));
    }
}
