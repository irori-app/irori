# Workspace Crate Index

Auto-generated human directory of every active and vendored crate in Irori's Cargo workspace.
For architecture rules and macro layers see [docs/ARCHITECTURE.md](ARCHITECTURE.md).
AI agents should query `.github/scripts/catalog.py` instead of loading this full index.

Regenerate with `python3 .github/scripts/catalog.py --write-index`.

Active workspace crates: 111. Excluded vendored crates: 10.

## 1. Foundation and Transfer

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/core` | `irori-core` | 80 | 0 | Irori core: pure domain model, identifiers, paths, events, and store contracts shared across the workspace. Settings schemas live in `irori-settings-schema` and mutable I/O/OS u... |
| `crates/core-io` | `irori-core-io` | 68 | 1 | Mutable I/O, filesystem guard, archive guard, HTTP/network policy, subprocess execution, executable detection, crash reports, and OS utilities shared across Irori's runtime, sto... |
| `crates/depot` | `irori-depot` | 24 | 2 | Irori's download engine, shared by the Amazon, GOG and Epic clients. |
| `crates/helper-ipc` | `irori-helper-ipc` | 4 | 0 | Bounded stdio IPC codecs and helper-process supervision primitives shared across Irori's isolated worker processes (`irori --galaxy-service` and `irori-ext-host`). |
| `crates/rich-text` | `irori-rich-text` | 2 | 0 | Pure, GPUI-free rich-text preparation for store descriptions, changelogs, and game announcements. |
| `crates/secrets` | `irori-secrets` | 24 | 0 | Files that hold secrets: store logins and private branch passwords. |
| `crates/service-types` | `irori-service-types` | 2 | 1 | Pure service DTOs, play-status state models, search folding helpers, library sort/score/enrichment types, download queue records, and headless port traits (... |
| `crates/settings-schema` | `irori-settings-schema` | 64 | 1 | Strongly-typed `serde` settings, HUD, controller, Big Picture, prefix profile, and launch-extra schemas for Irori. Pure data models with zero `unsafe` code and zero network or s... |
| `crates/test-server` | `irori-test-server` | 0 | 0 | Minimal in-process offline HTTP/1.1 server for tests (no network access). |

## 2. Protocol, Archive, and Companion Crates

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/amazon` | `irori-amazon-api` | 1 | 1 | Amazon Games protocol client (a Rust port of the parts of nile Irori needs, GPL-3.0). |
| `crates/battlenet` | `irori-battlenet-api` | 1 | 1 | Clean-room Battle.net protocol client. |
| `crates/epic` | `irori-epic-api` | 1 | 1 | Epic Games Store protocol client (a Rust port of the parts of legendary Irori needs, GPL-3.0). |
| `crates/gamejolt` | `irori-gamejolt-api` | 1 | 0 | Game Jolt protocol client built on Game Jolt's site API (`https://gamejolt.com/site-api`, the same endpoints used by the open-source Game Jolt desktop client). |
| `crates/gog` | `irori-gog-api` | 1 | 2 | GOG protocol client (a Rust port of the parts of gogdl Irori needs, GPL-3.0). |
| `crates/gog-galaxy` | `irori-gog-galaxy` | 2 | 1 | GOG Galaxy's communication service client and out-of-process `comet` host. |
| `crates/itch` | `irori-itch-api` | 1 | 0 | itch.io protocol client, built on itch.io's public API (the one its own app and butler use). |
| `crates/launchers` | `irori-launchers-data` | 3 | 0 | Reads the local data of official third-party PC launchers so Irori can list the games they installed, without ever touching their accounts. |
| `crates/msixvc` | `irori-msixvc` | 1 | 0 | Microsoft Store (GDK) MSIXVC packages, ported from Xodus's `msixvc` crate: XVD headers and layout, AES-XTS page decryption, the hash tree, the NTFS volume inside a package, XSP... |
| `crates/msstore` | `irori-msstore-api` | 1 | 0 | Microsoft Store and Xbox Live protocol, ported from Xodus (the Nexus backend): device registration (`deviceaddcredential.srf`), RST2 token exchanges with XML-DSig signing and re... |
| `crates/psn` | `irori-psn-api` | 1 | 0 | Unofficial PlayStation Network API client for reading a user's played PlayStation library, playtime, play counts, and played timestamps. |
| `crates/recomp` | `irori-recomp-api` | 1 | 0 | Recomp catalog protocol, declarative `recomplauncher.json` manifest parsing, and GitHub release asset selection. |
| `crates/retroachievements` | `irori-retroachievements-api` | 1 | 0 | RetroAchievements client, built on its public Web API (`retroachievements.org/API`) and the "connect" login emulators use. |
| `crates/romm` | `irori-romm-api` | 1 | 0 | RomM self-hosted ROM manager HTTP protocol client. |
| `crates/steam` | `irori-steam-api` | 5 | 0 | Steam Web API client (the public Web API and web session endpoints). |
| `crates/tact` | `irori-tact` | 1 | 0 | Pure protocol parsers and cross-platform local CASC storage for Battle.net TACT, BLTE, BPSV, and NGDP manifests. |
| `crates/xbox` | `irori-xbox-api` | 1 | 0 | Xbox network client: a Microsoft account's Xbox profile, the titles it played with their minutes played, and their achievements. |

