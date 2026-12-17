---
title: MangoHud, OptiScaler, Frame Gen, ReShade, Hex Patcher and saves
seoTitle: 'Built-in MangoHud, OptiScaler, LSFG-VK/MAKO/AFMF, ReShade, RenoDX and Hex Patcher'
description: 'Tune MangoHud live, configure OptiScaler and LSFG-VK/MAKO/AFMF/Smooth Motion frame gen, surgical ReShade.ini, 1-click RenoDX HDR, Hex Patcher and Ludusavi.'
tag: Built-in tools
summary: Split Studio MangoHud, dedicated OptiScaler and Frame gen tabs (LSFG-VK/MAKO/AFMF/Smooth Motion), ReShade, RenoDX HDR, Hex Patcher and Ludusavi.
icon: sliders
screen: mangohud
flow: game-settings
order: 6
updated: 2026-12-16
related: [playing, mods, wine]
highlights:
  - title: FPS overlay and MangoHud config mode
    body: Live-preview MangoHud studio across Metrics, Layout and Appearance, plus a MangoHud config global mode that respects your own MangoHud.conf.
  - title: Dedicated Frame Generation tab
    body: Pick LSFG-VK, MAKO Renderer, AFMF (afmf-linux on AMD) or Smooth Motion (NVIDIA) with project logos and 1-click Linux install.
  - title: Dedicated OptiScaler tab
    body: Swap DX12 and DX11/Vulkan upscalers, enable FSR 4 upgrades, toggle FakeNVAPI and OptiPatcher per game while keeping custom OptiScaler.ini edits intact.
  - title: Surgical ReShade and 1-click RenoDX
    body: Tune ReShade.ini hotkeys, presets and FPS clock visually, or install RenoDX HDR with automatic UE/Unity add-on detection.
  - title: Custom Hex Patcher
    body: Apply binary hex patches inside Game Settings with automatic executable backups and one-click restore.
  - title: Ludusavi and 1-click Clips
    body: Install Ludusavi for prefix save backups and install gpu-screen-recorder Flatpak in one click for Linux replay clips.
---

## Revamped Global Settings and Highlight changed mode

Every Global Settings screen shares a consistent single-line header, grouped capsule tabs and 3-tier responsive widths across 12 focused sections (**Wine & Proton**, **Emulators**, **General**, **Controller**, **Game defaults**, **FPS overlay**, **Appearance**, **Storage**, **Saves & backup**, **Advanced**, **Logs** and **About**), with Command Palette (`Ctrl K`) indexing straight into subtabs.

Turn on **Highlight changed** in the Settings sidebar footer to mark any section, subtab or row that differs from Irori defaults in amber with a 1-click reset button, while automatically ignoring machine paths and runtime picks.

## FPS overlay and MangoHud config mode

Under **Settings › FPS overlay** (and per game as **Inherit global**, **Custom** or **Disabled**), Linux players get a live-preview MangoHud editor across **Metrics**, **Layout** and **Appearance** (plus Metal HUD on macOS). Choose between **Off**, **Irori profile** or **MangoHud config** (which enables MangoHud for normal launches, gamescope sessions, Flatpak emulators and Steam launch options while leaving your own `MangoHud.conf` and `presets.conf` untouched).

Pick from six quick presets (**Minimal (FPS)**, **Horizontal**, **Balanced**, **Full**, **Custom** and **Custom Horizontal**), cap frame rates with **Late** or **Early** frame pacing, override Vulkan or OpenGL VSync, set low and high FPS color thresholds on a live hex color wheel with WCAG contrast warnings, position the HUD on a visual monitor grid and cycle presets in game with a shortcut.

If MangoHud is not installed yet on Linux, click the one-click install button right inside the studio: Irori installs the Freedesktop Flatpak Vulkan layer inside Flatpak, or opens your distro’s package manager in a terminal with **Check again** on mutable desktops. For Steam games, the unified Steam launch options composer combines MangoHud, Frame Generation, vkBasalt, GameMode and gamescope flags into one place (with 1-click sync available inside Big Picture’s Performance Studio).

## Unified Frame Generation, vkBasalt and Gamescope HDR

