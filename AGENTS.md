# AGENTS.md

Canonical rulebook for humans and AI coding agents working on Irori (`Rust 1.95+`, edition `2024`,
`gpui-kit = "0.8.0"`). Source code on disk is ground truth.

## Pre-Coding Inspection Protocol

1. Read the target module and its `Cargo.toml` first. Directory and Cargo package names differ
   (`crates/store-epic` -> `irori-epic`, `crates/epic` -> `irori-epic-api`, `crates/launchers` ->
   `irori-launchers-data`, `crates/feature-*` -> `irori-*` as in `crates/feature-game` ->
   `irori-game`). Pass the package name to `cargo -p`.
2. Verify GPUI signatures in `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}`
   before calling any component, trait, or style method. Never invent `gpui-kit` APIs.
3. Read `crates/core/src/{store,events,paths,settings,process,fs_guard}.rs` before changing backend
   services, store adapters, launch logic, persistence, or deletion flows.
4. Read `crates/ui/src/{state,style,surface,theme,focus_zones,i18n,models,hooks}.rs` before changing
   GPUI views, dialogs, layouts, navigation, controller focus, or translations.
5. Priority order: correctness and user-data safety > low hardware footprint > 1-click defaults and
   recovery > progressive disclosure.
6. Automate safe defaults silently (Proton/Wine/umu builds, default prefix, controllers, emulators,
   ROM folders, free-space drives). Require an explicit 1-click action for destructive operations,
   Lutris scripts (`Approvals` in `crates/scripts/src/consent.rs`), and large downloads.

| Reference | Read before changing |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Crate map (active and `[patch.crates-io]` crates), dependency DAG, or UI/EventBus flow |
| [SECURITY.md](SECURITY.md) | External hosts, local sockets, `unsafe_code`, `irori-secrets`, or `fs_guard` |
| [fuzz/README.md](fuzz/README.md) | Fuzz targets (`pe_parse`, `torrent_meta`, `scripts_parse`, `rich_text_html`, `archive_guard`, `playnite_litedb`) |

## Architecture and Module Boundaries

### Five-layer workspace DAG

Dependencies flow strictly downward (`docs/ARCHITECTURE.md`):

1. Foundation: `crates/secrets` (`irori-secrets`) and `crates/core` (`irori-core`) have zero workspace
   deps; `crates/depot` (`irori-depot`) depends only on `irori-core`.
2. Protocol, archive, and companion crates: `crates/{epic,gog,amazon,itch,steam,retroachievements,xbox,msstore,msixvc,recomp,psn,comet,gog-galaxy,launchers}`
   never depend on `irori-core`, `Paths`, `EventBus`, settings, or UI crates; pass endpoints, HTTP
   clients, and token callbacks explicitly.
3. Domain and runtime engines: `crates/{runtime,engines,scripts,mods,reshade,app-update,ludusavi,sunshine,web-downloads,file-achievements,sync,troubleshoot,extras}`
   never depend on `crates/store-*` or UI crates.
4. Store adapters and backend facade:
   - `crates/store-{epic,gog,amazon,zoom,itch,xbox,steam,launchers,emulation,recomp,psn,sideload}`
     implement `irori_core::Store` with offline constructors (`with_layout`, `with_paths`,
     `with_endpoints`, `with_dirs`, `with_config_dir`, `for_account`).
   - `crates/services` (`irori-services`) has zero compile-time `crates/store-*` deps and drives stores
     via `DynStore = Arc<dyn Store>`; `MultiAccountStore` wrapping lives only in `crates/irori/src/stores.rs`.
5. UI bridge, features, and binaries:
   - `crates/ui` (`irori-ui`), `crates/feature-{library,game,manage,settings,bigpicture}`, shell
     `crates/irori` (`irori`), and helper `crates/sign-in` (`irori-sign-in`, zero workspace deps).
   - `irori-bigpicture` stays decoupled from `crates/store-*`. `irori-{library,game,manage,settings}`
     may call domain and store helpers directly; `irori-game` and `irori-manage` also call
     `irori-recomp-api` (`crates/recomp`) and `irori-retroachievements-api` (`crates/retroachievements`).
   - Feature crates stay independent except `irori-settings` reading
     `irori_bigpicture::{gamepad,overlay::support}`; cross-feature flows use `irori_ui::hooks` and events.
