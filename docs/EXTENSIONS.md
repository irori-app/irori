# Extensions and Declarative Packs Architecture

[First desktop theme](../crates/packs/examples/studio-guide/README.md) · [Five themes and downloads](../crates/packs/examples/stage/README.md) · [Design guide](../crates/packs/examples/studio-guide/design.md) · [Code guide](../crates/packs/examples/studio-guide/code.md) · [Troubleshooting](../crates/packs/examples/studio-guide/help.md)

[Desktop widgets, game icons and the optional Pulso provider](../crates/packs/examples/DESKTOP_IMAGES.md)


Normative architecture specification and contract for two complementary extensibility surfaces in Irori:

1. Unified declarative Theme and Layout Packs (`crates/packs`, zero executable code, safe on first boot, covering Desktop, Big Picture, icons, glyphs, sounds, fonts, and backdrops).
2. Out-of-process functional extensions hosted by a standalone `irori-ext-host` QuickJS worker binary (`crates/ext-host` + `crates/extensions` + `crates/store-extension`, zero idle CPU and zero RAM when unused, OS-sandboxed, capability-gated, rendering declarative UI through `crates/ui-kit` without exposing GPUI).

All workspace invariants, dependency layer rules, and verification commands live in [AGENTS.md](../AGENTS.md). External network policy and trust boundaries live in [SECURITY.md](../SECURITY.md).

New to extensions? [Put a badge on a game cover](../examples/extensions/README.md) or [connect a theme to a collection](../crates/packs/examples/studio-guide/extensions.md).

## 1. Design Principles

Every extensibility mechanism in Irori obeys five hard constraints:

- Zero overhead when unused: users who install no packs or extensions pay zero extra background processes, zero idle CPU, and zero extra resident memory.
- GPUI stays strictly internal: neither declarative packs nor functional extensions ever link GPUI, load native dynamic libraries into `irori`, or inject arbitrary CSS/HTML/WebViews into the main window.
- Strict process and filesystem isolation: untrusted pack archives pass through `crates/core-io/src/archive_guard.rs` and `crates/core-io/src/fs_guard.rs`, and untrusted scripts run out-of-process in an isolated QuickJS runtime.
- Explicit typed consent before privilege escalation: capabilities follow the plain-language approval model established in `crates/extensions/src/consent.rs` and remain auditable against [SECURITY.md](../SECURITY.md).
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

To import a local theme, choose **Import file** or **Import folder** in Settings > Appearance. Stores > Addons accepts both themes and extensions. Select the folder containing the root manifest, the manifest itself, or the archive. A visual pack uses `manifest.json`. An extension uses `extension.json` and always goes through the separate permissions review. If both files are present, split the projects. If neither is found, check that you selected the project root and that the ZIP contains no extra enclosing folder.

Review the name, ID and version, then choose **Add to Irori**. A local import cannot replace an existing ID. Use a distinct ID for a fork. For an old Big Screen `.irori-theme.json` file, check the proposed v2 copy, its palette and the layout when present. Cancel to discard the copy. The original file stays unchanged either way. For temporary authoring sessions use `--pack-dev <dir>`.

For a live preview in a build with Addons, start Irori with `irori --pack-dev ./aurora` and edit the folder in place. Save the manifest or a nested asset. Irori groups file changes for 160 ms and runs the local checks again on a worker. Existing slot pins still win. For example, set Desktop to inherit if a separate Desktop pack hides your draft. Invalid edits keep the last validated settings. Correct the reported field and save again. If you are editing media, keep backups of the original files. The preview never rewrites your folder or the installed version.

Switching to another preview ends the watch. Start the command again to return to your draft. Safe mode blocks development previews. Ordinary installed packs have no live watcher.

Choose a primary pack to set the overall look. You can then choose the desktop theme, Big Screen theme, icons, button glyphs and sounds separately. The color dots show a pack's palette when it supplies one. To keep the original Irori icons while changing everything else, select **Irori default** in **Icon pack**.

| Choice | What happens when the primary pack changes |
| --- | --- |
| Inherit | Follow the new primary pack. Use built-in assets for resources it lacks. |
| Irori default | Keep using the built-in assets for this slot. |
| A named pack | Keep that pack selected. If it is unavailable, use built-in assets and keep the selection until you replace or remove it. |

**Reset all** in Appearance clears all six choices. The controller reset in the Big Screen Packs pane clears only the three Big Screen overrides. On a controller, cycle from **Inherit** to **Irori default** and then through installed packs. Use the reverse direction to go back.

