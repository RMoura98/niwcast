# niwcast-settings

The settings window, custom hotkeys and aliases, the welcome guide, backup, sync through a folder, Raycast import,
`niwcast://` links and the update check. AGPL-3.0-only. Ported from Tinycast (github.com/abue-ammar/tinycast); each
ported file names its source.

## Joining it to the app

1. Copy this folder to `crates/settings` (the path to `niwcast-feature` in `Cargo.toml` is `../feature`) and `ui/` to
   `ui/feature/settings/`. The pages also load `style.css`, `icons.js`, `bridge.js` and `logo.svg` from the app's `ui/`.
2. Implement `shell::Shell` (`src/shell.rs`, 12 methods, `reset_ranking` optional). `areas()` lists every feature, plus two of the app's own:
   `general` (its settings, no commands) and `niwcast` (its commands). It is called often: answer from memory, and don't
   call back into this crate from it. Leave this crate out of the list; it adds itself.
3. `let settings = niwcast_settings::create(host, shell)?`, then add `Box::new(settings.clone())` as the feature
   `settings`. Keep a clone in the app's state.
4. When every feature is in place: `settings.started()`. It turns the hotkeys on, registers `niwcast://` for this user
   and, the first time, shows the welcome guide.
5. `settings.refresh()` whenever commands, installed apps or any setting changed from outside this window.
6. Take out the global-shortcut plugin. This crate holds every hotkey, the panel's included (`general.hotkey`). The
   app's own `shortcuts` in settings.json aren't read; hotkeys now live in `features.settings.shortcuts`.
7. In search, use `alias(key)`, `is_hidden(key)` and `shortcut(key)` (key caps for the row). Keys are `area:id`, and
   `app:id` for an app. `problems()` gives sentences about hotkeys that don't work.
8. Pass any `niwcast://…` argument to `settings.open_link(address)`, both at start and from the single-instance plugin,
   and not on the UI thread. Ignore every other argument, as now.
9. Ctrl+, and "Settings" in the menu: `settings.show("general")`.

### Where a setting shows up

A field goes to the row with the same **title** as in Tinycast, ignoring case. A field Tinycast doesn't have goes under
"More" on its feature's page. An area nobody planned for gets its own page. Rows that no field provides are greyed out,
with "Greyed-out settings aren't available yet" below. `ui/pages.js` has every page, title and option in order.

For `general`, these titles light up rows: Show in system tray · Automatically check for updates · Pop to Root Search ·
Escape Key Behavior · Close when another window is clicked · Auto-switch input source · Appearance · Icon style · Show
animations · Interface size · Window mode · Follow the cursor across displays · Drag to move the launcher · Number format ·
Show suggestions · Search sensitivity · Enable Clipboard History · Keep history for · Default action (key with `clip` in
it) · Enable Emoji Search · Emoji Skin Tone · Column Count. The pages follow `general.appearance` (`light`, `dark`,
`system`).

### Backup, sync and Raycast

Each `Collection` a feature lists becomes a line in Backup and Sync. `sensitive: true` starts unticked in both.

- `import(collection, key, Some(value))` adds or replaces. **An unknown key must add the item**; the feature may then
  store it under a key of its own. `None` deletes, and is only used by sync.
- Raycast items go to the collections `snippets` `{name, text, keyword}`, `quicklinks` `{name, link}` and `clipboard`
  `{text, createdAt, pinned}`, with keys `raycast-<hash>`. Importing twice sends the same keys.
- A collection that can run programs (`custom-commands` and the like, see `library.rs`) never syncs, and asks once more
  before it is imported.

## 1. Commands and windows

| Command | Does |
|---|---|
| `open` Settings, `about` | Opens the settings window |
| `export`, `import`, `raycast`, `updates` | Opens it on the right page |
| `sync` | Syncs now |
| `welcome` | Shows the welcome guide |

Windows: `settings.html` 900×700, `welcome.html` 750×500, `link.html` 440×250 (on top, asks before a link runs a command).
No views in the panel.

## 2. Settings and stored data

- `features.settings` in settings.json: shortcuts, aliases, hidden commands, Hyper Key.
- `data_dir`: `local.json` (welcome seen, links allowed, sync folder and choices), `sync-ledger.json`,
  `sync-replaced.jsonl` (what sync replaced or deleted here).
- Registry, this user only: `HKCU\…\CurrentVersion\Run` (only while Launch at login is on) and
  `HKCU\Software\Classes\niwcast`.
