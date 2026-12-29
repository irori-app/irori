---
title: Built-in PC Mod Store and manager
seoTitle: 'Built-in PC Mod Store with Nexus Collections, Mod Tools, LOOT, Thunderstore and GameBanana'
description: 'Install Nexus Mods Collections, run xEdit and BodySlide Mod Tools (including Big Screen), sort with LOOT, organize mod groups and browse 4 PC mod catalogs.'
tag: Mod Store
summary: Nexus Mods Collections, Mod Tools (xEdit/BodySlide including Big Screen), mod groups, LOOT sorting, Thunderstore, GameBanana, Workshop, FOMOD and Config Editor.
icon: puzzle
screen: mods
flow: mods
order: 4
updated: 2026-12-28
related: [playing, tools, bigpicture]
highlights:
  - title: Nexus Mods Collections
    body: Browse Stores > Mods > Collections or paste any Nexus collection link, toggle optional mods, check game version warnings and isolate collections into their own profile.
  - title: Mod Tools (xEdit, BodySlide) on desktop and Big Screen
    body: Run external tools like xEdit or BodySlide with your active mod layers mounted and save generated outputs straight back as a new mod.
  - title: Mod groups and Sort with LOOT
    body: Drop multiple mod archives at once, organize them into groups and run Sort with LOOT on supported Bethesda titles without overriding file conflict winners.
  - title: Four catalogs and per-game Mod Store hero
    body: Browse Thunderstore, GameBanana, Nexus Mods and Steam Workshop with Play modded and Play vanilla buttons, drag-and-drop load order and JSON profiles.
  - title: FOMOD, script extenders and Config Editor
    body: Walk through interactive FOMOD installers, support SFSE and F4SEVR script extenders, preserve nested mod folders and edit .ini/.cfg/.json/.toml configs visually.
  - title: Instant non-destructive staging
    body: Uses fuse-overlayfs on Linux and NTFS hard links via cross-drive staging on Windows, waiting for Steam setups to finish before unmounting mods.
---

## One mod store across four catalogs

Stop bouncing between browser tabs, archive extractors and separate mod managers just to tweak a game. Open **Stores › Mods** (or jump to **Mods** from any game's context menu or page) to browse and install PC mods across four catalogs in one interface:

- **Thunderstore** and **GameBanana** work out of the box with zero API key required and one-click **Download** buttons.
- **Nexus Mods** works with your personal API key, automatic `nxm://` link handoff and an in-app Nexus companion window for free accounts with live download progress and automatic API key capture.
- **Steam Workshop** browsing and one-click subscribe/install are available for Workshop-enabled Steam games when you opt in to the optional Aurelia external Steam helper in Stores settings.
- Local `.zip`, `.7z` and `.rar` mod archives can be dropped several at once right into a game's mod list and organized into collapsible **mod groups**.

Use the **Collections** dropdown in the Mod Store header to filter by **All games** or any manual or smart collection, or toggle **Installed only** to focus purely on titles already on disk.

## Nexus Mods Collections

Open **Stores › Mods › Collections** or paste a Nexus collection URL directly:

- Inspect required and optional mods before downloading and check game version compatibility warnings up front.
- With **Nexus Premium**, downloads start automatically; with a free account, confirm each download on the desktop.
- When you already have mods installed, Irori places the collection into its own profile so you can toggle collections per profile cleanly. Removing a collection lets you keep mods shared with other profiles.

## Mod Tools (xEdit, BodySlide) and Sort with LOOT

Run external modding utilities such as **xEdit** or **BodySlide** directly with your game's active mods mounted, then save the generated files as a brand-new managed mod. Mod Tools work both on desktop and inside **Big Screen** (any interactive installer prompt finishes cleanly on desktop).

For supported Bethesda games, click **Sort with LOOT** to sort plugin load orders (`libloot`) without altering which mod wins when two archives replace the same loose file.

## Profiles, drag-and-drop load order and Config Editor

Each game opens with a dedicated Mod Store hero featuring **Play modded** and **Play vanilla** actions, profile switching (**Default**, custom named profiles and JSON export/import), full mod detail pages and **drag-and-drop load order**. Deleting an active profile cleanly loads the next profile's mods in the right order.

Mods with FOMOD packaging open an interactive step-by-step wizard right inside Irori, Bethesda games support `SFSE` and `F4SEVR` script extenders, and the split-pane **Config Editor** edits `.ini`, `.cfg`, `.json` and `.toml` files visually with `.irori-default` backups for 1-click resets.

## Non-destructive staging on Linux and Windows

Irori keeps every mod isolated in its own directory so your base game install stays clean:

- On Linux, Irori probes `fuse-overlayfs` mountability once (falling back cleanly to file-link mode on NixOS or containerized setups), keeps the base game folder clean and syncs Steam `user.reg` proxy DLLs automatically alongside non-Steam Wine `WINEDLLOVERRIDES`.
- On Steam launches, Irori waits for setup bootstrappers to hand off to the real game before unmounting mods.
- On Windows, cross-drive mod staging mirrors enabled layers once onto the game's volume (`.irori-mods/`) so every launch deploys through instant NTFS hard links while preserving in-place writes in `.written/`.

## Mod Hub and Mod Tools in Big Screen

Open the controller-driven **Mod Hub** inside **Big Screen** to browse and install mods from GameBanana, Thunderstore, Steam Workshop and Nexus Mods (with an in-app Nexus companion window and gamepad virtual pointer), launch Mod Tools, flip to **Vanilla**, cycle profiles or toggle individual mods from the couch.
