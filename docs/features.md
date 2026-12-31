# Features

This is the state of version 0.2.0. "Works" means that the feature passed its tests on a Windows PC. Some were tested only with
sample content, and the table says so.

| Feature | What it does | State |
|---|---|---|
| Panel | Opens with Alt+Space, closes with Esc, and has a menu of actions for every result | Works |
| App search | Finds and opens desktop and Store apps, and learns which ones you use | Works |
| Calculator | `20% off 50`, `5 km in miles`, `12 eur to nok` with daily exchange rates | Works |
| Clipboard history | Search, pin and paste what you copied. Encrypted, and kept on your PC | Works |
| Emoji | `:rocket`, in several languages | Works |
| Quicklinks | `g rust traits` searches Google. Add your own | Works |
| File search | Finds files and folders | Works, tested with sample content |
| System commands | Actions for Windows itself, such as emptying the Recycle Bin | Works, tested with sample content |
| Notes and snippets | Quick notes, and text you use often | Works, tested with sample content |
| Calendar and widgets | Your next meetings, and small cards above the search | Works, tested with sample content |
| AI chat | Ask a question from the panel | Works with a pretend model, not yet tried with a real one |
| Settings | Hotkeys, aliases, looks and backup | Works, tested with sample content |
| Languages | English, German, Spanish, French, Japanese, Korean, Brazilian Portuguese, Russian and Simplified Chinese. Follows Windows, or your choice | Works. No native speaker has checked the texts yet |
| Updates | Tells you about a new version and installs it when you ask. Looks for one about every 12 hours, which you can turn off | New in 0.2.0 |
| Dictation | Turns speech into text on your PC | Not yet tried with real speech |
| Camera | A quick look at yourself before a call | Not tested yet |
| Extensions | See the [README](../README.md#install) | Not in the first version |

Window management isn't planned for now, because Windows already has it built in.

<p align="center">
  <img src="images/calculator.png" alt="12 euros converted to Norwegian kroner" width="49%">
  <img src="images/clipboard.png" alt="Clipboard history, with a preview of a copied color" width="49%">
  <img src="images/emoji.png" alt="The emoji page, with its categories" width="49%">
  <img src="images/light.png" alt="A search in the light look" width="49%">
</p>

## Keys

| Key | Does |
|---|---|
| Alt+Space | Open or close Niwcast |
| ↑ ↓ | Move |
| Enter | Run the main action |
| Ctrl+K | Show all actions |
| Ctrl+, | Open settings |
| Esc | Clear the text, go back, then close |

If another app already uses Alt+Space, Niwcast opens with Alt+Shift+Space until it is free again.

## Where the logic comes from

Search ranking, the calculator, emoji search, quicklinks and the clipboard rules are ported from
[Tinycast](https://github.com/abue-ammar/tinycast)'s Swift code to Rust. The calculator is checked against 1,418 of
Tinycast's own test cases. Each ported file names the file it came from.
