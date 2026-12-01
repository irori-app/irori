---
title: MangoHud, OptiScaler, ReShade and save backups
seoTitle: 'Built-in MangoHud editor, OptiScaler setup, ReShade, RenoDX HDR and Ludusavi'
description: 'Configure MangoHud with a live preview, install OptiScaler, ReShade and RenoDX HDR per game, and back up saves with one-click Ludusavi setup.'
tag: Built-in tools
summary: Live MangoHud editor, per-game OptiScaler and ReShade setup, RenoDX HDR mods and one-click Ludusavi save backups.
icon: sliders
screen: mangohud
order: 8
updated: 2026-12-01
related: [playing, wine, performance]
highlights:
  - title: Live MangoHud editor
    body: Tune FPS limits, presets, metrics and colors beside a pinned preview, with Steam launch option copy and paste help.
  - title: Dedicated OptiScaler tab
    body: Switch between DLSS, XeSS and FSR per game with Stable or Nightly releases, Mesa Auto FakeNVAPI and OptiPatcher.
  - title: ReShade and RenoDX HDR
    body: Install ReShade with automatic DLL selection or add native-grade HDR to older titles from RenoDX’s verified catalog.
  - title: One-click Ludusavi setup
    body: Install Ludusavi directly from Settings › Saves & backup and back up saves on demand, after sessions or mid-run.
  - title: Smart Windows installers
    body: Run .exe and .msi installers inside a dedicated prefix and let Irori detect the game executable automatically.
  - title: Clean uninstall tracking
    body: Every file Irori writes for OptiScaler, ReShade or RenoDX is hashed, so removing a tool leaves your own files intact.
---

## Live MangoHud editor

Under **Settings › In-game stats**, Irori includes a visual editor for MangoHud on Linux with a live preview pinned at the top of the page. Switch between dark, scene and bright preview backdrops, cycle through presets (`Minimal`, `Horizontal`, `Balanced`, `Full` or custom profiles), cap frame rates and toggle GPU, CPU, VRAM, RAM and frametime metrics without editing text config files by hand.

Games launched by Irori receive your MangoHud configuration automatically, and you can override profiles per game. For Steam games, the editor generates the exact launch options string with a copy button and a built-in paste guide.

## Dedicated OptiScaler sub-tab

Every Windows game’s **Performance** settings include a dedicated **OptiScaler** sub-tab (also reachable directly from <kbd>Ctrl</kbd> <kbd>K</kbd>). Install the Stable or Nightly release with one click, pick your GPU driver mode (`Mesa (Auto)` on AMD and Intel so games expose DLSS options, or `NVIDIA` on NVIDIA GPUs), choose the proxy DLL (`dxgi.dll` or an alternate file when ReShade already claims it), toggle **OptiPatcher** compatibility fixes and customize the overlay shortcut key.

Irori records hashes for the files it installs, so removing OptiScaler cleanly restores the game directory without touching your presets or mods.

## ReShade, RenoDX HDR and mod manager

For Windows games Irori manages, you can install **ReShade** or **RenoDX** HDR mods directly from the game’s settings. Irori detects the right DLL from the game executable, checks ReShade’s compatibility list, warns when anticheat is present and verifies RenoDX release digests before writing anything.

The built-in mod manager installs archives, FOMOD packages, Thunderstore packs and Nexus Mods into isolated per-game folders with custom load order, using `fuse-overlayfs` on Linux when available so the base game folder stays untouched.

## One-click Ludusavi save backups

In **Settings › Saves & backup**, click **Install Ludusavi** to fetch and wire up [Ludusavi](https://github.com/mtkennerly/ludusavi) inside Irori without leaving the app. Once installed, back up any game’s saves manually, automatically after each session or on an interval while you play, alongside full library backup and sync.

## Guided Windows installers

When you add a DRM-free Windows game from an `.exe` or `.msi` installer on Linux or macOS, Irori creates its Wine prefix, runs the setup program, watches the installed directory and identifies the main game executable for you automatically.
