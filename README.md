<h1 align="center">
  <img src="ui/logo.svg" alt="Niwcast app icon" width="128" height="128"><br>
  Niwcast
</h1>

<p align="center">
  <strong>Press. Type. Done.</strong><br>
  A keyboard launcher for Windows. Fast, free, and open source.<br>
  Inspired by, and built on the work of, <a href="https://github.com/abue-ammar/tinycast"><strong>Tinycast</strong></a>.
</p>

<p align="center">
  <a href="https://rmoura98.github.io/niwcast-website/"><strong>Website</strong></a> ·
  <a href="#features"><strong>Features</strong></a> ·
  <a href="#install"><strong>Install</strong></a> ·
  <a href="#thank-you-tinycast"><strong>Thank you, Tinycast</strong></a> ·
  <a href="docs/development.md"><strong>Development</strong></a> ·
  <a href="#support"><strong>Support</strong></a>
</p>

<p align="center">
  <img src="docs/images/panel.png" alt="The Niwcast panel, suggesting apps and commands">
</p>

Press **Alt+Space**, type a few letters, press **Enter**. Your hands stay on the keyboard.

- **Quick to appear.** The panel is ready to type in about 55 ms after the hotkey, measured on a Windows PC.
- **No account, no telemetry.** There is nothing to sign up for.
- **Free and open source.** Built with Tauri 2 and Rust, not Electron.

## Thank you, Tinycast

Niwcast exists because of [Tinycast](https://tinycast.dev), the macOS launcher by
[Abue Ammar](https://github.com/abue-ammar) and its contributors. It is a wonderful piece of software, and it is the
reason this project was started.

What makes it so good:

- **It is properly native.** SwiftUI and AppKit, with no dependencies, no Electron and no telemetry.
- **It does a lot and still feels small.** Apps, clipboard history, calculator, emoji, notes, snippets, AI, dictation and
  more, all behind one search field.
- **It knows what it wants to be.** Its page on
  [what Tinycast won't do](https://github.com/abue-ammar/tinycast/blob/main/docs/not-planned.md) puts simple, light and
  fast first, and explains every "no" with care.
- **It is a pleasure to learn from.** The code is clear, documented and thoroughly tested, and it is shared with everyone
  under the AGPL.

Tinycast is made for the Mac, on purpose. Niwcast brings the same idea to Windows, and it didn't start from zero: the
search ranking, calculator, emoji search, quicklinks and clipboard rules are ported from Tinycast's Swift code to Rust.
The calculator is checked against 1,418 of Tinycast's own test cases. Each ported file names the file it came from, and
[NOTICE.md](NOTICE.md) has the full credit.

**On a Mac? Use [Tinycast](https://tinycast.dev).** And if Niwcast is useful to you, please
[star Tinycast](https://github.com/abue-ammar/tinycast) and consider
[supporting its development](https://tinycast.dev/support). The best ideas here started there.

<sub>Niwcast is a separate project. It is not made or endorsed by Tinycast's authors, so please report Niwcast's bugs
here and not to them.</sub>

## Features

A feature is marked as working once its main job has passed a test in the real app on a Windows PC.

| | Feature | |
|---|---|---|
| ✅ | **Panel** | Opens with a hotkey, closes with Esc, and has a menu of actions for every result |
| ✅ | **App search** | Finds and opens desktop and Store apps, and learns which ones you use |
| ✅ | **Calculator** | `20% off 50`, `5 km in miles`, `12 eur to nok` with daily exchange rates |
| ✅ | **Clipboard history** | Search, pin and paste what you copied. Encrypted, and kept on your PC |
| ✅ | **Emoji** | `:rocket`, in several languages |
| ✅ | **Quicklinks** | `g rust traits` searches Google. Add your own |

<p align="center">
  <img src="docs/images/calculator.png" alt="12 euros converted to Norwegian kroner" width="49%">
  <img src="docs/images/clipboard.png" alt="Clipboard history, with a preview of a copied color" width="49%">
  <img src="docs/images/emoji.png" alt="The emoji page, with its categories" width="49%">
  <img src="docs/images/light.png" alt="A search in the light look" width="49%">
</p>

**Coming:** notes and snippets, file search and system commands, calendar and widgets, AI chat, dictation, and full
settings with hotkeys and backup.

**In progress:** extensions, with a built-in store to find them.

Tinycast is building the same for the Mac. From the "In progress" list on
[its roadmap](https://tinycast.dev/roadmap/):

> - Tinycast native extensions
> - A built-in store with 50 native extensions at launch
> - TinycastKit, the Swift SDK for building extensions

That is Tinycast's plan for its own app, not a promise about Niwcast. We hope to support the same community extensions
once they are available.

Window management isn't planned for now, because Windows already has it built in.

## Install

There is no installer yet, so you build it yourself. You need [Rust](https://rustup.rs) with the MSVC toolchain, the
Visual Studio C++ Build Tools, and WebView2, which comes with Windows 11.

```powershell
git clone https://github.com/RMoura98/niwcast
cd niwcast
powershell -ExecutionPolicy Bypass -File run.ps1
```

This builds Niwcast and starts it.

| Key | Does |
|---|---|
| Alt+Space | Open or close Niwcast |
| ↑ ↓ | Move |
| Enter | Run the main action |
| Ctrl+K | Show all actions |
| Ctrl+, | Open settings |
| Esc | Clear the text, go back, then close |

If another app, such as Raycast, already uses Alt+Space, Niwcast opens with **Alt+Shift+Space** instead. You can change
the hotkey in the [settings file](docs/development.md#settings-and-log).

## Support

Niwcast is free and stays free. If it helps you, you can [sponsor its development](https://github.com/sponsors/RMoura98) ♥

Tinycast made it possible, so please think of [supporting Tinycast](https://tinycast.dev/support) too.

## License

Niwcast is licensed under the [AGPL-3.0 license](LICENSE), the same license as Tinycast. Parts of it are
Copyright (C) 2026 Abue Ammar. See [NOTICE.md](NOTICE.md).
