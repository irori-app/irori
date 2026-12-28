# Feature Map

Live index mapping every user-facing route, shell surface, shortcut, and localization catalog to its owning crate, UI view, and backend entrypoints. Verified against `Route` in `crates/ui/src/nav.rs` by `.github/scripts/check_agent_docs.py`.

## Top-Level Routes

All routes are declared in `crates/ui/src/nav.rs`, instantiated in `crates/irori/src/pages.rs`, and parsed from `irori://` URIs in `crates/irori/src/cli.rs`.

| Route | Deep link (`irori://`) | Shortcut (`actions.rs`) | View struct and entrypoint | Package | Lifecycle and primary collaborators |
| --- | --- | --- | --- | --- | --- |
| `Route::Library` | `irori://library` | `Ctrl+1` | `LibraryView` (`crates/feature-library/src/view.rs`) | `irori-library` | Stays mounted while open; clears inactive caches on leave. Routing in `crates/irori/src/routing.rs`. |
| `Route::Game` | `irori://game/<id>`, `irori://open/<id>` | None | `GamePage` (`crates/feature-game/src/page/mod.rs`) | `irori-game` | Rebuilt per visit; clears media caches on leave. Uses `irori-services`, `irori-extras`, `irori-mods`. |
| `Route::Downloads` | `irori://downloads`, `irori://updates` | `Ctrl+2` | `DownloadsView` (`crates/feature-downloads/src/downloads/mod.rs`) | `irori-downloads` | Evicted on leave when idle (keeps `DownloadsMemory`); deferred eviction while busy. |
| `Route::Stores` | `irori://stores`, `irori://accounts` | `Ctrl+3`, `Ctrl+5` | `StoresView` (`crates/feature-manage/src/stores.rs`) | `irori-manage` | Evicted on leave (keeps `StoresMemory`); collapses outer sidebar. Also handles `settings/accounts`. Hosts optional `irori-discover`, `irori-emulators` (Recomp), `irori-feature-mods`, and `irori-extensions-ui` (Installed Addons & Community Catalog) sub-tabs via `irori_ui::hooks`. |
| `Route::Settings` | `irori://settings[/<section>]` | `Ctrl+,` | `SettingsView` (`crates/feature-settings/src/view.rs`) | `irori-settings` | Evicted on leave when idle (keeps `SettingsMemory`); collapses outer sidebar. Hosts optional `irori-extensions-ui` (`appearance` 6-slot Pack Slots + diagnostics and `addons` / `extensions`), `irori-hud`, `irori-controller`, and `irori-backups-ui` panels via `irori_ui::hooks`. |
| `Route::GameSettings` | None | None | `GameSettingsView` (`crates/feature-settings/src/game_view.rs`) | `irori-settings` | Rebuilt per visit; collapses outer sidebar. Hosts optional `irori-hud`, `irori-graphics-tuning`, `irori-controller`, and `irori-backups-ui` panels via `irori_ui::hooks`. |
| `Route::WineManager` | `irori://wine` | `Ctrl+4` | `SettingsView` (`wine-manager` section) | `irori-settings` | Opens inside `SettingsView` (`crates/feature-settings/src/view.rs`); backed by `crates/runtime`. |
| `Route::WinePrefix` | `irori://wine-prefix/<path>` | None | `PrefixDetailView` (`crates/feature-wine/src/wine/prefix_detail.rs`) | `irori-wine` | Per-prefix detail page (games, tools, prefix-level settings, Wine tools, linked folders, backups); backed by `crates/services-prefixes`. |
| `Route::Emulators` | `irori://emulators` | `Ctrl+7` | `SettingsView` (`emulators` section) | `irori-settings` | Opens inside `SettingsView` (`crates/feature-settings/src/view.rs`); backed by `crates/engines`. |
| `Route::Stats` | `irori://stats` | `Ctrl+6` | `StatsView` (`crates/feature-stats/src/stats/mod.rs`) | `irori-stats` | Optional (`feature-stats` default-on); rebuilt on each visit for fresh totals. |
| `Route::YearInReview` | `irori://stats/year[/<year>]` | None | `YearReviewView` (`crates/feature-stats/src/stats/year/view.rs`) | `irori-stats` | Optional (`feature-stats` default-on); rebuilt on each visit. `None` opens the default review year. |
| `Route::BigPicture` | `irori://bigpicture`, `irori://console` | `Ctrl+Shift+B` | `BigPictureView` (`crates/feature-bigpicture/src/view/mod.rs`) | `irori-bigpicture` | Rebuilt on each visit; auto-entered on `gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`). |
| `Route::Onboarding` | None | None | `OnboardingView` (`crates/feature-onboarding/src/onboarding/mod.rs`) | `irori-onboarding` | First-run welcome and setup flow; rebuilt per visit. |

## Shell Surfaces and Cross-Cutting Flows

