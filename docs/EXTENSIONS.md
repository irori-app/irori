# Extensions and Declarative Packs Architecture

Normative architecture specification and contract for two complementary extensibility surfaces in Irori:

1. Unified declarative Theme and Layout Packs (`crates/packs`, zero executable code, safe on first boot, covering Desktop, Big Picture, icons, glyphs, sounds, fonts, and backdrops).
2. Out-of-process functional extensions hosted by a standalone `irori-ext-host` QuickJS worker binary (`crates/ext-host` + `crates/extensions` + `crates/store-extension`, zero idle CPU and zero RAM when unused, OS-sandboxed, capability-gated, rendering declarative UI through `crates/ui-kit` without exposing GPUI).

All workspace invariants, dependency layer rules, and verification commands live in [AGENTS.md](../AGENTS.md). External network policy and trust boundaries live in [SECURITY.md](../SECURITY.md).

## 1. Design Principles

Every extensibility mechanism in Irori obeys five hard constraints:

- Zero overhead when unused: users who install no packs or extensions pay zero extra background processes, zero idle CPU, and zero extra resident memory.
- GPUI stays strictly internal: neither declarative packs nor functional extensions ever link GPUI, load native dynamic libraries into `irori`, or inject arbitrary CSS/HTML/WebViews into the main window.
- Strict process and filesystem isolation: untrusted pack archives pass through `crates/core/src/archive_guard.rs` and `crates/core/src/fs_guard.rs`, and untrusted scripts run out-of-process in an isolated QuickJS runtime.
- Explicit typed consent before privilege escalation: capabilities follow the plain-language approval model established in `crates/scripts/src/consent.rs` and remain auditable against [SECURITY.md](../SECURITY.md).
- Guaranteed recovery: a broken theme pack or crashing extension can never lock the user out of Irori.

## 2. Unified Declarative Theme and Layout Packs

Today Desktop palettes (`assets/themes/*.json`, loaded via `crates/ui/src/theme.rs` and `crates/ui/src/appearance.rs`) and Big Picture themes (`crates/ui-bigpicture/src/theme/mod.rs` and `crates/ui-bigpicture/src/theme/store.rs`) use separate formats. Unified Theme and Layout Packs consolidate both into one versioned declarative archive format containing zero executable code.

### 2.1 Package Layout and Manifest (`manifest_version: 1`)

A pack is a `.irori-pack.zip` archive (or unpacked directory during local authoring) with a strict root `manifest.json` and optional declarative assets:

```json
{
  "manifest_version": 1,
  "id": "community.midnight-shelf",
  "name": "Midnight Shelf",
  "version": "1.0.0",
  "author": "Example Author",
  "license": "MIT",
  "targets": ["desktop", "bigpicture"],
  "desktop": {
    "palette": "desktop/palette.json",
    "layout": {
      "sidebar_style": "compact",
      "card_density": "comfortable",
      "hero_backdrop": "blurred",
      "corner_radius_scale": 1.0,
      "typography_scale": 1.0
    }
  },
  "bigpicture": {
    "theme": "bigpicture/theme.json",
    "layout_preset": "shelf",
    "carousel_density": "standard",
    "spotlight_height": "medium"
  },
  "assets": {
    "preview": "media/preview.webp",
    "fonts": []
  }
}
```

Validation rules enforced before installation or activation:

- Archive extraction must pass `crates/core/src/archive_guard.rs` (no path traversal, no symlinks, bounded entry count, bounded decompressed bytes).
- Pack filesystem writes must stay confined under Irori's managed packs directory via `crates/core/src/fs_guard.rs`.
- Total uncompressed pack size is capped at 16 MiB, single image assets at 4 MiB, and `manifest.json` at 256 KiB.
- Every color pair in `desktop.palette` and `bigpicture.theme` must pass the WCAG contrast floor enforced by `crates/ui/src/theme.rs` and `crates/ui-kit/src/style.rs`; failing foreground/background pairs are auto-adjusted or rejected with a plain-language diagnostic.
- Unknown JSON keys are ignored with a warning so forward-compatible fields never break older Irori releases; unknown `manifest_version` values are rejected cleanly.

