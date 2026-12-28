---
title: 67 emulated platforms, set up once
seoTitle: 'Emulator launcher with cheats, 60 FPS patches, HD textures, 67 consoles and offline achievements'
description: 'Manage 67 consoles and 34 emulators with cheats, 60 FPS/widescreen patches, 1-click HD texture packs, offline Xenia/ReXGlue achievements, ScreenScraper and RomM.'
tag: Emulators
summary: 67 consoles with 34 emulators, cheats, 60 FPS and widescreen patches, 1-click HD texture packs, offline Xenia/RPCS3/shadPS4 achievements and console-grouped Emulated tab.
icon: joystick
screen: emulators
flow: emulators-recomp
order: 7
updated: 2026-12-28
related: [recomp, library, bigpicture]
highlights:
  - title: Cheats, 60 FPS and widescreen patches
    body: Filter and toggle 60 FPS, widescreen and game cheats across 6 emulators with RetroAchievements Hardcore badges, 1-click official patch updates and Dolphin Gecko codes.
  - title: 1-click HD texture packs
    body: Search archive.org or import local .zip, .7z or folder packs across 5 emulators with disk space checks, automatic custom-texture activation and clean removal.
  - title: Offline Xbox 360, PS3, PS4 and RA achievements
    body: Track offline achievements in Xenia Canary, Xenia Edge, ReXGlue ports, RPCS3, shadPS4 and RetroAchievements via event-driven save watchers without idle scans.
  - title: Console-grouped Emulated tab and cartridge art
    body: Drag and reorder the Emulated tab, view ROMs grouped by console with vector logos, and swap box covers for physical cartridges and discs.
  - title: 34 managed emulators and ScreenScraper media
    body: Install, update or roll back emulators from Emulators > Catalog, point to portable installs, provide BIOS files inline and fetch ScreenScraper screenshots and videos.
  - title: RomM sync and complete eXo suite
    body: Sync self-hosted RomM libraries with preserved multi-disc filenames or auto-discover eXoDOS, eXoWin3x, eXoWin9x, eXoAppleIIGS, eXoDREAMM, eXoScummVM, eXoIF, eXoDemoscene and RLP.
---

## One visual grid for 67 platforms and console-grouped Library

The **Emulators** screen brings 67 consoles and retro computers, 34 curated engines, RetroArch cores and RetroAchievements together in one visual grid with vector platform logos. In the desktop Library, the **Emulated** tab can be dragged and reordered like any other tab, groups games by console by default with high-contrast monochrome console logos and game counts, simplifies ROM folder import, and lets you switch Grid covers to physical **Cartridge & disc art** on a transparent stage.

Open **Emulators › Catalog** to install, update or roll back standalone builds from GitHub, GitLab, Codeberg and Flathub, or point Irori to a portable emulator folder you already have on disk. When a game needs both an emulator and a BIOS file, you can provide your BIOS right in the same window.

## Cheats, 60 FPS and widescreen patches

Open **Cheats & patches** from a game's settings on desktop or its options in Big Screen to browse and toggle patches without hunting through ini files:

- Supports **PCSX2**, **RPCS3**, **Dolphin**, **DuckStation**, **PPSSPP** and **RetroArch**.
- Filter quickly by **60 FPS** or **Widescreen** patches and switch individual entries on or off per game.
- **RetroAchievements Hardcore badges** warn you clearly which cheats or patches would disable Hardcore mode before you enable them.
- Update official **PCSX2** and **RPCS3** patch databases in one click, and add your own **Gecko codes** for Dolphin on desktop.

## 1-click HD texture packs

Open **HD texture packs** on desktop or in Big Screen to search **archive.org** for packs matching your game, click **Download & install**, or import your own `.zip`, `.7z` or extracted texture folder:

- Supports **PCSX2**, **PPSSPP**, **Dolphin**, **DuckStation** and **Azahar**.
- Irori verifies available disk space before extracting, configures the emulator's custom-texture loading automatically, and removes packs cleanly from the same screen whenever you want the original look back.

## Offline achievements and trophies without idle scans

Irori tracks local achievements and trophies across **Xenia Canary**, **Xenia Edge**, supported **ReXGlue** PC ports, **RPCS3** (PS3) and **shadPS4** (PS4), alongside **RetroAchievements** across expanded ROM and disc formats (including pure-Rust CHD v5 hashing). Local emulator achievement tracking watches save and config paths on demand instead of polling in the background, releasing lost configs safely after bounded retries and recovering cleanly from partially written first saves.

## 34 managed engines, BIOS folders and ScreenScraper

Irori never downloads or distributes copyrighted BIOS files or ROMs. Managed standalone downloads cover **RetroArch** (with searchable core manager), **DuckStation**, **PCSX2**, **PPSSPP**, **RPCS3**, **Lichii** (Switch and Switch 2), **Xenia Canary** and **Xenia Edge**, **Ymir** (Saturn), **BigPEmu** (Jaguar), **ares**, **RMG**, **SameBoy**, **openMSX**, **Flycast**, **DOSBox Staging**, **DOSBox-X**, **86Box**, **GSplus**, **DREAMM**, **melonDS**, **mGBA**, **Azahar**, **Gopher64**, **Vita3K**, **Gargoyle** and **UZDoom**, plus user-scope Flathub installs for **Dolphin**, **ScummVM** and **GZDoom**.

The scrollable **BIOS folders** dialog auto-detects existing setups from **EmuDeck**, **RetroDECK**, **ES-DE**, **RetroArch**, **PCSX2**, **DuckStation** and **Flycast**, hash-verifies dropped BIOS files and exposes shared BIOS directories cleanly to Flatpak sandboxes.

Sign in to **ScreenScraper** in Settings to fetch screenshots and preview videos for your ROMs alongside keyless **Libretro Thumbnails**, local **LaunchBox** indexes, **SteamGridDB** and inline **Web images**.

## ROM scanning, ES-DE folders, RomM and eXo collections

Point Irori at watched ROM folders (including EmuDeck, RetroDECK, `Games/ROMs`, Redump/No-Intro hierarchies and **ES-DE** folder names) or connect a self-hosted **RomM** server from Stores Hub (preserving folder filenames and preventing multi-disc overwrites). Pure-Rust `.chd` v5 and `.rvz`/`.wia` header inspection, single-ROM `.zip`/`.7z` scanning without extraction, multi-disc playlist collapsing, standalone **DOOM IWADs** and auto-discovery of the full local **eXo** suite (**eXoDOS**, **eXoWin3x**, **eXoWin9x**, **eXoAppleIIGS**, **eXoDREAMM**, **eXoScummVM**, **eXoIF**, **eXoDemoscene** and **RLP**) all work out of the box.