| Surface or flow | Entrypoint | Notes |
| --- | --- | --- |
| Main window shell | `crates/irori/src/shell.rs` | Root GPUI window, frame chrome, focus host, conditional floating `TrialBar` overlay during Quick Peek or `TrialSession`, `RecoveredFromTrialCrash` startup notice, and guided tour lock (`title_bar_tests::lock_tour_test`). |
| Sidebar navigation | `crates/irori/src/sidebar.rs` | Collapses below `NARROW_WINDOW_REM` (`68.0 rem`) and on routes with inner nav rails; mounts up to 6 declarative extension `sidebar_page` entries when enabled. |
| Title bar | `crates/irori/src/title_bar.rs` | Window controls, back/forward history, and status indicators. |
| Command palette | `crates/irori/src/palette/mod.rs` | Opened with `Ctrl+K` or `Ctrl+P`; searches games, routes, commands (including Packs & Appearance, Extensions & Catalog, and active pack trial A/B compare or discard), and settings. |
| Quick launch | `crates/irori/src/quick_launch.rs` | Triggered via `irori://quick-launch` for fast game launch without full shell. |
| System tray and hide | `crates/irori/src/tray.rs`, `crates/irori/src/tray_hide.rs` | Releases main-window state and sweeps executor heaps when hidden to tray. |
| Store registry | `crates/irori/src/stores.rs` | Only place that wraps store adapters in `MultiAccountStore`; `irori-services` sees `DynStore`. |
| External launch and IPC | `crates/irori/src/external_launch.rs`, `crates/irori/src/instance.rs`, `crates/extras/src/protocol.rs` | Single-instance forwarding for `irori://launch/<id>`, `irori://addon/<id>` (validated preview and consent intent only), `--safe-mode`, CLI args, and `ShellCommand`. |
| Import and art dialogs | `crates/feature-import-dialogs/src/lib.rs` | Sideload/emulator add-game dialog, Lutris script installer (`irori://lutris/<slug>`), metadata fetcher, online art picker (`ART_PICKER_CONTEXT`), and Heroic launcher-data import. |
| Optional overlay styles | `crates/packs/src/drawer.rs`, `crates/feature-bp-overlay/src/overlay/drawer/appearance.rs` | Native focus, accessibility, fixed transition timeline and protected controls |
| Optional Home layouts | `crates/ui-bigpicture/src/pack_runtime/regions.rs`, `crates/packs/src/regions.rs` | Anonymous shelf groups and native Home sizing |
| Optional game layouts | `crates/packs/src/regions.rs`, `crates/feature-game/src/page/` | Experimental native regions, fallback and focus recovery. See [Cinema and Compact](../crates/packs/examples/README.md) |
| Theme Studio | `crates/feature-extensions/src/appearance/studio/` | Local editor, fictional card samples, side by side comparison, author controls and confirmed offline submission |
| Editable theme designs | `crates/packs/src/share/studio.rs`, `crates/packs/src/share/history.rs` | Versioned local drafts, bounded undo and redo shared with the Big Screen editor, and release packet preparation. |
| Share appearance | `crates/feature-extensions/src/appearance`, `crates/packs/src/share`, `crates/ui-bigpicture/src/appearance.rs` | The Desktop Appearance panel can review and export portable visuals. Big Screen registers a snapshot callback. Only explicit attachments can add media. |
| Selective themes | `crates/packs/src/composition.rs`, `crates/ui-bigpicture/src/theme/pack.rs` | v2 targets constrain the two visual slots. Big Screen accepts an independent seed. Preview and Keep preserve unrelated visual selections. |
| Author options | `crates/addon-options`, `crates/packs/src/options.rs`, `crates/feature-extensions/src/author_options` | Validated choices feed visual slots before local overrides and read-only extension settings in `crates/extensions/src/ext_host/options.rs`. |
| Addon creator review | `crates/packs/src/submission.rs`, `crates/irori/src/headless/addons.rs` | The pack and extension CLI commands prepare a local submission or withdrawal, check a confirmation digest and keep catalog signing outside the creator kit. See [Preparing a release](EXTENSIONS.md#24-preparing-a-release-or-withdrawal). |
| Extensions and declarative packs | `crates/extensions/src/lib.rs`, `crates/packs/src/lib.rs`, `crates/store-extension/src/lib.rs`, `crates/feature-extensions/src/lib.rs`, `crates/ext-host/src/main.rs` | Unified Addons UI wired via `AddonsHooks`: 6-slot `PackSlotsPrefs` and `ValidationReport` `--fix` in `Settings > Appearance`, Installed Addons and signed Community Catalog in `Stores > Addons`, Quick Peek and floating `TrialBar`, declarative `game_card_badge`/`game_page_section`/`sidebar_page`/`bigpicture_shelf` slots, 5 non-store hooks, Big Picture `Packs` pane (`crates/ui-bigpicture/src/pack_runtime.rs`), `irori://addon/<id>` preview, `--ext-dev <dir>` consent, boot-sentinel `--safe-mode` and `active_trial` recovery, store adapters (`Runner::Extension`), and lazy QuickJS worker (`irori-ext-host`). |
| Lutris and Playnite import | `crates/irori/src/lutris.rs`, `crates/irori/src/playnite.rs` | Importers and `irori://lutris/<slug>` handling; script consent in `crates/scripts/src/consent.rs`. |
| App update prompt | `crates/irori/src/app_update.rs` | Surfaces updates and routes users to `Route::Downloads`; backed by `crates/app-update`. |
| Deals alerts | `crates/irori/src/deals_alerts.rs` | Notification dispatch for deal feed matches. |
| Save and prefix backups UI | `crates/feature-backups-ui/src/lib.rs` | `SaveBackupsPanel`, `LudusaviPanel`, saves submenu, and Wine/Proton prefix backup dialogs wired via `irori_ui::hooks::BackupsHooks`. |
| Shared UI bridge | `crates/ui/src/state.rs`, `crates/ui/src/models.rs` | Exposes `backend(cx)`, `run`, `run_infallible`, `models(cx)`, `art` (backed by `irori_services::art_cache`), and observable `Event::LibraryUpdated`. |
| Pure UI primitives | `crates/ui-kit/src/lib.rs` | Backend-free GPUI controls, `focus_zones`, `middle_scroll`, `motion`, `style`, `surface`, and `tooltip` (`gpui-kit` only; re-exported by `irori-ui`). |
| Shared UI components | `crates/ui/src/components/mod.rs` | Domain-aware components (logos, covers, backdrops, dialogs) plus re-exports of `irori-ui-kit` (`UiColors` in `crates/ui/src/theme.rs`). |
| Sign-in helper | `crates/sign-in/src/main.rs` | Standalone Wry/Tao OAuth and web-session helper (Microsoft, Battle.net, Game Jolt, PSN, store windows; separate process on Linux to keep WebKitGTK out of `irori`). |
| In-game Quick Access | `crates/feature-bp-overlay/src/overlay/drawer.rs` | Linux follows the running game's monitor using X11 RandR 1.5 or logical window geometry where Hyprland, Sway or KWin expose it. Ambiguous windows use the drawer's output, then the primary. With neither available, Wayland chooses. A forced compositor close releases input. |
| Windows in-game Quick Access | `crates/feature-bp-overlay/src/overlay/drawer/windows.rs` | Ctrl+Shift+O and optional Back+Start open a popup on the foreground game's monitor. Windows uses the game window, process and launch to validate focus. Alt+Tab dismisses the popup. Exclusive Direct3D or refused focus falls back to Big Picture. XInput remains shared. |
| Linux gaming session | `crates/session/src/main.rs` | Standalone Wayland session launcher (`kwin_wayland`, `sway`, `gamescope`). |

## Global Keyboard Shortcuts

Defined in `crates/irori/src/actions.rs` (on macOS `Ctrl` maps to `Cmd` via `primary(...)`).

| Action | Binding | macOS alias |
| --- | --- | --- |
| Go back / forward | `alt-left`, `alt-right` | `cmd-[`, `cmd-]` |
| Open command palette | `ctrl-k`, `ctrl-p` | `cmd-k`, `cmd-p` |
| Switch top-level routes | `ctrl-1`..`ctrl-7`, `ctrl-,` | `cmd-1`..`cmd-7`, `cmd-,` |
| Refresh library | `ctrl-r`, `f5` | `cmd-r`, `f5` |
| Toggle sidebar | `ctrl-b` | `cmd-b` |
| Toggle fullscreen | `f11` | `ctrl-cmd-f` |
| Enter Big Picture | `ctrl-shift-b` | `cmd-shift-b` |
| Pick random game | `ctrl-shift-g` | `cmd-shift-g` |
| Zoom in / out / reset | `ctrl-=`, `ctrl--`, `ctrl-0` | `cmd-=`, `cmd--`, `cmd-0` |
| Quit | `ctrl-q` | `cmd-q` |

Gamepad and keyboard focus zones are coordinated through `crates/ui-kit/src/focus_zones.rs` (re-exported as `irori_ui::focus_zones`; `ZoneSlot::{Sidebar,SubNav,Content}`, `PrevTab`/`NextTab` on `LB`/`RB`). Never bind `F24` (`crates/feature-bp-overlay/src/gamepad/pointer.rs`).

## Localization Catalogs

The following UI crates ship flat UTF-8 JSON catalogs across 19 locales (`en`, `cs`, `de`, `es`, `fr`, `it`, `nl`, `pl`, `pt`, `pt_BR`, `ro`, `sv`, `tr`, `ru`, `uk`, `ja`, `ko`, `zh_Hans`, `zh_Hant`) ordered as in `irori_ui::i18n::LANGUAGES` (`crates/ui/src/i18n.rs`).

| Crate directory | Package | Key prefix |
| --- | --- | --- |
| `crates/ui/locales/` | `irori-ui` | `ui.` |
| `crates/irori/locales/` | `irori` | `shell.` |
| `crates/feature-library/locales/` | `irori-library` | `library.` |
| `crates/feature-game/locales/` | `irori-game` | `game.` |
| `crates/feature-settings/locales/` | `irori-settings` | `settings.` |
| `crates/feature-extensions/locales/` | `irori-extensions-ui` | `addons.` |
| `crates/feature-manage/locales/` | `irori-manage` | `manage.` |
| `crates/feature-bigpicture/locales/` | `irori-bigpicture` | `bigpicture.` |
