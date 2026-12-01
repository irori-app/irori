---
title: One click to play, tuned per game
seoTitle: 'Per-game settings, HowLongToBeat, gamescope, OptiScaler, ReShade and mods'
description: 'Fluid game pages with HowLongToBeat times, Cinema galleries, per-game overrides, gamescope, OptiScaler, ReShade, mods, replay clips and Moonlight streaming.'
tag: Play
summary: Fluid game pages with HowLongToBeat, multi-column trailers and per-game settings that inherit your defaults.
icon: gamepad
screen: game
order: 3
updated: 2026-12-01
related: [tools, wine, stats]
highlights:
  - title: Fluid game page
    body: Full hero art, ProtonDB and Steam Deck badges, integrated HowLongToBeat bars and multi-column trailers on ultrawide displays.
  - title: Settings that inherit
    body: Every game starts from your defaults and shows exactly what you overrode, with quick jumps to OptiScaler and Performance.
  - title: Organized More actions
    body: Scrollable game menu with grouped Wine, Shortcuts and Copies submenus, plus direct access to saves and store pages.
  - title: Plain-language troubleshooting
    body: When a game fails to start, Irori reads the log, names the likely cause and offers a one-click fix alongside Settings › Logs.
  - title: gamescope and frame generation
    body: Toggle gamescope upscaling, NVIDIA Smooth Motion, Vulkan Reflex, lsfg-vk and GPU selection without digging through flags.
  - title: Saves, clips and Moonlight
    body: Cloud saves, one-click Ludusavi backups, gpu-screen-recorder replay clips, Sunshine or Apollo streaming and bubblewrap sandboxing.
---

## One click, from anywhere

A game starts from its tile in the library, its own page, the command palette
(<kbd>Ctrl</kbd> <kbd>K</kbd>), the tray menu’s recent games, a desktop or Steam shortcut, or an
`irori://launch/<runner>/<app>` link. Heroic’s `heroic://` links work too. Because any web page
can open a link, `irori://launch` asks before it starts a game.

Before a game starts, Irori checks it is ready, syncs its cloud saves when that is on, prepares
Wine when the game needs it, and runs your before-launch script. While it runs, your computer
won’t go to sleep, and when it ends the session is added to your playtime. When a game starts
through a small launcher that exits once the game is up, Irori follows the game instead, so the
session and the Stop button still reach it.

## A fluid page for every game

Each game opens to a full-bleed hero banner with ProtonDB and Steam Deck badges, store copy switching when you own the game in multiple places, and a compact KPI row combining playtime, achievements, a segmented **HowLongToBeat** bar (Main, Main + extras, Completionist) and your rating.

Below the hero, trailers and screenshots scale cleanly across standard and ultrawide displays beside installation details and game modes. The scrollable **More actions** menu groups **Wine**, **Shortcuts** and **Copies** into tidy submenus so long game menus stay easy to reach, and **Settings › Logs** keeps recent launch logs ready when you want to inspect them.

## Settings that inherit

Each game’s settings start from your global defaults. Change one, and the game page shows that
it is overridden; reset it, and the game follows the default again. Settings are searchable, so
you don’t have to remember where an option lives.

## Tune without the wiki

- Run any game in **gamescope** with one switch, upscaling optional.
- Pick the **DXVK** and **VKD3D-Proton** versions a Wine build uses, or open the dedicated **OptiScaler** sub-tab under Performance.
- Turn on **descriptor heap** and Proton’s **DLSS, FSR and XeSS** upgrades without looking up
  environment variables.
- **MangoHud**, **GameMode**, umu and the Steam runtime on Linux; **Msync**, the **Metal HUD**,
  Rosetta AVX advertisement and **Retina mode** on macOS.
- Pick the **graphics card** a game runs on, and turn on **NVIDIA Smooth Motion**, **Reflex** for
  Vulkan games or **lsfg-vk** frame generation on Linux; on Windows, set Windows’ own graphics
  preference for the game, and Irori puts back what was there when you clear it.
- System info lists each **display**, its modes and whether **HDR** is on, and the HDR and
  gamescope settings say which display has it.
- The game’s log can open by itself when it starts, and recent runs stay browsable in **Settings › Logs**.

## When a game won’t start

When a game closes right after starting, or when you choose Troubleshoot launch (the game menu,
the command palette, <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>T</kbd> on its page), Irori lists
what it found about the last run, each cause with the log lines that show it:

