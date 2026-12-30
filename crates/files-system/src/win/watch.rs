//! Tells which folders changed, with ReadDirectoryChangesW.

use super::wide;
use crate::files::policy::join;
use crate::files::{Change, Watch};
use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::thread::JoinHandle;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_NOTIFY_ENUM_DIR, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
    FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects, INFINITE};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

/// AppData alone can fill a small buffer in a moment.
const BUFFER: usize = 512 * 1024;

struct Handle(HANDLE);
// SAFETY: these handles may be used from any thread.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Watcher {
    stop: std::sync::Arc<Handle>,
    threads: Vec<JoinHandle<()>>,
}
impl Watch for Watcher {}

impl Drop for Watcher {
    fn drop(&mut self) {
        // SAFETY: the event is open. The threads end by themselves.
        let _ = unsafe { SetEvent(self.stop.0) };
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

pub fn start(roots: &[String], changes: Sender<Change>) -> Option<Box<dyn Watch>> {
    // SAFETY: an unnamed event that stays set once it is set.
    let stop = std::sync::Arc::new(Handle(unsafe { CreateEventW(None, true, false, None) }.ok()?));
    let threads = roots
        .iter()
        .filter_map(|root| {
            let folder = open(root)?;
            let (root, changes, stop) = (root.clone(), changes.clone(), stop.clone());
            Some(std::thread::spawn(move || {
                let _ = watch(&root, &folder, &stop, &changes);
            }))
        })
        .collect();
    Some(Box::new(Watcher { stop, threads }))
}

fn open(root: &str) -> Option<Handle> {
    let path = wide(root);
    // SAFETY: `path` outlives the call. Sharing everything keeps the folder free for other programs.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(path.as_ptr()),
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
            None,
        )
    };
    handle.ok().map(Handle)
}

fn watch(root: &str, folder: &Handle, stop: &Handle, changes: &Sender<Change>) -> Option<()> {
    // SAFETY: an unnamed event that resets itself.
    let ready = Handle(unsafe { CreateEventW(None, false, false, None) }.ok()?);
    // u32, because Windows wants the buffer aligned to that.
    let mut buffer = vec![0u32; BUFFER / 4];
    loop {
        let mut state = OVERLAPPED { hEvent: ready.0, ..Default::default() };
        let mut bytes = 0;
        // SAFETY: `buffer` and `state` stay in place until the read has ended, which every path below waits for.
        unsafe {
            ReadDirectoryChangesW(
                folder.0,
                buffer.as_mut_ptr().cast(),
                BUFFER as u32,
                true,
                FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE,
                None,
                Some(&mut state),
                None,
            )
            .ok()?;
            let first = WaitForMultipleObjects(&[ready.0, stop.0], false, INFINITE);
            if first != WAIT_OBJECT_0 {
                let _ = CancelIoEx(folder.0, Some(&state));
                let _ = GetOverlappedResult(folder.0, &state, &mut bytes, true);
                return None;
            }
            if let Err(e) = GetOverlappedResult(folder.0, &state, &mut bytes, true) {
                if e.code() != ERROR_NOTIFY_ENUM_DIR.to_hresult() {
                    return None;
                }
                bytes = 0;
            }
        }
        // No bytes means more changed than fits.
        if bytes == 0 {
            changes.send(Change::Lost).ok()?;
            continue;
        }
        let words: Vec<u16> = buffer[..(bytes as usize).div_ceil(4)].iter().flat_map(|w| [*w as u16, (*w >> 16) as u16]).collect();
        for parent in parents(&words) {
            changes.send(Change::Folder(if parent.is_empty() { root.to_owned() } else { join(root, &parent) })).ok()?;
        }
    }
}

/// The folders holding the names in a list of FILE_NOTIFY_INFORMATION, as 16-bit words:
/// next offset (2), action (2), name length in bytes (2), name.
fn parents(words: &[u16]) -> HashSet<String> {
    let number = |at: usize| Some(usize::from(*words.get(at)?) | usize::from(*words.get(at + 1)?) << 16);
    let mut found = HashSet::new();
    let mut at = 0;
    while let (Some(next), Some(len)) = (number(at), number(at + 4)) {
        let Some(name) = words.get(at + 6..at + 6 + len / 2) else { break };
        let name = String::from_utf16_lossy(name);
        found.insert(name.rsplit_once('\\').map_or(String::new(), |(p, _)| p.to_owned()));
        if next == 0 {
            break;
        }
        at += next / 2;
    }
    found
}
