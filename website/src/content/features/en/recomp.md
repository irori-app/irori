---
title: Native PC ports and static recompilations
seoTitle: 'PC Recompilations and open-source ports via RecompLauncher in Irori'
description: 'Browse over 1,700 open-source PC ports, decompilations and static recompilations in Stores > Recomp, with SHA-256 checks and non-destructive BYOD setup.'
tag: Recomp
summary: Over 1,700 open-source ports, decompilations and static recompilations from GitHub, with verified downloads and BYOD asset setup.
icon: cpu
screen: recomp
order: 6
updated: 2026-12-01
related: [emulators, stores, playing]
highlights:
  - title: RecompLauncher catalog
    body: Browse 1,700+ open-source PC ports, decompilations and static recompilations grouped by console, engine and Steam Deck readiness.
  - title: Direct GitHub downloads
    body: Fetches releases straight from each project’s GitHub repository over web routes first, verified with SHA-256 digests.
  - title: Automatic Proton and Wine
    body: Native Linux builds run directly; Windows-only ports automatically launch through your configured Wine or Proton build.
  - title: Bring your own data
    body: Point Irori at your own ROM or game dump; it copies or links required assets without modifying or overwriting your original files.
  - title: Saves and mods preserved
    body: Uninstalling a port removes only the binary files Irori placed, keeping your saves, configs and custom mods intact.
  - title: One library entry
    body: Installed ports join your main library with cover art, playtime tracking, per-game settings and Big Picture support.
---

## A storefront for open-source PC ports

Under **Stores › Recomp**, Irori embeds the community-maintained [RecompLauncher](https://github.com/RecompLauncher) catalog directly inside the launcher. You can search and filter more than 1,700 native ports, reverse-engineered source ports, decompilations and static recompilations by console (Nintendo 64, GameCube, PlayStation, PlayStation 2, PlayStation 4, Xbox, Xbox 360, Switch and PC), native Linux availability or Steam Deck compatibility.

When several projects target the same game, Irori groups their versions on one card so you can inspect each project’s repository, release notes and platform builds before installing.

## Verified releases straight from GitHub

Irori downloads builds directly from each project’s upstream GitHub releases and checks their SHA-256 digests when available. Release discovery checks GitHub’s web routes before touching the REST API, so browsing the catalog and grabbing updates stays fast without hitting anonymous API rate limits.

On Linux, Irori prefers native builds whenever a project ships one. When a port only publishes a Windows build, Irori sets up its Wine or Proton launch configuration automatically so it starts from the library like any other game.

## Non-destructive BYOD setup

Irori never downloads or distributes copyrighted ROMs, ISOs or commercial game assets. Ports marked **Needs your copy** require files from a copy of the game you already own.

Point Irori at your ROM folders or select your dump when prompted. Irori validates the expected files and places or links them where the port looks for them without modifying your original copies.

## Clean updates and uninstalls

Every installed recompilation appears in your main library alongside your store and emulated games, with full playtime tracking, per-game overrides and Big Picture shelves. If you uninstall a port later, Irori removes only the files it installed and leaves your saves, configuration files and mods untouched on disk.
