# Themes and Layout Packs Guide

Read this guide in [Português (Brasil)](THEMES.pt-BR.md).

Irori theme and layout packs customize both the Desktop window and Big Screen from a single declarative `.irori-pack.zip` archive. Installed packs contain zero executable code and never run JavaScript at runtime.

## 1. Using themes in Irori

### Apply a built-in palette or installed theme

1. Open Settings, then select Appearance, then Theme.
2. Pick a built-in palette or an installed pack to preview it on your library.
3. Choose which slots come from the pack (Desktop colors, Desktop layout, Big Screen theme, icons, controller glyphs, sounds, or fonts). You can mix slots from different installed packs at the same time.

### Install a theme pack from a ZIP file

1. Download or build a `.irori-pack.zip` file without extracting it.
2. Open Settings, then Appearance, then Theme, and select Import file under Installed packs.
3. Review the preview and contrast summary, then confirm.
4. Use Try to preview the pack without replacing your saved setup. Irori lets you switch between the trial and your previous setup with zero disk writes, then either keep or discard the trial.

### Built-in reference themes

Irori ships six reference themes covering both Desktop and Big Screen:

| Theme | Focus | Source |
| --- | --- | --- |
| Irori Console | Movable and resizable spotlight tiles with matching game page | Theme Studio gallery (page 2) and [stage/console.json](../crates/packs/examples/stage/console.json) |
| Irori Cinema | Full-width hero banner beside a recent games column | Theme Studio gallery (page 2) and [stage/cinema.json](../crates/packs/examples/stage/cinema.json) |
| Irori Minimal | Compact light icon shelf with collapsible sidebar (`Ctrl+B`) | Theme Studio gallery (page 2) and [stage/minimal.json](../crates/packs/examples/stage/minimal.json) |
| Irori Arcade | Selection-driven cover carousel with animated backdrop | Theme Studio gallery (page 3) and [stage/arcade.json](../crates/packs/examples/stage/arcade.json) |
| Irori Dashboard | Playtime stats, 28-day session chart, and optional Pulso widget slot | Theme Studio gallery (page 3) and [stage/dashboard.json](../crates/packs/examples/stage/dashboard.json) |
| Aurora Unified | Unified Desktop and Big Screen TypeScript (`pack.ts`) v2 showcase across all five surfaces | [aurora-unified/pack.ts](../crates/packs/examples/aurora-unified/pack.ts) |

See [crates/packs/examples/stage/README.md](../crates/packs/examples/stage/README.md) for visual previews of the five Desktop stage editions and [crates/packs/examples/aurora-unified/README.md](../crates/packs/examples/aurora-unified/README.md) for the unified code showcase.

## 2. Customizing visually with Theme Studio

Open Theme Studio from Settings, then Appearance, then Customize (when built with the default `feature-studio` Cargo feature).

Inside Theme Studio you can:

- Pick seed colors (background, surface, foreground, accent, and optional highlight) with live WCAG 2.1 contrast checks.
- Switch between Desktop and Big Screen previews, inspect responsive widths, and arrange desktop library widgets and game page regions.
- Save local `.irori-draft` projects, test changes directly against your live library, or export a validated `.irori-pack.zip` ready to share.
- Load an existing pack that contains `composition.version: 2` code-authored scenes. Theme Studio displays a preservation banner and keeps all v2 scenes intact when you edit colors, typography, or metadata and save or export the pack.

For step-by-step visual walkthroughs, see [crates/packs/examples/studio-guide/README.md](../crates/packs/examples/studio-guide/README.md).

### Desktop Library toolbar

Open **Library toolbar** in Theme Studio. Drag a collection or button onto another control to reorder it, or drop it into one of the three rows. You can also select it and use the arrows. Adjust width and height separately in quarter-rem steps. **Auto** restores the selected control’s natural size. Search expands when you type.

Choose **Apply** to save the layout on this device. **Cancel** discards the edits. To restore the original toolbar, choose **Reset all** and then **Apply**. Account, emulation and home controls appear in the Library only when available. The layout stays local across themes and is excluded from exported packs.

### Soft Console

In **Widgets → Library**, choose **Soft Console** and switch to **My games**. Use **Advanced** for effects and playback. The back arrow beside the templates restores the layout from before you started trying them. In the desktop grid, **Filters** reveals collections and search, **Edit** moves and resizes tiles, and `Ctrl+B` brings the sidebar back.

To edit with an assistant, select a template, click **Copy template for AI**, and append your request. For example, ask for five columns, a banner three cells wide and a visible sidebar. Only the bundled template goes to the clipboard. Copy the returned JSON object without code fences, use **Paste**, preview and apply. The [editable panel](../crates/ui-dialogs/src/pane_designer/templates/soft-console.json) is the value of `scenes["desktop.library"].widgets` in the [installable pack](../crates/packs/examples/soft-console/manifest.json).

The host supplies game art, music and friends. The layout adapts to narrow windows. Music controls require a supported player and the avatar strip requires a connected account with available friend data. A personal Library layout takes precedence over the pack.

## 3. Authoring themes with JSON, JSONC, or TypeScript

Irori supports four authoring formats in a local project folder, checked in this priority order:

1. `pack.ts` (TypeScript with offline type definitions in `irori-pack.d.ts`, zero Node.js required)
2. `pack.mjs` (plain ES module JavaScript)
3. `manifest.jsonc` (JSON with `//` comments, trailing commas, and `$include` modular files)
4. `manifest.json` (single-file declarative JSON)

