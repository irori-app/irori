---
title: Wine, Proton and Game Porting Toolkit, managed for you
seoTitle: 'Wine and Proton manager for Linux, CrossOver and GPTK on macOS'
description: 'Manage GE-Proton, Proton-CachyOS, Proton-Wineland, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek and macOS GPTK builds with Steam linking and rollback.'
tag: Wine and Proton
summary: Responsive Wine manager with nine Linux runtime families, macOS GPTK, Steam linking, -latest auto-updates and rollback.
icon: wine
screen: wine
order: 5
updated: 2026-12-03
related: [playing, tools, downloads]
highlights:
  - title: Nine Linux runtime families
    body: Download GE-Proton, Proton-CachyOS, Proton-Wineland, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE and Kron4ek directly.
  - title: Responsive Builds and Prefixes
    body: Side-by-side installed and downloadable catalogs adapted for wide displays, plus searchable prefix management and cleanup.
  - title: Share Proton with Steam
    body: Link Irori-managed Proton builds into Steam’s compatibilitytools.d using stable names for -latest channels.
  - title: Rolling -latest with rollback
    body: Pinned -latest builds update automatically while saving the previous version beside them for one-click rollback.
  - title: macOS, three ways
    body: Game Porting Toolkit, Wine-Crossover and Wine-Staging-macOS, plus CrossOver bottle support and Rosetta checks.
  - title: Prefix runner with live logs
    body: Open .exe, .msi, .bat or .reg files in any game’s prefix and track them as active sessions with live logs.
---

## The right runtime on every system

Irori separates the OS running the launcher from each game’s target platform. Windows games run through Wine, Proton or umu on Linux and macOS and run natively on Windows. Native Linux, macOS and browser games skip Wine completely, and a native build for another OS is blocked before launch with a clear message instead of failing silently.

| System | Native games | Windows games | Builds Irori downloads |
| --- | --- | --- | --- |
| Linux x86-64 | Linux, browser | Wine, Proton or umu | GE-Proton, Proton-CachyOS, Proton-Wineland, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE, Kron4ek |
| Linux arm64 | Linux, browser; x86 through FEX, Box64 or qemu-user | Proton with FEX built in | GE-Proton, Proton-CachyOS |
| macOS on Intel | macOS, browser | Wine, CrossOver | Wine-Crossover, Wine-Staging-macOS |
| macOS on Apple silicon | macOS, browser | Wine, CrossOver, Whisky, Game Porting Toolkit | Game Porting Toolkit, Wine-Crossover, Wine-Staging-macOS |
| Windows x64 and arm64 | Windows, browser | Runs natively | None needed |

## Linux Wine Manager

The **Wine manager** splits cleanly into **Builds** and **Prefixes**, topped with a quick-controls strip for your default runner, Steam Proton sharing, `-latest` auto-updates and **Folders & options**. On standard and ultrawide monitors (`16:9`, `21:9` and `32:9`), installed builds sit beside a responsive downloadable catalog with a pinned rolling `-latest` channel card.

Irori downloads **GE-Proton** (including RTSP builds), **Proton-CachyOS**, **Proton-Wineland**, **UMU-Proton**, **DW-Proton**, **Proton-EM**, **Proton-Sarek**, **Wine-GE** and **Kron4ek**, while also discovering system, Steam, Lutris and Bottles runtimes through origin filters and watched folder chips.

Turn on **Share Proton with Steam** to register Irori-managed Proton builds inside `compatibilitytools.d` with stable names for `-latest` builds so Steam games keep working after updates. DXVK, VKD3D-Proton, DXVK-NVAPI, umu, NTSync, 10 GB shader cache sizing, gamescope, MangoHud and GameMode are wired in for you.

On Linux arm64, Windows games run on arm64 builds of GE-Proton and Proton-CachyOS carrying FEX inside Wine. For native x86 binaries, Irori checks for FEX, Box64 or qemu-user before launch and explains what is missing instead of failing blindly.

## macOS

Irori downloads **Game Porting Toolkit**, **Wine-Crossover** and **Wine-Staging-macOS**, and detects Homebrew Wine, CrossOver, CrossOver Preview and Whisky installations. Game Porting Toolkit builds require Apple silicon and macOS 14 or later, and Intel Wine builds verify Rosetta 2 before creating a prefix.

Standalone Windows installers launched from `Downloads`, `Desktop` or `Documents` stage into Irori’s cache directory (stripping `com.apple.quarantine`) with proper macOS folder access prompts, cancellable `wineserver --wait` handling and an **Open log** button if an installer fails. CrossOver bottles stay untouched when you remove a game, and Retina mode renders supported builds at full display resolution.

## Windows files and links inside a prefix

On Linux and macOS, opening a Windows `.exe`, `.msi`, `.bat`, `.cmd`, `.reg` file or a prefix-registered URI with Irori asks which installed Windows game’s prefix should run it (most recently played first), then launches it with that game’s Wine build and environment.

Irori tracks that launch as an active session on the game’s page, exposing live logs, a working **Stop** button and log appending if you open a second file in the same prefix.

## Windows

Windows games run directly on x64 and arm64 with zero compatibility layers. Pre-launch scripts, post-launch scripts and companion apps also support PowerShell (`.ps1`) and Windows Script Host (`.vbs`, `.js`, `.wsf`) files, and Windows argument quoting rules are preserved everywhere.

## Rolling updates with one-click rollback

Wine builds, DXVK, VKD3D-Proton, DXVK-NVAPI, umu and anticheat runtimes check for updates once per session and daily in **Downloads** and the **Wine manager**. With **Auto-update -latest builds** turned on, rolling channels update in place while marking **Previous build saved for rollback** beside them so you can revert in one click if a new build causes a regression.
