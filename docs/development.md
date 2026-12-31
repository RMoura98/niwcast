# Development

The steps to build it are in the [README](../README.md#install), under "Build it yourself".

`run.ps1` builds Niwcast, starts it, and saves the output in `logs\build.log`.

`scripts\prove.ps1` tests the running app with real key presses. It takes over the keyboard for a short while.

Add `-Installer` to `run.ps1` to make a setup file in `installer\`. It installs for the current user without admin
rights, and adds WebView2 if it is missing. `scripts\prove-installer.ps1` tests it.

## Releases

1. Set the new version in `Cargo.toml` and `src-tauri/tauri.conf.json`, and run `cargo check` to update `Cargo.lock`.
2. Push a tag such as `v0.2.0`. GitHub builds and tests the setup file, signs it for updates and puts it in a draft release.
3. Write the notes and publish the draft. Installed copies then offer the update.

[CODE_SIGNING.md](../CODE_SIGNING.md) has the Windows signature, which has to be approved by hand during step 2.

## Settings and log

`%APPDATA%\app.niwcast.launcher\settings.json`. Restart Niwcast after a change. The default `hotkey` is `Alt+Space`.
While another app holds it, Niwcast uses `Alt+Shift+Space`.

The app log is `%LOCALAPPDATA%\app.niwcast.launcher\logs\niwcast.log`. It never records what you type or copy.

## Layout

- `src-tauri`: the app (window, hotkey, tray, joining the parts)
- `ui`: the panel, plain HTML, CSS and JavaScript
- `crates/core`: search, calculator, emoji and quicklinks
- `crates/windows`: installed apps and clipboard history
- The other folders in `crates` hold one area each, such as `notes-snippets` or `dictation`
