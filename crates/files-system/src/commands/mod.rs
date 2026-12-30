//! Custom commands: the stored list.
//! Ported from Tinycast: `Tinycast/Features/CustomCommands/Model/CustomCommand.swift` (AGPL-3.0).

pub mod import;
pub mod run;

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;

/// What keeps the form short.
pub const MAX_ARGUMENTS: usize = 3;
const DEFAULT_SYMBOL: &str = "code";

/// Values reach the script as `$args`, so what someone types is never read as code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Argument {
    pub name: String,
    pub is_optional: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Shell {
    /// Comes with Windows.
    #[default]
    PowerShell,
    /// Installed separately.
    Pwsh,
    Cmd,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomCommand {
    pub id: String,
    pub name: String,
    pub command: String,
    pub shell: Shell,
    /// Off keeps the command, but nothing offers or runs it.
    pub is_enabled: bool,
    pub shows_in_root_search: bool,
    /// Runs the PowerShell profile first. Off by default, since a heavy one is slow.
    pub loads_shell_environment: bool,
    pub requires_confirmation: bool,
    pub shows_confirmation: bool,
    pub shows_output: bool,
    pub arguments: Vec<Argument>,
    /// `~` stands for the home folder.
    pub working_directory: String,
    pub symbol: String,
}

impl Default for CustomCommand {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            command: String::new(),
            shell: Shell::default(),
            is_enabled: true,
            shows_in_root_search: true,
            loads_shell_environment: false,
            requires_confirmation: false,
            shows_confirmation: false,
            shows_output: false,
            arguments: vec![],
            working_directory: String::new(),
            symbol: DEFAULT_SYMBOL.into(),
        }
    }
}

impl CustomCommand {
    /// Trims everything and says what is wrong.
    fn checked(mut self) -> Result<Self, String> {
        self.name = self.name.trim().to_owned();
        self.command = self.command.trim().to_owned();
        self.working_directory = self.working_directory.trim().to_owned();
        self.symbol = self.symbol.trim().to_owned();
        if self.symbol.is_empty() || self.symbol.len() > 40 {
            self.symbol = DEFAULT_SYMBOL.into();
        }
        for argument in &mut self.arguments {
            argument.name = argument.name.trim().to_owned();
        }
        self.arguments.retain(|a| !a.name.is_empty());
        self.arguments.truncate(MAX_ARGUMENTS);
        if self.name.is_empty() {
            return Err("Enter a name for the command.".into());
        }
        if self.command.is_empty() {
            return Err("Enter a command to run.".into());
        }
        if [&self.name, &self.command, &self.working_directory].iter().any(|t| t.contains('\0')) {
            return Err("Names and commands cannot contain null characters.".into());
        }
        // Command Prompt puts values into the text before reading it, so one with `&` would run as code.
        if self.shell == Shell::Cmd && !self.arguments.is_empty() {
            return Err("Arguments need PowerShell. Command Prompt can't take them safely.".into());
        }
        Ok(self)
    }

    /// `None` while a required value is missing.
    pub fn complete(&self, values: &[String]) -> Option<Vec<String>> {
        self.arguments
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let value = values.get(i).cloned().unwrap_or_default();
                ((a.is_optional || !value.is_empty()) && !value.contains('\0')).then_some(value)
            })
            .collect()
    }
}

pub struct Library {
    file: PathBuf,
    /// The file is there but could not be read, so it must not be replaced.
    unreadable: bool,
    commands: Mutex<Vec<CustomCommand>>,
}