### 2.2 Pack Slots, Quick Peek, `TrialBar`, and Diagnostics

Packs install from a local `.irori-pack.zip` archive, unpacked folder (`--pack-dev <dir>`), signed Community Catalog (`Stores > Addons`), or `irori://addon/<id>` deep link routed through `crates/irori/src/cli.rs`:

1. `Settings > Appearance` embeds the 6-slot `PackSlotsPrefs` visual picker (`primary_pack`, `desktop_pack`, `bigpicture_pack`, `icon_pack`, `glyph_pack`, `sound_pack`) with 4-color `ThemeSeed` swatches, reset-to-default, safe uninstall confirmation (preserving games, `UserData`, and `GameSettings`), and `ValidationReport` diagnostics with 1-click WCAG contrast `--fix` (`crates/feature-extensions/src/{slots_prefs.rs,diagnostics.rs}`).
2. Big Picture hosts a 10-foot `Packs` editor pane (`crates/ui-bigpicture/src/pack_runtime.rs` + `crates/feature-bigpicture/src/view/editor/mod.rs`) supporting slot switching, backdrop blur and opacity precedence, glyph/sound pack updates, and live preview.
3. Community Catalog entries support Stage 0 Quick Peek and Stage 1 `TrialSession` trials backed by a conditional floating `TrialBar` (`crates/feature-extensions/src/trial_bar.rs`, mounted in `crates/irori/src/shell/render.rs` and `crates/feature-bigpicture` only while active) offering zero-I/O A/B comparison, atomic Keep (`promote_trial`), immediate zero-fade Discard with chained rollback, and `Ctrl+K` palette commands.
4. Activation applies immediately without restarting Irori via `PackApplyCallbacks` (`IconOverlayHandle::{swap,clear}` with `cx.evict_svg_prefix("icons/")`, `invalidate_sound_pack_cache`, and `BootGuard::{arm_trial,clear_trial}`).

### 2.3 Boot Sentinel, `--safe-mode`, and Trial Crash Recovery

Every startup that activates a non-builtin pack, trial, or extension writes a short-lived `boot_sentinel.json` before building the main window and clears it once the first frame finishes rendering:

```mermaid
flowchart TD
    Start["irori startup (crates/irori/src/main.rs)"] --> Flag{"--safe-mode flag set?"}
    Flag -- "yes" --> Safe["Skip user packs and extensions"]
    Flag -- "no" --> Sentinel{"Previous boot sentinel still present?"}
    Sentinel -- "active_trial" --> TrialRecover["Discard trial pack only and notify user"]
    Sentinel -- "other" --> Fallback["Disable user packs/extensions and notify user"]
    Sentinel -- "no" --> Write["Write boot sentinel"]
    Write --> Load["Apply active pack and start extensions if enabled"]
    Load --> Render["First frame rendered"]
    Render --> Clear["Clear boot sentinel"]
    Safe --> Render
    TrialRecover --> Render
    Fallback --> Render
```

- `--safe-mode` in `crates/irori/src/cli.rs` forces builtin default theme/layout and suppresses `irori-ext-host` spawning for the entire session without deleting user data.
- If Irori crashes during a pack trial (`active_trial` in `boot_sentinel.json`), `BootDecision::RecoveredFromTrialCrash` discards only the staged trial pack, keeps installed packs and extensions intact, and displays a non-destructive startup notice (`crates/irori/src/shell/notices.rs`) with a direct link to Appearance settings.
- If Irori crashes before the first frame clears a non-trial sentinel, the next launch enters safe recovery automatically, reverts to the default theme, and suppresses packs and extensions for that session.

## 3. Out-of-Process Functional Extensions (`irori-ext-host`)

Functional extensions run JavaScript/TypeScript bundles inside a dedicated, standalone Layer 5 helper binary named `irori-ext-host` embedding QuickJS (zero `gpui` or `gpui-kit` dependencies, mirroring the out-of-process isolation pattern already used by `crates/sign-in` on Linux).

### 3.1 Process Lifecycle and Isolation

