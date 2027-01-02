# Extensions and Declarative Packs Architecture

Normative architecture specification and contract for two complementary extensibility surfaces in Irori:

1. Unified declarative Theme and Layout Packs (`crates/packs`, zero executable code, safe on first boot, covering Desktop, Big Picture, icons, glyphs, sounds, fonts, and backdrops).
2. Out-of-process functional extensions hosted by a standalone `irori-ext-host` QuickJS worker binary (`crates/ext-host` + `crates/extensions` + `crates/store-extension`, zero idle CPU and zero RAM when unused, OS-sandboxed, capability-gated, rendering declarative UI through `crates/ui-kit` without exposing GPUI).

All workspace invariants, dependency layer rules, and verification commands live in [AGENTS.md](../AGENTS.md). External network policy and trust boundaries live in [SECURITY.md](../SECURITY.md).

## 1. Design Principles

Every extensibility mechanism in Irori obeys five hard constraints:

- Zero overhead when unused: users who install no packs or extensions pay zero extra background processes, zero idle CPU, and zero extra resident memory.
- GPUI stays strictly internal: neither declarative packs nor functional extensions ever link GPUI, load native dynamic libraries into `irori`, or inject arbitrary CSS/HTML/WebViews into the main window.
- Strict process and filesystem isolation: untrusted pack archives pass through `crates/core-io/src/archive_guard.rs` and `crates/core-io/src/fs_guard.rs`, and untrusted scripts run out-of-process in an isolated QuickJS runtime.
- Explicit typed consent before privilege escalation: capabilities follow the plain-language approval model established in `crates/scripts/src/consent.rs` and remain auditable against [SECURITY.md](../SECURITY.md).
- Guaranteed recovery: a broken theme pack or crashing extension can never lock the user out of Irori.

### 1.1 Extension-First vs Core Rust Policy

To keep Irori's core workspace fast, auditable, and lean over 5+ years, new optional capabilities default to declarative packs or `irori-ext-host` extensions while existing first-party Rust stores and features remain intact:

| Build as an Extension or Pack (default) | Build in Core Rust (justified exception in PR) |
| --- | --- |
| New stores or launchers without native OS FFI requirements (`store.adapter`) | Native OS/FFI subsystems (Vulkan, Wayland/Win32, sandbox, DRM/HDR, gamepad `evdev`/XInput) |
| New metadata or artwork providers (`metadata.resolve`, `artwork.search`) | Wine/Proton/umu and emulator execution engines (`crates/runtime`, `crates/engines`) |
| New deals, news, or catalog feeds (`feed.items`) | Pure `crates/ui-kit` primitives and shared rendering foundations |
| Optional game-card badges, game-page sections, sidebar pages, or Big Picture shelves (`ui.slot`) | New `irori-ext-host` host API hooks when an extension needs a capability not yet exposed |
| Themes, palettes, icons, glyphs, sounds, and layout presets (`crates/packs`) | Core persistence contracts, security mediation, and cross-device sync |

## 2. Unified Declarative Theme and Layout Packs

For user installation steps, Theme Studio workflows, `pack.ts` authoring, and `composition.version: 2` layout examples, see [docs/THEMES.md](THEMES.md) and [docs/THEMES.pt-BR.md](THEMES.pt-BR.md).

Today Desktop palettes (`assets/themes/*.json`, loaded via `crates/ui/src/theme.rs` and `crates/ui/src/theming/appearance.rs`) and Big Picture themes (`crates/ui-bigpicture/src/theme/mod.rs` and `crates/ui-bigpicture/src/theme/store.rs`) use separate formats. Unified Theme and Layout Packs consolidate both into one versioned declarative archive format containing zero executable code.

### 2.1 Create your first theme (v2)

Start in an empty working directory with a build of Irori that includes the pack CLI.

```sh
irori pack new aurora
irori pack check aurora --hub
irori pack build aurora --output aurora.irori-pack.zip
irori pack check aurora.irori-pack.zip
```

Open `aurora/manifest.json`. The starter includes an editable ID and version.
Choose your own namespace before sharing, for example `studio.aurora`. Keep
that ID stable across releases. To try a different palette, use the following
complete manifest and repeat the last three commands.

```json
{
  "manifest_version": 2,
  "id": "studio.aurora",
  "version": "0.1.0",
  "name": "Aurora",
  "seed": {
    "background": "#111722",
    "surface": "#202A36",
    "foreground": "#EBF6FA",
    "accent": "#73E3BF"
  }
}
```