6. Never link WebKitGTK or GTK3 into `irori` on Linux (`irori-sign-in` runs out-of-process on Linux and
   links as a fallback only on macOS/Windows), and never embed a web engine in Irori's main window.

### Correctness, safety, and platform invariants

- Filter `!game.is_dlc` everywhere full games are counted, listed, or summed for playtime (`store.games()`
  includes DLC, and Epic mirrors base playtime onto DLC records).
- Inspect every Epic `releaseInfo` entry, never index `0` alone.
- Return `irori_core::SessionExpired` only on token-endpoint HTTP `400`/`401`, never timeouts, DNS, or `5xx`.
- Keep launch env pure via `compose_env` (`preview_launch` in `crates/runtime/src/lib.rs`) and
  `{wrapper_env,generic_env_for,wine_env_for}` in `crates/runtime/src/env.rs`, gated by `HostPlatform`.
- Build bubblewrap args via `bwrap_args` (`crates/runtime/src/sandbox.rs`); return `SandboxUnavailable`
  when `iroriSandbox` is on and bubblewrap cannot run.
- Keep `[lints] workspace = true` on every non-FFI first-party crate (`unsafe_code = "forbid"`,
  `unwrap_used = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`).
- Restrict `unsafe` (with `// SAFETY:`) to the 6 OS FFI crates
  (`crates/{core,feature-bigpicture,irori,services,sign-in,ui}`), which mirror `[lints.clippy]`.
- Outside `#[cfg(test)]`, forbid `.unwrap()`, `.expect()`, unchecked `[i]`, and raw UTF-8 byte slicing
  (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`).
- Use `anyhow::Context` (`{e:#}`), `tracing::warn!` instead of silent `let _ = ...`, and inline
  justifications on any `#[allow(...)]`.
- Preserve Heroic camelCase settings keys (`enviromentOptions`), mark new serde fields
  `#[serde(default)]`, and persist JSON atomically via `crates/core/src/json_store.rs`.
- Store secrets exclusively via `irori-secrets` (`crates/secrets/src/lib.rs`), strip URLs from `reqwest`
  errors via `without_url`, and never log secrets.
- Guard recursive deletes with `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`), archive
  paths with `archive_guard` (`crates/core/src/archive_guard.rs`), and filenames with `paths::sanitize`.
- On Linux, configure D-Bus crates (`zbus`, `ashpd`, `ksni`) with `default-features = false` and
  `async-io`, never `zbus`'s `tokio` backend (panics across GPUI threads).
- On macOS, binaries must pass `packaging/package.py`'s `otool -L` check (`/System/Library/` and
  `/usr/lib/` dylibs only).
- Split `.rs` files before 600 to 800 lines into `<module>.rs` + `<module>/*.rs` (`<module>/tests.rs`
  past ~300 lines). `check_agent_docs.py` enforces an 800-line ceiling on new production `.rs` files
  and ratchets `.github/scripts/large_rs_baseline.json`.
- Document invariants, protocol/OS constraints, and non-obvious traps in `//!` at every first-party
  crate entrypoint (`crates/*/src/{lib,main}.rs`, enforced by `check_agent_docs.py`) and in complex
  domain/protocol modules; omit redundant comments that repeat names/types or narrate git history.
- Prefer `std` and existing workspace deps (`cargo deny check`); sync
  `crates/{comet,gpui-pre,gpui-pre-windows,gpui-pre-linux,gpui-pre-wgpu,gilrs,gilrs-core}` with `PATCHES.md`/`README.md` and
  `THIRD-PARTY-NOTICES.md`; update `SECURITY.md` when adding hosts, sockets, paths, or helpers.

## Runtime Efficiency and Low Hardware Footprint

- Prefer event-driven OS primitives over polling: `pidfd_open(2)` + `poll(2)` on Linux
  (`crates/core/src/process.rs`, `crates/services/src/follow.rs`, `crates/app-update/src/self_update.rs`),
  `notify` watchers, Tokio `Notify`/`watch`/`broadcast`, and blocking readers
  (`crates/feature-bigpicture/src/gamepad/reader.rs`).
- Keep 0% idle CPU: no idle polling, no timers without an active session/download/integration, and zero
  startup network traffic from opt-in integrations.