```mermaid
sequenceDiagram
    participant UI as GPUI Views (crates/ui + crates/feature-*)
    participant Services as Backend (crates/services)
    participant Host as irori-ext-host (QuickJS worker)
    participant ExtA as Extension Context A
    participant ExtB as Extension Context B

    Note over Services,Host: Not spawned when zero extensions are enabled (0 CPU, 0 RAM)
    Services->>Host: Spawn on demand via stdio pipes
    Services->>Host: JSON-RPC 2.0 load_extension(manifest, bundle, grants)
    Host->>ExtA: Create isolated QuickJS Runtime + Context (mem + timeout caps)
    Host->>ExtB: Create isolated QuickJS Runtime + Context (mem + timeout caps)
    UI->>Services: Request slot render or metadata hook (irori_ui::run)
    Services->>Host: JSON-RPC 2.0 hook.invoke(ext_id, hook, payload)
    Host->>ExtA: Execute with deadline watchdog
    ExtA-->>Host: Declarative UI tree or typed hook result
    Host-->>Services: JSON-RPC 2.0 response
    Services-->>UI: Validate schema and render natively with crates/ui-kit
```

Operational invariants for `irori-ext-host`:

- Lazy spawn: `crates/services/src/lib.rs` spawns `irori-ext-host` only when at least one extension is installed and enabled. Disabling the last extension terminates the helper cleanly.
- Transport: length-prefixed JSON-RPC 2.0 frames over private `stdin`/`stdout` pipes (no TCP listener, no local HTTP server, no ambient socket exposure).
- Per-extension QuickJS isolation: each extension runs in its own QuickJS runtime and context with no shared globals, no ambient filesystem access, no raw subprocess execution, and no direct socket primitives.
- Resource caps and watchdogs: each QuickJS runtime enforces a strict memory ceiling (default 32 MiB per extension), stack limit, and per-invocation interrupt deadline (default 150 ms for UI slot renders, 5 s for background metadata or sync hooks).
- Crash kill-switch: if an extension triggers repeated timeouts or causes `irori-ext-host` to exit abnormally three times within 60 seconds, Irori automatically disables the offending extension, keeps the rest of the application running, and surfaces a non-blocking notification with a one-click reset.
- Out-of-process logging: `stderr` from `irori-ext-host` is captured into bounded per-extension log buffers via `crates/core/src/log_cap.rs` so noisy scripts cannot bloat launcher logs.

### 3.2 Capability Manifest and Consent Model

Every functional extension ships an `extension.json` manifest declaring its exact API version, entrypoints, and requested permissions:

```json
{
  "manifest_version": 1,
  "id": "community.hltb-shelf",
  "name": "Completionist Shelf",
  "version": "0.1.0",
  "api_version": "1",
  "entry": "dist/index.js",
  "events": ["ui.slot", "ui.action"],
  "permissions": {
    "hosts": ["https://api.example.org"],
    "library_read": true,
    "metadata_write": false,
    "pre_launch_hook": false,
    "ui_slots": ["game_card_badge", "game_page_section", "bigpicture_shelf"]
  }
}
```

#### Try a badge in an isolated worker

A visual pack changes the appearance without running scripts. A functional extension registers JavaScript callbacks. Try this example in an empty directory with matching `irori` and `irori-ext-host` binaries installed together.

```sh
irori ext new community.lantern --kind ui-slot
irori ext check community.lantern --hub
irori ext test community.lantern --event ui.slot --json
```

Look under `results` for a badge with a label. Edit the label in `community.lantern/index.js`, save and repeat the test. The requested permissions should contain only `ui_slots` with `game_card_badge`. This command runs the callback with sample data. It neither installs the extension nor grants permissions to an account. Delete the project folder when you are done.

The project contains `extension.json`, `index.js`, `irori.d.ts` and the local [API 1 manifest schema](../crates/extensions/src/dx/extension-v1.schema.json). An editor can check fields without fetching a remote schema. The [TypeScript declarations](../crates/extensions/src/irori.d.ts) describe the host API and callback types. No build step is needed to edit the JavaScript.

