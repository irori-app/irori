---
title: One click to play, zero-guesswork setup
seoTitle: 'Game pages, Prepare for first launch, Run Installer and per-game tuning'
description: 'Fluid game pages with HowLongToBeat, Prepare for first launch, offline Run Installer, Easy/Raw launch logs, gamescope, replay clips and bubblewrap sandboxing.'
tag: Play
summary: Fluid game pages with Prepare for first launch, offline Windows installers, Easy logs and per-game overrides.
icon: gamepad
screen: game
order: 3
updated: 2026-12-03
related: [mods, tools, wine]
highlights:
  - title: Prepare for first launch
    body: Prefetch runtimes while online, set up prefixes and detect bundled VC++, DirectX or PhysX redistributables before playing.
  - title: Offline Run Installer
    body: Install store or sideloaded Windows games from local .exe or .msi files with automatic executable detection when setup ends.
  - title: Fluid two-column game page
    body: Hero art, ProtonDB and Steam Deck badges, segmented HowLongToBeat bar, Cinema trailers and capsule info tabs.
  - title: Easy and Raw launch logs
    body: Plain-English failure causes with one-click missing dependency installs, crash toasts and sanitized Settings › Logs.
  - title: Inherited per-game tuning
    body: Override gamescope, GPU selection, DXVK, OptiScaler, MangoHud or launch scripts per game while seeing what changed.
  - title: Saves, clips, Sunshine and sandbox
    body: Cloud saves, one-click Ludusavi backups, replay clips, Sunshine/Apollo streaming and Linux bubblewrap isolation.
---

## One click, from anywhere

Start any game from its library card, its game page, Global Search (<kbd>Ctrl</kbd> <kbd>K</kbd>), Quick Launcher (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>K</kbd>), the system tray, desktop or Steam shortcuts, or `irori://launch/<runner>/<app>` and `heroic://` links (with confirmation before launching from a browser).

Before launch, Irori checks readiness, syncs cloud saves when enabled, prepares Wine or Proton and runs any pre-launch script or companion program. Your computer stays awake while you play, and when a game opens through a small bootstrap launcher that exits right away, Irori follows the game process so playtime and **Stop** stay accurate.

## Prepare for first launch

Windows games often stall on their first run waiting on runtime downloads or bundled redistributables. **Prepare for first launch** handles that upfront for GOG, Epic Games, Amazon Games, itch.io, ZOOM Platform and sideloaded games.

While you are online during installs or updates, Irori prefetches shared tools (`umu-run`, DXVK and VKD3D archives, enabled anticheat runtimes, GOG redistributables and Amazon SDK files) without creating prefixes early. When you run **Prepare for first launch** from the initial Play prompt, the Play chevron, **More actions**, install notifications or Big Picture, Irori builds the prefix under a per-prefix lock with 300-second per-step timeouts and scans the game folder using PE import analysis and confined `installscript.vdf` hints to surface bundled VC++, DirectX, Unreal Engine, OpenAL or PhysX packages for your confirmation.

If you press **Play** while preparation is still running, Irori hands off cleanly and launches the game automatically the moment preparation finishes.

## Offline Run Installer and automatic executable detection

Already have an offline setup file on disk? Click **Run Installer** right beside **Already installed? Locate…** in a store game’s install dialog (supported for ZOOM Platform, GOG, itch.io, Epic, Amazon and Recomp), or drop a standalone `.exe` or `.msi` installer (including Inno Setup repacks) into **+ Add game**.

Irori runs setup inside the game’s Wine prefix on Linux or macOS (or natively with UAC support on Windows), scans the prefix when setup exits, skips uninstallers and crash handlers, picks the main game binary (or opens a quick picker if several plausible binaries exist) and shows the real error with **Open log** if setup fails.

## A fluid page for every game

Each game opens to a two-column layout that adapts cleanly from compact laptops to ultrawide monitors. At the top sit the hero banner, ProtonDB and Steam Deck badges, a single-row action bar with an account switcher on shared multi-account titles, a scrollable **More actions** menu (**Wine**, **Shortcuts** and **Copies** submenus) and a 4-card summary strip combining playtime, achievements, a segmented **HowLongToBeat** bar and your star rating.

Below, an inline Cinema trailer and screenshot rail pairs with specular inspector cards and capsule info tabs (**About**, **Achievements**, **Compatibility**, **Requirements**, **News** and **Mods**) that you can cycle with controller shoulder buttons.

## Easy and Raw launch logs

When a game crashes or fails to open, Irori reads the log and opens an **Easy** view that explains the likely cause in plain English alongside the exact log lines behind it, with a toggle for the full **Raw** log and a sanitized bug-report copy button.

- Missing runtime DLLs under Wine or Proton offer one-click installs (`vcrun2022`, `d3dcompiler_47`, `dotnet48`, Media Foundation, OpenAL, WebView2 or Wine fonts) and an **Install & retry** toast action.
- Anticheat blocks explain whether the title refuses Wine or needs the EAC or BattlEye runtime on Linux.
- Low `vm.max_map_count` values on Linux show the exact commands to copy without Irori ever invoking `sudo`.
- Recent app logs, game logs and crash reports stay searchable inside **Settings › Logs** with home-path redaction on by default.

## Settings that inherit

Per-game settings open in a compact single-row toolbar and inherit every global default until you override a field. Reset any overridden control to return to the global value.

- Toggle **gamescope** with optional upscaling, **GameMode**, **NTSync**, **MangoHud**, **SDL controller support** and **DXVK / VKD3D-Proton** versions without memorizing environment variables.
- Pick your Linux GPU (`DRI_PRIME`, `MESA_VK_DEVICE_SELECT`), turn on **NVIDIA Smooth Motion**, **Vulkan Reflex** or **lsfg-vk** frame generation, or set Windows’ native per-app GPU preference (`UserGpuPreferences`).
- Configure **OptiScaler**, **ReShade**, **RenoDX HDR** and **PC Mods** directly from the game’s own tabs. See [Mod Store](/features/mods/) and [Built-in tools](/features/tools/) for the full details.

## Saves, shortcuts, replay clips and streaming

Epic Games and GOG cloud saves sync before and after play and stop to ask whenever both local and cloud copies changed. Under **Settings › Saves & backup**, install [Ludusavi](https://github.com/mtkennerly/ludusavi) in one click to back up saves inside Wine or Proton prefixes on demand, after sessions or on a timer, alongside library backups and folder, WebDAV or rclone sync.

**Add to Steam** adds any game to Steam under an Irori collection (editing shortcuts only while Steam is closed and backing up first), while **Sunshine / Apollo** integration keeps your installed games or favorites ready for Moonlight streaming and ends the Irori session when the stream closes. On Linux, enable the **Replay** tab to keep a rolling [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) clip buffer in memory and save clips with a hotkey or Guide chord.

## Linux bubblewrap sandbox

For games you do not fully trust, turn on the per-game [bubblewrap](https://github.com/containers/bubblewrap) sandbox on Linux to block network access, hide your home directory or both. Irori starts the game in a clean environment without session tokens and preserves NixOS `buildFHSEnv` mounts and symlinked Proton tools. If the sandbox cannot initialize, the game refuses to launch instead of running unsandboxed.
