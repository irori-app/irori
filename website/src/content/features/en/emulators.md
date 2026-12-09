---
title: 31 emulated platforms, set up once
seoTitle: 'Emulator launcher for 31 consoles with RetroArch, PCSX2, Dolphin, BIOS and eXo'
description: 'Set up 31 consoles from one visual grid with vector logos, managed and Linux Flathub emulators, per-console BIOS folders, ROM scanning, DOOM and eXo.'
tag: Emulators
summary: Visual 31-console grid with managed and Flathub emulators, per-console BIOS folders, ROM scanning, DOOM and eXo packs.
icon: joystick
screen: emulators
order: 7
updated: 2026-12-03
related: [recomp, library, bigpicture]
highlights:
  - title: Unified 31-console grid
    body: Browse all 31 consoles and retro computers with vector platform logos, manufacturer filters and a per-console launcher picker.
  - title: Managed and Flathub installs
    body: Download standalone builds directly, manage RetroArch cores, or install Dolphin, ScummVM, GZDoom, MAME and Ryujinx from Flathub.
  - title: Per-console BIOS folders
    body: Auto-detect EmuDeck, RetroDECK, ES-DE, RetroArch, PCSX2 and DuckStation BIOS directories or drop single BIOS files directly.
  - title: Unified ROM and box art import
    body: Scan PC games and console ROMs from one modal, filter in the Library Emulated tab and fetch LaunchBox box art without cropping.
  - title: DOOM IWADs and local eXo packs
    body: Detect classic DOOM IWADs for UZDoom/GZDoom and auto-discover eXoDOS, eXoWin3x, eXoScummVM and eXoDemoscene collections.
  - title: RetroAchievements built in
    body: Track emulator achievements alongside your store trophies from the same top bar and game pages.
---

## One visual grid for 31 platforms

The **Emulators** screen brings consoles, standalone engines, RetroArch cores and RetroAchievements together in one visual grid with 31 bundled vector platform logos. Filter by manufacturer, search across consoles and engines, group by **Your platforms** and **All platforms**, and spot missing emulators or BIOS files right from the attention strip.

Click any console card to open its focused launcher dialog: install or update compatible standalone emulators and RetroArch cores, switch the default engine for that system, check BIOS status, launch the emulator directly or point it at your ROM folders. **Update all**, **Cores** and **Achievements** stay one click away in the compact top bar.

## Managed builds and Linux Flathub installs

Irori downloads official releases directly from each project’s servers and keeps versions side by side so pinned games never break on an update:

- Managed standalone downloads include **RetroArch** (with a searchable core manager), **DuckStation**, **PCSX2**, **PPSSPP**, **DOSBox Staging**, **Flycast**, **melonDS**, **mGBA**, **Azahar**, **Gopher64**, **Vita3K** and **UZDoom**.
- On Linux with Flathub configured, one-click user-scope Flatpak installs and uninstalls cover **Dolphin**, **ScummVM**, **GZDoom**, **MAME**, **M64Py**, **DeSmuME** and **Ryujinx**, clearly badged **Flathub** on each card.
- Experimental engines (**Cemu**, **RPCS3**, **xemu**, **shadPS4**, **AnyPS5**) are clearly labelled and never replace a stable default automatically.

## BIOS folders, detected and verified locally

Irori never downloads or distributes copyrighted BIOS files or ROMs. Instead, the **BIOS folders** dialog supports both per-console BIOS directories and an optional shared BIOS folder (exposed cleanly to Flatpak sandboxes), auto-detecting existing setups from **EmuDeck**, **RetroDECK**, **ES-DE**, **RetroArch**, **PCSX2**, **DuckStation** and **Flycast** across local and mounted drives.

Drop individual BIOS files straight onto the dialog or a console card to import them, hash-verify only plausible BIOS images, and link them under the names each emulator expects before launch. If a game needs a BIOS and an emulator, missing-BIOS setup chains straight into emulator installation so you only walk through setup once.

## ROM scanning, Emulated library tab and box art

Point Irori at watched ROM folders (including EmuDeck, RetroDECK and `Games/ROMs`), add a single console game through **+ Add game › Emulator** with 31-system search, or run **Scan folder** to discover both PC games and console ROMs with clickable cover previews.

Irori identifies system, region and revision from filenames (excluding `.tar.*` archives while preserving `.iso.gz` PS2 discs), reads PS3 and PS4 titles from `PARAM.SFO` and PS5 titles from `param.json`, and surfaces everything in a contextual **Emulated** Library tab with inline console chips. Click **Get box art** for opt-in regional LaunchBox covers framed with ambient-backdrop `Contain` scaling so horizontal and square boxes are never cropped inside portrait tiles. Box art also names arcade sets after their game (`3countb` becomes "3 Count Bout"), from LaunchBox's MAME list and, for older sets such as `3wonderu`, the MAME 2003-Plus machine list.

## Classic DOOM IWADs and local eXo collections

Irori recognizes standalone **DOOM IWADs** (DOOM, DOOM II, Heretic, Hexen and Freedoom) while keeping them separate from `PWAD` mods and Nintendo Wii `.wad` channels, ready to launch through UZDoom or GZDoom.

Point Irori at existing **eXoDOS**, **eXoWin3x**, **eXoScummVM** or **eXoDemoscene** folders and it auto-discovers LaunchBox XML metadata and local artwork, unpacks archived `.zip` games cleanly without modifying your archive, translates `dosbox.conf` into Irori’s cache, and lets you opt into eXo’s own launch script per game from **Play with…**. Removing any emulated game or eXo title hides it from the library without ever deleting your files on disk.