| Kind | Callback | Expected result with sample data |
| --- | --- | --- |
| `general` | `metadata.resolve` | A summary for Lantern Trail |
| `ui-slot` | `ui.slot` | A single card badge |
| `collection` | `collection.filter` | Installed puzzles containing `steam:42` |
| `artwork` | `artwork.search` | One mock cover URL on the declared origin |
| `store-adapter` | `store.descriptor`, `store.games` | One read-only game with installation disabled |

Use `--kind` when generating a new folder. For instance, generate a puzzle collection and try changing the tags.

```sh
irori ext new community.puzzles --kind collection
irori ext test community.puzzles
```

Save this object as `sample.json` outside the project.

```json
{"games":[{"key":"steam:42","runner":"steam","app_name":"42","title":"Lantern Trail","is_installed":true,"tags":["Strategy"],"genres":[],"playtime_mins":45}]}
```

```sh
irori ext test community.puzzles --event collection.filter --input sample.json
```

Expect an empty `game_keys` array. Change `Strategy` to `Puzzle` and repeat. The game key should reappear.

- `--event` selects one declared hook. Without it, the runner invokes all listed hooks. For an older manifest or a store wildcard, specify the individual hook.
- `--input` replaces the event payload. `--responses` supplies a JSON object mapping exact HTTPS URLs to mock JSON bodies, for example `{"https://example.org/covers.json":{"covers":[]}}`. Each input file must be a regular file up to 256 KiB. Undeclared origins are rejected. The sample artwork URL is a placeholder. Replace it and its permission before distributing a real provider.
- `--now-ms` fixes `Date.now()` and zero-argument JavaScript dates. The default is 1735689600000. Real deadlines remain active. This runner provides a simulated HTTP response and a ping. Keyring, storage and file methods are unavailable.
- `--json` prints structured output. An exception or invalid slot tree fails the test. A successful empty result is allowed for optional providers. Review the actual returned values before sharing.
- A missing helper means the worker could not start. Install the matching helper next to the launcher. For a source checkout, build both with `cargo build --locked --profile ci -p irori -p irori-ext-host`.

Review the files before packaging. Keep private fixtures outside the directory. The builder includes ordinary non-hidden files, up to 64 entries and 4 MiB in total. It checks the completed archive before replacing a previous build.

```sh
irori ext build community.lantern
irori ext check community.lantern.irori-ext.zip --hub
```

A successful check verifies the local format. Publishing to a catalogue requires a separate review and signing process.

#### Replay individual events

The [API 1 fixtures](../crates/extensions/fixtures/hooks.json) include an input, a minimal response, the permission and the live timeout in milliseconds for all 18 named hooks. Run `irori ext test community.lantern --event ui.slot --json` to see your actual response. The test worker uses the first declared slot for display and the first interactive one for a button. Game page actions include a nested `game`. Sidebar actions have `os` and no game. The examples use a fictional Linux library, even when tested on another OS. Replace the input with `--input sample.json` to model another device.

Generate a fresh starter to refresh `irori.d.ts`. Copy the types into older projects. In a launch response use `path` for an executable relative to the installation. Download chunks use `urls`, `download_size` and the codecs `raw`, `zlib` or `deflate`. A fixture checks the response shape without launching a game, downloading files or logging in.

#### Choose which events to receive

Use `events` to list the hooks registered by your bundle. The launcher filters candidates before starting a worker. A subscription grants no access. Declare the matching permissions and request only what the bundle needs.

For a badge that only renders a label, run `irori ext new example.badge --kind ui-slot`. Its manifest contains the following fields.

```json
{
  "events": ["ui.slot"],
  "permissions": { "ui_slots": ["game_card_badge"] }
}
```

The badge receives no metadata or collection requests. Add `ui.action` for an interactive slot. A metadata provider needs both `"events": ["metadata.resolve"]` and `"library_read": true` inside permissions. Granting library access alone never adds a subscription to a manifest with an explicit list.

