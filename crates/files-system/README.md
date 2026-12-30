# niwcast-files-system

File search, system commands, custom commands and uninstalling for Niwcast. AGPL-3.0-only. Logic is ported from
[Tinycast](https://github.com/abue-ammar/tinycast); each ported file names its source. The Windows code is new.

## 1. Commands and views

| Command id | Title | Does |
|---|---|---|
| `search-files` | Search Files | view `files`: list, type filter (Tab), preview, actions |
| `rebuild-index` | Rebuild File Index | reads the folders again |
| `uninstall` | Uninstall Application | view `uninstall`, drawn by the app |
| `sys.<id>` | 31 system commands, all in `src/system.rs` | lock, sleep, volume, media keys, Recycle Bin and so on |
| `create-command`, `search-commands` | Create / Search Custom Commands | views `command-editor`, `commands` (drawn by the app) |
| `command-output` | Show Command Output | view `output`, live |
| `import-scripts` | Import Raycast Scripts | asks for a folder; takes `.ps1`, `.py` and `.js` |
| `cmd.<id>` | each custom command | runs it, after `command-arguments` or `confirm` if needed |

Other views: `volume` (app-drawn; typing `35` sets 35%), `confirm`, `leftovers`. With "Include file results in the launcher" on,
`search()` adds up to five files to the main search.

**Asking first.** Restart, Shut Down, Log Out, Empty Recycle Bin, Quit All Applications, every uninstall, removing leftovers, deleting a
custom command and importing scripts go through `src/confirm.rs`. The job stays in Rust and the page only returns a one-time number. A yes within
400 ms of the question is refused, so the Enter that picked the command can't answer it. A question expires after two minutes.

### For the app
- A hotkey on such a command returns `Outcome::View("confirm")`, so the panel must open. If it can't, nothing happens.
- Row ids can hold file paths (`file:C:\...`). Don't log them.
- An uninstall ends minutes later with `host.show_view("leftovers")`, but only if something was left behind.
- `view.js` handles Tab itself in `files` and in the forms, and Ctrl+Enter in the editor and in `leftovers`.
- Import writes custom commands, which are code. The backup screen should name them before importing a file from someone else.

## 2. Settings and data

Labels are Tinycast's. Keys: `fileSearchEnabled`, `fileSearchShowInLauncher` (off), `fileSearchScopes` (`~`), `fileSearchIncludesHiddenFiles`
(off), `fileSearchIgnorePatterns`, `systemActionsEnabled`, `customCommandsEnabled`, `customCommandsShowInLauncher`. The others are on.
Tinycast ships file search and custom commands turned off; here they start on.

In `host.data_dir()`: `files.index` (file names only, rebuilt if damaged) and `commands.json` (a damaged one is kept as
`commands.damaged.json`). No secrets, no network. Backup and sync: collection `custom-commands`, one item per command id.

## 3. Not included
- Stage Manager and dismissing notifications: Windows has no such thing, or no public way to do it.
- Share sheet, Quick Look, dragging files out, playing media in the preview, favourite files.
- Searching inside files. Only names are searched, as in Tinycast.
- Typing arguments beside the search field. They have a small form instead.
- Finding leftovers before uninstalling. Windows programs bring their own uninstaller, so Niwcast looks afterwards.
- Leftovers in the registry. Only folders are looked for, and they go to the Recycle Bin.
- macOS, zsh and AppleScript scripts from Raycast. They are counted and skipped.
- Arguments for Command Prompt commands. It can't take them safely; PowerShell can.

## 4. Checks on the PC
**Never answer yes** to Restart, Shut Down, Log Out, Empty Recycle Bin, Quit All Applications or an uninstall. Open the question, take the
picture, press Esc.

1. `cargo test -p niwcast-files-system`. Changes nothing outside its own temporary folders. Runs small scripts in Windows PowerShell.
2. `cargo test -p niwcast-files-system -- --ignored --test-threads=1`. Leaves one small file in the Recycle Bin, replaces the clipboard and sets
   the volume to what it already is. Tell Ascend first.
3. Search Files: type part of a known file name in the project folder. The file is listed, the preview fills, Tab changes the type, Ctrl+Shift+C copies the path.
4. Make a new file in the project folder. It is found within a few seconds, without a rebuild.
5. Create Custom Command `Proof` with `1..5 | % { $_; Start-Sleep 1 }` and Show output. Lines arrive one by one, Stop stops it, Run Again
   runs it. Then pick Delete in the Ctrl+K menu and hold Enter: the question must stay open. Press Enter again to delete it.
6. Set Volume: the current level is shown. Leave it.
7. Shut Down, and Empty Recycle Bin if it isn't empty: the question shows. Esc goes back. Don't test held keys here, only on `Proof`.
8. Uninstall Application: the list and icons look right. Pick one, see the question, press Esc. The app is still there.

Changes something for a moment, so ask Ascend before trying: Lock Screen, Sleep, Hibernate, Sleep Displays, Show Screen Saver, Toggle System
Appearance, Toggle Hidden Files, Toggle Bluetooth, Eject All Disks, media keys, Show Desktop, the two Minimize/Restore commands.

## 5. Tested, and only compiled

| | |
|---|---|
| Tested on Linux | 29 tests: index, search, ignore rules, confirmation, custom commands, leftovers rules, backup. Scripts ran in real PowerShell 7.4 |
| Tested under Wine 9 | the same tests plus the Windows ones for watching a folder and listing programs. Copying a file to the clipboard also worked. The three tests that run PowerShell skip themselves there, as does the one for subfolders |
| Tested in Chromium | all six views, with pretend answers instead of the Rust side |
| Not tried on real Windows | everything |
| **Only compiled** | every system command (lock, sleep, hibernate, restart, shut down, log out, displays, screen saver, media keys, volume, mute, appearance, hidden files, eject, Bluetooth, show desktop, minimize, restore, quit all, emptying the bin), Store apps and running a real uninstaller, moving to the Recycle Bin, file icons and thumbnails, pasting files, the folder picker |
| Not run | Windows PowerShell 5.1, which is what custom commands use by default |

Wine can't move files to its bin and doesn't report changes in subfolders, so those two need checks 2 and 4.

## 6. Dependencies
`niwcast-feature`, `niwcast-windows`, `serde`, `serde_json`, `unicode-normalization`, `png` and `windows` 0.62.2 (Tauri's version). The
outside ones are MIT or Apache-2.0. Needs no JavaScript packages.
