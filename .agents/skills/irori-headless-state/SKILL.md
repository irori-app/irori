---
name: irori-headless-state
description: Runtime efficiency, zero-idle-CPU dispatch, headless state extraction, and deterministic offline testing rules for Irori. Read before changing async flows, caches, view state, or tests.
---

# Irori Headless State, Efficiency, and Offline Testing

## Runtime Efficiency and Low Hardware Footprint

- Prefer event-driven OS primitives over polling: `pidfd_open(2)` + `poll(2)` on Linux (`crates/core-io/src/process/track.rs`, `crates/platform/src/follow.rs`, `crates/app-update/src/self_update.rs`), `notify` watchers, Tokio `Notify`/`watch`/`broadcast`, and dedicated blocking readers (`crates/gamepad/src/reader.rs`).
- Keep 0% idle CPU: no idle polling, no timers without an active session, download, or integration, and zero startup network traffic from opt-in integrations.
- Cache stable lookups with clean error invalidation instead of repeating IPC, D-Bus, FS, or HTTP calls: reuse `irori_core_io::http::client()`, query OS connectivity locally first (`CachedMonitor` over `ashpd` on Linux, `GetNetworkConnectivityHint` on Windows, `SCNetworkReachabilityGetFlags` on macOS in `crates/platform/src/network.rs`) before `generate_204`, and cache CLI probes (`gamescope_new_cli` in `crates/runtime/src/lib.rs`) plus `(path, size, mtime)` records for storage sizes, screenshots, ROMs, and BIOS hashes.
- Forbid blocking or heavy work on the GPUI UI thread or inside `Render::render` (`std::fs` including `.exists()`, `.is_file()`, `.metadata()`, `read_to_string`, SQLite, keyring, network, subprocesses, `Regex::new`, full-library sorting or cloning). Dispatch futures via `irori_ui::{run,run_infallible}` (`crates/ui/src/state.rs`) onto `irori-io` (`3` workers, `16` blocking threads in `crates/services/src/lib.rs`) or `backend.spawn_blocking`.
- Never hold `parking_lot` guards across `.await`, and use `cx.defer` inside GPUI dialog callbacks.
- Subscribe views to `Event::LibraryUpdated` via `models(cx)` (`crates/ui/src/models.rs`), never `Event::LibraryChanged`, computing filtered/sorted slices in `cx.observe` keyed by revision.
- Virtualize lists and grids past ~50 items (`v_virtual_list`, `List`, `DataTable`), cap image decodes (`MAX_DECODES = 2` in `crates/ui/src/art.rs`), wrap art views in `LruImageCache::new(n, cx)`, and bound in-memory `HashMap`/LRU caches by entry count or TTL.
- Release main-window state on tray hide (`crates/irori/src/tray_hide.rs`), keep `Store::init` disk-only, cancel tasks and child processes on `Drop`, enforce timeouts plus `MAX_*_BYTES` caps, and box large futures (`Box::pin(...)`) within `future-size-threshold = 12288` (`clippy.toml`).

## Headless State Extraction Pattern

- Keep pure selection, filtering, pagination, history, and eviction logic outside GPUI entities in focused modules (for example `History` in `crates/ui/src/nav.rs` and `eviction_plan` in `crates/irori/src/pages.rs`) so unit tests execute directly in `cargo test` without creating a window.
- Store lightweight serializable or `Copy` memory snapshots across route eviction (`DownloadsMemory`, `StoresMemory`, `SettingsMemory` in `crates/irori/src/pages.rs`) instead of keeping heavy views mounted off-route.

## Deterministic Offline Testing

- Every bug fix needs a failing offline regression test. Never touch live networks, `$HOME`, real accounts, OS keyrings, host Windows `SystemRoot`/registry, or `/usr/bin/true`.
- Isolate state with `tempfile` and offline constructors (`with_layout`, `with_paths`, `with_endpoints`, `with_dirs`, `with_config_dir`, `for_account`).
- `Paths::init(Paths::under(tmp))` sets a process-wide `OnceCell` (`crates/core/src/paths.rs`): keep its root alive for the test binary lifetime (`OnceLock<TempDir>` or `Box::leak`) instead of a per-test `TempDir`, and use `Backend::start_for_tests` (`crates/services/src/lib.rs`) in service and UI tests.
- CI and `nix build .#checks.x86_64-linux.irori-unwrapped` run one test per process under `cargo nextest`; tests sharing a process share that `Paths` root, so pin the settings a test depends on (a game's `iroriSandbox`, a disk-dependent layout) instead of relying on defaults another test may change.
- Declare `irori-depot = { workspace = true, features = ["test-server"] }` in `[dev-dependencies]` for `irori_depot::test_server::TestServer`, and hold `crate::shell::title_bar_tests::lock_tour_test()` (`crates/irori/src/shell.rs`) in guided-tour tests.
- For `#[gpui_kit::test]`, declare `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }` in `[dev-dependencies]`; never enable `gpui-kit`'s `test-support` feature (it pulls conflicting GPUI Fast crates into `Cargo.lock`).
