# niwcast-files-system

File search, system commands, custom commands and uninstalling for Niwcast. AGPL-3.0-only. Logic is ported from
[Tinycast](https://github.com/abue-ammar/tinycast); each ported file names its source. The Windows code is new.

## 1. Commands and views

| Command id | Title | Does |
|---|---|---|
| `search-files` | Search Files | view `files`: list, type menu (Ctrl+P), preview, Quick Look (Ctrl+Y), favorites (Ctrl+Shift+F), share, drag a row out |
| `rebuild-index` | Rebuild File Index | reads the folders again |
| `uninstall` | Uninstall Application | view `uninstall`, drawn by the app |
| `sys.<id>` | 31 system commands, all in `src/system.rs` | lock, sleep, volume, media keys, Recycle Bin and so on |
| `create-command`, `search-commands` | Create / Search Custom Commands | views `command-editor`, and `commands` with a preview of the script |
| `command-output` | Show Command Output | opens the output window, live |
| `import-scripts` | Import Raycast Scripts | asks for a folder; takes `.ps1`, `.py` and `.js` |
| `cmd.<id>` | each custom command | Run, Edit or Hide from Search in the main search. Runs it after `command-arguments` or `confirm` if needed |

Other views: `volume` (a slider), `confirm` (questions and failure messages), `leftovers`. With "Include file results in the launcher" on,
`search()` adds up to five files to the main search. Favorite files are always found there, and `home_rows()` lists them under "Favorites".

Windows of its own: `quick-look.html` (900 × 640, over the panel, without the keyboard), `output.html` (720 × 460, stays open) and
`volume.html` (the box with the level bar, kept hidden between uses).

**Asking first.** Restart, Shut Down, Log Out, Empty Recycle Bin, Quit All Applications, every uninstall, removing leftovers, deleting a
custom command and importing scripts go through `src/confirm.rs`. The job stays in Rust and the page only returns a one-time number. A yes within
400 ms of the question is refused, so the Enter that picked the command can't answer it. A question expires after two minutes.

### For the app
- `call("uninstallApp", { target, path, name })` asks to uninstall an app of the Start menu: it finds the matching entry in Windows' list of
  programs and prepares the question, which the view `confirm` then shows. An app's own row in the main search uses it.
- `call("status")` tells how many files are indexed, for the Settings page. "Paste File to Word" gets the name from the area `navigation`.
- A hotkey on such a command returns `Outcome::View("confirm")`, so the panel must open. If it can't, nothing happens.
- Row ids can hold file paths (`file:C:\...`). Don't log them.
- An uninstall ends minutes later with `host.show_view("leftovers")`, but only if something was left behind.
- `view.js` handles Tab itself in the forms, and Ctrl+Enter in the editor and in `leftovers`.
- Enter on a button that Tab reached presses that button, so Cancel is never taken for a yes.
- Import writes custom commands, which are code. The backup screen should name them before importing a file from someone else.

## 2. Settings and data

Labels are Tinycast's. Keys: `fileSearchEnabled`, `fileSearchShowInLauncher` (off), `fileSearchScopes` (`~`), `fileSearchIncludesHiddenFiles`
(off), `fileSearchIgnorePatterns`, `systemActionsEnabled`, `customCommandsEnabled`, `customCommandsShowInLauncher`. The others are on.
Tinycast ships file search and custom commands turned off; here they start on.

In `host.data_dir()`: `files.index` (file names only, rebuilt if damaged) and `commands.json` (a damaged one is kept as
`commands.damaged.json`) and `favorites.json`. No secrets, no network. Backup and sync: collections `custom-commands`, one item per command id, and
`favorite-files`, one item per path with `~` for the home folder.

## 3. Not included
- Stage Manager and dismissing notifications: Windows has no such thing, or no public way to do it.
- Sorting favorite files among favorite apps. They follow the apps, in the order they were added.
- Dragging moves nothing: a dropped file is copied or linked.
- Sound and video play only in formats the page knows (mp3, m4a, aac, wav, flac, ogg, opus, mp4, m4v, mov, webm, some mkv).
- PDFs with a password show a still picture. Only the first 300 pages are shown.
- Searching inside files. Only names are searched, as in Tinycast.
- Finding leftovers before uninstalling. Windows programs bring their own uninstaller, so Niwcast looks afterwards.
- Leftovers in the registry. Only folders are looked for, and they go to the Recycle Bin.
- zsh and AppleScript scripts from Raycast. The import names each one it can't use and says why. PowerShell, Python, Node, Ruby, PHP and batch
  scripts run, and Bash ones if Git for Windows is installed (not through WSL, whose Bash doesn't know `C:\`).
- Arguments for Command Prompt commands and batch files. They can't take them safely; PowerShell can.
- A real terminal for commands (ConPTY). The output window draws colours and redraws progress bars, but programs that check for a terminal
  print plain text, and some print everything at the end.
- A command hidden from search asks for its values in a form, since it has no row to ask on.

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
6. Set Volume: the slider starts at the current level. Press Enter without moving it: the box with the level bar shows for under two seconds and
   does not take the keyboard. Do it twice, since the second one reuses the hidden window.
7. Shut Down, and Empty Recycle Bin if it isn't empty: the question shows. Esc goes back. Don't test held keys here, only on `Proof`.
8. Uninstall Application: the list and icons look right. Pick one, see the question, press Esc. The app is still there.

9. Search Files, on a file in the project folder: Ctrl+P opens the type menu. Ctrl+. adds a favorite, which then shows on the empty main search. Remove it again.
10. Ctrl+Y on a picture, a PDF, a text file and a video, then arrow through the list: Quick Look follows and the panel stays open. Esc closes
    Quick Look first, then goes back. Click play inside Quick Look: does the panel stay open? That is my least certain guess.
11. Scroll a PDF in the preview pane, and play a sound there. Typing still goes to the search field afterwards.
12. Drag a file from the list onto the desktop or into a mail: a copy lands there, and the original stays.
13. Share… on a file: the Windows share sheet opens. Close it without choosing anything.
14. A custom command `Proof fails` with `throw 'on purpose'`, without Show output: a message named "“Proof fails” Failed" opens. Delete it afterwards.

15. Ctrl+K on an app in the main search has Uninstall Application at the end. Pick it on an app from an installer, on a Store app and on one
    that is part of Windows: the first two ask about the right program (press Esc), and the last says that no uninstaller was found.
16. Settings, File Search: Indexed Items shows the number of files. With Notepad in front before, the paste action reads "Paste File to Notepad".

17. A custom command `Proof colours` with Show output: `foreach ($i in 1..5) { Write-Host -NoNewline "`r$i of 5"; Start-Sleep 1 }; "`n$([char]27)[32mgreen"`.
    One line counts up, then a green one follows. While it runs, start a second command without Show output: the window stays on the first, and Stop works.
18. Give `Proof` a required and an optional argument, and a hotkey. In the main search both fields show beside the search box. Its hotkey opens
    the search on that row. Turn off Show in launcher in Settings: the hotkey still works. Delete the command: the hotkey is free again.
19. In the editor, Choose… beside Run In: the panel hides behind the dialog and comes back with everything that was typed.
20. A command `nosuchalias` without Show output fails with code 127 and offers Edit Command….
21. Only with Python or Git for Windows installed: import a folder holding a Python and a Bash script that print their arguments. Try an empty
    optional value, and one with spaces and quotes. This is the first run of these in Windows PowerShell 5.1.

Changes something for a moment, so ask Ascend before trying: Lock Screen, Sleep, Hibernate, Sleep Displays, Show Screen Saver, Toggle System
Appearance, Toggle Hidden Files, Toggle Bluetooth, Eject All Disks, media keys, Show Desktop, the two Minimize/Restore commands.

## 5. Tested, and only compiled

| | |
|---|---|
| Tested on Linux | 39 tests: index, search, ignore rules, confirmation, custom commands, favorites, failure messages, leftovers rules, backup. Scripts ran in real PowerShell 7.4, which also passed values to another program the way 5.1 does |
| Tested under Wine 9 | the same tests plus the Windows ones for watching a folder and listing programs. Copying a file to the clipboard also worked. The tests that run PowerShell, the one for subfolders and the one for PDFs skip themselves there |
| Tested in Chromium | every view inside the app's own page, and the three windows, with pretend answers instead of the Rust side |
| Not tried on real Windows | everything |
| **Only compiled** | every system command (lock, sleep, hibernate, restart, shut down, log out, displays, screen saver, media keys, volume, mute, appearance, hidden files, eject, Bluetooth, show desktop, minimize, restore, quit all, emptying the bin), Store apps and running a real uninstaller, moving to the Recycle Bin, file icons and thumbnails, pasting files, the folder picker, drawing PDF pages, dragging out, the share sheet, how the Quick Look and volume windows behave next to the panel, playing files through `file_url` |
| Not run | Windows PowerShell 5.1, which is what custom commands use by default |

Wine can't move files to its bin and doesn't report changes in subfolders, so those two need checks 2 and 4.

## 6. Dependencies
`niwcast-feature`, `niwcast-windows`, `serde`, `serde_json`, `unicode-normalization`, `png`, `windows-collections` and `windows` 0.62.2 (Tauri's version). The
outside ones are MIT or Apache-2.0. Needs no JavaScript packages.
