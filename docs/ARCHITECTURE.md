# Architecture Reference

Structural map of Irori's Cargo workspace, active and vendored crates, dependency DAG, and asynchronous UI/backend event loop. All normative engineering rules, runtime invariants, responsive UI constraints, localization requirements, and verification commands live in [AGENTS.md](../AGENTS.md).

## 1. Active Workspace Crates

Directory names under `crates/` and Cargo package names in `Cargo.toml` differ; pass the **Package** column to `cargo -p <package>`.

| Directory | Package | Structural responsibility |
| --- | --- | --- |
| `crates/core` | `irori-core` | Domain types, settings schema (`settings.rs` + `settings/`), `Store` trait, `EventBus`, `Paths`, `process`, `http`/`net`, `json_store`, `archive_guard`, `fs_guard`, `store_helpers` |
| `crates/helper-ipc` | `irori-helper-ipc` | `#![forbid(unsafe_code)]` bounded NDJSON and `Content-Length` JSON-RPC 2.0 stdio framing plus helper supervision (`spawn_piped_helper`, `drain_bounded_stderr`, `KillSwitch`) |
| `crates/rich-text` | `irori-rich-text` | `#![forbid(unsafe_code)]` pure, GPUI-free HTML/BBCode/Markdown sanitization, `NewsBlock` extraction, heading/read-time analysis, and web URL validation (fuzzed standalone without GPUI) |
| `crates/secrets` | `irori-secrets` | AES-256-GCM credential envelopes keyed in the OS keyring (`keyring-core`) with `0600` atomic fallback |
| `crates/depot` | `irori-depot` | Parallel chunked HTTP transfer engine with resume checkpoints, delta patching, digest verification, unified archive extraction (`archive.rs`), and offline `test-server` |
| `crates/epic` | `irori-epic-api` | Epic Games Store protocol client (auth, catalog, chunk manifests, cloud saves, launch parameters) |
| `crates/gog` | `irori-gog-api` | GOG protocol client (auth, content system, v1/v2 depots, Linux installers, cloud saves) |
| `crates/amazon` | `irori-amazon-api` | Amazon Games protocol client (device registration, library sync, signed manifests) |
| `crates/itch` | `irori-itch-api` | itch.io API client (API-key auth, owned keys, uploads, build downloads) |
| `crates/gamejolt` | `irori-gamejolt-api` | Game Jolt site-API client (cookie auth, library collections, builds, sync, trophies) |
| `crates/steam` | `irori-steam-api` | Steam Web API client (`/jwt/refresh` web session, Web API key mode, owned/Family library, store metadata, achievements, friends) |
| `crates/retroachievements` | `irori-retroachievements-api` | RetroAchievements Web API client, emulator token exchange, and rcheevos-compatible ROM hashing |
| `crates/xbox` | `irori-xbox-api` | Xbox Live client (Microsoft OAuth PKCE, XSTS tokens, title history, playtime, achievements, friends) |
| `crates/msstore` | `irori-msstore-api` | Microsoft Store and PC Game Pass protocol client (device auth, RST2 XML-DSig, SISU/XSTS, display catalog, CLEP/SPLicense) |
| `crates/msixvc` | `irori-msixvc` | MSIXVC container reader (XVD/NTFS parsing, AES-XTS decryption, hash tree verification, resumable range streaming) |
| `crates/recomp` | `irori-recomp-api` | PC recompilations catalog protocol (`pc-catalog.json` parser, competing-port grouping, `recomplauncher.json` schema, asset matcher) |
| `crates/psn` | `irori-psn-api` | PlayStation Network unofficial API client (NPSSO OAuth exchange, token refresh, played titles, playtime, play counts) |
| `crates/romm` | `irori-romm-api` | RomM self-hosted ROM manager protocol client (Bearer token auth, paginated platform/ROM sync, resumable downloads, optional TOFU TLS pinning) |
| `crates/tact` | `irori-tact` | `#![forbid(unsafe_code)]` pure TACT/BLTE/CASC/NGDP binary parsers, BPSV tables, install/download manifests, and local CASC data store |
| `crates/battlenet` | `irori-battlenet-api` | `#![forbid(unsafe_code)]` Battle.net protocol client (Ribbit HTTPS version service, public catalog, product configs, web account library, TACT/BLTE/CASC installer, cross-platform detection, and opt-in on-demand BGS game-token exchange) |
| `crates/gog-galaxy` | `irori-gog-galaxy` | Out-of-process `irori --galaxy-service` client/host wrapper isolating vendored `crates/comet` (client default-features off; `host` feature linked only in `irori`) |
| `crates/launchers` | `irori-launchers-data` | Local state readers for Battle.net (`product.db`), Ubisoft Connect, EA app, Rockstar, and Windows Xbox packages (`.GamingRoot`) |
| `crates/runtime` | `irori-runtime` | Wine/Proton/CrossOver/GPTK discovery and downloads, prefixes, DXVK/VKD3D/umu, `compose_env` (`lib.rs`) and `wine_env_for` (`env.rs`), Gamescope/MangoHud wrappers, Linux bubblewrap and Windows `irori-sandbox` (`sandbox.rs`) |
| `crates/framegen` | `irori-framegen` | `#![forbid(unsafe_code)]` Linux Vulkan implicit frame generation layer installer, version tracker, and update checker (`lsfg-vk`, MAKO Renderer, `afmf-linux`) |
| `crates/engines` | `irori-engines` | Emulator manifests (`assets/engines/`), managed installs, RetroArch core manager, incremental BIOS hashing, launch builders |
| `crates/addon-options` | `irori-addon-options` | `#![forbid(unsafe_code)]` Typed addon controls, localized labels, bounded preference migration and per-version storage. |
| `crates/extensions` | `irori-extensions` | `#![forbid(unsafe_code)]` OS-sandboxed lazy `irori-ext-host` supervisor, `ConsentStore` (`.pending` upgrades, `--ext-dev`), `boot_sentinel.json` (`--safe-mode` and `active_trial` crash recovery), 5 wired non-store hooks (`metadata.resolve`, `artwork.search`, `feed.items`, `collection.filter`, `launch.before`), and declarative `ui.slot`/`ui.action` runner and validation |
| `crates/packs` | `irori-packs` | `#![forbid(unsafe_code)]` declarative Pack v2/v1 manifest, canonical `ThemeSeed`, folder-convention discovery, `l10n`, pure-Rust `vivaldi_derive`, static `svg_guard`/`font_guard`/`wav_guard`, `TrialSession` (Quick Peek, A/B compare, chained rollback), signed Ed25519 catalog/`addons_trust.json`/revocations, `ValidationReport` auto-fix, `.irori-theme.json` converter, pack CLI handlers, and streaming animated backdrop/artwork decoder (`animated_backdrop`) |
| `crates/scripts` | `irori-scripts` | Typed Lutris script parser, `Approvals` consent planner (`consent.rs`), confined executor with rollback (`exec.rs`), `lutris.net` client |
| `crates/mods` | `irori-mods` | Per-game mod storage, load order, link/overlay deployment, cross-drive NTFS mirror (`mirror.rs`), FOMOD, Thunderstore/GameBanana/Nexus clients |
| `crates/reshade` | `irori-reshade` | Bounded PE header/API detection and journaled ReShade, RenoDX, and OptiScaler installation and removal |
| `crates/app-update` | `irori-app-update` | Release update checker, Linux terminal package-manager handoff (`app_update/terminal.rs`), and staged `irori --apply-update` self-updater (`self_update.rs`) |
| `crates/ludusavi` | `irori-ludusavi` | Ludusavi `--api` CLI runner, one-click installer, prefix path redirection, restore planner, and undo snapshots |
| `crates/media-hls` | `irori-media-hls` | `#![forbid(unsafe_code)]` low-latency HLS playlist resolver/slicer, session-authenticated `127.0.0.1` loopback proxy with 48 MB RAM LRU cache, and 64 MB disk lead cache |
| `crates/sunshine` | `irori-sunshine` | Sunshine/Apollo host discovery, TOFU-pinned TLS client, cover formatter, and `irori-id` app sync planner |
| `crates/web-downloads` | `irori-web-downloads` | Direct HTTP/HTTPS range prober, `.torrent`/magnet metadata parser, and loopback `aria2c` WebSocket JSON-RPC controller |
| `crates/file-achievements` | `irori-file-achievements` | Local achievement discovery, typed save watches, Steam catalogue merging and per-profile history. Services own session scheduling, publication and index persistence. |
| `crates/sync` | `irori-sync` | Multi-device sync transports (local folder, WebDAV, `rclone`) and hybrid-clock last-writer-wins CRDT registers |
| `crates/troubleshoot` | `irori-troubleshoot` | Post-exit launch diagnostics, safe PE import scanner, Wine/Proton log analyzer, and one-click fix suggestions |
| `crates/extras` | `irori-extras` | Desktop/Steam shortcuts, PCGamingWiki/HLTB/ProtonDB/anticheat, SteamGridDB/IGDB/VNDB/LaunchBox art, deals (`discounts/`), Heroic/Lutris/Bottles/Faugus/Playnite importers |
| `crates/rtss` | `irori-rtss` | Windows external RTSS Performance HUD integration (shared memory OSD slot, external install/elevation detection, hardware telemetry, hotkeys) |
| `crates/windows-sandbox` | `irori-windows-sandbox` | Windows restricted-account game sandbox (`irori-sandbox`, scoped DACLs, SID-scoped WFP firewall filters, Win32 Job Objects) |
| `crates/platform` | `irori-platform` | OS and hardware FFI bridges (audio, displays, screenshots, GPU controls, power, game windows, portals, global shortcuts, process tracking) |
| `crates/gamepad` | `irori-gamepad` | Headless `gilrs` controller reader (`reader.rs`), Linux `evdev` grab/lazy hotplug (`grab.rs`, `lazy_linux.rs`), Windows XInput background chords (`xinput.rs`), bindings, diagrams, and 60 Hz telemetry |
| `crates/steam-controller` | `irori-steam-controller` | `#![forbid(unsafe_code)]` optional (`steam-controller`) pure-Rust Valve Steam Controller HID codec (wired/dongle/BLE), dual-touchpad/trackball physics, 6-DoF gyro mapper, rear grip paddles, haptics, profile store, and lizard-mode focus state machine |
| `crates/store-epic` | `irori-epic` | Epic Games `Store` adapter (`Runner::Legendary`) |
| `crates/store-gog` | `irori-gog` | GOG `Store` adapter (`Runner::Gog`, plus Windows GOG Galaxy registry import) |
| `crates/store-amazon` | `irori-amazon` | Amazon Games `Store` adapter (`Runner::Nile`) |
| `crates/store-zoom` | `irori-zoom` | ZOOM Platform `Store` adapter (`Runner::Zoom`) |
| `crates/store-itch` | `irori-itch` | itch.io `Store` adapter (`Runner::Itch`) |
| `crates/store-gamejolt` | `irori-gamejolt` | Game Jolt `Store` adapter (`Runner::GameJolt`, opt-in via `iroriGameJolt`) |
| `crates/store-xbox` | `irori-xbox` | Linux Microsoft Store and PC Game Pass `Store` adapter (`Runner::Xbox`, `NexusRuntime` Proton, `0700` launch views) |
| `crates/store-battlenet` | `irori-battlenet` | `#![forbid(unsafe_code)]` Battle.net `Store` adapter (`Runner::BattleNet`, opt-in via `iroriBattlenet`, TACT/BLTE/CASC installs and updates, cross-platform launch, official client fallback) |
| `crates/store-steam` | `irori-steam` | Steam `Store` adapter (`Runner::Steam`: `steamapps` watcher, optional web/API login, loopback CEF reader, `config.vdf`/`localconfig.vdf` splicing, `SteamGameWatch`) |
| `crates/store-launchers` | `irori-launchers` | Battle.net, EA app, Ubisoft Connect, Rockstar, and Windows Xbox `Store` adapter (`Runner::Launchers`) plus optional Xbox Live account |
| `crates/store-emulation` | `irori-emulation` | Watched ROM folder scanner, header/disc detector, and RetroAchievements `Store` adapter (`Runner::Emulation`) |
| `crates/store-recomp` | `irori-recomp` | PC recompilations `Store` adapter (`Runner::Recomp`: cached catalog, SHA-256 GitHub release installs, non-destructive BYOD linking) |
| `crates/store-psn` | `irori-psn` | PlayStation Network read-only `Store` adapter (`Runner::Psn`: NPSSO sign-in, played games, playtime, play counts) |
| `crates/store-sideload` | `irori-sideload` | Manually added native, Windows/Proton, installer, and web apps `Store` adapter (`Runner::Sideload`) |
| `crates/store-extension` | `irori-store-extension` | `#![forbid(unsafe_code)]` extension-provided managed store and local launcher `Store` adapter (`Runner::Extension`, Mode 1 `irori-depot` downloads, Mode 2 confined executable/URI launches) |
| `crates/services` | `irori-services` | `#![forbid(unsafe_code)]` `Backend` facade (`irori-io` Tokio runtime): `LibrarySnapshot`, search/categories, download queue, `games::launch`, playtime, media/trailers, web downloads, `art_cache`, and `extensions` hook host delegating OS FFI to `irori-platform`/`irori-windows-sandbox` |
| `crates/services-backups` | `irori-services-backups` | `#![forbid(unsafe_code)]` optional (`services-backups`, default-on) `BackupsServiceExt` satellite: library backup/restore/export, Ludusavi save backups, save snapshots, prefix backup/restore, and cross-device Library Sync |
| `crates/services-mods` | `irori-services-mods` | `#![forbid(unsafe_code)]` optional (`services-mods`, default-on; `loot` feature) `ModsServiceExt` satellite: per-game mod deployment, FOMOD, Thunderstore/Nexus/GameBanana mod store, and Steam Workshop |
| `crates/services-discover` | `irori-services-discover` | `#![forbid(unsafe_code)]` optional (`services-discover`, default-on) `DiscoverServiceExt` satellite: ITAD wishlist/deal alerts, Steam news, upcoming release feeds, and `feed.items` extension hook fan-in |
| `crates/services-emulation` | `irori-services-emulation` | `#![forbid(unsafe_code)]` `EmulationServiceExt` satellite: per-game emulation cheats, 60 FPS/widescreen patches, and HD texture packs |
| `crates/services-media-tuning` | `irori-services-media-tuning` | `#![forbid(unsafe_code)]` optional (`services-media-tuning`, default-on) `MediaTuningServiceExt` satellite: OptiScaler, ReShade, RenoDX, vkBasalt shader packs, hex patches, RTSS HUD/limiter, Sunshine/Apollo sync, and replay capture |
| `crates/services-prefixes` | `irori-services-prefixes` | `#![forbid(unsafe_code)]` optional (`services-prefixes`, default-on) `PrefixServiceExt` satellite: managed Wine/Proton prefix registry (`prefixes.json`), 3-layer settings inheritance (`Global -> Prefix -> Game`), standalone create/clone/delete, prefix tools, linked folders, and library prefix indexing |
| `crates/ui-kit` | `irori-ui-kit` | Pure, backend-free GPUI primitives (`gpui-kit` only): `components/` (13 controls/layout/shells), `focus_zones`, `middle_scroll`, `motion`, `style`, `surface`, `tooltip` |
| `crates/ui` | `irori-ui` | GPUI bridge (`state.rs`: `irori_ui::run`), reactive `models`, `gamepad` state/actions/capture bridge, `nav`, `hooks`, `store_ports`, `theme`, desktop/wallpaper palettes, `art` (`ArtStore`, `LruImageCache` backed by `irori_services::art_cache`), `i18n`, `format`, `toast`, `audio` (short cues; on Windows through `irori-platform`'s shared WASAPI output), and domain components (re-exports `irori-ui-kit` and `irori-rich-text`) |
| `crates/ui-widgets` | `irori-ui-widgets` | Bounded desktop dashboards, selection bindings and widget authoring. |
| `crates/ui-studio` | `irori-ui-studio` | `#![forbid(unsafe_code)]` Embedded theme editor, native-scene inspection, comparison sheet and shared palette controls. Created on demand from Addons. |
| `crates/ui-bigpicture` | `irori-ui-bigpicture` | `#![forbid(unsafe_code)]` Layer 5b Big Picture shared UI foundation: themes (`theme/`), `pack_runtime` (10-foot `Packs` editor pane, extension shelf resolution, live pack slots), responsive layout (`layout/`), headless model (`model.rs`), navigation sounds (`nav_sound.rs`), OSK, glyphs, row helpers, tab rail, `hooks` (`BpHost`, `BpOverlayHandle`, `BpTuningHandle`, `BpStoreHandle`), and shared types (`types.rs`) |
| `crates/feature-backups-ui` | `irori-backups-ui` | Save-backup panels (`SaveBackupsPanel`, `LudusaviPanel`), saves submenu, and Wine/Proton prefix backup/restore/snapshot dialogs wired through `irori_ui::hooks::BackupsHooks` |
| `crates/feature-library` | `irori-library` | Library Grid/List/Focus views (`layouts.rs`), filters, hybrid collections, categories, and per-game editing |
| `crates/feature-import-dialogs` | `irori-import-dialogs` | Sideload/emulator add-game dialog, Lutris script installer, Playnite-style metadata fetcher, online art picker (`ART_PICKER_CONTEXT`), and Heroic launcher-data import |
| `crates/feature-stats` | `irori-stats` | Optional Activity hub (`StatsView`), playtime analytics, backlog goals, memories, and Year in Review (`YearReviewView`) |
| `crates/feature-game` | `irori-game` | Game page (`page/`), Cinema media rail, install/uninstall/import/modify sheets, cloud-save conflict UI, per-game mods and troubleshoot |
| `crates/feature-manage` | `irori-manage` | Stores & Accounts hub (`stores.rs`), connected accounts, sign-in helper flows, third-party Windows launchers, Steam client library, and Xbox offline play |
| `crates/feature-downloads` | `irori-downloads` | Unified Downloads queue (`downloads/`), header indicator pill/panel/badge, add-download dialog, and post-download power actions |
| `crates/feature-onboarding` | `irori-onboarding` | First-run welcome flow (`onboarding/`), Getting started checklist modal/badge, and empty-library found sources |
| `crates/feature-mods` | `irori-feature-mods` | Optional (`feature-mods`, default-on, enables `services-mods` + `irori-services-mods/loot`): PC Mod Store browse/detail/installs (`mod_store/`), FOMOD installer dialog (`fomod_dialog.rs`), and Nexus Mods companion window |
| `crates/feature-discover` | `irori-discover` | Optional (`feature-discover`, default-on): Deals (`deals/`), News & release calendar (`news/`), and Steam/Xbox Friends dialogs (`friends/`) |
| `crates/feature-emulators` | `irori-emulators` | Optional (`feature-emulators`, default-on): Emulators manager (`emulators/`), native PC Recompilations tab (`recomps/`), and ScummVM importer (`scummvm_import/`) |
| `crates/feature-wine` | `irori-wine` | Optional (`feature-wine`, default-on): Wine, Proton, and prefix manager screen (`wine/`) |
| `crates/prefix-ui` | `irori-prefix-ui` | Shared Wine and Proton prefix components, Winetricks catalog and profile editor |
| `crates/settings-registry` | `irori-settings-registry` | Shared field definitions, availability, localized labels and search |
| `crates/feature-settings` | `irori-settings` | App and per-game settings (`registry/` facade, `form.rs` + `form/`), Overlay shortcuts (`overlay.rs`), Storage, Logs, Backup, Steam Launch Options |
| `crates/feature-extensions` | `irori-extensions-ui` | `#![forbid(unsafe_code)]` optional (`feature-extensions`, default-on) unified Addons UI: Settings > Appearance 6-slot `PackSlotsPrefs` picker and `ValidationReport` 1-click `--fix` diagnostics, Stores > Addons installed manager and signed Community Catalog browser, Quick Peek and floating `TrialBar` (A/B compare, Keep, Discard), reactive `SlotHostModel` (`game_card_badge`, `sidebar_page`, `bigpicture_shelf`), typed consent modal, per-host revocation, `irori://addon/<id>` preview, and `--ext-dev` session consent |
| `crates/feature-hud` | `irori-hud` | Optional (`feature-hud`, default-on): Split Studio Performance HUD panel (`hud/panel.rs`) for MangoHud, Metal HUD, and RTSS |
| `crates/feature-graphics-tuning` | `irori-graphics-tuning` | Optional (`feature-graphics-tuning`, default-on): per-game OptiScaler, Frame Generation, ReShade, RenoDX HDR, vkBasalt, Hex Patches, and Quick Mods panels |
| `crates/feature-controller` | `irori-controller` | Optional (`feature-controller`, default-on): Controller Hub (`controller_map.rs`, `controllers.rs`), live calibration tester, and Instant Replay settings (`replay.rs`) |
| `crates/feature-bp-overlay` | `irori-bp-overlay` | Mandatory Big Picture overlay satellite: window-level controller input routing (`gamepad/`), in-game layer-shell/popup overlay (`overlay/`, owns overlay OS FFI `unsafe` blocks), and Quick Access sidebar (`quick_access/`) |
| `crates/feature-bp-tuning` | `irori-bp-tuning` | `#![forbid(unsafe_code)]` optional (`feature-bp-tuning`, default-on) Big Picture tuning satellite: Performance Studio (`perf_studio/`), System Hub (`system_hub/`), and modal picker (`picker/`) |
| `crates/feature-bp-store` | `irori-bp-store` | `#![forbid(unsafe_code)]` optional (`feature-bp-store`, default-on; optional `feature-mods`) Big Picture content satellite: Mod Store (`mod_store/`, `mod_store_detail.rs`), Media & Activity (`media_activity/`), and Transfer sheet (`transfer_sheet/`) |
| `crates/feature-bigpicture` | `irori-bigpicture` | `#![forbid(unsafe_code)]` 10-foot Big Picture shell core (`view/`, intro, home shelves, game page, power menu, and re-entrancy-safe `BpBridge` coordinating mounted satellites) |
| `crates/irori` | `irori` | Main desktop binary and shell: startup pipeline (`main.rs`, `--sandbox-helper`), `stores::build` (`stores.rs`), `store_ports/` wiring, optional `store-*` Cargo features (`store-sideload` always on), single-instance IPC, sidebar (`sidebar.rs`), command palette, tray (`tray_hide.rs`), CLI (`cli.rs`) |
| `crates/sign-in` | `irori-sign-in` | Standalone Wry/Tao sign-in and store browser helper (`--microsoft-account`, `--battlenet-account`, `--battlenet-services`, `--store`; separate process on Linux, linked on macOS/Windows) |
| `crates/bnet-gamelogin` | `irori-bnet-gamelogin` | Standalone Windows helper (zero workspace deps) that consumes a `0600` launch request file, seals `WEB_TOKEN` via Win32 DPAPI into Battle.net Launch Options registry keys, tracks the game in a Win32 Job Object, and erases secrets on exit |
| `crates/ext-host` | `irori-ext-host` | Standalone `#![forbid(unsafe_code)]` QuickJS extension worker binary (length-prefixed JSON-RPC 2.0 over stdio, zero GPUI, lazily spawned on demand) |
| `crates/session` | `irori-session` | Zero-dependency standalone Linux Wayland gaming session launcher (`kwin_wayland`, `sway`, `gamescope`), packaged as an optional Linux subpackage |

### Excluded Vendored Crates and Fuzz Workspace

These directories sit in `[workspace].exclude` in root `Cargo.toml` so upstream vendored code and nightly fuzzers stay isolated from workspace lints:

| Path | Package | Purpose |
| --- | --- | --- |
| `crates/comet` | `comet` | Vendored GOG Galaxy communication daemon library (`0.4.1`, Apache-2.0; upstream delta in `crates/comet/README.md`, linked via path by `crates/gog-galaxy`) |
| `crates/gpui-pre` | `gpui-pre` | Patched GPUI core crate (`0.3.9`, Apache-2.0; delta in `crates/gpui-pre/PATCHES.md`) |
| `crates/gpui-pre-windows` | `gpui-pre-windows` | Patched GPUI Windows DirectX backend (`0.3.9`, Apache-2.0; delta in `crates/gpui-pre-windows/PATCHES.md`) |
| `crates/gpui-pre-linux` | `gpui-pre-linux` | Patched GPUI Linux Wayland/X11/Vulkan backend (`0.3.9`, Apache-2.0; delta in `crates/gpui-pre-linux/PATCHES.md`) |
| `crates/gpui-pre-wgpu` | `gpui-pre-wgpu` | Patched GPUI `wgpu` renderer (`0.3.9`, Apache-2.0; delta in `crates/gpui-pre-wgpu/PATCHES.md`) |
| `crates/gilrs` | `gilrs` | Patched `gilrs` gamepad library (`0.11.2`, Apache-2.0 OR MIT plus bundled `SDL_GameControllerDB` under Zlib in [`crates/gilrs/SDL_GameControllerDB/LICENSE`](../crates/gilrs/SDL_GameControllerDB/LICENSE); idle force-feedback sleep delta in `crates/gilrs/PATCHES.md`) |
| `crates/gilrs-core` | `gilrs-core` | Patched `gilrs-core` Windows, macOS, and Linux gamepad backends (`0.6.8`, Apache-2.0 OR MIT; delta in `crates/gilrs-core/PATCHES.md`) |
| `crates/zed-xim` | `zed-xim` | Patched Linux X11 XIM protocol client (`0.4.0-zed`, MIT; panic-free `COMPOUND_TEXT` decode fallback delta in `crates/zed-xim/PATCHES.md`) |
| `crates/xim-ctext` | `xim-ctext` | Patched X11 `COMPOUND_TEXT` encoder/decoder (`0.3.0`, MIT; Latin-1 default GR, multi-segment ISO-2022/UTF-8 decoding, and panic-free bounds handling delta in `crates/xim-ctext/PATCHES.md`) |
| `fuzz/` | `irori-fuzz` | Isolated nightly `cargo-fuzz` workspace for untrusted binary/text parsers ([fuzz/README.md](../fuzz/README.md)) |

### Store Registration Order (`crates/irori/src/stores.rs`)

`stores::build` registers stores in sidebar order: Epic (`MultiAccountStore`), GOG (`MultiAccountStore`), Amazon (`MultiAccountStore`), ZOOM (`MultiAccountStore`), itch.io (`MultiAccountStore`), Game Jolt (`MultiAccountStore`), Xbox (`#[cfg(target_os = "linux")]`), Battle.net (`MultiAccountStore`), Steam, Launchers, Emulation, Recomp, PSN, Sideload, and enabled extension stores (`irori-store-extension`, wrapped in `MultiAccountStore` when `multi_account` is granted).

## 2. Workspace Crate Dependency DAG

Every active workspace crate in root `Cargo.toml` appears in Graph 1 below (verified bidirectionally by `.github/scripts/check_agent_docs.py`). Solid arrows (`-->`) denote compile-time `Cargo.toml` dependencies; the single dotted arrow (`-.->`) denotes runtime `DynStore` trait-object injection without a compile-time dependency.

```mermaid
flowchart TD
    subgraph Foundation["1. Foundation and transfer"]
        Secrets["irori-secrets (crates/secrets)"]
        Core["irori-core (crates/core)"]
        HelperIpc["irori-helper-ipc (crates/helper-ipc)"]
        RichText["irori-rich-text (crates/rich-text)"]
        Depot["irori-depot (crates/depot)"]
    end

    subgraph Protocols["2. Protocol, archive, and companion crates"]
        EpicApi["irori-epic-api (crates/epic)"]
        GogApi["irori-gog-api (crates/gog)"]
        AmazonApi["irori-amazon-api (crates/amazon)"]
        ItchApi["irori-itch-api (crates/itch)"]
        GameJoltApi["irori-gamejolt-api (crates/gamejolt)"]
        SteamApi["irori-steam-api (crates/steam)"]
        RetroApi["irori-retroachievements-api (crates/retroachievements)"]
        XboxApi["irori-xbox-api (crates/xbox)"]
        MsStoreApi["irori-msstore-api (crates/msstore)"]
        Msixvc["irori-msixvc (crates/msixvc)"]
        RecompApi["irori-recomp-api (crates/recomp)"]
        PsnApi["irori-psn-api (crates/psn)"]
        RommApi["irori-romm-api (crates/romm)"]
        Tact["irori-tact (crates/tact)"]
        BattlenetApi["irori-battlenet-api (crates/battlenet)"]
        GogGalaxy["irori-gog-galaxy (crates/gog-galaxy)"]
        LaunchersData["irori-launchers-data (crates/launchers)"]
    end

    subgraph Domain["3. Runtime and domain engines"]
        Runtime["irori-runtime (crates/runtime)"]
        Framegen["irori-framegen (crates/framegen)"]
        Engines["irori-engines (crates/engines)"]
        AddonOptions["irori-addon-options (crates/addon-options)"]
        Extensions["irori-extensions (crates/extensions)"]
        Packs["irori-packs (crates/packs)"]
        Scripts["irori-scripts (crates/scripts)"]
        Mods["irori-mods (crates/mods)"]
        Reshade["irori-reshade (crates/reshade)"]
        AppUpdate["irori-app-update (crates/app-update)"]
        Ludusavi["irori-ludusavi (crates/ludusavi)"]
        MediaHls["irori-media-hls (crates/media-hls)"]
        Sunshine["irori-sunshine (crates/sunshine)"]
        WebDownloads["irori-web-downloads (crates/web-downloads)"]
        FileAchievements["irori-file-achievements (crates/file-achievements)"]
        Sync["irori-sync (crates/sync)"]
        Extras["irori-extras (crates/extras)"]
        Gamepad["irori-gamepad (crates/gamepad)"]
        SteamController["irori-steam-controller (crates/steam-controller)"]
        Troubleshoot["irori-troubleshoot (crates/troubleshoot)"]
        Rtss["irori-rtss (crates/rtss)"]
        WinSandbox["irori-windows-sandbox (crates/windows-sandbox)"]
        Platform["irori-platform (crates/platform)"]
    end

    subgraph StoreAdapters["4a. Store adapters"]
        StoreEpic["irori-epic (crates/store-epic)"]
        StoreGog["irori-gog (crates/store-gog)"]
        StoreAmazon["irori-amazon (crates/store-amazon)"]
        StoreZoom["irori-zoom (crates/store-zoom)"]
        StoreItch["irori-itch (crates/store-itch)"]
        StoreGameJolt["irori-gamejolt (crates/store-gamejolt)"]
        StoreXbox["irori-xbox (crates/store-xbox)"]
        StoreBattleNet["irori-battlenet (crates/store-battlenet)"]
        StoreSteam["irori-steam (crates/store-steam)"]
        StoreLaunchers["irori-launchers (crates/store-launchers)"]
        StoreEmulation["irori-emulation (crates/store-emulation)"]
        StoreRecomp["irori-recomp (crates/store-recomp)"]
        StorePsn["irori-psn (crates/store-psn)"]
        StoreSideload["irori-sideload (crates/store-sideload)"]
        StoreExtension["irori-store-extension (crates/store-extension)"]
    end

    subgraph BackendFacade["4b. Backend facade and service satellites"]
        Services["irori-services (crates/services)"]
        SvcBackups["irori-services-backups (crates/services-backups)"]
        SvcMods["irori-services-mods (crates/services-mods)"]
        SvcDiscover["irori-services-discover (crates/services-discover)"]
        SvcEmulation["irori-services-emulation (crates/services-emulation)"]
        SvcMediaTuning["irori-services-media-tuning (crates/services-media-tuning)"]
        SvcPrefixes["irori-services-prefixes (crates/services-prefixes)"]
    end

    subgraph UiAndBinaries["5. Shared UI, feature crates, and binaries"]
        UiKit["irori-ui-kit (crates/ui-kit)"]
        Ui["irori-ui (crates/ui)"]
        UiWidgets["irori-ui-widgets (crates/ui-widgets)"]
        UiStudio["irori-ui-studio (crates/ui-studio)"]
        UiBp["irori-ui-bigpicture (crates/ui-bigpicture)"]
        FeatBackupsUi["irori-backups-ui (crates/feature-backups-ui)"]
        FeatLib["irori-library (crates/feature-library)"]
        FeatImportDialogs["irori-import-dialogs (crates/feature-import-dialogs)"]
        FeatStats["irori-stats (crates/feature-stats)"]
        FeatGame["irori-game (crates/feature-game)"]
        FeatManage["irori-manage (crates/feature-manage)"]
        FeatDownloads["irori-downloads (crates/feature-downloads)"]
        FeatOnboarding["irori-onboarding (crates/feature-onboarding)"]
        FeatMods["irori-feature-mods (crates/feature-mods)"]
        FeatDiscover["irori-discover (crates/feature-discover)"]
        FeatEmulators["irori-emulators (crates/feature-emulators)"]
        FeatWine["irori-wine (crates/feature-wine)"]
        FeatBpOverlay["irori-bp-overlay (crates/feature-bp-overlay)"]
        FeatBpTuning["irori-bp-tuning (crates/feature-bp-tuning)"]
        FeatBpStore["irori-bp-store (crates/feature-bp-store)"]
        FeatBp["irori-bigpicture (crates/feature-bigpicture)"]
        PrefixUi["irori-prefix-ui (crates/prefix-ui)"]
        SettingsRegistry["irori-settings-registry (crates/settings-registry)"]
        FeatSettings["irori-settings (crates/feature-settings)"]
        FeatExtensions["irori-extensions-ui (crates/feature-extensions)"]
        FeatHud["irori-hud (crates/feature-hud)"]
        FeatGfxTuning["irori-graphics-tuning (crates/feature-graphics-tuning)"]
        FeatController["irori-controller (crates/feature-controller)"]
        AppBin["irori (crates/irori)"]
        SignInBin["irori-sign-in (crates/sign-in)"]
        BnetGameLoginBin["irori-bnet-gamelogin (crates/bnet-gamelogin)"]
        ExtHostBin["irori-ext-host (crates/ext-host)"]
        SessionBin["irori-session (crates/session)"]
    end

    Core --> AddonOptions
    AddonOptions --> Extensions
    AddonOptions --> Packs
    AddonOptions --> FeatExtensions
    Core --> Depot
    HelperIpc --> GogGalaxy
    HelperIpc --> Extensions
    Secrets --> Extensions
    Platform --> Extensions
    WinSandbox --> Extensions
    HelperIpc --> ExtHostBin
    GogGalaxy --> AppBin
    Extensions --> AppBin
    Extensions --> Ui
    Extensions --> FeatGame
    Packs --> AppBin
    Packs --> Ui
    Ui --> FeatImportDialogs
    Core --> FeatImportDialogs
    Services --> FeatImportDialogs
    Runtime --> FeatImportDialogs
    Engines --> FeatImportDialogs
    Extras --> FeatImportDialogs
    Scripts --> FeatImportDialogs
    FeatImportDialogs --> AppBin
    Secrets --> GogApi
    Depot --> EpicApi
    Depot --> GogApi
    Depot --> AmazonApi
    Tact --> BattlenetApi

    Core --> Domain
    Depot --> Runtime
    Depot --> Framegen
    Framegen --> Runtime
    Depot --> Engines
    Depot --> Scripts
    Depot --> Mods
    Depot --> Reshade
    Depot --> AppUpdate
    Depot --> Ludusavi
    Depot --> WebDownloads
    Secrets --> WinSandbox
    Runtime --> Engines
    Runtime --> Scripts
    Runtime --> Reshade
    Runtime --> AppUpdate
    Runtime --> Ludusavi
    Runtime --> Sunshine
    Runtime --> WebDownloads
    Runtime --> Rtss
    Runtime --> Platform
    SteamApi --> FileAchievements
    Extras --> Troubleshoot

    Core --> StoreAdapters
    Secrets --> StoreAdapters
    Depot --> StoreAdapters
    Protocols --> StoreAdapters
    Domain --> StoreAdapters

    Core --> BackendFacade
    Secrets --> BackendFacade
    Depot --> BackendFacade
    SteamApi --> BackendFacade
    Domain --> BackendFacade
    StoreAdapters -. "DynStore / MultiAccountStore via stores.rs" .-> BackendFacade

    Services --> SvcBackups
    Services --> SvcMods
    Services --> SvcDiscover
    Services --> SvcEmulation
    Services --> SvcMediaTuning
    Services --> SvcPrefixes
    Packs --> SvcMediaTuning
    Packs --> Services
    Packs --> FeatSettings
    UiKit --> Ui
    RichText --> Ui
    Ui --> UiBp
    Core --> UiStudio
    Ui --> UiStudio
    AddonOptions --> UiStudio
    Packs --> UiStudio
    Ui --> UiWidgets
    Packs --> UiWidgets
    Core --> UiWidgets
    UiWidgets --> UiStudio
    UiStudio --> FeatExtensions
    Services --> Ui
    Services --> UiBp
    SvcMediaTuning --> Ui
    SvcMediaTuning --> UiBp
    SvcEmulation --> UiBp
    Core --> Ui
    Core --> UiBp
    Runtime --> Ui
    Engines --> Ui
    Engines --> UiBp
    Extras --> Ui
    Gamepad --> Ui
    SteamController --> Gamepad
    SteamController --> FeatBpOverlay
    SteamController --> FeatController
    Platform --> Ui
    Reshade --> UiBp
    Packs --> UiBp

    UiBp --> FeatBpOverlay
    UiBp --> FeatBpTuning
    UiBp --> FeatBpStore
    UiBp --> FeatBp
    Ui -- "models + focus_zones + hooks" --> FeatBpOverlay
    Ui -- "models + focus_zones + hooks" --> FeatBpTuning
    Ui -- "models + focus_zones + hooks" --> FeatBpStore
    Core --> FeatBpOverlay
    Core --> FeatBpTuning
    Core --> FeatBpStore
    Services --> FeatBpOverlay
    Services --> FeatBpTuning
    Services --> FeatBpStore
    SvcMediaTuning --> FeatBpOverlay
    SvcMediaTuning --> FeatBpTuning
    Runtime --> FeatBpTuning
    SvcPrefixes --> FeatBpTuning
    SvcMods --> FeatBpStore
    SvcMods --> FeatBp
    SvcBackups --> FeatBpStore

    Ui -- "models + focus_zones + hooks" --> FeatBackupsUi
    Core --> FeatBackupsUi
    SvcBackups --> FeatBackupsUi
    Runtime --> FeatBackupsUi
    SvcBackups --> FeatBp
    SvcBackups --> FeatGame
    SvcBackups --> FeatLib
    SvcBackups --> FeatOnboarding
    SvcBackups --> FeatSettings
    SvcBackups --> FeatStats
    SvcDiscover --> FeatBp
    SvcDiscover --> FeatDiscover
    SvcDiscover --> FeatGame
    SvcEmulation --> FeatEmulators
    SvcEmulation --> FeatSettings
    SvcEmulation --> FeatBp
    SvcMediaTuning --> FeatController
    SvcMediaTuning --> FeatGfxTuning
    SvcMediaTuning --> FeatHud
    SvcMediaTuning --> FeatSettings
    SvcMods --> FeatMods
    SvcMods --> FeatGame
    SvcMods --> FeatGfxTuning
    SvcMods --> FeatSettings
    SvcPrefixes --> FeatGame
    SvcPrefixes --> FeatImportDialogs
    SvcPrefixes --> FeatLib
    SvcPrefixes --> FeatSettings
    SvcPrefixes --> FeatWine
    Ui -- "models + focus_zones + hooks" --> FeatLib
    Ui -- "models + focus_zones + hooks" --> FeatStats
    Ui -- "models + focus_zones + hooks" --> FeatGame
    Ui -- "models + focus_zones + hooks" --> FeatManage
    Ui -- "models + focus_zones + hooks" --> FeatDownloads
    Ui -- "models + focus_zones + hooks" --> FeatOnboarding
    Ui -- "models + focus_zones + hooks" --> FeatMods
    Ui -- "models + focus_zones + hooks" --> FeatDiscover
    Ui -- "models + focus_zones + hooks" --> FeatEmulators
    Ui -- "models + focus_zones + hooks" --> FeatWine
    Ui -- "models + focus_zones + hooks" --> FeatBp
    Ui --> SettingsRegistry
    Services --> SettingsRegistry
    Domain --> SettingsRegistry
    Core --> SettingsRegistry
    Core --> PrefixUi
    Ui --> PrefixUi
    Domain --> PrefixUi
    Services --> PrefixUi
    PrefixUi --> FeatSettings
    SettingsRegistry --> FeatSettings
    Ui -- "models + focus_zones + hooks" --> FeatSettings
    Ui -- "models + focus_zones + hooks" --> FeatExtensions
    Ui -- "models + focus_zones + hooks" --> FeatHud
    Ui -- "models + focus_zones + hooks" --> FeatGfxTuning
    Ui -- "models + focus_zones + hooks" --> FeatController
    Core --> FeatLib
    Core --> FeatStats
    Core --> FeatGame
    Core --> FeatManage
    Core --> FeatDownloads
    Core --> FeatOnboarding
    Core --> FeatMods
    Core --> FeatDiscover
    Core --> FeatEmulators
    Core --> FeatWine
    Core --> FeatBp
    Core --> FeatSettings
    Core --> FeatExtensions
    Core --> FeatHud
    Core --> FeatGfxTuning
    Core --> FeatController
    Services --> FeatLib
    Services --> FeatStats
    Services --> FeatGame
    Services --> FeatManage
    Services --> FeatDownloads
    Services --> FeatOnboarding
    Services --> FeatMods
    Services --> FeatDiscover
    Services --> FeatEmulators
    Services --> FeatWine
    Services --> FeatBp
    Services --> FeatSettings
    Services --> FeatExtensions
    Services --> FeatHud
    Services --> FeatGfxTuning
    Services --> FeatController
    Domain --> FeatLib
    Domain --> FeatGame
    Domain --> FeatManage
    Mods --> FeatMods
    Extras --> FeatOnboarding
    Extras --> FeatDiscover
    Engines --> FeatEmulators
    Extras --> FeatEmulators
    Runtime --> FeatEmulators
    Runtime --> FeatWine
    Domain --> FeatSettings
    Extensions --> FeatExtensions
    Packs --> FeatExtensions
    Runtime --> FeatHud
    Runtime --> FeatGfxTuning
    Reshade --> FeatGfxTuning
    Runtime --> FeatController
    Engines --> FeatStats
    Engines --> FeatBp

    Core --> AppBin
    Secrets --> AppBin
    Runtime --> AppBin
    Engines --> AppBin
    Extras --> AppBin
    Ui --> AppBin
    FeatBackupsUi --> AppBin
    FeatLib --> AppBin
    FeatStats --> AppBin
    FeatGame --> AppBin
    FeatManage --> AppBin
    FeatDownloads --> AppBin
    FeatOnboarding --> AppBin
    FeatMods --> AppBin
    FeatDiscover --> AppBin
    FeatEmulators --> AppBin
    FeatWine --> AppBin
    FeatBpOverlay --> AppBin
    FeatBpTuning --> AppBin
    FeatBpStore --> AppBin
    FeatBp --> AppBin
    FeatSettings --> AppBin
    FeatExtensions --> AppBin
    FeatHud --> AppBin
    FeatGfxTuning --> AppBin
    FeatController --> AppBin
    StoreAdapters --> AppBin
    BackendFacade --> AppBin
    SignInBin -- "linked on macOS/Windows; separate process on Linux" --> AppBin
```

## 3. Reactive UI, `irori-io` Runtime, `DynStore`, and `EventBus` Loop

```mermaid
sequenceDiagram
    participant View as GPUI View (UI thread)
    participant Bridge as irori_ui::run
    participant Backend as Backend (irori-io Tokio)
    participant Store as DynStore / irori-runtime
    participant Bus as EventBus (broadcast 1024)
    participant Pump as UI Event Pump (crates/ui/src/models.rs)
    participant Model as LibraryModel / StatusModel

    View->>Bridge: irori_ui::run(cx, async move { backend.refresh_or_launch(...).await })
    Bridge->>Backend: Spawn future on irori-io runtime (3 workers, 16 blocking)
    Backend->>Store: store.refresh(full) or prepare_launch + store.launch
    Store->>Bus: emit(Event::LibraryChanged(runner) or StatusChanged)
    Backend->>Backend: Debounce 30 ms, filter !is_dlc, merge overrides, sort Arc LibrarySnapshot
    Backend->>Bus: emit(Event::LibraryUpdated(revision))
    Bus->>Pump: Drain queued events in batch
    Pump->>Model: Update model once per batch and cx.notify()
    Model->>View: cx.observe callback recomputes derived state on revision change
    View->>View: Render::render (pure layout, visible_size(window), zero I/O)
```
