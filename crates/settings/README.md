# niwcast-settings

The settings window, custom hotkeys and aliases, the welcome guide, backup, sync through a folder, Raycast import,
`niwcast://` links and the update check. AGPL-3.0-only. Ported from Tinycast (github.com/abue-ammar/tinycast); each
ported file names its source.

## Joining it to the app

1. Copy this folder to `crates/settings` (the path to `niwcast-feature` in `Cargo.toml` is `../feature`) and `ui/` to
   `ui/features/settings/`. The pages also load `style.css`, `icons.js`, `bridge.js` and `logo.svg` from the app's `ui/`.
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
10. `Shell::areas()` must read each feature's `settings_schema()` again after its settings change: dictation's list of
    models depends on the engine chosen.
11. The page policy (CSP) needs `script-src 'self'` as now. Language files load as scripts, not with `fetch`.
12. `settings.update()` gives the waiting version, if there is one, for a line in the panel. The page calls
    `niwcast:quit` through `Shell::run` after it starts a setup file, so that command must close the app.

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

**Lists.** The feature interface has no list control, so a list is a `Text` field whose entries are separated by `;`. It is
drawn with a row and a remove button for each entry, and with an Add button, when it lands on one of these rows: Search
Scopes, Folders (Applications), Ignore Patterns, Excluded Applications. Any other `Text` field gets the same look if its help
says "separated by semicolons". `files-system` already works this way. Excluded Applications needs a field with that title
from the clipboard history, holding exe names such as `KeePass.exe; 1Password.exe`.

**Buttons.** A greyed-out button turns live when a feature on that page offers a command with the row's title, and it runs
that command: "Import Raycast Scripts", "Rebuild Index", "Create Quicklink", "Create Snippet", "Manage Providers",
"MCP Servers", "Clear Clipboard History" and so on. `ui/pages.js` lists the other titles each button accepts.

**Dictation.** The Downloads rows talk to the area `dictation` directly: calls `models`, `download`, `cancelDownload`,
`remove`, and the event `models`.

### Lists of items

`lists.js` shows what a person made (custom commands, quicklinks, snippets, presets, MCP servers and so on) with edit, delete,
switch and order. Each list asks its area through that area's own page calls. `BUTTONS` there wins over a command with the same title.
Editors that belong to the launcher open in it through `Shell::show_view`; the AI area's editors open over the page.

### Rows that depend on something else

`extras.js` holds what the page adds to the plain rows: which rows are dimmed while a switch is off, the search that forgives
typos, back and forward, and controls with their own look. The app gives three switches in `general`: `appsEnabled`,
`windowsSettingsEnabled` and `commandsEnabled`. While one is off, `settings.apply()` also lets go of the shortcuts of that kind.
The app itself re-reads settings.json when it changes on disk, and copies one it can't read to `settings.broken.json`.
When Launch at login starts the app, it passes `--at-login`, so only a start by hand opens the launcher.

### Language

The whole app speaks nine languages. It follows Windows, or the choice in Settings > General. What a person named or wrote is
never translated, text without a translation stays English, and extensions are English only.

- **Pages** load `ui/language.js` first and pass their text through `tr`: `tr('Clipboard History')`, or `` tr`Saved as ${name}` ``
  with values. Messages, badges, action labels and section headings may stay English in Rust, because the launcher translates them.
- **Rust** uses `niwcast_feature::lang`: `tr!("Saved as {}", name)` for rows, window titles, menus and whole sentences, `lang::date`
  for dates. Search finds a command by its English name and by its translated one.
- **The words** are in `ui/lang/<code>.js`, for both. Don't edit those by hand. From the repository's folder,
  `python3 -I crates/settings/tools/build-language.py <Tinycast clone>` makes them again, and `--missing` lists what has no
  translation. Tinycast's own translations come first. The ones it lacks are in `tools/own-words.json`: Claude wrote those, and
  no native speaker has read them yet.

### Updates

The app looks at this repo's GitHub releases 30 seconds after it starts and then every 12 hours, unless that is switched off. It
downloads only when asked, from `https://github.com/` only, checks the signature over the version and the file, and runs the
setup with `/P /R /UPDATE` (show progress, restart after). A copy without `uninstall.exe` beside it can't update itself.

- `updates::KEY` is the public half of the update key. While it is `None`, nothing is checked and the page says so.
- The private half is the secret `UPDATE_KEY` of the repo's GitHub Actions. It never goes in the repo. **Without it, installed
  copies can't be updated any more**, so its owner keeps a copy.
- `cargo run --example sign_update -- new-key <file>` makes a new pair. Copies already installed only know the old key.
- `.github/workflows/release.yml` signs each release and checks the signature against `KEY`. A release without
  `Niwcast_<version>_x64-setup.exe.sig` is never offered.
- The version is in `Cargo.toml` and `src-tauri/tauri.conf.json`. A test fails if they differ.

### Backup, sync and Raycast

Each `Collection` a feature lists becomes a line in Backup and Sync. `sensitive: true` starts unticked in both.

