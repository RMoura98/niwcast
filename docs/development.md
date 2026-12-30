# Development

`run.ps1` builds Niwcast, starts it, and saves the output in `logs\build.log`.

`scripts\prove.ps1` tests the running app with real key presses. It takes over the keyboard for a short while.

## Settings and log

`%APPDATA%\app.niwcast.launcher\settings.json`. Restart Niwcast after a change. Set `hotkey` to `Alt+Space` once no
other app uses it.

The app log is `%LOCALAPPDATA%\app.niwcast.launcher\logs\niwcast.log`. It never records what you type or copy.

## Layout

- `src-tauri`: the app (window, hotkey, tray, joining the parts)
- `ui`: the panel, plain HTML, CSS and JavaScript
- `crates/core`: search, calculator, emoji and quicklinks
- `crates/windows`: installed apps and clipboard history
