---
title: Irori vs OpenBoxGL
seoTitle: 'Irori vs OpenBoxGL: comparing open-source Rust game launchers'
description: 'Irori and OpenBoxGL compared: OpenBoxGL scales local libraries to 50,000 games with a webview UI; Irori renders natively in GPUI with built-in stores and mods.'
rival: OpenBoxGL
summary: Both use Rust and stay local-first; OpenBoxGL focuses on retro catalogs and plugins over a webview, while Irori ships native GPU UI, store downloads and mods.
order: 5
updated: 2026-12-16
related: [launchbox, heroic, lutris]
rows:
  - feature: Systems
    irori: Linux, macOS, Windows
    rival: Linux (AppImage, Flatpak), macOS 11+, Windows 10 and 11
  - feature: Built with
    irori: Rust and GPUI, one native GPU process
    rival: Rust server (openbox-server) with WebKitGTK, WebView2 or WKWebView UI (or browser)
  - feature: Epic Games, GOG and Amazon downloads
    irori: Built-in Rust protocols, installs and updates directly
    rival: Imports installed games via Heroic, Lutris or Windows store clients
  - feature: itch.io
    irori: Yes, enabled by default with playtime sync
    rival: No (manual executable or folder import)
  - feature: Cloud saves and backups
    irori: Epic Games and GOG cloud saves, Ludusavi backups
    rival: Local Save Vault snapshots, Ludusavi/Hoard hooks and optional folder sync
  - feature: Built-in PC Mod Store
    irori: Thunderstore, GameBanana, Nexus Mods and Steam Workshop, FOMOD, profiles and visual config editor
    rival: No (external mod managers)
  - feature: First-launch prep & Windows installer detection
    irori: Prefetch runtimes, PE redist detection, offline Run Installer and auto exe picker
    rival: Launches existing executables, Proton/Wine profiles or Heroic/Lutris installs
  - feature: Wine and Proton manager
    irori: Nine Linux families, Winetricks profiles, Steam linking, rollback, plus macOS Sikarugir, DXMT, GPTK and CrossOver
    rival: Discovers Proton runtimes and custom Wine prefixes on Linux
  - feature: Emulators and metadata
    irori: 67 platforms (including Xbox 360, Switch 2, Amiga, C64 and full eXo suite), 34 emulators, RomM, CHD v5/RVZ and BIOS folders
    rival: 44 YAML emulator definitions, Flathub installs, LaunchBox DB, ScreenScraper and RetroAchievements
  - feature: Built-in MangoHud editor
    irori: Split Studio live preview, presets, frame pacing and one-click Linux install
    rival: Toggle on/off on Linux (MANGOHUD=1); uses external config
  - feature: OptiScaler, ReShade, Frame Gen and Hex Patcher
    irori: Dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, 1-click RenoDX and Hex Patcher
    rival: No
  - feature: PC Recompilations (Recomp)
    irori: 2,200+ RecompLauncher ports with SHA-256 GitHub installs
    rival: No
  - feature: Deals and Free to claim
    irori: Official IsThereAnyDeal stores across 12 regions, Free to claim, Wishlist, Bundles, price history and ProtonDB
    rival: Opt-in Deal Radar watchlist for Steam prices only
  - feature: Built-in News and RSS reader
    irori: Patch notes, pure-Rust RSS Reader Mode, weekly Releases calendar and inline YouTube
    rival: No
  - feature: Direct HTTPS and BitTorrent downloads
    irori: HTTP/HTTPS, .torrent, magnet (zero seeding) and optional Cloud Debrid with auto-extract
    rival: No
  - feature: Controller interface
    irori: Big Picture console shell + Perf Studio + Guide button launch, standalone Wayland session, Controller Studio and 60 Hz tester
    rival: Big Box mode (Stage, Hybrid, CoverFlow, Game Night) and Steam Game Mode
  - feature: Extensibility and API
    irori: Bundled and custom Big Picture themes, CLI and irori:// links
    rival: 417-route local REST API, Plugin API v2, custom CSS themes and LaunchBox XML import
  - feature: License
    irori: GPL-3.0
    rival: AGPL-3.0
---

[OpenBoxGL](https://github.com/vindeckyy/OpenBoxGL) (OpenBox Game Launcher) is an independent, local-first open-source launcher aiming for LaunchBox feature parity across Linux, Windows and macOS. Starting with OpenBox 3.0, it runs a standalone compiled Rust backend (`openbox-server`) paired with thin platform webview shells (WebKitGTK on Linux, WebView2 on Windows, WKWebView on macOS) or a browser tab over `127.0.0.1`.

## Where they are the same

Both Irori and OpenBoxGL are free, open-source, cross-platform Rust projects with zero telemetry and no mandatory cloud account. Both run on Linux, macOS and Windows, organize Steam, Heroic, Lutris and emulated libraries in one place, offer Flathub-aware Linux emulator installs, ship a fullscreen controller mode for Steam Deck and TVs, and track play history locally.

## Where Irori differs

- Irori draws its entire interface natively on your GPU with GPUI in Rust with no embedded webview in the main window (WebKitGTK is kept strictly in a separate Linux sign-in helper). OpenBoxGL renders a web UI inside WebKitGTK, WebView2 or WKWebView over a local HTTP server.
- Irori downloads, updates and repairs Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io games directly in Rust and syncs Epic and GOG cloud saves. OpenBoxGL acts as a unified catalog over launchers you already have installed (such as Heroic, Lutris and Steam) rather than replacing store download protocols.
- Irori ships a full Wine and Proton runtime manager across nine Linux families plus macOS Game Porting Toolkit and CrossOver, along with **Prepare for first launch** (PE redistributable detection) and offline **Run Installer** executable detection. OpenBoxGL discovers existing Proton and Wine prefixes on Linux without managing or downloading runtime builds.
- Irori includes a built-in PC Mod Store (**Stores › Mods**) for Thunderstore, GameBanana and Nexus Mods, a Split Studio MangoHud config editor, dedicated OptiScaler and Frame gen tabs, 2,200+ PC recompilations, official IsThereAnyDeal Deals, a News and RSS reader and direct HTTPS/BitTorrent/Cloud Debrid downloads.
- Irori ships 19 live-switchable languages compared to OpenBoxGL’s 5 locales.

## Where OpenBoxGL is ahead

- OpenBoxGL is engineered and benchmarked for massive local catalogs up to 50,000 games stored in a human-readable `library.json` (with an automatic SQLite FTS5 read projection past 5,000 games) and imports LaunchBox XML exports directly.
- OpenBoxGL focuses deeply on retro preservation and metadata: 44 YAML emulator definitions, LaunchBox Games Database, ScreenScraper, IGDB, SteamGridDB and EmuMovies scraping, 3D box/jewel-case models, RetroAchievements with Achievement Trail analytics, BIOS SHA1 drift checks and arcade MAME/FinalBurn full-set imports.
- OpenBoxGL exposes a 417-route local REST API, Plugin API v2 (sandboxed on Linux), custom CSS themes, signed webhooks, Save Vault snapshots and Game Night party mode.

## Which to choose

If you want a LaunchBox-style open-source catalog for tens of thousands of ROMs, LaunchBox XML migration, RetroAchievements, ScreenScraper media or a local REST API and plugin ecosystem over your existing launchers, OpenBoxGL is a strong fit. If you want one GPU-rendered native app that directly installs Epic, GOG, Amazon and itch.io games, syncs store cloud saves, manages Wine/Proton builds, installs PC mods and tunes MangoHud or OptiScaler without juggling extra launchers, choose Irori.