impl Library {
    /// Also says what went wrong. A damaged file is set aside, not overwritten.
    pub fn open(file: PathBuf) -> (Self, Option<String>) {
        let mut problem = None;
        let mut unreadable = false;
        let commands = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice::<Vec<CustomCommand>>(&bytes).unwrap_or_else(|_| {
                let aside = file.with_extension("damaged.json");
                let _ = std::fs::rename(&file, &aside);
                problem = Some("The custom commands file was damaged. It was kept as commands.damaged.json.".into());
                vec![]
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => {
                problem = Some(format!("Custom commands can't be read: {e}"));
                unreadable = true;
                vec![]
            }
        };
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let commands = commands
            .into_iter()
            .filter_map(|c| c.checked().ok())
            .filter(|c| is_id(&c.id) && ids.insert(c.id.clone()) && names.insert(c.name.to_lowercase()))
            .collect();
        (Self { file, unreadable, commands: Mutex::new(commands) }, problem)
    }

    /// By name.
    pub fn all(&self) -> Vec<CustomCommand> {
        let mut all = self.lock().clone();
        all.sort_by_key(|c| c.name.to_lowercase());
        all
    }

    pub fn get(&self, id: &str) -> Option<CustomCommand> {
        self.lock().iter().find(|c| c.id == id).cloned()
    }

    /// Adds a command without an id, and replaces the one with the same id otherwise.
    pub fn save(&self, draft: CustomCommand) -> Result<CustomCommand, String> {
        let mut commands = self.lock();
        let mut next = commands.clone();
        let saved = Self::put(&mut next, draft)?;
        self.store(&next)?;
        *commands = next;
        Ok(saved)
    }

    /// Returns how many were new. Names already in use are skipped.
    pub fn import(&self, drafts: Vec<CustomCommand>) -> Result<usize, String> {
        let mut commands = self.lock();
        let mut next = commands.clone();
        let added = drafts
            .into_iter()
            .filter_map(|d| Self::put(&mut next, CustomCommand { id: String::new(), ..d }).ok())
            .count();
        self.store(&next)?;
        *commands = next;
        Ok(added)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut commands = self.lock();
        let next: Vec<_> = commands.iter().filter(|c| c.id != id).cloned().collect();
        self.store(&next)?;
        *commands = next;
        Ok(())
    }

    fn put(commands: &mut Vec<CustomCommand>, draft: CustomCommand) -> Result<CustomCommand, String> {
        let mut draft = draft.checked()?;
        let name = draft.name.to_lowercase();
        if commands.iter().any(|c| c.id != draft.id && c.name.to_lowercase() == name) {
            return Err("A custom command with this name already exists.".into());
        }
        if draft.id.is_empty() {
            draft.id = new_id(commands);
            commands.push(draft.clone());
        } else {
            let at = commands.iter().position(|c| c.id == draft.id).ok_or("That command was deleted.")?;
            commands[at] = draft.clone();
        }
        Ok(draft)
    }

    /// For backup and sync. An error, never an empty map, when the list was lost: sync would delete it everywhere.
    pub fn export(&self) -> Result<BTreeMap<String, CustomCommand>, String> {
        let commands = self.lock();
        if self.unreadable || (commands.is_empty() && self.file.with_extension("damaged.json").exists()) {
            return Err("The custom commands on this PC can't be read, so they weren't copied.".into());
        }
        Ok(commands.iter().map(|c| (c.id.clone(), c.clone())).collect())
    }

    /// Adds or replaces the command under the id it has on the other PC.
    pub fn put_as(&self, id: &str, draft: CustomCommand) -> Result<(), String> {
        if !is_id(id) {
            return Err("That custom command has no valid id.".into());
        }
        let mut draft = CustomCommand { id: id.to_owned(), ..draft }.checked()?;
        let mut commands = self.lock();
        let mut next = commands.clone();
        next.retain(|c| c.id != id);
        // Two commands made on two PCs can share a name.
        let name = draft.name.clone();
        let mut n = 2;
        while next.iter().any(|c| c.name.to_lowercase() == draft.name.to_lowercase()) {
            draft.name = format!("{name} {n}");
            n += 1;
        }
        next.push(draft);
        self.store(&next)?;
        *commands = next;
        Ok(())
    }

    fn store(&self, commands: &[CustomCommand]) -> Result<(), String> {
        if self.unreadable {
            return Err("The custom commands file can't be read, so nothing was changed. Restart Niwcast to try again.".into());
        }
        let bytes = serde_json::to_vec_pretty(commands).map_err(|e| e.to_string())?;
        crate::store::write(&self.file, &bytes).map_err(|e| format!("The command wasn't saved: {e}"))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<CustomCommand>> {
        self.commands.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn new_id(taken: &[CustomCommand]) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros());
    (now..).map(|n| format!("{n:x}")).find(|id| taken.iter().all(|c| c.id != *id)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(name: &str) -> CustomCommand {
        CustomCommand { name: name.into(), command: "echo hi".into(), ..Default::default() }
    }

    #[test]
    fn library_round_trip() {
        let dir = crate::testing::temp_dir("library");
        let file = dir.join("commands.json");
        let (library, problem) = Library::open(file.clone());
        assert_eq!(problem, None);
        let a = library.save(draft(" Build ")).unwrap();
        assert_eq!(a.name, "Build");
        assert!(library.save(draft("build")).is_err());
        assert!(library.save(draft("")).is_err());
        assert!(library.save(CustomCommand { id: "gone".into(), ..draft("x") }).is_err());
        library.save(CustomCommand { name: "Build all".into(), ..a.clone() }).unwrap();
        assert_eq!(library.import(vec![draft("BUILD ALL"), draft("New")]).unwrap(), 1);
        let (again, _) = Library::open(file.clone());
        assert_eq!(again.all(), library.all());
        assert_eq!(again.get(&a.id).unwrap().name, "Build all");
        again.remove(&a.id).unwrap();
        assert_eq!(again.all().len(), 1);

        std::fs::write(&file, "[{").unwrap();
        let (empty, problem) = Library::open(file);
        assert!(problem.is_some() && empty.all().is_empty());
        assert!(dir.join("commands.damaged.json").exists());
        assert!(empty.export().is_err());
        empty.put_as("abc", draft("Build")).unwrap();
        empty.put_as("def", draft("build")).unwrap();
        empty.put_as("abc", draft("Build")).unwrap();
        assert!(empty.put_as("../x", draft("y")).is_err());
        let names: Vec<_> = empty.export().unwrap().into_values().map(|c| c.name).collect();
        assert_eq!(names, ["Build", "build 2"]);

        // A folder in its place: there, but not readable.
        let blocked = dir.join("blocked.json");
        std::fs::create_dir(&blocked).unwrap();
        let (library, problem) = Library::open(blocked);
        assert!(problem.is_some() && library.export().is_err() && library.save(draft("x")).is_err());
    }

    #[test]
    fn arguments() {
        let arg = |name: &str, is_optional| Argument { name: name.into(), is_optional };
        let c = CustomCommand { arguments: vec![arg("a", false), arg(" ", false), arg("b", true)], ..draft("x") };
        let c = c.checked().unwrap();
        assert_eq!(c.arguments.len(), 2);
        assert_eq!(c.complete(&[]), None);
        assert_eq!(c.complete(&["1".into()]), Some(vec!["1".into(), "".into()]));
        assert!(CustomCommand { shell: Shell::Cmd, ..c }.checked().is_err());
        // Fields missing from an older file get their defaults.
        let old: CustomCommand = serde_json::from_str(r#"{"id":"1","name":"n","command":"c"}"#).unwrap();
        assert!(old.is_enabled && old.shows_in_root_search);
    }
}
