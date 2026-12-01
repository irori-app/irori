---
title: Emulators, set up once
seoTitle: 'Emulator launcher with RetroArch, DuckStation, PCSX2, Dolphin and eXo'
description: 'Point Irori at your ROMs, DOOM IWADs or eXo collections. It installs RetroArch, standalone emulators and Linux Flathub builds and checks your BIOS.'
tag: Emulators
summary: RetroArch cores, managed standalone builds, Linux Flathub installs, DOOM IWADs and eXo collections in one library.
icon: joystick
screen: emulators
order: 5
updated: 2026-12-01
related: [recomp, library, bigpicture]
highlights:
  - title: Capsule Emulators hub
    body: Manage Emulators, Systems and RetroAchievements from one clean screen with a dedicated RetroArch core manager.
  - title: Managed and Flathub installs
    body: Download standalone projects directly, or install Dolphin, ScummVM, GZDoom, MAME, M64Py, DeSmuME and Ryujinx from Flathub on Linux.
  - title: Thirteen RetroArch cores
    body: Browse and manage cores from the RetroArch banner, or let Irori fetch a missing core when a game starts.
  - title: DOOM IWADs and eXo packs
    body: Import classic DOOM IWADs via UZDoom or GZDoom and point Irori at local eXoDOS, eXoWin3x, eXoScummVM and eXoDemoscene folders.
  - title: BIOS checked, never downloaded
    body: Irori finds the files a system needs in your folder and tells you what is missing without ever downloading BIOS files.
  - title: Per-system or per-game choice
    body: Pick each system’s default emulator, then override it for one game whenever you want.
---

## Your ROMs, DOOM IWADs and eXo collections

Tell Irori where your ROM folders are. It scans them incrementally, caching what it found by path,
size and modification time, and watches them for new files. Each game gets its system, and its
region and revision from the file name, which drive the system filter, the badges, a generated
cover and Big Picture’s per-system shelves. PlayStation 3 and 4 game folders, usually named by
serial, take their real title from the game’s own `PARAM.SFO`, and PlayStation 5 games from
`param.json`.

Irori also scans classic **DOOM IWADs** (running through UZDoom or GZDoom) and local **eXo** collections (`eXoDOS`, `eXoWin3x`, `eXoScummVM` and `eXoDemoscene`), indexing your existing packs into the same library. Removing a game only hides it from the library: Irori never deletes ROMs or eXo files.

## Emulators Irori can install

Under the **Emulators**, **Systems** and **Achievements** capsule tabs, the RetroArch multi-system banner manages thirteen cores alongside direct one-click installs for **DuckStation**, **PPSSPP**, **Dolphin**, **ScummVM**, **DOSBox Staging**, **PCSX2**, **melonDS**, **mGBA**, **Azahar**, **Gopher64** and **UZDoom**. Experimental options (**Cemu**, **RPCS3**, **xemu**, **shadPS4**, **AnyPS5**) are clearly labelled and never override a stable default.

Irori downloads managed emulators straight from each project’s own servers when you ask, keeping versions side by side so pinned games stay unchanged. On Linux, when Flathub is configured, Irori also supports one-click Flatpak installs for **Dolphin**, **ScummVM**, **GZDoom**, **MAME**, **M64Py**, **DeSmuME** and **Ryujinx**, clearly badged **Flathub** right on the card. On Windows on Arm, emulators without an arm64 build install their x64 build, which Windows runs itself.

## BIOS files, handled carefully

Irori never downloads or links to BIOS files or ROMs. Point it at your own BIOS folder: it hashes
only files that could plausibly be BIOS images, caches the results, and links the right files
under the names each emulator expects before a game starts. When something is missing, the game
doesn’t fail mysteriously; Irori says which file it needs and offers to choose the folder.

## Choosing the emulator

When a game starts, Irori uses the game’s own choice, else the system’s default, else the first
installed recommended emulator. A RetroArch core that isn’t installed yet is installed on the way.
The Emulators page installs, updates and removes versions and cores, and sets each system’s
default.

Systems include NES, SNES, N64, Game Boy, Game Boy Color and Advance, DS, 3DS, GameCube, Wii,
Wii U, PlayStation 1 to 5, PSP, Xbox, Master System, Genesis, Game Gear, Sega CD, PC Engine, DOS,
Windows 3.x, DOOM, ScummVM adventures and arcade games.
