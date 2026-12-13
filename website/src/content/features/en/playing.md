---
title: One click to play, zero-guesswork setup
seoTitle: 'Game pages, Prepare for first launch, Run Installer and per-game tuning'
description: 'Revamped Bento game settings, 1-click Hex Patcher, Prepare for first launch, offline Run Installer, unified Diagnostics, replay clips and Linux/Windows sandboxing.'
tag: Play
summary: Fluid game pages, revamped Bento game settings, Hex Patcher, Prepare for first launch and cross-OS sandboxing.
icon: gamepad
screen: game
flow: game-settings
order: 3
updated: 2026-12-12
related: [mods, tools, wine]
highlights:
  - title: Revamped Bento game settings
    body: Grouped Run, Graphics & overlay, Extras and System sidebar with a responsive 1/2/3-column Bento layout and soft ambient blur.
  - title: 1-click Hex Patcher
    body: Apply custom binary hex patches to game executables with automatic backup and one-click restore right inside Game Settings.
  - title: Prepare for first launch
    body: Prefetch runtimes while online, set up prefixes with Winetricks profiles and detect bundled VC++, DirectX or PhysX redistributables.
  - title: Offline Run Installer
    body: Unpack native Linux archives directly or install Windows .exe/.msi setups with automatic executable detection when setup ends.
  - title: Unified Diagnostics and Logs
    body: Clear launch status verdict, single recommended fix button with 1-click Undo, streamlined All | Problems logs and automatic home-path redaction.
  - title: Linux and Windows sandboxing
    body: Run untrusted games isolated via Linux bubblewrap or opt-in Windows Sandbox restricted local user, with 1-click Play menu launch.
---

## One click, from anywhere

Start any game from its library card, its game page, Global Search (<kbd>Ctrl</kbd> <kbd>K</kbd>), Quick Launcher (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>K</kbd>), the system tray, desktop or Steam shortcuts, or `irori://launch/<runner>/<app>` and `heroic://` links (with confirmation before launching from a browser).

Before launch, Irori checks readiness, syncs cloud saves when enabled, prepares Wine or Proton and runs any pre-launch script or companion program. Your computer stays awake while you play, and when a game opens through a small bootstrap launcher that exits right away, Irori follows the game process so playtime and **Stop** stay accurate.

## Prepare for first launch

Windows games often stall on their first run waiting on runtime downloads or bundled redistributables. **Prepare for first launch** handles that upfront for GOG, Epic Games, Amazon Games, itch.io, ZOOM Platform and sideloaded games.

While you are online during installs or updates, Irori prefetches shared tools (`umu-run`, DXVK and VKD3D archives, enabled anticheat runtimes, GOG redistributables and Amazon SDK files) without creating prefixes early. When you run **Prepare for first launch** from the initial Play prompt, the Play chevron, **More actions**, install notifications or Big Picture, Irori builds the prefix under a per-prefix lock with 300-second per-step timeouts and scans the game folder using PE import analysis and confined `installscript.vdf` hints to surface bundled VC++, DirectX, Unreal Engine, OpenAL or PhysX packages for your confirmation.

If you press **Play** while preparation is still running, Irori hands off cleanly and launches the game automatically the moment preparation finishes.

## Offline Run Installer and automatic executable detection

Already have an offline setup file on disk? Click **Run Installer** right beside **Already installed? Locate…** in a store game’s install dialog (supported for ZOOM Platform, GOG, itch.io, Epic, Amazon and Recomp), or drop a standalone `.exe`, `.msi` or Linux archive into **+ Add game**.

Native Linux archives and bundles unpack directly on Linux without creating a Wine prefix. For Windows setups (including Inno Setup repacks and skinned itch.io installers with automatic `mfc42` retry and `innoextract` fallback), Irori runs setup inside the game’s Wine prefix on Linux or macOS (or natively with UAC support on Windows), scans the prefix when setup exits, skips uninstallers and crash handlers, picks the main game binary (or opens a quick picker if several plausible binaries exist) and shows the real error with **Open log** if setup fails.

## A fluid page for every game

Each game opens to a unified two-column layout that adapts cleanly from compact laptops to ultrawide monitors. At the top sit the hero banner, ProtonDB and Steam Deck badges, a single-row action bar with an account switcher on shared multi-account titles, a unified **`Play ▾` / `Install… ▾`** split menu (grouping `Play with >`, `Manage install >`, **Wine**, **Shortcuts**, **Copies**, **GOGDB** for GOG titles and **Troubleshoot**), and a 4-card summary strip combining playtime, achievements, a segmented **HowLongToBeat** bar and your star rating.

Below, an inline Cinema trailer and screenshot rail pairs with specular inspector cards, overhauled single-row **Related games**, parallelized ProtonDB and Steam Deck compatibility lookups (hiding the Compatibility tab automatically when no extra details exist) and capsule info tabs (**About**, **Achievements**, **Compatibility**, **Requirements**, **News** and **Mods**) that you can cycle with controller shoulder buttons.