The four colors set the window background, panel surface, text and main
accent. An optional `highlight` color overrides the accent used for highlights.
A seed supplies both Desktop and Big Screen by default. Preview the folder
with `irori --pack-dev aurora` when starting Irori. To install the ZIP,
open Settings, then Appearance and use the pack import button.
Keep the output archive outside the source folder. Only include files you
want to share in that folder.

#### Working with a local draft

Use `irori pack new sketch --draft` to skip the ID and release version.
Existing drafts still work. A local check can succeed with a
`manifest.draft_only` warning. To distribute the draft, add an ID such as
`studio.sketch` and a version such as `0.1.0`, then run
`irori pack check sketch --hub`. The `local.` namespace is reserved for
previews. Use `--json` for diagnostics or `--fix` to apply suggested
contrast corrections to your local files. Check the resulting colors before
you ship. Validating a ZIP never changes the archive.

#### Legacy v1 manifest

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

- Archive extraction must pass `crates/core-io/src/archive_guard.rs` (no path traversal, no symlinks, bounded entry count, bounded decompressed bytes).
- Pack filesystem writes must stay confined under Irori's managed packs directory via `crates/core-io/src/fs_guard.rs`.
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

### 2.4 Preparing a release or withdrawal

Use a public project ID and build a ZIP with `irori pack build` or `irori ext build`. Keep the release notes and the screenshot outside the project directory. Start with a fictional library and check the screenshot for personal information. The review step removes image metadata but cannot erase text visible in the picture.

Create a `release.json` file next to your ZIP. The compatibility field uses a semantic version requirement for Irori. Each dependency uses a public ID and a version requirement, for example `community.covers@^1.0.0`. An empty list is valid. A signed visual listing checks the host version and installed pack versions before download, preview and Keep. An absent or incompatible pack blocks the action. Install the required pack separately or choose another theme. Older free-text notes such as `Irori 1.6.8 · API 1` and `Cover service account` remain descriptive. This check never fetches dependencies or grants permissions. Functional extensions keep their separate permission review. Explain the purpose of every requested permission for an extension.

```json
{
  "author": "Kai",
  "license": "MIT",
  "compatibility": ">=1.6.8",
  "changes": "Adds a compact card style.",
  "dependencies": []
}
```

Use the author and license from the archive if present. For an extension add `"permission_purpose": "Reads the selected game to display a completion badge."` and adapt the explanation to the actual access. Supply a PNG, JPEG or WebP screenshot between 320 by 180 and 2560 by 1600 pixels. The original file and the normalized PNG must each fit 4 MiB.

```bash
irori pack submit aurora.irori-pack.zip release.json preview.png
irori pack submit aurora.irori-pack.zip release.json preview.png --confirm DIGEST --output aurora.review.zip
```

Read the package file list, permissions, version, license, notes and dependencies printed by the first command. Check that you have permission to redistribute every file. Replace `DIGEST` with the confirmation value printed for that exact review. If anything changes, repeat the first command. The second command writes a new packet with `review.json`, the original package and a re-encoded preview. It refuses to overwrite an existing file. For extensions, use the same two steps with an extension archive.

```bash
irori ext submit lantern.irori-ext.zip release.json preview.png
irori ext submit lantern.irori-ext.zip release.json preview.png --confirm DIGEST --output lantern.review.zip
```

To request withdrawal, run `irori pack withdraw community.aurora 0.1.0 "Superseded by 0.1.1"`. Check the advisory, then repeat the command with `--confirm DIGEST --output withdrawal.review.zip`. For an extension, review the advisory before confirming it.

```bash
irori ext withdraw community.lantern 1.0.0 "Superseded by 1.0.1"
irori ext withdraw community.lantern 1.0.0 "Superseded by 1.0.1" --confirm DIGEST --output lantern.withdrawal.zip
```

This packet carries only an advisory for the specified version.

