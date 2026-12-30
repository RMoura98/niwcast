//! Everything that calls Windows. Written for Niwcast; Tinycast has no Windows code.

mod apps;
mod audio;
mod power;
mod share;
mod shell;
pub mod watch;

use crate::ops::*;
use crate::system::Action;
use niwcast_feature::Result;
use std::sync::Mutex;
use windows::core::PWSTR;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    COINIT_MULTITHREADED,
};

/// UTF-16 with a closing NUL.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Copies a string Windows allocated, then frees it.
fn take_string(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: only used on NUL-terminated strings that must be freed with CoTaskMemFree.
    unsafe {
        let s = String::from_utf16_lossy(p.as_wide());
        CoTaskMemFree(Some(p.0 as *const _));
        Some(s)
    }
}

fn on_thread<T: Send>(mode: COINIT, work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: paired with CoUninitialize on this thread, after `work` has dropped its objects.
            unsafe {
                CoInitializeEx(None, mode).ok().map_err(|e| e.message())?;
                let result = work();
                CoUninitialize();
                result
            }
        })
        .join()
        .unwrap_or_else(|_| Err("Windows didn't answer.".into()))
    })
}

/// Shell calls run on a thread of their own, so the caller's COM setup never matters.
fn on_shell_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    on_thread(COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE, work)
}

/// For Windows Runtime calls that wait.
fn on_free_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    on_thread(COINIT_MULTITHREADED, work)
}

#[derive(Default)]
pub struct Windows {
    /// What "minimize the others" minimized, so the way back restores just those.
    minimized: Mutex<Vec<isize>>,
}

impl Ops for Windows {
    fn system(&self, action: Action, target: isize) -> Result<Option<String>> {
        use Action::*;
        match action {
            LockScreen => power::lock()?,
            Sleep => power::sleep(false)?,
            Hibernate => power::sleep(true)?,
            SleepDisplays => power::displays_off(),
            Restart | ShutDown | LogOut => power::end_session(action)?,
            ShowScreenSaver => power::screen_saver()?,
            PlayPause | NextTrack | PreviousTrack => power::media_key(action)?,
            ShowDesktop => shell::toggle_desktop()?,
            ToggleAppearance => {
                let dark = power::toggle_appearance()?;
                return Ok(Some(if dark { "Dark appearance" } else { "Light appearance" }.into()));
            }
            OpenTrash => self.open("shell:RecycleBinFolder")?,
            EmptyTrash => {
                shell::empty_recycle_bin()?;
                return Ok(Some("Recycle Bin emptied".into()));
            }
            EjectAllDisks => return power::eject_all().map(Some),
            ToggleHiddenFiles => {
                let shown = shell::toggle_hidden_files()?;
                return Ok(Some(if shown { "Hidden files shown" } else { "Hidden files hidden" }.into()));
            }
            HideOthers => {
                let gone = shell::minimize_others(target);
                if !gone.is_empty() {
                    *self.minimized.lock().unwrap_or_else(|e| e.into_inner()) = gone;
                }
            }
            UnhideAll => {
                let list = std::mem::take(&mut *self.minimized.lock().unwrap_or_else(|e| e.into_inner()));
                if shell::restore(&list) == 0 {
                    return Ok(Some("Niwcast hasn't minimized any window".into()));
                }
            }
            ToggleBluetooth => {
                let on = power::toggle_bluetooth()?;
                return Ok(Some(if on { "Bluetooth on" } else { "Bluetooth off" }.into()));
            }
            // These go through their own calls.
            ToggleMute | ToggleMicrophoneMute | VolumeUp | VolumeDown | SetVolume | Volume0 | Volume25 | Volume50 | Volume75 | Volume100 | QuitAllApps => {}
        }
        Ok(None)
    }

    fn volume(&self) -> Result<Volume> {
        audio::volume()
    }
    fn set_volume(&self, level: f32) -> Result {
        audio::set_volume(level)
    }
    fn toggle_mute(&self, microphone: bool) -> Result<bool> {
        audio::toggle_mute(microphone)
    }
    fn recycle_bin_items(&self) -> Result<u64> {
        shell::recycle_bin_items()
    }
    fn open_windows(&self) -> Vec<OpenWindow> {
        shell::open_windows()
    }
    fn close_windows(&self, windows: &[OpenWindow]) {
        shell::close_windows(windows);
    }
    fn open(&self, path: &str) -> Result {
        shell::open(path, "")
    }
    fn reveal(&self, path: &str) -> Result {
        shell::reveal(path)
    }
    fn copy_file(&self, path: &str) -> Result {
        shell::copy_file(path)
    }
    fn paste_into(&self, window: isize) -> Result {
        niwcast_windows::paste_into(window)
    }
    fn recycle(&self, paths: &[String]) -> Result {
        shell::recycle(paths)
    }
    fn icon(&self, path: &str, size: u32) -> Option<Vec<u8>> {
        let app = niwcast_windows::App {
            id: String::new(),
            name: String::new(),
            kind: niwcast_windows::AppKind::Desktop,
            path: None,
            subtitle: None,
            keywords: vec![],
            shell_target: path.into(),
        };
        niwcast_windows::icon_png(&app, size)
    }
    fn thumbnail(&self, path: &str, size: u32) -> Option<Vec<u8>> {
        shell::thumbnail(path, size)
    }
    fn is_online_only(&self, path: &str) -> bool {
        shell::is_online_only(path)
    }
    fn pdf_pages(&self, path: &str, limit: u32) -> Option<Vec<(f32, f32)>> {
        share::pdf_pages(path, limit)
    }
    fn pdf_page(&self, path: &str, page: u32, width: u32) -> Option<Vec<u8>> {
        share::pdf_page(path, page, width)
    }
    fn close_preview(&self) {
        share::close_pdf();
    }
    fn drag(&self, path: &str) -> Result<bool> {
        share::drag(path)
    }
    fn share(&self, path: &str) -> Result {
        share::share(path)
    }
    fn place(&self, down: f64, width: f64, height: f64) -> Option<(i32, i32)> {
        share::screen(down, width, height)
    }
    fn show_window(&self, title: &str, at: Option<(i32, i32)>) -> bool {
        share::show_window(title, at)
    }
    fn choose_folder(&self, title: &str) -> Option<String> {
        shell::choose_folder(title)
    }
    fn installed(&self) -> Vec<Installed> {
        apps::installed()
    }
    fn is_installed(&self, app: &Installed) -> bool {
        apps::is_installed(app)
    }
    fn uninstall(&self, app: &Installed) -> Result {
        apps::uninstall(app)
    }
    fn leftover_roots(&self) -> Vec<String> {
        apps::leftover_roots()
    }
}

#[cfg(test)]
mod tests;
