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

#### Desktop layout support, manifest v2, revision 1

In Appearance, the layout switches appear only for settings supplied by the current desktop pack. Turn a switch off to use your own choice. Choosing a local value in the library or Appearance also disables the corresponding hint. Old profiles start with their previous values. Fresh profiles follow the theme. Changes apply live, including during a full preview. The switches control preferences across themes. Removing a theme restores the local values.

| Key under `desktop` | Accepted input | Fallback and precedence | Live surface | Regression test |
| --- | --- | --- | --- | --- |
| `sidebar.style` | String `compact`, `standard` or `wide` for 11.75, 13.75 or 16 rem | Default 13.75 rem. A narrow window or a collapsed rail takes priority. | Sidebar and title bar | `pack_layout_sidebar_live_width_respects_narrow_view_and_discard` |
| `card.density` | String `compact`, `comfortable` or `spacious` | Local density | Library grid, keyboard columns and previews | `pack_layout_grid_reflows_on_preview_and_restores_without_a_settings_write` |
| `card.radius` | Number, 0 to 24 px | Local corner style | Cover crop, shadow and previews | `pack_layout_switch_preserves_local_values_and_updates_live` |
| `card.hover_lift` | Number, 0 to 12 px | Default 3 px. Outline-only hover or reduced motion forces zero. | Cover and previews | `pack_layout_card_geometry_respects_local_choice_and_motion` |

Direct keys win over the older `layout.sidebar_style` and `layout.card_density` fields. Sidebar styles `comfortable` and `spacious` are aliases for standard and wide. Optional numbers outside the range are clamped with a warning. Unknown styles fall back to the local value. No palette is required.

For a feature your pack depends on, declare its full key at the root, for example `"requires_features": ["desktop.card.radius"]`. This revision recognizes the four keys above. Validation rejects unknown requirements and missing or unsupported values. A requirement never overrides accessibility or local settings. Keep optional enhancements out of this list so older clients can use the rest of the theme.

#### Media support, manifest v2, revision 2

The library can follow the active desktop pack while the source is game art. A custom local picture or disabling backgrounds takes priority. Turn off the Desktop background switch in Appearance to restore plain game art. The independent Big Screen switch controls automatic backgrounds there. The Big Screen editor and its custom picture, gradient or solid background take priority. Older profiles keep local media settings. Reduced transparency hides backdrop artwork.

| Key | Type and fallback | Live effect | Regression test |
| --- | --- | --- | --- |
| `desktop.wallpaper` | Background object. Falls back to a discovered wallpaper, then the library setting. | Grid, List and Focus. No seed required. The local strength caps opacity. | `pack_wallpaper_paints_seedless_and_clears_on_discard` |
| `bigpicture.background` | Background object. Defaults to the built-in theme. | Behind Big Screen content with the existing text veils. | `pack_wallpaper_tv_gradient_honors_local_switch` |
| `desktop.hero.backdrop` | String `game_art`, `blurred` or `none`. Accepts legacy `layout.hero_backdrop`. | Game page banner. Hiding the art leaves the heading, logo and controls visible. | `hero_logos_show_in_light_theme_with_scrim_and_honor_toggles` |
| `desktop.hero.dim`, `blur_px`, `fit` | Number 0 to 0.95, number 0 to 64 and fit string. Default no extra dim, original art and cover. | Banner dim reduces the local strength. Positive blur uses a cached still. Zero local strength always hides the art. | `hero_banner_style_curve_is_monotonic_and_lifts_light_theme` and `hero_media_honors_local_opt_out` |

A background object needs one of these `kind` values.