These commands work offline. Deliver the review packet through the catalog maintainer's verified submission channel. The confirmation digest protects your review against changes and does not prove authorship. Maintainers must verify identity, license, dependencies, compatibility and contents, including checking the package digest against the review. Only maintainers can sign a catalog update. For a withdrawal, remove the listing and include the approved advisory in the signed catalog. Affected users receive the warning when Irori checks the new catalog. Critical revocations require a separate maintainer decision. Do not send signing keys with a packet.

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
- Out-of-process logging: `stderr` from `irori-ext-host` is captured into bounded per-extension log buffers via `crates/core-io/src/log_cap.rs` so noisy scripts cannot bloat launcher logs.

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
  "permissions": {
    "hosts": ["https://api.example.org"],
    "library_read": true,
    "metadata_write": false,
    "pre_launch_hook": false,
    "ui_slots": ["game_card_badge", "game_page_section", "bigpicture_shelf"]
  }
}
```

Permission enforcement rules:

- Default deny: every permission defaults to `false` or empty (`[]`). Host functions refuse any call whose capability was not granted in the approved manifest.
- Network mediation: extensions never open sockets directly. All outbound HTTP requests pass through a host RPC (`net.fetch`) routed through `crates/core-io/src/http.rs` in `irori-services`, enforcing exact scheme (`https` only) and host allowlist matching against `permissions.hosts`, obeying Irori's offline mode, and stripping ambient cookies/credentials.
- Consent UX: installing or upgrading an extension whose permissions expand presents a typed consent summary modeled directly on `crates/scripts/src/consent.rs`, listing every host and write/hook capability in plain language before the user approves with one click.
- Auditability: bundled or first-party curated extensions must align with the host transparency rules in [SECURITY.md](../SECURITY.md); third-party extensions display their exact declared host allowlist in the Extensions settings screen and can be revoked at any time.

### 3.3 Extension Points on Decoupled Boundaries

Because Irori's backend facade (`crates/services`) communicates with stores through `DynStore` (`crates/core/src/store.rs`) and with UI features through `crates/ui/src/hooks/mod.rs` and narrow capability ports, extensions plug directly into clean boundaries without special-case coupling.

#### Data hooks and notifications

| Hook | Required permission | Host wiring and behavior |
| --- | --- | --- |
| `metadata.resolve` | `library_read` (+ `hosts` if remote) | Wired in `crates/extensions/src/hooks/metadata.rs` and `crates/feature-import-dialogs/src/dialogs/metadata_fetch/resolve.rs`; supplies supplemental metadata with strict `https://` allowlist and global-IP validation |
| `artwork.search` | `hosts` | Wired in `crates/extensions/src/hooks/artwork.rs`, `crates/feature-import-dialogs/src/dialogs/steamgrid/search.rs`, and `crates/services-metadata/src/artwork_fill.rs` (empty-slot fallback); returns validated candidate cover, hero, or logo URLs |
| `feed.items` | `hosts` | Wired in `crates/extensions/src/hooks/feed.rs` and `crates/services-discover/src/news_feeds.rs` (capped at 50 items, public `https://` validation); contributes attributed items to News feeds |
| `collection.filter` | `library_read` | Wired in `crates/extensions/src/hooks/collection.rs` and `crates/feature-library/src/ext_collections.rs`; computes dynamic smart-collection membership strictly filtered against input game keys |
| `store.adapter` | `hosts` + `metadata_write` | Wired in `crates/store-extension`; implements a read/sync/launch bridge registered alongside native stores as a `DynStore` (`Runner::Extension`) |
| `launch.before` | `pre_launch_hook` | Wired in `crates/extensions/src/hooks/launch.rs` and `crates/services/src/games/ext_launch_hook.rs`; fail-open 1.5 s hard timeout, safe ASCII env additions (dangerous env blocklist), and optional user `Notice` |

#### Local data and game events

Run `irori ext capabilities --json` and compare [the SDK](../crates/extensions/src/irori.d.ts) with the installed host. New permissions are off by default. Calls operate on the visible library. Request only the permissions needed for an operation. See [data and history](../examples/extensions/DATA.md) and [notifications, queue controls and paginated imports](../examples/extensions/LIFECYCLE.md). The offline fixture runner uses simulated replies only.

The four `game.*` notifications require explicit subscriptions, `game_events` and `library_read`. They are best effort, bounded and asynchronous. A notification cannot hold up game startup or cancel a completed installation. The supervisor resolves the bundle when needed. It does not run an event worker while the queue is empty.

To contribute an order, return a `collection.filter` result with `sort_only: true` and ordered `game_keys`. The library keeps unranked games in their existing order after the ranked titles. Independent filters still apply. Selecting multiple order-only results preserves the native sort. A regular collection with `ranked: true` still filters and orders its own members.

