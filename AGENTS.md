# AGENTS.md

Canonical engineering rulebook for humans and AI coding agents working on Irori (`Rust 1.95+`, edition `2024`, `gpui-kit = "0.8.0"`). Source code on disk is ground truth whenever prose and code disagree.

## Pre-Coding Inspection Protocol

Complete these checks before writing or modifying a single line of code:

1. Read the target module and its `Cargo.toml` first. Directory names and Cargo package names differ across the workspace (`crates/store-epic` is `irori-epic`, `crates/epic` is `irori-epic-api`, `crates/launchers` is `irori-launchers-data`, and `crates/feature-{library,game,manage,settings,bigpicture}` are `irori-{library,game,manage,settings,bigpicture}`). Always pass the package name from `Cargo.toml` or `docs/ARCHITECTURE.md` to `cargo -p`.
2. Verify GPUI and GPUI Kit signatures directly in `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}` before calling any component, trait, or style method. Never guess or invent `gpui-kit` APIs.
3. Read `crates/core/src/{store,events,paths,settings,process,fs_guard}.rs` before modifying backend services, store adapters, launch logic, persistence, or deletion flows.
4. Read `crates/ui/src/{style,surface,theme,i18n,models,hooks}.rs` before modifying GPUI views, dialogs, layouts, navigation, controller focus, or translations.
5. Apply Irori's tie-breaker order whenever requirements compete: correctness and user-data safety > low hardware footprint > 1-click defaults and recovery > progressive disclosure for advanced settings.
6. Automate safe defaults silently (installed Proton/Wine/umu builds, default prefix path, connected controllers, emulators, ROM folders, and drives with free space), and require an explicit 1-click user action for destructive operations, Lutris community install scripts (`Approvals` in `crates/scripts/src/consent.rs`), and large downloads.

Load these secondary reference files only when your change touches their scope:

| Reference | Read before changing |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Workspace crate table (49 active + 3 `[patch.crates-io]` crates), dependency DAG, or reactive UI/EventBus flow |
| [SECURITY.md](SECURITY.md) | External network hosts, local sockets, `unsafe_code = "forbid"` crate boundaries, `irori-secrets`, `fs_guard`, or helper binaries |
| [fuzz/README.md](fuzz/README.md) | Untrusted-input parsers (`pe_parse`, `torrent_meta`, `scripts_parse`, `rich_text_html`, `archive_guard`, `playnite_litedb`) |

## Architecture and Module Boundaries

### Five-layer workspace DAG (49 active crates)

Dependencies flow strictly downward across five layers (full table and Mermaid DAG in `docs/ARCHITECTURE.md`):

1. Foundation: `irori-secrets` (`crates/secrets`) and `irori-core` (`crates/core`) have zero internal workspace dependencies; `irori-depot` (`crates/depot`) depends only on `irori-core`.
2. Protocol, archive, and companion crates: `crates/{epic,gog,amazon,itch,steam,retroachievements,xbox,msstore,msixvc,recomp,comet,gog-galaxy,launchers}`. Protocol crates never depend on `irori-core`, `Paths`, `EventBus`, settings, or UI crates; callers pass endpoints, HTTP clients, and token callbacks explicitly.
3. Domain and runtime engines: `crates/{runtime,engines,scripts,mods,reshade,app-update,ludusavi,sunshine,web-downloads,file-achievements,sync,troubleshoot,extras}`. Domain crates never depend on concrete store adapters (`crates/store-*`) or UI crates.
4. Store adapters and backend facade: `crates/store-{epic,gog,amazon,zoom,itch,xbox,steam,launchers,emulation,recomp,sideload}` implement `irori_core::Store` and expose offline test constructors (`with_paths`, `with_endpoints`, `with_layout`). `irori-services` (`crates/services`) drives stores strictly through `DynStore = Arc<dyn Store>`, and multi-account wrapping (`MultiAccountStore`) happens only in `crates/irori/src/stores.rs`.
5. UI bridge, features, and binaries: `irori-ui` (`crates/ui`), feature crates `crates/feature-{library,game,manage,settings,bigpicture}`, desktop shell `irori` (`crates/irori`), and standalone sign-in helper `irori-sign-in` (`crates/sign-in`). Feature crates never depend on each other except `irori-settings` reading `irori_bigpicture::gamepad` and `irori_bigpicture::overlay::support`; cross-feature flows use `irori_ui::hooks` and shell events.
6. Never link WebKitGTK or GTK3 into `irori` on Linux, and never embed a web engine in Irori's main window.

