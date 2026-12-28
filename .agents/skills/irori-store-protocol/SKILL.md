---
name: irori-store-protocol
description: Store adapter, protocol client, runtime sandbox, credential handling, persistence, and platform invariant rules for Irori backend crates. Read before changing crates/core, crates/services, crates/store-*, protocol crates, or crates/runtime.
---

# Irori Store, Protocol, and Backend Invariants

Read `crates/core/src/{store,events,paths}.rs`, `crates/settings-schema/src/settings.rs`, and `crates/core-io/src/{process,fs_guard,http,store_helpers}.rs` before modifying backend services, store adapters, launch logic, persistence, or deletion flows.

## Store and Protocol Contracts

- Protocol, archive, and companion crates (`crates/{epic,gog,amazon,itch,steam,retroachievements,xbox,msstore,msixvc,recomp,psn,romm,gog-galaxy,launchers}`) never depend on `irori-core`, `Paths`, `EventBus`, settings, or UI crates. Pass endpoints, HTTP clients, and token callbacks explicitly.
- Store adapters (`crates/store-*`) implement `irori_core::Store` with offline constructors (`with_layout`, `with_paths`, `with_endpoints`, `with_dirs`, `with_config_dir`, `for_account`).
- `crates/services` (`irori-services`) has zero compile-time `crates/store-*` dependencies and drives stores through `DynStore = Arc<dyn Store>`. `MultiAccountStore` wrapping lives only in `crates/irori/src/stores.rs`.
- Filter `!game.is_dlc` everywhere full games are counted, listed, or summed for playtime (`store.games()` includes DLC, and Epic mirrors base playtime onto DLC records).
- Inspect every Epic `releaseInfo` entry, never index `0` alone.
- Return `irori_core::SessionExpired` only on token-endpoint HTTP `400`/`401`, never on timeouts, DNS failures, or `5xx`.

## Shared Helpers, Persistence, and Safety

- Reuse `irori_core_io::http::{builder,client,client_with_timeout,no_redirect_client,download_client}` (`crates/core-io/src/http.rs`), `irori_depot::archive` (`crates/depot/src/archive.rs`), and `crates/core-io/src/store_helpers.rs` instead of constructing ad-hoc HTTP clients or archive unpackers.
- Preserve Heroic camelCase settings keys (`enviromentOptions`), mark new serde fields `#[serde(default)]`, and persist JSON atomically via `crates/core-io/src/json_store.rs`.
- Store secrets exclusively via `irori-secrets` (`crates/secrets/src/lib.rs`), strip URLs from `reqwest` errors via `without_url`, and never log secrets.
- Guard recursive deletes via `fs_guard::{remove_guarded_dir_all,remove_dir_all,remove_dir_all_async}` or `store_helpers::remove_dir_protected` (`crates/core-io/src/fs_guard.rs`; raw `std::fs::remove_dir_all` and `tokio::fs::remove_dir_all` are disallowed in `clippy.toml`). Guard archive paths with `archive_guard` (`crates/core-io/src/archive_guard.rs`) and filenames with `paths::sanitize`.

## Runtime, Sandbox, and Platform Invariants

- Keep launch env pure via `compose_env` (`preview_launch` in `crates/runtime/src/lib.rs`) and `{wrapper_env,generic_env_for,wine_env_for}` in `crates/runtime/src/env.rs`, gated by `HostPlatform`.
- Build bubblewrap args via `bwrap_args` (`crates/runtime/src/sandbox.rs`); return `SandboxUnavailable` when `iroriSandbox` is enabled and bubblewrap cannot run.
- On Linux, configure D-Bus crates (`zbus`, `ashpd`, `ksni`) with `default-features = false` and `async-io`, never `zbus`'s `tokio` backend (panics across GPUI threads).
- Never link WebKitGTK or GTK3 into `irori` on Linux (`irori-sign-in` runs out-of-process on Linux and links as a fallback only on macOS/Windows), and never embed a web engine in Irori's main window.
- On macOS, binaries must pass `packaging/package.py`'s `otool -L` check (`/System/Library/` and `/usr/lib/` dylibs only).
- Prefer `std` and existing workspace dependencies (`cargo deny check`). Sync vendored crates (`crates/{comet,gpui-pre,gpui-pre-windows,gpui-pre-linux,gpui-pre-wgpu,gilrs,gilrs-core}`) with `PATCHES.md`/`README.md` and `THIRD-PARTY-NOTICES.md`, and update `SECURITY.md` whenever adding external hosts, local sockets, paths, or helpers.
