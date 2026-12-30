# Architecture Reference

Compact O(1) structural overview of Irori's five-layer Cargo workspace, Hub vs Leaf budgets, macro-layer dependency DAG, and reactive UI/backend event loop. All normative engineering rules, runtime invariants, responsive UI constraints, localization requirements, and verification commands live in [AGENTS.md](../AGENTS.md).

For the auto-generated directory of every active and excluded crate, browse [docs/CRATE_INDEX.md](CRATE_INDEX.md) on GitHub. AI coding agents should query `.github/scripts/catalog.py` on demand instead of loading the full crate table:

```bash
python3 .github/scripts/catalog.py search <term> [--layer core|ui|services|all]
python3 .github/scripts/catalog.py crate <name>
python3 .github/scripts/catalog.py hubs
python3 .github/scripts/catalog.py --write-index
```

## 1. Five-Layer Workspace and Hub vs Leaf Model

Directory names under `crates/` and Cargo package names in `Cargo.toml` differ (for example `crates/store-epic` builds `irori-epic`, `crates/epic` builds `irori-epic-api`, and `crates/feature-game` builds `irori-game`). Pass the Cargo package name to `cargo -p <package>`.

| Layer | Crates and patterns | Dependency contract |
| --- | --- | --- |
| 1. Foundation | `crates/core`, `crates/core-io`, `crates/service-types`, `crates/settings-schema`, `crates/secrets`, `crates/helper-ipc`, `crates/rich-text`, `crates/depot`, `crates/test-server` | Zero workspace deps on root crates (`core-io`, `service-types`, `settings-schema` -> `irori-core`; `depot` -> `irori-core`, `irori-core-io`) |
| 2. Protocols | `crates/{amazon,battlenet,epic,gamejolt,gog,gog-galaxy,itch,launchers,msixvc,msstore,psn,recomp,retroachievements,romm,steam,tact,xbox}` | Never depend on `irori-core`, `irori-core-io`, `irori-settings-schema`, domain engines, stores, services, or UI |
| 3. Domain Engines | `crates/{runtime,engines,addon-options,extensions,packs,scripts,mods,reshade,app-update,ludusavi,media-hls,sunshine,web-downloads,file-achievements,sync,troubleshoot,extras,rtss,windows-sandbox,platform,gamepad,steam-controller,framegen}` | Never depend on `crates/store-*`, `crates/services*`, or UI |
| 4a. Store Adapters | `crates/store-*` | Implement `irori_core::Store`; never depend on other `store-*`, services, or UI; Fan-In <= 1 (only `crates/irori`) |
| 4b. Backend Facade | `crates/services` and optional `crates/services-*` satellites | Zero compile-time `crates/store-*` or UI deps; receive `DynStore = Arc<dyn Store>` at runtime |
| 5a. Shared UI | `crates/ui-kit` (pure `gpui-kit` only), `crates/ui-desktop` (OS desktop theming/glass), `crates/ui` (reactive bridge), `crates/ui-dialogs` (domain dialogs and authoring host), `crates/ui-studio`, `crates/ui-widgets`, `crates/ui-bigpicture`, `crates/prefix-ui`, `crates/settings-registry` | Never depend on `store-*`, `feature-*`, standalone helpers, or `crates/irori` |
| 5b. Feature Leaves | `crates/feature-*` | Independent leaves: zero sibling `feature-*` deps, zero `store-*` or protocol deps, non-shell Fan-In == 0, Fan-Out <= 10, all deps from `[workspace.dependencies]` |
| 5c. Shell and Helpers | `crates/irori`, `crates/sign-in`, `crates/ext-host`, `crates/bnet-gamelogin`, `crates/session` | Shell composes optional store/feature crates; standalone helpers keep minimal isolation |

### Central Hub Budgets and Extension-First Boundary

Four central Hubs carry workspace-wide blast radius and are ratcheted strictly downward by `.github/scripts/check_architecture.py`:

