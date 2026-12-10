---
title: Install and play your itch.io games
seoTitle: 'itch.io launcher for Linux, macOS and Windows'
description: 'Log in to itch.io with an API key in Irori and install, update, sync playtime and play your games on Linux, macOS and Windows.'
summary: Paste your itch.io API key in Stores Hub to install, update and sync playtime automatically.
platforms: [linux, macos, windows]
order: 4
updated: 2026-12-08
related: [epic-games-on-linux, gog-on-linux, move-from-lutris]
---

itch.io is home to indie games, game jams and pay-what-you-want releases. Irori can install and
update the games you own there, on every system it runs on.

## 1. Open itch.io in Stores Hub

itch.io is enabled by default in Irori. Open **Stores › itch.io** directly from the Stores Hub
sidebar (you can hide or disable it anytime in Settings).

## 2. Log in with an API key

itch.io lets programs sign in with an API key. Create one at
[itch.io/user/settings/api-keys](https://itch.io/user/settings/api-keys) and paste it into
Irori. The key is kept with your other logins, encrypted, in Irori’s config folder. You can add
more than one itch.io account.

## 3. Install and play

Your purchases appear in the library. **Install** downloads the upload that fits your system,
and the download resumes if it is interrupted. Irori unpacks native Linux archives directly, runs
Windows setups inside a Wine or Proton prefix (automatically retrying skinned Inno Setup
installers with `mfc42` and falling back to `innoextract` if needed), and copies portable binaries
cleanly.

The program to start comes from the game’s `.itch.toml` when it has one, else from a search of
its folder (including extensionless Linux shebang launcher scripts). Windows-only games run
through Wine or Proton on Linux and macOS, and playtime syncs both ways.

## Updates

When a developer uploads a new build, the update shows on the Updates page. Updates unpack next
to the game and then swap folders, so a failed update leaves the old files in place.