**Preview colors** samples the catalog palette. A full preview temporarily changes the primary pack and keeps your separate choices. Use **Compare** to switch to the original look, **Keep** to install the preview, or **Discard** to go back. Closing the preview window also cancels the preview. Removing a pack clears references to that pack and preserves games and game settings.

If you already chose separate icons, a trial with usable icons shows their current source. Select **Use this theme’s icons** to try its icons or **Restore previous icons** to undo the switch. **Compare** still shows the original set. **Keep** saves inheritance only when you chose the new icons. A more recent choice in another window takes priority.

Keep verifies that the files still match the signed download. A changed trial or a conflicting installed ID cancels installation and restores your saved look. Keep never replaces an installed pack. Archive paths are limited to 32 components and 1024 bytes. The top-level `scaled-sounds` directory is reserved for audio generated during a trial.

If Irori closes during **Keep**, the next normal launch checks the saved selection before loading the theme. A saved selection keeps its new pack. If the selection was not saved, the old appearance remains. The incomplete directory is moved aside under `packs/.interrupted-<nonce>` so local edits are still recoverable. Irori only moves a directory with the matching temporary tag. Recovery never downloads or enables a different item. Safe mode defers this check until normal startup.

For integrations, keep absent, null and blank values in `iroriUi.packSlots` as inheritance. A non-primary slot with the reserved string `@irori` requests built-in assets. The marker is outside the valid pack ID grammar. Never use it as a directory name. A primary slot without a selection uses Irori's configured appearance. Existing configuration files need no rewrite.

#### Visual fields

[Pack visuals](../crates/packs/examples/README.md) lists supported Desktop geometry, media, typography, panels, Big Screen Home settings and fonts, including precedence and accessibility limits.

#### Native regions (experimental)