- `solid` takes an optional hex `color` and otherwise uses the theme background.
- `gradient` takes two to eight hex strings in `stops` and an integer `angle` from 0 to 360, default 180. Stops are evenly spaced. A small texture is prepared once per load.
- `image` takes a relative `path`, `fit` of `cover` (default), `contain` or `fill`, `opacity` from 0 to 1 (default 1), `dim` from 0 to 0.95 (default 0) and `blur_px` from 0 to 64 (default 16). Use PNG, JPEG, WebP or GIF. Only the first frame is used. Limit files to 16 MiB, each dimension to 8192 pixels and total pixels to 16,777,216. A missing or invalid referenced picture fails validation. If a file becomes unreadable later, Irori shows the theme color.
- `game_art` uses the focused game. Optional `dim` and `blur_px` use the same ranges as images. Omitted fields keep the current art settings. Desktop uses cached sharp, standard or soft art for zero, up to 16 or above 16 respectively. Big Screen uses its own blur presets and local opacity.

Example for a seedless desktop. Replace the desktop section of a new pack and keep the generated identity fields.

```json
{
  "desktop": {
    "wallpaper": { "kind": "gradient", "angle": 105, "stops": ["#442739", "#102033", "#093f36"] },
    "hero": { "fit": "contain", "dim": 0.25 }
  }
}
```

All six keys in the table are available for `requires_features`. Text contrast may lower the visible opacity. Switching away retires the texture. The current pack and either side of an active comparison retain their bounded preview data until replaced or discarded.

#### Desktop text and panels, manifest v2, revision 3

A pack can suggest an interface size and surface treatment without replacing the palette. Choose which to follow in Appearance. Existing profiles keep local values. An explicit size change by slider or keyboard stops following the pack size. System text scaling applies after desktop sizing. Big Screen keeps its own zoom. Increased contrast and system high contrast suppress the hints.

| Key under `desktop` | Type, range and fallback | Live consumer and precedence | Regression test |
| --- | --- | --- | --- |
| `geometry.typography_scale` | Number 0.8 to 1.4, default 1 | Multiplies the desktop base size within 12 to 24 px before zoom and system text scaling. Takes precedence over `layout.typography_scale`. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |
| `geometry.border_width` | Number 0.5 to 4 px, default 1 | Shared tonal cards, recessed panels, popovers and glass panels. Focus indicators keep their own width. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |
| `glass.opacity` | Number 0.3 to 1. Defaults to the component's usual opacity. | Floating panels and popovers raise opacity for readability. Disabling translucency forces a solid fill. | `pack_surface_preserves_contrast_and_reduced_transparency` |
| `glass.tint` | Hex color string, default no tint | Adds up to 18% color to floating surfaces. An unreadable tint is discarded. | `pack_surface_preserves_contrast_and_reduced_transparency` |
| `glass.blur_px` | Number 0 to 48, default same image as the page | Glass panels over game art reuse the cached sharp, standard or soft variant. Reduced transparency skips the effect. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |

These five keys are supported in `requires_features`. Optional numbers are clamped. The percentage displayed beside opacity is the requested value. The effective opacity depends on the active colors and accessibility settings.

#### Big Screen Home, manifest v2, revision 4

To try a different Home screen, add this block to a pack targeting `bigpicture`. Start a trial, move between games, then compare with the previous view. A saved layout takes priority. Opening and closing Appearance without picking a new layout keeps the inherited choice.

```json
{
  "bigpicture": {
    "layout_preset": "shelves",
    "carousel_density": "compact",
    "spotlight_height": "medium",
    "covers": { "shape": "square", "size": "medium", "corners": "rounded" },
    "focus": { "style": "both", "scale": 1.12, "border_width_px": 3 },
    "shelves": ["installed", "collections:*", "ext:*"]
  }
}
```

