---
title: 52 emulated platforms, set up once
seoTitle: 'Emulator launcher for 52 consoles with RetroArch, Lichii, CHD v5, BIOS and eXo'
description: 'Set up 52 consoles from one visual grid with vector logos, curated 1-click emulators, pure-Rust CHD v5/RVZ scanning, per-folder overrides, BIOS and eXo packs.'
tag: Emulators
summary: Visual 52-console grid with curated 1-click emulators, Lichii Switch 1 & 2, CHD v5/RVZ scanning, BIOS folders and eXo packs.
icon: joystick
screen: emulators
order: 7
updated: 2026-12-09
related: [recomp, library, bigpicture]
highlights:
  - title: Unified 52-console grid
    body: Browse all 52 consoles and retro computers with vector platform logos, manufacturer filters and a curated 1-click launcher picker.
  - title: Redump, No-Intro, CHD v5 and RVZ
    body: Normalize Redump/No-Intro folders, inspect .chd (pure-Rust CHD v5 + RetroAchievements hashing), .rvz/.wia, Genesis .bin and .zip/.7z without extracting.
  - title: Per-folder overrides and diagnostics
    body: See auto-resolved systems and unrecognized-file reasons per folder or subfolder and set manual system overrides directly in Emulators setup.
  - title: Curated 1-click builds and Flathub
    body: Download managed standalone builds (including Lichii for Switch 1 & 2 and cross-OS RPCS3), RetroArch cores or Linux Flathub emulators.
  - title: Scrollable per-console BIOS folders
    body: Auto-detect EmuDeck, RetroDECK, ES-DE, RetroArch, PCSX2 and DuckStation BIOS directories and link subdirectory BIOS files automatically.
  - title: Complete local eXo preservation suite
    body: Auto-discover eXoDOS, eXoWin3x, eXoWin9x, eXoAppleIIGS, eXoDREAMM, eXoScummVM, eXoIF, eXoDemoscene and RLP from one parent folder.
---

## One visual grid for 52 platforms

The **Emulators** screen brings consoles, standalone engines, RetroArch cores and RetroAchievements together in one visual grid with 52 bundled vector platform logos (including Nintendo Switch 2, Sega Saturn, PC Engine CD / TurboGrafx-CD, 3DO, Philips CD-i, Neo Geo CD, Sega 32X, SG-1000, Atari 2600/7800/Lynx/Jaguar, Virtual Boy, WonderSwan, Neo Geo Pocket, MSX, ColecoVision, Win9x, Apple IIGS, DREAMM and Interactive Fiction). Filter by manufacturer, search across consoles and engines, group by **Your platforms** and **All platforms**, and spot missing emulators or BIOS files right from the attention strip.

Click any console card to open its focused launcher dialog backed by a curated 1-click catalog (1 to 2 verified engines per system): install or update compatible standalone emulators and RetroArch cores, switch the default engine for that system, check BIOS status, launch the emulator directly or point it at your ROM folders. **Update all**, **Cores** and **Achievements** stay one click away in the compact top bar.

## Managed builds and Linux Flathub installs

Irori downloads official releases directly from each project’s servers and keeps versions side by side so pinned games never break on an update:

- Managed standalone downloads include **RetroArch** (with a searchable core manager plus `fbneo` and `mame` Arcade cores), **DuckStation**, **PCSX2**, **PPSSPP**, **RPCS3** (Windows, macOS and Linux GitHub releases), **Lichii** (Nintendo Switch and Switch 2), **DOSBox Staging**, **DOSBox-X**, **86Box**, **GSplus**, **DREAMM**, **Flycast**, **melonDS**, **mGBA**, **Azahar**, **Gopher64**, **Vita3K** and **UZDoom**.
- On Linux with Flathub configured, one-click user-scope Flatpak installs and uninstalls cover supported engines such as **Dolphin**, **ScummVM** and **GZDoom**, clearly badged **Flathub** on each card.
- Experimental engines (**Cemu**, **RPCS3**, **xemu**, **shadPS4**, **AnyPS5**, **Lichii**) are clearly labelled and never replace a stable default automatically.

## BIOS folders, detected and verified locally

Irori never downloads or distributes copyrighted BIOS files or ROMs. Instead, the scrollable **BIOS folders** dialog supports both per-console BIOS directories and an optional shared BIOS folder (exposed cleanly to Flatpak sandboxes), auto-detecting existing setups from **EmuDeck**, **RetroDECK**, **ES-DE**, **RetroArch**, **PCSX2**, **DuckStation** and **Flycast** across local and mounted drives.

Drop individual BIOS files straight onto the dialog or a console card to import them, hash-verify only plausible BIOS images, and link them under the names each emulator expects before launch. If a game needs a BIOS and an emulator, missing-BIOS setup chains straight into emulator installation so you only walk through setup once.

## ROM scanning, CHD v5 / RVZ detection, overrides and box art

Point Irori at watched ROM folders (including EmuDeck, RetroDECK, `Games/ROMs` and Redump/No-Intro hierarchies like `<Maker> <System>/<Region>/<Game>`), add a single console game through **+ Add game › Emulator** with 52-system search, or run **Scan folder** to discover both PC games and console ROMs with clickable cover previews.

Irori inspects `.chd` discs natively with a pure-Rust CHD v5 reader (powering both disc detection and RetroAchievements CHD hashing), detects `.rvz`/`.wia` GameCube and Wii headers, Genesis `.bin` headers and single-ROM `.zip`/`.7z` central directories without extracting, links subdirectory BIOS files (`same_cdi/bios`, `neocd`), and shows auto-resolved systems, unrecognized-file counts/reasons and per-folder system override selectors right inside Emulators setup. Irori also names PS3 and PS4 games from ES-DE style folders (`Disgaea 3 (USA).ps3`) by the folder name, reads the titles of other PS3 and PS4 folders from `PARAM.SFO` and PS5 titles from `param.json`, and surfaces everything in a contextual **Emulated** Library tab with inline console chips and opt-in regional LaunchBox box art framed with ambient-backdrop `Contain` scaling. Box art also names arcade sets after their game (`3countb` becomes "3 Count Bout"), from LaunchBox's MAME list and, for older sets such as `3wonderu`, the MAME 2003-Plus machine list.

## Classic DOOM IWADs and complete local eXo collections

Irori recognizes standalone **DOOM IWADs** (DOOM, DOOM II, Heretic, Hexen and Freedoom) while keeping them separate from `PWAD` mods and Nintendo Wii `.wad` channels, ready to launch through UZDoom or GZDoom.

Point Irori at a single local eXo parent directory (or individual packs) and it auto-discovers every eXo preservation collection already on your computer: **eXoDOS**, **eXoWin3x**, **eXoWin9x**, **eXoAppleIIGS**, **eXoDREAMM**, **eXoScummVM**, **eXoIF**, **eXoDemoscene** and the **Retro Learning Pack (RLP)**. Irori reads LaunchBox XML metadata and local artwork, unpacks archived `.zip` games cleanly without modifying your archive, translates `dosbox.conf` into Irori’s cache, and lets you opt into eXo’s own launch script per game from **Play with…**. Removing any emulated game or eXo title hides it from the library without ever deleting your files on disk.
