//! Starting with Windows, for this Windows user only. The registry is the one record of it, so it
//! also shows in Task Manager's Startup list. The installer's uninstaller removes the same value.

#[cfg(windows)]
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(windows)]
const NAME: &str = "Niwcast";

#[cfg(windows)]
pub fn is_on() -> bool {
    windows_registry::CURRENT_USER.open(KEY).and_then(|k| k.get_string(NAME)).is_ok()
}

#[cfg(windows)]
pub fn set(on: bool) -> Result<(), String> {
    let key = windows_registry::CURRENT_USER.create(KEY).map_err(|e| e.to_string())?;
    if on {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        key.set_string(NAME, format!("\"{}\"", exe.display())).map_err(|e| e.to_string())
    } else if is_on() {
        key.remove_value(NAME).map_err(|e| e.to_string())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn is_on() -> bool {
    false
}

#[cfg(not(windows))]
pub fn set(_on: bool) -> Result<(), String> {
    Err("only available on Windows".into())
}
