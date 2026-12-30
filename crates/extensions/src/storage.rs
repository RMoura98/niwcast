//! What Niwcast keeps for each extension: one JSON file each, written whole through a temporary file.
//! Sections follow Tinycast's `Features/Extensions/Service/Runtime/ExtensionStorage.swift` (AGPL-3.0,
//! commit c5328552^). Password preferences and sign-in tokens are not here but with the app's secrets.

use serde_json::{json, Map, Value};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

/// Enough for any cache, and small enough to write in one go.
const SIZE_LIMIT: usize = 32 << 20;

pub struct Storage {
    folder: PathBuf,
    open: Mutex<HashMap<String, Value>>,
}

pub fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let part = path.with_extension("part");
    fs::write(&part, data)?;
    fs::rename(&part, path)
}

impl Storage {
    pub fn new(folder: PathBuf) -> Self {
        let _ = fs::create_dir_all(&folder);
        Self { folder, open: Mutex::default() }
    }

    fn file(&self, extension: &str) -> PathBuf {
        self.folder.join(format!("{extension}.json"))
    }

    fn load(&self, extension: &str) -> Value {
        let path = self.file(extension);
        let Ok(bytes) = fs::read(&path) else { return json!({}) };
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) if v.is_object() => v,
            _ => {
                // Kept beside it, so a damaged file isn't lost by the next write.
                let _ = fs::rename(&path, path.with_extension("damaged"));
                json!({})
            }
        }
    }

    /// Reads one section, an empty object if there is none.
    pub fn section(&self, extension: &str, name: &str) -> Map<String, Value> {
        let mut open = self.open.lock().unwrap();
        let store = open.entry(extension.into()).or_insert_with(|| self.load(extension));
        store[name].as_object().cloned().unwrap_or_default()
    }

    pub fn get(&self, extension: &str, section: &str, key: &str) -> Option<Value> {
        let mut open = self.open.lock().unwrap();
        let store = open.entry(extension.into()).or_insert_with(|| self.load(extension));
        store.get(section)?.get(key).cloned()
    }

    /// Changes one section and saves the file. A change that can't be saved is undone.
    pub fn change(&self, extension: &str, section: &str, edit: impl FnOnce(&mut Map<String, Value>)) -> Result<(), String> {
        let mut open = self.open.lock().unwrap();
        let store = open.entry(extension.into()).or_insert_with(|| self.load(extension));
        let before = store[section].clone();
        let mut now = before.as_object().cloned().unwrap_or_default();
        edit(&mut now);
        if before.as_object() == Some(&now) {
            return Ok(());
        }
        store[section] = Value::Object(now);
        let data = store.to_string();
        let saved = if data.len() > SIZE_LIMIT {
            Err("The extension stored too much data.".into())
        } else {
            write_file(&self.file(extension), data.as_bytes()).map_err(|e| format!("Couldn't save the extension's data: {e}"))
        };
        if saved.is_err() {
            store[section] = before;
        }
        saved
    }

    pub fn set(&self, extension: &str, section: &str, key: &str, value: Option<Value>) -> Result<(), String> {
        self.change(extension, section, |s| match value {
            Some(v) => {
                s.insert(key.into(), v);
            }
            None => {
                s.shift_remove(key);
            }
        })
    }

    /// Puts a copy of everything kept for it into `folder`.
    pub fn copy_to(&self, extension: &str, folder: &Path) {
        let _ = fs::copy(self.file(extension), folder.join("data.json"));
    }

    pub fn forget(&self, extension: &str) {
        self.open.lock().unwrap().remove(extension);
        let _ = fs::remove_file(self.file(extension));
        let _ = fs::remove_file(self.file(extension).with_extension("damaged"));
    }
}
