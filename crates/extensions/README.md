# niwcast-extensions

Finds, installs and runs extensions in the Raycast format. Implements `Feature` from `niwcast-feature`, area name `extensions`.
In the repo: `crates/extensions`, with `ui/` as `ui/features/extensions`. Licence AGPL-3.0-only, credits in [NOTICE.md](NOTICE.md).

**Know this first.** Released Tinycast says "Coming Soon" for extensions, and its development version runs only signed native Mac
extensions, which can't run on Windows. This crate is a port of the JavaScript runtime Tinycast had until commit `c5328552` (19 Dec 2026).
Tinycast no longer maintains it, so Niwcast has to.

## 1. Commands and views

| Command | What it does | View |
|---|---|---|
| `store` Search Extensions | Search 1,174 extensions, or paste a GitHub link. Details, Install | `store` |
| `manage` Manage Extensions | Installed ones: preferences, permissions, background refresh, commands shown, icons by the clock, on or off, version, updates, uninstall. Also Add from folder and Import from Raycast | `manage` |
| `cmd.<extension>.<command>` | One per command of each installed extension | `command`: list, grid, detail, form, menu bar, actions, toasts, dialogs |

Each command has its extension's own icon. Arguments are asked for in the fields beside the search box, and a hotkey without them opens the panel for them.
Actions have icons, sections and submenus only with the app's `ctx.menus`; without it they are one flat list.

**Menu bar commands** open as a list. "Show by the clock" gives one an icon there, with the command's own menu plus Refresh and Hide This Icon. It is off for each
command until the person turns it on, 8 at most, and each one is a command that keeps running (up to 256 MB). Windows shows no text beside an icon, so the title is in its tooltip,
and the items' own icons aren't drawn in that menu.

**Calls for other areas** (`host.ask("extensions", …)`): `installed` gives `rows` with `name`, `title`, `description`, `version`, `on`, `commands`;
`setExtension {"name","on"}` turns one off without removing it; `details`, `uninstall {"name"}`; `signInReturned {"url"}` takes the address
`niwcast://oauth?…` after signing in. That address holds a secret: never log it.

All views are in `ui/view.js`. Everything an extension sends is put in as text. Markdown is drawn node by node and never as HTML.

**The store.** The list is made from the public repository github.com/raycast/extensions at commit `8f7ec57a`: 4,004 extensions, of which 1,180
say they support Windows, less 6 without a command for it. All 1,174 are MIT. "Supports Windows" is the author's claim, and the page says so.
"Works on this PC" appears only after the extension has run here. The list is part of the program, refreshed with
`python3 -I tools/catalog.py <checkout> <commit> src/catalog.json.gz`. An extension is installed at the newest commit, not the list's.

**Installing** needs Node.js with npm, pnpm, Yarn or Bun on the PC. It downloads the source from GitHub, checks each file against GitHub's SHA-1,
installs its packages with `--ignore-scripts`, builds it with the extension's own `@raycast/api` tool, and swaps the result in only when complete.
A folder that is already built needs no Node.js.

## What an extension can reach

It runs in QuickJS on its own thread, which has no file, network or program access of its own. Every call goes through Rust.

