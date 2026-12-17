---
title: Downloads and updates in one queue
seoTitle: 'Game download manager with resume, delta updates, HTTPS links, torrents and Cloud Debrid'
description: 'Download store games in checkpointed chunks, add HTTP/HTTPS links, zero-seeding torrents or Cloud Debrid from the top bar, and update tools in one queue.'
tag: Downloads
summary: Store installs, updates, direct HTTP/HTTPS links, zero-seeding torrents and optional Cloud Debrid with checkpointed resume and auto-extract.
icon: download
screen: downloads
flow: downloads
order: 13
updated: 2026-12-16
related: [stores, wine, performance]
highlights:
  - title: Checkpointed parallel resume
    body: Multi-chunk store installs and parallel-range transfers save verified mid-file checkpoints across pauses or crashes.
  - title: One-click Add download
    body: Click the idle top-bar Downloads pill to paste an HTTP/HTTPS link, magnet URI or .torrent file right away.
  - title: Zero-seeding BitTorrent and Cloud Debrid
    body: Opt-in local aria2c stops at 100% with zero seeding, and optional Cloud Debrid supports Real-Debrid, TorBox and AllDebrid.
  - title: Auto-extract and library import
    body: Unpack .zip, .7z and .rar archives automatically, optionally trash the archive and register the game in your library.
  - title: Unified game and tool updates
    body: Track store patches, Wine and Proton builds, DXVK, emulators, RetroArch cores and Irori app updates in one place.
  - title: Live telemetry and scheduling
    body: Watch tabular speed charts, ETA and drive free space, set live bandwidth caps and skip metered networks.
---

## One queue for installs, updates and direct links

The **Downloads** screen combines active transfers, queued store installs, available game patches, Wine and emulator component updates, offline files and download history in one compact view. Watch live transfer rates with tabular telemetry formatting, peak and average throughput, ETA and remaining disk space after the queue finishes, while compact progress pills stay visible in the sidebar and top bar.

When no transfers or updates are waiting, clicking the top-bar Downloads pill opens **+ Add download** directly so you can drop in a web link without extra navigation; when updates are ready, clicking the pill takes you straight to **Downloads**.

Store downloads run across parallel streams with verified mid-file checkpoints across Epic Games (including v3/v4 chunk header headroom), GOG, Amazon Games (including 0-byte manifest files), ZOOM Platform, itch.io and Xbox, so pausing, losing internet (with OS-native offline auto-pause) or restarting Irori picks up right where it left off. Adjust live bandwidth limits on the fly, promote any item with **Download now** or schedule a post-download power action.

## Direct HTTP/HTTPS, .torrent, magnet and Cloud Debrid

Click **+ Add download** to paste any direct HTTP or HTTPS link, drop a local `.torrent` file or paste a `magnet:` URI. Opt-in BitTorrent transfers run through local `aria2c` with a file selection preview and automatic stop at 100% (`seed-time=0`, `seed-ratio=0.0`) so nothing seeds in the background.

If you use a debrid service, optional **Cloud Debrid** integration supports **Real-Debrid**, **TorBox** and **AllDebrid** with encrypted API keys so supported magnets and host links resolve into direct HTTPS transfers inside the same queue.

Right inside the dialog, toggle **Auto-extract archives** (`.zip`, `.7z`, `.rar`), **Trash archive after** to save disk space and **Add to library** so finished downloads register straight into your library.

## Updates for games and managed tools

Available updates for store games, Wine and Proton builds, DXVK, VKD3D-Proton, DXVK-NVAPI, umu, anticheat runtimes, emulators and RetroArch cores appear in the same **Downloads** queue. Game updates fetch only changed chunks, and you can pin a version, pause updates for a title or roll back a Wine build in one click.

Automatic update checks respect active hours and metered connections where your OS reports them, and a failed store check keeps your previous list intact instead of wiping it.

## Repair, move and import

**Repair** checks every file against the store manifest and fetches only missing or damaged blocks. Games move cleanly across drives, and existing installs or offline GOG and ZOOM installers can be imported or run through **Run Installer** instead of downloading again.

## Updating Irori itself

Irori shows its own updates in a dedicated banner separate from **Update all**. On `--user` quick installs and AppImages, Irori downloads and applies updates in-app with automatic rollback. On Linux repository installs (`apt`, `dnf`, `zypper`, `pacman`) and Flatpak, **Update in terminal** opens your terminal with the exact upgrade command; Homebrew and Scoop show their update command too.
