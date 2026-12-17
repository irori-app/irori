---
title: Irori vs Heroic Games Launcher
seoTitle: 'Irori vs Heroic Games Launcher: an honest comparison'
description: 'Irori and Heroic compared: built-in Rust store protocols, Steam, PSN, RomM, itch.io, PC Mod Store, 67 emulated platforms, Prepare for first launch and lower memory.'
rival: Heroic
summary: The same stores without Electron or helper tools, plus Steam, PSN, itch.io, PC Mod Store, emulators and first-launch prep.
order: 1
updated: 2026-12-16
related: [lutris, playnite, openboxgl]
rows:
  - feature: Systems
    irori: Linux, macOS, Windows
    rival: Linux, macOS 14 or newer, Windows
  - feature: Built with
    irori: Rust and GPUI, one native process
    rival: Electron
  - feature: Epic Games, GOG, Amazon Games
    irori: Built-in Rust protocols
    rival: Through legendary, gogdl and nile
  - feature: ZOOM Platform
    irori: Yes, opt-in
    rival: Yes
  - feature: itch.io
    irori: Yes, enabled by default with playtime sync
    rival: No
  - feature: Steam library
    irori: Installed games without a login; full library from the running client or a login
    rival: No
  - feature: Battle.net, EA app, Ubisoft Connect, Rockstar
    irori: Own prefix with auto-detection; Ubisoft lists owned library too
    rival: No
  - feature: Microsoft Store and PC Game Pass
    irori: Installed and played by Irori on Linux; Xbox app games on Windows
    rival: No
  - feature: Several accounts per store
    irori: Epic Games, GOG, Amazon Games, ZOOM, itch.io and Game Jolt with 1-click default star
    rival: No
  - feature: Built-in PC Mod Store
    irori: Thunderstore, GameBanana, Nexus Mods and Steam Workshop, FOMOD, drag-and-drop load order, profiles and visual config editor
    rival: No (external mod managers)
  - feature: First-launch prep & Windows installer detection
    irori: Prefetch runtimes, PE redist detection, offline Run Installer and auto exe picker
    rival: Run Installer First in prefix; select game executable and winetricks manually
  - feature: Cloud saves
    irori: Epic Games and GOG, asks on conflict
    rival: Epic Games and GOG
  - feature: Wine and Proton
    irori: Nine Linux families, Winetricks profiles, Steam linking, rollback, plus macOS Sikarugir, DXMT, GPTK and CrossOver
    rival: Linux builds, plus GPTK, Wine-Crossover and Wine-Staging on macOS
  - feature: Emulators and ROM library
    irori: 67 platforms (including Xbox 360, Switch 2, Amiga, C64 and full eXo suite), 34 emulators with 1-click updates and rollback, RomM, CHD v5/RVZ and BIOS folders
    rival: No
  - feature: Built-in MangoHud editor
    irori: Split Studio live preview, presets, frame pacing and one-click Linux install
    rival: Toggle on/off; uses external config or GOverlay
  - feature: OptiScaler, ReShade, Frame Gen and Hex Patcher
    irori: Dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, 1-click RenoDX and Hex Patcher
    rival: No
  - feature: PC Recompilations (Recomp)
    irori: 2,200+ RecompLauncher ports with SHA-256 GitHub installs and Ready in your library
    rival: No
  - feature: Deals and Free to claim
    irori: Official IsThereAnyDeal stores across 12 regions, Free to claim, Wishlist, Bundles, price history and ProtonDB
    rival: Built-in discounts page
  - feature: Built-in News and RSS reader
    irori: Patch notes, pure-Rust RSS Reader Mode, weekly Releases calendar and inline YouTube
    rival: No
  - feature: Direct HTTPS and BitTorrent downloads
    irori: HTTP/HTTPS, .torrent, magnet (zero seeding) and optional Cloud Debrid with auto-extract
    rival: No
  - feature: Controller interface
    irori: Big Picture console shell + Perf Studio + Guide button launch, standalone Wayland session, Controller Studio and 60 Hz tester
    rival: Controller navigation
  - feature: Languages
    irori: '19'
    rival: About 40
  - feature: Memory, window open, empty profile
    irori: 112.4 MiB (1.6.5 empty), 145.5 MiB on 1,431 real games, 1 process
    rival: About 478 MiB (2.22.4), 7 processes
  - feature: License
    irori: GPL-3.0
    rival: GPL-3.0
