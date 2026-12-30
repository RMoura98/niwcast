# Notes, snippets, text in other apps, dictionary

Crate `niwcast-notes-snippets`, area `notes-snippets`. AGPL-3.0-only. Ported files name their Tinycast source at the top
(github.com/abue-ammar/tinycast, commit c492d6e).

## 1. Commands and views

| Command | What it does | View |
|---|---|---|
| `notes.show` Show Notes | Opens the floating editor on the last note | window `notes`, page `notes.html` |
| `notes.create` Create Note | Opens it on a new note | the same window |
| `notes.search` Search Notes | Lists notes by title and text | `notes`, drawn by the app from `rows()` |
| `snippets.search` Search Snippets | List and preview; paste, copy, edit, pin, delete | `snippets` |
| `snippets.create` Create Snippet | The editor. A hotkey starts it with the selected text | `snippet-editor` |
| `define` Define Word | English dictionary, offline | `define` |
| `snippet.<hash>` | One per enabled snippet, so each can have a hotkey. Pastes | `arguments`, if it has any |

Typing `define mango` or `def mango` in the launcher also offers the dictionary.

Keys in the notes window: Ctrl+N new, Ctrl+P browse, Ctrl+O folder, Ctrl+F find, F2 rename, Esc or Ctrl+W close, Ctrl+B/I/E/K bold,
italic, code, link, Ctrl+Shift+X strikethrough, Ctrl+Shift+B quote, Ctrl+Shift+C code block, Ctrl+Shift+7/8/9 lists,
Ctrl+Shift+0 to 3 headings, Ctrl+Shift+T formatting bar.

## What the app has to do

1. Register `niwcast_notes_snippets::create`, copy `ui/` to `ui/features/notes-snippets/`.
2. Once at startup, call `text::connect_clipboard(ClipboardLink { borrowing, recent })`:
   - `borrowing(true)` and `borrowing(false)` come around each time the clipboard is borrowed. Clipboard history must not record in between.
   - `recent(n)` returns the newest `n` texts of the clipboard history, for `{clipboard offset=1}`. Without it only the current text works.
3. The `notes` window needs dragging by `data-tauri-drag-region` (`core:window:allow-start-dragging`) and `close()`. `notes.html` loads
   `../../style.css`, `../../icons.js` and `../../bridge.js`. For a light theme it needs the same `data-theme` on `<html>` as the panel.
4. The panel must let `ctx.searchVisible(false)` views keep the focus. They handle their own keys and clicks and stop them from
   bubbling, except Esc, Ctrl+K and Ctrl+comma.

### Text in other apps, for other areas: `niwcast_notes_snippets::text`

```rust
let bridge = TextBridge::new();
let target = bridge.target();                       // the window in front, or
let target = bridge.target_from(host.target_window()); // the one the launcher opened over
bridge.read_selection(&target, true)?;              // Ok(None): nothing selected. true: may copy if Windows can't say
bridge.insert(&target, &Insert::new("text"))?;      // at the caret, over the selection
bridge.caret_context(&target);                      // Some((before, after)), never copies, None if unknown
```
Call these off the UI thread, with Niwcast's own window hidden. `TextError` has a sentence to show for each failure.
Short text is typed as Unicode keys. Longer text goes through the clipboard, and everything that was on it is put back, unless
something else was copied meanwhile. Nothing is typed or read in a password field, or if another window came to the front.

Raycast import: call `snippets.import` with `{ "snippets": [{ "name", "text", "keyword" }] }`. Returns how many were new.

## 2. Settings and stored data

| Key | Title | Default |
|---|---|---|
| `notesEnabled` | Enable Notes | on |
| `notesRendersMarkdown` | Render Markdown | on |
| `notesShowsFormattingBar` | Show Formatting Bar | on |
| `notesFolder` | Notes Folder | empty: `Notes` in the data folder |
| `snippetsEnabled` | Enable snippets | **off** |
| `snippetsShowInLauncher` | Show in launcher | on |
| `snippetDefaultAction` | Default action | Paste (or Copy to Clipboard) |
| `snippetsFolder` | Snippets Folder | empty: `Snippets` in the data folder |

Notes and snippets are plain `.md` files; a note's file name is its title. `current-note.txt` remembers the last note.
Deleting moves files to the Recycle Bin.

**Typing is watched only while "Enable snippets" is on**, and the setting says so. The listener keeps as many characters as the longest
keyword, in memory. It never logs or saves them, and it stops in password fields that Windows reports, and in Niwcast's own windows
except the notes window. A program that draws its own password field without telling Windows can't be recognised.

