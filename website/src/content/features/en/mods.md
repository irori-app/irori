---
title: Built-in PC Mod Store and manager
seoTitle: 'Built-in PC Mod Store for Thunderstore, GameBanana, Nexus Mods and Workshop'
description: 'Browse and install PC mods from Thunderstore, GameBanana, Nexus Mods and Workshop with Play modded/vanilla hero, drag-and-drop load order and Config Editor.'
tag: Mod Store
summary: Per-game Mod Store hero (Play modded / Play vanilla) across Thunderstore, GameBanana, Nexus Mods and Workshop with drag-and-drop load order, FOMOD and Config Editor.
icon: puzzle
screen: mods
flow: mods
order: 4
updated: 2026-12-16
related: [playing, tools, bigpicture]
highlights:
  - title: Per-game Mod Store hero and details
    body: Jump into any game's Mod Store hero with Play modded and Play vanilla buttons, open full mod detail pages and browse Thunderstore, GameBanana, Nexus Mods and Workshop.
  - title: Drag-and-drop load order and profiles
    body: Reorder installed mods by dragging, switch between Default, custom profiles and Play vanilla, export profiles as JSON and resolve conflicts per file.
  - title: FOMOD, script extenders and Config Editor
    body: Walk through interactive FOMOD installers, support SFSE and F4SEVR script extenders, preserve nested mod folders and edit .ini/.cfg/.json/.toml configs visually.
  - title: Instant non-destructive staging
    body: Uses fuse-overlayfs on Linux and NTFS hard links via cross-drive staging on Windows, syncing Steam user.reg proxy DLLs.
  - title: Big Picture Mod Hub
    body: Browse GameBanana, Thunderstore, Steam Workshop and Nexus (with gamepad virtual pointer), switch profiles and toggle mods from the couch.
---

## One mod store across three catalogs

Stop bouncing between browser tabs, archive extractors and separate mod managers just to tweak a game. Open **Stores › Mods** (or jump to **Mods** from any game’s context menu or page) to browse and install PC mods across three major catalogs in one interface:

- **Thunderstore** and **GameBanana** work out of the box with zero API key required and one-click **Download** buttons.
- **Nexus Mods** works with your personal API key, automatic `nxm://` link handoff and an in-app Nexus companion window for free accounts with live download progress and automatic API key capture.
- **Steam Workshop** browsing and one-click subscribe/install are available for Workshop-enabled Steam games when you opt in to the optional Aurelia external Steam helper in Stores settings.
- Local `.zip`, `.7z` and `.rar` mod archives can also be picked directly or dropped right into a game’s mod list.

Use the **Collections** dropdown in the Mod Store header to filter by **All games** or any manual or smart collection (showing icons, colors and moddable game counts), or toggle the one-click **Installed only** pill to focus purely on titles already on disk.

## Profiles, drag-and-drop load order and Play vanilla

Each game opens with a dedicated Mod Store hero featuring **Play modded** and **Play vanilla** actions, profile switching (**Default**, custom named profiles and JSON export/import), full mod detail pages with descriptions and versions, and **drag-and-drop load order** for installed mods. Nested folder structures inside mod archives are preserved cleanly on extraction.

When two mods provide the same file, Irori lets you exclude conflicting files per mod without deleting the underlying archives. Check for mod updates in one click, and if you remove a mod by mistake, bring it straight back from the Undo toast.

## FOMOD wizard, script extenders and visual Config Editor

Mods with FOMOD packaging open an interactive step-by-step wizard right inside Irori, and Bethesda titles include load-order plugin management plus `SFSE` and `F4SEVR` script extender support.

Instead of editing raw text files by hand, open the split-pane **Config Editor** to tweak `.ini`, `.cfg`, `.json` and `.toml` mod settings visually by section (or switch to the Raw pane whenever you prefer). Before changing a file, Irori writes a `.irori-default` backup so you can reset any individual key or restore the whole config in one click.

## Non-destructive staging on Linux and Windows

Irori keeps every mod isolated in its own directory so your base game install stays clean:

- On Linux, Irori probes `fuse-overlayfs` mountability once (falling back cleanly to file-link mode on NixOS or containerized setups where FUSE overlays cannot mount), keeps the base game folder clean and syncs Steam `user.reg` proxy DLLs automatically alongside non-Steam Wine `WINEDLLOVERRIDES`.
- On Windows, cross-drive mod staging mirrors enabled layers once onto the game’s volume (`.irori-mods/`) so every launch deploys through instant NTFS hard links instead of copying gigabytes across drives. In-place mod edits are preserved in `.written/`, cache usage appears under **Settings › Storage**, and removing mods or uninstalling the game cleans the staging folder automatically.

## Mod Hub and controls in Big Picture

Open the controller-driven **Mod Hub** inside Big Picture to browse and install mods from GameBanana, Thunderstore, Steam Workshop and Nexus Mods (including an in-app Nexus companion window with a gamepad virtual pointer). Every modded game also keeps a controller-first **Mods** control row inside Big Picture’s Game Page and desktop **Game Settings › Mods** so you can flip to **Vanilla**, cycle profiles or toggle individual mods from the couch.
