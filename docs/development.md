# Development

The steps to build it are in the [README](../README.md#install), under "Build it yourself".

`run.ps1` builds Niwcast, starts it, and saves the output in `logs\build.log`.

Add `-Installer` to `run.ps1` to make a setup file in `installer\`. It installs for the current user without admin
rights, and adds WebView2 if it is missing. `scripts\prove-installer.ps1` tests it.

## Tests

GitHub tests every pull request on its own Windows machines (`.github/workflows/windows.yml`): the automated tests, then
the real app with real keys and clicks, on made-up content. Reports and pictures are kept with each run for two weeks.
Anyone can see them.

To run the same tests on your PC:

- `scripts\prove-quiet.ps1` tests every feature without showing a window.
- `scripts\prove-round.ps1` runs all the tests on the screen, in about seven minutes. It takes over the keyboard and mouse,
  and stops when you touch either.

These need a person's PC: the camera, a real microphone, a real AI account, a real calendar, the volume box, the
tray menu's look, and how Niwcast looks on Windows 11. GitHub's machines run Windows Server and have no sound.

## Merging

`main` only takes commits that passed all the tests on GitHub, and its history can't be rewritten. Bring `main` into the
branch, wait for the tests of its pull request, and push that same commit: `git push origin my-branch:main`. GitHub then
marks the pull request as merged.

## Releases

1. Set the new version in `Cargo.toml` and `src-tauri/tauri.conf.json`, and run `cargo check` to update `Cargo.lock`.
2. Push a tag such as `v0.2.0`. GitHub builds and tests the setup file, signs it for updates and puts it in a draft release.
3. Write the notes and publish the draft. Installed copies then offer the update.
4. `.github/workflows/winget.yml` then sends the version to winget, as a pull request in microsoft/winget-pkgs. Microsoft reviews it,
   so `winget` can offer the version hours or days later.

Step 4 uses the texts in `packaging/winget` and the secret `WINGET_TOKEN`, a classic GitHub token with only `public_repo`. GitHub has no
narrower one that can open pull requests in someone else's repository. If a run fails, for example because the token expired, renew the token
and start the run again from the Actions page.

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
