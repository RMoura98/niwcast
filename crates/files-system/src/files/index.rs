//! The file name index: crawling, searching and applying changes.
//! Search passes, ordering and the folder diff follow Tinycast's `Sources/FileIndexing/Index/FileIndex.swift`
//! and `FileIndexCrawler.swift` (AGPL-3.0). The storage is new and lives in memory.

use super::kind::Filter;
use super::policy::{join, same, Policy};
use super::query::{name_mask, Query, PRIOR_WEIGHT, RECENT_LIMIT, RESULT_LIMIT};
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Mutex};
use std::time::UNIX_EPOCH;

const DIR: u8 = 1;
const DEAD: u8 = 2;
/// A guard against a scope with an absurd number of files. About 45 bytes each.
const MAX_ENTRIES: usize = 5_000_000;
const MAGIC: &[u8; 8] = b"NWFIDX01";

#[derive(Clone, Copy)]
struct Entry {
    mask: u64,
    name_at: u32,
    parent: u32,
    mtime: u32,
    name_len: u16,
    flags: u8,
    prior: i8,
}

impl Entry {
    fn is_dir(&self) -> bool {
        self.flags & DIR != 0
    }
    fn is_dead(&self) -> bool {
        self.flags & DEAD != 0
    }
}

/// A parent always comes before its children, and a root is its own parent.
#[derive(Default)]
pub struct Index {
    names: Vec<u8>,
    entries: Vec<Entry>,
    children: HashMap<u32, Vec<u32>>,
    roots: Vec<(String, u32)>,
    dead: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Child {
    pub name: String,
    pub is_dir: bool,
    pub mtime: u32,
    pub prior: i8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: String,
    pub is_dir: bool,
}

/// Lists one folder. `None` if it can't be read. Contents of cloud files are not touched.
pub fn list(folder: &str, prior: i8, policy: &Policy) -> Option<Vec<Child>> {
    let mut found = vec![];
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        // On Windows both of these come with the listing, so nothing is opened.
        let (Ok(kind), Ok(meta)) = (entry.file_type(), entry.metadata()) else { continue };
        let hidden = is_hidden(&meta);
        if policy.excludes(&name, folder, hidden) || name.len() > usize::from(u16::MAX) {
            continue;
        }
        let mtime = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        // Links and mounted folders are listed but never entered, so nothing shows twice.
        let is_dir = kind.is_dir();
        let own = if is_dir { policy.prior(&join(folder, &name)).min(prior) } else { prior };
        found.push(Child {
            is_dir,
            mtime: mtime.map_or(0, |t| t.as_secs().min(u32::MAX.into()) as u32),
            prior: if hidden || name.starts_with('.') { own.min(1) } else { own },
            name,
        });
    }
    Some(found)
}

#[cfg(windows)]
fn is_hidden(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x2 != 0
}
#[cfg(not(windows))]
fn is_hidden(_: &std::fs::Metadata) -> bool {
    false
}