- Cache stable lookups with clean error invalidation instead of repeating IPC, D-Bus, FS, or HTTP calls:
  - Reuse `irori_core::http::client()`.
  - Query OS connectivity locally first (`CachedMonitor` over `ashpd` on Linux, `GetNetworkConnectivityHint`
    on Windows, `SCNetworkReachabilityGetFlags` on macOS in `crates/services/src/network.rs`) before `generate_204`.
  - Cache CLI probes (`gamescope_new_cli` in `crates/runtime/src/lib.rs`) and `(path, size, mtime)`
    records for storage sizes, screenshots, ROMs, and BIOS hashes.
- Forbid blocking/heavy work on the GPUI UI thread or `Render::render` (`std::fs` including
  `.exists()`/`.is_file()`/`.metadata()`/`read_to_string`, SQLite, keyring, network, subprocesses,
  `Regex::new`, full-library sorting/cloning). Dispatch futures via `irori_ui::{run,run_infallible}`
  (`crates/ui/src/state.rs`) onto `irori-io` (`3` workers, `16` blocking threads in
  `crates/services/src/lib.rs`) or `backend.spawn_blocking`.
- Never hold `parking_lot` guards across `.await`, and use `cx.defer` inside GPUI dialog callbacks.
- Subscribe views to `Event::LibraryUpdated` via `models(cx)` (`crates/ui/src/models.rs`), never
  `Event::LibraryChanged`, computing filtered/sorted slices in `cx.observe` keyed by revision.
- Virtualize lists/grids past ~50 items (`v_virtual_list`, `List`, `DataTable`), cap image decodes
  (`MAX_DECODES = 2` in `crates/ui/src/art.rs`), wrap art views in `LruImageCache::new(n, cx)`, and
  bound in-memory `HashMap`/LRU caches by entry count or TTL.
- Release main-window state on tray hide (`crates/irori/src/tray_hide.rs`), keep `Store::init`
  disk-only, cancel tasks/children on `Drop`, enforce timeouts + `MAX_*_BYTES` caps, and box large
  futures (`Box::pin(...)`) within `future-size-threshold = 12288` (`clippy.toml`).

## Responsive UI: Steam Deck (16:10), 16:9, and Ultrawide (21:9 / 32:9)

- Use `cx.theme().*` tokens and `crates/ui/src/surface.rs` (`surface`, `glass_panel`, `hairline`,
  `elevation_shadow`) from `assets/themes/irori.json`.
- Use `rem` (`1 rem = 18 px` desktop via `DESKTOP_INTERFACE_SCALE = 1.125` in `crates/ui/src/theme.rs`;
  `1 rem = 16 px * zoom` Big Picture); forbid raw colors or `px(...)` except `1px` hairlines, `px(999.)`
  pills, and intrinsic artwork sizes.
- Size windows, dialogs, and overlays from `irori_ui::style::{visible_size,visible_bounds}`
  (`crates/ui/src/style.rs`, subtracting `20 px` per-side Linux CSD shadow), never
  `window.viewport_size()`, and use `theme::modal_dim`.
- Steam Deck (`1280x800`, `16:10`, 100% to 200% scale):
  - Auto-enter Big Picture on `XDG_CURRENT_DESKTOP=gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`).
  - Keep primary controls `>= 2.0 rem` tall and primary/body text `>= 0.8125 rem`.
  - Scroll tall regions with `overflow_y_scrollbar()` (`~42.2 rem` desktop height after CSD; Big Picture
    compacts below `COMPACT_BELOW = 40.0` in `crates/feature-bigpicture/src/layout/mod.rs`).
  - Clamp dialogs to `.min(vis.width - rem * 4.0)` and collapse rails below `sidebar::NARROW_WINDOW_REM`
    (`68.0 rem` in `crates/irori/src/sidebar.rs`).
- Standard `16:9` (`1920x1080` to `3840x2160`, default `1440x900` in `crates/core/src/settings/ui.rs`)
  and narrow windows (`960x600` floor, `800x540` min in `crates/irori/src/placement.rs`): avoid
  card-in-card cages and button walls, keep max one `.primary()` CTA per region, enforce WCAG contrast
  (`style::legible`: `4.5:1` text, `3:1` icons), and leave 30% to 40% label room.