- Older manifests can omit `events`. Irori first selects candidates by permission. On the first real request the worker reports the hooks it registered. Irori remembers the result for that account until reload or removal. Hooks added during a successful call become eligible on the next request. Older workers without reporting keep permission-based selection.
- An empty array opts out of all events. Duplicate names, null, invalid names and more than 64 names fail validation.
- Use `metadata.resolve`, `artwork.search`, `feed.items`, `collection.filter`, `launch.before`, `ui.slot`, `ui.action` or specific store hooks such as `store.games`. The `store.*` wildcard covers only store hooks. Store adapters remain isolated by account.
- Run `irori ext check example.badge --hub` before distributing a ZIP.

#### Permission enforcement

- Default deny: every permission defaults to `false` or empty (`[]`). Host functions refuse any call whose capability was not granted in the approved manifest.
- Network mediation: extensions never open sockets directly. All outbound HTTP requests pass through a host RPC (`net.fetch`) routed through `crates/core/src/http.rs` in `irori-services`, enforcing exact scheme (`https` only) and host allowlist matching against `permissions.hosts`, obeying Irori's offline mode, and stripping ambient cookies/credentials.
- Consent UX: installing or upgrading an extension whose permissions expand presents a typed consent summary modeled directly on `crates/scripts/src/consent.rs`, listing every host and write/hook capability in plain language before the user approves with one click.
- Auditability: bundled or first-party curated extensions must align with the host transparency rules in [SECURITY.md](../SECURITY.md); third-party extensions display their exact declared host allowlist in the Extensions settings screen and can be revoked at any time.

### 3.3 Extension Points on Decoupled Boundaries

Because Irori's backend facade (`crates/services`) communicates with stores through `DynStore` (`crates/core/src/store.rs`) and with UI features through `crates/ui/src/hooks/mod.rs` and narrow capability ports, extensions plug directly into clean boundaries without special-case coupling.

#### Data Hooks (All 5 Non-Store Hooks Wired)

| Hook | Required permission | Host wiring and behavior |
| --- | --- | --- |
| `metadata.resolve` | `library_read` (+ `hosts` if remote) | Wired in `crates/extensions/src/hooks/metadata.rs` and `crates/feature-import-dialogs/src/dialogs/metadata_fetch/resolve.rs`; supplies supplemental metadata with strict `https://` allowlist and global-IP validation |
| `artwork.search` | `hosts` | Wired in `crates/extensions/src/hooks/artwork.rs`, `crates/feature-import-dialogs/src/dialogs/steamgrid/search.rs`, and `crates/services/src/artwork_fill.rs` (empty-slot fallback); returns validated candidate cover, hero, or logo URLs |
| `feed.items` | `hosts` | Wired in `crates/extensions/src/hooks/feed.rs` and `crates/services-discover/src/news_feeds.rs` (capped at 50 items, public `https://` validation); contributes attributed items to News feeds |
| `collection.filter` | `library_read` | Wired in `crates/extensions/src/hooks/collection.rs` and `crates/feature-extensions/src/ext_collections.rs`; computes dynamic smart-collection membership strictly filtered against input game keys |
| `store.*` | `store_adapter` plus `hosts` for remote access | Wired in `crates/store-extension`; implements a read/sync/launch bridge registered alongside native stores as a `DynStore` (`Runner::Extension`) |
| `launch.before` | `pre_launch_hook` | Wired in `crates/extensions/src/hooks/launch.rs`; fail-open 1.5 s hard timeout, safe ASCII env additions (dangerous env blocklist), and optional user `Notice` |

**Timing and conflict resolution**

- Equal in-flight metadata, artwork, feed and collection requests share work. A new request after completion runs again. Up to four data calls run at once across these families. The time budget covers the queue and active calls together. Metadata, artwork and feed queries have five seconds. Collection filters have three seconds.
- Irori checks the collection input when the library or user data changes. A change to tags, title, genres, playtime, installation or the extension set can refresh membership. An unrelated change such as a favourite leaves membership alone. A snapshot that exceeds the IPC budget is skipped as a whole.
- All launch hooks share one 1.5 second deadline. Existing environment values win, including case variants. Among successful providers the first extension in ascending ID order wins for each safe key. A timeout or invalid response cannot block launch.
- Buttons need both `ui.slot` and `ui.action`. Keep the action ID nonempty, without control characters, and within 512 characters. The host checks the original surface again on click. A failed action leaves existing content in place and restores lost focus without overriding a newer selection.