### Correctness, safety, and module hygiene invariants

- Filter `!game.is_dlc` everywhere full games are counted, listed, or summed for playtime (`store.games()` includes DLC entries, and Epic mirrors base-game playtime onto DLC records).
- Inspect every `releaseInfo` entry on Epic titles rather than index `0` alone.
- Return `irori_core::SessionExpired` only on authoritative HTTP `400` or `401` rejections from a store token endpoint, never on timeouts, DNS errors, or `5xx` responses, so transient outages never sign users out or drop cached libraries.
- Keep launch environment composition pure and cross-OS testable via `compose_env` and `wine_env_for` in `crates/runtime/src/env.rs` (gating Linux-only variables by `HostPlatform`, shared with `preview_launch`).
- Build bubblewrap arguments purely via `bwrap_args` in `crates/runtime/src/sandbox.rs`, returning `SandboxUnavailable` if `iroriSandbox` is enabled and bubblewrap cannot run.
- Keep `[lints] workspace = true` on all 42 non-FFI first-party crates (`unsafe_code = "forbid"`, `unwrap_used = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`). Only the 6 audited OS FFI crates (`crates/{core,feature-bigpicture,irori,services,sign-in,ui}`) allow `unsafe` blocks, each requiring a `// SAFETY:` justification.
- Outside `#[cfg(test)]`, forbid `.unwrap()`, `.expect()`, unchecked slice indexing (`[i]`), and raw UTF-8 byte slicing (`&s[a..b]`, `split_at`; use `.get(a..b)` or `.char_indices()`).
- Propagate errors with `anyhow::Context` (`{e:#}`), log unexpected recoverable failures with `tracing::warn!` instead of silent `let _ = ...`, and justify any `#[allow(...)]` attribute inline.
- Preserve Heroic-compatible camelCase settings keys (including `enviromentOptions`) and mark new serde fields `#[serde(default)]`.
- Persist JSON state atomically via `crates/core/src/json_store.rs`, and store all tokens, cookies, passwords, and API keys exclusively via `irori-secrets` (`crates/secrets/src/lib.rs`), stripping URLs from `reqwest` errors via `without_url` and never logging secrets.
- Validate every recursive directory deletion with `fs_guard::ensure_deletable` (`crates/core/src/fs_guard.rs`), and sanitize untrusted archive entries with `archive_guard` and path segments with `paths::sanitize`.
- Split `.rs` files before 600 to 800 lines into a thin `<module>.rs` facade plus `<module>/*.rs` submodules (`<module>/tests.rs` past ~300 lines). `.github/scripts/check_agent_docs.py` enforces an 800-line ceiling on new production `.rs` files and the ratchet in `.github/scripts/large_rs_baseline.json` (remove an entry as soon as a split brings it to 800 lines or fewer).
- Check `std` and existing workspace crates before adding dependencies to `[workspace.dependencies]`, and keep `deny.toml` (`cargo deny check`) green.
- Keep vendored crates (`crates/{comet,gpui-pre-windows,gpui-pre-linux,gilrs-core}`) in sync with their `PATCHES.md` or `README.md` and `THIRD-PARTY-NOTICES.md`.
- Update `SECURITY.md` in the same PR whenever adding external domains, local listeners, paths outside `Paths`, or helper subprocesses.

## Runtime Efficiency and Low Hardware Footprint