---

Heroic Games Launcher is the launcher most Linux players reach for first, and for good reason: it is mature, translated into around 40 languages and widely tested across Linux, macOS and Windows. Irori was built from scratch in Rust to match what Heroic 2.22.4 covers and expand into one unified native launcher without copying Heroic’s code.

## Where they are the same

Both launchers install, update and launch Epic Games, GOG and Amazon Games libraries, sync Epic and GOG cloud saves, run Windows games through Wine or Proton on Linux and through Game Porting Toolkit, Wine-Crossover or Wine-Staging on macOS, support ZOOM Platform, add sideloaded games and run on Linux, macOS and Windows.

Irori also reads Heroic’s settings with Heroic’s own names, which is why [moving from Heroic](/guides/move-from-heroic/) takes one click and supports 15-minute auto-sync for newly installed Epic Games, GOG, Amazon Games, ZOOM Platform and sideloaded Heroic games.

## Where Irori differs

- Irori compiles Rust ports of the required legendary, gogdl and nile protocols straight into the app instead of driving separate command-line helpers.
- Irori runs as one native Rust GPU process with no Electron. On the 1.6.5 baseline, Irori uses `112.4 MiB` empty (`0.00%` idle CPU) and `145.5 MiB` on a real 1,431-game library across 1 process, and 1.6.7 shrinks the stripped Linux release binary further to `85.6 MiB` while cutting startup peak heap by `23.6%`; for comparison, Heroic 2.22.4 used `478.2 MiB` across 7 processes with an empty profile in `docs/BENCHMARKS.md`.
- One library covers Steam (with silent tray launch, collections import, optional Aurelia QR login, Workshop and macOS Windows Steam bottles), itch.io (enabled by default with playtime sync), Game Jolt (opt-in), PlayStation Network (read-only), self-hosted RomM, Battle.net, EA app, Ubisoft Connect (with owned library listing), Rockstar, Microsoft Store and PC Game Pass on Linux, 67 emulated platforms (including Xbox 360, Switch 2 and the full eXo suite) and 2,200+ PC recompilations, grouping multi-store copies using your global store priority order.
- Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io and Game Jolt each support multiple signed-in accounts with 1-click default stars and a compact account switcher beside Play.
- **Stores › Mods** builds Thunderstore, GameBanana and Nexus Mods management (profiles, Play Vanilla, FOMOD installers, visual Config Editor and Big Picture toggles) straight into the launcher, whereas Heroic relies on external mod managers.
- **Prepare for first launch** prefetches runtimes while online and detects bundled Windows redistributables via PE imports, and **Run Installer** automatically detects the installed game executable when a standalone `.exe` or `.msi` setup finishes. Heroic’s **Run Installer First** requires selecting the final game executable and installing winetricks components manually afterward.
- Big Picture console shell (with startup splash, 4-tab Quick Access, Performance Studio, Mod Hub and optional standalone Linux Wayland session) opens automatically in Steam Deck Game Mode and pairs with Controller Studio and the live 60 Hz hardware tester.

## Where Heroic is ahead

- Heroic is translated into roughly 40 languages compared to Irori’s 19.
- Heroic has years of releases, a mature Flathub listing and a large user base; Irori’s first release shipped in October 2026.

## Which to choose

If you rely on a language Irori does not ship yet or prefer Heroic’s long-established Flathub package, Heroic remains a solid choice. If you want Steam, itch.io, a built-in PC Mod Store, emulators, multiple accounts per store, automated Windows installer prep or a lighter native launcher, try Irori: it imports your Heroic setup without modifying Heroic.