| Hub | Budget tracked | Ratchet baseline |
| --- | --- | --- |
| `crates/core` | Fan-In, public API items, production LOC | `.github/scripts/hub_coupling_baseline.json`, `.github/scripts/hub_api_baseline.json`, `.github/scripts/crate_loc_baseline.json` |
| `crates/services` | Fan-In, Fan-Out, `pub fn` count, production LOC | `.github/scripts/hub_coupling_baseline.json`, `.github/scripts/services_api_baseline.json`, `.github/scripts/crate_loc_baseline.json` |
| `crates/ui` | Fan-In, public API items, production LOC | `.github/scripts/hub_coupling_baseline.json`, `.github/scripts/hub_api_baseline.json`, `.github/scripts/crate_loc_baseline.json` |
| `crates/irori` | Fan-Out, production LOC | `.github/scripts/hub_coupling_baseline.json`, `.github/scripts/crate_loc_baseline.json` |

Leaf crates stay at or below 25,000 production lines, at most 1 root integration test binary (`crates/*/tests/*.rs`), and zero new cross-crate non-UI duplication (`.github/scripts/check_duplication.py`) or orphan inter-crate free `pub` items (`.github/scripts/check_unused_pub.py`). New optional stores, metadata/art providers, feeds, and widgets follow the Extension-First policy in [docs/EXTENSIONS.md](EXTENSIONS.md) and [CONTRIBUTING.md](../CONTRIBUTING.md#what-fits-irori).

### Excluded Vendored Crates and Store Registration Order

Patched upstream forks (`crates/comet`, `crates/gpui-pre*`, `crates/gilrs*`, `crates/zed-xim`, `crates/xim-ctext`) and the isolated nightly `fuzz/` workspace live in `[workspace].exclude` in `Cargo.toml` and are indexed in [docs/CRATE_INDEX.md](CRATE_INDEX.md#excluded-vendored-crates).

`stores::build` in `crates/irori/src/stores.rs` registers stores in sidebar order: Epic (`MultiAccountStore`), GOG (`MultiAccountStore`), Amazon (`MultiAccountStore`), ZOOM (`MultiAccountStore`), itch.io (`MultiAccountStore`), Game Jolt (`MultiAccountStore`), Xbox (`#[cfg(target_os = "linux")]`), Battle.net (`MultiAccountStore`), Steam, Launchers, Emulation, Recomp, PSN, Sideload, and enabled extension stores (`crates/store-extension`, wrapped in `MultiAccountStore` when `multi_account` is granted).

## 2. Macro-Layer Dependency DAG

Dependencies flow strictly downward. Solid arrows (`-->`) denote compile-time `Cargo.toml` dependencies; the dotted arrow (`-.->`) denotes runtime `DynStore` trait-object injection in `crates/irori/src/stores.rs`. Full per-crate DAG edges are enforced mechanically by `.github/scripts/check_architecture.py`.

```mermaid
flowchart TD
    L1["1. Foundation (core, core-io, service-types, settings-schema, secrets, helper-ipc, rich-text, depot, test-server)"]
    L2["2. Protocol Crates (epic, gog, steam, msixvc, tact, launchers, ...)"]
    L3["3. Domain and Runtime Engines (runtime, engines, addon-options, extensions, packs, mods, platform, ...)"]
    L4A["4a. Store Adapters (crates/store-*)"]
    L4B["4b. Backend Facade and Satellites (crates/services, crates/services-*)"]
    L5KIT["5a. Pure UI Kit (crates/ui-kit)"]
    L5UI["5a. Shared UI Bridge (crates/ui, ui-desktop, ui-dialogs, ui-studio, ui-widgets, ui-bigpicture, prefix-ui, settings-registry)"]
    L5FEAT["5b. Independent Feature Leaves (crates/feature-*)"]
    L5BIN["5c. Desktop Shell (crates/irori)"]
    L5HELP["5c. Standalone Helpers (sign-in, ext-host, bnet-gamelogin, session)"]

    L1 --> L2
    L1 --> L3
    L2 --> L3
    L1 --> L4A
    L2 --> L4A
    L3 --> L4A
    L1 --> L4B
    L2 --> L4B
    L3 --> L4B
    L4A -. "DynStore / MultiAccountStore via stores.rs" .-> L4B
    L5KIT --> L5UI
    L1 --> L5UI
    L3 --> L5UI
    L4B --> L5UI
    L1 --> L5FEAT
    L3 --> L5FEAT
    L4B --> L5FEAT
    L5UI --> L5FEAT
    L1 --> L5BIN
    L3 --> L5BIN
    L4A --> L5BIN
    L4B --> L5BIN
    L5UI --> L5BIN
    L5FEAT --> L5BIN
    L1 --> L5HELP
    L5HELP -. "IPC / platform bridge" .-> L5BIN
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