- Ultrawide `21:9` (`2560x1080`, `3440x1440`) and `32:9` (`5120x1440`): expand grids, shelves,
  Master-Detail, and Bento layouts across `ULTRAWIDE_REM = 112.` / `SUPERWIDE_REM = 155.`
  (`crates/feature-game/src/page/mod.rs`) and `FOCUS_PAGE_MIN_REM = 50.0`
  (`crates/feature-library/src/layouts.rs`) with `ObjectFit`; cap prose/forms at `48` to `52 rem`
  (`crates/ui/src/components/page.rs`, `crates/feature-settings/src/view.rs`) and rich-media
  panels/dialogs at `64` to `68 rem` (`crates/ui/src/rich_text/news_view.rs`).
- Focus navigation: register zones via `irori_ui::focus_zones::register_zone`
  (`ZoneSlot::{Sidebar,SubNav,Content}`, `PrevTab`/`NextTab` `LB`/`RB`, `grid_step` in
  `crates/ui/src/focus_zones.rs`), mark custom clickables `.keyboard_focusable(cx)` with a stable `id`,
  call `cx.propagate()` at list/grid edges, and never bind `F24` (`crates/feature-bigpicture/src/gamepad/pointer.rs`).
- Pair flex text with `.min_w_0()` + `.truncate()` and icons/badges with `.flex_shrink_0()`. Run zero
  idle animations and honor `irori_ui::style::reduce_motion(cx)`.
- Preview UI redesigns in interactive HTML (`/tmp/irori-mockup-<slug>.html` or OS temp dir) across
  dark/light and `16:10`/`16:9`/`21:9`/`32:9`/narrow before compiling Rust (never commit mockups or
  PNGs): desktop uses `assets/themes/irori.json` (`Manrope` / `Noto Sans Mono`, `1 rem = 18 px`);
  `website/` uses `website/src/styles/global.css`.

### Minimal, low-noise UI design ("Less is more")

- Let visual hierarchy, labels, icons, and live values carry meaning; omit section intros, decorative
  subtitles, and helper paragraphs whenever a control or screen is self-evident.
- Keep buttons, tabs, and field labels to 1 to 3 words (verb or verb + noun) and avoid repeating the
  same concept across heading, subtitle, tooltip, and status badge.
- Add at most one short plain-language sentence of helper copy only when a setting is non-obvious;
  push secondary detail into tooltips, disclosures, or sub-dialogs instead of cluttering the main view.
- Limit empty states and inline banners to one short line plus an optional single action (no walls of
  text, onboarding prose, or marketing filler).
- Keep explicit, concise consequence copy on destructive actions (uninstall, delete saves/prefixes),
  script consent, and actionable errors (what failed and the recovery step).
- Default controls, tabs, and chips to `rounded_full()` capsules with `hairline()` borders, size
  segmented rails equally (`flex_1().w_0()`), and wrap `Input::appearance(false)` in a `rounded_full()`
  hairline shell.
- Prefer translucent semantic fills over stark `bg(fg)` pills, plus GPUI wireframes
  (`crates/feature-library/src/view/look/previews.rs`), semantic icons, single-row toolbars, and
  searchable count-backed drill-downs (`crates/feature-library/src/filters_panel/drilldown.rs`).

## Localization Across All 19 Languages (i18n)

- Shipped locales in `irori_ui::i18n::LANGUAGES` (`crates/ui/src/i18n.rs`), in exact order: `en`, `cs`,
  `de`, `es`, `fr`, `it`, `nl`, `pl`, `pt`, `pt_BR`, `ro`, `sv`, `tr`, `ru`, `uk`, `ja`, `ko`, `zh_Hans`, `zh_Hant`.
- Seven crates own flat UTF-8 JSON catalogs (`2`-space indent, no nesting):
  `crates/{ui,irori,feature-library,feature-game,feature-settings,feature-manage,feature-bigpicture}/locales/*.json`
  (`ui.`, `shell.`, `library.`, `game.`, `settings.`, `manage.`, `bigpicture.`).
- Forbid hardcoded user-facing strings in Rust:
  - Pass static key literals directly inside `irori_ui::i18n::{t,t_args}` (`t("game.uninstall.title")`,
    and `if count == 1 { t_args("..._one", ...) } else { t_args("..._other", ...) }`), never `format!`
    keys or `let key = ...` bindings (`crates/feature-manage/src/i18n.rs` scans `t("...")`/`t_args("...", ...)` calls directly).
  - Use complete localized templates (no fragment concatenation), `snake_case` `{placeholder}` tokens, and
    unaltered brand/tool names (`Steam`, `GOG`, `Proton`, `Wine`, `DXVK`).
  - Route backend notices in `crates/services` via `irori_core::Notice` `.keys("shell.notice....", ...)`
    (`crates/core/src/events.rs`), translated across all 19 `crates/irori/locales/*.json` files.