## Unified Diagnostics and streamlined Logs

When a game crashes or fails to open, per-game logs and launch troubleshooting now meet in a single **Diagnostics** view (`open_diagnostics`) instead of two separate windows. At the top sits a clear status verdict and a single recommended fix button; whenever a fix changes a game setting, Irori shows a one-click **Undo** notice right away.

- Missing runtime DLLs under Wine or Proton offer one-click installs (`vcrun2022`, `d3dcompiler_47`, `dotnet48`, Media Foundation, OpenAL, WebView2 or Wine fonts) and an **Install & retry** action.
- Anticheat blocks explain whether the title refuses Wine or needs the EAC or BattlEye runtime on Linux, and low `vm.max_map_count` values show the exact commands to copy without Irori ever invoking `sudo`.
- The **Logs** hub is streamlined to Search, `[All | Problems]`, Share and a native `⋯` menu, with inline row expansion (`±2` context lines and copy snippet), automatic bottom-pinning (`↓ N new` pill), friendly module labels, automatic filtering of Wine `fixme:` noise and known harmless entries (missing store art or Epic metadata 404s no longer trigger false error badges), automatic home-path redaction in issue bundles, and OS-native TLS verification (`rustls-platform-verifier`) so log uploads to `dpaste.com` work reliably.

## Revamped per-game Bento settings and Hex Patcher

Per-game settings collapse the outer navigation sidebar to give your tuning controls full width, organized into **Run**, **Graphics & overlay**, **Extras** and **System** groups inside a responsive Bento layout over a soft ambient backdrop. Every field inherits global defaults until changed, the **Changed** tab tracks every override for 1-click reset, and a 1-click executable picker menu opens straight inside the game folder.

- Toggle **gamescope** (including **Gamescope HDR**), **GameMode**, **NTSync**, **MangoHud**, **vkBasalt** (including `XDG_DATA_DIRS` implicit layers), **Mesa AMD Anti-Lag**, per-game **Threaded OpenGL**, **Newest XeSS**, **SDL controller support** and **DXVK / VKD3D-Proton** versions without memorizing environment variables.
- Pick your Linux GPU (`DRI_PRIME`, `MESA_VK_DEVICE_SELECT`), choose from a unified **Frame Generation** selector with full-color project logos (**LSFG-VK**, **MAKO Renderer** with adaptive Target FPS and spatial scaling, **AFMF (`afmf-linux`)** on AMD GPUs and **Smooth Motion** on NVIDIA GPUs, with 1-click LSFG-VK/AFMF installation), or set Windows’ native per-app GPU preference (`UserGpuPreferences`).
- Use **Create prefix** in **Game Settings › Tools** before installation when you want manual Wine tweaks ahead of time, with `umu` `GAMEID` and `STORE` identity applied from the start so protonfixes run during setup.
- Apply custom binary fixes in the **Hex Editor** tab (ultrawide aspect ratios, FPS unlocks or custom byte patches) with automatic backup and one-click restore.
- Compose combined Steam launch options in one place across MangoHud, gamescope, GameMode, frame generation and wrappers, with a redesigned **Close Steam** modal that offers manual copying and 1-click sync from Big Picture, and configure **OptiScaler**, **ReShade**, **RenoDX HDR**, **Winetricks prefix profiles** and **PC Mods** right inside the same screen. Discord Rich Presence displays the active game name in friend lists alongside the Irori bonfire icon and store links. See [Mod Store](/features/mods/) and [Built-in tools](/features/tools/) for the full details.

## Saves, shortcuts, replay clips and streaming

Epic Games and GOG cloud saves sync before and after play and stop to ask whenever both local and cloud copies changed. Under **Settings › Saves & backup**, install [Ludusavi](https://github.com/mtkennerly/ludusavi) in one click to back up saves inside Wine or Proton prefixes on demand, after sessions or on a timer, alongside library backups and folder, WebDAV or rclone sync.

**Add to Steam** adds any game to Steam under an Irori collection (editing shortcuts only while Steam is closed and backing up first), while **Sunshine / Apollo** integration keeps your installed games or favorites ready for Moonlight streaming and ends the Irori session when the stream closes. On Linux, enable the **Clips** tab (with 1-click user-scope Flatpak install for [gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/)) to keep a rolling replay buffer in memory and save clips with a hotkey or Guide chord.

## Linux and Windows game sandboxing

For games you do not fully trust, turn on per-game sandboxing or launch any eligible title sandboxed in one click from the **Play** menu:

- On Linux, [bubblewrap](https://github.com/containers/bubblewrap) isolates network access, your home directory or both inside a clean environment without session tokens while preserving NixOS `buildFHSEnv` mounts and symlinked Proton tools.
- On Windows, opt-in **Windows Sandbox** runs managed games under a restricted local user with isolated home folders and Windows Filtering Platform (WFP) network blocking, staying completely off by default so Irori never asks for administrator permission unless you opt in.
- On both systems, if the sandbox cannot initialize, the game refuses to launch instead of running unsandboxed.
