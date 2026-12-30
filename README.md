# Niwcast

Niwcast is a keyboard launcher for Windows, built with Tauri and Rust.

## Run it

You need [Rust](https://rustup.rs) (MSVC toolchain), the Visual Studio C++ Build Tools and WebView2, which comes with Windows 11.

```powershell
powershell -ExecutionPolicy Bypass -File run.ps1
```

Add `-Installer` to make a setup file in `installer\`. It installs for the current user without admin rights,
and adds WebView2 if it is missing. `scripts\prove-installer.ps1` tests installing, updating and uninstalling.

This builds Niwcast, starts it, and saves the output in `logs\build.log`. Press **Alt+Space** to open the panel. While another app, such as Raycast, holds Alt+Space, use **Alt+Shift+Space**.

| Key | Does |
|---|---|
| Type | Search |
| ↑ ↓ | Move |
| Enter | Run the main action |
| Ctrl+K | Show all actions |
| Ctrl+, | Open settings |
| Esc | Clear the text, go back, then close |

## Settings

Press Ctrl+, in the launcher, or choose Settings in the tray menu. Every command can have its own hotkey and alias
there. They are stored in `%APPDATA%\app.niwcast.launcher\settings.json`; close Niwcast before editing it by hand.

The app log is `%LOCALAPPDATA%\app.niwcast.launcher\logs\niwcast.log`. It never records what you type or copy.

## Layout

- `src-tauri`: the app (window, hotkey, tray, joining the parts)
- `ui`: the panel, plain HTML, CSS and JavaScript
- `crates/core`: search, calculator, emoji and quicklinks
- `crates/settings`: the settings window, hotkeys, aliases, backup and `niwcast://` links
- `crates/windows`: installed apps and clipboard history

## Licence

AGPL-3.0. Parts are ported from Tinycast. See [NOTICE.md](NOTICE.md).
