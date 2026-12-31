//! Sync through a folder the person picks, such as one in OneDrive: one small file per item, newest edit wins.
//! The merge rules are ported from Tinycast (AGPL-3.0): Features/CloudSync/Model/SyncLedger.swift and
//! docs/features/icloud-sync.md. The folder takes the place of CloudKit.
use crate::{backup::Store, prefs};
use niwcast_feature::{json, Result, Value};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const SCHEMA: u32 = 1;
const FOLDER: &str = "Niwcast Sync";
const MARKER: &str = "niwcast-sync.json";
const MAX_ITEM: u64 = 16 * 1024 * 1024;
/// A library that held this many items and now has none looks lost, not emptied.
const SUSPICIOUS: usize = 10;

/// An item's file. `value` is missing when it was deleted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    schema: u32,
    source: String,
    key: String,
    modified_at: u64,
    device: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<Value>,
}

impl Record {
    /// Newest first, then a rule every PC agrees on.
    fn rank(&self) -> (u64, &str) {
        (self.modified_at, &self.device)
    }
    fn stamp(&self) -> String {
        format!("{}/{}", self.modified_at, self.device)
    }
}

/// What this PC last agreed on for one item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    source: String,
    key: String,
    /// Hash of the value held here. `None` when this PC doesn't hold the item.
    version: Option<String>,
    /// The record that was last read or written.
    stamp: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Ledger {
    device: String,
    /// The folder's own id, so another or an emptied folder is never mistaken for this one.
    folder: String,
    entries: BTreeMap<String, Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub received: usize,
    pub sent: usize,
    /// Per source: items here and items in the folder.
    pub counts: BTreeMap<String, (usize, usize)>,
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub last_seen: u64,
    /// Which Niwcast it runs. Empty for one from before this was written down.
    #[serde(default)]
    pub version: String,
}

fn hash(text: &[u8]) -> String {
    Sha256::digest(text).iter().take(16).map(|b| format!("{b:02x}")).collect()
}
fn version(value: &Value) -> String {
    // serde_json keeps object keys sorted, so equal values have equal text.
    hash(value.to_string().as_bytes())
}
fn item_name(source: &str, key: &str) -> String {
    hash(format!("{source}\n{key}").as_bytes())
}

pub struct Sync<'a> {
    pub store: &'a dyn Store,
    pub root: PathBuf,
    /// Where the ledger lives, and copies of whatever another PC replaced or deleted here.
    pub local: PathBuf,
    pub device_name: String,
    pub now: u64,
}

struct Remote {
    records: BTreeMap<String, Record>,
    /// Files that exist but can't be read yet, such as a half-downloaded one. Left alone this time.
    unreadable: BTreeSet<String>,
}