| Key under `bigpicture` | Type, range and fallback | Live consumer and precedence | Regression test |
| --- | --- | --- | --- |
| `layout_preset` | String `cinema`, `shelves`, `wall`, `compact`, `showcase`, `dock`, `crossbar` or `tiles` | Home uses Cinema for missing, retired (`carousel`, `spotlight`) or unknown names. A pinned layout wins. | `pack_home_geometry_reaches_draw_and_controller` |
| `carousel_density` | String `compact` (alias `dense`), `standard` (default) or `spacious` | Adjusts Home shelf and filmstrip sizing and layouts that use the Home cover size. Library columns stay independent. | `pack_home_legacy_geometry_controls_change_current_layouts` |
| `spotlight_height` | String `small`, `medium` (default) or `large` | Changes the Cinema hero and the Shelves title area. Short screens keep a compact Shelves heading. | `pack_home_legacy_geometry_controls_change_current_layouts` |
| `covers.shape`, `covers.size`, `covers.corners` | Strings. Shape defaults to `portrait`, also `auto`, `square` or `landscape`. Size defaults to `medium`, also `small` or `large`. Corners default to `rounded`, also `sharp` or `round`. | Local shape wins in Shelves, Wall, Tiles, Compact and Library. Cinema keeps wide stills. Dock and Showcase use square tiles. Layout and zoom cap the available space. | `pack_home_reserves_fixed_focus_space_and_reacts_to_local_overrides` and `pack_home_dock_preserves_rail_and_actions_at_large_zoom` |
| `covers.expand_focused_cover` | Boolean, default false | Shelves can open a focused portrait or square tile into available wide artwork. A local request to expand wins. | `pack_home_geometry_reaches_draw_and_controller` |
| `focus.style`, `focus.scale`, `focus.border_width_px` | String `ring` (default), `glow` or `both`. Scale 1 to 1.35, default native slot scale. Width 1 to 8 px, default 3. | Shared shelf and grid covers fit the same navigation bounds. Reduced motion suppresses lift and zoom. Specialized icon rows retain their own focus treatment. | `shelf_focus_stays_in_the_reserved_input_and_scroll_slot` |
| `shelves` | Ordered array of strings. Defaults to installed games, collections and extension shelves. | Native IDs, `smart:id`, `collection:name`, `ext:id`, `collections:*`, `ext:*`. Local shelf choices win. Empty or unavailable rows drop out. | `pack_home_geometry_reaches_draw_and_controller` |

Each leaf above can be required using its full key in `requires_features`. An optional unsupported choice reports a warning and falls back. A required invalid choice blocks activation. A legacy sizing key never restores a retired layout.

#### Fonts, manifest v2, revision 5

To ship a face, include the original licence and put the file in `fonts/`. These fields can also select a built-in family without adding any files.

```json
{
  "assets": { "fonts": ["fonts/Hearth.ttf"] },
  "desktop": { "font": "fonts/Hearth.ttf" },
  "bigpicture": { "font": "system" }
}
```

| Key | Type, limit and default | Live consumer and precedence | Regression test |
| --- | --- | --- | --- |
| `assets.fonts` | Array of relative files, empty by default. Up to two faces in total, at most 2 MiB per file. | Desktop and Big Screen load the first listed font, then look in the discovered files in stable order. A bad file fails validation. | `typeface_selection_is_stable_bounded_and_deduplicated` |
| `desktop.font` | String. A listed or discovered file, a family from the pack, or `irori`, `system`, `serif`, `mono`. | Overrides automatic selection on Desktop only. Selecting a local family turns off pack fonts. The font switch restores the theme without erasing the local choice. | `pack_typeface_follows_two_slots_without_leaking_into_local_choices` |
| `bigpicture.font` | Same options as Desktop. Omitting the field keeps automatic selection. | Big Screen resolves its own slot. With no face, it keeps the built-in or locally edited style. | `big_screen_resolves_temporary_assets_and_independent_sound` |

List `desktop.font` or `bigpicture.font` in `requires_features` to require an explicit, valid choice. An optional missing choice warns and falls back. Avoid private and installed family names. The platform must support the family as a primary UI font. Test a lowercase m, digits and the languages you ship. Older profiles preserve their local settings until the user opts in. System contrast takes precedence.

