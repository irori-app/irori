---
title: One library for every game you own
seoTitle: 'Unified game library for Epic, GOG, Steam and more'
description: 'Put 13 stores, ROMs and PC recompilations in one library with Focus mode, playtime cards, review score sorting, Viewer mode and global store priority.'
tag: Library
summary: Every store, ROMs, PC recompilations and added games in one grid with revamped Focus mode, playtime cards and Viewer mode.
icon: library
screen: library
flow: library-focus
order: 1
updated: 2026-12-08
related: [stores, emulators, recomp]
highlights:
  - title: Revamped Focus mode and Related games
    body: Switch the Focus sidebar between Covers and a compact 2- or 3-line List, with Capsule Bento details, inline screenshots and overhauled Related games.
  - title: Playtime cards and review sorting
    body: See per-game playtime right on grid cards, sort by Metacritic, OpenCritic or IGDB with 1-click bulk fetch, or sort by Recent activity.
  - title: Global store priority
    body: Drag connected stores into your preferred order so multi-store grouped copies open the exact copy you want first.
  - title: Viewer mode and Ctrl+H hidden toggle
    body: Browse and organize in read-only Viewer mode without launch/install buttons, and toggle hidden games with Ctrl+H or the command palette.
  - title: Hybrid By tag collections
    body: Mix automatic rules (store, tags, play status, mode, HLTB length) with manual picks and exclusions, 64 icons and live hex colors.
  - title: Batch actions and one-click imports
    body: Select many games at once to install, hide or add to Steam, and import Heroic, Lutris, Bottles, Faugus or Playnite libraries.
---

## Everything in one place

Irori gathers your **Epic Games**, **GOG**, **Amazon Games**, **ZOOM Platform** and **itch.io** libraries, your **Steam** games, your **PlayStation Network** played PS4 and PS5 history (opt-in, read-only), your emulated ROMs, installed **PC recompilations**, local eXo preservation packs and anything you add yourself into one fast library. Games from Battle.net, the EA app, Ubisoft Connect and the Rockstar Games Launcher join automatically as they install or update. On Linux your Microsoft Store and PC Game Pass games join once you sign in, and on Windows the games installed by the Xbox app appear automatically.

Each game keeps one page with its playtime, last session, settings, art, mods and launch logs, whichever store it came from.

## One entry per game

A game you own on more than one store shows up once with a grouped copy badge. Set your full **global store priority list** by dragging stores into order on the Stores page so uninstalled, unplayed grouped copies always open your preferred store first. Picking a copy on the game page or library drawer still remembers your per-game choice across restarts, and each copy keeps its own playtime and achievements. Irori matches copies by title only across different stores, and you can combine or separate copies yourself or turn grouping off.

## Command bar, Focus mode, sorting and Viewer mode

Search is fuzzy, so "moth carto" finds *The Moth Cartographer*, and you can start typing anywhere in the grid or list. An edge-to-edge translucent library header holds your top collection tabs (**All**, **Installed**, **Favorites** and custom tabs, all unlockable and reorderable in the revamped **Edit tabs** popover) with micro-badge counts and an optional sidebar **Recent** toggle.

Played games display their total playtime right below the title on grid cards under any sort order (keeping unplayed cards clean). Inside the **Sort & Group** popover:

- Pick **Score** to sort strictly by **Any**, **Metacritic**, **OpenCritic** or **IGDB** (with missing scores always last), harvest local cached scores immediately or trigger a rate-limited, cancellable 1-click bulk fetch banner with ETA, and see a dedicated **Score** column in List view.
- Pick **Recent activity** (under **More options** on desktop and the Sort chip in Big Picture) to order games using Steam-style recent activity combining last played and purchase/import dates.

Right beside **Filters**, **Surprise me** (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>G</kbd>) prefetches HowLongToBeat, critic scores, tags and live compatibility in parallel while the reel spins, accompanied by synthesized slot sound effects and a persistent **Mute** toggle. Collapsible filter sections keep long lists tidy, active filters appear as removable chips, and an account filter appears automatically whenever a store has two or more signed-in accounts.

