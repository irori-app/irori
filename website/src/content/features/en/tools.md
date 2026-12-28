---
title: Cloud sync, MangoHud Next, OptiScaler, Frame Gen, ReShade and saves
seoTitle: 'Google Drive sync, MangoHud Next, LSFG 4.0, OptiScaler, ReShade, shared prefixes and Ctrl+K'
description: 'Built-in 1-click Google Drive sync, managed MangoHud Next with SHA-256 and rollback, LSFG-VK 2.1 (LSFG 4.0 + HDR), shared Wine/Proton prefixes and OptiScaler.'
tag: Built-in tools
summary: Built-in 1-click Google Drive sync, managed MangoHud Next, LSFG-VK 2.1 (LSFG 4.0 + HDR), shared Wine/Proton prefixes, OptiScaler, ReShade, RenoDX and Command Palette.
icon: sliders
screen: mangohud
flow: game-settings
order: 6
updated: 2026-12-28
related: [playing, mods, wine]
highlights:
  - title: Built-in 1-click Google Drive sync
    body: Sync your library, playtime, settings, custom covers, launch options, screenshots and Ludusavi saves across PCs with Continue with Google, folder, WebDAV or rclone.
  - title: Managed MangoHud Next and live preview editing
    body: Drag stats and change colors right in the FPS preview, use per-game MangoHud configs, or opt in to managed MangoHud Next on Linux x86-64 with SHA-256 checks and rollback.
  - title: LSFG-VK 2.1 (LSFG 4.0 + HDR) and MAKO
    body: Pick LSFG-VK, MAKO Renderer, AFMF or NVIDIA Smooth Motion with in-app updates when games are closed and automatic MAKO/MangoHud shader conflict resolution.
  - title: Shared Wine/Proton prefixes and per-game DPI scale
    body: Create reusable Wine or Proton prefixes before adding games, set per-game exceptions and increase Linux display scaling per Windows game.
  - title: Dedicated OptiScaler, ReShade, RenoDX and Hex Patcher
    body: Swap DX12/DX11/Vulkan upscalers with FSR 4 upgrades, edit ReShade.ini visually, install RenoDX HDR in 1 click and apply reversible binary hex patches.
  - title: Expanded Command Palette (Ctrl+K)
    body: Jump straight to Deals, Wishlist, News, Recomp, Mods, Wine prefix creation/snapshots, GOG offline installers, pinning and any settings subtab from a compact title-bar trigger.
---

## Built-in Google Drive sync and Ludusavi backups

In **Settings › Saves & backup**, choose **Google Drive** and click **Continue with Google** to sync your Irori backups, library, playtime and settings across PCs without installing `rclone` or copying credentials by hand. You can also sync through a shared folder, WebDAV or `rclone`.

- Include game saves (via [Ludusavi](https://github.com/mtkennerly/ludusavi), installable in 1 click on Linux x86-64, Apple silicon macOS and Windows) and screenshots alongside Irori backups, and pick exactly which parts of a backup to restore.
- Sync games you added yourself (keeping local game files separate on each machine), custom covers (**Artwork › Links & files**), and launch options while keeping machine-specific folder paths and GPU choices separate.
- When Ludusavi sync detects a newer save from another PC, **Save backups** lets you choose which copy to restore after backing up your current local progress first.

## FPS overlay, MangoHud Next and Windows RTSS

Under **Settings › FPS overlay** (and per game as **Inherit global**, **Custom**, **User config** or **Disabled**), Linux players get a live-preview MangoHud studio where you can drag metrics directly into place and edit colors right in the preview (plus Metal HUD on macOS):

- **Opt-in MangoHud Next (Linux x86-64, outside Flatpak)**: install and update official MangoHud Next preview releases directly inside Irori with SHA-256 verification, preview layouts live in an isolated D-Bus test session, roll back to the previous verified version, and launch games (including Steam Launch Options) from a private per-run directory with automatic fallback to MangoHud Classic if unavailable.
- **Per-game MangoHud user configs**: keep your own `MangoHud.conf` globally or for an individual game, and save Steam launch options together with your Proton version.
- **Windows FPS counter (RTSS)**: Irori no longer bundles or manages RivaTuner Statistics Server (RTSS) itself. If you already install and run RTSS on Windows, Irori detects its status in Settings and leaves your existing profiles untouched.

## Unified Frame Generation, vkBasalt and Gamescope HDR

Inside **Game Settings › Graphics & overlay**, pick your Linux frame interpolation backend from a single visual selector:

- **LSFG-VK 2.1** adding the **LSFG 4.0** frame generation model and HDR controls, with managed Linux updates while games are closed.
- **MAKO Renderer** with Fixed multiplier and adaptive Target FPS modes, GPU headroom reserve, FP16, live in-game toggle, spatial scaling (`NIS`, `FSR`, `SGSM`) and automatic shader conflict protection when running alongside MangoHud.
- **AFMF (`afmf-linux`)** on AMD GPUs and **NVIDIA Smooth Motion** on NVIDIA GPUs.
- **vkBasalt** post-processing, **Gamescope HDR**, **Mesa AMD Anti-Lag**, per-game **Threaded OpenGL** and **Newest XeSS**.

## Shared Wine/Proton prefixes and per-game display scaling

Create a **Wine or Proton prefix** before adding a game to share one configured Windows environment across multiple titles, then override individual settings per game only where needed. When text in a Windows game looks too small on a high-DPI Linux display, adjust the Wine/Proton display scale just for that game.

## Revamped Settings, Highlight changed and Command Palette (`Ctrl+K`)

Every Global Settings screen shares a consistent header and capsule tabs across 12 focused sections. Turn on **Highlight changed** in both Global Settings and Game Settings to highlight every setting that differs from your defaults with 1-click resets.

The compact **Command Palette** (`Ctrl+K`) trigger in the title bar indexes games, settings subtabs and direct actions for **Deals**, **Wishlist**, **News**, **Recomp**, **Mods**, creating or snapshotting Wine prefixes, importing GOG offline installers and pinning games to the sidebar.

## Dedicated OptiScaler, ReShade, RenoDX HDR and Hex Patcher

- **OptiScaler**: pick Stable or Nightly builds, swap DX12 and DX11/Vulkan upscalers (**DLSS**, **FSR 2.1 / 2.2 / 3.1**, **XeSS**), enable **FSR 4 upgrade (Proton)**, toggle **FakeNVAPI** and **OptiPatcher**, and preserve manual edits in `OptiScaler.ini` with SHA-256 tracked removal.
- **ReShade**: surgical `ReShade.ini` controls for hotkeys, presets, performance mode and overlays with anticheat warnings and preset preservation on removal.
- **RenoDX HDR**: 1-click installation with automatic Unreal Engine and Unity detection and SHA-256 verification.
- **Hex Editor**: apply reversible binary hex patches inside Game Settings with automatic executable backups.
- **Replay clips on Linux**: configure [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) with a 1-click user-scope Flatpak installer.