- A **missing runtime DLL** under Wine or Proton: Irori installs `vcrun2022`, `d3dcompiler_47`,
  `dotnet48` or the other runtime into the game’s prefix, then starts the game again.
- **Anticheat** that refuses Wine is explained; one that works with the EAC or BattlEye runtimes
  is offered them on Linux.
- A **`vm.max_map_count`** too low on Linux is explained, with the two commands to copy. Irori
  never runs `sudo` itself.

## ReShade, RenoDX HDR and mods

A Windows game Irori installed can get **ReShade** from its settings or the command palette, on
Linux, macOS and Windows. Irori picks the right DLL from the game’s program, follows ReShade’s own compatibility
list, asks first when the game has anticheat, and downloads ReShade and its standard shaders from
their official sources. Turning it off or removing it leaves your presets and settings. Vulkan,
Direct3D 8 and DirectDraw games aren’t supported, nor are games Steam or another launcher
manages.

**RenoDX** adds HDR to games that never had it. Irori picks the game’s mod from RenoDX’s own
list, checks it against its release’s digests and installs it with ReShade’s add-on build.
Every file Irori writes is recorded with its hash, so removing deletes only what it wrote and
you didn’t change.

The **mod manager** keeps each game’s mods in their own folder, in a load order you set, and
installs them from archives, FOMOD installers, Thunderstore (BepInEx and MelonLoader games) and
Nexus Mods. Mods go into the game only while it runs from Irori, and Irori never deletes the
game’s own files; on Linux, with fuse-overlayfs installed, the game folder isn’t written at all.

## Saves, shortcuts and the rest

Cloud saves for Epic Games and GOG sync before and after you play. When saves changed both on
your computer and in the cloud since the last sync, Irori stops and asks which ones to keep
instead of guessing, and when the download before a game fails it asks whether to try again or
play anyway. With [Ludusavi](https://github.com/mtkennerly/ludusavi) installed, any game’s saves
can be backed up on request, after each session or every few minutes while you play.

“Add to Steam” puts any game in Steam, installed or not, under an “Irori” collection; Steam
starts Irori, which offers to install a game that isn’t installed yet, and follows the whole
session. “Remove from Steam” takes one game or a selection out again, and
`irori steam-shortcuts` brings every installed game’s shortcut and art up to date. Irori touches
only the shortcuts it made, backs Steam’s file up first and edits it only while Steam is closed.
Irori also makes desktop
shortcuts and browses winetricks verbs for a game’s prefix. Discord Rich Presence, turned on in
Settings, shows the game you play with its art and a link to its store page, and any game can be
left out.

## Clips of what just happened (Linux)

Turn on the replay buffer in Settings › Performance, for every game or one, and Irori runs
[gpu-screen-recorder](https://git.dec05eba.com/gpu-screen-recorder/about/) beside the game,
keeping the last 15 seconds to 10 minutes in memory. Save a clip by holding Guide and pressing X
on a controller, from the tray or the palette, or with a key. The keys come from your desktop’s
shortcuts portal, from Alt F10 and Alt F12 on X11, or, on Sway, niri and other wlroots
compositors, from a line the settings give you to paste into its configuration, with a second key
that takes a screenshot. Clips land in a folder per game and play from its screenshots.

## Streaming with Sunshine

With Add games to Sunshine on (Settings › General › Integrations), Irori keeps your installed
games, or only your favourites, among the applications of [Sunshine](https://app.lizardbyte.dev/Sunshine/)
or its fork Apollo, each with its cover, plus an optional “Irori Big Picture” to pick a game
from the couch. The list follows your library, and only Irori’s own entries are ever changed.
Quitting in Moonlight stops the game in Irori, so playtime and cloud saves end as usual. A game
in gamescope can take the size, frame rate and HDR of the device you stream to, and any game can
be left out of Sunshine.

## A sandbox for games you don’t trust

On Linux, a game’s settings can run it in a [bubblewrap](https://github.com/containers/bubblewrap)
sandbox that blocks the network, hides your home folder, or both. The game starts from a clean
environment, so your session’s tokens and keys stay out, and the game page shows what it can and
can’t reach. When the sandbox can’t start, the game doesn’t start either, and Irori explains the
fix. The sandbox isn’t available inside Irori’s Flatpak or for emulated games.
