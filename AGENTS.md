# AGENTS.md

Canonical engineering rulebook for humans and AI coding agents working on Irori (`Rust 1.95+`, edition `2024`, `gpui-kit = "0.8.0"`). Source code on disk is ground truth whenever prose and code disagree.

## Pre-Coding Inspection Protocol

Complete these checks before writing or modifying any code:

1. Read the target module and its `Cargo.toml` first. Directory and Cargo package names differ (`crates/store-epic` -> `irori-epic`, `crates/epic` -> `irori-epic-api`, `crates/launchers` -> `irori-launchers-data`, `crates/feature-{library,game,manage,settings,bigpicture}` -> `irori-{library,game,manage,settings,bigpicture}`). Pass the package name from `Cargo.toml` or `docs/ARCHITECTURE.md` to `cargo -p`.
2. Verify GPUI and GPUI Kit signatures in `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}` before calling any component, trait, or style method. Never invent `gpui-kit` APIs.
3. Read `crates/core/src/{store,events,paths,settings,process,fs_guard}.rs` before changing backend services, store adapters, launch logic, persistence, or deletion flows.
4. Read `crates/ui/src/{state,style,surface,theme,focus_zones,i18n,models,hooks}.rs` before changing GPUI views, dialogs, layouts, navigation, controller focus, or translations.
5. Apply Irori's priority order when trade-offs arise: correctness and user-data safety > low hardware footprint > 1-click defaults and recovery > progressive disclosure for advanced settings.
6. Automate safe defaults silently (Proton/Wine/umu builds, default prefix, controllers, emulators, ROM folders, free-space drives). Require an explicit 1-click user action for destructive operations, Lutris community scripts (`Approvals` in `crates/scripts/src/consent.rs`), and large downloads.

Load secondary references only when your change touches their scope:

| Reference | Read before changing |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Workspace crate table (49 active + 4 `[patch.crates-io]` crates), dependency DAG, or reactive UI/EventBus flow |
| [SECURITY.md](SECURITY.md) | External network hosts, local sockets, `unsafe_code = "forbid"` boundaries, `irori-secrets`, `fs_guard`, or helper binaries |
| [fuzz/README.md](fuzz/README.md) | Untrusted-input parsers (`pe_parse`, `torrent_meta`, `scripts_parse`, `rich_text_html`, `archive_guard`, `playnite_litedb`) |

## Architecture and Module Boundaries

### Five-layer workspace DAG (49 active crates)

Dependencies flow strictly downward across five layers (full table and Mermaid DAG in `docs/ARCHITECTURE.md`):

1. Foundation: `irori-secrets` (`crates/secrets`) and `irori-core` (`crates/core`) have zero internal workspace dependencies; `irori-depot` (`crates/depot`) depends only on `irori-core`.
2. Protocol, archive, and companion crates: `crates/{epic,gog,amazon,itch,steam,retroachievements,xbox,msstore,msixvc,recomp,comet,gog-galaxy,launchers}` never depend directly on `irori-core`, `Paths`, `EventBus`, settings, or UI crates; callers pass endpoints, HTTP clients, and token callbacks explicitly.
3. Domain and runtime engines: `crates/{runtime,engines,scripts,mods,reshade,app-update,ludusavi,sunshine,web-downloads,file-achievements,sync,troubleshoot,extras}` never depend on concrete store adapters (`crates/store-*`) or UI crates.
4. Store adapters and backend facade:
   - `crates/store-{epic,gog,amazon,zoom,itch,xbox,steam,launchers,emulation,recomp,sideload}` implement `irori_core::Store` and expose offline constructors (`with_layout`, `with_paths`, `with_endpoints`, `with_dirs`, `with_config_dir`, or `for_account`).
   - `irori-services` (`crates/services`) has zero compile-time `crates/store-*` dependencies and drives stores via `DynStore = Arc<dyn Store>`; `MultiAccountStore` wrapping happens only in `crates/irori/src/stores.rs`.
