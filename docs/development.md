# Development

## Build from source

On Windows 11, with [Rust](https://rustup.rs) (MSVC) and the Visual Studio C++ Build Tools:

```powershell
git clone https://github.com/RMoura98/niwcast
cd niwcast
powershell -ExecutionPolicy Bypass -File run.ps1
```

`run.ps1` builds Niwcast, starts it, and saves the output in `logs\build.log`.

Add `-Installer` to make a setup file in `installer\`. It installs for the current user without admin rights, and adds
WebView2 if it is missing. `scripts\prove-installer.ps1` tests installing, updating and uninstalling.

`scripts\prove.ps1` tests the running app with real key presses. It takes over the keyboard for a short while.

## Settings and log

`%APPDATA%\app.niwcast.launcher\settings.json`. Restart Niwcast after a change. The default `hotkey` is `Alt+Space`.
While another app holds it, Niwcast uses `Alt+Shift+Space`.

The app log is `%LOCALAPPDATA%\app.niwcast.launcher\logs\niwcast.log`. It never records what you type or copy.

## Layout

- `src-tauri`: the app (window, hotkey, tray, joining the parts)
- `ui`: the panel, plain HTML, CSS and JavaScript
- `crates/core`: search, calculator, emoji and quicklinks
- `crates/windows`: installed apps and clipboard history
