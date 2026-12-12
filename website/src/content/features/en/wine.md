---
title: Wine, Proton and Game Porting Toolkit, managed for you
seoTitle: 'Wine and Proton manager for Linux, CrossOver and GPTK on macOS'
description: 'Manage GE-Proton, Proton-CachyOS, macOS Sikarugir WS12, DXMT, GPTK, Winetricks prefix profiles, Steam bottles, Steam linking and one-click rollback.'
tag: Wine and Proton
summary: Responsive Wine manager with Linux Proton families, macOS Sikarugir & DXMT, Winetricks profiles, Steam linking and rollback.
icon: wine
screen: wine
order: 5
updated: 2026-12-12
related: [playing, tools, downloads]
highlights:
  - title: Nine Linux runtime families
    body: Download GE-Proton, Proton-CachyOS, Proton-Wineland, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE and Kron4ek directly.
  - title: Winetricks prefix profiles
    body: Apply reusable presets (DirectX extras, Visual C++, XAudio, Core Fonts) automatically on new prefixes while keeping clean prefixes default.
  - title: macOS Sikarugir, DXMT and GPTK
    body: Download Sikarugir WS12 engines, opt-in DXMT DX10/11-to-Metal, GPTK, Wine-Crossover, Wine-Staging-macOS and Windows Steam bottles.
  - title: Share Proton with Steam
    body: Link Irori-managed Proton builds into Steam’s compatibilitytools.d using stable names for -latest channels.
  - title: Rolling -latest with rollback
    body: Pinned -latest builds update automatically while saving the previous version beside them for one-click rollback.
  - title: Prefix creation and live runner
    body: Create prefixes inside Add game or launcher setup, pick custom prefix paths and run .exe/.msi/.reg files in any known prefix.
---

## The right runtime on every system

Irori separates the OS running the launcher from each game’s target platform. Windows games run through Wine, Proton or umu on Linux and macOS and run natively on Windows. Native Linux, macOS and browser games skip Wine completely, and a native build for another OS is blocked before launch with a clear message instead of failing silently.

| System | Native games | Windows games | Builds Irori downloads |
| --- | --- | --- | --- |
| Linux x86-64 | Linux, browser | Wine, Proton or umu | GE-Proton, Proton-CachyOS, Proton-Wineland, UMU-Proton, DW-Proton, Proton-EM, Proton-Sarek, Wine-GE, Kron4ek |
| Linux arm64 | Linux, browser; x86 through FEX, Box64 or qemu-user | Proton with FEX built in | GE-Proton, Proton-CachyOS |
| macOS on Intel | macOS, browser | Wine, CrossOver, Sikarugir | Wine-Crossover, Wine-Staging-macOS, Sikarugir WS12 |
| macOS on Apple silicon | macOS, browser | Wine, CrossOver, Whisky, Sikarugir, DXMT, GPTK | Sikarugir WS12, DXMT, Game Porting Toolkit, Wine-Crossover, Wine-Staging-macOS |
| Windows x64 and arm64 | Windows, browser | Runs natively | None needed |

## Linux Wine Manager

The revamped **Wine & Proton** manager under Settings splits cleanly into **Builds**, **Prefixes** and **Options** tabs, topped with a wider default build selector with short origin labels and a scrollable **More** sources popover. On standard and ultrawide monitors (`16:9`, `21:9` and `32:9`), installed builds sit beside a responsive downloadable catalog with a pinned rolling `-latest` channel card.

Irori downloads **GE-Proton** (including RTSP builds), **Proton-CachyOS**, **Proton-Wineland**, **UMU-Proton**, **DW-Proton**, **Proton-EM**, **Proton-Sarek**, **Wine-GE** and **Kron4ek**, while also discovering system, Steam, Lutris and Bottles runtimes through origin filters and watched folder chips.

**Winetricks prefix profiles and presets** let new Wine and Proton prefixes automatically install common Windows gaming dependencies (DirectX extras, Visual C++ runtimes, XAudio libraries and Core Fonts) on first initialization while keeping clean prefixes as the default. Proton prefixes created before or during store installs automatically pass the game’s `umu` `GAMEID` and `STORE` so protonfixes run immediately, and **Game Settings › Tools › Create prefix** lets you initialize a prefix ahead of installation whenever you want manual tweaks first. You can also create and initialize a Wine prefix right inside **+ Add game** for portable Windows games, or pick a custom prefix path before setting up Battle.net, the EA app, Ubisoft Connect or Rockstar Games Launcher.

Turn on **Share Proton with Steam** to register Irori-managed Proton builds inside `compatibilitytools.d` with stable names for `-latest` builds so Steam games keep working after updates. DXVK, VKD3D-Proton, DXVK-NVAPI, umu, NTSync, 10 GB shader cache sizing, gamescope, MangoHud and GameMode are wired in for you.

On Linux arm64, Windows games run on arm64 builds of GE-Proton and Proton-CachyOS carrying FEX inside Wine. For native x86 binaries, Irori checks for FEX, Box64 or qemu-user before launch and explains what is missing instead of failing blindly.

## macOS

Irori downloads **Sikarugir WS12** engines (with automatic quarantine clearing, ad-hoc Mach-O signing and `wswine.bundle` support), opt-in **DXMT** DirectX 10/11-to-Metal translation (probing build `WINEDLLPATH_DXMT` support and integrating with MetalFX DLSS without conflicting with DXVK, CrossOver or D3DMetal), **Game Porting Toolkit**, **Wine-Crossover** and current **Wine-Staging-macOS** builds (including WoW64 Wine 11 `.app` bundles), while detecting Homebrew Wine, CrossOver, CrossOver Preview and Whisky installations. Game Porting Toolkit builds require Apple silicon and macOS 14 or later, and Intel Wine builds verify Rosetta 2 before creating a prefix.

macOS players can also scan, install and launch Windows-only Steam games through **Windows Steam bottles** inside CrossOver, Whisky, an Irori-managed Wine prefix or a custom prefix while native macOS Steam games keep launching natively.

Standalone Windows installers launched from `Downloads`, `Desktop` or `Documents` stage into Irori’s cache directory (stripping `com.apple.quarantine`) with proper macOS folder access prompts, cancellable `wineserver --wait` handling and an **Open log** button if an installer fails. CrossOver bottles stay untouched when you remove a game, and Retina mode renders supported builds at full display resolution.

## Windows files and links inside a prefix

On Linux and macOS, opening a Windows `.exe`, `.msi`, `.bat`, `.cmd`, `.reg` file or a prefix-registered URI with Irori lists every Wine prefix Irori knows about (matching the Wine Manager **Prefixes** list, most recently played first), then launches it with that prefix’s Wine build and environment.

Irori tracks that launch as an active session on the game’s page, exposing live logs, a working **Stop** button and log appending if you open a second file in the same prefix.

## Windows

Windows games run directly on x64 and arm64 with zero compatibility layers. Pre-launch scripts, post-launch scripts and companion apps also support PowerShell (`.ps1`) and Windows Script Host (`.vbs`, `.js`, `.wsf`) files, and Windows argument quoting rules are preserved everywhere.

## Rolling updates with one-click rollback

Wine builds, DXVK, VKD3D-Proton, DXVK-NVAPI, umu and anticheat runtimes check for updates once per session and daily in **Downloads** and the **Wine manager**. With **Auto-update -latest builds** turned on, rolling channels update in place while marking **Previous build saved for rollback** beside them so you can revert in one click if a new build causes a regression.