5. UI bridge, features, and binaries:
   - `irori-ui` (`crates/ui`), `crates/feature-{library,game,manage,settings,bigpicture}`, desktop shell `irori` (`crates/irori`), and helper `irori-sign-in` (`crates/sign-in`, zero internal workspace dependencies).
   - `irori-bigpicture` stays decoupled from `crates/store-*`, while `irori-{library,game,manage,settings}` may call domain and store-specific helpers directly.
   - Feature crates never depend on each other except `irori-settings` reading `irori_bigpicture::gamepad` and `irori_bigpicture::overlay::support`; cross-feature flows use `irori_ui::hooks` and shell events.
6. Never link WebKitGTK or GTK3 into `irori` on Linux (`irori-sign-in` runs out-of-process on Linux and is linked as a fallback only on macOS/Windows), and never embed a web engine in Irori's main window.

### Correctness, safety, and module hygiene invariants

- Filter `!game.is_dlc` everywhere full games are counted, listed, or summed for playtime (`store.games()` includes DLC entries, and Epic mirrors base-game playtime onto DLC records).
- Inspect every `releaseInfo` entry on Epic titles rather than index `0` alone.
- Return `irori_core::SessionExpired` only on authoritative HTTP `400` or `401` rejections from a store token endpoint, never on timeouts, DNS errors, or `5xx` responses.
- Keep launch environment composition pure and cross-OS testable via `compose_env` (shared with `preview_launch` in `crates/runtime/src/lib.rs`) and `wrapper_env`, `generic_env_for`, and `wine_env_for` in `crates/runtime/src/env.rs`, gating Linux-only variables by `HostPlatform`.
- Build bubblewrap arguments purely via `bwrap_args` in `crates/runtime/src/sandbox.rs`, returning `SandboxUnavailable` if `iroriSandbox` is enabled and bubblewrap cannot run.
- Keep `[lints] workspace = true` on all 42 non-FFI first-party crates (`unsafe_code = "forbid"`, `unwrap_used = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`).
- Restrict `unsafe` blocks to the 6 audited OS FFI crates (`crates/{core,feature-bigpicture,irori,services,sign-in,ui}`), each with a `// SAFETY:` comment.
- Outside `#[cfg(test)]`, forbid `.unwrap()`, `.expect()`, unchecked slice indexing (`[i]`), and raw UTF-8 byte slicing (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`).
- Propagate errors with `anyhow::Context` (`{e:#}`), log unexpected recoverable failures with `tracing::warn!` instead of silent `let _ = ...`, and justify any `#[allow(...)]` attribute inline.
- Preserve Heroic-compatible camelCase settings keys (including `enviromentOptions`) and mark new serde fields `#[serde(default)]`.
- Persist JSON state atomically via `crates/core/src/json_store.rs`.
- Store tokens, cookies, passwords, and API keys exclusively via `irori-secrets` (`crates/secrets/src/lib.rs`), strip URLs from `reqwest` errors via `without_url`, and never log secrets.
- Validate recursive directory deletions with `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`), sanitize archive entries with `archive_guard` (`crates/core/src/archive_guard.rs`), and sanitize path segments with `paths::sanitize`.
- Split `.rs` files before 600 to 800 lines into a thin `<module>.rs` facade plus `<module>/*.rs` submodules (`<module>/tests.rs` past ~300 lines).
- Respect `.github/scripts/check_agent_docs.py`: new production `.rs` files have an 800-line ceiling, and entries in `.github/scripts/large_rs_baseline.json` must be removed once split to `<= 800` lines.
- Check `std` and existing workspace crates before adding `[workspace.dependencies]`, and keep `deny.toml` (`cargo deny check`) green.
- Keep vendored crates (`crates/{comet,gpui-pre-windows,gpui-pre-linux,gilrs,gilrs-core}`) synchronized with their `PATCHES.md` or `README.md` and `THIRD-PARTY-NOTICES.md`.
- Update `SECURITY.md` in the same PR whenever adding external domains, local listeners, paths outside `Paths`, or helper subprocesses.

## Runtime Efficiency and Low Hardware Footprint

- Prefer event-driven OS and kernel primitives over polling:
  - Use `pidfd_open(2)` with `poll(2)` on Linux (`crates/core/src/process.rs`, `crates/services/src/follow.rs`, `crates/app-update/src/self_update.rs`).
  - Use `notify` filesystem watchers, Tokio `Notify`/`watch`/`broadcast` channels, and blocking event readers (`crates/feature-bigpicture/src/gamepad/reader.rs`).
- Keep idle CPU at 0%: never add idle polling loops or run periodic timers when no session, download, or enabled integration requires them. Opt-in integrations stay lazy with zero startup network traffic.
- Cache stable lookups and identifiers with clean invalidation on error instead of repeating expensive IPC, D-Bus, filesystem, or network calls on hot paths:
  - Reuse `irori_core::http::client()` across requests.
  - Query local OS connectivity first (`CachedMonitor` over `ashpd::desktop::network_monitor::NetworkMonitor` on Linux, `GetNetworkConnectivityHint` on Windows, and `SCNetworkReachabilityGetFlags` on macOS in `crates/services/src/network.rs`) before any HTTP `generate_204` fallback.
  - Cache per-binary CLI probes (`gamescope_new_cli` in `crates/runtime/src/lib.rs`) and persist `(path, size, mtime)` caches for storage sizes, screenshots, ROM scanning, and BIOS hashes.
- Never run blocking or heavy work on the GPUI UI thread or inside `Render::render`: forbid `std::fs` (`.exists()`, `.is_file()`, `.metadata()`, `read_to_string`), SQLite, OS keyring access, network calls, subprocesses, `Regex::new`, and full-library sorting or cloning on the UI thread.
- Dispatch backend futures via `irori_ui::run` or `irori_ui::run_infallible` (`crates/ui/src/state.rs`) onto `irori-io` (`3` workers, `16` blocking threads in `crates/services/src/lib.rs`) or `backend.spawn_blocking`.
- Never hold `parking_lot` lock guards across `.await` points.
- Inside GPUI dialog callbacks, schedule follow-up window updates with `cx.defer` to avoid re-entrant `WindowHandle::update` failures.
- Subscribe UI views to `Event::LibraryUpdated` via `models(cx)` (`crates/ui/src/models.rs`), never raw `Event::LibraryChanged`, and derive filtered or sorted slices inside `cx.observe` callbacks keyed by revision rather than per frame.
- Virtualize lists and grids past ~50 items (`v_virtual_list`, `List`, `DataTable`), cap concurrent image decodes (`MAX_DECODES = 2` in `crates/ui/src/art.rs`), and wrap art-heavy views in `LruImageCache::new(n, cx)`.
- Release main-window state when hiding to tray (`crates/irori/src/tray_hide.rs`), keep `Store::init` disk-only, cancel tasks and child processes on `Drop`, enforce explicit timeouts and `MAX_*_BYTES` caps on network/archive/binary readers, and box large async futures (`Box::pin(...)`) within `future-size-threshold = 12288` (`clippy.toml`).

## Responsive UI: Steam Deck (16:10), 16:9, and Ultrawide (21:9 / 32:9)

- Use `gpui-kit = "0.8.0"` theme tokens (`cx.theme().*`) and `crates/ui/src/surface.rs` helpers (`surface`, `glass_panel`, `hairline`, `elevation_shadow`) backed by `assets/themes/irori.json` (`website/src/styles/global.css` for `website/` and HTML mockups).
- Express spacing, sizing, and breakpoints in `rem` (`1 rem = 18 px` on desktop via `DESKTOP_INTERFACE_SCALE = 1.125` in `crates/ui/src/theme.rs`; `1 rem = 16 px * zoom` in Big Picture).
- Never use raw color literals or `px(...)` except `1px` hairlines, `px(999.)` pill radii, and intrinsic artwork dimensions.
- Always compute window dimensions from `irori_ui::style::visible_size(window)` and `visible_bounds(window)` (`crates/ui/src/style.rs`), which subtract the `20 px` per-side Linux CSD shadow margin. Never size views, dialogs, or overlays from `window.viewport_size()`, and read modal dim from `theme::modal_dim`.
- Steam Deck (`1280x800`, `16:10`, 100% to 200% scale, handheld viewing distance):
  - Auto-enter Big Picture when `XDG_CURRENT_DESKTOP=gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`).
  - Keep primary interactive controls `>= 2.0 rem` tall and primary/body text `>= 0.8125 rem` (`14.6 px` desktop / `13 px` at `100%` Big Picture `16 px` base).
  - Account for tight vertical height (`1280x800` leaves `~42.2 rem` usable desktop height after Linux CSD inset; Big Picture compacts below `COMPACT_BELOW = 40.0` in `crates/feature-bigpicture/src/layout/mod.rs`) with internal `overflow_y_scrollbar()` containers so footers and CTAs never clip.
  - Clamp dialog widths to `.min(vis.width - rem * 4.0)` and collapse auxiliary desktop rails below `sidebar::NARROW_WINDOW_REM` (`68.0 rem` in `crates/irori/src/sidebar.rs`).