When you run `irori pack build`, Irori compiles `pack.ts`, `pack.mjs`, or `manifest.jsonc` offline into a single canonical `manifest.json` and strips all authoring source files (`.ts`, `.js`, `.jsonc`, `tsconfig.json`, `irori-pack.d.ts`) from the resulting `.irori-pack.zip`.

### Create a starter project

Create a standard JSON pack:

```sh
irori pack new my-theme --id community.my-theme --name "My Theme" --author "Your Name"
```

Create a TypeScript (`pack.ts`) pack with offline IDE autocomplete (`irori-pack.d.ts` and `tsconfig.json`):

```sh
irori pack new my-code-theme --code --id community.my-code-theme --name "My Code Theme" --author "Your Name"
```

Add `--draft` (and omit `--id`) if you only want a local preview folder that is not yet ready for sharing.

### Live hot reload with `--pack-dev`

Start Irori pointing at your authoring folder:

```sh
irori --pack-dev ./my-code-theme
```

Irori watches the folder recursively with OS file notifications (zero polling, 0% idle CPU). Saving edits to `pack.ts`, imported `.ts` modules, `manifest.jsonc`, included `.jsonc` scenes, or `manifest.json` recompiles and reloads the live window automatically. If an edit introduces a syntax, schema, or contrast error, Irori keeps the previous working state active and reports the error cleanly.

### Validate and build for distribution

```sh
irori pack check ./my-code-theme --hub
irori pack build ./my-code-theme --output ./my-code-theme.irori-pack.zip
irori pack check ./my-code-theme.irori-pack.zip
```

For single-file JSON manifests with low contrast, `irori pack check ./my-theme --fix` applies automatic WCAG contrast suggestions to `manifest.json`. Add `--json` to emit machine-readable diagnostics.

## 4. Freeform `composition.version: 2` layouts

Version 2 compositions work identically across Desktop and Big Screen on five surfaces:

| Surface ID | Target | Screen |
| --- | --- | --- |
| `desktop.library` | Desktop | Main game library |
| `desktop.game` | Desktop | Game detail page |
| `screen.home` | Big Screen | 10-foot home screen |
| `screen.library` | Big Screen | 10-foot full library grid |
| `screen.launch` | Big Screen | Game launch and session overlay |

### Building blocks

A v2 composition is a bounded tree (up to 256 nodes, depth 12, 8 stack layers) mapped directly onto GPUI and Taffy layout primitives:

- Containers: `row`, `column`, `grid` (supporting `fr`, `rem`, `percent`, `auto`, and `min_max` tracks), `stack` (Z-order layers with `anchor`, `inset`, `z_index`, `vignette`, `blur_rem`, `backdrop_blur_rem`, and `pointer_events: "passthrough"`), and `drawer`.
- Virtual collections: `virtual_grid`, `virtual_list`, `virtual_rail`, and `virtual_orbit` (`arc`, `wheel`, `coverflow`, or `ribbon` curves with unbounded library slicing and `follow_selection`).
- Native widgets: `artwork`, `logo`, `title`, `metadata`, `actions`, `progress`, `button`, `spacer`, `clock`, `search_trigger`, `all_games_trigger`, and `extension_slot`.

### Interactive local state (`scene.state`) and typed expressions

Declare up to 16 local boolean or enum state keys per scene in `composition.state` and bind buttons to native actions (`toggle_state`, `set_state`, `toggle_all_games`, `open_search`, `open_appearance`). Control node visibility with pre-compiled `when` expressions (such as `"state.show_meta && game.has_logo"` or `"state.browse_mode == 'orbit'"`) and adapt appearance with `variants` rules matching `focused`, `hovered`, `selected`, `running`, `installed`, `from_rem`, `below_rem`, `aspect_min`, and `input_mode` (`"pointer"` or `"gamepad"`).

### 2D gamepad navigation and drawers

Wheel, orbit, and hero-first themes do not have to keep a large static grid visible at all times. Attach a `drawer` spec and an `all_games_trigger` button (`toggle_all_games`) so users can open the full virtualized library on demand. Add `focus_neighbors` (`up`, `down`, `left`, `right`) referencing sibling node IDs to control D-pad and keyboard navigation explicitly.

### Embedding extension slots

Use `extension_slot` (`provider`, `slot`, optional `fallback_text`) to reserve space for an optional `irori-ext-host` extension without coupling the theme to executable code. When the extension is not installed or disabled, the slot collapses cleanly or renders `fallback_text`.

## 5. Safety, recovery, and troubleshooting

- Zero runtime JavaScript in themes: `pack.ts` and `pack.mjs` run only during `pack check`, `pack build`, or `--pack-dev` inside an isolated ephemeral `irori-ext-host` QuickJS compiler (`pack.compile`) with zero network, zero filesystem, zero host globals, a 32 MiB memory cap, and a 500 ms deadline.
- Protected escape hatches: Search (`Ctrl+K`), Settings, Theme rollback, and Big Screen Guide/Escape recovery remain reachable regardless of what a theme layout hides.
- Safe mode: Start Irori with `irori --safe-mode` to bypass all custom packs and extensions and return to the default appearance immediately.
- Missing `irori-ext-host` during TypeScript builds: Ensure `irori-ext-host` is built next to `irori` or set `IRORI_EXT_HOST_BIN=/path/to/irori-ext-host`.
- Contrast failures: Run `irori pack check <dir> --hub` to see exact measured vs required WCAG 2.1 contrast ratios and suggested replacement hex values.

For the full pack security model, archive limits, and extension host contract, see [docs/EXTENSIONS.md](EXTENSIONS.md) and [SECURITY.md](../SECURITY.md).
