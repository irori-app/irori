---
title: 67 emulated platforms, set up once
seoTitle: 'Emulator launcher for 67 consoles with 34 emulators, Xenia, Ymir, CHD v5 and eXo'
description: 'Set up 67 consoles and 34 emulators with 1-click updates and rollback, RPCS3/shadPS4 trophies, CHD v5/RVZ scanning, ES-DE folders, RomM sync, BIOS and eXo packs.'
tag: Emulators
summary: Visual 67-console grid with 34 emulators, 1-click updates with rollback, RPCS3/shadPS4 trophies, CHD v5/RVZ scanning, RomM sync and eXo packs.
icon: joystick
screen: emulators
flow: emulators-recomp
order: 7
updated: 2026-12-16
related: [recomp, library, bigpicture]
highlights:
  - title: Unified 67-console grid
    body: Browse all 67 consoles and retro computers with vector platform logos, manufacturer filters and recommended engine badges with rationales.
  - title: 34 emulators with 1-click updates and rollback
    body: Download and update standalone builds from GitHub, GitLab, Codeberg and Flathub with rollback, or point Irori at emulators you already installed.
  - title: RPCS3, shadPS4 and RetroAchievements
    body: Track native PS3 (RPCS3) and PS4 (shadPS4) trophies alongside expanded RetroAchievements hashing across more disc and ROM formats.
  - title: Retro artwork and metadata sources
    body: Fetch keyless Libretro Thumbnails box art and screenshots, local LaunchBox artwork, SteamGridDB release years and inline Web images fallback.
  - title: Scrollable per-console BIOS folders
    body: Auto-detect EmuDeck, RetroDECK, ES-DE, RetroArch, PCSX2 and DuckStation BIOS directories with per-engine BIOS layouts and Flatpak paths.
  - title: RomM sync and complete eXo suite
    body: Sync self-hosted RomM libraries on demand or auto-discover eXoDOS, eXoWin3x, eXoWin9x, eXoAppleIIGS, eXoDREAMM, eXoScummVM, eXoIF, eXoDemoscene and RLP.
---

## One visual grid for 67 platforms

The revamped **Emulators** screen brings 67 consoles and retro computers, 34 curated engines, RetroArch cores and RetroAchievements together in one visual grid with bundled vector platform logos. Coverage spans modern and classic consoles and home computers including Nintendo Switch 1 & 2, Xbox 360, PlayStation 1 through 5, Sega Saturn and NAOMI / Atomiswave, PC Engine / SuperGrafx / PC-FX, 3DO, Philips CD-i, Neo Geo CD, Atari 2600/5200/7800/800/ST/Lynx/Jaguar, ZX Spectrum, Amstrad CPC, Sharp X68000, Commodore Amiga and C64, MSX, Vectrex, Intellivision, Odyssey 2, ColecoVision, Virtual Boy, WonderSwan, Neo Geo Pocket, Pokémon mini, DOS, Win3x/Win9x, Apple IIGS, DREAMM and Interactive Fiction.

Filter by manufacturer, search across consoles and engines, group by **Your platforms** and **All platforms**, and spot missing emulators or BIOS files right from the attention strip. Click any console card to open its launcher dialog backed by a curated catalog displaying **Recommended** badges with one-line rationales and clear **Closed-source** tags where applicable (such as BigPEmu).

## 34 managed engines, 1-click updates and Flathub installs

Irori downloads and updates official releases directly from GitHub, GitLab, Codeberg and Flathub, keeps previous versions for one-click rollback so pinned games never break on an update, and also lets you point any console to an emulator binary you already installed on disk:

- Managed standalone downloads include **RetroArch** (with a searchable core manager plus `fbneo`, `mame` and `mednafen_pce`), **DuckStation**, **PCSX2**, **PPSSPP**, **RPCS3** (Windows, macOS and Linux), **Lichii** (Nintendo Switch and Switch 2), **Xenia Canary** and **Xenia Edge** (Xbox 360), **Ymir** (Sega Saturn), **BigPEmu** (Atari Jaguar), **ares**, **RMG**, **SameBoy**, **openMSX**, **Flycast** (Dreamcast, NAOMI and Atomiswave), **DOSBox Staging**, **DOSBox-X**, **86Box**, **GSplus**, **DREAMM**, **melonDS**, **mGBA**, **Azahar**, **Gopher64**, **Vita3K**, **Gargoyle** and **UZDoom**.
- On Linux with Flathub configured, one-click user-scope Flatpak installs and uninstalls cover supported engines such as **Dolphin**, **ScummVM** and **GZDoom**, clearly badged **Flathub** on each card.
- Experimental engines (**Cemu**, **RPCS3**, **xemu**, **shadPS4**, **AnyPS5**, **Lichii**, **Xenia**) are clearly labelled and never replace a stable default automatically.