- Standard `16:9` (`1920x1080`, `2560x1440`, `3840x2160`, default window `1440x900` in `crates/core/src/settings/ui.rs`) and narrow/tiling windows (down to placement floor `960x600` and resize minimum `800x540` in `crates/irori/src/placement.rs`):
  - Avoid card-in-card cages and button walls, and keep at most one `.primary()` CTA per region.
  - Maintain WCAG contrast (`style::legible`: `4.5:1` text, `3:1` icons) and leave 30% to 40% horizontal label room for longer translations.
- Ultrawide `21:9` (`2560x1080`, `3440x1440`) and super-ultrawide `32:9` (`5120x1440`):
  - Let multi-column grids, shelves, Master-Detail hubs, and Bento cards expand fluidly across `ULTRAWIDE_REM = 112.` and `SUPERWIDE_REM = 155.` (`crates/feature-game/src/page/mod.rs`) and `FOCUS_PAGE_MIN_REM = 50.0` (`crates/feature-library/src/layouts.rs`), preserving cover/hero aspect ratios via `ObjectFit`.
  - Cap single-column forms and reading prose at `48` to `52 rem` (`crates/ui/src/components/page.rs`, `crates/feature-settings/src/view.rs`) and wide rich-media panels or dialogs at `64` to `68 rem` (`crates/ui/src/rich_text/news_view.rs`).