## 3. What Tinycast does that this doesn't

| Tinycast | Here |
|---|---|
| Show in Menu Bar (notes) | Left out: features have no tray icon of their own |
| Watches the snippets folder | Read again when Search Snippets opens and at startup |
| Copy Deeplink to a note | Left out: Niwcast has no links of its own |
| Fit Window to Note, double-click moves to the corner, remembers its place | Left out: a feature can't move or resize its window |
| Imports Raycast's export file | Only `snippets.import` above; the settings thread reads the file |
| macOS dictionary, other languages | English only, from Open English WordNet, since Windows has no dictionary to ask |
| ⌥⌘1 to 3 and ⌥⌘C | Ctrl+Shift, because Ctrl+Alt is AltGr and types characters on many keyboards |

`{date}` and the like use Windows' own regional formats, so they look different from macOS.

## 4. Proof list, for the PC

**All of these use the keyboard, open windows and use the clipboard. Leave the PC alone meanwhile.** Turning snippets on starts
watching typing, so turn it off again after, or use a separate data folder.

First the crate's own tests. They should take under a minute, and open small windows titled "Niwcast Notes":
`cargo test -p niwcast-notes-snippets` and then
`cargo test -p niwcast-notes-snippets -- --ignored --test-threads=1`

| # | Steps | Expected |
|---|---|---|
| 1 | Create Note. Type `# Shop`, Enter, `[] milk`, Enter, `eggs`. Click the first box | Large heading, two checkboxes, the first ticked. `Untitled.md` has the same text within a second |
| 2 | Ctrl+P, `milk`, Enter; F2, `Food`, Enter; drag the window by its top; Esc | Finds it, renames the file, moves, closes |
| 3 | Search Notes, open the menu, Move to Recycle Bin | Gone from the list, there in the Recycle Bin |
| 4 | Search Snippets, Enter to turn on, Ctrl+N. Text `Hi {argument name="Who"}, {date}{cursor}!`, name `Hello`, keyword `!hi`, Ctrl+Enter | Listed with its keyword |
| 5 | Copy the word `mine` in Notepad. Type `!hi` | Keyword goes, Niwcast asks for Who. Type `Ana`, Enter: `Hi Ana, <date>!` with the caret before `!` |
| 6 | Ctrl+V in Notepad | `mine`: the clipboard is unchanged. Nothing from step 5 is in the clipboard history |
| 7 | A snippet of 300 characters over several lines, keyword `!long`, in Notepad, then in a browser text field, then in Windows Terminal | The whole text each time. In Terminal, no command is stopped |
| 8 | Type `!hi` in a browser password field | Nothing happens |
| 9 | Snippet `<{selection}>`. Select a word in Notepad, open the launcher, run it | The word with brackets around it |
| 10 | Type `!hi` in a window running as administrator | Nothing happens, and Niwcast keeps working |
| 11 | `define run` in the launcher, Enter; Down; Enter | Definitions, then "Copied" |
| 12 | Turn off Enable snippets, type `!hi` | Stays as typed |

## 5. Tested, and only compiled

Tested on Linux: notes, snippets, templates, keywords, files and dictionary (25 tests); Markdown and its editing (26 tests, with
Tinycast's own cases); both pages in Chrome against the real Rust code, with the app's stylesheet and security policy.

**Only compiled, never run:** everything in `src/win/` (keyword listener, typing and pasting, clipboard loan, reading the
selection, password check), the Recycle Bin, Windows' date formats, and the ignored tests for them. Wine crashed here before it could start.

Known limits: Windows' own clipboard history (Win+V) may record text copied to read a selection. Reading a selection through UI
Automation can switch on a browser's accessibility mode, which uses a little more memory. If a hotkey program types the keyword, it counts as typing.

`node --test tests-ui/*.test.mjs` runs the Markdown tests.

## 6. New dependencies

| What | Licence |
|---|---|
| `flate2` | MIT or Apache-2.0 |
| `unicode-normalization`, `unicode-segmentation` | MIT or Apache-2.0 |
| `uuid` | MIT or Apache-2.0 |
| CodeMirror 6, one 293 KB file in `ui/vendor`, no build step. Rebuild: `tools/editor` | MIT |
| Open English WordNet, 9.9 MB in `data/dictionary.bin`, inside the exe. Rebuild: `tools/build-dictionary.py` | CC BY 4.0 and the WordNet licence, see `data/NOTICE.txt`. The app's About page should credit it |