impl Index {
    /// Reads every folder in scope. `progress` gets the running count and returns false to stop.
    pub fn crawl(policy: &Policy, mut progress: impl FnMut(usize) -> bool) -> Option<Self> {
        let mut index = Self::default();
        let (job_tx, job_rx) = mpsc::channel::<(u32, String, i8)>();
        let job_rx = Mutex::new(job_rx);
        let (done_tx, done_rx) = mpsc::channel();
        let workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4));
        let mut waiting = 0usize;
        let mut readable = false;
        std::thread::scope(|s| {
            for _ in 0..workers {
                let (job_rx, done_tx) = (&job_rx, done_tx.clone());
                s.spawn(move || loop {
                    let job = job_rx.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok((parent, path, prior)) = job else { return };
                    let children = list(&path, prior, policy);
                    if done_tx.send((parent, path, children)).is_err() {
                        return;
                    }
                });
            }
            for root in &policy.roots {
                let at = index.push_root(root, policy.prior(root));
                waiting += 1;
                let _ = job_tx.send((at, root.clone(), policy.prior(root)));
            }
            let mut going = true;
            while waiting > 0 && going {
                let Ok((parent, path, children)) = done_rx.recv() else { break };
                waiting -= 1;
                if index.entries[parent as usize].parent == parent {
                    readable |= children.is_some();
                }
                for child in children.unwrap_or_default() {
                    let Some(at) = index.push(parent, &child) else { break };
                    if child.is_dir {
                        waiting += 1;
                        let _ = job_tx.send((at, join(&path, &child.name), child.prior));
                    }
                }
                going = progress(index.len());
            }
            drop(job_tx);
            // Lets a worker with an unread answer finish.
            drop(done_rx);
            going
        })
        .then_some(index)
        .filter(|_| readable || policy.roots.is_empty())
    }

    /// Live items, without the scope folders themselves.
    pub fn len(&self) -> usize {
        self.entries.len() - self.dead - self.roots.len()
    }

    /// Removed entries keep their place until the next crawl.
    pub fn is_worn(&self) -> bool {
        self.dead > 100_000
    }

    fn push_root(&mut self, path: &str, prior: i8) -> u32 {
        let at = self.entries.len() as u32;
        self.entries.push(Entry { mask: 0, name_at: 0, parent: at, mtime: 0, name_len: 0, flags: DIR, prior });
        self.roots.push((path.to_owned(), at));
        at
    }

    fn push(&mut self, parent: u32, child: &Child) -> Option<u32> {
        if self.entries.len() >= MAX_ENTRIES || self.names.len() > u32::MAX as usize - 0x1_0000 {
            return None;
        }
        let at = self.entries.len() as u32;
        self.entries.push(Entry {
            mask: name_mask(&child.name),
            name_at: self.names.len() as u32,
            parent,
            mtime: child.mtime,
            name_len: child.name.len() as u16,
            flags: if child.is_dir { DIR } else { 0 },
            prior: child.prior,
        });
        self.names.extend(child.name.as_bytes());
        self.children.entry(parent).or_default().push(at);
        Some(at)
    }

    fn name(&self, e: &Entry) -> &[u8] {
        &self.names[e.name_at as usize..][..usize::from(e.name_len)]
    }

    fn name_str(&self, e: &Entry) -> &str {
        std::str::from_utf8(self.name(e)).unwrap_or("")
    }

    fn path(&self, at: u32) -> String {
        let mut parts = vec![];
        let mut at = at;
        while self.entries[at as usize].parent != at {
            parts.push(self.name_str(&self.entries[at as usize]));
            at = self.entries[at as usize].parent;
        }
        let root = self.roots.iter().find(|r| r.1 == at).map_or("", |r| r.0.as_str());
        parts.iter().rev().fold(root.to_owned(), |path, name| join(&path, name))
    }

    /// The entry at a path, if it is indexed.
    pub fn lookup(&self, path: &str) -> Option<u32> {
        let (root, mut at) = self.roots.iter().find(|r| super::policy::contains(&r.0, path))?;
        for part in path[root.trim_end_matches(std::path::MAIN_SEPARATOR).len()..]
            .split(std::path::MAIN_SEPARATOR)
            .filter(|p| !p.is_empty())
        {
            let named = |same: &dyn Fn(&str) -> bool| {
                self.children.get(&at)?.iter().copied().find(|c| {
                    let e = &self.entries[*c as usize];
                    !e.is_dead() && same(self.name_str(e))
                })
            };
            at = named(&|n| n == part).or_else(|| if cfg!(windows) { named(&|n| same(n, part)) } else { None })?;
        }
        Some(at)
    }

    pub fn search(&self, query: &Query, filter: Filter) -> Vec<Found> {
        if query.terms.is_empty() {
            return vec![];
        }
        let named = self.best(RESULT_LIMIT, |_, e| {
            if e.mask & query.mask != query.mask {
                return None;
            }
            let score = query.score(self.name(e), e.mask, e.prior)?;
            filter.accepts(self.name_str(e), e.is_dir()).then_some(score)
        });
        let mut found = self.found(named);
        if query.reaches_folders() && found.len() < RESULT_LIMIT {
            let more = self.through_folders(query, filter, RESULT_LIMIT - found.len());
            found.extend(self.found(more));
        }
        found
    }

    /// A name with some of the words, inside folders with the others. Listed after every full match.
    fn through_folders(&self, query: &Query, filter: Filter, limit: usize) -> Vec<(i32, u32)> {
        let every = query.every_term();
        // Parents come first, so one pass forward gives each folder its own words and all those above.
        let mut folders = vec![0u8; self.entries.len()];
        for (i, e) in self.entries.iter().enumerate() {
            if e.is_dir() && !e.is_dead() && e.parent as usize != i {
                folders[i] = folders[e.parent as usize] | query.hits(self.name(e), e.mask).starting_words;
            }
        }
        self.best(limit, |_, e| {
            let above = folders[e.parent as usize];
            if above == 0 {
                return None;
            }
            let held = query.hits(self.name(e), e.mask).held;
            if held == 0 || held == every || held | above != every {
                return None;
            }
            let score = query.score_holding(self.name(e), e.mask, held, e.prior)?;
            filter.accepts(self.name_str(e), e.is_dir()).then_some(score)
        })
    }

    /// The newest of someone's own files.
    pub fn recent(&self, filter: Filter) -> Vec<Found> {
        let newest = self.best(RECENT_LIMIT, |_, e| {
            (e.prior == 2 && !e.is_dir() && filter.accepts(self.name_str(e), false)).then_some((e.mtime / 2) as i32)
        });
        self.found(newest)
    }

    /// Scores every live entry on a few threads and keeps the best.
    fn best(&self, limit: usize, score: impl Fn(u32, &Entry) -> Option<i32> + Sync) -> Vec<(i32, u32)> {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8)).min(self.entries.len() / 32_768 + 1);
        let size = self.entries.len().div_ceil(threads).max(1);
        let keep = |hits: &mut Vec<(i32, u32)>| {
            hits.sort_unstable_by_key(|(score, at)| (std::cmp::Reverse(*score), *at));
            hits.truncate(limit);
        };
        let scan = |chunk: usize, entries: &[Entry]| {
            let mut top = vec![];
            let mut floor = i32::MIN;
            for (i, e) in entries.iter().enumerate() {
                let at = (chunk * size + i) as u32;
                if e.is_dead() || e.parent == at {
                    continue;
                }
                let Some(s) = score(at, e).filter(|s| *s > floor) else { continue };
                top.push((s, at));
                if top.len() >= limit * 4 {
                    keep(&mut top);
                    floor = top.last().map_or(floor, |t| t.0);
                }
            }
            keep(&mut top);
            top
        };
        let mut all: Vec<_> = if threads == 1 {
            scan(0, &self.entries)
        } else {
            std::thread::scope(|s| {
                let scan = &scan;
                let parts: Vec<_> =
                    self.entries.chunks(size).enumerate().map(|(i, c)| s.spawn(move || scan(i, c))).collect();
                parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
            })
        };
        keep(&mut all);
        all
    }

    fn found(&self, hits: Vec<(i32, u32)>) -> Vec<Found> {
        let mut rows: Vec<_> = hits
            .into_iter()
            .map(|(score, at)| (score, Found { path: self.path(at), is_dir: self.entries[at as usize].is_dir() }))
            .collect();
        rows.sort_by(|(a, x), (b, y)| {
            b.cmp(a).then(x.path.chars().count().cmp(&y.path.chars().count())).then_with(|| x.path.cmp(&y.path))
        });
        rows.into_iter().map(|r| r.1).collect()
    }

    /// Whether `folder` is an indexed folder, and its weight.
    pub fn folder(&self, folder: &str) -> Option<(u32, i8)> {
        let at = self.lookup(folder)?;
        let e = &self.entries[at as usize];
        e.is_dir().then_some((at, e.prior))
    }

    /// The new listing of one folder against what is stored. Applying the same one twice changes nothing.
    pub fn diff(&self, at: u32, listed: Vec<Child>) -> Diff {
        let mut old: HashMap<&str, u32> = HashMap::new();
        for c in self.children.get(&at).into_iter().flatten() {
            let e = &self.entries[*c as usize];
            if !e.is_dead() {
                old.insert(self.name_str(e), *c);
            }
        }
        let mut diff = Diff { folder: at, ..Diff::default() };
        for child in listed {
            match old.remove(child.name.as_str()) {
                Some(c) if self.entries[c as usize].is_dir() == child.is_dir => {
                    if self.entries[c as usize].mtime != child.mtime {
                        diff.touched.push((c, child.mtime));
                    }
                }
                Some(c) => {
                    diff.gone.push(c);
                    diff.new.push(Tree { child, inside: vec![] });
                }
                None => diff.new.push(Tree { child, inside: vec![] }),
            }
        }
        diff.gone.extend(old.into_values());
        diff
    }

    pub fn apply(&mut self, diff: Diff) {
        for at in diff.gone {
            self.kill(at);
        }
        for (at, mtime) in diff.touched {
            self.entries[at as usize].mtime = mtime;
        }
        let mut todo: Vec<(u32, Vec<Tree>)> = vec![(diff.folder, diff.new)];
        while let Some((parent, trees)) = todo.pop() {
            for tree in trees {
                if let Some(at) = self.push(parent, &tree.child) {
                    todo.push((at, tree.inside));
                }
            }
        }
    }

    fn kill(&mut self, at: u32) {
        let parent = self.entries[at as usize].parent;
        if let Some(list) = self.children.get_mut(&parent) {
            list.retain(|c| *c != at);
        }
        let mut todo = vec![at];
        while let Some(at) = todo.pop() {
            let e = &mut self.entries[at as usize];
            if !e.is_dead() {
                e.flags |= DEAD;
                self.dead += 1;
            }
            todo.extend(self.children.remove(&at).unwrap_or_default());
        }
    }

    pub fn to_bytes(&self, fingerprint: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.names.len() + self.entries.len() * 16 + 64);
        out.extend(MAGIC);
        out.extend(fingerprint.to_le_bytes());
        let text = |out: &mut Vec<u8>, s: &[u8]| {
            out.extend((s.len() as u32).to_le_bytes());
            out.extend(s);
        };
        out.extend((self.roots.len() as u32).to_le_bytes());
        for (root, _) in &self.roots {
            text(&mut out, root.as_bytes());
        }
        out.extend((self.len() as u32).to_le_bytes());
        // Written without the dead ones, so places shift.
        let mut place = vec![0u32; self.entries.len()];
        for (i, (_, at)) in self.roots.iter().enumerate() {
            place[*at as usize] = i as u32;
        }
        let mut next = self.roots.len() as u32;
        for (i, e) in self.entries.iter().enumerate() {
            if e.is_dead() || e.parent as usize == i {
                continue;
            }
            place[i] = next;
            next += 1;
            out.extend(place[e.parent as usize].to_le_bytes());
            out.extend(e.mtime.to_le_bytes());
            out.push(e.flags & DIR);
            out.push(e.prior as u8);
            out.extend(e.name_len.to_le_bytes());
            out.extend(self.name(e));
        }
        out
    }

    /// `None` for a damaged file or one made with other settings.
    pub fn from_bytes(bytes: &[u8], policy: &Policy) -> Option<Self> {
        let mut rest = bytes;
        let mut take = |n: usize| {
            let (head, tail) = rest.split_at_checked(n)?;
            rest = tail;
            Some(head)
        };
        let u32_of = |b: &[u8]| b.try_into().map(u32::from_le_bytes).ok();
        if take(8)? != MAGIC || take(8)? != policy.fingerprint().to_le_bytes() {
            return None;
        }
        let mut index = Self::default();
        let roots = u32_of(take(4)?)?;
        if roots as usize != policy.roots.len() {
            return None;
        }
        for root in &policy.roots {
            let len = u32_of(take(4)?)? as usize;
            if take(len)? != root.as_bytes() {
                return None;
            }
            index.push_root(root, policy.prior(root));
        }
        let count = u32_of(take(4)?)? as usize;
        for _ in 0..count {
            let head = take(12)?;
            let parent = u32_of(&head[..4])?;
            if !index.entries.get(parent as usize)?.is_dir() {
                return None;
            }
            let name = take(usize::from(u16::from_le_bytes([head[10], head[11]])))?;
            let child = Child {
                name: std::str::from_utf8(name).ok()?.to_owned(),
                is_dir: head[8] == DIR,
                mtime: u32_of(&head[4..8])?,
                prior: (head[9] as i8).clamp(0, 2),
            };
            index.push(parent, &child)?;
        }
        rest.is_empty().then_some(index)
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Diff {
    folder: u32,
    gone: Vec<u32>,
    touched: Vec<(u32, u32)>,
    new: Vec<Tree>,
}

#[derive(Debug, PartialEq)]
struct Tree {
    child: Child,
    inside: Vec<Tree>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.gone.is_empty() && self.touched.is_empty() && self.new.is_empty()
    }

    /// Reads what is inside new folders. Slow, so call it without holding the index.
    pub fn walk(&mut self, folder: &str, policy: &Policy) {
        fn fill(trees: &mut [Tree], folder: &str, policy: &Policy, depth: usize) {
            for tree in trees.iter_mut().filter(|t| t.child.is_dir) {
                let path = join(folder, &tree.child.name);
                let inside = list(&path, tree.child.prior, policy).unwrap_or_default();
                tree.inside = inside.into_iter().map(|child| Tree { child, inside: vec![] }).collect();
                if depth < 64 {
                    fill(&mut tree.inside, &path, policy, depth + 1);
                }
            }
        }
        fill(&mut self.new, folder, policy, 0);
    }
}

/// Every folder's own path, once.
pub fn unique(folders: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut list: Vec<String> = folders.into_iter().filter(|f| seen.insert(f.clone())).collect();
    // Parents first: a new folder is walked whole, so its children then have nothing left to do.
    list.sort_by_key(String::len);
    list
}

/// For a typed path: the thing itself, even if it is hidden or outside every scope.
pub fn place(location: &str, filter: Filter, home: &str) -> Option<Found> {
    let path = super::policy::expand(location, home);
    let meta = std::fs::metadata(&path).ok()?;
    let name = path.rsplit(std::path::MAIN_SEPARATOR).next().unwrap_or("");
    let found = Found { is_dir: meta.is_dir(), path: path.clone() };
    (filter.accepts(name, meta.is_dir()) && (meta.is_dir() || !location.ends_with(['/', '\\']))).then_some(found)
}

const _: () = assert!(PRIOR_WEIGHT > 0 && size_of::<Entry>() == 24);
