---
title: Irori vs LaunchBox
seoTitle: 'Irori vs LaunchBox and LaunchBox for Linux: an honest comparison'
description: 'Irori and LaunchBox compared: LaunchBox leads in retro database and 3D art with a paid Linux release planned for 2027; Irori is GPL-3.0 today across every OS.'
rival: LaunchBox
summary: LaunchBox pairs a massive retro database with a paid 2027 Linux release; Irori is free and open source today with native stores and mods.
order: 4
updated: 2026-12-16
related: [openboxgl, playnite, lutris]
rows:
  - feature: Systems
    irori: Linux, macOS, Windows
    rival: Windows, Android; native Linux closed beta planned Jan 2027, 1.0 Q2 2027 (no macOS)
  - feature: Built with
    irori: Rust and GPUI, native
    rival: C# and .NET on Windows; native Linux app announced for 2027
  - feature: Epic Games, GOG and Amazon downloads
    irori: Built-in Rust protocols, no store client needed
    rival: Imports storefronts and launches through store clients (Linux storefront support planned)
  - feature: itch.io
    irori: Yes, enabled by default with playtime sync
    rival: No (manual executable or folder import)
  - feature: Cloud saves
    irori: Epic Games and GOG, asks on conflict
    rival: Left to store clients on Windows; cross-machine save sync on Linux roadmap
  - feature: Built-in PC Mod Store
    irori: Thunderstore, GameBanana, Nexus Mods and Steam Workshop, FOMOD, profiles and visual config editor
    rival: No (external mod managers)
  - feature: First-launch prep & Windows installer detection
    irori: Prefetch runtimes, PE redist detection, offline Run Installer and auto exe picker
    rival: Windows only today; automated Proton and prefix setup announced for Linux
  - feature: Wine and Proton manager
    irori: Nine Linux families, Winetricks profiles, Steam linking, rollback, plus macOS Sikarugir, DXMT, GPTK and CrossOver
    rival: Automated Proton selection and prefix setup announced for Linux 2027
  - feature: Emulators and retro database
    irori: 67 platforms (including Xbox 360, Switch 2, Amiga, C64 and full eXo suite), 34 emulators, RomM, CHD v5/RVZ and BIOS folders
    rival: 150+ platforms, automatic emulator downloads and 180,000+ title LaunchBox Games DB
  - feature: Built-in MangoHud editor
    irori: Split Studio live preview, presets, frame pacing and one-click Linux install
    rival: No
  - feature: OptiScaler, ReShade, Frame Gen and Hex Patcher
    irori: Dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, 1-click RenoDX and Hex Patcher
    rival: No
  - feature: PC Recompilations (Recomp)
    irori: 2,200+ RecompLauncher ports with SHA-256 GitHub installs
    rival: No
  - feature: Deals, News and RSS reader
    irori: Built in (IsThereAnyDeal official stores, Free to claim, Wishlist, Bundles, patch notes, RSS and inline YouTube)
    rival: No
  - feature: Direct HTTPS and BitTorrent downloads
    irori: HTTP/HTTPS, .torrent, magnet (zero seeding) and optional Cloud Debrid with auto-extract
    rival: No
  - feature: Controller interface
    irori: Free Big Picture console shell + Perf Studio + Guide button launch, standalone Wayland session, Controller Studio and 60 Hz tester
    rival: Big Box on Windows (paid Premium); Controller Mode on Linux (separate paid license)
  - feature: Themes and arcade hardware
    irori: Bundled themes and customizable Big Picture themes
    rival: Deep Big Box theme catalog, 3D boxes; arcade cabinets, light guns and marquees
  - feature: License and cost
    irori: Free and open source (GPL-3.0) across Linux, macOS and Windows
    rival: Proprietary (free Windows desktop tier; paid Premium and separate Linux license)
---

LaunchBox is one of the best-known retro and multi-platform frontends on Windows, backed by the community-maintained LaunchBox Games Database and its Big Box interface for TVs and arcade cabinets. Unbroken Software has also announced a native [LaunchBox for Linux](https://www.launchbox-app.com/linux) build targeting desktops and Steam Deck, with closed beta access scheduled for January 2027 and a 1.0 release planned for Q2 2027.

## Different models

LaunchBox is a proprietary product with a freemium model on Windows (free desktop organizer, paid Premium for Big Box, custom fields and themes) and a separate paid license for LaunchBox for Linux (existing Windows Premium licenses do not carry over). Irori is free software under the GPL-3.0 license across Linux, macOS and Windows, with every feature including Big Picture mode included by default.

## Where Irori differs

- Irori ships natively on Linux, macOS and Windows today, whereas LaunchBox has no macOS version and its native Linux release is scheduled for 2027.
- Irori implements Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io downloads directly in Rust and syncs Epic and GOG cloud saves without running each store’s client. LaunchBox imports storefront libraries and relies on store clients on Windows, with Linux storefront and Proton integration planned for its upcoming Linux build.
- Irori includes a built-in PC Mod Store (**Stores › Mods**) for Thunderstore, GameBanana and Nexus Mods with profiles, FOMOD installers and a visual Config Editor, while LaunchBox leaves PC modding to external tools.
- Irori includes **Prepare for first launch** (PE redistributable detection and offline **Run Installer** with automatic executable detection), a Split Studio MangoHud editor, dedicated OptiScaler and Frame gen tabs, 2,200+ PC recompilations, official IsThereAnyDeal Deals, a News and RSS reader and direct HTTPS/BitTorrent/Cloud Debrid downloads.
- Irori’s Big Picture console shell (with Performance Studio, Mod Hub, Guide button launch and optional standalone Linux Wayland session), Controller Studio and 60 Hz hardware tester are included at no cost across every operating system.

## Where LaunchBox is ahead

- LaunchBox supports 150+ platforms and matches artwork, videos, manuals and metadata against the LaunchBox Games Database of 180,000+ titles, far beyond Irori’s 67 emulated platforms.
- LaunchBox’s Windows and Big Box ecosystem has years of community themes, spinning 3D box art, EmuMovies integration, arcade marquee support and dedicated cabinet hardware features (with light guns, spinners, trackballs and MAME software lists on the Linux beta roadmap too).
- LaunchBox ships a dedicated Android app and focuses heavily on very large retro collections (50,000+ games) with multi-disc, archive and DOS folder handling.

## Which to choose

If your priority is a massive retro and arcade collection, 3D box art, Big Box cabinet themes or the LaunchBox Games Database on Windows (or you are waiting for LaunchBox for Linux in 2027 and do not mind a separate proprietary license), LaunchBox is built specifically for that job. If you want a free, open-source native launcher available right now on Linux, macOS and Windows with direct Epic, GOG, Amazon and itch.io downloads, cloud saves, a PC Mod Store, Wine/Proton management and Big Picture without paywalls, choose Irori.
