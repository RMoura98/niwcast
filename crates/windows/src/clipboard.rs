//! Clipboard history as the app uses it: watching, storing, copying back.
//! Capture order and the internal marker follow Tinycast's
//! `Features/Clipboard/Service/ClipboardManager.swift` and `Paster.swift`; reading text inside
//! pictures follows `ClipboardTextIndexer.swift` (AGPL-3.0).

use crate::history::{Capture, ClipFilter, ClipItem, ClipKind, History, DEFAULT_IGNORED_APPS};
use crate::sequence::PasteSequence;
use crate::win::{clip, ocr, paste, secret, system, watch};
use std::collections::HashMap;
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Text recognition starts only when the person has left the keyboard and mouse alone this long.
const IDLE_MS: u32 = 2000;
const RETRY_MS: u64 = 30_000;
const MAX_TRIES: u32 = 3;
const MAX_FILE_BYTES: u64 = 32_000_000;

struct State {
    history: History,
    paused: bool,
    ignored: Vec<String>,
    /// Text recognised inside pictures and PDFs, by entry id. Empty means none was found.
    recognised: HashMap<String, String>,
    /// Failed tries and when to try again, by entry id.
    failed: HashMap<String, (u32, u64)>,
    /// A thread is about to save, after a series of imports.
    saving: bool,
    /// Wakes the recognition thread. None while the setting is off, which also ends the thread.
    recogniser: Option<SyncSender<()>>,
}

struct Shared {
    dir: PathBuf,
    state: Mutex<State>,
    sequence: Mutex<Option<PasteSequence>>,
    /// Change number of the last copy the watcher has dealt with.
    seen: AtomicU32,
}

/// Cheap to clone; every clone is the same history.
#[derive(Clone)]
pub struct ClipboardHistory(Arc<Shared>);

/// Recording stops when this is dropped.
pub struct ClipboardWatcher {
    _watch: watch::Watch,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Written beside the target and renamed over it, so a crash can't leave half a file.
fn write_encrypted(path: &Path, plain: &[u8]) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    fs::write(&temp, secret::protect(plain)?)
        .and_then(|()| fs::rename(&temp, path))
        .map_err(|e| format!("couldn't save {}: {e}", path.display()))
}

/// Missing is empty. Unreadable, for instance after a Windows password reset, is set aside for a fresh start.
fn read_encrypted<T: DeserializeOwned + Default>(path: &Path) -> Result<T, String> {
    let bytes = match fs::read(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(format!("couldn't read {}: {e}", path.display())),
        Ok(bytes) => bytes,
    };
    let parsed = secret::unprotect(&bytes).and_then(|p| serde_json::from_slice(&p).map_err(|e| e.to_string()));
    Ok(parsed.unwrap_or_else(|_| {
        let _ = fs::rename(path, path.with_extension("unreadable"));
        T::default()
    }))
}

/// Width and height, from the start every PNG has.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let head = png.strip_prefix(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")?;
    let number = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
    Some((number(0)?, number(4)?)).filter(|&(w, h)| (1..=30_000).contains(&w) && (1..=30_000).contains(&h))
}

/// Some(true) for a PDF, Some(false) for a picture Windows can open.
fn file_kind(path: &str) -> Option<bool> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => Some(true),
        "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "webp" | "heic" => Some(false),
        _ => None,
    }
}

/// Runs until the setting is turned off or the history is dropped, either of which closes the channel.
fn recognise_all(shared: &Weak<Shared>, woken: &Receiver<()>) {
    let mut wait = None;
    loop {
        let closed = match wait {
            None => woken.recv().is_err(),
            Some(ms) => woken.recv_timeout(Duration::from_millis(ms)) == Err(RecvTimeoutError::Disconnected),
        };
        if closed {
            return;
        }
        let Some(history) = shared.upgrade().map(ClipboardHistory) else { return };
        let item = match history.next_to_recognise() {
            Ok(item) => item,
            Err(retry_in) => {
                wait = retry_in;
                continue;
            }
        };
        if system::idle_ms() < IDLE_MS {
            wait = Some(u64::from(IDLE_MS));
            continue;
        }
        // A short rest between entries, during which turning it off takes effect.
        wait = Some(250);
        let read = history.recognise(&item);
        let mut state = history.lock();
        // Deleted while it was being read: keep nothing of it.
        if state.history.get(&item.id).is_none() {
            continue;
        }
        match read {
            Ok(text) => {
                state.recognised.insert(item.id, text);
                let _ = history.save_as("recognised.bin", &state.recognised);
            }
            Err(_) => {
                let tries = state.failed.entry(item.id).or_default();
                *tries = (tries.0 + 1, now() + RETRY_MS);
            }
        }
    }
}

