//! One `.niwcast` file: a zip with a manifest and one JSON-lines file per category.
//! Layout and rules follow Tinycast (AGPL-3.0): Features/Backup/Model/{BackupBundle,BackupManifest,BackupCategory}.swift
use niwcast_feature::{json, Result, Value};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, io::{BufRead, BufReader, Cursor, Read, Seek, Write}, path::Path};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

const FORMAT: u32 = 1;
const MANIFEST: &str = "manifest.json";
/// A bound on memory, not on what a person can have.
const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// Something that can be backed up or synced: a feature's collection, the settings, the shortcuts.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub id: String,
    pub title: String,
    /// Starts unticked.
    pub sensitive: bool,
    /// Holds something Niwcast would run. Importing it asks first.
    pub executable: bool,
    /// Can go into a backup file.
    pub backup: bool,
    /// Can sync. Never true for what is executable.
    pub sync: bool,
}

pub trait Store {
    fn sources(&self) -> Vec<Source>;
    fn export(&self, source: &str) -> Result<BTreeMap<String, Value>>;
    fn import(&self, source: &str, key: &str, value: Option<&Value>) -> Result;
    /// `export` for a backup, which holds more of the settings than sync does.
    fn save(&self, source: &str) -> Result<BTreeMap<String, Value>> {
        self.export(source)
    }
    /// `import` from a backup. Nothing keeps what it replaces, so two different things with one key both stay.
    fn restore(&self, source: &str, key: &str, value: &Value) -> Result {
        self.import(source, key, Some(value))
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    format: u32,
    app_version: String,
    created_at: u64,
    /// Category id to its file, title and number of items.
    categories: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    file: String,
    pub title: String,
    pub count: usize,
}

#[derive(Serialize, Deserialize)]
struct Item {
    key: String,
    value: Value,
}

/// Fails if a chosen category can't be read, so a backup is never quietly incomplete.
pub fn write(store: &dyn Store, chosen: &BTreeSet<String>, version: &str, now: u64) -> Result<(Vec<u8>, usize)> {
    let mut manifest =
        Manifest { format: FORMAT, app_version: version.into(), created_at: now, categories: BTreeMap::new() };
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    let fail = |e: &dyn std::fmt::Display| format!("The backup couldn't be made: {e}");
    let mut total = 0;
    for source in store.sources().iter().filter(|s| s.backup && chosen.contains(&s.id)) {
        let items = store.save(&source.id).map_err(|e| format!("{} couldn't be read: {e}", source.title))?;
        let file = format!("data/{}.jsonl", manifest.categories.len());
        zip.start_file(&file, options).map_err(|e| fail(&e))?;
        total += items.len();
        manifest.categories.insert(source.id.clone(), Entry { file, title: source.title.clone(), count: items.len() });
        for (key, value) in items {
            // A newline inside a value is escaped, so one line is always one item.
            let mut line = serde_json::to_vec(&Item { key, value }).map_err(|e| fail(&e))?;
            line.push(b'\n');
            zip.write_all(&line).map_err(|e| fail(&e))?;
        }
    }
    if manifest.categories.is_empty() {
        return Err("Choose at least one thing to export.".into());
    }
    zip.start_file(MANIFEST, options).map_err(|e| fail(&e))?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest).map_err(|e| fail(&e))?).map_err(|e| fail(&e))?;
    Ok((zip.finish().map_err(|e| fail(&e))?.into_inner(), total))
}

pub struct Backup<R> {
    zip: ZipArchive<R>,
    manifest: Manifest,
}

pub fn open(path: &Path) -> Result<Backup<BufReader<std::fs::File>>> {
    let file = std::fs::File::open(path).map_err(|e| format!("The file couldn't be opened: {e}"))?;
    Backup::read(BufReader::new(file))
}

#[derive(Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    /// Category title and how many items went in.
    pub applied: Vec<(String, usize)>,
    pub skipped: Vec<String>,
}

