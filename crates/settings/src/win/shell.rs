//! Start with Windows, the link scheme, file pickers, and which programs run.
use crate::{links::SCHEME, system::Pick, AT_LOGIN};
use niwcast_feature::Result;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::{Path, PathBuf}};
use windows::{
    core::{w, BOOL, HSTRING, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED, HWND, LPARAM, TRUE, WPARAM},
        System::{Com::*, Diagnostics::ToolHelp::*, Registry::*},
        UI::{Shell::{Common::COMDLG_FILTERSPEC, *}, WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, SW_SHOWNORMAL, WM_CLOSE}},
    },
};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_NAME: PCWSTR = w!("Niwcast");

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn read(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the buffer and its size in bytes match.
    let status = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size))
    };
    status.is_ok().then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
}

fn write(key: PCWSTR, name: PCWSTR, value: &str) -> Result {
    let value = wide(value);
    // SAFETY: the value ends in a zero and its size is in bytes.
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_SZ.0, Some(value.as_ptr().cast()), size_of_val(&value[..]) as u32)
    }
    .ok()
    .map_err(|e| format!("Windows refused the change: {}", e.message()))
}

fn program() -> Result<String> {
    std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
}

/// On only when the entry starts this very program, not a copy that was moved or deleted.
pub fn launch_at_login() -> bool {
    let (Some(entry), Ok(program)) = (read(RUN, RUN_NAME), program()) else { return false };
    starts(&entry, &program)
}

/// Entries from before `--at-login` count too.
pub(super) fn starts(entry: &str, program: &str) -> bool {
    entry.strip_suffix(AT_LOGIN).unwrap_or(entry).trim_end().trim_matches('"').eq_ignore_ascii_case(program)
}

/// Gives an earlier entry its flag.
pub fn renew_login_entry() {
    if launch_at_login() && read(RUN, RUN_NAME).is_some_and(|e| !e.ends_with(AT_LOGIN)) {
        let _ = set_launch_at_login(true);
    }
}

pub fn set_launch_at_login(on: bool) -> Result {
    if on {
        return write(RUN, RUN_NAME, &format!("\"{}\" {AT_LOGIN}", program()?));
    }
    // SAFETY: plain call; a missing value is fine.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME) };
    if launch_at_login() { Err("Windows refused the change.".into()) } else { Ok(()) }
}

pub fn register_links() -> Result {
    let root = format!(r"Software\Classes\{SCHEME}");
    let command = format!("\"{}\" \"%1\"", program()?);
    let command_key = HSTRING::from(format!(r"{root}\shell\open\command"));
    if read(PCWSTR(command_key.as_ptr()), PCWSTR::null()).as_deref() == Some(command.as_str()) {
        return Ok(());
    }
    let root = HSTRING::from(root);
    write(PCWSTR(root.as_ptr()), PCWSTR::null(), "URL:Niwcast")?;
    write(PCWSTR(root.as_ptr()), w!("URL Protocol"), "")?;
    write(PCWSTR(command_key.as_ptr()), PCWSTR::null(), &command)
}

pub fn pick(pick: Pick) -> Result<Option<PathBuf>> {
    // SAFETY: no arguments. The settings window is in front when its button was pressed.
    let owner = unsafe { GetForegroundWindow() }.0 as isize;
    std::thread::spawn(move || show_picker(pick, owner)).join().map_err(|_| "The picker closed unexpectedly.".to_string())?
}