#### Store adapter storage

`store_adapter` enables store hooks. The read-only starter needs no account storage. An adapter relying on the former implicit storage access will receive permission error `-32003` on those calls. Existing data stays in the same account directory.

For a sync cursor add `"kv": true` inside `permissions`. For a login token request `"secrets": true` and use `host.secrets.*`. Request only the capabilities you use. Bump the version, rebuild and ask the user to review the new grant. If they decline, keep read-only actions available and skip the affected sync or sign-in step. A later version can drop either permission independently.

#### Declarative UI Slots (`irori-ui-kit` Component Tree)

Extensions never construct GPUI elements directly. Instead, UI slot hooks return a small versioned JSON component tree (depth-capped and node-count-capped) validated in `crates/extensions/src/ui_slot.rs` and orchestrated by `crates/extensions/src/ui_slot_runner.rs` plus the bounded 128-entry LRU `SlotHostModel` in `crates/feature-extensions/src/slot_host.rs`:

| Slot | Host surface | Allowed node primitives |
| --- | --- | --- |
| `game_card_badge` | Library grid/list card overlay (`crates/feature-library/src/view/tile_overlays.rs`) | `badge`, `icon`, `text` (max 1 badge per extension, cached off-thread via `AddonsHooks::game_card_badges`) |
| `game_page_section` | Game detail page (`crates/feature-game/src/page/ext_slots.rs`) | `card`, `row`, `column`, `heading`, `text`, `badge`, `metric`, `progress`, `button`, `link` |
| `sidebar_page` | Standalone extension page in desktop sidebar (`crates/irori/src/sidebar.rs`, capped at 6 entries) | `card`, `row`, `column`, `grid`, `heading`, `text`, `badge`, `input`, `toggle`, `button`, `list` |
| `bigpicture_shelf` | Big Picture home rail (`crates/ui-bigpicture/src/pack_runtime.rs` + `crates/feature-bigpicture/src/view/mod.rs`) | Shelf title + ordered list of existing `GameId` entries with optional short subtitle badges |

Interactive nodes (`button`, `toggle`, `input`) emit typed action IDs back over JSON-RPC (`ui.action`) to the owning extension, which returns updated declarative state. Every rendered widget inherits the active Irori theme, contrast guarantees, keyboard focus zones (`crates/ui-kit/src/focus_zones.rs`), and gamepad navigation automatically.

#### `game_page_section` Contract and Opt-In `launchfix` Reference

Extensions declaring `"game_page_section"` in `permissions.ui_slots` mount inside the Game Page Compatibility tab (`crates/feature-game/src/page/ext_slots.rs`, orchestrated in `crates/extensions/src/ui_slot_runner.rs`). When zero extensions are enabled or `--safe-mode` is active, Irori performs zero disk I/O and spawns zero workers.

- `ui.slot` payload (`GamePageSlotPayload`): `{ slot: "game_page_section", runner, app_name, title, steam_app_id?, os }`, invoked off-thread with a bounded 3,000 ms timeout (`GAME_PAGE_SLOT_TIMEOUT_MS`) so cold mediated `host.http.fetch` calls succeed while cached `host.kv` reads return in milliseconds. Returning `null` hides the section for that game.
- `ui.action` payload (`UiActionPayload`): `{ slot: "game_page_section", action_id, game }`, invoked with a bounded 2,000 ms timeout (`UI_ACTION_TIMEOUT_MS`) when the user clicks a declarative `button`.
- `ui.action` outcome (`UiActionOutcome`): `{ node?, copy_text?, notice? }`. `node` replaces the extension's card in place after `validate_slot_tree`, `copy_text` (<= 512 chars, no NUL bytes) writes to the clipboard on explicit user click, and `notice` shows a short toast. External `link` nodes are strictly validated (`https://` only, no embedded credentials or whitespace) across `crates/extensions`, `crates/ui-kit`, and `crates/feature-game`.
- Reference bundle: `examples/extensions/launchfix/` (`community.launchfix`) demonstrates an opt-in Proton launch options extension using allowlisted `https://raw.githubusercontent.com` and `https://api.github.com` fetches plus `host.kv` caching (24 h hit/index TTL, 6 h miss TTL) and safe copy-to-clipboard actions without touching Steam config files. Validate locally with `irori ext check --hub examples/extensions/launchfix`.