- Controller, D-pad, and keyboard focus navigation:
  - Register desktop directional focus containers via `irori_ui::focus_zones::register_zone` (`ZoneSlot::{Sidebar, SubNav, Content}`, `PrevTab`/`NextTab` `LB`/`RB` actions, and `grid_step` in `crates/ui/src/focus_zones.rs`).
  - Mark custom clickable elements `.keyboard_focusable(cx)` with a stable `id`, call `cx.propagate()` when arrow navigation crosses a list or grid edge, and never bind `F24` (reserved by `crates/feature-bigpicture/src/gamepad/pointer.rs`).
- Pair flex text children with `.min_w_0()` + `.truncate()` and sibling icons/badges with `.flex_shrink_0()`.
- Run zero idle animations and honor `irori_ui::style::reduce_motion(cx)`.
- Preview non-trivial UI redesigns in `/tmp/irori-mockup-<slug>.html` across dark/light and `16:10`/`16:9`/`21:9`/`32:9`/narrow viewports before compiling Rust (never commit mockups or PNGs).

## Localization Across All 19 Languages (i18n)

- Irori ships 19 interface languages in `irori_ui::i18n::LANGUAGES` (`crates/ui/src/i18n.rs`), in exact order: `en`, `cs`, `de`, `es`, `fr`, `it`, `nl`, `pl`, `pt`, `pt_BR`, `ro`, `sv`, `tr`, `ru`, `uk`, `ja`, `ko`, `zh_Hans`, `zh_Hant`.
- Seven crates own flat UTF-8 JSON catalogs (`2`-space indent, no nested objects): `crates/ui/locales/*.json` (`ui.`), `crates/irori/locales/*.json` (`shell.`), `crates/feature-library/locales/*.json` (`library.`), `crates/feature-game/locales/*.json` (`game.`), `crates/feature-settings/locales/*.json` (`settings.`), `crates/feature-manage/locales/*.json` (`manage.`), and `crates/feature-bigpicture/locales/*.json` (`bigpicture.`).
- Forbid hardcoded user-facing strings in Rust. Route visible text through `irori_ui::i18n::{t, t_args}` using static key literals (`game.uninstall.title`), complete sentences (never fragment concatenation), explicit `_one` / `_other` literal branches for plurals (never `format!`-assembled keys), `snake_case` `{placeholder}` tokens, and unaltered brand/tool names (`Steam`, `GOG`, `Proton`, `Wine`, `DXVK`).
- Refresh retained widget labels (`Input` placeholders, `Select` options) via `irori_ui::i18n::LanguageStamp` on live language switches.
- Every pull request that adds, edits, renames, or removes a UI translation key must update all **19 `<lang>.json` files** in that crate's `locales/` directory in the same PR with exact `{placeholder}` parity across all 19 locales, and remove unused keys everywhere.
- At runtime (`crates/ui/src/i18n.rs`), `resolve_locale` maps OS/BCP-47 tags (`pt-BR` -> `pt_BR`, `zh-TW`/`zh-HK` -> `zh_Hant`, `zh-CN` -> `zh_Hans`) and falls back to `en.json` only for legacy untranslated keys.
- Run `cargo test --locked -p irori-ui -p irori -p irori-library -p irori-game -p irori-manage -p irori-settings -p irori-bigpicture --profile ci` to check JSON syntax, `LANGUAGES` order, prefixes, non-blank values, orphan non-English keys, `{placeholder}` parity, and `en.json` source coverage (plus unused-key checks in `crates/feature-manage/src/i18n.rs` and `crates/feature-bigpicture/src/lib.rs`).
- Because those Rust tests tolerate missing non-English keys for legacy strings, also confirm `git diff --stat -- 'crates/*/locales/*.json'` touches all 19 `<lang>.json` files per modified crate and verify via `irori_ui::i18n::missing_keys` (or key-set diffing against `en.json`) that zero newly added keys are missing in the 18 non-English catalogs.

