# Irori Features

This document holds the full feature reference alongside the overview in [README.md](../README.md). For platform paths and technical details, see [PLATFORMS.md](PLATFORMS.md).

## Stores, Library, and Deals

- Epic Games, GOG, Amazon Games, ZOOM Platform, and itch.io integration using built-in Rust store clients and a unified download queue (pause, resume, reordering, speed and remaining time, verification, delta updates, optional per-store install folders, multiple accounts per store, locating existing installs, and running downloaded offline installers directly from a store game's install dialog in its Wine prefix or natively on Windows with automatic folder detection and registration).
- Microsoft Store and PC Game Pass on Linux behind the Xbox integration toggle (experimental), using built-in `msixvc` and `msstore` support with Nexus Runtime (`xgameruntime.dll`) from the Wine manager.
- Xbox app and PC Game Pass detection on Windows when "Other launchers" is enabled, launching natively without extra sign-in.
- Steam integration reading local manifests and artwork across every Steam installation without requiring a login, plus optional Valve web sign-in or a personal Steam Web API key to include owned and Steam Family libraries, playtime tracking, Proton version selection (`CompatToolMapping`), launch option editing, and ProtonDB ratings.
- Friends status for Steam and Xbox (read only while the window is open, with no friend list support exposed by Epic, GOG, or Discord).
- Unified `Stores` destination in the main sidebar with a compact capsule header combining a master-detail Stores Hub (`Sync all`, `Disconnect`, `Disconnect all`, 1-click default account star, Steam auto-switch setup pill, per-store Epic EOS/EGL and GOG Galaxy settings, opt-in fresh installs, and a collapsed drawer for undetected launcher importers), external launchers, `Deals`, `News`, `Recomp`, and `Mods` on one row. Clicking `Open store`, `Claim`, or `Store page` opens directly in your default OS browser so you stay signed in.
- Compact capsule-tabbed library (`All`, `Installed`, `Favorites`, `Recently added`) inside a connected topbar brand rail and sidebar (18 px default desktop scale), with inline removable filter chips beside `Filters`, a drag-to-reorder `Edit tabs` manager, a `Display` popover (`Continue`, `Favourites`, or `Off` at the top of the page, capping `Continue playing` at 5 proportional cards on wide screens, plus Focus `Covers per row`), Steam-style hybrid collections combining automatic tag and genre rules (`By tag` matches with quick exclude in the `Games` pane) with manual picks and exclusions (14 colors + custom color wheel, 64 curated icons, and sidebar pinning), virtualized grid, sortable configurable list, and Focus views (`Alt+1` to `Alt+3`).
- Library touches including ProtonDB tier and Steam Deck Verified/Playable badges on covers and List view, `On hover` artwork-first cover captions, a `Surprise me` shuffle card with cover art, score, tags, and synopsis, confidence-scored Steam/IGDB title matching, bulk metadata editing with one-click Undo, fuzzy search, multi-select batch actions (`Ctrl+click`, `Shift+click`, `Ctrl+A`), and unified multi-store entries that let you switch or split copies.
- Stores `Deals` tab with a single-row `Free to claim` shelf with capsule `Claim` buttons (official Epic Games, Steam, GOG, and itch.io claims opening in your default browser), top 5 store capsule tabs (`Steam`, `GOG`, `Epic`, `GMG`, `Fanatical`) plus additional official partner stores (`Gamesplanet`, `Ubisoft Store`, `GamersGate`, `GameBillet`, `WinGameStore`, `IndieGala`, `Humble`, `AllYouPlay`, `DreamGame`) with a persistent `Stores` menu to hide or show any store, global search, regional filters, accurate per-card historical low badges and quick filter, a persistent toggle to hide games you already own, ProtonDB compatibility ratings on deals, and optional GG.deals API key support with guided setup.
- Built-in `News` tab under `Stores` (toggleable in `Settings > General`) and on Steam-linked game pages with no API key or Steam login required: unified `My games` Steam patch notes feed (BBCode rich text, inline images and 2-column galleries, inline YouTube HLS and MP4/WebM video playback with a centered theater view and one-click `yt-dlp` installation, hotfix expansion, direct launch/update, and mute with Undo), `Gaming news` RSS/Atom reader (five gaming-only English presets plus custom feed URLs, disk cache, pure-Rust Reader Mode with pinned top navigation bar and stripped site chrome, and infinite-scroll cover cards), and `Releases` highlighting major upcoming PC titles and Early Access `1.0` graduations across a searchable 37-day window.
- Lazy `Recomp` storefront tab under `Stores` (`Runner::Recomp`, powered by the open [RecompLauncher](https://recomplauncher.com) catalog with attribution in `Settings > About & System` and `THIRD-PARTY-NOTICES.md`, toggleable via `iroriRecomps` with optional `iroriRecompsCatalogUrl` override) for browsing and installing over 1,700 grouped native PC ports, decompilations, and static recompilations in one click: dynamically populated console origin filters, competing-port title grouping with version switcher, direct SHA-256 verified GitHub downloads (resolving uncounted GitHub web release routes before falling back to the API), host-adaptive Linux/macOS/Windows presentation with automatic Proton/Wine binding, non-destructive BYOD ROM/ISO linking across shared emulator ROM folders (`iroriRomFolders`), Recomp-only backup folders (`iroriRecompSources`), or per-game one-off files, one-time first-run guidance for self-setup ports, and save/mod/texture-preserving uninstalls that never touch original ROMs.
- Sideloaded apps (`SideloadStore`) via the `Add game` dialog (side-by-side live cover/background preview, collapsible Compatibility summary, and full-width Environment variables field) or drag-and-drop for native executables, Windows programs, and web apps. Running Windows `.exe` or `.msi` installers (including Inno Setup repacks) inside a game's prefix detects the newly installed executable when setup finishes (with an inline picker when multiple plausible binaries exist), infers clean titles from parent folders for `setup.exe`, and auto-fills cover, wide banner, and hero art via Steam store search, on-demand Web image search, local files, screenshots, or SteamGridDB (stored encrypted via OS credential storage).
- Optional metadata enrichment from IGDB (using your own Twitch app credentials, on demand when opening a game) and VNDB (anonymous, spoiler-filtered, explicit images excluded).
- One-click migration and import from Heroic, Lutris, Bottles, Faugus Launcher, and Playnite (on Windows), carrying over accounts, installs, settings, favourites, categories, and playtime.

<p align="center">
  <img src="screenshots/library-collections.webp" width="100%" alt="Irori library showing installed games across multiple stores, compact capsule collection tabs, pinned sidebar collections, and connected topbar rail"><br>
  <sub><b>Compact capsule-tabbed library with pinned hybrid collections, connected topbar rail, and multi-store entries</b></sub>
</p>

<p align="center">
  <img src="screenshots/collection-creation.webp" width="70%" alt="New collection dialog for Action RPG matching 64 games automatically with By tag badges, 14 colors, and 64 icons"><br>
  <sub><b>Hybrid collection builder combining automatic By tag matches and manual picks</b></sub>
</p>

<p align="center">
  <img src="screenshots/stores-launchers.webp" width="100%" alt="Unified Stores page with compact capsule header, connected store summary, Sync all, Disconnect all, Open store buttons, and third-party launchers"><br>
  <sub><b>Unified Stores page with compact capsule header, Sync all, Disconnect, and third-party launchers</b></sub>
</p>

<p align="center">
  <img src="screenshots/recomp.webp" width="100%" alt="PC Recompilations storefront powered by RecompLauncher inside the compact Stores capsule header, showing console filters and grouped native PC ports"><br>
  <sub><b>PC Recompilations storefront (Recomp) powered by RecompLauncher</b></sub>
</p>

<p align="center">
  <img src="screenshots/news.webp" width="100%" alt="Stores News hub playing an embedded YouTube devlog inline inside a Steam announcement"><br>
  <sub><b>Built-in News hub with inline YouTube and MP4 playback, RSS Reader Mode, and game patch notes</b></sub>
</p>

<p align="center">
  <img src="screenshots/news-video-theater.webp" width="100%" alt="Embedded YouTube video expanded into the centered News theater view over a dimmed blurred backdrop"><br>
  <sub><b>Centered News theater video view over a dimmed blurred backdrop</b></sub>
</p>

<p align="center">
  <img src="screenshots/news-releases.webp" width="100%" alt="Stores News Releases calendar showing upcoming PC releases and Early Access 1.0 graduation badges"><br>
  <sub><b>Steam Releases calendar with upcoming launches and Early Access 1.0 graduation badges</b></sub>
</p>

<p align="center">
  <img src="screenshots/deals.webp" width="100%" alt="Deals tab under the compact Stores capsule header showing direct-only Free to claim games, regional historical lows, hide-owned filter, GG.deals, and ProtonDB ratings"><br>
  <sub><b>Deals view with direct Free to claim games, historical lows, GG.deals, and ProtonDB ratings</b></sub>
</p>

## Launching, Tools, Mods, and Saves

- Fluid two-column Desktop Game Page adapting from compact laptops to ultrawide displays (`2560x1080` and `3440x1440`), pairing a hero banner, compatibility badges, single-row action bar with a scrollable grouped `More actions` menu (`Wine`, `Shortcuts`, and `Copies` submenus), 4-card summary strip (playtime, achievements, integrated segmented HowLongToBeat bar, and star rating), adaptive Cinema trailer and screenshot gallery, bordered inspector cards, capsule info tabs (`About`, `Achievements`, `Compatibility`, `Requirements`, `News`, `Mods`), and gamepad shoulder-button tab switching.
- Centered install and modify modal displaying game cover, store icon, publisher, three storage cards (`Download`, `Space needed`, `Free after`), clickable saved library folders and local drives with usage bars, and technical options tucked inside "More options".
- Launch from library tiles, the game page, Global Search (`Ctrl+K`) and Quick Launcher (`Ctrl+Alt+K`) (indexing games, Settings pages, individual editable settings, and shell actions with relevance ranking and scope prefixes `,`, `>`, `#`, `play`), the system tray (with a unified `Off`, `Show`, `Generic`, and `Silhouette` tray icon selector), desktop shortcuts, Steam shortcuts (`irori steam-shortcuts` and "Add to Steam"), and `irori://` or `heroic://` URIs.
- Plain-language explanations for failed launches with one-click missing dependency installation (VC++ runtimes, DirectX, .NET Framework and .NET Desktop, Media Foundation, OpenAL, WebView2, Wine fonts, native Linux `.so` package hints, and Windows redistributable links), persistent deduplicated crash notification toasts with direct "Install & retry", Easy/Raw game log viewer modes with collapsible launch summaries, jump-to-evidence links, sanitized bug report copying, and a unified `Settings > Logs` hub for current and previous app logs, recent game logs, and crash reports (with live search highlighting, severity filters, error jumping, duplicate collapsing, bottom context inspector, and personal home-path redaction enabled by default).
- First-launch preparation without starting the game (`Prepare for first launch` via a one-time first-launch prompt on `Play` that stays available if a launch crashes and disappears after a clean run, plus the Play chevron, `More actions`, Big Picture, and install completion notifications): prefetches store and runtime dependencies while online during install or update (GOG redistributables, Amazon SDK, `umu-run`, DXVK/VKD3D archives, and anticheat runtimes), runs Wine/Proton prefix setup and store redistributables on demand with per-prefix locking, per-step timeouts, automatic `Start when ready` handoff if you press Play while preparing, and one-click discovery and installation of bundled redistributables (VC++, DirectX, UE4 prerequisites, OpenAL, PhysX) matched via PE static and delay-load imports or confined `installscript.vdf` hints for itch.io, ZOOM, and sideloaded games.
- Per-game settings inheriting global defaults with explicit override indicators, launch presets, pre-launch scripts and companion programs, daily session timelines, 1 to 5 star ratings, screenshots, trailers, PCGamingWiki facts, hardware compatibility hints, and details tables.
- Unified PC Mod Store (`Stores > Mods`, toggleable via `iroriModStore`, plus quick controller-first `Game Settings > Mods` in Big Picture and desktop) aggregating Thunderstore, GameBanana (zero API key), and Nexus Mods (personal API key + automatic `nxm://` handoff) with standardized one-click `Download` buttons, "My installed games" filtering, side detail sheets, mod profiles (`Default`, custom, `Play Vanilla`, JSON export/import), per-file conflict exclusion without deleting files, one-click update checks, Undo toasts on removal, a section-grouped visual Config Editor (`.ini`, `.cfg`, `.json`, `.toml` with `.irori-default` backup and per-key or full reset), FOMOD installers, Bethesda plugin lists, and automatic Steam `user.reg` proxy DLL syncing alongside non-Steam Wine `WINEDLLOVERRIDES`.
- Cloud saves for Epic Games and GOG, GOG Galaxy achievements, bidirectional playtime sync for Epic Games, GOG, and itch.io, EOS overlay toggle, ProtonDB, Steam Deck, anticheat, and HowLongToBeat lookups.
- Unified `Settings > Saves & backup` view with live clickable status cards for Ludusavi save backups (with one-click Ludusavi installation on Linux x86_64, Apple Silicon macOS, and Windows, looking inside each game's Wine or Proton prefix, and restore into active prefixes), automatic library backups (with CSV/JSON export and factory reset Danger zone), and cross-machine sync over a folder, WebDAV, or rclone.
- Linux `bubblewrap` sandbox (preserving NixOS `buildFHSEnv` `/.host-etc` and `/run/current-system` mounts plus symlinked Proton tools) to run untrusted games with network access blocked, the home folder hidden, or both.
- Discord Rich Presence, sleep inhibition while playing, hide-to-tray while playing, live filterable game logs, and automatic desktop screenshot and `gpu-screen-recorder` replay clip indexing.

<p align="center">
  <img src="screenshots/game-page.webp" width="100%" alt="Fluid desktop Game Page on an ultrawide monitor showing Dead Island 2 with hero art, compatibility badges, integrated HowLongToBeat KPI bar, multi-column trailers and screenshots, capsule tabs, and inspector cards"><br>
  <sub><b>Fluid desktop Game Page with integrated HowLongToBeat KPI bar, capsule tabs, and adaptive Cinema media rail</b></sub>
</p>

<p align="center">
  <img src="screenshots/game-more-actions.webp" width="75%" alt="Scrollable More actions dropdown on Dead Island 2 showing grouped Copies submenu, save backups, Protontricks, and Store page"><br>
  <sub><b>Scrollable More actions dropdown with grouped Wine, Shortcuts, and Copies submenus</b></sub>
</p>

<p align="center">
  <img src="screenshots/saves-ludusavi.webp" width="80%" alt="Settings Saves and backup page showing Game saves, Library backup, and Sync cards with the one-click Install Ludusavi button"><br>
  <sub><b>Saves and backup hub with one-click Ludusavi installation</b></sub>
</p>

## Downloads and Updates

- Compact single-row `Downloads` header and unified queue covering active transfers, queued installs, game updates, component updates (Wine/Proton builds, DXVK, VKD3D-Proton, umu, anticheat runtimes, emulators, and RetroArch cores), a dedicated Irori app update banner (separate from "Update all", with daily update checks and one-click `Update in terminal` for `apt`, `dnf`, `zypper`, `pacman`, and Flatpak installs on Linux), offline files, and history.
- Direct HTTP/HTTPS link downloads (resumable multi-segment transfers with optional automatic archive extraction and one-click Library registration) and opt-in `.torrent` / `magnet:` downloads powered by on-demand `aria2c` (file selection preview, automatic stop at 100% with zero seeding) via `+ Add download`.
- Verified mid-file checkpointed resume (picking up across pauses and crashes instead of falling back to the last completed chunk), parallel-range single-file transfers, and dynamic live bandwidth limiting across Epic, GOG, Amazon, ZOOM, itch.io, and Xbox stores, plus "Download now" queue promotion, OS-native offline detection and auto-pause, post-download power actions, version pinning, metered-connection and active-hours controls, and an adaptive topbar downloads pill.

<p align="center">
  <img src="screenshots/downloads-add.webp" width="68%" alt="Add download dialog with a direct HTTPS link pasted, disk free space bar, Auto-extract archives, Trash archive after, and Add to library toggles"><br>
  <sub><b>Add download dialog for direct HTTP/HTTPS links, magnet URIs, and opt-in .torrent files</b></sub>
</p>

<p align="center">
  <img src="screenshots/downloads.webp" width="100%" alt="Active Downloads screen showing live transfer rate chart, storage free space bar, progress bar with ETA, and compact sidebar and topbar progress indicators"><br>
  <sub><b>Live Downloads view with transfer rate chart, disk space bar, and compact controls</b></sub>
</p>

## Wine, Proton, Graphics, and Third-Party Launchers

- Wine manager on Linux (`Builds` and `Prefixes` views) with a top quick-controls strip (default runner selector, Linux Steam Proton sharing, `-latest` auto-updates, and `Folders & options` shortcut), responsive split-pane installed and downloadable build catalogs (`GE-Proton` including RTSP, `Proton-CachyOS`, `Proton-Wineland`, `DW-Proton`, `UMU-Proton`, `Proton-EM`, `Proton-Sarek`, `Wine-GE`, and `Kron4ek`), plus macOS builds (`Game-Porting-Toolkit`, `Wine-Crossover`, `Wine-Staging-macOS`, Rosetta support, and DLSS via MetalFX). Discovers system, Steam, Lutris, Bottles, CrossOver, and Whisky runtimes with origin filters and watched folder chips, registers manager Proton builds with Steam using stable names for `-latest`, auto-updates `-latest` builds with inline one-click rollback, and lists searchable prefixes with unused cleanup shortcuts and clickable game chips.
- Built-in toggles for gamescope, GameMode, DXVK/VKD3D-Proton version selection, DLSS/FSR/XeSS upgrades, 10 GB Mesa/NVIDIA shader cache sizing, NTSync, Wine DLL overrides, SDL controller support in Proton, unified FPS capping (`DXVK_CONFIG`, `VKD3D_FRAME_RATE`, and MangoHud) with `Late`/`Early` frame pacing, and Winetricks/Protontricks.
- Global (`Settings > In-game stats`) and per-game (`Inherit global`, `Custom`, `Disabled`) in-game performance HUD configuration for MangoHud on Linux and Metal HUD on macOS. On Linux, includes capsule sub-tabs (`Metrics`, `Layout & shortcuts`, `Colors & hardware`), a pinned live preview (`Dark`, `Scene`, `Bright` backdrops, `Live test`, and preset cycle stepper), quick presets (`Minimal (FPS)`, `Horizontal`, `Balanced`, `Full`, `Custom`, `Custom Horizontal`), editable low and high FPS color thresholds, OpenGL `mangohud --dlsym` wrapping enabled by default (with per-game opt-out), truncated GPU/CPU labels with AMD Ryzen abbreviations, live in-game reload, in-game preset cycling via configurable shortcut, a color wheel picker with WCAG contrast warnings, a visual monitor position grid, keycap shortcuts with conflict alerts, bulk metric actions, and side-by-side Steam launch options with an interactive paste guide dialog.
- Dedicated `Replay` sub-tab in global defaults and per-game settings for `gpu-screen-recorder` clip capture.
- Linux GPU selection (`DRI_PRIME`, `MESA_VK_DEVICE_SELECT`, PRIME render offload), NVIDIA Smooth Motion, NVIDIA Reflex for Vulkan games, frame generation via `lsfg-vk` or MAKO, and Windows per-program GPU preference (`UserGpuPreferences`) or temporary device hiding.
- Third-party launcher prefix management for Battle.net, the EA app, Ubisoft Connect, and the Rockstar Games Launcher on Linux (with automatic event-driven game detection, plus uninstalled owned library listing and launcher-delegated install/uninstall for Ubisoft Connect), alongside confined Lutris install-script execution with consent previews and rollback.
- ReShade (including Steam games and taking over manual installs), RenoDX HDR, and a dedicated per-game `OptiScaler` capsule sub-tab under game `Performance` (`Performance`, `OptiScaler`, `Replay`, with `Stable` and `Nightly` release channels, `Mesa (Auto)` with `FakeNVAPI`, `OptiPatcher`, proxy file selector, custom menu shortcut key, centered confirmation dialog before overwriting existing proxy DLLs, automatic Unity render API detection via `UnityPlayer.dll`, and Steam Windows build support on Linux), installed from official releases with SHA-256 hash tracking for clean removal.

<p align="center">
  <img src="screenshots/wine-manager.webp" width="90%" alt="Two-view Wine manager showing installed builds side by side with GE-Proton downloads, Steam linking, Folders and options shortcut, and one-click rollback"><br>
  <sub><b>Wine and Proton manager with side-by-side Builds, Steam linking, -latest auto-updates, and one-click rollback</b></sub>
</p>

<table>
  <tr>
    <td width="50%" align="center" valign="top">
      <img src="screenshots/mangohud.webp" width="100%" alt="Built-in MangoHud editor with pinned live preview, quick presets, FPS limit, and capsule sub-tabs"><br>
      <sub><b>MangoHud editor with pinned live preview, capsule sub-tabs, and editable FPS thresholds</b></sub>
    </td>
    <td width="50%" align="center" valign="top">
      <img src="screenshots/optiscaler.webp" width="100%" alt="Dedicated OptiScaler capsule sub-tab under Dead Island 2 Performance settings showing Stable channel, Mesa Auto FakeNVAPI, proxy file selector, and OptiPatcher"><br>
      <sub><b>Dedicated per-game OptiScaler sub-tab with FakeNVAPI, OptiPatcher, and proxy DLL management</b></sub>
    </td>
  </tr>
</table>

## Emulators and ROMs

- Unified visual `Emulators` showcase displaying all 35 consoles and retro computers with bundled vector platform logos, manufacturer and ready-state filters, search across consoles and engines, and a focused launcher-picker modal per platform for one-click downloads, RetroArch cores, default switching, BIOS checks, and ROM folder discovery, plus quick hero dialogs for `Installed` emulators, RetroArch `Cores`, and `RetroAchievements`.
- Managed downloads and side-by-side versions from official project releases for RetroArch, DuckStation, PCSX2, PPSSPP, melonDS, mGBA, Azahar, Flycast, Gopher64, Vita3K, DOSBox Staging, DOSBox-X, 86Box, GSplus, DREAMM, Gargoyle, and other engines, plus one-click user-scope Linux Flathub installs and uninstalls (Dolphin, ScummVM, DOSBox-X, 86Box, Gargoyle, GZDoom, MAME, M64Py, DeSmuME, and Ryujinx) and EmuDeck / RetroDECK / `Games/ROMs` folder discovery.
- Built-in DOOM system with automatic recognition of standalone `IWAD` files (DOOM, DOOM II, Heretic, Hexen, Freedoom) kept separate from `PWAD` mods and Nintendo Wii `.wad` channels, backed by built-in UZDoom and GZDoom support and LaunchBox cover lookups.
- Local eXo game collections (`eXoDOS`, `eXoWin3x`, `eXoWin9x`, `eXoScummVM`, `eXoDemoscene`, `eXoAppleIIGS`, `eXoDREAMM`, `eXoIF`, and `Retro Learning Pack`): auto-discovers collections already on disk (including selecting a parent `eXo/` folder), reads LaunchBox XML metadata and local artwork/screenshots, adds Windows 3.x, Windows 9x, Apple IIGS, DREAMM, and Interactive Fiction as built-in systems, unpacks and removes locally archived `.zip` games without touching the archive, prepares per-game configs in Irori's cache (DOSBox Staging, DOSBox-X, 86Box, and GSplus `-cfg`), resolves DREAMM directories and Gargoyle story files, and offers an opt-in per-game toggle in `Play with...` to run eXo's own launch script.
- Watched ROM folders with filename-based system, region, and revision detection (excluding `.tar.*` archives while preserving `.iso.gz` PS2 discs), BIOS verification before launch, RetroAchievements tracking, and opt-in regional box art from the LaunchBox Games Database.

<p align="center">
  <img src="screenshots/emulators.webp" width="90%" alt="Emulators page with capsule tabs, RetroArch banner and Cores button, managed downloads, and Linux Flathub one-click installs"><br>
  <sub><b>Emulators page with capsule tabs, RetroArch core manager, managed downloads, and Linux Flathub installs</b></sub>
</p>

## Big Picture, Stats, and Customization

- Full controller interface (`Ctrl+Shift+B` or holding Guide) with a translucent `LB / Home / Library / RB` top bar, a horizontal Home collection rail displaying all non-empty custom collections with their icons and colors, an input-aware docked controller virtual keyboard (OSK) with Alpha and Symbols layers for live search (`Y` filters the active Home collection or full Library; `Start` opens Menu), a tabbed 10-foot Game Details page (`Overview & Media` with collection pills, three KPI tiles, and side-by-side 16:9 preview and synopsis, plus `Achievements`, `Compatibility`, and `Details` cycled with `LB`/`RB`), a 2-step controller-first welcome flow, eight themes, six layouts, a theme editor with undo/redo, hotplug support, battery indicators, TV scaling up to 200%, automatic activation in Steam Deck Game Mode, reliable refocus on exit, and power/session controls.
- 2D desktop controller navigation with column focus zones, 2D card grids, and `LB`/`RB` tab switching across Library, Stores, Emulators, Gaming news, Game Pages, and Settings, paired with Controller settings organized into `Controller`, `Big Picture`, and `In-game overlay` capsule sub-tabs, direct physical button remapping, and a guided 17-button spotlight calibration wizard with automatic front and top-edge controller diagrams.
- In-game overlay (opened with Guide or configurable chords, including `Back + Start` on Windows) with microphone, controller, volume, frame limiter, replay clip, and `Mark this moment` controls, plus live in-game achievement unlock toasts.
- Play status tracking, age ratings (ESRB, PEGI, USK, CERO, ClassInd, GRAC, ACB), game modes (`mode:coop`, `mode:local`), Stats dashboards (`Overview`, `Journeys`, `Backlog`, `Discoveries`, `Album`, `Journal`, and `Year in review`), daily and monthly session charts, and play journals linked to screenshots.
- Scrollable Getting Started guide and 4-step opt-in desktop onboarding with automatic OS language detection, OS-adapted feature overview, unified game sources (launcher imports, opt-in Steam and store connections, detected ROMs and eXo folders), auto-detected install drives with free space, a Guided Tour, and a dismissible sidebar Getting Started checklist.
- Reorganized Settings (`General` split into `Basics`, `Library`, `Window`, `Downloads`, and `Integrations`, `Controller`, `Game defaults`, `In-game stats`, `Appearance` with pinned live preview, `Storage` with drive filters, collapsible treemap, and `Free up space` cache cleanup, `Saves & backup`, `Advanced`, `Logs`, and `About & System` detecting System, Irori, and Heroic-managed `umu-launcher`) with capsule sub-tabs, one-click `Open folder` and `Settings folder` shortcuts, complete coverage across all 19 live-switchable interface languages, system theme and accent tracking (KDE Plasma, COSMIC, Omarchy, pywal, wallust, matugen, and `appearance.json` overrides), Sunshine/Apollo streaming sync, mouse Back/Forward navigation, and one-click UI scaling (`Ctrl++`, `Ctrl+-`, `Ctrl+0`).

<p align="center">
  <img src="screenshots/big-picture-home.webp" width="100%" alt="Big Picture Home showing Crimson Desert Cinema hero art behind the translucent top-bar capsule, horizontal collection rail with custom icons and colors, and installed game cards"><br>
  <sub><b>Big Picture Home with translucent top-bar capsule, custom collection rail, and Cinema hero art</b></sub>
</p>

<p align="center">
  <img src="screenshots/big-picture-osk.webp" width="100%" alt="Big Picture controller virtual keyboard (OSK) docked at the bottom filtering games live above it"><br>
  <sub><b>Big Picture controller virtual keyboard (OSK) with live filtering</b></sub>
</p>

<p align="center">
  <img src="screenshots/big-picture-details.webp" width="100%" alt="Big Picture Game Details for Dead Island 2 with compatibility badges, collection pills, three KPI cards, 16:9 media preview, and left action dock"><br>
  <sub><b>Big Picture Game Details with collection pills, KPI cards, and 16:9 media preview</b></sub>
</p>

<p align="center">
  <img src="screenshots/settings-general.webp" width="80%" alt="Reorganized Settings General view with five capsule sub-tabs, Open folder buttons, and Settings folder shortcut in the sidebar"><br>
  <sub><b>Reorganized Settings General view with capsule sub-tabs and one-click Open folder shortcuts</b></sub>
</p>

<p align="center">
  <img src="screenshots/settings-controller.webp" width="80%" alt="Settings Controller page with capsule sub-tabs, connected Xbox 360 Controller, Remap with controller, and interactive diagram"><br>
  <sub><b>Controller settings with capsule sub-tabs, interactive button diagram, and 17-button calibration</b></sub>
</p>

<p align="center">
  <img src="screenshots/stats.webp" width="100%" alt="Personal Stats page showing all-time playtime, monthly bar chart, achievements, and top games"><br>
  <sub><b>Personal Stats dashboard with playtime, goals, achievements, monthly chart, and top games</b></sub>
</p>

<p align="center">
  <img src="../website/public/screenshots/bigpicture-handheld.webp" width="75%" alt="Big Picture mode on a handheld">
</p>
