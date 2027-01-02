<h1 align="center">
  <a href="https://rmoura98.github.io/niwcast-website/"><img src="ui/logo.svg" alt="Niwcast app icon" width="112" height="112"></a><br>
  Niwcast
</h1>

<p align="center">
  A keyboard launcher for Windows. Fast, free, and open source. Inspired by Tinycast.
</p>

<p align="center">
  <a href="https://rmoura98.github.io/niwcast-website/"><strong>Website</strong></a> ·
  <a href="#install"><strong>Install</strong></a> ·
  <a href="https://rmoura98.github.io/niwcast-website/docs.html"><strong>Docs</strong></a> ·
  <a href="#support"><strong>Support</strong></a>
</p>

<p align="center">
  <a href="https://github.com/RMoura98/niwcast/releases/latest"><img alt="Latest release" src="https://shieldcn.dev/github/release/RMoura98/niwcast.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;label=RELEASE&amp;logo=lu:Tag&amp;labelTextColor=768390&amp;valueColor=3B82F6"></a>
  <a href="https://github.com/abue-ammar/tinycast"><img alt="Inspired by Tinycast" src="https://shieldcn.dev/badge/INSPIRED%20BY-TINYCAST.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Sparkles&amp;labelTextColor=768390&amp;valueColor=8B5CF6"></a>
  <a href="https://github.com/sponsors/RMoura98"><img alt="Sponsor Niwcast" src="https://shieldcn.dev/badge/SPONSOR-RMOURA98.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Heart&amp;labelTextColor=768390&amp;valueColor=EC4899"></a>
  <br>
  <img alt="Windows 11" src="https://shieldcn.dev/badge/WINDOWS-11.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:AppWindow&amp;labelTextColor=768390&amp;valueColor=768390">
  <img alt="Tauri 2" src="https://shieldcn.dev/badge/TAURI-2.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=tauri&amp;labelTextColor=768390&amp;valueColor=C2710C">
  <img alt="Language: Rust" src="https://shieldcn.dev/badge/LANGUAGE-RUST.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=rust&amp;labelTextColor=768390&amp;valueColor=EA580C">
  <a href="LICENSE"><img alt="License: AGPL-3.0" src="https://shieldcn.dev/badge/LICENSE-AGPL--3.0.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Scale&amp;labelTextColor=768390&amp;valueColor=768390"></a>
</p>

<p align="center">
  <img src="docs/screenshot.jpg" alt="Niwcast command palette">
</p>

Built with Tauri 2 and Rust. No Electron, no account, no telemetry.

[Explore all features →](docs/features.md)

## Thank you, Tinycast

Niwcast exists because of [Tinycast](https://tinycast.dev), the wonderful macOS launcher by
[Abue Ammar](https://github.com/abue-ammar) and its contributors. It is properly native, it does a lot and still feels
small, and its code is a pleasure to learn from. Niwcast's search, calculator, emoji, quicklinks and clipboard rules are
ported from it, and [NOTICE.md](NOTICE.md) has the full credit.

**On a Mac? Use [Tinycast](https://github.com/abue-ammar/tinycast), and give it a star.** Niwcast is a separate project,
not made or endorsed by Tinycast's authors.

## Install

On Windows 11:

```powershell
winget install RMoura98.Niwcast
```

Or download the setup file from [Releases](https://github.com/RMoura98/niwcast/releases/latest) and open it. winget can
be a version behind for a day or so after a release. Neither needs admin rights.

Windows may say the publisher of the setup file is unknown, because it isn't signed yet. Choose **More info**, then
**Run anyway**.

Press **Alt+Space** to open it.

<details>
<summary><b>Build it yourself</b></summary>

On Windows 11, with [Rust](https://rustup.rs) (MSVC) and the Visual Studio C++ Build Tools:

```powershell
git clone https://github.com/RMoura98/niwcast
cd niwcast
powershell -ExecutionPolicy Bypass -File run.ps1
```

This builds Niwcast and starts it. Add `-Installer` to make the setup file too. More in the
[development notes](docs/development.md).

</details>

**Extensions?** Not in the first version. Tinycast is building them for the Mac, and we hope to support the same
community extensions once they are available. From [its roadmap](https://tinycast.dev/roadmap/):

> - Tinycast native extensions
> - A built-in store with 50 native extensions at launch
> - TinycastKit, the Swift SDK for building extensions

## Support

Niwcast is free and stays free. If it earns a place on your PC, consider sponsoring its development. Thank you!

<p align="center">
  <a href="https://github.com/sponsors/RMoura98"><img alt="Sponsor Niwcast on GitHub" src="https://shieldcn.dev/badge/SUPPORT-NIWCAST.svg?variant=outline&amp;size=lg&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Heart&amp;labelTextColor=768390&amp;valueColor=3B82F6&amp;logoColor=3B82F6"></a>
</p>

## Privacy and code signing

What Niwcast stores and when it goes online: [privacy policy](PRIVACY.md).

We are applying for free code signing provided by [SignPath.io](https://about.signpath.io), with a certificate by
[SignPath Foundation](https://signpath.org). Who builds and signs the setup file: [code signing policy](CODE_SIGNING.md).

## License

Niwcast is licensed under the [AGPL-3.0 license](LICENSE), like Tinycast. Parts are Copyright (C) 2026 Abue Ammar.
