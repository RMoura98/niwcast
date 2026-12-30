//! Clipboard history as the app uses it: watching, storing, copying back.
//! Capture order and the internal marker follow Tinycast's
//! `Features/Clipboard/Service/ClipboardManager.swift` and `Paster.swift` (AGPL-3.0).

use crate::history::{Capture, ClipFilter, ClipItem, ClipKind, History, DEFAULT_IGNORED_APPS};
use crate::win::{clip, secret, watch};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

struct State {
    history: History,
    paused: bool,
    ignored: Vec<String>,
}

struct Shared {
    dir: PathBuf,
    state: Mutex<State>,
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

impl ClipboardHistory {
    /// Opens the history kept in `dir`, or starts one. Use a folder under `%LOCALAPPDATA%`,
    /// which Windows doesn't sync. Files are encrypted for the signed-in Windows user.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self, String> {
        let dir = dir.into();
        fs::create_dir_all(dir.join("images")).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        let file = dir.join("history.bin");
        let items = match fs::read(&file) {
            Err(e) if e.kind() == ErrorKind::NotFound => vec![],
            Err(e) => return Err(format!("couldn't read {}: {e}", file.display())),
            Ok(bytes) => {
                let parsed = secret::unprotect(&bytes)
                    .and_then(|plain| serde_json::from_slice::<Vec<ClipItem>>(&plain).map_err(|e| e.to_string()));
                parsed.unwrap_or_else(|_| {
                    // Unreadable, for instance after a Windows password reset: set it aside and start over.
                    let _ = fs::rename(&file, dir.join("history.unreadable"));
                    vec![]
                })
            }
        };
        let state = State {
            history: History::new(items),
            paused: false,
            ignored: DEFAULT_IGNORED_APPS.iter().map(|s| s.to_string()).collect(),
        };
        let this = Self(Arc::new(Shared { dir, state: Mutex::new(state) }));
        this.delete_stray_images();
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
        self.lock().history.search(query, filter)
    }

    /// Puts an entry back on the clipboard and moves it to the top.
    pub fn copy(&self, id: &str) -> Result<(), String> {
        let item = self.lock().history.get(id).cloned().ok_or("that entry is gone")?;
        let payload = match item.kind {
            ClipKind::Text => clip::Payload::Text(item.text),
            ClipKind::File if !Path::new(&item.text).exists() => return Err(format!("{} no longer exists", item.text)),
            ClipKind::File => clip::Payload::File(item.text),
            ClipKind::Image => clip::Payload::Png(self.image_png(id).ok_or("that image is gone")?),
        };
        clip::write(&payload, true)?;
        self.change(|h| {
            h.promote(id, now());
            vec![]
        })
    }

    /// The full image of an image entry.
    pub fn image_png(&self, id: &str) -> Option<Vec<u8>> {
        // Only ids from the history become paths, so a made-up id can't reach other files.
        self.lock().history.get(id).filter(|i| i.kind == ClipKind::Image)?;
        secret::unprotect(&fs::read(self.image_path(id)).ok()?).ok()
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

    /// Days to keep unpinned entries. `None` keeps them until the 1000-entry limit.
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

    fn change(&self, edit: impl FnOnce(&mut History) -> Vec<String>) -> Result<(), String> {
        let mut state = self.lock();
        let gone = edit(&mut state.history);
        self.save(&state.history, gone)
    }

    fn save(&self, history: &History, gone: Vec<String>) -> Result<(), String> {
        let json = serde_json::to_vec(&history.items).map_err(|e| e.to_string())?;
        for id in gone {
            let _ = fs::remove_file(self.image_path(&id));
        }
        write_encrypted(&self.0.dir.join("history.bin"), &json)
    }

    /// Reads the clipboard once. True if history changed.
    fn capture(&self) -> bool {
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
            let _ = self.save(&state.history, gone);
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