impl<R: Read + Seek> Backup<R> {
    pub fn read(from: R) -> Result<Self> {
        const NOT_ONE: &str = "This isn't a Niwcast backup.";
        let mut zip = ZipArchive::new(from).map_err(|_| NOT_ONE.to_string())?;
        let mut text = Vec::new();
        let manifest = zip.by_name(MANIFEST).map_err(|_| NOT_ONE.to_string())?;
        manifest.take(1024 * 1024).read_to_end(&mut text).map_err(|_| NOT_ONE.to_string())?;
        let format = serde_json::from_slice::<Value>(&text).ok().and_then(|m| m["format"].as_u64());
        match format {
            Some(f) if f == u64::from(FORMAT) => {}
            Some(_) => return Err("This backup was made by a different version of Niwcast.".into()),
            None => return Err(NOT_ONE.into()),
        }
        let manifest = serde_json::from_slice(&text).map_err(|_| NOT_ONE.to_string())?;
        Ok(Self { zip, manifest })
    }

    pub fn categories(&self) -> &BTreeMap<String, Entry> {
        &self.manifest.categories
    }

    pub fn describe(&self) -> Value {
        json!({ "createdAt": self.manifest.created_at, "categories": self.manifest.categories })
    }

    /// The readable items of a category, to show before importing.
    pub fn peek(&mut self, category: &str) -> Vec<(String, Value)> {
        let Some(entry) = self.manifest.categories.get(category) else { return vec![] };
        let Ok(file) = self.zip.by_name(&entry.file) else { return vec![] };
        let mut text = Vec::new();
        // What came before an error still counts.
        let _ = file.take(MAX_BYTES).read_to_end(&mut text);
        text.split(|b| *b == b'\n').filter_map(|l| serde_json::from_slice::<Item>(l).ok()).map(|i| (i.key, i.value)).collect()
    }

    /// Adds the chosen categories to what is here, as `Store::restore` does. Nothing is deleted.
    pub fn apply(&mut self, store: &dyn Store, chosen: &BTreeSet<String>) -> Report {
        let mut report = Report::default();
        let known: BTreeSet<String> = store.sources().into_iter().filter(|s| s.backup).map(|s| s.id).collect();
        let mut budget = MAX_BYTES;
        for (id, entry) in &self.manifest.categories {
            if !chosen.contains(id) {
                continue;
            }
            if !known.contains(id) {
                report.skipped.push(format!("{}: this part of Niwcast isn't available.", entry.title));
                continue;
            }
            let Ok(file) = self.zip.by_name(&entry.file) else {
                report.skipped.push(format!("{}: missing from the file.", entry.title));
                continue;
            };
            let (mut done, mut failed, mut why) = (0, 0, String::new());
            let mut lines = BufReader::new(file.take(budget));
            let mut line = Vec::new();
            loop {
                line.clear();
                match lines.read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(n) => budget = budget.saturating_sub(n as u64),
                    Err(_) => {
                        report.skipped.push(format!("{}: the rest is damaged.", entry.title));
                        break;
                    }
                }
                let result = serde_json::from_slice::<Item>(&line)
                    .map_err(|_| "damaged".to_string())
                    .and_then(|item| store.restore(id, &item.key, &item.value));
                match result {
                    Ok(()) => done += 1,
                    Err(e) => {
                        failed += 1;
                        if why.is_empty() {
                            why = e;
                        }
                    }
                }
            }
            if failed > 0 {
                report.skipped.push(format!("{}: {failed} skipped. {why}", entry.title));
            }
            report.applied.push((entry.title.clone(), done));
        }
        report
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct Fake {
        pub items: Mutex<BTreeMap<String, BTreeMap<String, Value>>>,
        pub broken: Mutex<BTreeSet<String>>,
    }

    impl Fake {
        pub fn with(items: &[(&str, &str, Value)]) -> Self {
            let fake = Self::default();
            for id in ["notes/notes", "clip/history", "tools/custom-commands"] {
                fake.items.lock().unwrap().insert(id.into(), BTreeMap::new());
            }
            for (source, key, value) in items {
                fake.put(source, key, value.clone());
            }
            fake
        }
        pub fn put(&self, source: &str, key: &str, value: Value) {
            self.items.lock().unwrap().entry(source.into()).or_default().insert(key.into(), value);
        }
        pub fn drop_item(&self, source: &str, key: &str) {
            self.items.lock().unwrap().get_mut(source).unwrap().remove(key);
        }
        pub fn get(&self, source: &str, key: &str) -> Option<Value> {
            self.items.lock().unwrap().get(source)?.get(key).cloned()
        }
    }