impl Sync<'_> {
    fn items(&self) -> PathBuf {
        self.root.join(FOLDER).join("items")
    }
    fn devices(&self) -> PathBuf {
        self.root.join(FOLDER).join("devices")
    }
    /// Left for a PC that was taken out, so it stops the next time it looks.
    fn removed(&self, device: &str) -> PathBuf {
        self.devices().join(format!("{device}.removed"))
    }

    /// Whether another PC took this one out.
    pub fn was_removed(&self) -> bool {
        let id = self.this_device();
        !id.is_empty() && self.removed(&id).exists()
    }

    /// Takes another PC out. Everything it sent stays.
    pub fn remove_device(&self, id: &str) -> Result {
        if id == self.this_device() || !self.device_list().iter().any(|d| d.id == id) {
            return Err("That PC is no longer here.".into());
        }
        prefs::write_file(&self.removed(id), b"")?;
        fs::remove_file(self.devices().join(format!("{id}.json"))).map_err(|e| format!("That PC couldn't be removed: {e}"))
    }

    fn ledger_path(&self) -> PathBuf {
        self.local.join("sync-ledger.json")
    }

    pub fn run(&self, chosen: &BTreeSet<String>) -> Result<Outcome> {
        let mut ledger: Ledger = prefs::load(&self.ledger_path());
        if ledger.device.is_empty() {
            ledger.device = hash(format!("{:?}{}{}", std::time::SystemTime::now(), std::process::id(), self.device_name).as_bytes());
        }
        self.open_folder(&mut ledger)?;
        if self.removed(&ledger.device).exists() {
            return Err("This PC was removed from sync. Turn sync on to add it again.".into());
        }
        // Turning a category off forgets it here, so turning it back on merges instead of deleting.
        ledger.entries.retain(|_, e| chosen.contains(&e.source));
        prefs::save(&self.ledger_path(), &ledger)?;
        let remote = self.scan()?;
        let mut out = Outcome::default();
        for source in self.store.sources().iter().filter(|s| chosen.contains(&s.id) && s.sync) {
            if let Err(e) = self.merge(&source.id, &mut ledger, &remote, &mut out) {
                out.problems.push(format!("{}: {e}", source.title));
            }
            // Saved after each source: a crash repeats work, and never forgets an edit.
            prefs::save(&self.ledger_path(), &ledger)?;
        }
        let device = Device { id: ledger.device.clone(), name: self.device_name.clone(), last_seen: self.now, version: env!("CARGO_PKG_VERSION").into() };
        let path = self.devices().join(format!("{}.json", device.id));
        // Once an hour is enough to say this PC is alive, and keeps the cloud quiet.
        if prefs::load_quiet::<Device>(&path).is_none_or(|d| d.name != device.name || d.version != device.version || d.last_seen + 3_600_000 < self.now) {
            prefs::save(&path, &device)?;
        }
        Ok(out)
    }

    fn open_folder(&self, ledger: &mut Ledger) -> Result {
        if !self.root.is_dir() {
            return Err("The sync folder can't be found. Nothing was changed.".into());
        }
        let marker = self.root.join(FOLDER).join(MARKER);
        match fs::read(&marker) {
            Ok(bytes) => {
                let found: Value =
                    serde_json::from_slice(&bytes).map_err(|_| "The sync folder can't be read yet.".to_string())?;
                if found["schema"].as_u64().is_none_or(|s| s > u64::from(SCHEMA)) {
                    return Err("Another PC uses a newer Niwcast. Update this one to keep syncing.".into());
                }
                let id = found["id"].as_str().unwrap_or_default().to_string();
                if ledger.folder != id {
                    // A different folder: merge from the start.
                    ledger.entries.clear();
                    ledger.folder = id;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !ledger.folder.is_empty() && self.items().exists() {
                    return Err("The sync folder isn't complete yet.".into());
                }
                ledger.entries.clear();
                ledger.folder = hash(format!("{}{}", ledger.device, self.now).as_bytes());
                for dir in [self.items(), self.devices()] {
                    fs::create_dir_all(dir).map_err(|e| format!("The sync folder can't be written: {e}"))?;
                }
                prefs::save(&marker, &json!({ "schema": SCHEMA, "id": ledger.folder }))?;
            }
            Err(e) => return Err(format!("The sync folder can't be read: {e}")),
        }
        for dir in [self.items(), self.devices()] {
            fs::create_dir_all(dir).map_err(|e| format!("The sync folder can't be written: {e}"))?;
        }
        Ok(())
    }

    fn scan(&self) -> Result<Remote> {
        let mut remote = Remote { records: BTreeMap::new(), unreadable: BTreeSet::new() };
        let mut extras: Vec<(PathBuf, String)> = Vec::new();
        for file in fs::read_dir(self.items()).map_err(|e| format!("The sync folder can't be read: {e}"))? {
            let path = file.map_err(|e| format!("The sync folder can't be read: {e}"))?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let small = fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= MAX_ITEM);
            let record = small.then(|| fs::read(&path).ok()).flatten().and_then(|b| serde_json::from_slice::<Record>(&b).ok());
            let Some(record) = record else {
                remote.unreadable.insert(stem.chars().take(32).collect());
                continue;
            };
            if record.schema > SCHEMA {
                return Err("Another PC uses a newer Niwcast. Update this one to keep syncing.".into());
            }
            let name = item_name(&record.source, &record.key);
            if stem != name {
                // OneDrive keeps both sides of a clash as `name-PC.json`.
                if !stem.starts_with(&name) {
                    continue;
                }
                extras.push((path, name.clone()));
            }
            match remote.records.get(&name) {
                Some(known) if known.rank() >= record.rank() => {}
                _ => drop(remote.records.insert(name, record)),
            }
        }
        for (path, name) in extras {
            let settled = remote.unreadable.contains(&name) || self.write(&name, &remote.records[&name]).is_err();
            if !settled {
                let _ = fs::remove_file(path);
            }
        }
        Ok(remote)
    }

    fn write(&self, name: &str, record: &Record) -> Result {
        let text = serde_json::to_vec(record).map_err(|e| e.to_string())?;
        if text.len() as u64 > MAX_ITEM {
            return Err("One item is too large to sync.".into());
        }
        prefs::write_file(&self.items().join(format!("{name}.json")), &text)
    }

    fn merge(&self, source: &str, ledger: &mut Ledger, remote: &Remote, out: &mut Outcome) -> Result {
        let private = private_sources(self.store);
        let here = self.store.export(source)?;
        let held = ledger.entries.values().filter(|e| e.source == source && e.version.is_some()).count();
        if here.is_empty() && held >= SUSPICIOUS {
            return Err(format!(
                "all {held} items are gone from this PC, so it is paused. Turn it off and on to get them back."
            ));
        }
        let mut names: BTreeMap<String, String> = here.keys().map(|k| (item_name(source, k), k.clone())).collect();
        let known = ledger.entries.iter().filter(|(_, e)| e.source == source).map(|(n, e)| (n, &e.key));
        let known = known.chain(remote.records.iter().filter(|(_, r)| r.source == source).map(|(n, r)| (n, &r.key)));
        for (name, key) in known {
            names.entry(name.clone()).or_insert_with(|| key.clone());
        }

        let (mut applied, mut failed) = (Vec::new(), None);
        for (name, key) in names {
            if remote.unreadable.contains(&name) {
                continue;
            }
            let local = here.get(&key);
            let entry = ledger.entries.get(&name).cloned();
            let theirs = remote.records.get(&name);
            let news = theirs.filter(|r| entry.as_ref().is_none_or(|e| e.stamp != r.stamp()));
            let edited = match &entry {
                Some(e) => local.map(version) != e.version,
                None => local.is_some(),
            };
            let take = match (news, edited) {
                (Some(_), false) => true,
                // Never synced here before: the folder wins, and this PC's copy is kept aside.
                (Some(r), true) if entry.is_none() => r.value.is_some(),
                // An edit outlives a delete, and a delete here gives way to an edit elsewhere. Otherwise
                // both changed since the last pass; this PC's change is only being noticed now, so it is newest.
                (Some(r), true) => local.is_none() && r.value.is_some(),
                (None, _) => false,
            };
            if let (true, Some(record)) = (take, news) {
                let same = local.map(version) == record.value.as_ref().map(version);
                if !same {
                    if let Some(old) = local.filter(|_| !private.contains(source)) {
                        self.keep_aside(source, &key, old)?;
                    }
                    if let Err(e) = self.store.import(source, &key, record.value.as_ref()) {
                        failed.get_or_insert(e);
                    } else {
                        out.received += 1;
                    }
                }
                applied.push((name, key, record.stamp()));
                continue;
            }
            let lost = theirs.is_none() && entry.is_some() && local.is_some();
            if !edited && !lost {
                continue;
            }
            if local.is_none() && theirs.is_none_or(|r| r.value.is_none()) {
                // Deleted here, and the folder has nothing to delete.
                match theirs {
                    Some(r) => drop(ledger.entries.insert(name, Entry { source: source.into(), key, version: None, stamp: r.stamp() })),
                    None => drop(ledger.entries.remove(&name)),
                }
                continue;
            }
            let record = Record {
                schema: SCHEMA,
                source: source.into(),
                key: key.clone(),
                // Past whatever is there, so a slow clock can't lose an edit.
                modified_at: self.now.max(theirs.map_or(0, |r| r.modified_at + 1)),
                device: ledger.device.clone(),
                value: local.cloned(),
            };
            match self.write(&name, &record) {
                Ok(()) => {
                    out.sent += 1;
                    let entry = Entry { source: source.into(), key, version: local.map(version), stamp: record.stamp() };
                    ledger.entries.insert(name, entry);
                }
                Err(e) => drop(failed.get_or_insert(e)),
            }
        }
        // Record what is really here now, so a value this PC adjusted or refused is never sent back.
        let after = if applied.is_empty() { here } else { self.store.export(source)? };
        for (name, key, stamp) in applied {
            let version = after.get(&key).map(version);
            ledger.entries.insert(name, Entry { source: source.into(), key, version, stamp });
        }
        let in_folder = self.count(source, ledger);
        out.counts.insert(source.into(), (after.len(), in_folder));
        failed.map_or(Ok(()), Err)
    }

    fn count(&self, source: &str, ledger: &Ledger) -> usize {
        ledger.entries.values().filter(|e| e.source == source && e.version.is_some()).count()
    }

    /// One line per item another PC replaced or deleted, so nothing is lost without a trace.
    /// Never for clipboard entries and AI chats: what a person deleted there has to be gone.
    fn keep_aside(&self, source: &str, key: &str, value: &Value) -> Result {
        let path = self.local.join("sync-replaced.jsonl");
        if fs::metadata(&path).is_ok_and(|m| m.len() > 50 * 1024 * 1024) {
            let _ = fs::rename(&path, path.with_extension("old.jsonl"));
        }
        let line = json!({ "at": self.now, "source": source, "key": key, "value": value });
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| writeln!(f, "{line}"))
            .map_err(|e| format!("Couldn't keep a copy first: {e}"))
    }

    pub fn device_list(&self) -> Vec<Device> {
        let files = fs::read_dir(self.devices()).into_iter().flatten().flatten();
        let all = files.filter_map(|f| {
            let device: Device = prefs::load_quiet(&f.path())?;
            // Only a file named after the PC in it, never a cloud's copy of one.
            (f.path().file_stem()?.to_str()? == device.id).then_some(device)
        });
        all.collect()
    }

    pub fn this_device(&self) -> String {
        prefs::load_quiet::<Ledger>(&self.ledger_path()).unwrap_or_default().device
    }
}

