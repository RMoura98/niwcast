//! The quicklinks file. Follows Tinycast's Features/Quicklinks/Model/{QuicklinkStore,QuicklinkArchive}.swift,
//! as a JSON file instead of a database.
use niwcast_core::quicklinks::{Quicklink, QuicklinkLibrary};
use niwcast_feature::Result;
use serde_json::{json, Value};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const LARGEST: u64 = 5 * 1024 * 1024;

pub struct Store {
    path: PathBuf,
    pub library: QuicklinkLibrary,
    /// The file is there but can't be read. It stays as it is until the first change, which keeps a copy.
    pub problem: Option<String>,
}

impl Store {
    pub fn open(folder: &Path) -> Self {
        let path = folder.join("quicklinks.json");
        let mut store = Self { path, library: QuicklinkLibrary::default(), problem: None };
        let read = match fs::read_to_string(&store.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                store.library = QuicklinkLibrary::starter();
                store.problem = store.save().err();
                return store;
            }
            Err(e) => Err(e.to_string()),
            Ok(text) => {
                let text = text.trim_start_matches('\u{feff}');
                QuicklinkLibrary::from_json(text).map(|library| (rows(text), library)).map_err(|e| e.to_string())
            }
        };
        match read {
            Ok((rows, library)) => {
                // The next save would lose what couldn't be used, so it is kept beside the file.
                if library.links().len() < rows {
                    let _ = fs::copy(&store.path, store.beside("incomplete"));
                }
                store.library = library;
            }
            Err(e) => store.problem = Some(format!("Your quicklinks couldn't be read: {e}")),
        }
        store
    }

    /// Makes a change and saves it. When saving fails nothing has changed.
    pub fn change<T>(&mut self, change: impl FnOnce(&mut QuicklinkLibrary) -> Result<T>) -> Result<T> {
        let before = self.library.clone();
        let done = change(&mut self.library).and_then(|value| self.save().map(|()| value));
        if done.is_err() {
            self.library = before;
        }
        done
    }

    fn save(&mut self) -> Result {
        if self.problem.is_some() && self.path.exists() {
            fs::copy(&self.path, self.beside("damaged")).map_err(cannot_save)?;
        }
        write(&self.path, &serde_json::to_vec_pretty(&self.library).map_err(|e| e.to_string())?)?;
        self.problem = None;
        Ok(())
    }

    fn beside(&self, why: &str) -> PathBuf {
        self.path.with_file_name(format!("quicklinks-{why}-{}.json", now() as u64))
    }
}

fn rows(text: &str) -> usize {
    let value: Value = serde_json::from_str(text).unwrap_or_default();
    value.get("quicklinks").unwrap_or(&value).as_array().map_or(0, Vec::len)
}

fn cannot_save(e: std::io::Error) -> String {
    format!("Couldn't save the file: {e}")
}

/// Next to the file first, then renamed, so a crash never leaves half a file.
pub fn write(path: &Path, bytes: &[u8]) -> Result {
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".new");
    let temporary = path.with_file_name(name);
    let mut file = fs::File::create(&temporary).map_err(cannot_save)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    written.and_then(|()| fs::rename(&temporary, path)).map_err(|e| {
        let _ = fs::remove_file(&temporary);
        cannot_save(e)
    })
}

pub fn archive(library: &QuicklinkLibrary) -> Result<Vec<u8>> {
    serde_json::to_vec_pretty(&json!({ "version": 1, "quicklinks": library })).map_err(|e| e.to_string())
}

/// Reads a file made by `archive`, a bare list, or Raycast's export.
pub fn read_archive(path: &Path) -> Result<Vec<Quicklink>> {
    let size = fs::metadata(path).map_err(|e| format!("Couldn't read that file: {e}"))?.len();
    if size > LARGEST {
        return Err("That file is too large to be a list of quicklinks.".into());
    }
    let bytes = fs::read(path).map_err(|e| format!("Couldn't read that file: {e}"))?;
    let text = String::from_utf8(bytes).map_err(|_| "This file doesn't contain any quicklinks.")?;
    QuicklinkLibrary::parse(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

/// Brings along the file from before quicklinks were a feature. Does nothing once the new file exists.
/// The app calls this before it loads the features.
pub fn adopt(old: &Path, data_dir: &Path) -> Result {
    let new = data_dir.join("quicklinks.json");
    if new.exists() || !old.exists() {
        return Ok(());
    }
    fs::create_dir_all(data_dir).and_then(|()| fs::read(old)).map_err(cannot_save).and_then(|bytes| write(&new, &bytes))
}

/// Unix seconds.
pub fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}
