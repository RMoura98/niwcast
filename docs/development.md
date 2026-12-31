# Development

The steps to build it are in the [README](../README.md#install), under "Build it yourself".

`run.ps1` builds Niwcast, starts it, and saves the output in `logs\build.log`.

`scripts\prove.ps1` tests the running app with real key presses. It takes over the keyboard for a short while.

## Settings and log

`%APPDATA%\app.niwcast.launcher\settings.json`. Restart Niwcast after a change. On `main`, the default `hotkey` is
`Alt+Shift+Space`. The first release changes it to `Alt+Space`.

The app log is `%LOCALAPPDATA%\app.niwcast.launcher\logs\niwcast.log`. It never records what you type or copy.

## Layout

- `src-tauri`: the app (window, hotkey, tray, joining the parts)
- `ui`: the panel, plain HTML, CSS and JavaScript
- `crates/windows`: installed apps and clipboard history, not joined to the panel yet