#### Optional peer messages

Both manifests must grant the other's ID and major version in `permissions.peers`. See the offline [sender](../examples/extensions/paired/sender/index.js) and [reader](../examples/extensions/paired/reader/index.js). Neither extension starts the other. A missing peer leaves the extension usable. Changes to the granted targets require review. Only the default account slot participates.

| Method | Behaviour |
| --- | --- |
| `host.peers.status({peer})` | Reports `ready`, `unavailable`, `incompatible` or `not_linked` for a declared peer. |
| `host.peers.publish({peer, topic, value})` | Stores one non-null JSON value up to 4096 bytes per directional topic in memory. |
| `host.peers.read({peer, topic})` | Reads the last value sent by the named peer, or null. |

Call methods through `irori.callHost`. Up to eight peers, eight topics per direction and 128 retained values per launcher are allowed. Unloading or replacing a package clears its messages. Never send credentials, publish private game data or treat a response as permission to use another capability.

#### Desktop placement

Use a loaded sidebar page to replace Library, Activity, Downloads or the game widget area for the current session. Only these surfaces are available for replacement. A second selection confirms a conflicting owner. Click the selected control again to undo. A native navigation shortcut restores its page. Safe mode, a missing page, a changed revision or an unavailable host returns control to Irori. Pinning a button to the game or activity page is separate from replacing it. Add a game in the palette keeps an explicit route to the original dialog. A page receives no extra game context through placement.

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

## Independent extension releases

The optional [desktop examples](../examples/extensions/official/README.md) ship as separate ZIPs. The local Studio remains usable without a catalog. In Stores or Settings, open Addons and choose the catalog. Search by name or task, select a release and check its version, origin, author, size, changes and requested access. **Download and test** runs the verified package against fixtures in the helper. Nothing is installed until the user accepts the permission sheet. Closing a test discards its archive.

### Signed selection and lifecycle

- The client needs a trusted public bootstrap at build time or an existing trust store. A missing bootstrap never permits a network response to authorize its own key. The optional public HTTPS base is selected with `IRORI_ADDONS_BASE_URL`. The default static paths are `/v1/catalog.json` and `/v1/root.json`. Neither depends on an account, metrics, uploads or votes. Metrics require an explicit build-time endpoint.
- Legacy `packs` entries remain safe for old readers. The optional signed `releases` list adds application, platform and API requirements. Keep a single owner and type for each ID. Select the highest stable, compatible, unblocked version by semantic precedence. The verified envelope remains intact. Display, previews and approvals refer to the same kind, ID, version and archive digest.
- The last verified index is rechecked before it is displayed from disk. Expired snapshots are informational. A review holds one bounded ZIP in memory. The client verifies it again and checks the current trust state and the previous grant when the user confirms. A local copy requires an explicit review. Local imports have no catalog provenance.
- A successful catalog upgrade preserves a disabled extension, its data and denied hosts. A failed or declined upgrade leaves the existing installation untouched. An advisory reports a problem. A critical withdrawal blocks the affected installed version across restarts while retaining data. Offline clients only know decisions they have received. Publish a reviewed fix at a higher version. Keep the revocation in subsequent snapshots.
- No polling task is required. When the Addons page loads with catalog-managed extensions and no game is running, it can check for updates at most once per day in the current process. Manual refresh remains available. ZIPs require a user action.

### Public distribution

The [origin runbook](../scripts/addons/RELEASE.md) describes separate root and release signing, staged publication, updates, readback and critical withdrawals. [Community intake](../scripts/addons/COMMUNITY.md) binds a creator claim and reviewer endorsement to the submitted bytes. A signed listing may declare permissions before download. The launcher checks them against the manifest before preview or approval. Legacy listings still require inspection of the archive. The twenty [official extensions](../examples/extensions/official/README.md) remain optional.

### Create and rehearse

Use [the Studio guide](../examples/extensions/STUDIO.md) to create a project, test it, review a ZIP and export a review packet. The [local rehearsal](../scripts/addons/README.md) covers author review, the nine signed snapshots, incompatible offers, consent, a withdrawal and key rotation. Its special build reads only local catalog files. The public bootstrap belongs to that run alone. Never release a rehearsal build or ship private keys.

## 4. Phased Delivery Roadmap

### Step A: Unified Declarative Theme and Layout Packs + `--safe-mode` (Implemented)

