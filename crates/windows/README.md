# niwcast-windows

Installed apps, launching, clipboard history and pasting for Niwcast. A plain library: no Tauri, no UI.
Off Windows it compiles to stubs, so the workspace still checks on Linux.

## Apps

```rust
pub struct App { id, name, kind: Desktop | Store, path: Option<String>, subtitle: Option<String>, keywords: Vec<String>, shell_target }

installed_apps() -> Vec<App>                    // sorted by name; run it off the UI thread
icon_png(&App, size: u32) -> Option<Vec<u8>>    // 16 to 256, ask for 64; smaller if the program has no larger icon, so centre it; slow-ish, so load per visible row and cache by id
launch(&App) -> Result<(), String>
launch_as_admin(&App) -> Result<(), String>     // desktop apps only
open_url(&str) -> Result<(), String>            // http and https only
```

- `id` is stable, so use it for usage counts and favourites.
- `keywords` are extra names to match, such as `winword`. `subtitle` is set only when two apps share a name.
- **Keep the `Vec<App>` in Rust and let the UI send back only an `id`.** `launch` opens whatever `shell_target`
  says, so don't accept a whole `App` from the web page.
- Manuals, web links and uninstallers in the Start menu are left out.

## Windows Settings pages

```rust
settings_pages() -> Vec<SettingsPage>        // { id, name, section, keywords }, about 90, fixed until Windows is upgraded
open_settings_page(&id) -> Result<(), String>
```
Show them as "Windows Setting", after apps. For the icon, use the Settings app's own entry from `installed_apps`.
Names are English whatever the Windows language. Pages for the other Windows version, and battery pages on a PC
without one, are left out. A page Windows doesn't have opens the Settings home page.

## Clipboard history

```rust
let history = ClipboardHistory::open(local_app_data.join("Niwcast").join("clipboard"))?;  // clone it freely
let watcher = history.watch(move || app_handle.emit("clipboard-changed", ()))?;           // stops when dropped, so store it

history.search(query, ClipFilter::All) -> Vec<ClipItem>   // pinned first, then newest
history.copy(id)?                      // back on the clipboard, moved to the top
history.copy_plain(id)?                // a file becomes its path; an image is copied as it is
history.edit(id, text)?                // text entries only, up to 32,000 characters; keeps id, place and pin
history.paste_next(window) -> Result<bool, String>       // Paste Sequentially; false = "Nothing left to paste"
history.set_text_search(bool)?         // search inside pictures and PDFs; off until turned on
ClipboardHistory::has_text_inside(&item) -> bool
history.text_inside(id) -> Result<String, String>        // Copy Text; empty = "No text found"
history.image_png(id) -> Option<Vec<u8>>
history.toggle_pin(id)?   history.remove(id)?   history.clear()?   // clear keeps pinned entries
history.set_paused(bool)   history.set_retention_days(Option<u32>)?   history.set_ignored_apps(&[String])

pub struct ClipItem { id, kind: Text | Image | File, text, form: Option<Plain | Color | Link | Email>,
                      size: Option<(u32, u32)>, created_at, pinned_at, source_app }   // times in ms since 1970
```

To paste the chosen entry into the program the user came from:

```rust
let before = focused_window();      // just before the launcher is shown
history.copy(id)?;
window.hide()?;
paste_into(before)?;                // off the UI thread; waits about 0.1 s
```

- **Paste as Plain Text:** the same with `copy_plain`.
- **Paste Sequentially:** give it its own hotkey, and on each press call `paste_next(focused_window())` off the UI
  thread, without showing the launcher. It ignores a held key. On an error the entry stays on the clipboard and the
  next press retries it.
- **Edit Entry:** `edit`, then `copy(id)`, as Tinycast puts the edited text on the clipboard.
- **Copy Text:** `text_inside`, off the UI thread, then `set_clipboard_text`.

`set_clipboard_text(&str)` is for calculator results and emoji. It enters history like any copy.
Settings aren't saved here: apply the user's choices each time after `open`.
All types serialise in camelCase.

### Privacy
- Nothing leaves the PC. Files are encrypted for the signed-in Windows user (DPAPI). Another program
  running as that same user could still decrypt them. Use `%LOCALAPPDATA%`, never the roaming folder.
- Not recorded: anything marked `ExcludeClipboardContentFromMonitorProcessing`, `Clipboard Viewer Ignore` or
  `CanIncludeInClipboardHistory = 0`, and anything copied from `DEFAULT_IGNORED_APPS` (common password managers).
- A password copied from a program that sets no mark and isn't on that list **is** recorded.

- Text recognition is Windows' own and runs on the PC. The recognised text is encrypted like the rest and deleted with its entry.

### Text inside pictures and PDFs
Uses the recognition languages installed in Windows; without one, `text_inside` returns an error that says so.
Files over 32 MB are skipped, and only the first 64 pages of a PDF are read. New entries are read one at a time once
the keyboard and mouse have been still for two seconds. Two differences from Tinycast: PDF pages are always drawn and
recognised, because Windows offers no way to read a PDF's own text, and it runs inside Niwcast, not in a helper process.

### Limits
90 days, 10,000 unpinned entries, 16 MB of text together, 32,000 characters per text (longer ones are skipped), 32 files per copy.
Rich text is kept as plain text, also from a copy that has nothing else.

## Tests

```
cargo test                                            safe anywhere; on Windows it also reads text from a picture and a PDF
cargo test -- --ignored --test-threads=1              replaces the clipboard, opens windows for a moment, needs hands off for a few seconds, adds and removes a Start menu entry
cargo run --example apps                              lists apps and icons; add --icons <folder> to save the icons
cargo run --example apps -- --launch Notepad          starts one
cargo run --example clipboard                         prints the kind and source of each copy, never its content
```

## Licence
AGPL-3.0-only. The history rules, text classification, paste checks, paste sequence and app naming are ported from
[Tinycast](https://github.com/abue-ammar/tinycast) (commit a54689df), Copyright (C) 2026 Abue Ammar.
Each ported file names its source. The code in `src/win` is new, apart from the checks in `paste.rs` and the limits in `ocr.rs`.
