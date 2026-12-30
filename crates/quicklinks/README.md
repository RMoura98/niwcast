# Quicklinks

The quicklinks list, the editor, import and export, and one place that opens a quicklink. It plugs in as described in
`../README.md`. In the repo: this folder is `crates/quicklinks`, and `ui/` goes to `ui/features/quicklinks`.
What a link means (placeholders, web address or file, saved format) stays in `niwcast-core`.
AGPL-3.0-only. Follows Tinycast's `Features/Quicklinks`; each file names its source.

## Joining it

1. Take the new `core` with it. It adds `Quicklink::created_at`, `QuicklinkLibrary::put`, `Engine::set_quicklinks` and a public
   `has_placeholder`. Nothing was removed.
2. Before features load: `niwcast_quicklinks::adopt(&config.join("quicklinks.json"), &data_dir)?`, with this feature's data folder.
   It copies the existing file once and leaves the old one alone.
3. Next to `connect_clipboard` of notes-snippets: `niwcast_quicklinks::connect_clipboard(|count| recent texts, newest first)`.
4. Add `("quicklinks", niwcast_quicklinks::create)` to `AREAS`.
5. **The feature owns the list now.** After loading, and on every `host.commands_changed()` from this area:
   `engine.set_quicklinks(QuicklinkLibrary::from_json(&call("quicklinks", "library", null).to_string())?)`.
   A deleted quicklink then loses its favorite slot and ranking. Links are marked off when the settings say so.
   If this feature didn't load, leave the engine's list as it is.
   Remove `quicklinks_path`, `load_quicklinks`, `reload_quicklinks` and the "Edit Quicklinks" command.
6. **Open every quicklink through it.** Replace the end of `open_quicklink` and `open_link` with
   `features.run("quicklinks/<quicklink id>", "open", text)`, where the id is the engine's (`quicklink:…`) and `text` is what was typed for
   the first field, or the whole query for "Use … with". Call `used(..)` when it returns `Close`. If something is still missing it returns
   the `search` view, with that quicklink selected and the cursor in its field, so the alias hints can go.
   The other actions work on root rows too: `edit`, `copy`, `pin`, `duplicate`, `reveal`, `default-app`, `delete`.
   `delete` does not ask, so leave it off root rows.
7. Commands that start with `link.` are single quicklinks, there so that each can have a hotkey. Leave them out of the main search,
   because the engine already lists them. When one disappears, drop its hotkey: the delete question says that happens.
8. For icons on root rows, `view.js` exports `symbol({ icon, kind, link })`. `icon` is a name from `icons.js` or an emoji.

## Commands and views

| Command | Does |
|---|---|
| `search` Search Quicklinks | Opens the list |
| `create` Create Quicklink | Opens the editor |
| `import` Import Quicklinks | Asks for a JSON file, then shows what it would add |
| `export` Export Quicklinks | Saves all of them as a JSON file |
| `link.<name>` | Opens that quicklink. As a hotkey it can take the selected text |

| View | Shows |
|---|---|
| `search` | The list with details. Values a link needs are typed beside the search field: Tab moves, Enter goes to the next empty one or opens |
| `editor` | Link, Insert Placeholder, Open With, name, alias, icon, Show in root search, Pin to top |
| `import` | The new quicklinks in a file. Files, programs and other apps are marked. Nothing is added before Enter |

Keys in the list: Enter, Ctrl+Enter (default app), Ctrl+Shift+C, Ctrl+E, Ctrl+N, Ctrl+D, Ctrl+. (pin), Ctrl+F (File Explorer), Ctrl+Shift+Delete.

## Settings and stored data

`quicklinksEnabled` (on), `quicklinksShowInLauncher` (on), `quicklinkOpensNewWindow` (off), `quicklinkPassesSelectedText` (off),
`quicklinkConfirmsBeforeDelete` (on). Titles are Tinycast's. In Tinycast quicklinks start turned off; here they already worked, so they start on.

`quicklinks.json` in the feature's data folder. A first run gets four searches (Google, YouTube, GitHub, Wikipedia). A file that can't be read
is left alone, reported in the list, and copied to `quicklinks-damaged-<time>.json` before the first change.
Don't edit the file while Niwcast runs. Collection for backup and sync: `quicklinks`, not sensitive. Keys that don't start with `quicklink:`,
such as those of the Raycast import, are added as new ones.

## Different from Tinycast

- The list doesn't show a quicklink's hotkey, because a feature can't see hotkeys.
- Icons are 23 of Niwcast's drawings, not Apple's symbols. An emoji from an import is kept, but the editor can't pick a new one.
- When the chosen app is gone, a sentence points to Ctrl+Enter instead of a window with "Open with Default".
- Open With lists desktop apps only. Store apps have no program file to give a link to.
- A new window needs Chrome, Edge, Firefox, Brave, Vivaldi, Opera or a relative.
- Opening from this list doesn't count for the ranking of the main search.
- Added here: aliases, and the review before an import. An imported "open with" program is dropped unless it is installed here.

## Tests

- `cargo test`: 12 tests with a made-up Windows.
- `node tests/ui.mjs <the app's ui folder> <folder for pictures>`: 8 walks through the views with key presses in Chrome, in the app's own page,
  and pictures in both themes. Set `PLAYWRIGHT` and `CHROME` if they aren't found.
- **Only compiled, never run:** everything in `src/win.rs`, so opening, the new window, the file windows, File Explorer and reading the selection.

## To prove on the PC

Use a test data folder (`NIWCAST_DATA`). Steps 2, 3, 5 and 6 open windows; step 5 briefly uses the clipboard.

1. Search Quicklinks, Ctrl+N, link `https://example.com/{argument name="A"}/{argument name="B"}`, name `Two`, Enter. It says "Quicklink created".
2. Enter, type `x`, Enter, type `y z`, Enter. The browser opens `https://example.com/x/y%20z` and the panel closes.
3. Turn on Open in a new window and repeat. It opens in a new browser window.
4. In the main search, open a starter quicklink with its alias (`g test`), and without text: the cursor lands in its field.
5. Give a starter quicklink a hotkey and turn on Pass selected text. Select a word in Notepad and press it. The word is searched.
   With nothing selected, the panel opens on the field.
6. Export, then import the same file: "Every quicklink in this file is already in your library." Check that the file window comes to the front,
   from the panel and from a hotkey. Delete one quicklink, import again, and the review shows just that one.
7. Make a quicklink to an existing file: Enter opens it, Ctrl+F shows it in File Explorer. Rename the file: "Nothing exists at … any more."
8. Make one with Open With set to Notepad and a `.txt` path that has a space in it.
9. Make a quicklink a favorite, delete it, and see its favorite slot and hotkey gone.

## Dependencies

None that Niwcast doesn't have already: `serde`, `serde_json`, `windows` 0.62.2, and our own `core`, `feature`, `windows` and `notes-snippets`
(for reading the selection).
