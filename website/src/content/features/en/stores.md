---
title: Fourteen PC stores, Deals, News, Mods and Recomp in one hub
seoTitle: 'Epic Games, GOG, Amazon, Steam, Game Jolt, PSN, RomM, itch.io and Deals in one launcher'
description: 'Manage 14 PC stores including Epic, GOG, Steam, Game Jolt, PSN, RomM and Game Pass in a Stores Hub with silent Steam startup, collections, Deals and Mods.'
tag: Stores
summary: Native Rust store protocols in a Stores Hub with global store priority, silent Steam startup, Steam collections, Game Jolt, PSN, RomM, Deals, News and Mods.
icon: store
screen: accounts
flow: stores
order: 2
updated: 2026-12-16
related: [library, mods, deals]
highlights:
  - title: Built-in Rust protocols
    body: Epic Games, GOG and Amazon Games run natively inside Irori with no legendary, gogdl or nile to install or break.
  - title: Silent Steam startup and collections
    body: Start Steam silently to the tray when launching Steam games, import Steam Favorites and collections and sync playtime automatically.
  - title: Game Jolt, PSN and RomM
    body: Connect opt-in Game Jolt (multi-account), read-only PlayStation Network (PS4/PS5 trophies) or self-hosted RomM with per-platform folders.
  - title: Global store priority
    body: Drag connected stores into priority order so uninstalled grouped copies open your preferred storefront first.
  - title: Multi-account switching
    body: Star default accounts across Epic, GOG, Amazon, ZOOM, itch.io and Game Jolt, filter by account and auto-switch Steam cleanly.
  - title: Third-party launchers and Game Pass
    body: Choose custom Wine prefix folders before setup, auto-sync Heroic store installs, and run PC Game Pass on Linux.
---

## Built in, not bolted on

Most launchers for Epic Games, GOG and Amazon Games drive separate command-line tools behind the scenes. Irori compiles Rust ports of the parts of legendary, gogdl and nile it needs straight into the launcher, so installs, checkpointed downloads, updates and cloud saves work without external store helpers.

| Store | What Irori does |
| --- | --- |
| Epic Games | Library, install, update, repair, move, import, cloud saves, EOS overlay and EGL sync |
| GOG | Library, install, import, native Linux installers, cloud saves, GOG Galaxy presence, achievements, playtime, private branches and REDmod |
| Amazon Games | Library, install, update and repair from Amazon’s signed manifests |
| ZOOM Platform | Library, installs and offline Run Installer support, opt-in in Settings |
| itch.io | Enabled by default; sign in with an API key to install, update, play and sync playtime |
| Game Jolt | Opt-in integration with multi-account support, followed/playlist filters and native downloads |
| Steam | Installed games with no sign-in, silent Steam startup to tray, Favorites and collections import, playtime sync, Windows Steam bottles on macOS and optional Aurelia Workshop |
| Battle.net, EA app, Ubisoft Connect, Rockstar | Set up once in a default or custom Wine prefix (or natively on Windows) with event-driven detection; Ubisoft also lists owned uninstalled games with Install and Uninstall |
| Microsoft Store and PC Game Pass | On Linux, native library, installs, updates, user store ID keys and Nexus Runtime play; on Windows, Xbox app detection and one-click launch |
| PlayStation Network | Opt-in read-only source via NPSSO cookie importing played PS4 and PS5 games, playtime, last-played dates and trophies |
| RomM | Opt-in self-hosted ROM server via Client API Token with official RomM branding, manual platform sync, per-platform install folders and zero startup network requests |

## Master-detail Stores Hub

The unified **Stores** top bar puts **Stores**, **Deals**, **News**, **Recomp** and **Mods** on one row. Inside **Stores**, a master-detail layout pairs your connected stores on the left with equal-height **Accounts** and **Install folder** cards on the right.

Set a **global store priority list** by dragging connected stores into your preferred order whenever you own an uninstalled, unplayed game in multiple places. Per-store options live right where you expect them: configure **EOS Overlay** and **EGL Sync** inside **Stores › Epic Games**, tune **GOG Galaxy** and privacy inside **Stores › GOG.com**, pick custom Wine prefix folders before setting up third-party launchers, and open the collapsed **Import from other launchers** drawer whenever you want to bring in Heroic (with 15-minute auto-sync covering Epic, GOG, Amazon, ZOOM and sideloaded installs), Lutris, Bottles, Faugus Launcher or Playnite.

## Multi-account switching

Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io and Game Jolt each support multiple signed-in accounts inside one library. Click the star on any account card to mark your default account, switch accounts from the compact picker beside **Play** or **Install** on shared games (hidden on single-account games), and filter the whole Library by account whenever a store has two or more signed-in accounts.

