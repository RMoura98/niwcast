//! File search: keeps the index built and current on its own thread, and answers searches.
//! The lifecycle follows Tinycast's `Tinycast/Features/FileSearch/Service/FileIndexer.swift` (AGPL-3.0).

pub mod favorites;
pub mod index;
pub mod kind;
pub mod policy;
pub mod query;

use index::{Found, Index};
use kind::Filter;
use niwcast_feature::{json, HostRef, Value};
use policy::Policy;
use query::Query;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{mpsc, Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What the watcher reports.
pub enum Change {
    Folder(String),
    /// Windows dropped changes, so nothing short of a new crawl is certain.
    Lost,
}

/// Stops watching when dropped.
pub trait Watch: Send {}
pub type StartWatch = fn(&[String], mpsc::Sender<Change>) -> Option<Box<dyn Watch>>;

pub struct FileSearch {
    shared: Arc<Shared>,
}

struct Shared {
    host: HostRef,
    home: String,
    file: PathBuf,
    index: RwLock<Option<Index>>,
    /// Held from reading a folder until the change is stored, since a diff refers to places in the index.
    writer: Mutex<()>,
    policy: Mutex<Option<Policy>>,
    /// Raised on every settings change, which ends the thread of the one before.
    generation: AtomicU64,
    building: AtomicBool,
    failed: AtomicBool,
    count: AtomicUsize,
    /// When the index was last made, in milliseconds since 1970.
    built: AtomicU64,
    start_watch: StartWatch,
}

/// A crawl after lost changes happens at most this often.
const REBUILD_GAP: Duration = Duration::from_secs(600);

impl FileSearch {
    pub fn new(host: HostRef, home: String, start_watch: StartWatch) -> Self {
        let file = host.data_dir().join("files.index");
        Self {
            shared: Arc::new(Shared {
                host,
                home: policy::tidy(&home),
                file,
                index: RwLock::default(),
                writer: Mutex::default(),
                policy: Mutex::default(),
                generation: AtomicU64::new(0),
                building: AtomicBool::new(false),
                failed: AtomicBool::new(false),
                count: AtomicUsize::new(0),
                built: AtomicU64::new(0),
                start_watch,
            }),
        }
    }

    /// `None` turns file search off, which also deletes the stored index.
    pub fn configure(&self, policy: Option<Policy>) {
        let s = &self.shared;
        {
            let mut current = s.policy.lock().unwrap_or_else(|e| e.into_inner());
            if *current == policy && (policy.is_some() || s.generation.load(SeqCst) > 0) {
                return;
            }
            *current = policy.clone();
        }
        self.start(policy);
    }

    pub fn rebuild(&self) {
        let policy = self.shared.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if policy.is_some() {
            let _ = std::fs::remove_file(&self.shared.file);
            self.start(policy);
        }
    }

    fn start(&self, policy: Option<Policy>) {
        let s = self.shared.clone();
        let generation = s.generation.fetch_add(1, SeqCst) + 1;
        // Results from folders no longer in scope go at once.
        s.publish(None);
        s.building.store(policy.is_some(), SeqCst);
        s.failed.store(false, SeqCst);
        match policy {
            Some(policy) => drop(std::thread::spawn(move || s.work(generation, &policy))),
            None => drop(std::fs::remove_file(&s.file)),
        }
    }

    pub fn stop(&self) {
        self.shared.generation.fetch_add(1, SeqCst);
    }

    pub fn is_on(&self) -> bool {
        self.shared.policy.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub fn home(&self) -> &str {
        &self.shared.home
    }

    pub fn status(&self) -> Value {
        self.shared.status()
    }

    pub fn search(&self, text: &str, filter: Filter) -> Vec<Found> {
        let index = self.shared.index.read().unwrap_or_else(|e| e.into_inner());
        let Some(query) = Query::parse(text) else {
            return index.as_ref().filter(|_| text.trim().is_empty()).map(|i| i.recent(filter)).unwrap_or_default();
        };
        let mut found = index.as_ref().map(|i| i.search(&query, filter)).unwrap_or_default();
        drop(index);
        if let Some(place) = query.location.and_then(|l| index::place(&l, filter, &self.shared.home)) {
            found.retain(|f| !policy::same(&f.path, &place.path));
            found.insert(0, place);
            found.truncate(query::RESULT_LIMIT);
        }
        found
    }

    pub fn is_indexed(&self, path: &str) -> bool {
        self.shared.index.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|i| i.lookup(path).is_some())
    }

    /// Reads one folder again now, such as after moving a file to the Recycle Bin.
    pub fn refresh(&self, folder: &str) {
        let policy = self.shared.policy.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(policy) = policy {
            self.shared.apply(folder, &policy);
        }
    }
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Shared {
    fn current(&self, generation: u64) -> bool {
        self.generation.load(SeqCst) == generation
    }

    fn status(&self) -> Value {
        json!({
            "on": self.policy.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
            "building": self.building.load(SeqCst),
            "failed": self.failed.load(SeqCst),
            "count": self.count.load(SeqCst),
            // Milliseconds since 1970, or null before the first build.
            "built": Some(self.built.load(SeqCst)).filter(|b| *b > 0),
        })
    }

    fn publish(&self, index: Option<Index>) {
        let _writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        self.count.store(index.as_ref().map_or(0, Index::len), SeqCst);
        *self.index.write().unwrap_or_else(|e| e.into_inner()) = index;
    }

    /// Publishes only if no newer settings arrived.
    fn publish_as(&self, generation: u64, index: Index) -> bool {
        let count = index.len();
        let _writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let mut slot = self.index.write().unwrap_or_else(|e| e.into_inner());
        if !self.current(generation) {
            return false;
        }
        *slot = Some(index);
        self.count.store(count, SeqCst);
        true
    }

    fn work(&self, generation: u64, policy: &Policy) {
        // Yesterday's index answers at once, while a new one is made.
        if let Some(index) = std::fs::read(&self.file).ok().and_then(|b| Index::from_bytes(&b, policy)) {
            self.built.store(std::fs::metadata(&self.file).and_then(|m| m.modified()).map_or(0, millis), SeqCst);
            self.publish_as(generation, index);
            self.tell();
        }
        // Watching starts first, so nothing that changes during the crawl is missed.
        let (tx, rx) = mpsc::channel();
        let watch = (self.start_watch)(&policy.roots, tx);
        if !self.build(generation, policy) {
            return;
        }
        let mut built = Instant::now();
        let mut stale = false;
        while self.current(generation) {
            let mut folders = vec![];
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(first) => {
                    // A folder that keeps changing is read about once a second, not once per change.
                    std::thread::sleep(Duration::from_millis(if cfg!(test) { 20 } else { 700 }));
                    for change in std::iter::once(first).chain(rx.try_iter()) {
                        match change {
                            Change::Folder(f) => folders.push(f),
                            Change::Lost => stale = true,
                        }
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // Nothing to watch with, so there is nothing more to do.
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let mut changed = false;
            for folder in index::unique(folders) {
                if !self.current(generation) {
                    return;
                }
                changed |= self.apply(&folder, policy);
            }
            if changed {
                self.tell();
            }
            stale |= self.index.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(Index::is_worn);
            if stale && built.elapsed() > REBUILD_GAP {
                self.building.store(true, SeqCst);
                self.build(generation, policy);
                (built, stale) = (Instant::now(), false);
            }
        }
        drop(watch);
    }

    fn build(&self, generation: u64, policy: &Policy) -> bool {
        let start = Instant::now();
        let mut told = Instant::now();
        let have = self.index.read().unwrap_or_else(|e| e.into_inner()).is_some();
        let index = Index::crawl(policy, |count| {
            if told.elapsed() > Duration::from_millis(250) {
                told = Instant::now();
                if !have {
                    self.count.store(count, SeqCst);
                }
                self.tell();
            }
            self.current(generation)
        });
        if !self.current(generation) {
            return false;
        }
        self.failed.store(index.is_none(), SeqCst);
        match index {
            Some(index) => {
                self.host.log(&format!("indexed {} items in {} ms", index.len(), start.elapsed().as_millis()));
                let bytes = index.to_bytes(policy.fingerprint());
                if !self.publish_as(generation, index) {
                    return false;
                }
                self.built.store(millis(SystemTime::now()), SeqCst);
                // Only now: "done" must not be told while the index is still empty.
                self.building.store(false, SeqCst);
                if let Err(e) = crate::store::write(&self.file, &bytes) {
                    self.host.log(&format!("the file index wasn't saved: {e}"));
                }
                // File search was turned off in between, which means no index on disk.
                if !self.current(generation) && self.policy.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                    let _ = std::fs::remove_file(&self.file);
                }
            }
            None => {
                self.host.log("no folder in scope could be read");
                self.publish(None);
                self.building.store(false, SeqCst);
            }
        }
        self.tell();
        true
    }

    fn apply(&self, folder: &str, policy: &Policy) -> bool {
        let _writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let read = || self.index.read().unwrap_or_else(|e| e.into_inner());
        // Anything not in the index is ignored, or new and found through its parent.
        let Some((_, prior)) = read().as_ref().and_then(|i| i.folder(folder)) else { return false };
        let Some(listed) = index::list(folder, prior, policy) else { return false };
        let Some(mut diff) = read().as_ref().and_then(|i| Some(i.diff(i.folder(folder)?.0, listed))) else { return false };
        if diff.is_empty() {
            return false;
        }
        diff.walk(folder, policy);
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        let Some(index) = index.as_mut() else { return false };
        index.apply(diff);
        self.count.store(index.len(), SeqCst);
        true
    }

    fn tell(&self) {
        self.host.emit("files", self.status());
    }
}