- Prefer event-driven OS and kernel primitives over polling: use `pidfd_open(2)` with `poll(2)` on Linux (`crates/core/src/process.rs`, `crates/services/src/follow.rs`, `crates/app-update/src/self_update.rs`), `notify` filesystem watchers, Tokio `Notify`/`watch`/`broadcast` channels, and blocking event readers (`crates/feature-bigpicture/src/gamepad/reader.rs`).
- Keep idle CPU at 0%: never add idle polling loops or run periodic timers when no session, download, or enabled integration requires them. Opt-in integrations stay strictly lazy with zero startup network traffic.
- Cache stable lookups and identifiers with clean invalidation on error rather than repeating expensive IPC, D-Bus, filesystem, or network round-trips on hot paths: reuse `irori_core::http::client()`, query local OS connectivity first (`ashpd::desktop::network_monitor::NetworkMonitor` on Linux and `GetNetworkConnectivityHint` on Windows in `crates/services/src/network.rs`), cache per-binary CLI probes (`gamescope_new_cli` in `crates/runtime/src/lib.rs`), and persist `(path, size, mtime)` caches for storage, screenshots, ROM scanning, and BIOS hashes.
- Never run blocking or heavy work on the GPUI UI thread or inside `Render::render`: forbid `std::fs` (including `.exists()`, `.is_file()`, `.metadata()`, `read_to_string`), SQLite, OS keyring access, network calls, subprocesses, `Regex::new`, and full-library sorting or cloning on the UI thread.
- Dispatch backend futures via `irori_ui::run` onto the `irori-io` Tokio runtime (`3` workers, `16` blocking threads in `crates/services/src/lib.rs`) or `backend.spawn_blocking`.
- Never hold `parking_lot` lock guards across `.await` points.
- Inside GPUI dialog callbacks (which run inside a window update), schedule follow-up window updates with `cx.defer` to avoid re-entrant `WindowHandle::update` failures.
- Subscribe UI views to `Event::LibraryUpdated` through `models(cx)` (`crates/ui/src/models.rs`), never raw `Event::LibraryChanged`, and derive filtered or sorted view slices inside `cx.observe` callbacks keyed by revision rather than per frame.
- Virtualize every list or grid past ~50 items (`v_virtual_list`, `List`, `DataTable`), cap concurrent image decodes (`MAX_DECODES = 2` in `crates/ui/src/art.rs`), and wrap art-heavy views in `LruImageCache::new(n, cx)`.
- Release main-window state when hiding to the tray (`crates/irori/src/tray_hide.rs`), keep `Store::init` strictly disk-only, cancel tasks and child processes on `Drop`, enforce explicit timeouts and `MAX_*_BYTES` caps on network/archive/binary readers, and box large async futures (`Box::pin(...)`) within `future-size-threshold = 12288` (`clippy.toml`).

## Responsive UI: Steam Deck (16:10), 16:9, and Ultrawide (21:9 / 32:9)

