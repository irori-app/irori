---
title: Fourteen PC stores, Deals, News, Mods and Recomp in one hub
seoTitle: 'Direct Battle.net, Epic, GOG, Amazon, Steam, Xbox, PSN, RomM, itch.io and Deals in one launcher'
description: 'Manage 14 PC stores including direct Battle.net installs, Epic, GOG, Steam, Xbox/Microsoft Store, TapTap PC, PSN and RomM with Source priority and bulk metadata.'
tag: Stores
summary: Native Rust store protocols, direct Battle.net installs without the official launcher, Xbox/Microsoft Store on Windows, TapTap PC, Source priority and RomM.
icon: store
screen: accounts
flow: stores
order: 2
updated: 2026-12-28
related: [library, mods, deals]
highlights:
  - title: Built-in Rust protocols and direct Battle.net
    body: Epic Games, GOG, Amazon Games and supported Battle.net games install, update and repair directly inside Irori without running external store launchers.
  - title: Xbox and Microsoft Store on Windows and Linux
    body: Import installed Xbox and PC Game Pass titles (plus Add game > Microsoft Store) on Windows, and run localized Game Pass titles with add-ons on Linux.
  - title: Source priority and bulk metadata fill
    body: Drag Steam, GameDB, LaunchBox and Lutris into preferred metadata order so Irori fills only missing artwork and details across single or selected games.
  - title: Silent Steam startup and collections
    body: Start Steam silently to the tray when launching Steam games, import Steam Favorites and collections and save launch options alongside Proton versions.
  - title: TapTap PC, Flatpak by name and per-install store pick
    body: Discover TapTap PC (CN) installs, add Linux Flatpak apps by name, launch Epic-owned Ubisoft titles directly and pick a store copy per install.
  - title: Game Jolt, PSN and RomM
    body: Connect opt-in Game Jolt (multi-account), read-only PlayStation Network (PS4/PS5 trophies) or self-hosted RomM with per-platform folders and multi-disc preservation.
---

## Built in, not bolted on

Most launchers for Epic Games, GOG and Amazon Games drive separate command-line tools behind the scenes. Irori compiles Rust ports of the parts of legendary, gogdl and nile it needs straight into the launcher, and adds direct Battle.net support, so installs, checkpointed downloads, updates and cloud saves work without external store helpers.

| Store | What Irori does |
| --- | --- |
| Epic Games | Library, install, update, repair, move, import, cloud saves, EOS overlay, EGL sync and direct Ubisoft Connect launch for Ubisoft titles |
| GOG | Library, install, offline installer import, native Linux installers, cloud saves, GOG Galaxy presence, achievements, playtime, rate-limit backoff and REDmod |
| Amazon Games | Library, install, update and repair from Amazon's signed manifests |
| Battle.net | Direct install, update, repair, language/optional component selection, friends status and launch for supported titles without downloading the official app (plus auto-detect and launcher fallback where required) |
| ZOOM Platform | Library, installs and offline Run Installer support, opt-in in Settings |
| itch.io | Enabled by default; sign in with an API key to install, update, play and sync playtime |
| Game Jolt | Opt-in integration with multi-account support, followed/playlist filters and native downloads |
| Steam | Installed games with no sign-in, silent Steam startup to tray, Favorites and collections import, playtime sync, Windows Steam bottles on macOS and optional Aurelia Workshop |
| EA app, Ubisoft Connect, Rockstar, TapTap PC | Set up in a default or custom Wine prefix (or natively on Windows) with event-driven detection; Ubisoft lists owned uninstalled games and TapTap PC (CN) installs are auto-detected |
| Microsoft Store and PC Game Pass | On Windows, auto-detect installed Xbox and PC Game Pass games plus Add game > Microsoft Store; on Linux, native library, installs, localized achievements, add-on loading and Nexus Runtime play |
| PlayStation Network | Opt-in read-only source via NPSSO cookie importing played PS4 and PS5 games, playtime, last-played dates and trophies |
| RomM | Opt-in self-hosted ROM server via Client API Token with manual platform sync, per-platform install folders, preserved folder/disc filenames and zero startup network requests |