- `import(collection, key, Some(value))` adds or replaces. **An unknown key must add the item**; the feature may then
  store it under a key of its own. `None` deletes, and is only used by sync.
- Raycast items go to the collections `snippets` `{name, text, keyword}`, `quicklinks` `{name, link, openWith, createdAt}`
  (seconds) and `clipboard` `{text, createdAt, pinnedAt}` (milliseconds), with keys `raycast-<hash>`. Importing twice sends the
  same keys. `openWith` is only ever the path of an installed app. Favorites go to `niwcast/favorites`, key `launcher`.
- A collection that can run programs (`custom-commands` and the like, see `library.rs`) never syncs, and asks once more
  before it is imported. `importBackup` then answers `{ confirm, commands: [name], shortcuts: [[title, keys]] }`.
- `restore(collection, key, value)` is what a backup calls instead of `import`. Where a key can stand for two different things,
  such as a note's file name, it keeps both.
- What goes where is decided in `library.rs`, after Tinycast. A backup also has the feature switches that aren't a consent, Launch at
  login, Language, the update check, the folder lists and Launcher Learning. It leaves out everything of AI and dictation, the
  flight number and the browser for meetings. Sync leaves out all feature switches, the folder lists and the flight number,
  and alone has AI chats, presets, quick actions and the fallback order. A synced order never turns Run Shell Command on.

## 1. Commands and windows

| Command | Does |
|---|---|
| `open` Settings, `about` | Opens the settings window |
| `export`, `import`, `raycast`, `updates` | Opens it on the right page |
| `sync` | Syncs now |
| `welcome` | Shows the welcome guide |

Windows: `settings.html` 900×700 and `welcome.html` 750×500, both with the app's own bar (`decorations: true`). Settings has
`data-under-bar`: its page title shares the bar's line and keeps the right 140px free. `link.html` asks before a link runs a
command. It is a see-through window with no bar around a rounded dialog 290 wide: it opens with height 0 and calls
`ctx.fit(element)`. Cancel has the focus. Esc, a click outside the dialog and going to another window all mean no.
Every question in Settings uses the same dialog (`ask` and `dialogParts` in `common.js`), sized like Tinycast's.
No views in the panel.

### Links
| Link | What it does |
| --- | --- |
| `niwcast://search?text=…` | Opens the panel with this text |
| `niwcast://settings/<page>` | Opens that page |
| `niwcast://command/<area>/<id>` | Runs a command. `text` (or `fallbackText`), `arguments` and `context` (both JSON) go to `Feature::run_from_link` |
| `niwcast://note/<file name>` | Opens a note |
| `niwcast://chat/<id>` | Opens an AI chat |
| `niwcast://oauth?…` | Handed to `extensions` as `signInReturned {url}`. Never logged: it holds a one-time code |

- Only screens that change nothing (`SCREENS` in `links.rs`) open without a question, and only when the link brings no input.
  Everything else asks first, and the question shows the input. "Always Allow" is remembered for the command.
- A link that can't run says so before any question: unknown, broken, more than 64 KB, turned off, or refused by `Feature::takes`.
- Links from the person's own quicklinks (`openOwnLink`) don't ask, and can't open another quicklink, which could loop.
- While a question is open, a second link is dropped.

### When another program holds the panel's shortcut

The panel's shortcut is Alt+Space (`general.hotkey`). If another program such as Raycast holds it, Alt+Shift+Space opens the
panel instead, unless a command uses those keys. A toast says so once, and Settings and the welcome guide say so while it
lasts, naming Raycast if it is running. Every 5 seconds this crate looks whether the keys are free, then takes them back,
drops Alt+Shift+Space and says so in a toast. `settings.shortcut("niwcast:panel")` gives the keys that work right now, and
`settings.problems()` the sentence. Raycast is never closed or changed.

## 2. Settings and stored data

- `features.settings` in settings.json: shortcuts, aliases, hidden commands, Hyper Key.
- `data_dir`: `local.json` (welcome seen, links allowed, sync folder and choices), `sync-ledger.json`,
  `sync-replaced.jsonl` (what sync replaced or deleted here, but never clipboard entries or AI chats; any that an earlier
  version left there are removed at start).
- Registry, this user only: `HKCU\…\CurrentVersion\Run` (only while Launch at login is on) and
  `HKCU\Software\Classes\niwcast`.
- The sync folder: `Niwcast Sync` inside the folder the person picks. Its files aren't encrypted, and the page says so.
- API keys are never written to a backup or the sync folder. Clipboard history goes there only when ticked.
- `data_dir/update/`: a downloaded setup file, deleted if its signature is wrong.
- Network: only updates, and those are off.

## 3. What Tinycast does that this doesn't

- iCloud became a folder that OneDrive or a similar app syncs. Newest change wins. When both PCs changed an item, the
  older copy is kept in `sync-replaced.jsonl`. If ten or more items vanish at once, deleting pauses.
- Raycast doesn't document how a Windows export numbers its keys. So before any shortcut is imported, a window shows how
  the person's own shortcuts look in each possible reading, and they pick the right one or none. Shortcuts from a Mac
  export, and copied pictures, aren't imported.