Desktop, Big Screen and previews share one 16 MiB registration budget. Identical files count once. GPUI keeps registered faces until exit. Removing a pack stops selecting its font immediately. Restart after keeping a pack only when different bytes reuse an already registered family or the session budget is full. A restart will not fix an invalid file, a conflict with a system face or an unsupported typeface. Test replacement with `missing_font_blocks_only_required_choices_and_invalid_files_always_fail` and the budget tests in `crates/packs/src/font_guard.rs`.

#### Theme controls, manifest v2, revision 6

In Appearance or Installed, open the information button on a theme and choose Customize. On Big Screen, open the Packs tab in the appearance editor and choose Customize for the active theme. The action appears only on themes that offer controls. Changes in this dialog are a draft. Saving choices for an inactive theme does not activate it.

| Action | Keyboard | Controller |
|---|---|---|
| Move between fields and pages | Up and Down, Page Up and Page Down | D-pad vertically, shoulders or triggers |
| Adjust the value, or choose a quick color | Left and Right | D-pad horizontally |
| Pick an exact color | Space on the color field, then edit the hex value | On a color, move between the six hex digits with the triggers. Adjust the highlighted digit with Left or Right. |
| Restore this field | Backspace or Delete | Alternate action shown in the footer |
| Save the draft | Enter on the focused row | Confirm |
| Leave without saving | Escape | Back |

Click a value to advance it, use the arrows to go either way and the circular arrow to restore the current default. Closing the color wheel returns to the draft.

Copy [Aurora](../crates/packs/examples/aurora/manifest.json) to a new directory, change the ID, then run `irori pack check --hub DIRECTORY`. Start with one field. Keep its ID stable when translating or renaming it.

```json
{
  "options": {
    "version": 1,
    "fields": [
      {
        "id": "pop",
        "label": { "en": "Lift", "pt_BR": "Elevação" },
        "target": "desktop.card.hover_lift",
        "control": { "type": "number", "min": 0, "max": 6, "step": 1, "default": 2 }
      }
    ]
  }
}
```

| Destination | Control and constraints |
|---|---|
| `seed.accent` | `color`, one `#RRGGBB` value. Supply a complete seed too. |
| `desktop.card.hover_lift`, `desktop.card.radius` | `number`, whole pixels in 0 to 6 or 0 to 24 respectively. Use a positive step that divides the range. |
| `desktop.card.density` | `select` with a subset of `compact`, `comfortable`, `spacious`. |
| `bigpicture.layout_preset` | `select` with two or more Home presets listed above. |
| `bigpicture.auto_accent` | `toggle`, true takes the accent from game art, false turns automatic accent off. |

Declare the matching surface in `targets`. Use each destination once. A selection has a `choices` list of unique `value` and `label` pairs. The default must be one of the values. Labels can be plain text or a translation map with an English fallback, up to 80 characters per translation. IDs and choice values use 1 to 48 ASCII letters, digits, hyphens or underscores. Use `requires_features` with `options` for a required feature. Include meaningful ordinary values for clients without controls.

Bump `options.version` when the meaning changes. It is a positive integer independent of the release number. Irori keeps only explicit choices per addon and configuration version in the user profile, outside the package. On upgrade it reads the closest earlier version and carries over fields with the same ID, control type, destination and still valid value. Reset a field to follow the author's default again. A downgrade never borrows from a future configuration. Up to 16 versions are retained. The resulting values enter normal theme resolution, including local overrides and reduced motion. See `all_destinations_apply_in_composition_without_mutating_the_original`.

#### Independent palettes and targets (v2)

| Field | Type and default | Live consumers and precedence | Coverage |
| --- | --- | --- | --- |
| `targets` | Array of `desktop`, `bigpicture`. An absent or empty list infers surfaces from the seed, blocks and media. | Limits visual slots during selection, preview, Keep and startup, including shared wallpaper and fonts. Icon, glyph and sound slots remain independent. v1 keeps its original behavior. | `v2_targets_limit_theme_and_shared_media_but_keep_independent_resources` |
| `bigpicture.seed` | Optional full seed with the same colors and mode as the root seed. | Big Screen uses this palette before the shared seed. It still applies its own overrides, user choices and contrast safeguards. Root accent controls only affect the shared seed. Slot swatches show the corresponding palette. | `independent_big_screen_palette_falls_back_to_shared_seed`, `independent_seed_reports_its_own_field_paths` |