Inside **Game Settings › Graphics & overlay**, pick your Linux frame interpolation backend from a single visual selector featuring full-color project logos:

- **LSFG-VK** (Lossless Scaling Frame Generation on Linux) with 1-click install.
- **MAKO Renderer** (`lsfg-vk` successor) with Fixed multiplier and adaptive Target FPS modes, GPU headroom reserve, Ultra performance optical flow, FP16, live in-game toggle and spatial scaling (`NIS`, `FSR`, `SGSM`).
- **AFMF (`afmf-linux`)** shown automatically on AMD GPUs with 1-click install.
- **NVIDIA Smooth Motion** shown automatically on NVIDIA GPUs.
- **vkBasalt** post-processing (including `XDG_DATA_DIRS` implicit Vulkan layer detection for NixOS and custom installs), **Gamescope HDR**, **Mesa AMD Anti-Lag**, per-game **Threaded OpenGL** and **Newest XeSS** alongside proxy DLL management.

## Dedicated OptiScaler per-game setup

Open any Windows game’s **OptiScaler** tab (separated cleanly from **Frame gen**, or jump straight there with <kbd>Ctrl</kbd> <kbd>K</kbd>) to configure upscaling and frame generation while preserving any manual edits you made in `OptiScaler.ini`:

- The **Main** card picks **Stable** or **Nightly** releases, chooses your proxy DLL (`dxgi.dll` or an alternate file when ReShade already uses it, with a confirmation prompt before overwriting an existing proxy), toggles **Mesa (Auto)** with **FakeNVAPI** on AMD and Intel GPUs, turns on **OptiPatcher** (with a direct supported games link), detects Unity render APIs via `UnityPlayer.dll` and customizes the overlay key.
- The **Upscaler** card swaps DX12 and DX11/Vulkan backends independently across **DLSS**, **FSR 2.1 / 2.2 / 3.1** and **XeSS**, toggles **Spoof DLSS (DXGI)** and enables **FSR 4 upgrade (Proton)** on RDNA 4 hardware.
- The **Frame generation** card configures **FG Input** and **FG Output** across **DLSS-G**, **FSR FG**, **XeFG**, **OptiFG**, **Nukem’s** and NVIDIA Streamline spoofing.

OptiScaler works on Irori-managed games and Steam Windows builds on Linux. Every written file is tracked by SHA-256 digest so removing OptiScaler restores the game folder cleanly without disturbing your presets or mods.

## ReShade, RenoDX HDR and Hex Patcher

**ReShade** now has a dedicated Game Settings section with surgical `ReShade.ini` controls: menu hotkey, toggle-effects hotkey, preset picker and import, performance mode, skip startup tutorial, ReShade FPS and clock overlays, and quick shortcuts to the game folder and `.ini`. Irori inspects the game binary to choose the matching DLL, follows ReShade’s compatibility list, warns when anticheat is present and leaves your custom presets untouched on removal.

**RenoDX HDR** uses a 1-click hero layout with automatic Unreal Engine and Unity detection for official generic engine add-ons, progressive disclosure for manual selection, and SHA-256 release verification before writing any file.

Need a binary tweak such as an ultrawide aspect-ratio fix or frame-rate unlock? Open the **Hex Editor** tab in Game Settings to apply custom hex patches with automatic backup and one-click restore.

Looking for full PC game modding across Thunderstore, GameBanana, Nexus Mods and Steam Workshop? See the dedicated [PC Mod Store](/features/mods/) page.

## One-click Ludusavi save backups

Open **Settings › Saves & backup** and click **Install Ludusavi** on Linux x86-64, Apple silicon macOS or Windows to fetch and wire up [Ludusavi](https://github.com/mtkennerly/ludusavi) inside Irori. Back up any game’s saves on demand, after every session or on a timer while playing, restore straight into active Wine or Proton prefixes, export library backups as CSV or JSON, and sync your library across machines via a folder, WebDAV or rclone.

## Replay clips on Linux

Every game’s **Clips** tab (and global defaults) configures [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) with a 1-click user-scope Flatpak installer and automatic re-detection, keeping the last 15 seconds to 10 minutes in memory so you can save clips with a hotkey or controller Guide chord and play them back beside your screenshots.