impl ClipboardHistory {
    /// Opens the history kept in `dir`, or starts one. Use a folder under `%LOCALAPPDATA%`,
    /// which Windows doesn't sync. Files are encrypted for the signed-in Windows user.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, String> {
        let dir = dir.into();
        fs::create_dir_all(dir.join("images")).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let items: Vec<ClipItem> = read_encrypted(&dir.join("history.bin"))?;
        let recognised = read_encrypted(&dir.join("recognised.bin"))?;
        let state = State {
            history: History::new(items),
            paused: false,
            ignored: DEFAULT_IGNORED_APPS.iter().map(|s| s.to_string()).collect(),
            recognised,
            failed: HashMap::new(),
            saving: false,
            recogniser: None,
        };
        let (sequence, seen) = (Mutex::new(None), AtomicU32::new(0));
        let this = Self(Arc::new(Shared { dir, state: Mutex::new(state), sequence, seen }));
        this.delete_stray_images();
        let _ = fs::remove_dir_all(this.shown_dir());
        Ok(this)
    }

    /// Records new copies until the returned watcher is dropped. `on_change` runs on the watcher's thread.
    pub fn watch(&self, on_change: impl Fn() + Send + 'static) -> Result<ClipboardWatcher, String> {
        let this = self.clone();
        let _watch = watch::Watch::start(move || {
            if this.capture() {
                on_change();
            }
        })?;
        Ok(ClipboardWatcher { _watch })
    }

    /// Pinned entries first, then newest first. An empty query lists everything.
    pub fn search(&self, query: &str, filter: ClipFilter) -> Vec<ClipItem> {
        let state = self.lock();
        state.history.search(query, filter, state.recogniser.is_some().then_some(&state.recognised))
    }

    pub fn get(&self, id: &str) -> Option<ClipItem> {
        self.lock().history.get(id).cloned()
    }

    /// Every entry, newest first.
    pub fn all(&self) -> Vec<ClipItem> {
        self.lock().history.items.clone()
    }

    /// Adds an entry from a backup, another PC or another program. `png` is the picture of an image entry, whose id
    /// comes from there too. `replace`: see `History::restore`. Many can come at once, so the file is written once
    /// they stop, half a second later.
    pub fn restore(&self, mut item: ClipItem, png: Option<Vec<u8>>, replace: bool) -> Result<(), String> {
        let mut state = self.lock();
        if item.kind == ClipKind::Image {
            // The id names a file here, so nothing but letters and digits will do.
            if item.id.is_empty() || item.id.len() > 32 || !item.id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err("Some pictures can't be read.".into());
            }
            let known = state.history.get(&item.id).map(|i| i.kind);
            match known {
                Some(ClipKind::Image) => item.size = state.history.get(&item.id).and_then(|i| i.size),
                Some(_) => return Err("Some pictures can't be read.".into()),
                None => {
                    let png = png.ok_or("Some pictures are missing.")?;
                    item.size = Some(png_size(&png).ok_or("Some pictures can't be read.")?);
                    write_encrypted(&self.image_path(&item.id), &png)?;
                }
            }
        }
        let id = item.id.clone();
        let restored = state.history.restore(item, replace, now());
        let gone = restored.as_ref().cloned().unwrap_or_else(|_| if id.is_empty() { vec![] } else { vec![id] });
        self.forget_files(&gone);
        self.save_soon(&mut state);
        restored.map(drop)
    }

    /// Deletes entries another PC deleted, pinned or not.
    pub fn remove_where(&self, unwanted: impl Fn(&ClipItem) -> bool) {
        let mut state = self.lock();
        let ids: Vec<String> = state.history.items.iter().filter(|i| unwanted(i)).map(|i| i.id.clone()).collect();
        for id in &ids {
            let gone = state.history.remove(id);
            self.forget_files(&gone);
        }
        if !ids.is_empty() {
            self.save_soon(&mut state);
        }
    }

    fn save_soon(&self, state: &mut State) {
        if std::mem::replace(&mut state.saving, true) {
            return;
        }
        let this = self.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(500));
            let mut state = this.lock();
            state.saving = false;
            let _ = this.save(&mut state, vec![]);
            if let Some(wake) = &state.recogniser {
                let _ = wake.try_send(());
            }
        });
    }

    /// Puts an entry back on the clipboard and moves it to the top.
    pub fn copy(&self, id: &str) -> Result<(), String> {
        self.write(&self.item(id)?)?;
        self.promote(id)
    }

    /// As `copy`, but the entry keeps its place in the list.
    pub fn copy_in_place(&self, id: &str) -> Result<(), String> {
        self.write(&self.item(id)?)
    }

    /// As `copy`, but a file becomes its path. An image has no text, so it is copied as it is.
    pub fn copy_plain(&self, id: &str) -> Result<(), String> {
        let item = self.item(id)?;
        if item.kind == ClipKind::Image {
            return self.copy(id);
        }
        clip::write(&clip::Payload::Text(item.text), true)?;
        self.promote(id)
    }

    /// Paste Sequentially: pastes the newest entry into `window`, then the next older one on each further
    /// call. A new copy or a minute's pause starts over. Returns false when nothing is left to paste.
    /// History keeps its order. If the paste fails, the entry stays on the clipboard and the next call retries it.
    pub fn paste_next(&self, window: isize) -> Result<bool, String> {
        // One press at a time; a press during another's paste is dropped, as is a held key.
        let Ok(mut slot) = self.0.sequence.try_lock() else { return Ok(true) };
        if slot.as_ref().is_some_and(|s| s.is_settling(now())) {
            return Ok(true);
        }
        // A copy made just before the press must reach history first.
        for _ in 0..30 {
            if self.0.seen.load(Ordering::Acquire) == clip::change_number() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let items = self.lock().history.items.clone();
        let change = clip::change_number();
        let going = slot.take().filter(|s| s.continues(change, now()));
        let mut sequence = going.unwrap_or_else(|| PasteSequence::new(&items, change, now()));
        while let Some(item) = sequence.next(&items) {
            // An image or file that is gone is passed by. A busy clipboard is worth another press.
            match self.payload(&item) {
                Err(_) => continue,
                Ok(payload) => {
                    if let Err(e) = clip::write(&payload, true) {
                        sequence.retry();
                        *slot = Some(sequence);
                        return Err(e);
                    }
                }
            }
            let pasted = paste::paste_into(window);
            if pasted.is_err() {
                sequence.retry();
            }
            sequence.pasted(clip::change_number(), now());
            *slot = Some(sequence);
            return pasted.map(|()| true);
        }
        sequence.pasted(change, now());
        *slot = Some(sequence);
        Ok(false)
    }

    /// Changes the text of a text entry, which keeps its id, place and pin.
    pub fn edit(&self, id: &str, text: &str) -> Result<(), String> {
        let mut state = self.lock();
        state.history.set_text(id, text.to_owned())?;
        self.save(&mut state, vec![])
    }

    /// Whether searches also look inside copied pictures and PDFs. Off until turned on. While on, new ones
    /// are read one at a time when the PC is idle. What was read is kept when it is turned off.
    pub fn set_text_search(&self, on: bool) -> Result<(), String> {
        let mut state = self.lock();
        if on == state.recogniser.is_some() {
            return Ok(());
        }
        state.failed.clear();
        state.recogniser = None;
        if on {
            let (wake, woken) = sync_channel(1);
            let _ = wake.try_send(());
            let shared = Arc::downgrade(&self.0);
            thread::Builder::new()
                .name("clipboard-text".into())
                .spawn(move || recognise_all(&shared, &woken))
                .map_err(|e| e.to_string())?;
            state.recogniser = Some(wake);
        }
        Ok(())
    }

    /// Whether `text_inside` applies: an image, or a copied picture or PDF file.
    pub fn has_text_inside(item: &ClipItem) -> bool {
        item.kind == ClipKind::Image || (item.kind == ClipKind::File && file_kind(&item.text).is_some())
    }

    /// Copy Text: the text in an image, picture file or PDF, read now if it wasn't already.
    /// Empty if there is none. Can take seconds.
    pub fn text_inside(&self, id: &str) -> Result<String, String> {
        if let Some(text) = self.lock().recognised.get(id).filter(|t| !t.is_empty()) {
            return Ok(text.clone());
        }
        let item = self.item(id)?;
        if !Self::has_text_inside(&item) {
            return Err("only pictures and PDFs have text to read".into());
        }
        if item.kind == ClipKind::File && !Path::new(&item.text).exists() {
            return Err(format!("{} no longer exists", item.text));
        }
        self.recognise(&item)
    }

    /// The full image of an image entry.
    pub fn image_png(&self, id: &str) -> Option<Vec<u8>> {
        // Only ids from the history become paths, so a made-up id can't reach other files.
        self.lock().history.get(id).filter(|i| i.kind == ClipKind::Image)?;
        secret::unprotect(&fs::read(self.image_path(id)).ok()?).ok()
    }

    /// Writes a copied image to a file of its own, because the person wants to see it in its folder or drag it
    /// into another program. Entries are encrypted and this file is not, so it goes when the entry does, and
    /// otherwise the next time the history is opened.
    pub fn image_file(&self, id: &str) -> Result<PathBuf, String> {
        let png = self.image_png(id).ok_or("that image is no longer available")?;
        let path = self.shown_path(id);
        fs::create_dir_all(self.shown_dir()).and_then(|()| fs::write(&path, png)).map_err(|e| format!("couldn't save the image: {e}"))?;
        Ok(path)
    }

    pub fn toggle_pin(&self, id: &str) -> Result<(), String> {
        self.change(|h| {
            h.toggle_pin(id, now());
            vec![]
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.change(|h| h.remove(id))
    }

    /// Deletes everything except pinned entries.
    pub fn clear(&self) -> Result<(), String> {
        self.change(|h| h.clear())
    }

    /// Days to keep unpinned entries. `None` keeps them until the 10,000-entry limit.
    pub fn set_retention_days(&self, days: Option<u32>) -> Result<(), String> {
        self.change(|h| {
            h.retention_days = days;
            h.prune(now())
        })
    }

    pub fn set_paused(&self, paused: bool) {
        self.lock().paused = paused;
    }

    /// Programs never recorded, by file name such as `keepass.exe`. Replaces `DEFAULT_IGNORED_APPS`.
    pub fn set_ignored_apps(&self, apps: &[String]) {
        self.lock().ignored = apps.iter().map(|a| a.to_lowercase()).collect();
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn image_path(&self, id: &str) -> PathBuf {
        self.0.dir.join("images").join(format!("{id}.bin"))
    }

    fn shown_dir(&self) -> PathBuf {
        self.0.dir.join("shown")
    }

    fn shown_path(&self, id: &str) -> PathBuf {
        self.shown_dir().join(format!("Image {id}.png"))
    }

    fn item(&self, id: &str) -> Result<ClipItem, String> {
        self.lock().history.get(id).cloned().ok_or_else(|| "that entry is gone".into())
    }

    fn payload(&self, item: &ClipItem) -> Result<clip::Payload, String> {
        Ok(match item.kind {
            ClipKind::Text => clip::Payload::Text(item.text.clone()),
            ClipKind::File if !Path::new(&item.text).exists() => return Err(format!("{} no longer exists", item.text)),
            ClipKind::File => clip::Payload::File(item.text.clone()),
            ClipKind::Image => clip::Payload::Png(self.image_png(&item.id).ok_or("that image is gone")?),
        })
    }

    fn write(&self, item: &ClipItem) -> Result<(), String> {
        clip::write(&self.payload(item)?, true)
    }

    fn promote(&self, id: &str) -> Result<(), String> {
        self.change(|h| {
            h.promote(id, now());
            vec![]
        })
    }

    fn recognise(&self, item: &ClipItem) -> Result<String, String> {
        if item.kind == ClipKind::Image {
            return ocr::read(&self.image_png(&item.id).ok_or("that image is gone")?, false);
        }
        let Some(pdf) = file_kind(&item.text) else { return Ok(String::new()) };
        match fs::metadata(&item.text) {
            // A deleted file is final. Any other trouble may pass.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
            Err(e) => return Err(e.to_string()),
            Ok(m) if !m.is_file() || m.len() > MAX_FILE_BYTES => return Ok(String::new()),
            Ok(_) => {}
        }
        ocr::read(&fs::read(&item.text).map_err(|e| e.to_string())?, pdf)
    }

    /// The newest entry still to be read, or how long until a failed one may be tried again.
    fn next_to_recognise(&self) -> Result<ClipItem, Option<u64>> {
        let state = self.lock();
        let mut wait: Option<u64> = None;
        for item in &state.history.items {
            if !Self::has_text_inside(item) || state.recognised.contains_key(&item.id) {
                continue;
            }
            match state.failed.get(&item.id) {
                Some((tries, _)) if *tries >= MAX_TRIES => {}
                Some((_, at)) if *at > now() => wait = Some(wait.map_or(at - now(), |w| w.min(at - now()))),
                _ => return Ok(item.clone()),
            }
        }
        Err(wait)
    }

    fn change(&self, edit: impl FnOnce(&mut History) -> Vec<String>) -> Result<(), String> {
        let mut state = self.lock();
        let gone = edit(&mut state.history);
        self.save(&mut state, gone)
    }

    fn forget_files(&self, images: &[String]) {
        for id in images {
            let _ = fs::remove_file(self.image_path(id));
            let _ = fs::remove_file(self.shown_path(id));
        }
    }

    fn save(&self, state: &mut State, gone: Vec<String>) -> Result<(), String> {
        self.forget_files(&gone);
        // What was read inside an entry goes with the entry.
        let State { history, recognised, failed, .. } = state;
        let before = recognised.len();
        if before > 0 || !failed.is_empty() {
            recognised.retain(|id, _| history.get(id).is_some());
            failed.retain(|id, _| history.get(id).is_some());
        }
        let shrunk = recognised.len() < before;
        let saved = self.save_as("history.bin", &history.items);
        if shrunk {
            self.save_as("recognised.bin", recognised)?;
        }
        saved
    }

    fn save_as(&self, name: &str, value: &impl Serialize) -> Result<(), String> {
        write_encrypted(&self.0.dir.join(name), &serde_json::to_vec(value).map_err(|e| e.to_string())?)
    }

    /// Reads the clipboard once. True if history changed.
    fn capture(&self) -> bool {
        let change = clip::change_number();
        let added = self.capture_now();
        self.0.seen.store(change, Ordering::Release);
        added
    }

    fn capture_now(&self) -> bool {
        let ignored = {
            let state = self.lock();
            if state.paused {
                return false;
            }
            state.ignored.clone()
        };
        let Some(read) = clip::read(&ignored) else { return false };
        let source = read.source.as_deref();
        let mut state = self.lock();
        // Paused while the clipboard was being read.
        if state.paused {
            return false;
        }
        let capture = match read.content {
            clip::Content::Text(text) => Capture::Text(text),
            clip::Content::Files(files) => Capture::Files(files),
            clip::Content::Image { png, size } => {
                let newest = state.history.items.first().filter(|i| i.kind == ClipKind::Image).map(|i| i.id.clone());
                let same = |id: &String| {
                    fs::read(self.image_path(id)).ok().and_then(|b| secret::unprotect(&b).ok()).is_some_and(|b| b == png)
                };
                if newest.as_ref().is_some_and(same) {
                    return false;
                }
                let id = state.history.new_id(now());
                if write_encrypted(&self.image_path(&id), &png).is_err() {
                    return false;
                }
                Capture::Image { id, size }
            }
        };
        let (added, gone) = state.history.add(capture, source, now());
        if added {
            // Still in memory if the disk is full; the next change tries again.
            let _ = self.save(&mut state, gone);
            if let Some(wake) = &state.recogniser {
                let _ = wake.try_send(());
            }
        }
        added
    }

    /// Images whose entry was never saved, such as after a crash.
    fn delete_stray_images(&self) {
        let state = self.lock();
        let Ok(files) = fs::read_dir(self.0.dir.join("images")) else { return };
        for path in files.flatten().map(|f| f.path()) {
            let known = path.extension().is_some_and(|e| e == "bin")
                && path.file_stem().and_then(|s| s.to_str()).is_some_and(|id| state.history.get(id).is_some());
            if !known {
                let _ = fs::remove_file(path);
            }
        }
    }
}
