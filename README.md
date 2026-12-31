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
  <a href="https://rmoura98.github.io/niwcast-website/roadmap.html"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/STATUS-IN%20DEVELOPMENT.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Hammer&amp;valueColor=60A5FA" /><img alt="Status: in development" src="https://shieldcn.dev/badge/STATUS-IN%20DEVELOPMENT.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=lu:Hammer&amp;valueColor=2563EB" /></picture></a>
  <a href="https://github.com/abue-ammar/tinycast"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/INSPIRED%20BY-TINYCAST.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Sparkles&amp;valueColor=A78BFA" /><img alt="Inspired by Tinycast" src="https://shieldcn.dev/badge/INSPIRED%20BY-TINYCAST.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=lu:Sparkles&amp;valueColor=7C3AED" /></picture></a>
  <a href="https://github.com/sponsors/RMoura98"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/SPONSOR-RMOURA98.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Heart&amp;valueColor=F472B6" /><img alt="Sponsor Niwcast" src="https://shieldcn.dev/badge/SPONSOR-RMOURA98.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=lu:Heart&amp;valueColor=DB2777" /></picture></a>
  <br>
  <picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/WINDOWS-11.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:AppWindow" /><img alt="Windows 11" src="https://shieldcn.dev/badge/WINDOWS-11.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=lu:AppWindow" /></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/TAURI-2.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=tauri&amp;valueColor=FBBF24" /><img alt="Tauri 2" src="https://shieldcn.dev/badge/TAURI-2.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=tauri&amp;valueColor=B45309" /></picture>
  <picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/RUST-2021.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=rust&amp;valueColor=FB923C" /><img alt="Rust, 2021 edition" src="https://shieldcn.dev/badge/RUST-2021.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=rust&amp;valueColor=EA580C" /></picture>
  <a href="LICENSE"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/LICENSE-AGPL--3.0.svg?variant=ghost&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Scale" /><img alt="License: AGPL-3.0" src="https://shieldcn.dev/badge/LICENSE-AGPL--3.0.svg?variant=ghost&amp;font=geist-mono&amp;mode=light&amp;logo=lu:Scale" /></picture></a>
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

**The download is coming with the first release.** It will be one setup file for Windows 11: open it and you're done, no
admin rights needed. Installing with winget comes after that.

Right now, the `main` branch only has the panel, its hotkey and its menu. The other features are in
[open pull requests](https://github.com/RMoura98/niwcast/pulls) and land here once they are tested.

The first release opens with **Alt+Space**, or **Alt+Shift+Space** while another app such as Raycast uses that.

<details>
<summary><b>Build it yourself</b></summary>

On Windows 11, with [Rust](https://rustup.rs) (MSVC) and the Visual Studio C++ Build Tools:

```powershell
git clone https://github.com/RMoura98/niwcast
cd niwcast
powershell -ExecutionPolicy Bypass -File run.ps1
```

This builds Niwcast and starts it. Today's `main` opens with **Alt+Shift+Space**. More in the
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
  <a href="https://github.com/sponsors/RMoura98"><picture><source media="(prefers-color-scheme: dark)" srcset="https://shieldcn.dev/badge/SUPPORT-NIWCAST.svg?variant=outline&amp;size=lg&amp;font=geist-mono&amp;mode=dark&amp;logo=lu:Heart&amp;logoColor=60A5FA&amp;valueColor=60A5FA" /><img alt="Sponsor Niwcast on GitHub" src="https://shieldcn.dev/badge/SUPPORT-NIWCAST.svg?variant=outline&amp;size=lg&amp;font=geist-mono&amp;mode=light&amp;logo=lu:Heart&amp;logoColor=2563EB&amp;valueColor=2563EB" /></picture></a>
</p>

## License

Niwcast is licensed under the [AGPL-3.0 license](LICENSE), like Tinycast. Parts are Copyright (C) 2026 Abue Ammar.