## BIOS folders, detected and verified locally

Irori never downloads or distributes copyrighted BIOS files or ROMs. The scrollable **BIOS folders** dialog supports per-console BIOS directories, per-engine BIOS layouts and an optional shared BIOS folder (exposed cleanly to Flatpak sandboxes), auto-detecting existing setups from **EmuDeck**, **RetroDECK**, **ES-DE**, **RetroArch**, **PCSX2**, **DuckStation** and **Flycast** across local and mounted drives.

Drop individual BIOS files straight onto the dialog or a console card to import them, hash-verify plausible BIOS images (including PS2 `.rom0` and ROMDIR images), and link them under the names and subdirectories each emulator expects before launch. If a game needs a BIOS and an emulator, missing-BIOS setup chains straight into emulator installation so you only walk through setup once.

## Trophies and RetroAchievements

Irori reads local **RPCS3** (PS3) and **shadPS4** (PS4) trophy progress right into your desktop Achievements view alongside **RetroAchievements** across expanded ROM and disc image formats (including pure-Rust CHD v5 hashing).

## ROM scanning, ES-DE folders, CHD v5 / RVZ and retro metadata

Point Irori at watched ROM folders (including EmuDeck, RetroDECK, `Games/ROMs`, Redump/No-Intro hierarchies and **ES-DE** folder names such as `pcenginecd`, `megadrivejp`, `mark3`, `multivision` and `cps`), add a single console game through **+ Add game › Emulator** with 67-system search, or connect a self-hosted **RomM** server from Stores Hub to download and play ROMs through Irori’s download queue.

Irori inspects `.chd` discs natively with a pure-Rust CHD v5 reader (powering both disc detection and RetroAchievements CHD hashing), detects `.rvz`/`.wia` GameCube and Wii headers, Genesis `.bin` headers and single-ROM `.zip`/`.7z` central directories without extracting, collapses multi-disk playlist folders into a single game entry, and shows auto-resolved systems, unrecognized-file reasons and per-folder system override selectors right inside Emulators setup. PS3 and PS4 ES-DE folders (`Disgaea 3 (USA).ps3`) use their folder name, other PS3/PS4 folders read `PARAM.SFO`, PS5 reads `param.json`, and arcade sets map cleanly to their full titles from LaunchBox and MAME 2003-Plus machine lists.

When adding or editing emulated games, **Download metadata** searches keyless **Libretro Thumbnails** by system, your local **LaunchBox** index, **SteamGridDB** (with release years) and an inline **Web images** fallback directly inside the dialog.

## Classic DOOM IWADs and complete local eXo collections

Irori recognizes standalone **DOOM IWADs** (DOOM, DOOM II, Heretic, Hexen and Freedoom) while keeping them separate from `PWAD` mods and Nintendo Wii `.wad` channels, ready to launch through UZDoom or GZDoom.

Point Irori at a single local eXo parent directory (or individual packs) and it auto-discovers every eXo preservation collection already on your computer: **eXoDOS**, **eXoWin3x**, **eXoWin9x**, **eXoAppleIIGS**, **eXoDREAMM**, **eXoScummVM**, **eXoIF**, **eXoDemoscene** and the **Retro Learning Pack (RLP)**, complete with dedicated **eXo collections** filters, smart rules and `exo:` / `-exo:` search operators. Irori reads LaunchBox XML metadata and local artwork, unpacks archived `.zip` games cleanly without modifying your archive, translates `dosbox.conf` into Irori’s cache, and lets you opt into eXo’s own launch script per game from **Play with…**. Removing any emulated game or eXo title hides it from the library without ever deleting your files on disk.