## Verification Commands and Pull Request Gate

Run verification from the repository root before opening or updating a pull request:

| Check | Command |
| --- | --- |
| Formatting | `cargo fmt --all -- --check` |
| Workspace lints (CI parity) | `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` |
| Offline test suite | `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci` (omit `xvfb-run -a` on macOS, Windows, or active Linux displays; CI runs `cargo nextest run --locked --workspace --no-fail-fast --cargo-profile ci` plus `cargo test --doc --locked --workspace --profile ci`) |
| Fast local binaries | `cargo build --locked --profile quick -p irori -p irori-sign-in` (`--profile profiling` for `perf` or `heaptrack`) |
| Dependency & license policy | `cargo deny check` |
| Packaging regression tests | `python3 -m unittest discover -s packaging -p "test_*.py"` |
| CI & PR guardrail tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` |
| Agent docs & Mermaid sync | `python3 .github/scripts/check_agent_docs.py` |
| External host inventory | `python3 .github/scripts/check_security_domains.py` |
| UI aspect-ratio captures | `website/scripts/screenshots/pr_shot.sh --preset matrix` (isolated `IRORI_HOME`; attach dark/light captures in PR body without committing PNGs) |

### Deterministic offline testing and PR metadata rules

- Every bug fix requires an offline regression test that fails without the fix.
- Never touch live networks, `$HOME`, real store accounts, OS keyrings, host Windows `SystemRoot`/registry when testing Wine prefixes, or POSIX-only `/usr/bin/true`.
- Isolate test state with `tempfile`, `Paths::init(Paths::under(tmp))`, offline store constructors (`with_layout`, `with_paths`, `with_endpoints`, `with_dirs`, `with_config_dir`, `for_account`), `irori_depot::test_server::TestServer`, and `crate::shell::title_bar_tests::lock_tour_test()` (`crates/irori/src/shell.rs`) when testing guided-tour state.
- For GPUI UI tests (`#[gpui_kit::test]`), declare `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }` under `[dev-dependencies]`; never enable `gpui-kit`'s `test-support` feature.
- Follow `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`: name branches `<type>/<short-kebab-description>` matching PR title `<type>(<scope>): <summary>` or `<type>: <summary>` (`<= 72` chars, lower-case summary, no trailing period; types `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`) targeting `main`.
- Start every PR body with `## Plain-language summary` (plain user-facing prose, no fenced code blocks) followed by `## Technical details`, list exact checks run and any unverified platforms or viewports, and validate with `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base main --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>` before `gh pr create`.