## 3. Runtime and Domain Engines

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/addon-options` | `irori-addon-options` | 5 | 1 | Typed data only. Targets are closed, localizable and never paths, calls, permissions or secret inputs. All readers validate before using a schema. |
| `crates/app-update` | `irori-app-update` | 1 | 4 | Irori's application update checker, package-manager handoff, and staged self-updater. |
| `crates/engines` | `irori-engines` | 16 | 5 | Engines: the emulators and game engines that play games Irori has no store for (RetroArch and its cores, DuckStation, PPSSPP, Dolphin, ScummVM, DOSBox Staging, …). Wine and Prot... |
| `crates/extensions` | `irori-extensions` | 8 | 9 | Boot-sentinel safe-mode recovery, declarative UI slot schema/validation, lazy out-of-process supervision of `irori-ext-host`, mediated host capabilities, OS sandbox drivers, con... |
| `crates/extras` | `irori-extras` | 22 | 3 | Integrations beyond the stores: desktop/menu/Steam shortcuts, the `irori://` / `heroic://` URL protocol, extra game information from wikis, AreWeAntiCheatYet data, Heroic's know... |
| `crates/file-achievements` | `irori-file-achievements` | 5 | 3 | Achievements that games keep in their own files: the unlocks Steam API emulators (Goldberg, gbe_fork, CODEX and RUNE) record for DRM-free and offline copies, local trophy and ac... |
| `crates/framegen` | `irori-framegen` | 1 | 3 | One-click user-scope installer for Linux Frame Generation Vulkan implicit layers (`afmf-linux`, `lsfg-vk` v2+, and `MAKO Renderer`) from their official release channels. |
| `crates/gamepad` | `irori-gamepad` | 3 | 3 | GPUI-free gamepad hardware core for Irori. |
| `crates/ludusavi` | `irori-ludusavi` | 1 | 4 | Ludusavi CLI client, managed installer, backup mapping and title matching, prefix-aware restore planning, and pre-restore undo snapshots. |
| `crates/media-hls` | `irori-media-hls` | 1 | 2 | Low-latency HLS resolver, playlist slicer, and authenticated loopback segment proxy for remote store trailers and paired HLS streams. |
| `crates/mods` | `irori-mods` | 8 | 4 | Irori's per-game mod manager, below the UI and the backend. |
| `crates/pack-scenes` | `irori-pack-scenes` | 3 | 4 | Declarative v1 and v2 scene IR, card templates, Orbit curve math, typed data-binding expressions, reactive scene state, multi-file JSONC resolution, and offline TypeScript/JavaS... |
| `crates/packs` | `irori-packs` | 10 | 5 | Declarative Theme and Layout Pack v2 core (`irori-packs`). |
| `crates/platform` | `irori-platform` | 8 | 2 | OS and hardware platform bridges for Irori. |
| `crates/reshade` | `irori-reshade` | 3 | 5 | ReShade per game, below the UI and the backend, on a layer every graphics mod shares ([`layer`]). |
| `crates/rtss` | `irori-rtss` | 1 | 4 | Windows Performance HUD integration backed by an external, user-managed RivaTuner Statistics Server (`RTSS`). |
| `crates/runtime` | `irori-runtime` | 41 | 4 | Running Windows games on Linux: Wine/Proton discovery and downloads, prefix management, DXVK/VKD3D, umu and the Steam runtime, and assembly of the launch environment (env vars a... |
| `crates/scripts` | `irori-scripts` | 2 | 4 | A safe interpreter for Lutris community install scripts. |
| `crates/steam-controller` | `irori-steam-controller` | 4 | 2 | Pure-Rust Valve Steam Controller HID report codec, dual-touchpad/trackball physics, 6-DoF gyro processor, rear grip paddles, haptic pulses, profile persistence, and desktop/liza... |
| `crates/sunshine` | `irori-sunshine` | 1 | 4 | Sunshine and Apollo game-streaming host detection, TOFU-pinned HTTPS client, cover image formatting, app sync planning, and stream client parsing. |
| `crates/sync` | `irori-sync` | 1 | 2 | Multi-device sync transports (local folder, WebDAV, rclone, Google Drive) and generic LWW hybrid-clock register primitives. |
| `crates/troubleshoot` | `irori-troubleshoot` | 1 | 4 | Launch diagnostics: safe PE header and import reader, Wine/Proton log analysis, anticheat/system checks, and ordered fix recommendations. |
| `crates/web-downloads` | `irori-web-downloads` | 1 | 5 | Direct HTTP probing, torrent and magnet metadata parsing, optional cloud debrid adapters, and on-demand `aria2c` discovery and loopback WebSocket JSON-RPC for Irori web downloads. |
| `crates/windows-sandbox` | `irori-windows-sandbox` | 3 | 4 | Windows game sandbox using a restricted local user account (`irori-sandbox`). |

## 4a. Store Adapters

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/store-amazon` | `irori-amazon` | 1 | 6 | Amazon Games store backend, built on the native [`irori_amazon_api`] client and the [`irori_depot`] download engine. |
| `crates/store-battlenet` | `irori-battlenet` | 1 | 5 | Battle.net store backend (opt-in through `iroriBattlenet`, off by default). |
| `crates/store-emulation` | `irori-emulation` | 1 | 10 | The ROM library ([`Runner::Emulation`]): console and retro games in the folders the user chose (`iroriRomFolders`), played with emulators from `irori-engines`. |
| `crates/store-epic` | `irori-epic` | 1 | 7 | Epic Games Store backend, built on the native [`irori_epic_api`] client and the [`irori_depot`] download engine. |
| `crates/store-extension` | `irori-store-extension` | 1 | 7 | Layer 4a `Store` adapter bridging extension-provided managed stores and local launchers (`permissions.store_adapter = true`) into `irori_settings_schema::DynStore`. |
| `crates/store-gamejolt` | `irori-gamejolt` | 1 | 8 | Game Jolt store backend (opt-in through `iroriGameJolt`, off by default). |
| `crates/store-gog` | `irori-gog` | 1 | 7 | GOG store backend. |
| `crates/store-itch` | `irori-itch` | 1 | 8 | itch.io store backend (opt-in through `iroriItchIo`). |
| `crates/store-launchers` | `irori-launchers` | 1 | 7 | Official third-party launchers ([`Runner::Launchers`]): Battle.net, the EA app, Ubisoft Connect and the Rockstar Games Launcher, plus the games of the Xbox app and the Microsoft... |
| `crates/store-psn` | `irori-psn` | 1 | 5 | PlayStation Network read-only store backend (opt-in through `iroriPsn`). |
| `crates/store-recomp` | `irori-recomp` | 1 | 8 | PC recompilations store backend (`Runner::Recomp`). |
| `crates/store-sideload` | `irori-sideload` | 1 | 4 | Store backend for apps the user adds manually ("sideloaded" apps): native Linux programs, Windows programs run through Wine/Proton, and web apps. |
| `crates/store-steam` | `irori-steam` | 1 | 7 | Steam library: the games the Steam client installed on this computer, read from Steam's own files, plus , once the user signs in to Steam in Irori , every game the account owns... |
| `crates/store-xbox` | `irori-xbox` | 1 | 7 | The Xbox store (`Runner::Xbox`, opt-in through `iroriXbox`): Microsoft Store and PC Game Pass games, played on Linux through Proton with `xgameruntime.dll` (the Nexus Runtime fr... |
| `crates/store-zoom` | `irori-zoom` | 1 | 6 | ZOOM Platform store for Irori. |

## 4b. Backend Facade and Service Satellites

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/services` | `irori-services` | 30 | 20 | Irori's backend facade. The UI talks only to [`Backend`]; stores, the Wine runtime and the filesystem sit behind it. |
| `crates/services-backups` | `irori-services-backups` | 9 | 9 | Library backups, Ludusavi save backups, prefix backups and snapshots, save snapshots, library sync, and removed store games service extensions for [`irori_services::Backend`]. |
| `crates/services-discover` | `irori-services-discover` | 4 | 7 | News feeds, upcoming releases, ITAD deals, and wishlist alert service extensions for [`irori_services::Backend`]. |
| `crates/services-emulation` | `irori-services-emulation` | 4 | 4 | Per-game emulation cheats, 60 FPS/widescreen patches, and HD texture pack service extensions for [`irori_services::Backend`]. |
| `crates/services-hardware` | `irori-services-hardware` | 1 | 8 | Host hardware, OS desktop integration, and capture services for Irori: audio, Bluetooth, Wi-Fi, brightness, displays, capture, screenshots, now-playing, storage drives, GPU hide... |
| `crates/services-media-tuning` | `irori-services-media-tuning` | 8 | 15 | RTSS, Sunshine, OptiScaler, ReShade, RenoDX, vkBasalt shader packs, hex patches, and replay capture service extensions for [`irori_services::Backend`]. |
| `crates/services-metadata` | `irori-services-metadata` | 1 | 14 | Game metadata enrichment, artwork caching and automatic fill, media playback (trailers, ambient music, YouTube/HLS), ScreenScraper, LaunchBox, IGDB, GameDB, Lutris, Wikipedia, V... |
| `crates/services-mods` | `irori-services-mods` | 7 | 7 | Mod management, mod store, Nexus download watcher, and Steam Workshop service extensions for [`irori_services::Backend`]. |
| `crates/services-prefixes` | `irori-services-prefixes` | 7 | 9 | Prefix-first Wine/Proton management service satellite for [`irori_services::Backend`]. |
| `crates/services-userdata` | `irori-services-userdata` | 5 | 10 | User library data, snapshots, smart categories, search index, play journal, sessions, play status, field rules, backup path remapping, status registry, and multi-account store w... |
| `crates/services-web-downloads` | `irori-services-web-downloads` | 1 | 12 | Web direct downloads, BitTorrent (`aria2c`) supervision, cloud debrid resolution, and archive/setup installation services for Irori. |

## 5a. Shared UI Primitives and Bridges

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/prefix-ui` | `irori-prefix-ui` | 1 | 6 | Shared Wine and Proton component catalog and profile editor. |
| `crates/settings-registry` | `irori-settings-registry` | 1 | 6 | The field registry: one static description per editable setting. |
| `crates/ui` | `irori-ui` | 28 | 14 | Irori's shared UI layer. Feature crates depend on this crate for backend access ([`state`]), observable models ([`mod@models`]), navigation ([`nav`]), game art ([`art`]), themin... |
| `crates/ui-bigpicture` | `irori-ui-bigpicture` | 4 | 11 | Shared 10-foot Big Picture UI foundation (`irori-ui-bigpicture`, Layer 5b). |
| `crates/ui-desktop` | `irori-ui-desktop` | 1 | 4 | OS desktop theming, system accent colour, wallpaper palette sampling, text-scaling and translucent window chrome ("glass") integration. |
| `crates/ui-dialogs` | `irori-ui-dialogs` | 21 | 11 | Shared domain dialogs, rich-text and trailer viewers, log diagnostics, and configuration panels built on top of [`irori_ui`]. |
| `crates/ui-kit` | `irori-ui-kit` | 4 | 0 | Pure, backend-free GPUI design-system primitives shared across Irori. |
| `crates/ui-widgets` | `irori-ui-widgets` | 3 | 6 | Pure Layer 5a runtime renderer for declarative v1/v2 theme scenes, custom cards, Orbit carousels, shelves, dashboards, and named extension slots. |

## 5b. Feature Crates

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/feature-backups-ui` | `irori-backups-ui` | 1 | 5 | Save-backup sheets, Ludusavi status panel, `Saves >` submenu, and Wine/Proton prefix backup, restore, and snapshot dialogs for Irori. |
| `crates/feature-bigpicture` | `irori-bigpicture` | 1 | 10 | Big Picture core: fullscreen 10-foot library, Home shelves/layouts, Game Page, launch splash, intro, and appearance editor. |
| `crates/feature-bp-overlay` | `irori-bp-overlay` | 1 | 9 | Big Picture in-game overlay, global hotkeys, controller input router, hold hint, and 5-tab Quick Access drawer (`irori-bp-overlay`). |
| `crates/feature-bp-store` | `irori-bp-store` | 1 | 7 | Big Picture Mod Store, Media & Activity hub, and Settings/Prefix Transfer sheet (`irori-bp-store`). |
| `crates/feature-bp-tuning` | `irori-bp-tuning` | 1 | 9 | Big Picture Performance Studio, MangoHud customizer, System Hub sheets (Display, Wi-Fi, Bluetooth, Compose & Send in-game OSK), and centered 10-foot modal picker (... |
| `crates/feature-controller` | `irori-controller` | 1 | 8 | Controller management, button remapping, calibration/tester, and instant replay settings panels. |
| `crates/feature-discover` | `irori-discover` | 1 | 7 | Irori Discover feature: free claims and regional Deals, News & release calendar, and Steam/Xbox Friends dialogs. |
| `crates/feature-downloads` | `irori-downloads` | 1 | 5 | Irori downloads management feature: the unified download queue, header indicator pill/panel/badge, add-download dialog, and post-download power actions. |
| `crates/feature-emulators` | `irori-emulators` | 1 | 9 | Irori Emulators feature: emulator installation and configuration, native PC Recompilations tab, and ScummVM game importer. |
| `crates/feature-extensions` | `irori-extensions-ui` | 1 | 9 | Unified Addons settings feature (`irori-extensions-ui`) combining declarative Theme/Layout Packs and sandboxed Functional Extensions / Custom Store Adapters. |
| `crates/feature-game` | `irori-game` | 1 | 12 | The game page and every per-game workflow: install, import, modify, uninstall, move, cloud saves, logs and help after a failed start. |
| `crates/feature-graphics-tuning` | `irori-graphics-tuning` | 1 | 9 | Per-game graphics tuning feature: OptiScaler, Frame Generation, ReShade, RenoDX HDR, vkBasalt, Hex Patches, and Quick Mods panels. |
| `crates/feature-hud` | `irori-hud` | 1 | 7 | Performance HUD settings feature (MangoHud on Linux, Metal HUD on macOS, RTSS on Windows). |
| `crates/feature-import-dialogs` | `irori-import-dialogs` | 1 | 10 | Sideload, Lutris script installer, metadata fetch, and online art picker dialogs extracted from `irori-library`. |
| `crates/feature-library` | `irori-library` | 1 | 10 | The library screen: every game of every store in a virtualized cover grid (a click opens a drawer about the game beside it), a list, or Focus (a column of covers beside the sele... |
| `crates/feature-manage` | `irori-manage` | 1 | 9 | Store accounts, browser/helper sign-in, third-party Windows launchers, Steam client library integration, and the Stores & Accounts hub ([`irori_ui::Route::Stores`]). |
| `crates/feature-mods` | `irori-feature-mods` | 1 | 7 | Irori PC Mod Store, Nexus Mods collections, and per-game Mods management. |
| `crates/feature-onboarding` | `irori-onboarding` | 1 | 8 | Irori onboarding feature: first-run welcome flow, Getting started checklist modal and badge, and empty-library detected game sources. |
| `crates/feature-settings` | `irori-settings` | 1 | 15 | Irori's settings feature: the application settings page, the game defaults form, per-game settings with visible inheritance, the launcher log viewer and system information. |
| `crates/feature-stats` | `irori-stats` | 1 | 7 | Activity hub (`StatsView`), playtime analytics, backlog tracking, screenshot/journal memories, and Year in Review (`YearReviewView`). |
| `crates/feature-studio` | `irori-studio` | 1 | 7 | Optional Layer 5b Theme Studio leaf crate: visual desktop theme authoring, desktop widget editor, theme gallery, and side-by-side profile comparison. |
| `crates/feature-wine` | `irori-wine` | 1 | 8 | Irori Wine & Proton manager feature: installing GE-Proton/Wine builds, managing shared and per-game prefixes, and switching default runtimes. |

## 5c. Shell and Standalone Helpers

| Directory | Package | Fan-In | Fan-Out | Overview |
| --- | --- | --- | --- | --- |
| `crates/bnet-gamelogin` | `irori-bnet-gamelogin` | 0 | 0 | `irori-bnet-gamelogin`: Windows helper that hands a Battle.net auto-login token to a Blizzard game and launches it. |
| `crates/ext-host` | `irori-ext-host` | 0 | 1 | Standalone isolated QuickJS extension worker binary (`irori-ext-host`). |
| `crates/irori` | `irori` | 0 | 56 | Irori desktop binary and shell entrypoint for Linux, macOS, and Windows. |
| `crates/session` | `irori-session` | 0 | 0 | Standalone Linux Wayland gaming session entrypoint (`irori-session`). |
| `crates/sign-in` | `irori-sign-in` | 1 | 0 | `irori-sign-in`: a store's sign-in page in a window of its own. |

## Excluded Vendored Crates

Listed in `[workspace].exclude` in root `Cargo.toml`:

| Path | Package | Purpose |
| --- | --- | --- |
| `crates/comet` | `comet` | GOG Galaxy communication service |
| `crates/gilrs` | `gilrs` | Game Input Library for Rust |
| `crates/gilrs-core` | `gilrs-core` | Minimal event-based abstraction for working with gamepads |
| `crates/gpui-pre` | `gpui-pre` | Zed's GPU-accelerated UI framework (gpui-pre snapshot of zed@93d7456) |
| `crates/gpui-pre-linux` | `gpui-pre-linux` | Zed's `gpui_linux` crate (gpui-pre snapshot of zed@93d7456) |
| `crates/gpui-pre-wgpu` | `gpui-pre-wgpu` | Zed's `gpui_wgpu` crate (gpui-pre snapshot of zed@93d7456) |
| `crates/gpui-pre-windows` | `gpui-pre-windows` | Zed's `gpui_windows` crate (gpui-pre snapshot of zed@93d7456) |
| `crates/xim-ctext` | `xim-ctext` | compound text en/decoder |
| `crates/zed-xim` | `zed-xim` | XIM protocol parser, handler |
| `fuzz` | `irori-fuzz` | No module summary. |