- The settings file is read again when it changes on disk. A broken one is copied to `settings.broken.json` and ignored.
- Pages that only make sense on a Mac are gone: Apple Shortcuts, Accessibility, Full Disk Access.
- Window Management is shown but switched off, because Windows has it. That was decided by the project's owner.
- MCP servers, providers, chat presets and custom commands aren't edited inside this window as in Tinycast. Their buttons
  open the feature's own screen, once it offers the command.

## 4. To prove on the PC

Steps marked ⌨ take over the keyboard for a moment. Step 9 opens a file picker. Restore settings.json afterwards.

1. First start with no `data_dir/local.json`: the welcome guide opens. Next, Next, Skip, Get Started. The panel opens.
   Restart: no guide.
2. ⌨ Panel hotkey opens and closes the panel from Notepad, and the panel has the keyboard straight away.
3. ⌨ Settings > Notes > Create Note: record Ctrl+Alt+N, press it in Notepad. The note window opens.
4. ⌨ Start with Raycast holding Alt+Space: a toast says Alt+Shift+Space opens Niwcast for now, it does, and General shows why.
   When Alt+Space is let go (another test program can hold it instead of Raycast), it opens Niwcast within 5 seconds and
   Alt+Shift+Space no longer does. With the panel on other keys, recording Alt+Space while it is held is refused.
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
11. `start niwcast://command/<area>/<id>` from a terminal: the question shows with Cancel focused: no Windows bar, rounded corners, a shadow, and nothing
    black around it. Clicking beside it closes it. Run Once runs it. Always
    Allow stops it asking, and it is listed under Deeplinks. `niwcast://command/niwcast/quit` says it can't be opened.
    Then `start "" "niwcast://command/notes-snippets/notes.create?text=Hello"`: Run Once opens a note that says Hello.
12. Alias and "Show in search": type the alias, the command is first. Untick it, the command is gone from search and its
    hotkey still works.
13. Applications page with the real list: opens within a second, and typing in the filter is smooth.
14. Only with the owner's own export and passphrase: import from Raycast. Never proven on a real file.
15. Picture of General, Window Management and Backup in the light and dark looks.
16. File Search: add a folder under Search Scopes and a pattern under Ignore Patterns, then remove both. File search follows.
17. Language = Português, then 日本語: the launcher, its open pages, the tray menu and every settings page change without a restart, and nothing is cut off. Set it back.
18. Commands > Import Raycast Scripts opens the folder picker of files-system.
19. Dictation > Downloads: the models are listed. Download the smallest, cancel, download again, remove.
20. Updates, without publishing: in a test build only, point `create_with` at a server on the PC with a setup file signed by
    a throwaway key. Check, download, Install and Restart: Niwcast closes, the setup runs, and it opens again. In the normal
    build, About says updates aren't set up.

- Two quick Ctrl+clicks don't count as a double tap on Ctrl, and a Ctrl double tap still works.
- Starting Niwcast by hand opens the launcher. Starting it at login doesn't.
- The tray menu's entries, and changing settings.json by hand while the app runs.
- Permissions shows Allowed or not for microphone and camera, as Windows Settings has it.
- The welcome guide: pressing Alt+Space on its last page finishes it, and closing it with X opens the launcher.
- Turning off apps, Windows Settings and commands takes them out of search and frees their shortcuts.

## 5. What is tested

- **Tested on Linux:** 35 unit tests (shortcuts, taps, Hyper, links, backup, sync, Raycast decryption with an export the
  test builds itself) and 17 tests through the same calls the pages make, against a made-up app. Updates were tried
  against a local server with a throwaway key: a good file, a changed file, a cancelled download.
- **Tested under Wine, not Windows:** real `RegisterHotKey`, the keyboard hook with simulated keys, Launch at login in the
  registry, spotting running programs.
- **Tested in Chrome, not WebView2:** all three pages with 38 checks (recording, refusals, aliases, sync, backup, links,
  search, keyboard use, lists, updates, Raycast readings, all nine languages), against the real Rust code with that made-up app.
- **Only compiled for Windows:** file pickers, Show in File Explorer, opening Windows privacy settings, running a setup file, registering
  `niwcast://`, letting go of keys after the lock screen, bringing the panel to the front after a double press or Hyper.
- **Never tried:** a real Raycast export, a real OneDrive folder with two PCs, anything on real Windows.

Run them with `cargo test`. To look at the pages: `cargo run --example settings-preview -- <app ui folder>`, with
`UPDATE=0.2.0` in front to see an update.

## 6. New dependencies

`sha2`, `url`, `aes-gcm`, `flate2`, `scrypt` and `ureq` (MIT or Apache-2.0), `base64` (MIT or
Apache-2.0), `ed25519-dalek` (BSD-3-Clause), `zip` (MIT), `windows` 0.62.2 (MIT or
Apache-2.0). Below them: ISC, BSD-3-Clause, Unicode-3.0, Zlib and CDLA-Permissive-2.0 (the list of web certificates).