For Steam, a clickable **Setup auto-switch** pill and **Open Steam** dialog guide multi-account switching cleanly across Windows, macOS and Linux, updating both `registry.vdf` (`AutoLoginUser`) and newer `loginusers.vdf` (`AutoLogin`) keys automatically.

## Sign-in privacy and browser handoff

Store logins open in Irori’s small optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and finish without manual token copying. When the helper is not installed, Irori opens your system browser instead. Credentials are encrypted with `AES-256-GCM` using a key stored in your OS keyring.

Clicking **Open store**, a game’s **Store page** link or **Claim** in Deals opens in your default OS browser so your existing sessions and payment methods work normally.

## Steam

Installed Steam games load from Steam’s local manifests and artwork with zero login required, detecting Windows libraries from both `config/libraryfolders.vdf` and the Windows Registry and noticing newly installed titles automatically without a manual refresh. To list owned games without signing in, Irori can read your library once from the running Steam client (explaining the temporary access and closing it afterward), or you can sign in via QR code or Steam Guard to include owned and Steam Family titles, recent activity times and online friends status.

Play hands off to Steam with your launch options and tracks the running game process until it exits. Enable **Start Steam silently** inside **Stores › Steam** to launch Steam directly to the system tray without popping up its main window, import your **Steam Favorites and collections** into Irori in one click (or via `irori import-steam-collections`), and keep playtime in sync automatically or on demand with **Sync playtime**. On Linux, per-game settings pick which Proton build Steam uses (reporting Proton builds accurately as Windows titles) and share GE-Proton builds from Irori’s Wine Manager. On macOS, you can also scan, install and launch Windows-only Steam games through Windows Steam bottles in CrossOver, Whisky, an Irori Wine prefix or a custom prefix.

For Steam Workshop items and optional Aurelia launches, an opt-in **Aurelia** external Steam helper integration (turned off by default and never bundled, auto-discovered on `PATH`) verifies its session health, provides an in-app **QR code sign-in** flow so Steam passwords never enter Irori, unlocks Workshop browsing and one-click subscribe/install, and supports per-game Aurelia Steam modes (**Automatic**, **Run with host Steam**, **Standalone**, **Steam in Wine**) with full wrapper, environment variable, GameMode and argument passthrough.

## RomM (self-hosted)

Connect a self-hosted **RomM** server as an opt-in library source from **Stores Hub** using your server URL and Client API Token (HTTPS anywhere, plain HTTP restricted to loopback/LAN unless opted in, with OS trust store TLS and optional TOFU SHA-256 certificate pinning). Pick which platforms to import, map them to Irori’s 67 systems, set per-platform install folders and click **Sync** whenever you want to refresh. Synced titles appear as uninstalled emulated games with their covers and descriptions, install through Irori’s download queue straight into your ROM folder, and launch with your chosen emulator, BIOS checks and RetroAchievements. RomM never makes background or startup network requests.

## PlayStation Network

Connect **PlayStation Network** as an opt-in, read-only library source inside **Stores** using your PlayStation NPSSO cookie. Irori imports your played PS4 and PS5 games along with their playtime, last-played dates and trophies so your console history sits right beside your PC library and Stats.

## itch.io

itch.io is enabled by default in Irori. Sign in with your itch.io API key from the Stores Hub, and Irori downloads the matching build for your OS, unpacks archives, finds the executable and syncs playtime both ways.

## Battle.net, EA app, Ubisoft Connect and Rockstar

Irori never stores credentials for these launchers. The Stores Hub installs each launcher once inside its own Wine prefix on Linux or macOS (letting you choose a custom prefix folder before setup) or detects it natively on Windows using the vendor’s official installer. Event-driven file watchers pick up newly installed, updated or removed games automatically without clicking **Look for games**. Ubisoft Connect also lists owned titles before installation with cover art and direct **Install** and **Uninstall** actions; Battle.net, EA app and Rockstar list installed games.

## Microsoft Store and PC Game Pass

On Linux, enable the experimental Xbox integration in **Settings › General › Integrations** and sign in with your Microsoft account to browse, install and update owned Microsoft Store games and PC Game Pass titles through Irori’s unified download queue. Games decrypt only for the session and run via the open-source Nexus Runtime from the Wine Manager, with collection timestamps, Microsoft Store user store ID keys, cached package registration and offline PC activation supported.

On Windows, games installed by the Xbox app or Microsoft Store appear automatically with art and install size and launch natively. An optional Xbox account works on any OS to sync playtime, achievements and PC play history.

## GitHub API token for release checks

Checking Wine, Proton, DXVK, emulators, graphics tools, Ludusavi and Irori updates can hit GitHub’s 60-request-per-hour unauthenticated limit. Add an optional personal **GitHub API token** in **Settings** (stored encrypted like store tokens) to raise release-check limits automatically.
