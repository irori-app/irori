---
title: Twelve stores, deals, news, mods and Recomp in one hub
seoTitle: 'Epic Games, GOG, Amazon, ZOOM, itch.io, Steam and Deals in one launcher'
description: 'Manage Epic, GOG, Amazon, ZOOM, itch.io, Steam and Game Pass in a master-detail Stores Hub with multi-account switching, Deals, News, Recomp and Mods.'
tag: Stores
summary: Native Rust store protocols in a master-detail Stores Hub with multi-account switching, Deals, News, Recomp and Mods.
icon: store
screen: accounts
order: 2
updated: 2026-12-03
related: [library, mods, deals]
highlights:
  - title: Built-in Rust protocols
    body: Epic Games, GOG and Amazon Games run natively inside Irori with no legendary, gogdl or nile to install or break.
  - title: Master-detail Stores Hub
    body: Manage accounts, default stars, install folders, Epic EOS/EGL and GOG Galaxy settings from one organized screen.
  - title: Multi-account switching
    body: Star default accounts, filter the library by account and switch accounts beside Play on shared games.
  - title: Cloud saves and playtime sync
    body: Sync Epic and GOG cloud saves with conflict prompts, plus two-way playtime sync for Epic, GOG and itch.io.
  - title: Steam with auto-switch setup
    body: Read local Steam installs without logging in, or add full owned libraries, Family games and guided account switching.
  - title: Third-party launchers and Game Pass
    body: Event-driven watchers for Ubisoft, Battle.net, EA and Rockstar, plus PC Game Pass installs on Linux.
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
| Steam | Installed games with no sign-in; full owned and Family library from the client or login; Proton version per game on Linux |
| Battle.net, EA app, Ubisoft Connect, Rockstar | Set up once in an isolated Wine prefix (or natively on Windows) with event-driven detection; Ubisoft also lists owned uninstalled games with Install and Uninstall |
| Microsoft Store and PC Game Pass | On Linux, native library, installs, updates and Nexus Runtime play; on Windows, Xbox app detection and one-click launch |

## Master-detail Stores Hub

The unified **Stores** top bar puts **Stores**, **Deals**, **News**, **Recomp** and **Mods** on one row. Inside **Stores**, a master-detail layout pairs your connected stores on the left with equal-height **Accounts** and **Install folder** cards on the right.

Star your primary store (**Set as primary store**) to pick which store opens first when you own an uninstalled game in multiple places. Per-store options live right where you expect them: configure **EOS Overlay** and **EGL Sync** inside **Stores › Epic Games**, tune **GOG Galaxy** and privacy inside **Stores › GOG.com**, and open the collapsed **Import from other launchers** drawer whenever you want to bring in Heroic, Lutris, Bottles, Faugus Launcher or Playnite.

## Multi-account switching

Epic Games, GOG, Amazon Games, ZOOM Platform and itch.io each support multiple signed-in accounts inside one library. Click the star on any account card to mark your default account, switch accounts from the compact capsule picker beside **Play** or **Install** on shared games (hidden on single-account games), and filter the whole Library by account whenever a store has two or more signed-in accounts.

For Steam, a clickable **Setup auto-switch** pill and **Open Steam** dialog guide multi-account switching cleanly.

## Sign-in privacy and browser handoff

Store logins open in Irori’s small optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and finish without manual token copying. When the helper is not installed, Irori opens your system browser instead. Credentials are encrypted with `AES-256-GCM` using a key stored in your OS keyring.

Clicking **Open store**, a game’s **Store page** link or **Claim** in Deals opens in your default OS browser so your existing sessions and payment methods work normally.

## Steam

Installed Steam games load from Steam’s local manifests and artwork with zero login required. To list owned games without signing in, Irori can read your library once from the running Steam client (explaining the temporary access and closing it afterward), or you can sign in via QR code or Steam Guard to include owned and Steam Family titles plus online friends status.

Play hands off to Steam with your launch options and tracks the running game process until it exits. On Linux, per-game settings pick which Proton build Steam uses, including GE-Proton builds shared from Irori’s Wine Manager.

## itch.io

itch.io is enabled by default in Irori. Sign in with your itch.io API key from the Stores Hub, and Irori downloads the matching build for your OS, unpacks archives, finds the executable and syncs playtime both ways.

## Battle.net, EA app, Ubisoft Connect and Rockstar

Irori never stores credentials for these launchers. The Stores Hub installs each launcher once inside its own Wine prefix on Linux (or detects it natively on Windows) using the vendor’s official installer. Event-driven file watchers pick up newly installed, updated or removed games automatically without clicking **Look for games**. Ubisoft Connect also lists owned titles before installation with cover art and direct **Install** and **Uninstall** actions; Battle.net, EA app and Rockstar list installed games.

## Microsoft Store and PC Game Pass

On Linux, enable the experimental Xbox integration in **Settings › General › Integrations** and sign in with your Microsoft account to browse, install and update owned Microsoft Store games and PC Game Pass titles through Irori’s unified download queue. Games decrypt only for the session and run via the open-source Nexus Runtime from the Wine Manager, with offline PC activation supported.

On Windows, games installed by the Xbox app or Microsoft Store appear automatically with art and install size and launch natively. An optional Xbox account works on any OS to sync playtime, achievements and PC play history.