- Refresh retained widget labels (`Input`, `Select`) via `irori_ui::i18n::LanguageStamp` on live switches.
- Every PR adding, editing, renaming, or removing a UI key must update all **19 `<lang>.json` files** in
  that crate's `locales/` directory with exact `{placeholder}` parity and delete unused keys (`resolve_locale`
  in `crates/ui/src/i18n.rs` falls back to `en.json` only for legacy untranslated keys).
- Run `xvfb-run -a cargo test --locked -p irori-ui -p irori -p irori-library -p irori-game -p irori-manage -p irori-settings -p irori-bigpicture --profile ci`
  on headless Linux (omit `xvfb-run -a` on macOS/Windows/active displays): `crates/ui/src/i18n.rs`
  checks catalog syntax/order/prefixes/placeholders without scanning `crates/ui/src/`, the 6 app/feature
  crates scan `src/` (plus `crates/services/src/` for `shell.`) against `en.json`, and only `irori-manage`
  and `irori-bigpicture` fail on unused `en.json` keys.
- Verify 19-locale parity across uncommitted and branch locale edits before opening a PR (also
  enforced in CI by `.github/scripts/pr_rules.py`): `python3 .github/scripts/pr_rules.py --check-i18n`.

## Verification Commands and Pull Request Gate

| Check | Command |
| --- | --- |
| Formatting | `cargo fmt --all -- --check` |
| Workspace lints | `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` |
| Offline tests | `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci` (omit `xvfb-run -a` outside headless Linux; CI runs `cargo nextest run --locked --workspace --no-fail-fast --cargo-profile ci` + `cargo test --doc --locked --workspace --profile ci`) |
| Local binaries | `cargo build --locked --profile quick -p irori -p irori-sign-in` (`--profile profiling` for `perf`; add `--no-default-features` on `-p irori` for `heaptrack` to bypass `mimalloc`) |
| Supply chain | `cargo deny check` |
| Nix flake | `nix build .#irori-unwrapped` when changing `flake.nix`, `nix/`, Cargo manifests, system libraries, or files the build reads |
| Packaging tests | `python3 -m unittest discover -s packaging -p "test_*.py"` |
| Guardrail tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` |
| Docs & DAG sync | `python3 .github/scripts/check_agent_docs.py` |
| Host inventory | `python3 .github/scripts/check_security_domains.py` |
| UI captures | `website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://library /tmp/irori-shots` (isolated `IRORI_HOME`, never commit PNGs; CLI `gh pr create --draft` PRs list `/tmp/...` paths for human attachment) |

### Deterministic offline testing and PR metadata rules

- Every bug fix needs a failing offline regression test. Never touch live networks, `$HOME`, real
  accounts, OS keyrings, host Windows `SystemRoot`/registry, or `/usr/bin/true`.
- Isolate state with `tempfile` and offline constructors (`with_layout`, `with_paths`,
  `with_endpoints`, `with_dirs`, `with_config_dir`, `for_account`).
- `Paths::init(Paths::under(tmp))` sets a process-wide `OnceCell` (`crates/core/src/paths.rs`): keep
  its root alive for the test binary lifetime (`OnceLock<TempDir>` or `Box::leak`) instead of a
  per-test `TempDir`, and use `Backend::start_for_tests` (`crates/services/src/lib.rs`) in service/UI tests.
- Declare `irori-depot = { workspace = true, features = ["test-server"] }` in `[dev-dependencies]` for
  `irori_depot::test_server::TestServer`, and hold `crate::shell::title_bar_tests::lock_tour_test()`
  (`crates/irori/src/shell.rs`) in guided-tour tests.
- For `#[gpui_kit::test]`, declare `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }`
  in `[dev-dependencies]`; never enable `gpui-kit`'s `test-support` feature.
- Follow `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`: branch `<type>/<short-kebab>`
  matching `<type>(<scope>): <summary>` or `<type>: <summary>` (`<= 72` chars, lower-case summary, no
  trailing period; types `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`) into `main`.
- Start PR bodies with `## Plain-language summary` (plain prose, no code fences) then `## Technical details`,
  list checks run and unverified targets, and validate via `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base main --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>`.