/// What `keep_aside` must not write down: everything a person has to tick before it syncs. The two that are
/// known are named too, because a feature that is off offers nothing.
pub fn private_sources(store: &dyn Store) -> BTreeSet<String> {
    let known = ["niwcast/clipboard", "ai/chats"].map(String::from);
    store.sources().into_iter().filter(|s| s.sensitive).map(|s| s.id).chain(known).collect()
}

/// Takes private items out of the files an earlier version kept them in. A line that can't be read goes too.
pub fn clean_kept(local: &Path, private: &BTreeSet<String>) -> Result {
    for name in ["sync-replaced.jsonl", "sync-replaced.old.jsonl"] {
        let path = local.join(name);
        let Ok(bytes) = fs::read(&path) else { continue };
        let text = String::from_utf8_lossy(&bytes);
        let fine = |line: &&str| serde_json::from_str::<Value>(line).is_ok_and(|v| v["source"].as_str().is_some_and(|s| !private.contains(s)));
        let kept: Vec<&str> = text.lines().filter(fine).collect();
        if kept.len() == text.lines().count() {
            continue;
        }
        if kept.is_empty() {
            fs::remove_file(&path).map_err(|e| format!("{name} couldn't be cleaned: {e}"))?;
        } else {
            prefs::write_file(&path, (kept.join("\n") + "\n").as_bytes())?;
        }
    }
    Ok(())
}