- Use `gpui-kit = "0.8.0"` theme tokens (`cx.theme().*`) and `crates/ui/src/surface.rs` helpers (`surface`, `glass_panel`, `hairline`, `elevation_shadow`) backed by `assets/themes/irori.json` (`website/src/styles/global.css` for `website/` and HTML mockups).
- Express spacing, sizing, and breakpoints in `rem` (`1 rem = 18 px` on desktop via `DESKTOP_INTERFACE_SCALE = 1.125` in `crates/ui/src/theme.rs`; `1 rem = 16 px * zoom` in Big Picture). Never use raw color literals, and never use `px(...)` except `1px` hairlines, `px(999.)` pill radii, and intrinsic artwork dimensions.
- Always compute window dimensions from `irori_ui::style::visible_size(window)` and `visible_bounds(window)` (`crates/ui/src/style.rs`), which subtract the `20 px` per-side Linux client-side decoration shadow margin. Never size views, dialogs, or overlays from `window.viewport_size()`, and read modal dim from `theme::modal_dim`.
- Steam Deck (`1280x800`, `16:10`, 100% to 200% scale, handheld viewing distance): auto-enter Big Picture when `XDG_CURRENT_DESKTOP=gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`), keep primary interactive controls `>= 2.0 rem` tall and primary/body text `>= 0.8125 rem` (`13 px`), compact vertical chrome when usable height drops below `42.0 rem` (`COMPACT_BELOW = 40.0` in `crates/feature-bigpicture/src/layout/mod.rs`) with internal `overflow_y_scrollbar()` scrolling so footers and CTAs never clip, clamp dialog widths to `.min(vis.width - rem * 4.0)`, and collapse auxiliary desktop rails below `sidebar::NARROW_WINDOW_REM` (`68.0 rem` in `crates/irori/src/sidebar.rs`).
- Standard `16:9` (`1920x1080`, `2560x1440`, `3840x2160`) and narrow/half-screen tiling windows (down to default `960x600` and minimum `800x540` in `crates/irori/src/placement.rs`): avoid card-in-card cages and button walls, keep at most one `.primary()` CTA per region, maintain WCAG contrast (`style::legible`: `4.5:1` text, `3:1` icons), and leave 30% to 40% horizontal label room for longer translations.
- Ultrawide `21:9` (`2560x1080`, `3440x1440`) and super-ultrawide `32:9` (`5120x1440`): let multi-column grids, shelves, Master-Detail hubs, and Bento cards expand fluidly across `ULTRAWIDE_REM = 112.` and `SUPERWIDE_REM = 155.` (`crates/feature-game/src/page/mod.rs`) and `FOCUS_PAGE_MIN_REM = 50.0` (`crates/feature-library/src/layouts.rs`), preserve cover and hero aspect ratios with `ObjectFit` without stretching, and cap single-column forms and reading prose at `48` to `74 rem` so lines never stretch across ultrawide monitors.
- Mark custom clickable elements `.keyboard_focusable(cx)` with a stable `id`, call `cx.propagate()` when arrow navigation crosses a list or grid edge so D-pad and keyboard focus never get trapped, and never bind `F24` (reserved by `crates/feature-bigpicture/src/gamepad/pointer.rs` for cursor hiding).
- Pair flex text children with `.min_w_0()` + `.truncate()` and sibling icons/badges with `.flex_shrink_0()`, and run zero idle animations while honoring `irori_ui::style::reduce_motion(cx)`.
- Preview non-trivial UI redesigns in `/tmp/irori-mockup-<slug>.html` across dark/light and `16:10`/`16:9`/`21:9`/`32:9`/narrow viewports before compiling Rust (never commit mockups or PNGs).

## Localization Across All 19 Languages (i18n)

- Irori ships 19 interface languages in `irori_ui::i18n::LANGUAGES` (`crates/ui/src/i18n.rs`), in exact registration order: `en`, `cs`, `de`, `es`, `fr`, `it`, `nl`, `pl`, `pt`, `pt_BR`, `ro`, `sv`, `tr`, `ru`, `uk`, `ja`, `ko`, `zh_Hans`, `zh_Hant`.
- Seven crates own flat UTF-8 JSON catalogs (`2`-space indentation, no nested objects) with dedicated prefixes: `crates/ui/locales/*.json` (`ui.`), `crates/irori/locales/*.json` (`shell.`), `crates/feature-library/locales/*.json` (`library.`), `crates/feature-game/locales/*.json` (`game.`), `crates/feature-settings/locales/*.json` (`settings.`), `crates/feature-manage/locales/*.json` (`manage.`), and `crates/feature-bigpicture/locales/*.json` (`bigpicture.`).
- Forbid hardcoded user-facing strings in Rust. Route every visible label, heading, button, tooltip, empty state, and error notice through `irori_ui::i18n::{t, t_args}` using static intent-based key literals (`game.uninstall.title`), complete sentences (never fragment concatenation), explicit `_one` / `_other` literal branches for plurals (never `format!`-assembled key names), `snake_case` `{placeholder}` tokens, and unaltered brand/tool names (`Steam`, `GOG`, `Proton`, `Wine`, `DXVK`). Refresh retained widget labels (`Input` placeholders, `Select` options) via `irori_ui::i18n::LanguageStamp` on live language switches.
- Every pull request that adds, edits, renames, or removes a UI translation key must update all **19 `<lang>.json` files** in that crate's `locales/` directory in the same PR with exact `{placeholder}` set parity across all 19 locales, and must remove unused keys everywhere.
- At runtime (`crates/ui/src/i18n.rs`), `resolve_locale` maps OS/BCP-47 tags (`pt-BR` to `pt_BR`, `zh-TW`/`zh-HK` to `zh_Hant`, `zh-CN` to `zh_Hans`) and falls back to `en.json` only for pre-existing untranslated legacy keys.
- Verify all 19 catalogs across all 7 UI crates with `cargo test --locked -p irori-ui -p irori -p irori-library -p irori-game -p irori-manage -p irori-settings -p irori-bigpicture --profile ci`, which rejects invalid JSON, wrong `LANGUAGES` order, wrong prefixes, blank values, orphan non-English keys, missing or unused `en.json` keys (`crates/feature-manage/src/i18n.rs`, `crates/feature-bigpicture/src/lib.rs`), and `{placeholder}` mismatches.