fn show_picker(pick: Pick, owner: isize) -> Result<Option<PathBuf>> {
    let fail = |e: windows::core::Error| format!("The picker couldn't open: {}", e.message());
    // SAFETY: COM is started and stopped on this thread, after everything made here is gone.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(fail)?;
        let result = (|| {
            let dialog: IFileDialog = match &pick {
                Pick::Save(..) => CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER)?,
                _ => CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?,
            };
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
            if pick == Pick::Folder {
                options |= FOS_PICKFOLDERS;
            }
            dialog.SetOptions(options)?;
            if let Pick::Open(kind, extension) | Pick::Save(kind, extension, _) = &pick {
                let (kind, pattern) = (HSTRING::from(niwcast_feature::lang::tr(kind)), HSTRING::from(format!("*.{extension}")));
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: PCWSTR(pattern.as_ptr()) }])?;
                dialog.SetDefaultExtension(&HSTRING::from(*extension))?;
            }
            if let Pick::Save(_, _, name) = &pick {
                dialog.SetFileName(&HSTRING::from(name.as_str()))?;
            }
            let owner = HWND(owner as *mut _);
            if let Err(e) = dialog.Show((!owner.is_invalid()).then_some(owner)) {
                return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e) };
            }
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let path = PathBuf::from(String::from_utf16_lossy(name.as_wide()));
            CoTaskMemFree(Some(name.0.cast()));
            Ok(Some(path))
        })();
        CoUninitialize();
        result.map_err(fail)
    }
}

/// Opens File Explorer with the file selected.
pub fn reveal(path: &Path) -> Result {
    let fail = |e: windows::core::Error| format!("File Explorer couldn't open: {}", e.message());
    let path = wide(path);
    // SAFETY: COM on a thread of its own; the list from ILCreateFromPathW is freed once.
    std::thread::spawn(move || unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok().map_err(fail)?;
        let list = ILCreateFromPathW(PCWSTR(path.as_ptr()));
        let result = if list.is_null() {
            Err("That file is gone.".to_string())
        } else {
            let shown = SHOpenFolderAndSelectItems(list, None, 0).map_err(fail);
            ILFree(Some(list));
            shown
        };
        CoUninitialize();
        result
    })
    .join()
    .map_err(|_| "File Explorer couldn't open.".to_string())?
}

pub fn open_privacy(page: &str) -> Result {
    if !matches!(page, "privacy-microphone" | "privacy-webcam") {
        return Err("Unknown page.".into());
    }
    let address = HSTRING::from(format!("ms-settings:{page}"));
    // SAFETY: a fixed address from the list above.
    let code = unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL) }.0 as isize;
    if code > 32 { Ok(()) } else { Err("Windows Settings couldn't open.".into()) }
}

/// Windows keeps the answers of its privacy pages here: one for each device, and one for desktop apps as a whole.
/// The keys aren't documented, so anything unexpected counts as not known.
pub fn is_allowed(page: &str) -> Option<bool> {
    let device = match page {
        "privacy-microphone" => "microphone",
        "privacy-webcam" => "webcam",
        _ => return None,
    };
    let root = format!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{device}");
    let answer = |key: String| match read(PCWSTR(HSTRING::from(key).as_ptr()), w!("Value"))?.as_str() {
        "Allow" => Some(true),
        "Deny" => Some(false),
        _ => None,
    };
    match (answer(root.clone()), answer(format!(r"{root}\NonPackaged"))) {
        (Some(false), _) | (_, Some(false)) => Some(false),
        (Some(true), Some(true)) => Some(true),
        _ => None,
    }
}

/// Sends every window of that program what its close button sends. Nothing is forced.
pub fn ask_to_close(program: &str) {
    let mut ids = running(program);
    unsafe extern "system" fn each(window: HWND, ids: LPARAM) -> BOOL {
        // SAFETY: `ids` is the list below, which outlives the call to EnumWindows.
        unsafe {
            let ids = &*(ids.0 as *const Vec<u32>);
            let mut id = 0;
            GetWindowThreadProcessId(window, Some(&mut id));
            if ids.contains(&id) {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        TRUE
    }
    // SAFETY: as above.
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&raw mut ids as isize)); }
}

pub fn is_running(program: &str) -> bool {
    !running(program).is_empty()
}

/// The process ids of a program, by its file name.
fn running(program: &str) -> Vec<u32> {
    // SAFETY: the snapshot is closed below, and dwSize is set as the call needs.
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = vec![];
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).eq_ignore_ascii_case(program) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
        found
    }
}
