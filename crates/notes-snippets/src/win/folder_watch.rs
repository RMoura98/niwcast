//! Says when a file in a folder changed. After Tinycast (AGPL-3.0): Tinycast/Features/Snippets/Model/SnippetsStore.swift
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};

/// Editors save in several steps, so this waits until the folder has been quiet for a moment.
const QUIET: u32 = 300;

struct Stop(HANDLE);
// SAFETY: an event may be used from any thread.
unsafe impl Send for Stop {}
// SAFETY: as above.
unsafe impl Sync for Stop {}

impl Drop for Stop {
    fn drop(&mut self) {
        // SAFETY: made in `start` and closed only here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Changes(HANDLE);
// SAFETY: as for `Stop`.
unsafe impl Send for Changes {}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: made in `start` and closed only here.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// Stops when dropped.
pub struct FolderWatch {
    folder: PathBuf,
    stop: Arc<Stop>,
    running: Arc<AtomicBool>,
}

impl FolderWatch {
    /// `changed` runs on the watching thread. Fails if the folder isn't there.
    pub fn start(folder: &Path, changed: impl Fn() + Send + 'static) -> Result<Self, String> {
        let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
        let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
        // SAFETY: `path` ends with a NUL and outlives the call. Both handles are closed by their owners.
        let (changes, stop) = unsafe {
            let changes = FindFirstChangeNotificationW(PCWSTR(path.as_ptr()), false, kinds).map_err(|e| e.message())?;
            let changes = Changes(changes);
            (changes, Arc::new(Stop(CreateEventW(None, true, false, None).map_err(|e| e.message())?)))
        };
        let running = Arc::new(AtomicBool::new(true));
        let (ours, on) = (stop.clone(), running.clone());
        std::thread::Builder::new()
            .name("snippets-folder".into())
            .spawn(move || {
                watch(&changes, &ours, &changed);
                on.store(false, Ordering::SeqCst);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { folder: folder.into(), stop, running })
    }

    /// False once the folder is gone, for example with its drive.
    pub fn watches(&self, folder: &Path) -> bool {
        self.folder == folder && self.running.load(Ordering::SeqCst)
    }
}

impl Drop for FolderWatch {
    fn drop(&mut self) {
        // Not joined: the thread may be the one that drops this.
        // SAFETY: the event is open while `stop` is held.
        let _ = unsafe { SetEvent(self.stop.0) };
    }
}

fn watch(changes: &Changes, stop: &Stop, changed: &impl Fn()) {
    const CHANGED: WAIT_EVENT = WAIT_EVENT(WAIT_OBJECT_0.0 + 1);
    let handles = [stop.0, changes.0];
    let mut wait = INFINITE;
    loop {
        // SAFETY: both handles are open while they are borrowed.
        match unsafe { WaitForMultipleObjects(&handles, false, wait) } {
            CHANGED => {
                // Asked for again before reading, so nothing in between is missed.
                // SAFETY: as above.
                if unsafe { FindNextChangeNotification(changes.0) }.is_err() {
                    return changed();
                }
                wait = QUIET;
            }
            WAIT_TIMEOUT => {
                changed();
                wait = INFINITE;
            }
            _ => return,
        }
    }
}
