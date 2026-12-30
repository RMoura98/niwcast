//! Opening links and choosing files on Windows. Opening follows Tinycast's
//! Features/Quicklinks/Service/QuicklinkLauncher.swift; the Windows calls are new.
use crate::system::{makes_new_window, stem, Program, System};
use niwcast_core::{DateStyle, DateWords, LocalTime};
use niwcast_notes_snippets::dates::{self, Locales, Moment};
use niwcast_feature::Result;
use niwcast_notes_snippets::text::TextBridge;
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::Path, path::PathBuf};
use windows::{
    core::{w, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::{Com::*, SystemInformation::GetLocalTime},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

pub struct Windows;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

/// The shell wants COM, which is started and stopped on a thread of its own.
fn on_shell_thread<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    std::thread::scope(|scope| {
        let thread = scope.spawn(|| {
            // SAFETY: paired with CoUninitialize below, after everything `work` made is gone.
            let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            started.ok().map_err(|e| format!("The Windows shell didn't start: {}", e.message()))?;
            let done = work();
            // SAFETY: as above.
            unsafe { CoUninitialize() };
            done
        });
        thread.join().unwrap_or_else(|_| Err("The Windows shell stopped unexpectedly.".into()))
    })
}

fn default_browser() -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // SAFETY: the buffer and its size in characters match.
    let found = unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_EXECUTABLE, w!("https"), w!("open"), Some(PWSTR(buffer.as_mut_ptr())), &mut size)
    };
    found.is_ok().then(|| String::from_utf16_lossy(&buffer[..(size as usize).saturating_sub(1).min(buffer.len())]))
}

fn run(program: &str, arguments: &str) -> Result {
    let folder = wide(Path::new(program).parent().unwrap_or(Path::new("")));
    let (file, arguments) = (wide(program), wide(arguments));
    on_shell_thread(|| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // NOASYNC because this thread ends right after the call.
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(arguments.as_ptr()),
            lpDirectory: PCWSTR(folder.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: `info` and the strings it points at outlive the call.
        unsafe { ShellExecuteExW(&mut info) }.map_err(|e| {
            if e.code() == ERROR_CANCELLED.to_hresult() { "Cancelled.".into() } else { format!("Windows couldn't open it: {}", e.message()) }
        })
    })
}

fn choose(save_as: Option<&str>) -> Result<Option<PathBuf>> {
    let fail = |e: windows::core::Error| format!("The file window couldn't open: {}", e.message());
    let name = save_as.map(HSTRING::from);
    on_shell_thread(move || {
        // SAFETY: COM runs on this thread, and the strings outlive the calls that read them.
        let chosen = || unsafe {
            let class = if name.is_some() { &FileSaveDialog } else { &FileOpenDialog };
            let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM)?;
            dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Quicklinks"), pszSpec: w!("*.json") }])?;
            dialog.SetDefaultExtension(w!("json"))?;
            if let Some(name) = &name {
                dialog.SetFileName(name)?;
            }
            // No owner: the panel closes when it loses the keyboard, and an owner would be blocked meanwhile.
            if let Err(e) = dialog.Show(None) {
                return if e.code() == ERROR_CANCELLED.to_hresult() { Ok(None) } else { Err(e) };
            }
            let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let chosen = PathBuf::from(String::from_utf16_lossy(path.as_wide()));
            CoTaskMemFree(Some(path.0.cast()));
            Ok(Some(chosen))
        };
        chosen().map_err(fail)
    })
}

/// Windows' own names and formats, as snippets use them.
#[derive(Debug)]
struct Region;

impl DateWords for Region {
    fn style(&self, at: LocalTime, style: DateStyle, locale: Option<&str>) -> String {
        let LocalTime { year, month, day, hour, minute, second } = at;
        let at = Moment { year: year.into(), month, day, hour, minute, second };
        let style = match style {
            DateStyle::Date => dates::Style::Date,
            DateStyle::Time => dates::Style::Time,
            DateStyle::DateTime => dates::Style::DateTime,
            DateStyle::Weekday => dates::Style::Weekday,
        };
        let written = dates::System.style(&at, style, locale);
        // Windows writes nothing for a language tag it can't read.
        if written.trim().is_empty() { dates::System.style(&at, style, None) } else { written }
    }
    fn month(&self, month: u32, short: bool) -> String {
        dates::System.month(month, short)
    }
    fn weekday(&self, day: u32, short: bool) -> String {
        dates::System.weekday(day, short)
    }
    fn half(&self, afternoon: bool) -> String {
        dates::System.half(afternoon)
    }
}

impl System for Windows {
    fn home(&self) -> String {
        std::env::var("USERPROFILE").unwrap_or_default()
    }

    fn local_time(&self) -> LocalTime {
        // SAFETY: no arguments.
        let t = unsafe { GetLocalTime() };
        LocalTime {
            year: t.wYear.into(),
            month: t.wMonth.into(),
            day: t.wDay.into(),
            hour: t.wHour.into(),
            minute: t.wMinute.into(),
            second: t.wSecond.into(),
        }
    }

    fn date_words(&self) -> Option<std::sync::Arc<dyn DateWords>> {
        Some(std::sync::Arc::new(Region))
    }

    fn programs(&self) -> Vec<Program> {
        let desktop = niwcast_windows::installed_apps().into_iter();
        desktop
            .filter_map(|app| Some(Program { path: app.path?, name: app.name }))
            .filter(|p| p.path.to_lowercase().ends_with(".exe"))
            .collect()
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn open(&self, target: &str, web: bool, program: Option<&str>, new_window: bool) -> Result {
        let browser = if web && new_window && program.is_none() { default_browser() } else { None };
        let new_window = web && new_window;
        match program.map(str::to_owned).or(browser.filter(|b| makes_new_window(b))) {
            Some(program) => {
                // A quote would end the argument early and start another one.
                if target.contains(['"', '\0']) {
                    return Err("That link has a quotation mark in it, so it can't be given to another program.".into());
                }
                let flag = if new_window && makes_new_window(&program) { "--new-window " } else { "" };
                // A backslash before the closing quote would escape it.
                let slash = if target.ends_with('\\') { "\\" } else { "" };
                run(&program, &format!("{flag}\"{target}{slash}\"")).map_err(|e| format!("{}: {e}", stem(&program)))
            }
            None if web => niwcast_windows::open_url(target),
            None => niwcast_windows::open_target(target),
        }
    }

    fn reveal(&self, path: &str) -> Result {
        let fail = |e: windows::core::Error| format!("File Explorer couldn't open: {}", e.message());
        let path = wide(path.replace('/', "\\"));
        on_shell_thread(|| {
            // SAFETY: the list from ILCreateFromPathW is freed once, after its last use.
            unsafe {
                let list = ILCreateFromPathW(PCWSTR(path.as_ptr()));
                if list.is_null() {
                    return Err("That file is gone.".to_string());
                }
                let shown = SHOpenFolderAndSelectItems(list, None, 0).map_err(fail);
                ILFree(Some(list));
                shown
            }
        })
    }

    fn choose_file(&self) -> Result<Option<PathBuf>> {
        choose(None)
    }

    fn choose_destination(&self, name: &str) -> Result<Option<PathBuf>> {
        choose(Some(name))
    }

    fn selection(&self, window: isize) -> Option<String> {
        TextBridge.read_selection(&TextBridge.target_from(window)?, true).ok().flatten()
    }
}