Apply a TV-only theme over a shared theme and Desktop keeps the previous theme as its slot selection. Select Inherit on Desktop to follow the primary again. Explicit choices always win. To support older readers, include a shared root seed as fallback. Declare `bigpicture.seed` in `requires_features` if the separate palette is essential.

#### Sharing an appearance

In Desktop Appearance, open Packs and choose Share appearance. Enter a name, select the surfaces and optionally choose replacement files. Give each replacement its credits and license and confirm your right to share it. Click Review ZIP. Check the illustration and color adjustments. Click Test locally, then Save to a new file. Edit discards the generated archive. Cancel leaves your installed theme untouched. To use the file later, choose Import ZIP and confirm the package review.

The app uses `irori_packs::share::Draft` to describe a visual snapshot. Choose Desktop, Big Screen or both. Give it a public name of 1 to 60 characters. Letters, numbers, spaces and simple punctuation are accepted. A name determines a stable community ID, with a short digest for names without a Latin slug. Rename before distributing if the ID is already in use.

The review shows the public manifest, the minimum text and accent contrast across both surfaces, and each proposed color change. Text needs 4.5 to 1 and accents need 3 to 1 against both the background and panel. If there is no common readable choice, edit the base colors. Review does not change the installed theme.

By default the ZIP contains only `manifest.json` and `preview.png`. The illustration uses a fictional library at 1280 by 800. Layouts are illustrative. It never loads your titles, game art, account, activity, scripts, paths, local collections or credentials. Theme-specific media falls back to native assets. A recipient can use the standard local import without installing code.

Optional replacement files require explicit redistribution rights, credits and license for each resource. Credits are public in `asset_credits`, keyed by the destination below. Any required license notices remain the author's responsibility. Check font licensing and embedded naming information before attaching a font.

| Destination | Content |
| --- | --- |
| `wallpaper.png` | PNG, JPEG or WebP, 320 by 180 through 2560 by 1600, re-encoded as PNG without metadata |
| `fonts/display.ttf` | Valid non-reserved TrueType font up to 2 MiB |
| `icons/play.svg`, `glyphs/xbox/a.svg` | Plain guarded SVG, up to 64 KiB, for Desktop or Big Screen respectively |
| `sounds/move.wav` | Big Screen move cue, canonical PCM with no metadata chunks |

The test imports the reviewed ZIP into an empty temporary profile and checks both visual slots. It cannot activate a theme in the running profile. Save writes exactly those bytes to a new file. Choose another name if the destination exists.

#### Editable theme projects (draft version 1)

To make your first theme, open Appearance, Packs, Theme Studio.

1. Choose Aurora. Enter a new public name on Project and select both screens. Your installed theme stays active. Switching projects after an edit asks before discarding it.
2. Choose Desktop or Big Screen and change the accent. The palette button opens the wheel. The source appears below each setting. Use its circular arrow to restore the starting value.
3. With the editor focused, use Up and Down to choose a row, Left and Right to adjust, Page Up and Page Down to change groups, Space to edit and Backspace to reset. Use Ctrl+Z and Ctrl+Y or the Undo and Redo buttons. Text fields keep their own editing shortcuts.
4. Open Options to let people change individual settings. Sharing the visual design for copies is a separate opt-in. Compare the two 1280 by 800 illustrations on each screen. The samples use the portable palette and contrast corrections, with fictional titles. System colors, custom fonts, personal media, accessibility preferences and game-specific accents can change the final result.
5. Save draft if you want to continue later. To share, choose Review ZIP, check the included files and run Test locally. Save the ZIP. To install it on another profile, choose Install local in Addons and select the ZIP.
6. After a successful test you can also choose Prepare for review. Enter a public author name, license and release notes. The minimum Irori version is the current build. Review the file list, metadata and hashes. Save a separate review ZIP for a maintainer. This action never uploads files or signs a release.