    impl Store for Fake {
        fn sources(&self) -> Vec<Source> {
            let make = |id: &String| Source {
                id: id.clone(),
                title: id.clone(),
                sensitive: id.starts_with("clip"),
                executable: id.contains("command"),
                backup: true,
                sync: !id.contains("command"),
            };
            self.items.lock().unwrap().keys().map(make).collect()
        }
        fn export(&self, source: &str) -> Result<BTreeMap<String, Value>> {
            if self.broken.lock().unwrap().contains(source) {
                return Err("disk trouble".into());
            }
            Ok(self.items.lock().unwrap()[source].clone())
        }
        fn import(&self, source: &str, key: &str, value: Option<&Value>) -> Result {
            if key == "refuse" {
                return Err("no thanks".into());
            }
            match value {
                Some(v) => self.put(source, key, v.clone()),
                None => self.drop_item(source, key),
            }
            Ok(())
        }
    }

    fn set(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn round_trip_of_chosen_categories() {
        let from = Fake::with(&[("notes/notes", "a.md", json!("line\none")), ("clip/history", "1", json!({ "text": "pw" }))]);
        let (bytes, count) = write(&from, &set(&["notes/notes"]), "0.1.0", 5).unwrap();
        assert_eq!(count, 1);
        assert!(!bytes.windows(2).any(|w| w == b"pw"));
        let mut backup = Backup::read(Cursor::new(&bytes)).unwrap();
        assert_eq!(backup.categories().keys().collect::<Vec<_>>(), ["notes/notes"]);
        let to = Fake::with(&[("notes/notes", "keep.md", json!("mine"))]);
        // Asking for a category the file doesn't hold adds nothing.
        let report = backup.apply(&to, &set(&["notes/notes", "clip/history"]));
        assert_eq!(report, Report { applied: vec![("notes/notes".into(), 1)], skipped: vec![] });
        assert_eq!(to.get("notes/notes", "a.md"), Some(json!("line\none")));
        assert!(to.get("notes/notes", "keep.md").is_some());
        assert!(backup.apply(&to, &set(&[])).applied.is_empty());
    }

    #[test]
    fn unreadable_categories_stop_an_export() {
        let from = Fake::with(&[]);
        from.broken.lock().unwrap().insert("notes/notes".into());
        assert!(write(&from, &set(&["notes/notes"]), "0", 0).unwrap_err().contains("disk trouble"));
        assert!(write(&from, &set(&[]), "0", 0).is_err());
    }

    #[test]
    fn hostile_and_damaged_files() {
        assert!(Backup::read(Cursor::new(b"hello")).is_err());
        let make = |manifest: &str, files: &[(&str, &str)]| {
            let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
            for (name, text) in files.iter().chain([&(MANIFEST, manifest)]) {
                zip.start_file(*name, SimpleFileOptions::default()).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap().into_inner()
        };
        assert!(Backup::read(Cursor::new(make("{}", &[]))).is_err());
        assert!(Backup::read(Cursor::new(make(r#"{"format":2}"#, &[]))).err().unwrap().contains("different version"));
        // Nothing is ever written to a path from the file: entries are only read by name.
        let manifest = r#"{"format":1,"appVersion":"0","createdAt":0,"categories":{
            "notes/notes":{"file":"../../x","title":"Notes","count":9},
            "gone/x":{"file":"y","title":"Gone","count":1},
            "clip/history":{"file":"missing","title":"Clip","count":1}}}"#;
        let bytes = make(manifest, &[("../../x", "{\"key\":\"refuse\",\"value\":1}\nrubbish\n{\"key\":\"ok\",\"value\":1}\n")]);
        let to = Fake::with(&[]);
        let report = Backup::read(Cursor::new(bytes)).unwrap().apply(&to, &set(&["notes/notes", "gone/x", "clip/history"]));
        assert_eq!(report.applied, [("Notes".to_string(), 1)]);
        assert_eq!(report.skipped.len(), 3);
    }
}
