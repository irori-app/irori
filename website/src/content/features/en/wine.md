---
title: Wine, Proton and Game Porting Toolkit, managed for you
seoTitle: 'Wine and Proton manager for Linux, CrossOver and GPTK on macOS'
description: 'Manage GE-Proton, Proton-CachyOS, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek and Wine on Linux, plus GPTK and CrossOver on macOS, with rollback.'
tag: Wine and Proton
summary: Two-view Wine manager with GE-Proton, Proton-CachyOS, UMU-Proton, Steam linking, auto-updates and rollback.
icon: wine
screen: wine
order: 4
updated: 2026-12-01
related: [playing, tools, downloads]
highlights:
  - title: Eight Linux runtime families
    body: Download GE-Proton, Proton-CachyOS, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE and Kron4ek directly.
  - title: Two-view manager
    body: Switch cleanly between Builds and Prefixes, with Folders & options right in the header.
  - title: Share Proton with Steam
    body: Link your Irori-managed Proton builds into Steam’s compatibilitytools.d with one toggle.
  - title: Auto-update with rollback
    body: Keep -latest builds updated daily in place while keeping the previous build ready for one-click rollback.
  - title: macOS, three ways
    body: Game Porting Toolkit, Wine-Crossover and Wine-Staging-macOS, or your CrossOver and Whisky installs.
  - title: Windows programs in a prefix
    body: Open an .exe, .msi, .bat or .reg file with Irori and pick which game’s prefix runs it.
---

## The right runtime on every system

Irori keeps the system running the launcher apart from each game’s own platform. A Windows game
needs Wine on Linux and macOS and runs directly on Windows. Native macOS, Linux and browser games
skip Wine entirely, and a game built for another native system is refused before launch instead
of failing mysteriously.

| System | Native games | Windows games | Builds Irori downloads |
| --- | --- | --- | --- |
| Linux x86-64 | Linux, browser | Wine, Proton or umu | GE-Proton, Proton-CachyOS, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE, Kron4ek |
| Linux arm64 | Linux, browser; x86 programs through FEX, Box64 or qemu-user | Proton with FEX built in | GE-Proton, Proton-CachyOS |
| macOS on Intel | macOS, browser | Wine, CrossOver | Wine-Crossover, Wine-Staging-macOS |
| macOS on Apple silicon | macOS, browser | Wine, CrossOver, Whisky, Game Porting Toolkit | Game Porting Toolkit, Wine-Crossover, Wine-Staging-macOS |
| Windows x64 and arm64 | Windows, browser | Runs natively | None needed |

## Linux

The two-view **Wine manager** separates **Builds** (installed and downloadable runtimes side by side) from **Prefixes**, with **Folders & options** right in the header. Download **GE-Proton**, **Proton-CachyOS**, **UMU-Proton**, **DW-Proton**, **Proton-EM**, **Proton-Sarek**, **Wine-GE** and **Kron4ek** builds, alongside builds already installed by your system, Steam, Lutris and Bottles.

Turn on **Share Proton with Steam** to link Irori-managed Proton builds directly into `compatibilitytools.d` so Steam games can use them too. DXVK, VKD3D-Proton, DXVK-NVAPI, gamescope, MangoHud, GameMode, umu and the Steam runtime are handled for you.

On arm64, Windows games run with the arm64 builds of GE-Proton and Proton-CachyOS, which carry
FEX inside Wine. An x86 program, a native Linux game or an x86 Wine build, needs an emulator
registered with the system, such as FEX, Box64 or qemu-user; without one, Irori says so and
links to FEX instead of starting a program that can only fail.

## macOS

Irori downloads Game Porting Toolkit, Wine-Crossover and Wine-Staging-macOS, and discovers Wine
app bundles, Homebrew installs, CrossOver and CrossOver Preview, and Whisky’s Wine. Game Porting
Toolkit builds need Apple silicon and macOS 14 or later; Intel Wine on Apple silicon needs
Rosetta 2, which Irori checks before it sets up a prefix.

To use the CrossOver app, create a bottle in CrossOver first and name it in the game’s Wine
settings. Irori runs the game in that bottle and never deletes a shared CrossOver bottle.
Retina mode makes Wine, CrossOver and Game Porting Toolkit render at your display’s full
resolution.

## Windows files and links in a game’s prefix

On Linux and macOS, a Windows program, installer, batch or registry file (`.exe`, `.msi`, `.bat`,
`.cmd`, `.reg`) opened with Irori asks which installed Windows game’s prefix should run it, most
recently played first, then runs it there with that game’s Wine build and settings. Irori shows
up under Open With; on Linux a button in Settings makes it the default for these files, and on
a Mac Finder’s Get Info does.

A link that a Windows program registered in its prefix, such as a game client’s own `someapp://`
invite, works the same way: hand it to Irori and pick the game whose prefix opens it. Nothing
runs until you pick a game, and Irori never takes over a link type for itself. Steam, third-party
launcher and emulated games aren’t offered, because their prefixes belong to someone else.

## Windows

Windows games run as they are, on x64 and arm64. Added apps, before- and after-launch scripts
and programs started alongside a game may also be PowerShell (`.ps1`) or Windows Script Host
(`.vbs`, `.js`, `.wsf`) scripts. A Windows game’s arguments are split by Windows’ own rules
everywhere, so paths with backslashes survive under Wine too.

## Updates you can undo

Wine builds, DXVK, VKD3D-Proton, DXVK-NVAPI, umu and the anticheat runtimes are checked once a
session and daily in **Downloads** and inside the **Wine manager**. Turn on **Auto-update -latest builds** to keep rolling builds fresh automatically; whenever a build updates in place, Irori keeps the previous version beside it so you can click **Roll back** if a game stops working.

A runtime being available doesn’t guarantee a game works: DRM, anticheat, graphics APIs and the
chosen runtime still matter. Irori shows ProtonDB, Steam Deck and anticheat information on each
game’s page to help you decide, and its launch troubleshooter explains the most common failures.