## 4. Phased Delivery Roadmap

### Step A: Unified Declarative Theme and Layout Packs + `--safe-mode` (Implemented)

- `manifest_version: 1` pack loader, WCAG contrast validator, `archive_guard`/`fs_guard` extraction, and boot-sentinel safe-mode recovery live in `crates/extensions/src/{packs,boot_sentinel}.rs` (wired onto `Backend::packs` in `crates/services`).
- `--safe-mode` and `irori://addon/...` deep-link handling live in `crates/irori/src/{cli.rs,helpers.rs,main.rs}` with first-frame sentinel clearing.

### Step B: `irori-ext-host` MVP (Read-Only Data Hooks and Declarative UI Slots, Implemented)

- Standalone `crates/ext-host` (`irori-ext-host`, Layer 5, `#![forbid(unsafe_code)]`, zero `gpui` deps) embeds QuickJS (`rquickjs` with pre-generated bindings) over length-prefixed JSON-RPC 2.0 stdio transport via `crates/helper-ipc`.
- Lazy process supervision, per-extension memory/timeout limits, mediated `https`-only host-allowlist fetch, and the 3-failures-in-60s crash kill-switch live in `crates/extensions/src/ext_host.rs` (wired onto `Backend::ext_host` in `crates/services`).
- Declarative slot validation (`game_card_badge`, `game_page_section`, `bigpicture_shelf`) lives in `crates/extensions/src/ui_slot.rs` and native `irori-ui-kit` rendering in `crates/ui-kit/src/components/ext_slot.rs`.

### Step C: Curated Catalog, Wired Hooks and Slots, Pack Slots, TrialBar, and Unified Addons UI (Implemented)

- Signed, curated community pack/extension catalog, revocation checks, `TrialSession` lifecycle, and trust store live in `crates/packs/src/catalog/` paired with `services/addons-edge` (`addons.irori.app`).
- Sandboxed custom store adapters (`crates/store-extension`, `Runner::Extension`) expose `store.*` hooks (`store.descriptor`, `store.login_flow`, `store.login`, `store.logout`, `store.games`, `store.extra_info`, `store.install_info`, `store.updatable_games`, `store.download_plan`, `store.launch_plan`, `store.after_exit`), Mode 1 `irori-depot` downloads with redirect/SSRF/fs_guard enforcement, Mode 2 confined launches, and `--extension-auth` ephemeral WebView sign-in via `crates/sign-in`.
- All 5 non-store hooks (`launch.before`, `metadata.resolve`, `artwork.search`, `feed.items`, `collection.filter`) and all 4 declarative UI slots (`game_card_badge`, `game_page_section`, `sidebar_page`, `bigpicture_shelf`) are wired end to end with offline unit, GPUI, and real-binary `irori-ext-host` E2E tests.
- Mediated host APIs (`host.http.fetch`, `host.kv.*`, `host.secrets.*`, `host.fs.*`), `ConsentStore` SHA-256 verification and per-host revocation, DX CLI (`irori ext new/check/build` + `irori.d.ts`), and `--ext-dev <dir>` ephemeral session consent live in `crates/extensions`.
- The unified Addons UI (`crates/feature-extensions`, `irori-extensions-ui`, `#![forbid(unsafe_code)]`, wired via `AddonsHooks`) provides 6-slot `PackSlotsPrefs` and `ValidationReport` `--fix` diagnostics in `Settings > Appearance`, Installed Addons + signed Community Catalog in `Stores > Addons`, Quick Peek and floating `TrialBar`, Big Picture `Packs` pane integration (`crates/ui-bigpicture/src/pack_runtime.rs`), local `.irori-pack.zip`/`.irori-ext.zip`/folder install, typed consent review, per-host revocation, kill-switch recovery, `--safe-mode` banner, and `irori://addon/<id>` preview.
