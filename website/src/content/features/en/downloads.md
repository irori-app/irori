---
title: Downloads and updates in one queue
seoTitle: 'Game download manager with resume, delta updates, HTTPS links and torrents'
description: 'Download store games in verified parallel chunks, add direct HTTP/HTTPS links or .torrent and magnet files, and update games and tools on one Downloads page.'
tag: Downloads
summary: Store installs, updates, direct HTTP/HTTPS links and torrents with verified checkpoints, live speed graph and auto-extract.
icon: download
screen: downloads
order: 11
updated: 2026-12-01
related: [stores, wine, performance]
highlights:
  - title: Parallel and checkpointed
    body: Downloads run across parallel range streams with verified mid-file checkpoints so interrupted jobs pick up cleanly.
  - title: Direct links and torrents
    body: Click + Add download to fetch HTTP/HTTPS archives, .torrent files or magnet links (via aria2c with zero seeding).
  - title: Auto-extract and import
    body: Unpack .zip, .7z and .rar archives automatically, optionally trash the archive and scan the game into your library.
  - title: Unified Downloads and updates
    body: Store installs, game patches, Wine and Proton builds, DXVK, emulators, cores and Irori updates share one compact screen.
  - title: Live rate and storage graph
    body: Watch live transfer speed, peak and average throughput, ETA and free disk space after the queue finishes.
  - title: Updates on your terms
    body: Schedule automatic updates, avoid metered networks and launch Update in terminal for Linux repo installs.
---

## One queue for installs, updates and direct links

The **Downloads** screen combines active transfers, queued installs and available updates in one compact view. Watch live transfer rates, peak and average throughput, estimated time remaining and free disk space after the queue finishes, while a compact progress indicator stays visible in the sidebar and title bar as you browse other pages.

Store downloads run in parallel range streams with verified mid-file checkpoints, so pausing, losing your network connection or restarting Irori resumes cleanly without re-downloading finished data. Reorder the queue, pause all transfers, or tell Irori to stay awake until the queue completes.

## Direct HTTP/HTTPS, .torrent and magnet downloads

Click **+ Add download** to paste any direct HTTP or HTTPS link, drop a local `.torrent` file or paste a `magnet:` URI. BitTorrent transfers use `aria2c` configured with zero seeding (`seed-time=0`, `seed-ratio=0.0`).

Right inside the dialog, toggle **Auto-extract archives** (`.zip`, `.7z`, `.rar`), **Trash archive after** to reclaim disk space, and **Add to library** so finished downloads are scanned straight into your library.

## Updates for games and managed tools

Available updates for your store games, Wine and Proton builds, DXVK, VKD3D-Proton, DXVK-NVAPI, umu, anticheat runtimes, emulators, RetroArch cores and Irori appear directly in **Downloads**. Game updates fetch only what changed between versions, and you can skip a version, pause updates for a title or roll back a Wine build that broke a game.

Automatic updates can keep to the hours you set and, where the system reports it, stay off metered connections. A store whose update check fails keeps its previous state instead of clearing the list.

## Repair, move and import

Repair checks every file of a game against the store’s manifest and downloads only what is missing or damaged. Games can move cleanly to another drive, and existing installs from another launcher or a folder of GOG installers can be imported instead of downloaded again.

## Updating Irori itself

Where Irori is installed via `--user` quick install or AppImage, it handles in-app updates with automatic rollback. When installed from a Linux repository (`apt`, `dnf`, `zypper`, `pacman`), **Update in terminal** opens your terminal with the exact package manager upgrade command; Homebrew and Scoop installs show their update command too.
