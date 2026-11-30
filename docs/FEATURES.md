# Irori Features

This document holds the full feature reference alongside the concise overview in [README.md](../README.md). For platform paths and technical details, see [PLATFORMS.md](PLATFORMS.md).

## Stores, Library, and Deals

- Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io integration using built-in Rust store clients and a unified download queue (pause, resume, reordering, speed and remaining time, verification, delta updates, optional per-store install folders, and multiple accounts per store).
- Microsoft Store and PC Game Pass on Linux behind the Xbox integration toggle (experimental), using built-in `msixvc` and `msstore` support with Nexus Runtime (`xgameruntime.dll`) from the Wine manager.
- Xbox app and PC Game Pass detection on Windows when "Other launchers" is enabled, launching natively without extra sign-in.
- Steam integration reading local manifests and artwork across every Steam installation without requiring a login, plus optional Valve web sign-in or a personal Steam Web API key to include owned and Steam Family libraries, playtime tracking, Proton version selection (`CompatToolMapping`), launch option editing, and ProtonDB ratings.
- Friends status for Steam and Xbox (read only while the window is open, with no friend list support exposed by Epic, GOG, or Discord).
- Unified `Stores` destination in the main sidebar combining store accounts (`Sync all`, `Disconnect`, `Disconnect all`, opt-in fresh installs), external launchers, `Deals`, `News`, and `Recomp` in one view.
- Tabbed library (`All`, `Installed`, `Favorites`, `Recently added`) inside a connected topbar brand rail and sidebar (18 px default desktop scale), with a drag-to-reorder `Edit tabs` manager, per-tab saved visualization settings, Steam-style hybrid collections combining automatic tag and genre rules (showing `By tag` matches with quick exclude directly in the unified `Games` pane) with manual picks and exclusions (14 colors + custom color wheel, 64 curated icons with tag-based suggestions, and sidebar pinning), trimmed `Filters` popover, virtualized grid, sortable configurable list, and Focus views (`Alt+1` to `Alt+3`).
- Library usability touches including ProtonDB tier and Steam Deck Verified/Playable badges on covers and List view, optional time-of-day greeting, `On hover` artwork-first cover captions, a `Surprise me` shuffle card with cover art, score, tags, and synopsis, confidence-scored Steam/IGDB title matching, bulk metadata editing with one-click Undo, fuzzy search, multi-select batch actions (`Ctrl+click`, `Shift+click`, `Ctrl+A`), and unified multi-store entries that let you switch or split copies.
- Stores `Deals` tab with direct-only "Free to claim" games (official Epic Games, Steam, GOG, and itch.io claims), global search, regional filters, multi-currency historical low highlights, a persistent toggle to hide games you already own, ProtonDB compatibility ratings on deals, and optional GG.deals API key support with guided setup.
- Built-in `News` tab under `Stores` (toggleable in `Settings > General`) and on Steam-linked game pages with no API key or Steam login required: unified `My games` Steam patch notes feed (with BBCode rich text, hotfix expansion, direct launch/update, and mute with Undo), `Gaming news` RSS/Atom reader (five gaming-only English presets plus custom feed URLs, disk cache, pure-Rust on-demand Reader Mode, and infinite-scroll cover cards), and `Releases` highlighting Steam Weekly Releases (WIP).
- Lazy `Recomp` storefront tab under `Stores` (`Runner::Recomp`, powered by the open [RecompLauncher](https://recomplauncher.com) catalog with attribution in `Settings > About & System` and `THIRD-PARTY-NOTICES.md`, toggleable via `iroriRecomps` with optional `iroriRecompsCatalogUrl` override) for browsing and installing over 1,700 grouped native PC ports, decompilations, and static recompilations in one click: dynamically populated console origin filters, competing-port title grouping with version switcher, direct SHA-256 verified GitHub downloads, host-adaptive Linux/macOS/Windows presentation with automatic Proton/Wine binding, non-destructive BYOD ROM/ISO linking across shared emulator ROM folders (`iroriRomFolders`), Recomp-only backup folders (`iroriRecompSources`), or per-game one-off files, one-time first-run guidance for self-setup ports, and save/mod/texture-preserving uninstalls that never touch original ROMs.
- Sideloaded apps (`SideloadStore`) via the redesigned `Add game` dialog (side-by-side live cover/background preview, collapsible Compatibility summary, and full-width Environment variables field) or drag-and-drop for native executables, Windows programs, and web apps. Running Windows `.exe` or `.msi` installers (including Inno Setup repacks) inside a game's prefix automatically detects the newly installed executable when setup finishes (with an inline picker when multiple plausible binaries exist), infers clean titles from parent folders for `setup.exe`, and auto-fills cover, wide banner, and hero art via Steam store search, on-demand Web image search, local files, screenshots, or SteamGridDB (stored encrypted via OS credential storage).
- Optional metadata enrichment from IGDB (using your own Twitch app credentials, on demand when opening a game) and VNDB (anonymous, spoiler-filtered, explicit images excluded).
- One-click migration and import from Heroic, Lutris, Bottles, Faugus Launcher, and Playnite (on Windows), carrying over accounts, installs, settings, favourites, categories, and playtime.

<p align="center">
  <img src="screenshots/library-collections.webp" width="100%" alt="Irori's library showing custom tabs, a pinned Zombies hybrid collection, connected topbar brand rail, and multi-store game covers"><br>
  <sub><b>Tabbed library with pinned hybrid collections, connected topbar rail, and multi-store entries</b></sub>
</p>

<p align="center">
  <img src="screenshots/collection-creation.webp" width="75%" alt="New collection dialog showing a Souls collection with Souls-like tag automatically matching 16 games marked By tag, 14 colors, and 64 icons"><br>
  <sub><b>Hybrid collection builder combining automatic By tag matches and manual picks</b></sub>
</p>

<p align="center">
  <img src="screenshots/stores-launchers.webp" width="100%" alt="Unified Stores and Accounts page with GOG, Steam, Epic Games, Amazon Games, ZOOM Platform, Xbox, Sync all, and Disconnect controls"><br>
  <sub><b>Unified Stores and Accounts page with Sync all, Disconnect, and third-party launchers</b></sub>
</p>

<p align="center">
  <img src="screenshots/recomp.webp" width="100%" alt="PC Recompilations storefront powered by RecompLauncher showing over 1,700 grouped native ports, console filters, and featured titles"><br>
  <sub><b>PC Recompilations storefront (Recomp) powered by RecompLauncher</b></sub>
</p>

<p align="center">
  <img src="screenshots/news.webp" width="100%" alt="Built-in News hub showing unified My games patch notes, Gaming news RSS reader, and Releases tabs"><br>
  <sub><b>Built-in News hub with My games patch notes, RSS Reader Mode, and Steam Weekly Releases (WIP)</b></sub>
</p>

<p align="center">
  <img src="screenshots/deals.webp" width="100%" alt="Deals tab with direct-only Free to claim games, regional historical lows, hide-owned filter, GG.deals, and ProtonDB ratings"><br>
  <sub><b>Deals view with direct Free to claim games, historical lows, GG.deals, and ProtonDB ratings</b></sub>
</p>

## Launching, Tools, Mods, and Saves

- Redesigned two-column Desktop Game Page with a hero banner, compatibility badges, single-row action bar, 4-card summary strip (playtime, achievements, HowLongToBeat, star rating), unified Cinema trailer and screenshot gallery, bordered inspector cards, `News` tab, and gamepad shoulder-button tab switching.
- Centered install and modify modal displaying game cover, store icon, publisher, three storage cards (`Download`, `Space needed`, `Free after`), clickable saved library folders and local drives with usage bars, and technical options tucked inside "More options".
- Launch from library tiles, the game page, Global Search (`Ctrl+K`) and Quick Launcher (`Ctrl+Alt+K`) (indexing games, Settings pages, individual editable settings, and shell actions with relevance ranking and scope prefixes `,`, `>`, `#`, `play`), the system tray (including an optional Linux generic tray icon toggle), desktop shortcuts, Steam shortcuts (`irori steam-shortcuts` and "Add to Steam"), and `irori://` or `heroic://` URIs.
- Plain-language explanations for failed launches with one-click fixes, plus a unified `Settings > Logs` hub for current and previous app logs, recent game logs, and crash reports (with live search highlighting, severity filters, error jumping, duplicate collapsing, bottom context inspector, and automatic personal home-path redaction enabled by default).
- Per-game settings inheriting global defaults with explicit override indicators, launch presets, pre-launch scripts and companion programs, daily session timelines, 1 to 5 star ratings, screenshots, trailers, PCGamingWiki facts, hardware compatibility hints, and details tables.
- Per-game mod manager supporting in-app Nexus Mods search, Thunderstore `ror2mm://` installs, FOMOD installers, Bethesda plugin lists and script extender launches, Unreal Engine and nested-folder placement, and proxy DLL overrides. Mods are applied while the game runs and cleaned up afterward.
- Cloud saves for Epic Games and GOG, GOG Galaxy achievements, bidirectional playtime sync for Epic Games, GOG, and itch.io, EOS overlay toggle, ProtonDB, Steam Deck, anticheat, and HowLongToBeat lookups.
- Unified `Settings > Saves & backup` view with live clickable status cards for Ludusavi save backups (with one-click Ludusavi installation, looking directly inside each game's Wine or Proton prefix, and restore into active prefixes), automatic library backups (with CSV/JSON export and factory reset Danger zone), and cross-machine sync over a folder, WebDAV, or rclone.
- Linux `bubblewrap` sandbox to run untrusted games with network access blocked, the home folder hidden, or both.
- Discord Rich Presence, sleep inhibition while playing, hide-to-tray while playing, live filterable game logs, and automatic desktop screenshot and `gpu-screen-recorder` replay clip indexing.

<p align="center">
  <img src="screenshots/game-page.webp" width="100%" alt="Redesigned desktop Game Page with hero banner, compatibility badges, progress strip, unified trailer and screenshot gallery, HowLongToBeat, and installation details"><br>
  <sub><b>Redesigned desktop Game Page with hero banner, progress strip, Cinema media gallery, and inspector cards</b></sub>
</p>

## Downloads and Updates

- Single unified `Downloads` view covering active transfers, queued installs, game updates, component updates (Wine/Proton builds, DXVK, VKD3D-Proton, umu, anticheat runtimes, emulators, and RetroArch cores), a dedicated Irori app update banner (separate from "Update all", with copyable `apt`, `dnf`, and `pacman` commands for Linux system packages), offline files, and history.
- Direct HTTP/HTTPS link downloads (resumable multi-segment transfers with optional automatic archive extraction and one-click Library registration) and opt-in `.torrent` / `magnet:` downloads powered by on-demand `aria2c` (file selection preview, automatic stop at 100% with zero seeding) via `+ Add download`.
- Verified mid-file checkpointed resume (picking up cleanly across pauses and crashes instead of falling back to the last completed chunk), parallel-range single-file transfers, and dynamic live bandwidth limiting across Epic, GOG, Amazon, ZOOM, itch.io, and Xbox stores, plus "Download now" queue promotion, OS-native offline detection and auto-pause, post-download power actions, version pinning, metered-connection and active-hours controls, and an adaptive topbar downloads pill.

<p align="center">
  <img src="screenshots/downloads.webp" width="70%" alt="Add download dialog supporting direct HTTP/HTTPS links, magnet URIs, and local .torrent files with auto-extract and Add to library options"><br>
  <sub><b>Add download dialog for HTTP/HTTPS links, magnet URIs, and opt-in .torrent files</b></sub>
</p>

## Wine, Proton, Graphics, and Third-Party Launchers

- Wine manager on Linux (`Builds` and `Prefixes` views) with a top quick-controls strip (default runner selector, Linux Steam Proton sharing, and `-latest` auto-updates), responsive split-pane installed and downloadable build catalogs (`GE-Proton` including RTSP, `Proton-CachyOS`, `Proton-Wineland`, `DW-Proton`, `UMU-Proton`, `Proton-EM`, `Proton-Sarek`, `Wine-GE`, and `Kron4ek`), plus macOS builds (`Game-Porting-Toolkit`, `Wine-Crossover`, `Wine-Staging-macOS`, Rosetta support, and DLSS via MetalFX). Discovers system, Steam, Lutris, Bottles, CrossOver, and Whisky runtimes with origin filters and watched folder chips, registers manager Proton builds with Steam using stable names for `-latest`, auto-updates `-latest` builds with inline one-click rollback, and lists searchable prefixes with unused cleanup shortcuts and clickable game chips.
- Built-in toggles for gamescope, GameMode, DXVK/VKD3D-Proton version selection, DLSS/FSR/XeSS upgrades, 10 GB Mesa/NVIDIA shader cache sizing, NTSync, Wine DLL overrides, SDL controller support in Proton, unified FPS capping (`DXVK_CONFIG`, `VKD3D_FRAME_RATE`, and MangoHud) with `Late`/`Early` frame pacing, and Winetricks/Protontricks.
- Global (`Settings > In-game stats`) and per-game (`Inherit global`, `Custom`, `Disabled`) in-game performance HUD configuration for MangoHud on Linux and Metal HUD on macOS. On Linux, includes a pinned live preview (`Dark`, `Scene`, `Bright` backdrops, `Live test`, and preset cycle stepper), quick presets (`Minimal (FPS)`, `Horizontal`, `Balanced`, `Full`, `Custom`, `Custom Horizontal`), editable low and high FPS color thresholds, OpenGL `mangohud --dlsym` wrapping enabled by default (with per-game opt-out), truncated GPU/CPU labels with AMD Ryzen abbreviations, live in-game reload, in-game preset cycling via configurable shortcut, a color wheel picker with WCAG contrast warnings, a visual monitor position grid, keycap shortcuts with conflict alerts, bulk metric actions, and side-by-side Steam launch options with an interactive paste guide dialog.
- Dedicated `Replay` sub-tab in global defaults and per-game settings for `gpu-screen-recorder` clip capture.
- Linux GPU selection (`DRI_PRIME`, `MESA_VK_DEVICE_SELECT`, PRIME render offload), NVIDIA Smooth Motion, NVIDIA Reflex for Vulkan games, frame generation via `lsfg-vk` or MAKO, and Windows per-program GPU preference (`UserGpuPreferences`) or temporary device hiding.
- Third-party launcher prefix management for Battle.net, the EA app, Ubisoft Connect, and the Rockstar Games Launcher on Linux, plus confined Lutris install-script execution with consent previews and rollback.
- ReShade (including Steam games and taking over manual installs), RenoDX HDR, and per-game OptiScaler (under game `Performance` settings, with `Stable` and `Nightly` release channels, `Mesa (Auto)` with `FakeNVAPI`, `OptiPatcher`, proxy file selector, custom menu shortcut key, centered confirmation dialog before overwriting existing proxy DLLs, automatic Unity render API detection via `UnityPlayer.dll`, and Steam Windows build support on Linux), installed from official releases with SHA-256 hash tracking for clean removal.

<p align="center">
  <img src="screenshots/wine-manager.webp" width="100%" alt="Redesigned two-view Wine manager showing installed builds side by side with GE-Proton downloads, Steam linking, and one-click rollback"><br>
  <sub><b>Wine and Proton manager with side-by-side Builds, Steam linking, -latest auto-updates, and one-click rollback</b></sub>
</p>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="screenshots/mangohud.webp" width="100%" alt="Built-in MangoHud editor with pinned live preview, quick presets, FPS limit, and metric chips"><br>
      <sub><b>MangoHud editor with pinned live preview, editable FPS thresholds, and Steam paste guide</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="screenshots/optiscaler.webp" width="100%" alt="Per-game OptiScaler configuration with Stable/Nightly channel, Mesa Auto FakeNVAPI, proxy DLL selector, and OptiPatcher toggle"><br>
      <sub><b>OptiScaler with FakeNVAPI, OptiPatcher, and proxy DLL management</b></sub>
    </td>
  </tr>
</table>

## Emulators and ROMs

- Redesigned Emulators page featuring a top RetroArch banner with a direct `Cores` button, content-sized cards with system chips and overflow menus, a fully visible manual and experimental catalog while scrolling, direct download-page links, one-click missing emulator installation on the `Systems` tab, a redesigned side-by-side `RetroAchievements` setup view, and custom user-defined emulators.
- Managed downloads and side-by-side versions from official project releases for RetroArch, DuckStation, PCSX2, PPSSPP, melonDS, mGBA, Azahar, Flycast, Gopher64, Vita3K, DOSBox Staging, and other engines, plus one-click user-scope Linux Flathub installs and uninstalls (Dolphin, ScummVM, GZDoom, MAME, M64Py, DeSmuME, and Ryujinx) and EmuDeck / RetroDECK / `Games/ROMs` folder discovery.
- Built-in DOOM system with automatic recognition of standalone `IWAD` files (DOOM, DOOM II, Heretic, Hexen, Freedoom) kept separate from `PWAD` mods and Nintendo Wii `.wad` channels, backed by built-in UZDoom and GZDoom support and LaunchBox cover lookups.
- Local eXo game collections (`eXoDOS`, `eXoWin3x`, `eXoScummVM`, and `eXoDemoscene`): auto-discovers collections already on disk, reads LaunchBox XML metadata and local artwork/screenshots, adds Windows 3.x as a built-in system for DOSBox Staging, unpacks and removes locally archived `.zip` games without touching the archive, translates `dosbox.conf` cleanly into Irori's cache, and offers an opt-in per-game toggle in `Play with...` to run eXo's own launch script.
- Watched ROM folders with filename-based system, region, and revision detection (excluding `.tar.*` archives while preserving `.iso.gz` PS2 discs), BIOS verification before launch, RetroAchievements tracking, and opt-in regional box art from the LaunchBox Games Database.

<p align="center">
  <img src="screenshots/emulators.webp" width="95%" alt="Emulators page with RetroArch banner and Cores button, managed downloads, and Linux Flathub one-click installs"><br>
  <sub><b>Emulators page with RetroArch core manager, managed downloads, and one-click Linux Flathub installs</b></sub>
</p>

## Big Picture, Stats, and Customization

- Full controller interface (`Ctrl+Shift+B` or holding Guide) with a redesigned tabbed 10-foot Game Page (`Overview & Media`, `Achievements`, `Compatibility`, `Details` cycled with `LB` / `RB`), a 2-step controller-first welcome flow (live D-pad language switching, controller glyph guide, and 1-click ROM folder import), controller-navigable empty state, eight themes, six layouts, a theme editor with undo/redo, hotplug support, battery indicators, TV scaling up to 200%, automatic activation in Steam Deck Game Mode, reliable refocus on exit (including Linux KDE Wayland), and power/session controls.
- 2D desktop controller navigation with column focus zones, 2D card grids, and `LB` / `RB` tab switching across Library, Stores, Emulators, Gaming news, Game Pages, and Settings, paired with a redesigned Controller settings view, direct physical button remapping, and a guided 17-button spotlight calibration wizard with automatic front and top-edge controller diagrams.
- In-game overlay (opened with Guide or configurable chords, including `Back + Start` on Windows) with microphone, controller, volume, frame limiter, replay clip, and `Mark this moment` controls, plus live in-game achievement unlock toasts.
- Play status tracking, age ratings (ESRB, PEGI, USK, CERO, ClassInd, GRAC, ACB), game modes (`mode:coop`, `mode:local`), Stats dashboards (`Overview`, `Journeys`, `Backlog`, `Discoveries`, `Album`, `Journal`, and `Year in review`), daily session charts, and play journals linked to screenshots.
- Rebuilt Getting Started guide and 4-step opt-in desktop onboarding with automatic OS language detection, OS-adapted feature overview, unified game sources (launcher imports, opt-in Steam and store connections, detected ROMs and eXo folders), auto-detected install drives with free space, a Guided Tour, and a dismissible sidebar Getting Started checklist.
- Redesigned Settings (`General`, `Controller`, `Game defaults`, `In-game stats`, `Appearance` with pinned live preview, `Storage` with drive filters, collapsible treemap, and centralized `Free up space` cache cleanup, `Saves & backup`, `Advanced`, `Logs`, and unified `About & System`) with no collapsed "More options" disclosures, complete coverage across all 19 live-switchable interface languages, system theme and accent tracking (KDE Plasma, COSMIC, Omarchy, pywal, wallust, matugen, and `appearance.json` overrides), Sunshine/Apollo streaming sync, mouse Back/Forward navigation, and one-click UI scaling (`Ctrl++`, `Ctrl+-`, `Ctrl+0`).

<p align="center">
  <img src="screenshots/stats.webp" width="100%" alt="Personal Stats page with playtime summary, goals, achievements, daily chart, and top games"><br>
  <sub><b>Personal Stats dashboard with playtime, goals, achievements, daily chart, and top games</b></sub>
</p>

<p align="center">
  <img src="../website/public/screenshots/bigpicture-handheld.webp" width="75%" alt="Big Picture mode on a handheld">
</p>