## Direct Battle.net without the official launcher

Connect **Battle.net** directly under **Connect a store** in **Stores Hub** to install, update, repair and launch supported Battle.net titles inside Irori without installing the official Battle.net client. Already have *World of Warcraft* or another supported game on disk? Let Irori discover it, press **Play** and sign in inside the game. Choose game languages and optional components, view online Battle.net friends, and follow clear guidance for titles that require automatic sign-in or the official launcher.

## Master-detail Stores Hub and Source priority

The unified **Stores** top bar puts **Stores**, **Deals**, **News**, **Recomp** and **Mods** on one row. Inside **Stores**, a master-detail layout pairs your connected stores on the left with equal-height **Accounts** and **Install folder** cards on the right.

Set a **global store priority list** by dragging connected stores into your preferred order whenever you own an uninstalled, unplayed game in multiple places, or choose a specific store copy just for one install without changing your default preference. Under **Source priority**, drag metadata providers (Steam, GameDB, LaunchBox, Lutris and IGDB) into the order you prefer: when a store supplies a description but no cover or release date, Irori keeps what it has and fills only the missing fields from your next enabled source. Select multiple existing games at once to fill missing artwork and details in bulk while respecting covers you removed intentionally.

## Multi-account switching and Flatpak apps

Epic Games, GOG, Amazon Games, ZOOM Platform, itch.io and Game Jolt each support multiple signed-in accounts inside one library. Click the star on any account card to mark your default account, switch accounts from the compact picker beside **Play** or **Install** on shared games, and filter the whole Library by account whenever a store has two or more signed-in accounts.

On Linux, you can also add installed **Flatpak** applications by name and tell Irori which process to track when a game uses a separate launcher so playtime stays accurate.

## Sign-in privacy and browser handoff

Store logins open in Irori's small optional `irori-sign-in` helper window (WebKitGTK on Linux, WKWebView on macOS, WebView2 on Windows) and finish without manual token copying. When the helper is not installed or a sign-in page fails to load on Windows or Linux, Irori falls back to opening your system browser cleanly. Credentials are encrypted with `AES-256-GCM` using a key stored in your OS keyring.

## Steam

Installed Steam games load from Steam's local manifests and artwork with zero login required, detecting Windows libraries from both `config/libraryfolders.vdf` and the Windows Registry. Enable **Start Steam silently** inside **Stores › Steam** to launch Steam directly to the system tray, import your **Steam Favorites and collections** in one click (or via `irori import-steam-collections`), and save Steam launch options and Proton versions together.

For Steam Workshop items and optional Aurelia launches, the opt-in **Aurelia** external Steam helper installs games inside your Steam library by default (while still finding installs from the old 1.6.8 folder), supports in-app **QR code sign-in**, unlocks Workshop browsing and one-click subscribe/install, and waits for the actual game process to start before managing mod lifecycle.

## Xbox, Microsoft Store and PC Game Pass

On Windows, installed Xbox and PC Game Pass titles appear in your library automatically with cover art and install size, and **Add game › Microsoft Store** lets you bring in other installed Store apps.

On Linux, enable the experimental Xbox integration in **Settings › General › Integrations** to browse, install and update owned Microsoft Store games and PC Game Pass titles through Irori's unified download queue, with localized achievements and add-on detection for supported games.

## RomM, PlayStation Network, itch.io and GitHub token

- **RomM**: connect your self-hosted server via Client API Token with per-platform install folders, preserved folder filenames and multi-disc safety, and restore removed RomM titles from **Stores › RomM**.
- **PlayStation Network**: opt-in read-only import of played PS4 and PS5 games, playtime and trophies via NPSSO cookie.
- **itch.io**: enabled by default with API key login, OS-matched downloads and two-way playtime sync.
- **GitHub API token**: add an optional encrypted personal token in **Settings** to avoid GitHub's 60-request-per-hour unauthenticated limit when checking Wine, emulator, graphics tool and Irori updates.