A local `.irori-draft` stores the current portable values for both surfaces, option labels and explicitly attached resources. Keep it private. It can contain unfinished work or hidden media that you chose not to export. It contains no history, account identity or paths. Open without files to keep only the visual settings, or recheck redistribution rights before restoring licensed files. The reader accepts up to 12 MiB, validates each included resource again and rejects unknown versions. Saving always requires a new filename.

Start with the current appearance or the bundled Aurora example. The optional v2 boolean `allow_remix` defaults to false. If enabled, another creator can start a fresh visual design from the exported palette, type and layout. Copies omit the source's author, name, media, options, unknown fields and permission flag. Copying visual settings grants no license for the artwork.

Expose any of the six destinations listed under Author options. The initial values come from the reviewed design, including contrast adjustments. Use whole numbers up to 6 for exposed lift and 24 for radius. An automatic accent switch represents Off or Accent only. Changing the target removes incompatible options and attachments from the export. Settings remain in the draft for later use. This initial editor writes option schema version 1.

The editors keep at most 100 actions. Replacing heavy files can shorten undo history to limit retained resources to 24 MiB. A branch after Undo clears Redo. Neither the selected theme nor the saved settings are edited. A release review packet uses the same package, preview and public metadata validation as `irori pack submit`. It requires an explicit confirmation and is never sent automatically.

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

Create a `release.json` file next to your ZIP. The compatibility field uses a semantic version requirement for Irori. Each dependency uses a public ID and a version requirement, for example `community.covers@^1.0.0`. Dependencies are informational. An empty list is valid. Explain the purpose of every requested permission for an extension.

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
- Network mediation: extensions never open sockets directly. All outbound HTTP requests pass through a host RPC (`net.fetch`) routed through `crates/core/src/http.rs` in `irori-services`, enforcing exact scheme (`https` only) and host allowlist matching against `permissions.hosts`, obeying Irori's offline mode, and stripping ambient cookies/credentials.
- Consent UX: installing or upgrading an extension whose permissions expand presents a typed consent summary modeled directly on `crates/scripts/src/consent.rs`, listing every host and write/hook capability in plain language before the user approves with one click.
- Auditability: bundled or first-party curated extensions must align with the host transparency rules in [SECURITY.md](../SECURITY.md); third-party extensions display their exact declared host allowlist in the Extensions settings screen and can be revoked at any time.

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
| `artwork.search` | `hosts` | Wired in `crates/extensions/src/hooks/artwork.rs`, `crates/feature-import-dialogs/src/dialogs/steamgrid/search.rs`, and `crates/services/src/artwork_fill.rs` (empty-slot fallback); returns validated candidate cover, hero, or logo URLs |
| `feed.items` | `hosts` | Wired in `crates/extensions/src/hooks/feed.rs` and `crates/services-discover/src/news_feeds.rs` (capped at 50 items, public `https://` validation); contributes attributed items to News feeds |
| `collection.filter` | `library_read` | Wired in `crates/extensions/src/hooks/collection.rs` and `crates/feature-library/src/ext_collections.rs`; computes dynamic smart-collection membership strictly filtered against input game keys |
| `store.adapter` | `hosts` + `metadata_write` | Wired in `crates/store-extension`; implements a read/sync/launch bridge registered alongside native stores as a `DynStore` (`Runner::Extension`) |
| `launch.before` | `pre_launch_hook` | Wired in `crates/extensions/src/hooks/launch.rs` and `crates/services/src/games/ext_launch_hook.rs`; fail-open 1.5 s hard timeout, safe ASCII env additions (dangerous env blocklist), and optional user `Notice` |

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