[Game page regions](../crates/packs/examples/README.md#game-page-regions-experimental-version-1) documents optional `desktop.game_page` version 1, Cinema and Compact. Users enable the feature separately from the theme. Irori owns navigation and primary actions and reuses the validated `game_page_section` cache. No extra extension calls are made by the layout.

[Big Screen Home regions](../crates/packs/examples/README.md#big-screen-home-regions-experimental-version-1) describes the separate opt-in for anonymous shelf groups and native sizing. Explicit user preferences take precedence.
[Quick Access overlay](../crates/packs/examples/README.md#quick-access-overlay-experimental-version-1) covers independent style and transition switches. Only native rows accept the validated hints. The host retains session controls, input, reduction settings and alerts.

#### Theme controls, manifest v2, revision 6

[Theme controls](../crates/packs/examples/README.md#theme-controls-manifest-v2-revision-6) includes the binding table, author fields, Aurora example, recovery and migration.

#### Independent palettes and targets (v2)

| Field | Type and default | Live consumers and precedence | Coverage |
| --- | --- | --- | --- |
| `targets` | Array of `desktop`, `bigpicture`. An absent or empty list infers surfaces from the seed, blocks and media. | Limits visual slots during selection, preview, Keep and startup, including shared wallpaper and fonts. Icon, glyph and sound slots remain independent. v1 keeps its original behavior. | `v2_targets_limit_theme_and_shared_media_but_keep_independent_resources` |
| `bigpicture.seed` | Optional full seed with the same colors and mode as the root seed. | Big Screen uses this palette before the shared seed. It still applies its own overrides, user choices and contrast safeguards. Root accent controls only affect the shared seed. Slot swatches show the corresponding palette. | `independent_big_screen_palette_falls_back_to_shared_seed`, `independent_seed_reports_its_own_field_paths` |

Apply a TV-only theme over a shared theme and Desktop keeps the previous theme as its slot selection. Select Inherit on Desktop to follow the primary again. Explicit choices always win. To support older readers, include a shared root seed as fallback. Declare `bigpicture.seed` in `requires_features` if the separate palette is essential.

#### Theme Studio and local profiles

[Layout and motion reference, English and Portuguese walkthroughs](../crates/packs/examples/SCENES.md). A v2 pack can include optional scenes for [editable destinations](../crates/packs/examples/SURFACES.md). Layout and motion require separate local opt-ins. Confirmations and recovery remain native. Check the [field contract](../crates/packs/examples/SCENES.md#field-contract) for defaults, work triggered and examples. A new scene field needs one entry in that table. The coverage check follows the offline schema, including component references.

[Create an editable draft, share an appearance or switch between local looks](../crates/packs/examples/THEME_STUDIO.md). The authoring UI is optional. Installed packs also work without the editor.

The public pack release is independent of the manifest, scene readers and draft format. In a v2 Studio draft, optional `pack_version` holds three decimal components (0 through 4294967295 each, no leading zeroes except zero itself, no prerelease or build suffix). Earlier drafts without this field start at `0.1.0`. Studio omits that default on save. An unsupported value stays private and blocks export until explicitly excluded. Advancing one component resets the lower ones to zero and never wraps.

Studio writes the chosen number to the ZIP manifest's `version` and carries it into offline review. Keep the public name stable and check the resulting ID. A higher number grants no overwrite permission. See [testing a version change and returning to an earlier ZIP](../crates/packs/examples/SCENE_TESTING.md#test-a-theme-update-and-return-to-the-original).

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

Read the package file list, permissions, version, license, notes and dependencies printed by the first command. Check that you have permission to redistribute every file. Replace `DIGEST` with the confirmation value printed for that exact review. If anything changes, repeat the first command. The second command writes a new packet with `review.json`, the original package and a re-encoded preview. It refuses to overwrite an existing file. Use `irori ext submit` for extensions.

To request withdrawal, run `irori pack withdraw community.aurora 0.1.0 "Superseded by 0.1.1"`. Check the advisory, then repeat the command with `--confirm DIGEST --output withdrawal.review.zip`. Use `irori ext withdraw` for an extension. This packet carries only an advisory for the specified version.

These commands work offline. Deliver the review packet through the catalog maintainer's verified submission channel. The confirmation digest protects your review against changes and does not prove authorship. Maintainers must verify identity, license, dependencies, compatibility and contents, including checking the package digest against the review. Only maintainers can sign a catalog update. For a withdrawal, remove the listing and include the approved advisory in the signed catalog. Affected users receive the warning when Irori checks the new catalog. Critical revocations require a separate maintainer decision. Do not send signing keys with a packet.

## 3. Out-of-Process Functional Extensions (`irori-ext-host`)

Functional extensions run JavaScript/TypeScript bundles inside a dedicated, standalone Layer 5 helper binary named `irori-ext-host` embedding QuickJS (zero `gpui` or `gpui-kit` dependencies, mirroring the out-of-process isolation pattern already used by `crates/sign-in` on Linux).

Check `irori --help` before using these examples. The 1.7.1 release includes `general`, `ui-slot` and `store-adapter`. This branch adds more starters, offline tests and diagnostics. Check the actual binary with `irori ext capabilities --json`. A capability describes the build. The user still decides what to grant.

#### Check an installation

Run `irori ext doctor` to look for the helper beside the executable. Add `--probe` to start it, verify the reply and close it without running a project. Both forms accept `--json`. An unsuccessful check exits with a nonzero status. The report contains the version, operating system, probe flag, result and failure category.

| Result | Next step |
| --- | --- |
| `missing` | Install the complete package. Packagers should ship `irori-ext-host` beside `irori` in the main package. |
| `not_executable` | Check the file type and execute permissions. |
| `startup` | Check the loader, dependencies and operating system restrictions. |
| `protocol` | Install matching versions of the launcher and helper. |

After a repair choose **Retry** under **Addons**. A failed startup is shared for 30 seconds. Another request after that can retry. There is no polling. Missing helpers do not count as script crashes or change the user's grants. Downloads that depend on the helper wait for recovery. Retry wakes the queue after a successful check. It respects your pause, offline and consent settings. If a script itself keeps crashing, review its diagnostics before enabling it again.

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

#### Editing a running extension

Use a project ID separate from your installed copy. Start `irori --ext-dev ./my-badge` in a build with Addons. Review the initial access request. Edit the entry file and save. Irori groups writes and checks the new bundle in a disposable helper without a connection to host services. That check runs top-level code after approval. Register hooks at the top level and request data inside a hook. A syntax error leaves the previous version working. Fix the line reported by the helper and save again.

New permissions, hosts or slots pause the reload. Read the changes before accepting. Cancel to keep the previous version. If the files change while the dialog is open, the old approval cannot publish the new bytes. Revoked hosts stay revoked. The session ends when you disable the extension or quit Irori. No development grant is written to disk. Restart with a new ID if you rename the project.

The check shares the regular helper limits. If every worker is occupied, wait for one to hibernate and save again. Close games from a development store before replacing it. If a different dialog is open, close it and save again. Safe mode suppresses development sessions.

To exercise a real helper locally, build `irori-ext-host`, place it beside the test executable and run `cargo test -p irori-extensions-ui dev_edits_use_a_real_disposable_worker -- --ignored`. The test uses a temporary project without an account.

### 3.2 Capability Manifest and Consent Model

#### User choices in functional extensions

Run `irori ext new badge --kind ui-slot` and open `extension.json`. The generated badge has one switch. After approval, open Installed, then its information sheet and Customize. Change the switch, save, and revisit the badge. Permissions are a separate action on the same sheet. Saving a preference never grants access, enables an extension or starts a process.

```json
{
  "options": {
    "version": 1,
    "fields": [
      {
        "id": "uppercase",
        "target": "setting",
        "label": { "en": "Uppercase badge", "pt_BR": "Selo em maiúsculas" },
        "control": { "type": "toggle", "default": false }
      }
    ]
  }
}
```

```js
irori.registerHook("ui.slot", () => {
  const text = "Aurora"
  return { type: "badge", label: irori.settings?.uppercase ? text.toUpperCase() : text }
})
```

Use the same label, ID, defaults and migration rules as theme controls, with the following differences.

- Every destination must be `setting`. Provide 1 to 24 fields. A select has 2 to 24 choices. Numbers are integers between -10000 and 10000 in up to 200 equal steps. Colors are `#RRGGBB` and switches are booleans.
- The host makes a frozen, read-only `irori.settings` object with just the declared keys and validated scalar values. Optional chaining allows earlier hosts to use a fallback. Missing declarations yield an empty object on current hosts.
- Choices are shared by this extension's account slots. Use the secrets API for credentials. An extension cannot request a path, a URL permission or an account through these controls.
- The current hook finishes with its own values. The next invocation starts a fresh worker for each affected slot on demand. Other extensions keep running. A changed package must be reviewed again before editing. Development sessions and standalone fixtures use the declared defaults without reading the installed profile.

The regression test `real_worker_uses_only_declared_options_and_refreshes_after_reset` covers defaults, changes, restored fields and unchanged consent through the process boundary.

#### Capability requests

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
- Network mediation: extensions never open sockets directly. All outbound HTTP requests pass through a host RPC (`net.fetch`) routed through `crates/core-io/src/http.rs` in `irori-services`, enforcing exact scheme (`https` only) and host allowlist matching against `permissions.hosts`, obeying Irori's offline mode, and stripping ambient cookies/credentials.
- Consent UX: installing or upgrading an extension whose permissions expand presents a typed consent summary modeled directly on `crates/extensions/src/consent.rs`, listing every host and write/hook capability in plain language before the user approves with one click.
- Auditability: bundled or first-party curated extensions must align with the host transparency rules in [SECURITY.md](../SECURITY.md); third-party extensions display their exact declared host allowlist in the Extensions settings screen and can be revoked at any time.

#### Update or reject an extension

Close games that use the store before updating it. Review the version, capabilities and new hosts in Addons. A pending update leaves the approved version in place. Rejecting the pending change keeps that version. If the files or installed version changed after opening the review, open it again. An update preserves the disabled state, crash protection and any revoked hosts, even if a host disappears and comes back. Use the permissions screen to restore access explicitly.

The installer copies the reviewed files to a private staging directory, checks the manifest and entry point again, and keeps the old directory until the grant is written. After a process interruption, the next inventory scan or launch verifies the staged change and restores the previous files if the grant was never committed. If someone changed those files during recovery, Irori stops the operation and preserves the conflicting copies. Back up the affected extension and its hidden change directory before repairing it. This recovery covers process exits. It does not guarantee durability after storage failure.

### 3.3 Extension Points on Decoupled Boundaries

Because Irori's backend facade (`crates/services`) communicates with stores through `DynStore` (`crates/core/src/store.rs`) and with UI features through `crates/ui/src/hooks/mod.rs` and narrow capability ports, extensions plug directly into clean boundaries without special-case coupling.

#### Finding releases

In Stores and Accounts, open Addons. **Installed** opens first and works with no catalog. **Explore** loads the signed catalog on demand. **Updates** reuses that catalog, the current search and target filters, and your installed versions. The badge shows the installed version followed by the available version. A theme still offers a trial. Review a functional update before accepting its access.

Only a higher release for the same kind and ID appears in Updates. Development sessions, incomparable local versions, build-only changes and critically revoked releases are excluded. Switching tabs does not request another download. After changing a local installation, the hub updates its inventory and revocation warnings. Use Refresh to check the feed again. Returning to Installed does not discard a trial.

#### Item details and diagnostics

Open the information button in Appearance, Installed, Explore or Updates. The sheet shows what is known about that copy. Check the origin, author, version, compatibility and requested access. A listing can explain the purpose of its permissions. Review the actual list from the downloaded package before granting access. No dependency is installed from this text. Close the sheet to leave everything as it was.

Catalog maintainers can include an optional signed `details` object on a listing. For example, an extension might describe its new artwork source like this.

```json
{
  "details": {
    "license": "MIT",
    "compatibility": "Irori 1.6.8, API 1",
    "changes": "Adds a second cover source.",
    "dependencies": ["Cover service account"],
    "permission_purpose": "Uses the game's title to search the cover service."
  }
}
```

Use plain text. The limits in bytes are 160 for license, 256 for compatibility, 2048 for changes and 1024 for permission purpose. List up to 16 dependencies of up to 128 bytes each. Older listings may omit these fields. Missing information does not guarantee compatibility.

In an installed item's details, **Copy diagnostics** puts a small JSON report on your clipboard. It includes format, status and permission categories or visual feature counts. It leaves out names, IDs, paths, domains, credentials, logs and error text. Check the report before sharing it. Nothing is sent automatically.

#### Reviewing a catalog extension

Open the listing to see static details. **Review and install** downloads the exact signed archive. This step never starts JavaScript. Read the requested access, including hosts, and approve or close the dialog. Closing leaves your current version and grants alone. For a pending local update, finish that review in Installed first.

The archive must pass the same strict profile as `irori ext check --hub`, match the signed ID and version, and fit 4 MiB unpacked with up to 128 KiB extra for ZIP overhead on the wire. Include the exact byte count in `size_bytes`. Legacy entries with zero or missing size still use the hard cap. An update must have higher semantic version precedence. Build suffixes do not rank versions. A local development version without a comparable number needs manual review outside the catalog.

A review holds bounded bytes in memory and drops temporary files before showing permissions. Approval repeats verification against current trust, reopens the same bytes, and checks that the rights and previous grant still match. If the dialog expires, refresh the catalog. A missing release trust root blocks remote review. Local files remain available. Test with `cargo test -p irori-extensions-ui trial_bar::extension` and `cargo test -p irori-extensions catalog_download`. Add `measure_catalog_review -- --ignored --nocapture` to the first package's test command in place of its filter to time both checks offline.

#### Data Hooks (All 5 Non-Store Hooks Wired)

| Hook | Required permission | Host wiring and behavior |
| --- | --- | --- |
| `metadata.resolve` | `library_read` (+ `hosts` if remote) | Wired in `crates/extensions/src/hooks/metadata.rs` and `crates/feature-import-dialogs/src/dialogs/metadata_fetch/resolve.rs`; supplies supplemental metadata with strict `https://` allowlist and global-IP validation |
| `artwork.search` | `hosts` | Wired in `crates/extensions/src/hooks/artwork.rs`, `crates/feature-import-dialogs/src/dialogs/steamgrid/search.rs`, and `crates/services-metadata/src/artwork_fill.rs` (empty-slot fallback); returns validated candidate cover, hero, or logo URLs |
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
| `sidebar_page` | Standalone extension page in desktop sidebar (`crates/irori/src/sidebar.rs`, capped at 6 entries) | All game page nodes plus `grid`, `list`, `input`, `toggle` and `command` |
| `bigpicture_shelf` | Big Picture home rail (`crates/ui-bigpicture/src/pack_runtime.rs` + `crates/feature-bigpicture/src/view/mod.rs`) | Shelf title + ordered list of existing `GameId` entries with optional short subtitle badges |

A tree supports up to 64 nodes and a depth of 6. A list has `children`. A grid also has `columns` from 1 to 4. Give every interactive control on the sidebar a distinct `action_id`. Set `checked` on a toggle. A click sends the next boolean as `value`. An input opens a search box. Only explicit submission sends `value`, a single line of up to 256 characters. A `command` is a button that can also appear in the palette while its validated page is cached. See [Compass](../examples/extensions/compass/index.js).

#### Add a shortcut

An optional `commands` array in `extension.json` makes a shortcut available as soon as Irori has registered the approved extension. Opening a menu or searching these labels starts no worker. This excerpt comes from the [Compass manifest](../examples/extensions/compass/extension.json).

```json
{
  "events": ["ui.slot", "ui.action"],
  "permissions": { "ui_slots": ["sidebar_page"] },
  "commands": [
    { "target": "palette", "action_id": "reset", "label": "Reset sample games",
      "labels": { "pt_BR": "Restaurar jogos de exemplo" } }
  ]
}
```

A `palette` shortcut needs `sidebar_page`. A `game_menu` shortcut needs `game_page_section` and receives the selected game in `game`. Declare both `ui.slot` and `ui.action` for either target. Return a `notice` for feedback from a game menu. Use up to six unique action IDs per extension, labels of up to 80 characters and up to 24 translations per label. Irori checks that the command still belongs to an enabled extension before running it. A matching manifest shortcut takes precedence over its cached button.

| A command in the palette | An action for the selected game |
| --- | --- |
| ![Find Compass by name](images/extensions/compass.webp) | ![Game menu with an extension action](images/extensions/game.webp) |

#### Show a number in a theme

A `collection.filter` result may include `metric` (an unsigned 32-bit count), `caption` (one line, up to 64 characters) and `series` (up to 28 unsigned 16-bit values) on each collection. Invalid optional values are ignored. [Pulso](../examples/extensions/pulso/index.js) uses your real played count and a sample chart. Bind a widget to that collection with `series` enabled. If no data is available the optional tile hides. The palette lists up to twelve current collections. Select one to toggle its library filter without changing other filters. Select it again to undo.

#### `game_page_section` Contract and Opt-In `launchfix` Reference

Extensions declaring `"game_page_section"` in `permissions.ui_slots` mount inside the Game Page Compatibility tab (`crates/feature-game/src/page/ext_slots.rs`, orchestrated in `crates/extensions/src/ui_slot_runner.rs`). When zero extensions are enabled or `--safe-mode` is active, Irori performs zero disk I/O and spawns zero workers.

- `ui.slot` payload (`GamePageSlotPayload`): `{ slot: "game_page_section", runner, app_name, title, steam_app_id?, os }`, invoked off-thread with a bounded 3,000 ms timeout (`GAME_PAGE_SLOT_TIMEOUT_MS`) so cold mediated `host.http.fetch` calls succeed while cached `host.kv` reads return in milliseconds. Returning `null` hides the section for that game.
- `ui.action` payload (`UiActionPayload`): `{ slot: "game_page_section", action_id, game }`, invoked with a bounded 2,000 ms timeout (`UI_ACTION_TIMEOUT_MS`) when the user clicks a declarative `button`.
- `ui.action` outcome (`UiActionOutcome`): `{ node?, copy_text?, notice? }`. `node` replaces the extension's card in place after `validate_slot_tree`, `copy_text` (<= 512 chars, no NUL bytes) writes to the clipboard on explicit user click, and `notice` shows a short toast. External `link` nodes are strictly validated (`https://` only, no embedded credentials or whitespace) across `crates/extensions`, `crates/ui-kit`, and `crates/feature-game`.
- Reference bundle: `examples/extensions/launchfix/` (`community.launchfix`) demonstrates an opt-in Proton launch options extension using allowlisted `https://raw.githubusercontent.com` and `https://api.github.com` fetches plus `host.kv` caching (24 h hit/index TTL, 6 h miss TTL) and safe copy-to-clipboard actions without touching Steam config files. Validate locally with `irori ext check --hub examples/extensions/launchfix`.

## 4. Phased Delivery Roadmap

### Step A: Unified Declarative Theme and Layout Packs + `--safe-mode` (Implemented)

- `Backend::packs` owns the shared v1/v2 pack service. Addons, Appearance, catalog trials and the fallback settings panel use it. The worker-side `inventory()` shares one sorted snapshot across readers. Use `get(id)` to find a pack and `assets(id)` to discover file names on demand. Successful local installs, removals and promotions invalidate that snapshot. Call `invalidate_inventory()` on explicit reload or a development edit. Read `inventory_revision()` on the UI thread without waiting for the file system.
- The validator and extraction guards live in `crates/packs`. Safe-mode recovery lives in `crates/extensions/src/boot_sentinel.rs`.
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
