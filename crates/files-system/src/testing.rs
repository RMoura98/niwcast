//! A stand-in for Windows that only takes notes, so no test can shut down a PC or remove anything.

use crate::ops::*;
use crate::system::Action;
use niwcast_feature::Result;
use std::path::PathBuf;
use std::sync::Mutex;

pub fn temp_dir(name: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("niwcast-test-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().map(|d| PathBuf::from(d.to_str().unwrap().trim_start_matches(r"\\?\"))).unwrap()
}

#[derive(Default)]
pub struct FakeOps {
    pub calls: Mutex<Vec<String>>,
    pub level: Mutex<f32>,
    pub bin: u64,
    pub apps: Mutex<Vec<Installed>>,
    pub roots: Vec<String>,
}

impl FakeOps {
    fn note(&self, call: impl Into<String>) {
        self.calls.lock().unwrap().push(call.into());
    }
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.calls.lock().unwrap())
    }
}

impl Ops for FakeOps {
    fn system(&self, action: Action, _: isize) -> Result<Option<String>> {
        self.note(format!("system {action:?}"));
        if action == Action::Hibernate {
            return Err("Hibernation is turned off on this PC.".into());
        }
        Ok(None)
    }
    fn volume(&self) -> Result<Volume> {
        Ok(Volume { level: *self.level.lock().unwrap(), muted: false })
    }
    fn set_volume(&self, level: f32) -> Result {
        *self.level.lock().unwrap() = level;
        Ok(())
    }
    fn toggle_mute(&self, microphone: bool) -> Result<bool> {
        self.note(format!("mute {microphone}"));
        Ok(true)
    }
    fn recycle_bin_items(&self) -> Result<u64> {
        Ok(self.bin)
    }
    fn open_windows(&self) -> Vec<OpenWindow> {
        vec![OpenWindow { handle: 1, title: "Notes".into() }]
    }
    fn close_windows(&self, windows: &[OpenWindow]) {
        self.note(format!("close {}", windows.len()));
    }
    fn open(&self, path: &str) -> Result {
        self.note(format!("open {path}"));
        Ok(())
    }
    fn reveal(&self, path: &str) -> Result {
        self.note(format!("reveal {path}"));
        Ok(())
    }
    fn copy_file(&self, path: &str) -> Result {
        self.note(format!("copy {path}"));
        Ok(())
    }
    fn paste_into(&self, _: isize) -> Result {
        self.note("paste");
        Ok(())
    }
    fn recycle(&self, paths: &[String]) -> Result {
        for p in paths {
            self.note(format!("recycle {p}"));
        }
        Ok(())
    }
    fn icon(&self, _: &str, _: u32) -> Option<Vec<u8>> {
        None
    }
    fn thumbnail(&self, _: &str, _: u32) -> Option<Vec<u8>> {
        None
    }
    fn is_online_only(&self, path: &str) -> bool {
        path.contains("online")
    }
    fn pdf_pages(&self, _: &str, _: u32) -> Option<Vec<(f32, f32)>> {
        Some(vec![(595.0, 842.0)])
    }
    fn pdf_page(&self, _: &str, page: u32, _: u32) -> Option<Vec<u8>> {
        (page == 0).then(|| b"png".to_vec())
    }
    fn close_preview(&self) {}
    fn drag(&self, path: &str) -> Result<bool> {
        self.note(format!("drag {path}"));
        Ok(true)
    }
    fn share(&self, path: &str) -> Result {
        self.note(format!("share {path}"));
        Ok(())
    }
    fn place(&self, _: f64, _: f64, _: f64) -> Option<(i32, i32)> {
        Some((1, 2))
    }
    fn show_window(&self, _: &str, _: Option<(i32, i32)>) -> bool {
        false
    }
    fn choose_folder(&self, _: &str) -> Option<String> {
        self.roots.first().cloned()
    }
    fn installed(&self) -> Vec<Installed> {
        self.apps.lock().unwrap().clone()
    }
    fn is_installed(&self, app: &Installed) -> bool {
        self.apps.lock().unwrap().contains(app)
    }
    fn uninstall(&self, app: &Installed) -> Result {
        self.note(format!("uninstall {}", app.name));
        self.apps.lock().unwrap().retain(|a| a != app);
        Ok(())
    }
    fn leftover_roots(&self) -> Vec<String> {
        self.roots.clone()
    }
}