Open the unified **Display** popover to switch between **Grid**, sortable **List** and revamped **Focus** views (<kbd>Alt</kbd> <kbd>1</kbd> to <kbd>3</kbd>) and tune **Layout**, **Cards**, **Backdrop** and **Window glass** live. In **Focus mode**, switch the left sidebar between **Covers** and a resizable compact **2-line** or **3-line List**, search and filter directly from the Focus sidebar header, and browse a **Capsule Bento** game details pane with an inline screenshot strip, expandable trailer and overhauled single-row **Related games**.

Need to browse or showcase your catalog without accidentally launching or removing anything? Turn on **Viewer mode** in **Settings › General › Library** or from the command palette to hide Play, Install, Update, Repair, Uninstall and shortcut controls across the UI. Press <kbd>Ctrl</kbd> <kbd>H</kbd> (<kbd>Cmd</kbd> <kbd>H</kbd> on macOS) or use the command palette (<kbd>Ctrl</kbd> <kbd>K</kbd>) to toggle hidden games at any time.

## Collections that fill themselves

Collections hold manual picks, automatic rules or both through hybrid **By tag** collections. Rules match store, tags, game mode, play status, age rating, installed state, playtime, last played, HowLongToBeat length, system, another collection or a search, with quick exclusion buttons when you want to leave games out. Pick from 64 categorized icons with live badge previews and 14 preset colors plus a live hex color wheel, pin collections to the sidebar or header tabs, and every non-empty custom collection gets its own shelf on Big Picture’s horizontal rail.

## Many games at once

<kbd>Ctrl</kbd>-click, <kbd>Shift</kbd>-click or <kbd>Ctrl</kbd> <kbd>A</kbd> selects multiple games in a frosted bulk action dock so you can install, uninstall, hide, categorize, edit metadata (with Undo) or add them to Steam together. Pressing <kbd>Delete</kbd> removes added games and ROMs from the library without touching ROM files on disk.

## Game modes and age ratings

Games carry single-player, co-op, split-screen, local and online tags from Steam, GOG and PCGamingWiki. Filter or group by them, search with `mode:coop`, and correct a game’s modes yourself when store data is incomplete.

Age ratings (ESRB, PEGI, USK, CERO, ClassInd, GRAC, ACB and more) show on each game’s page using your regional board with content descriptors, and a library filter keeps the grid within the age threshold you choose.

## Your own games, installers and art

Click the **+ Add game** split button (or drag and drop a folder, shortcut or binary onto the library) to add native programs, Windows `.exe` or `.msi` installers, portable Windows games (creating and initializing a Wine prefix right inside **Add game** before choosing the executable), emulated ROMs or browser games. When you run a standalone Windows setup file inside a prefix, Irori scans the installed folder afterward, skips uninstallers and crash handlers, identifies the game executable (or offers a quick picker), infers clean titles from parent folders, and fills cover and hero art from Steam, Web search, local files or encrypted SteamGridDB credentials.

With your own free Twitch app, opt-in IGDB lookups enrich missing descriptions, genres, dates and screenshots on demand; anonymous VNDB lookups do the same for visual novels with spoilers and explicit artwork filtered out. Libraries from Heroic (with 15-minute auto-sync covering Epic, GOG, Amazon, ZOOM and sideloaded installs), Lutris, Bottles, Faugus Launcher and Playnite (on Windows) import in one click.

## Your colors, your size

On KDE Plasma, COSMIC and Omarchy Irori follows your desktop theme; elsewhere it adopts your system accent color. Optional wallpaper color sync works with pywal, wallust and matugen, and `appearance.json` lets you layer custom colors live. Press <kbd>Ctrl</kbd> with <kbd>+</kbd>, <kbd>-</kbd> or <kbd>0</kbd> to scale the interface cleanly.

## Built for big libraries

Every long list in Irori is virtualized so only visible covers exist in memory. Cover art is decoded once into disk thumbnails inside a bounded GPU cache, and filtered or sorted views rebuild only when inputs change, keeping scrolling smooth at thousands of games.