## Verification Commands and Pull Request Gate

Run verification from the repository root before opening or updating a pull request:

| Check | Command |
| --- | --- |
| Formatting | `cargo fmt --all -- --check` |
| Workspace lints (CI parity) | `cargo clippy --locked --workspace --all-targets --profile ci -- -D warnings` |
| Offline test suite | `xvfb-run -a cargo test --locked --workspace --no-fail-fast --profile ci` (omit `xvfb-run -a` on macOS, Windows, or active Linux displays; CI runs `cargo nextest run --locked --workspace --no-fail-fast --cargo-profile ci`) |
| Fast local binaries | `cargo build --locked --profile quick -p irori -p irori-sign-in` (`--profile profiling` for `perf` or `heaptrack`) |
| Dependency & license policy | `cargo deny check` |
| Packaging regression tests | `python3 -m unittest discover -s packaging -p "test_*.py"` |
| CI & PR guardrail tests | `python3 -m unittest discover -s .github/scripts -p "test_*.py"` |
| Agent docs & Mermaid sync | `python3 .github/scripts/check_agent_docs.py` |
| External host inventory | `python3 .github/scripts/check_security_domains.py` |
| UI aspect-ratio captures | `website/scripts/screenshots/pr_shot.sh --preset matrix` (isolated `IRORI_HOME`; attach dark/light captures in PR body without committing PNGs) |

### Deterministic offline testing and PR metadata rules

- Every bug fix requires an offline regression test that fails without the fix.
- Never touch live networks, `$HOME`, real store accounts, OS keyrings, host Windows `SystemRoot`/registry when testing Wine prefixes, or POSIX-only `/usr/bin/true`. Isolate state with `tempfile`, `Paths::init(Paths::under(tmp))`, store `with_paths`/`with_endpoints`/`with_layout` constructors, `irori_depot::test_server::TestServer`, and `crate::shell::title_bar_tests::lock_tour_test()` (`crates/irori/src/shell.rs`) when testing global guided-tour state.
- For GPUI UI tests (`#[gpui_kit::test]`), declare `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }` under `[dev-dependencies]`; never enable `gpui-kit`'s `test-support` feature.
- Follow `.github/workflows/pr-rules.yml` and `.github/scripts/pr_rules.py`: name branches `<type>/<short-kebab-description>` matching PR title `<type>(<scope>): <summary>` or `<type>: <summary>` (`<= 72` chars, lower-case summary, no trailing period; types `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `i18n`, `build`, `ci`, `chore`, `revert`) targeting `main`.
- Start every PR body with `## Plain-language summary` (plain user-facing prose, no fenced code blocks) followed by `## Technical details`, list exact checks run and any unverified platforms or viewports, and validate with `python3 .github/scripts/pr_rules.py --title "<title>" --head "<branch>" --base main --base-sha "$(git merge-base origin/main HEAD)" --head-sha HEAD --body-file <file>` before `gh pr create`.