| | |
|---|---|
| **Without asking** | Its own installed files (read only) and its own data folder. Its preferences and storage. Copy text to the clipboard, clear it, paste into the last window. Open a web page in the browser. The names and paths of installed apps, and which app was in front. PC facts such as user name, memory and some environment variables |
| **Asks once: network** | Web requests, web sockets, DNS, pictures from the web |
| **Asks once: clipboard** | Reading the clipboard |
| **Asks once: selection** | The text selected in the app you came from, and the files selected in Explorer |
| **Asks each time** | Signing in through the browser (only the provider's `https` page, and only an answer with the right `state` within 5 minutes). Saving a snippet or a quicklink |
| **Only what you pick** | Files, folders and apps chosen in a form. Quick Look of a file |
| **Asks once: files** | Any file outside its own folder: read, change, move to the Recycle Bin. SQLite databases are only ever read |
| **Asks once: programs** | Start or end a program, open a file or app. **A program it starts has all the person's rights, so this one allows everything** |
| **Never** | Change its own installed code, reach another extension's data or preferences, run while extensions are off |

- The question names the address, file or program. "Don't allow" has the focus, and a key pressed in the first 0.4 s is ignored. Answers are changed under Manage Extensions.
- Opening a web page needs no permission, so an extension without network access could still send something in an address. The browser shows it, and a background refresh can't do it. A click in a menu by the clock can.
- Limits: 256 MB of memory for JavaScript, 10 s of uninterrupted computing, 15 to 120 s for a background refresh, 128 calls at once, 32 MB of stored data, 48 MB per database answer. Memory in Rust and in programs it starts isn't counted.
- **Building is different:** the build runs code from the extension and its packages with the person's rights, before any permission applies. The page says so next to Install.
- The engine shares Niwcast's process. A bug in QuickJS itself could be used to get out of it. A separate process per extension would be stronger and isn't done.
- Niwcast itself contacts GitHub for the store's icons while the store is open, for an install, and for "Check for updates". Never on its own.

## 2. Settings and stored data

| Setting | Default | |
|---|---|---|
| Enable Extensions | off | Nothing installs or runs while it is off |
| Package manager | Automatic | Automatic, pnpm, npm, Yarn, Bun |
| Custom search paths | empty | Where to look first for Node.js and the package manager |

Under `host.data_dir()`: `installed/<name>` (the extension), `data/<name>.json` (storage, preferences, permissions, refresh times), `support/<name>`
(its own files), `build/` (temporary). Password preferences and sign-in tokens are kept with `host.set_secret`. Which menu bar commands have an icon and
whether an extension is off are there too. Uninstall moves the extension and its data to the Recycle Bin in one folder. Secrets are deleted, not moved.
The log gets names and "logged an error", never the text.

## 3. What is missing

| Missing | Why |
|---|---|
| Tinycast's own native extensions (`.tcext`) | Signed Mac programs |
| Signing in where the provider answers straight to Raycast (`raycast://`, `com.raycast:`) | Niwcast doesn't take over Raycast's addresses. The extension gets an error that says so |
| Proof that Raycast's web page for the other sign-ins passes the answer on to `niwcast://` | It is the page these extensions are registered with. Not tried with a real account. If it only accepts Raycast, no sign-in works |
| AI, the browser extension's tabs, moving windows | Not built |
| Changing a database, `node:http` servers, raw sockets, named pipes, worker threads, WebAssembly | Not in the engine. They give an error the extension can show |
| Dates and numbers in languages other than English | QuickJS has no `Intl`; the port covers English and all time zones |
| Extensions with Swift or Rust helpers | The helper needs its own compiler. Without it the extension installs, and that part fails |
| Icons given as SVG, in the launcher and by the clock | A plain icon shows instead |
| iCloud sync | Mac only |

## 4. Proof list for the PC

Use a separate `NIWCAST_DATA`. Steps marked **!** touch the clipboard, open a window or delete a test file.

1. Open Search Extensions while off: it explains and offers Enable Extensions. Nothing else works until then.
2. Search `password`. Icons load. Open one: licence, "Niwcast hasn't tested it", the notice about building.
3. **Install Hacker News from the store.** This is the only proof of the GitHub download, and of building with the PC's Node. Expect under two minutes and "is installed".
4. Run it. It asks for the network and names the address. Don't allow: an error, no crash. In Manage Extensions set Allow and run again: stories appear. Enter opens one in the browser **!**.
5. Password Generator: the form works from the keyboard, Enter submits, and the password is on the clipboard **!**. It should not be in the clipboard history when the extension marks it as concealed.
6. Visual Studio Code: "Search Recent Projects" lists the real projects after files are allowed. This proves the Windows branch and reading SQLite.
7. Install from `tests/probe` with Add from folder. Then `Probe List` (asks for a token, action, dialog, toast), `Reach` (asks for files, network, programs and the clipboard; refuse each and `outside.txt` must not appear), `Loop` (stopped after 10 s while the panel stays usable), `Hog` (memory error), `Sums` (its stored `results` must be `[]`).
8. Turn on Background refresh for `Greet`, set the clock of `last` in `data/probe.json` back, and see it run within 20 s.
9. Import from Raycast: see whether it finds anything. **The folder Raycast for Windows uses is a guess** (`%USERPROFILE%\.config\raycast\extensions`, `raycast-x`). It only reads there.
10. Kill Process or a similar one, with Programs allowed, on a Notepad you started **!**. Recycle a test file **!**. Show in Explorer **!**.
11. Uninstall: asks in a dialog, then one folder is in the Recycle Bin and its secrets are gone **!**.
12. Keys: Ctrl+K lists actions, their shortcuts work, Esc goes back one screen, Enter inside a text area makes a new line and doesn't submit.
13. Pages: `Probe Pages` shows a hint, a filter at the top right on Ctrl+P, more rows while scrolling, sections and submenus in Ctrl+K, two messages at once.
14. Selected: select text in Notepad, run `Selected` **!**; select two files in Explorer and run it again **!**. It asks first.
15. `Choose`: two fields beside the search box. Then Choose File… opens Windows' window in front, and the form is still there afterwards with what was typed **!**.
16. `Bar`: in Manage Extensions turn on "Show by the clock". The icon and tooltip appear, both mouse buttons open the menu, "Add one" changes the tooltip from 3 to 4, Hide This Icon removes it. Turn it on again and quit Niwcast: no icon stays behind **!**.
17. Sign in with a real account in an extension that uses the web page, once the `niwcast://oauth` link is in **!**. This decides whether sign-in works at all.
18. Turn the light look on: an extension's page and icon follow.
19. Turn Probe off: its commands leave the launcher, its data stays.
20. Compare the size of `niwcast.exe` before and after.

## 5. Tested, and only compiled

**Tested on Linux**, `cargo test` (29 tests) and 20 steps in Chrome with the app's real page on the real feature (`cargo run --example extensions-preview <empty folder>`):
- Six real extensions, built with Raycast's tool, run in the engine: Hacker News, Lucide Icons, Password Generator, UUID Generator, Lorem Ipsum, and Visual Studio Code's recent projects with a test database. The first two got prepared web answers, and the last ran its Mac branch.
- Base64 and UUID Generator built from source and installed, about 5 s each. Color Picker and Kill Process did not build here: they have Swift or Rust helpers.
- Permissions, memory and time limits, the off switch, secrets, uninstall, hashing, encryption and compression against known answers, databases that can't be changed.
- The store's icons came from GitHub.
- Signing in with a made-up provider, selected text, snippets and quicklinks, file choices and the menu by the clock with stand-ins for Windows and the other areas.

**Only compiled**, with `x86_64-pc-windows-gnu`, never run: all of `src/win.rs` (clipboard, Recycle Bin, Explorer and its selected files, choosing files, default apps, opening and ending programs, memory),
the icons by the clock in `src/tray.rs`,
starting programs and package managers on Windows, Windows paths and network paths, Import from Raycast.
**Never run anywhere:** listing and downloading an extension from GitHub, as api.github.com is closed to this repository here. A real web request from an extension, and web sockets, also got no further than this environment's proxy.

`NIWCAST_BUILT=<folder of built extensions>` turns on the six real ones and `NIWCAST_SOURCE=<folder>` the source build. **Without them those 7 tests pass without checking anything.**

## 6. New dependencies

| Crate | Licence | For |
|---|---|---|
| rquickjs 0.15 (QuickJS-ng) | MIT | JavaScript engine |
| rusqlite 0.37, bundled SQLite | MIT, public domain | `node:sqlite`. The app can hold one version of SQLite only, so this follows the AI area |
| ureq 3, rustls, rustls-platform-verifier, aws-lc-rs | MIT or Apache-2.0, ISC, BSD-3-Clause | Web requests with Windows' own certificates |
| tungstenite 0.30 | MIT or Apache-2.0 | Web sockets |
| flate2, base64, getrandom, md-5, sha1, sha2, hmac, pbkdf2, aes, aes-gcm | MIT or Apache-2.0 | Node's `crypto` and `zlib` |
| jiff 0.2 | Unlicense or MIT | Time zones |

aws-lc-rs, QuickJS and SQLite are C and need Visual Studio's compiler, which the PC has. A small program with only this crate is 6.3 MB on Linux, optimised for size.
Node is needed to install from source and to change `runtime/` (`npm install --ignore-scripts && npm run build`), not to build Niwcast.
