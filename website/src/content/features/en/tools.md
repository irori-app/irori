---
title: Split Studio MangoHud, Bento OptiScaler, ReShade and saves
seoTitle: 'Built-in MangoHud studio, OptiScaler bento UI, ReShade, RenoDX HDR and Ludusavi'
description: 'Tune MangoHud in a live Split Studio with one-click install, swap upscalers and frame gen in Bento OptiScaler, and install ReShade, RenoDX HDR and Ludusavi.'
tag: Built-in tools
summary: Split Studio MangoHud with live preview, Bento OptiScaler upscaler and frame gen setup, ReShade, RenoDX HDR and Ludusavi.
icon: sliders
screen: mangohud
order: 6
updated: 2026-12-03
related: [playing, mods, wine]
highlights:
  - title: Split Studio MangoHud
    body: Pinned live preview beside Metrics, Layout & shortcuts and Colors & hardware sub-tabs, with one-click Linux install.
  - title: Bento OptiScaler UI
    body: Swap DX12 and DX11/Vulkan upscalers, enable FSR 4 upgrades, toggle frame generation, FakeNVAPI and OptiPatcher per game.
  - title: Frame pacing and FPS colors
    body: Set Late or Early frame pacing, Vulkan/OpenGL VSync overrides and editable FPS color thresholds on a WCAG-checked hex wheel.
  - title: ReShade and RenoDX HDR
    body: Install ReShade with automatic DLL detection or add native-grade HDR from RenoDX’s digest-verified catalog.
  - title: One-click Ludusavi backups
    body: Install Ludusavi directly inside Settings › Saves & backup to back up and restore saves inside Wine and Proton prefixes.
  - title: SHA-256 clean removal
    body: Every file Irori writes for OptiScaler, ReShade or RenoDX is hashed so removing a tool leaves your own files untouched.
---

## Split Studio MangoHud editor

Under **Settings › In-game stats** (and per game as **Inherit global**, **Custom** or **Disabled**), Irori gives Linux players a Split Studio MangoHud editor (plus Metal HUD configuration on macOS). A live HUD preview stays pinned beside three capsule sub-tabs (**Metrics**, **Layout & shortcuts** and **Colors & hardware**) with Dark, Scene and Bright backdrops and a preset cycle stepper.

Pick from six quick presets (**Minimal (FPS)**, **Horizontal**, **Balanced**, **Full**, **Custom** and **Custom Horizontal**), cap frame rates with **Late** or **Early** frame pacing, override Vulkan or OpenGL VSync, set low and high FPS color thresholds on a live hex color wheel with WCAG contrast warnings, position the HUD on a visual monitor grid and cycle presets in game with a shortcut.

If MangoHud is not installed yet on Linux, click the one-click install button right inside the studio: Irori installs the Freedesktop Flatpak Vulkan layer inside Flatpak, or opens your distro’s package manager in a terminal with **Check again** on mutable desktops. For Steam games, ready-to-paste launch options sit stacked cleanly above copy and paste-guide buttons.

## Bento OptiScaler per-game setup

Open any Windows game’s **Performance › OptiScaler** sub-tab (or jump straight there with <kbd>Ctrl</kbd> <kbd>K</kbd>) to configure upscaling and frame generation inside three structured bento cards:

- The **Main** card picks **Stable** or **Nightly** releases, chooses your proxy DLL (`dxgi.dll` or an alternate file when ReShade already uses it, with a confirmation prompt before overwriting an existing proxy), toggles **Mesa (Auto)** with **FakeNVAPI** on AMD and Intel GPUs, turns on **OptiPatcher** (with a direct supported games link), detects Unity render APIs via `UnityPlayer.dll` and customizes the overlay key.
- The **Upscaler** card swaps DX12 and DX11/Vulkan backends independently across **DLSS**, **FSR 2.1 / 2.2 / 3.1** and **XeSS**, toggles **Spoof DLSS (DXGI)** and enables **FSR 4 upgrade (Proton)** on RDNA 4 hardware.
- The **Frame generation** card configures **FG Input** and **FG Output** across **DLSS-G**, **FSR FG**, **XeFG**, **OptiFG**, **Nukem’s** and NVIDIA Streamline spoofing.

OptiScaler works on Irori-managed games and Steam Windows builds on Linux. Every written file is tracked by SHA-256 digest so removing OptiScaler restores the game folder cleanly without disturbing your presets or mods.

## ReShade and RenoDX HDR

Install **ReShade** or **RenoDX HDR** directly from a Windows game’s settings, including taking over existing manual ReShade installs and Steam titles. Irori inspects the game binary to choose the matching DLL, follows ReShade’s compatibility list, warns when anticheat is present and verifies RenoDX release digests before writing a file. Turning a tool off leaves your custom shader presets intact.

Looking for full PC game modding across Thunderstore, GameBanana and Nexus Mods? See the dedicated [PC Mod Store](/features/mods/) page.

## One-click Ludusavi save backups

Open **Settings › Saves & backup** and click **Install Ludusavi** on Linux x86-64, Apple silicon macOS or Windows to fetch and wire up [Ludusavi](https://github.com/mtkennerly/ludusavi) inside Irori. Back up any game’s saves on demand, after every session or on a timer while playing, restore straight into active Wine or Proton prefixes, export library backups as CSV or JSON, and sync your library across machines via a folder, WebDAV or rclone.

## Replay clips on Linux

Every game’s **Performance › Replay** sub-tab (and global defaults) configures [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) to keep the last 15 seconds to 10 minutes in memory so you can save clips with a hotkey or controller Guide chord and play them back beside your screenshots.
