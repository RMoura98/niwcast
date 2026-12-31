//! Shared by notes and snippets: plain files in one folder, written safely.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// `sentence` has a `{}` for the file and one for the reason, so that it can be translated whole.
pub fn error(sentence: &str, path: &Path, e: &std::io::Error) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy();
    sentence.replacen("{}", &name, 1).replacen("{}", &e.to_string(), 1)
}

/// Only a plain file name reaches the folder: no other folder, drive or stream.
pub fn inside(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let plain = !name.starts_with('.') && !name.contains(['/', '\\', ':', '\0']) && is_markdown(name);
    if plain { Ok(folder.join(name)) } else { Err("That file isn't in the folder.".into()) }
}

fn is_markdown(name: &str) -> bool {
    name.len() > 3 && name.is_char_boundary(name.len() - 3) && name[name.len() - 3..].eq_ignore_ascii_case(".md")
}

pub struct Found {
    pub name: String,
    pub path: PathBuf,
    /// Milliseconds since 1970.
    pub modified: u64,
}

/// The `.md` files directly in the folder. A missing folder is an empty one.
pub fn list(folder: &Path) -> Result<Vec<Found>, String> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(error("Couldn't open {}: {}", folder, &e)),
    };
    // One unreadable file must not hide the rest.
    Ok(entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let path = inside(folder, &name).ok()?;
            let info = entry.metadata().ok().filter(fs::Metadata::is_file)?;
            let since = info.modified().ok()?.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            Some(Found { name, path, modified: since.as_millis() as u64 })
        })
        .collect())
}

/// Every file with its text. Fails unless all of them can be read, since sync takes a missing one as deleted.
pub fn read_all(folder: &Path) -> Result<Vec<(String, String)>, String> {
    list(folder)?.into_iter().map(|f| Ok((f.name, read(&f.path)?))).collect()
}

pub fn read(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| error("Couldn't read {}: {}", path, &e))?;
    String::from_utf8(bytes).map_err(|_| error("Couldn't read {}: {}", path, &std::io::Error::other("it isn't UTF-8 text")))
}

fn temporary(path: &Path, text: &str) -> std::io::Result<PathBuf> {
    let temp = path.with_file_name(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let written = fs::File::create_new(&temp).and_then(|mut f| {
        f.write_all(text.as_bytes())?;
        f.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&temp);
        return Err(e);
    }
    Ok(temp)
}

/// Replaces the file in one step, so a crash leaves the old text or the new, never half.
pub fn save(path: &Path, text: &str) -> Result<(), String> {
    let done = temporary(path, text).and_then(|temp| {
        fs::rename(&temp, path).inspect_err(|_| {
            let _ = fs::remove_file(&temp);
        })
    });
    done.map_err(|e| error("Couldn't save {}: {}", path, &e))
}

/// Writes a new file under the first free name `candidate(1)`, `candidate(2)`, … and returns the name.
pub fn create(folder: &Path, candidate: impl Fn(usize) -> String, text: &str) -> Result<String, String> {
    fs::create_dir_all(folder).map_err(|e| error("Couldn't create {}: {}", folder, &e))?;
    let taken: Vec<String> = list(folder)?.iter().map(|f| crate::fold(&f.name)).collect();
    for n in 1..10_000 {
        let name = candidate(n);
        if taken.contains(&crate::fold(&name)) {
            continue;
        }
        let path = inside(folder, &name)?;
        // `create_new` fails if someone else took the name in the meantime.
        match fs::File::create_new(&path).and_then(|mut f| f.write_all(text.as_bytes())) {
            Ok(()) => return Ok(name),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(error("Couldn't create {}: {}", &path, &e)),
        }
    }
    Err("There are too many files with that name.".into())
}

/// Moves a file to the Recycle Bin.
#[cfg(windows)]
pub fn recycle(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE,
        SHFILEOPSTRUCTW,
    };
    let full = std::path::absolute(path).map_err(|e| error("Couldn't delete {}: {}", path, &e))?;
    // The list of files ends with a second NUL.
    let from: Vec<u16> = full.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        // On a drive with no Recycle Bin, Windows asks before deleting for good.
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING).0 as u16,
        ..Default::default()
    };
    // SAFETY: `from` outlives the call.
    let code = unsafe { SHFileOperationW(&mut operation) };
    if code != 0 || operation.fAnyOperationsAborted.as_bool() || full.exists() {
        return Err(format!("Couldn't move {} to the Recycle Bin.", path.file_name().unwrap_or_default().to_string_lossy()));
    }
    Ok(())
}

/// Tests run here, so this is a folder beside the file instead.
#[cfg(not(windows))]
pub fn recycle(path: &Path) -> Result<(), String> {
    let bin = path.with_file_name(".recycled");
    fs::create_dir_all(&bin)
        .and_then(|_| fs::rename(path, bin.join(path.file_name().unwrap_or_default())))
        .map_err(|e| error("Couldn't delete {}: {}", path, &e))
}

#[cfg(test)]
pub fn test_folder() -> PathBuf {
    let path = std::env::temp_dir().join(format!("niwcast-test-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    path
}
