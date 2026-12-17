---
title: Irori vs Lutris
seoTitle: 'Irori vs Lutris: comparing Linux game launchers'
description: 'Irori and Lutris compared: both run Wine games, emulators and lutris.net scripts on Linux; Irori adds macOS, Windows, Mod Store, cloud saves and native stores.'
rival: Lutris
summary: Both run Wine games, emulators and lutris.net scripts; Irori adds macOS, Windows, PC Mod Store and cloud saves.
order: 3
updated: 2026-12-16
related: [heroic, openboxgl, launchbox]
rows:
  - feature: Systems
    irori: Linux, macOS, Windows
    rival: Linux
  - feature: Built with
    irori: Rust and GPUI
    rival: Python and GTK
  - feature: Epic Games
    irori: Built-in Rust protocol, no launcher needed
    rival: Through the Epic Games Launcher in Wine
  - feature: GOG, Amazon, ZOOM, itch.io, Game Jolt
    irori: Built in (itch.io enabled by default; Game Jolt opt-in)
    rival: Built in as services
  - feature: Humble Bundle
    irori: No
    rival: Yes
  - feature: Cloud saves
    irori: Epic Games and GOG
    rival: GOG only
  - feature: Built-in PC Mod Store
    irori: Thunderstore, GameBanana, Nexus Mods and Steam Workshop, FOMOD, profiles and visual config editor
    rival: No (external mod managers in Wine)
  - feature: First-launch prep & Windows installer detection
    irori: Prefetch runtimes, PE redist detection, offline Run Installer and auto exe picker
    rival: Community install scripts or setup .exe with manual executable selection
  - feature: lutris.net install scripts
    irori: Yes, with every step shown and approved first
    rival: Yes
  - feature: Emulators
    irori: 67 platforms (including Xbox 360, Switch 2, Amiga, C64 and full eXo suite), 34 emulators, RomM, CHD v5/RVZ and BIOS folders
    rival: Yes, as runners
  - feature: Built-in MangoHud editor
    irori: Split Studio live preview, presets, frame pacing and one-click Linux install
    rival: Toggle on/off; uses external config or GOverlay
  - feature: OptiScaler, ReShade, Frame Gen and Hex Patcher
    irori: Dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, 1-click RenoDX and Hex Patcher
    rival: No
  - feature: PC Recompilations (Recomp)
    irori: 2,200+ RecompLauncher ports with SHA-256 GitHub installs
    rival: Selected community scripts
  - feature: Deals, News and RSS reader
    irori: Built in (IsThereAnyDeal official stores, Free to claim, Wishlist, Bundles, patch notes, RSS and inline YouTube)
    rival: No
  - feature: Direct HTTPS and BitTorrent downloads
    irori: HTTP/HTTPS, .torrent, magnet (zero seeding) and optional Cloud Debrid with auto-extract
    rival: No
  - feature: Controller interface
    irori: Big Picture console shell + Perf Studio + Guide button launch, standalone Wayland session, Controller Studio and 60 Hz tester
    rival: No
  - feature: License
    irori: GPL-3.0
    rival: GPL-3.0
---

Lutris has been the Swiss army knife of Linux gaming for years, backed by a deep catalog of community install scripts, specialized runners and store services. Irori covers much of the same Linux gaming ground and reads existing Lutris libraries directly without modifying them.

## Where they overlap

Both run Windows games through Wine and Proton on Linux, launch emulated consoles, install GOG games natively and execute `lutris.net` install scripts. Irori’s emulator catalog and Wine Manager cover the same core jobs as Lutris’s runners and pick up Wine builds Lutris already installed.

## Where Irori differs

- Lutris runs on Linux only; Irori runs natively on Linux, macOS and Windows.
- Lutris reaches Epic Games by installing the Epic Games Launcher inside Wine, and syncs cloud saves for GOG only. Irori speaks Epic’s protocol natively in Rust and syncs both Epic Games and GOG cloud saves.
- Before executing a `lutris.net` script, Irori previews every download, every write outside the game folder, every binary and every shell command verbatim for your approval, and refuses scripts containing commands it cannot inspect.
- Irori includes a built-in PC Mod Store (**Stores › Mods**) covering Thunderstore, GameBanana and Nexus Mods with profiles, FOMOD installers and visual config editing, while Lutris relies on running external Windows mod managers inside Wine prefixes.
- **Prepare for first launch** prefetches runtimes and detects bundled Windows redistributables via PE imports, and standalone `.exe`/`.msi` setup runs automatically identify the newly installed game executable afterward instead of requiring you to switch the executable path manually in game options.
- Irori adds a Big Picture console shell (with Performance Studio, Mod Hub, Guide button launch and optional standalone Linux Wayland session), Controller Studio with live 60 Hz hardware diagnostics, MangoHud Studio and dedicated OptiScaler and Frame gen tabs in the same window.

## Where Lutris is ahead

- Lutris connects to Humble Bundle directly as a store service.
- Lutris ships a wider catalog of legacy runners and community install scripts for disc-era and unusual Windows titles.
- Lutris has years of community testing and documentation behind its script ecosystem.

## Which to choose

If you depend on Lutris’s legacy script library, Humble Bundle integration or a specialized runner Irori does not ship, stay with Lutris. If you want native Epic Games downloads and cloud saves without running the Epic client in Wine, a built-in PC Mod Store, automated Windows installer detection, Big Picture or one launcher across Linux, macOS and Windows, try Irori: [it imports your Lutris library](/guides/move-from-lutris/) read-only, leaving Lutris untouched.