/// Forgets what was agreed, so the next sync merges from the start.
pub fn forget(local: &Path) {
    let _ = fs::remove_file(local.join("sync-ledger.json"));
}

/// Deletes only what Niwcast put in the folder.
pub fn delete_data(root: &Path) -> Result {
    let folder = root.join(FOLDER);
    if !folder.join(MARKER).is_file() {
        return Err("There is no Niwcast data in that folder.".into());
    }
    fs::remove_dir_all(&folder).map_err(|e| format!("The synced data couldn't be deleted: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::tests::Fake;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const NOTES: &str = "notes/notes";

    struct Pc {
        store: Fake,
        local: PathBuf,
        name: &'static str,
    }

    fn folder() -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("niwcast-sync-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    impl Pc {
        fn new(name: &'static str, items: &[(&str, &str, Value)]) -> Self {
            Pc { store: Fake::with(items), local: folder(), name }
        }
        fn try_sync(&self, root: &Path, now: u64, sources: &[&str]) -> Result<Outcome> {
            let sync = Sync { store: &self.store, root: root.into(), local: self.local.clone(), device_name: self.name.into(), now };
            sync.run(&sources.iter().map(|s| s.to_string()).collect())
        }
        fn sync(&self, root: &Path, now: u64) -> Outcome {
            let out = self.try_sync(root, now, &[NOTES]).unwrap();
            assert_eq!(out.problems, Vec::<String>::new());
            out
        }
        fn note(&self, key: &str) -> Option<Value> {
            self.store.get(NOTES, key)
        }
    }

    #[test]
    fn two_pcs_agree_and_then_stay_quiet() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!("from a"))]);
        let b = Pc::new("B", &[(NOTES, "y", json!("from b"))]);
        assert_eq!(a.sync(&root, 100).sent, 1);
        let out = b.sync(&root, 110);
        assert_eq!((out.sent, out.received), (1, 1));
        a.sync(&root, 120);
        assert_eq!((a.note("y"), b.note("x")), (Some(json!("from b")), Some(json!("from a"))));
        for t in [130, 140] {
            for pc in [&a, &b] {
                let out = pc.sync(&root, t);
                assert_eq!((out.sent, out.received), (0, 0));
            }
        }
        // An edit, then a delete, both arrive.
        a.store.put(NOTES, "x", json!("edited"));
        a.sync(&root, 200);
        b.sync(&root, 210);
        assert_eq!(b.note("x"), Some(json!("edited")));
        b.store.drop_item(NOTES, "x");
        b.sync(&root, 220);
        a.sync(&root, 230);
        assert_eq!(a.note("x"), None);
        // What the other PC deleted is still in the file kept aside.
        assert!(fs::read_to_string(a.local.join("sync-replaced.jsonl")).unwrap().contains("edited"));
        // Deleted things don't come back.
        a.sync(&root, 240);
        b.sync(&root, 250);
        assert_eq!((a.note("x"), b.note("x")), (None, None));
    }

    #[test]
    fn a_removed_pc_stops() {
        let root = folder();
        let (a, b) = (Pc::new("A", &[]), Pc::new("B", &[(NOTES, "n", json!("mine"))]));
        a.sync(&root, 1);
        b.sync(&root, 2);
        fn of<'a>(pc: &'a Pc, root: &Path) -> Sync<'a> {
            Sync { store: &pc.store, root: root.into(), local: pc.local.clone(), device_name: pc.name.into(), now: 3 }
        }
        let (this, other) = (of(&a, &root), of(&b, &root));
        assert!(this.remove_device(&this.this_device()).is_err());
        assert!(this.remove_device("../x").is_err());
        this.remove_device(&other.this_device()).unwrap();
        assert_eq!(this.device_list().len(), 1);
        assert!(other.was_removed() && !this.was_removed());
        assert!(b.try_sync(&root, 4, &[NOTES]).unwrap_err().contains("was removed"));
        forget(&b.local);
        b.sync(&root, 5);
        assert_eq!((this.device_list().len(), b.note("n")), (2, Some(json!("mine"))));
    }

    #[test]
    fn joining_takes_the_folders_copy_and_keeps_mine_aside() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!("folder"))]);
        a.sync(&root, 100);
        let b = Pc::new("B", &[(NOTES, "x", json!("mine"))]);
        b.sync(&root, 500);
        assert_eq!(b.note("x"), Some(json!("folder")));
        assert!(fs::read_to_string(b.local.join("sync-replaced.jsonl")).unwrap().contains("mine"));
    }

    #[test]
    fn deleted_clipboard_entries_are_really_gone() {
        const CLIPS: &str = "clip/history";
        let root = folder();
        let a = Pc::new("A", &[(CLIPS, "c", json!("secret text")), (NOTES, "n", json!("a note"))]);
        let b = Pc::new("B", &[]);
        let both = [CLIPS, NOTES];
        a.try_sync(&root, 100, &both).unwrap();
        b.try_sync(&root, 110, &both).unwrap();
        b.store.drop_item(CLIPS, "c");
        b.store.drop_item(NOTES, "n");
        b.try_sync(&root, 120, &both).unwrap();
        a.try_sync(&root, 130, &both).unwrap();
        let path = a.local.join("sync-replaced.jsonl");
        let kept = fs::read_to_string(&path).unwrap();
        assert!(kept.contains("a note") && !kept.contains("secret text"));

        // Files from before this rule are cleaned, and what isn't private stays.
        let line = |source: &str, value: &str| json!({ "at": 1, "source": source, "key": "k", "value": value }).to_string();
        let old = a.local.join("sync-replaced.old.jsonl");
        fs::write(&path, format!("{kept}{}\n{}\n", line("niwcast/clipboard", "secret one"), line(CLIPS, "secret two"))).unwrap();
        fs::write(&old, format!("{}\n{{\"value\":\"secret th", line("ai/chats", "secret chat"))).unwrap();
        clean_kept(&a.local, &private_sources(&a.store)).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), kept);
        assert!(!old.exists());
    }

    #[test]
    fn an_edit_outlives_a_delete() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!(1)), (NOTES, "y", json!(1))]);
        let b = Pc::new("B", &[]);
        a.sync(&root, 100);
        b.sync(&root, 110);
        // B deletes x and edits y; A edits x and deletes y.
        b.store.drop_item(NOTES, "x");
        b.store.put(NOTES, "y", json!(2));
        a.store.put(NOTES, "x", json!(2));
        a.store.drop_item(NOTES, "y");
        for t in 0..3 {
            b.sync(&root, 200 + t * 10);
            a.sync(&root, 205 + t * 10);
        }
        for pc in [&a, &b] {
            assert_eq!((pc.note("x"), pc.note("y")), (Some(json!(2)), Some(json!(2))), "{}", pc.name);
        }
    }

    #[test]
    fn a_slow_clock_does_not_lose_an_edit() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!(1))]);
        let b = Pc::new("B", &[]);
        a.sync(&root, 1_000_000);
        b.sync(&root, 50);
        b.store.put(NOTES, "x", json!(2));
        b.sync(&root, 60);
        a.sync(&root, 1_000_100);
        assert_eq!(a.note("x"), Some(json!(2)));
    }

    #[test]
    fn unavailable_or_emptied_never_means_deleted() {
        let root = folder();
        let items: Vec<(String, Value)> = (0..12).map(|i| (format!("n{i}"), json!(i))).collect();
        let a = Pc::new("A", &[]);
        items.iter().for_each(|(k, v)| a.store.put(NOTES, k, v.clone()));
        let b = Pc::new("B", &[]);
        a.sync(&root, 100);
        b.sync(&root, 110);
        a.store.broken.lock().unwrap().insert(NOTES.into());
        assert_eq!(a.try_sync(&root, 120, &[NOTES]).unwrap().problems.len(), 1);
        a.store.broken.lock().unwrap().clear();
        items.iter().for_each(|(k, _)| a.store.drop_item(NOTES, k));
        assert!(a.try_sync(&root, 130, &[NOTES]).unwrap().problems[0].contains("paused"));
        b.sync(&root, 140);
        assert!(b.note("n3").is_some());
        // Off and on again brings them back.
        a.try_sync(&root, 150, &[]).unwrap();
        assert_eq!(a.sync(&root, 160).received, 12);
    }

    #[test]
    fn missing_folder_missing_files_and_other_folders() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!(1))]);
        assert!(a.try_sync(&root.join("nope"), 1, &[NOTES]).is_err());
        a.sync(&root, 100);
        // A file that vanished is written again, not treated as a delete.
        for f in fs::read_dir(root.join(FOLDER).join("items")).unwrap() {
            fs::remove_file(f.unwrap().path()).unwrap();
        }
        assert_eq!(a.sync(&root, 110).sent, 1);
        delete_data(&root).unwrap();
        assert!(delete_data(&root).is_err());
        assert_eq!(a.sync(&root, 120).sent, 1);
        let other = folder();
        assert_eq!(a.sync(&other, 130).sent, 1);
        assert_eq!(a.note("x"), Some(json!(1)));
    }

    #[test]
    fn clash_copies_half_files_and_newer_versions() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "x", json!(1))]);
        a.sync(&root, 100);
        let items = root.join(FOLDER).join("items");
        let name = item_name(NOTES, "x");
        let clash = Record { schema: 1, source: NOTES.into(), key: "x".into(), modified_at: 900, device: "zz".into(), value: Some(json!(9)) };
        let clash_path = items.join(format!("{name}-LAPTOP.json"));
        fs::write(&clash_path, serde_json::to_vec(&clash).unwrap()).unwrap();
        a.sync(&root, 110);
        assert_eq!(a.note("x"), Some(json!(9)));
        assert!(!clash_path.exists());
        // Half a file: left alone, and the local edit waits.
        fs::write(items.join(format!("{name}.json")), b"{\"schema\":1,").unwrap();
        a.store.put(NOTES, "x", json!(10));
        assert_eq!(a.sync(&root, 120).sent, 0);
        fs::write(items.join(format!("{name}.json")), serde_json::to_vec(&clash).unwrap()).unwrap();
        assert_eq!(a.sync(&root, 130).sent, 1);
        let newer = Record { schema: 2, ..clash };
        fs::write(items.join(format!("{name}.json")), serde_json::to_vec(&newer).unwrap()).unwrap();
        assert!(a.try_sync(&root, 140, &[NOTES]).unwrap_err().contains("newer"));
    }

    #[test]
    fn a_refused_item_is_not_sent_back_and_executables_never_sync() {
        let root = folder();
        let a = Pc::new("A", &[(NOTES, "refuse", json!(1)), ("tools/custom-commands", "c", json!("rm"))]);
        let all = [NOTES, "tools/custom-commands"];
        assert_eq!(a.try_sync(&root, 100, &all).unwrap().sent, 1);
        let b = Pc::new("B", &[]);
        assert_eq!(b.try_sync(&root, 110, &all).unwrap().problems.len(), 1);
        assert_eq!(b.try_sync(&root, 120, &all).unwrap(), b.try_sync(&root, 130, &all).unwrap());
        assert_eq!(a.try_sync(&root, 140, &all).unwrap().received, 0);
        assert_eq!(a.note("refuse"), Some(json!(1)));
    }
}
