//! Asks where to save a file. Off Windows it takes the Downloads folder without asking.
use std::path::PathBuf;

/// `None` when the person cancels.
#[cfg(windows)]
pub fn pick(name: &str) -> Result<Option<PathBuf>, String> {
    use windows::{
        core::{w, HSTRING},
        Win32::{
            Foundation::ERROR_CANCELLED,
            System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE},
            UI::{
                Shell::{Common::COMDLG_FILTERSPEC, FileSaveDialog, IFileSaveDialog, FOS_FORCEFILESYSTEM, SIGDN_FILESYSPATH},
                WindowsAndMessaging::GetForegroundWindow,
            },
        },
    };
    let fail = |e: windows::core::Error| format!("The picker couldn't open: {}", e.message());
    let name = HSTRING::from(name);
    // SAFETY: no arguments. The chat window is in front when its menu was used. Kept as a number to cross to the thread.
    let owner = unsafe { GetForegroundWindow() }.0 as isize;
    let ask = move || {
        // SAFETY: COM is started and stopped on this thread, after everything made here is gone.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(fail)?;
            let result = (|| {
                let dialog: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?;
                dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Markdown"), pszSpec: w!("*.md") }])?;
                dialog.SetDefaultExtension(w!("md"))?;
                dialog.SetFileName(&name)?;
                let owner = windows::Win32::Foundation::HWND(owner as *mut _);
                if let Err(e) = dialog.Show((!owner.is_invalid()).then_some(owner)) {
                    return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e) };
                }
                let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let chosen = PathBuf::from(String::from_utf16_lossy(path.as_wide()));
                CoTaskMemFree(Some(path.0.cast()));
                Ok(Some(chosen))
            })();
            CoUninitialize();
            result.map_err(fail)
        }
    };
    std::thread::spawn(ask).join().map_err(|_| "The picker closed unexpectedly.".to_string())?
}

#[cfg(not(windows))]
pub fn pick(name: &str) -> Result<Option<PathBuf>, String> {
    let folder = crate::process::home().join("Downloads");
    folder.is_dir().then(|| Some(folder.join(name))).ok_or("Niwcast couldn't find your Downloads folder.".into())
}