- The sync folder: `Niwcast Sync` inside the folder the person picks. Its files aren't encrypted, and the page says so.
- API keys are never written to a backup or the sync folder. Clipboard history goes there only when ticked.
- Network: only the update check, and that is off. `updates::FEED` is `None`, so the page says updates aren't set up,
  and nothing is ever downloaded or run.

## 3. What Tinycast does that this doesn't

- iCloud became a folder that OneDrive or a similar app syncs. Newest change wins. When both PCs changed an item, the
  older copy is kept in `sync-replaced.jsonl`. If ten or more items vanish at once, deleting pauses.
- Raycast shortcuts are counted, not imported: the key codes in Windows exports aren't documented. Copied pictures aren't
  in the export.
- No live two-way settings file, no installing of updates, no "Quit Raycast" button, no language choice.
- Pages that only make sense on a Mac are gone: Apple Shortcuts, Accessibility, Full Disk Access.
- Window Management is shown but switched off, because Windows has it. That was decided by the project's owner.
- Lists such as excluded apps, ignore patterns and MCP servers have greyed-out buttons. The feature interface has no
  list control yet.

## 4. To prove on the PC

Steps marked ⌨ take over the keyboard for a moment. Step 9 opens a file picker. Restore settings.json afterwards.

1. First start with no `data_dir/local.json`: the welcome guide opens. Next, Next, Skip, Get Started. The panel opens.
   Restart: no guide.
2. ⌨ Panel hotkey opens and closes the panel from Notepad, and the panel has the keyboard straight away.
3. ⌨ Settings > Notes > Create Note: record Ctrl+Alt+N, press it in Notepad. The note window opens.
4. ⌨ Record Alt+Space while Raycast holds it. Expect "held by another program", and the old shortcut still works.
5. ⌨ Record a double press of Left Ctrl for the panel. It opens the panel **with the keyboard in it** (this is the doubtful
   part: Windows may refuse to bring it to the front). Ctrl+C twice, quickly, must not open it.
6. ⌨ Hyper Key = Caps Lock, Quick Press = Escape. Record Caps+K for a command; it shows as Hyper K. In Notepad: Caps+K runs
   it, Caps alone sends Escape, and the Caps Lock light stays off. Set it back to None: Caps Lock works as before.
7. ⌨ With a Hyper Key on, lock the PC (Win+L), unlock, and type. No modifier is stuck.
8. Launch at login on: the `Run` entry holds the exe path in quotes. Off: it is gone.
9. Backup > Export to a new file. Open it as a zip: no API key and no clipboard text. Change a setting, import, and the
   setting is back.
10. Sync with an empty test folder **outside OneDrive**. The folder fills; turning it off leaves both copies; Delete…
    empties only `Niwcast Sync`.
11. `start niwcast://command/<area>/<id>` from a terminal: the question shows with Cancel focused. Run Once runs it. Always
    Allow stops it asking, and it is listed under Deeplinks. `niwcast://command/niwcast/quit` does nothing.
12. Alias and "Show in search": type the alias, the command is first. Untick it, the command is gone from search and its
    hotkey still works.
13. Applications page with the real list: opens within a second, and typing in the filter is smooth.
14. Only with the owner's own export and passphrase: import from Raycast. Never proven on a real file.
15. Picture of General, Window Management and Backup in the light and dark looks.

## 5. What is tested

- **Tested on Linux:** 31 unit tests (shortcuts, taps, Hyper, links, backup, sync, Raycast decryption with an export the
  test builds itself) and 10 tests through the same calls the pages make, against a made-up app.
- **Tested under Wine, not Windows:** real `RegisterHotKey`, the keyboard hook with simulated keys, Launch at login in the
  registry, spotting running programs.
- **Tested in Chrome, not WebView2:** all three pages with 23 checks (recording, refusals, aliases, sync, backup, links,
  search, keyboard use), against the real Rust code with that made-up app.
- **Only compiled for Windows:** file pickers, Show in File Explorer, opening Windows privacy settings, registering
  `niwcast://`, letting go of keys after the lock screen, bringing the panel to the front after a double press or Hyper.
- **Never tried:** a real Raycast export, a real OneDrive folder with two PCs, anything on real Windows.

Run them with `cargo test`. To look at the pages: `cargo run --example settings-preview -- <app ui folder>`.

## 6. New dependencies

`sha2`, `url`, `aes-gcm`, `flate2`, `scrypt` and `ureq` (MIT or Apache-2.0), `zip` (MIT), `windows` 0.62.2 (MIT or
Apache-2.0). Below them: ISC, BSD-3-Clause, Unicode-3.0, Zlib and CDLA-Permissive-2.0 (the list of web certificates).