- `manifest_version: 1` pack loader, WCAG contrast validator, `archive_guard`/`fs_guard` extraction, and boot-sentinel safe-mode recovery live in `crates/packs/src/lib.rs` and `crates/extensions/src/boot_sentinel.rs` (wired onto `Backend::packs` in `crates/services`).
- `--safe-mode` and `irori://addon/...` deep-link handling live in `crates/irori/src/{cli.rs,helpers.rs,main.rs}` with first-frame sentinel clearing.

### Step B: `irori-ext-host` MVP (Read-Only Data Hooks and Declarative UI Slots, Implemented)

- Standalone `crates/ext-host` (`irori-ext-host`, Layer 5, `#![forbid(unsafe_code)]`, zero `gpui` deps) embeds QuickJS (`rquickjs` with pre-generated bindings) over length-prefixed JSON-RPC 2.0 stdio transport via `crates/helper-ipc`.
- Lazy process supervision, per-extension memory/timeout limits, mediated `https`-only host-allowlist fetch, and the 3-failures-in-60s crash kill-switch live in `crates/extensions/src/ext_host.rs` (wired onto `Backend::ext_host` in `crates/services`).
- Declarative slot validation (`game_card_badge`, `game_page_section`, `bigpicture_shelf`) lives in `crates/extensions/src/ui_slot.rs` and native `irori-ui-kit` rendering in `crates/ui-kit/src/components/ext_slot.rs`.

### Step C: Curated Catalog, Wired Hooks and Slots, Pack Slots, TrialBar, and Unified Addons UI (Implemented)

- Signed, curated community pack/extension catalog, revocation checks, `TrialSession` lifecycle, and trust store live in `crates/packs/src/catalog/` with optional metrics and submission routes in `services/addons-edge`. Serve signed files from a static origin.
- Sandboxed custom store adapters (`crates/store-extension`, `Runner::Extension`) expose `store.*` hooks (`store.descriptor`, `store.login_flow`, `store.login`, `store.logout`, `store.games`, `store.extra_info`, `store.install_info`, `store.updatable_games`, `store.download_plan`, `store.launch_plan`, `store.after_exit`, `store.wishlist_ids`, `store.rescan_local`, `store.client_action`, `store.launch_options`, `store.achievements`, `store.achievement_summaries`, `store.remote_playtime`, `store.remote_last_played`, `store.extras`, `store.extra_url`), host-owned version pinning and confined executable picking, Mode 1 `irori-depot` downloads with redirect/SSRF/`fs_guard` enforcement (including hardened `Runner::Extension` extra downloads in `crates/services/src/downloads/files.rs`), Mode 2 confined launches and allowlisted URI client actions, and `--extension-auth` ephemeral WebView sign-in via `crates/sign-in`. Unsandboxed host-execution hooks (`Store::prepare`, `Store::prefetch_dependencies`, `Store::install_in_bottle`) and unconfined `$HOME` `Store::sync_saves` remain intentionally closed (`store_prepare = false`, `cloud_saves = false`).
- All 5 non-store hooks (`launch.before`, `metadata.resolve`, `artwork.search`, `feed.items`, `collection.filter`) and all 4 declarative UI slots (`game_card_badge`, `game_page_section`, `sidebar_page`, `bigpicture_shelf`) are wired end to end with offline unit, GPUI, and real-binary `irori-ext-host` E2E tests.
- Mediated host APIs (`host.http.fetch`, `host.kv.*`, `host.secrets.*`, `host.fs.*`), `ConsentStore` SHA-256 verification and per-host revocation, DX CLI (`irori ext new/check/build` + `irori.d.ts`), and `--ext-dev <dir>` ephemeral session consent live in `crates/extensions`.
- The unified Addons UI (`crates/feature-extensions`, `irori-extensions-ui`, `#![forbid(unsafe_code)]`, wired via `AddonsHooks`) provides 6-slot `PackSlotsPrefs` and `ValidationReport` `--fix` diagnostics in `Settings > Appearance`, Installed Addons + signed Community Catalog in `Stores > Addons`, Quick Peek and floating `TrialBar`, Big Picture `Packs` pane integration (`crates/ui-bigpicture/src/pack_runtime.rs`), local `.irori-pack.zip`/`.irori-ext.zip`/folder install, typed consent review, per-host revocation, kill-switch recovery, `--safe-mode` banner, and `irori://addon/<id>` preview.
