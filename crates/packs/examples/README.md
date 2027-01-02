# Pack visuals

[First desktop theme](studio-guide/README.md) · [Five themes and downloads](stage/README.md) · [Design guide](studio-guide/design.md) · [Code guide](studio-guide/code.md) · [Troubleshooting](studio-guide/help.md)

[Personalize, create a draft or recover defaults](THEME_STUDIO.md) · [Build Horizonte and Ícones from source](DESKTOP_IMAGES.md)


> Theme Studio in 1.7.1 edits and exports desktop designs only. Big Screen,
> Quick Access and overlay examples below describe the shared pack format.
> The desktop editor does not offer these targets. The native Big Screen
> interface retains its existing 1.7.1 behavior.

Use these tables when writing a v2 pack. For the installation flow, trial recovery, user controls and the extension security model, see [Extensions and declarative packs](../../../docs/EXTENSIONS.md).

## Editing without a connection

Run `irori pack new aurora --id community.aurora` in a new workspace. Open
`aurora/manifest.json` in an editor with JSON Schema support. The relative
`$schema` points to [pack-v2.schema.json](../src/pack-v2.schema.json) next to
the manifest. Try completing `desktop.card.density` or changing the radius to
25. The editor can show the three density choices and the 24 px upper limit.

Keep both files together when sharing the source or unpacking the ZIP. The
schema is inert editor metadata. Irori never runs it or downloads a schema to
validate a theme. Existing drafts and canonical URL references still work.
To update a project, compare with a newly generated folder before copying
the schema. The generator refuses to replace either file.

Use `irori pack check aurora` to check actual files, colors and compatibility.
Use `irori pack check aurora --hub` before sharing. Optional future fields can
survive edits. Use `requires_features` to declare indispensable behavior.
Local contrast preferences, supported feature names, licensed resources,
duplicate regions and linked option values still need the native checks.

## Desktop layout support, manifest v2, revision 1

In Appearance, the layout switches appear only for settings supplied by the current desktop pack. Turn a switch off to use your own choice. Choosing a local value in the library or Appearance also disables the corresponding hint. Old profiles start with their previous values. Fresh profiles follow the theme. Changes apply live, including during a full preview. The switches control preferences across themes. Removing a theme restores the local values.

| Key under `desktop` | Accepted input | Fallback and precedence | Live surface | Regression test |
| --- | --- | --- | --- | --- |
| `sidebar.style` | String `compact`, `standard` or `wide` for 11.75, 13.75 or 16 rem | Default 13.75 rem. A narrow window or a collapsed rail takes priority. | Sidebar and title bar | `pack_layout_sidebar_live_width_respects_narrow_view_and_discard` |
| `card.density` | String `compact`, `comfortable` or `spacious` | Local density | Library grid, keyboard columns and previews | `pack_layout_grid_reflows_on_preview_and_restores_without_a_settings_write` |
| `card.radius` | Number, 0 to 24 px | Local corner style | Cover crop, shadow and previews | `pack_layout_switch_preserves_local_values_and_updates_live` |
| `card.hover_lift` | Number, 0 to 12 px | Default 3 px. Outline-only hover or reduced motion forces zero. | Cover and previews | `pack_layout_card_geometry_respects_local_choice_and_motion` |

Direct keys win over the older `layout.sidebar_style` and `layout.card_density` fields. Sidebar styles `comfortable` and `spacious` are aliases for standard and wide. Optional numbers outside the range are clamped with a warning. Unknown styles fall back to the local value. No palette is required.

For a feature your pack depends on, declare its full key at the root, for example `"requires_features": ["desktop.card.radius"]`. This revision recognizes the four keys above. Validation rejects unknown requirements and missing or unsupported values. A requirement never overrides accessibility or local settings. Keep optional enhancements out of this list so older clients can use the rest of the theme.

## Media support, manifest v2, revision 2

The library can follow the active desktop pack while the source is game art. A custom local picture or disabling backgrounds takes priority. Turn off the Desktop background switch in Appearance to restore plain game art. The independent Big Screen switch controls automatic backgrounds there. The Big Screen editor and its custom picture, gradient or solid background take priority. Older profiles keep local media settings. Reduced transparency hides backdrop artwork.

| Key | Type and fallback | Live effect | Regression test |
| --- | --- | --- | --- |
| `desktop.wallpaper` | Background object. Falls back to a discovered wallpaper, then the library setting. | Grid, List and Focus. No seed required. The local strength caps opacity. | `pack_wallpaper_paints_seedless_and_clears_on_discard` |
| `bigpicture.background` | Background object. Defaults to the built-in theme. | Behind Big Screen content with the existing text veils. | `pack_wallpaper_tv_gradient_honors_local_switch` |
| `desktop.hero.backdrop` | String `game_art`, `blurred` or `none`. Accepts legacy `layout.hero_backdrop`. | Game page banner. Hiding the art leaves the heading, logo and controls visible. | `hero_logos_show_in_light_theme_with_scrim_and_honor_toggles` |
| `desktop.hero.dim`, `blur_px`, `fit` | Number 0 to 0.95, number 0 to 64 and fit string. Default no extra dim, original art and cover. | Banner dim reduces the local strength. Positive blur uses a cached still. Zero local strength always hides the art. | `hero_banner_style_curve_is_monotonic_and_lifts_light_theme` and `hero_media_honors_local_opt_out` |

### Game accents on Desktop

Set `"controls": {"accent_from_game_art": true}` in a v2 manifest and open a game with a backdrop in a local trial. Check the Play or Install button and its menu arrow against a second game. The sticky action uses the same colors. The rest of the window keeps its palette. Set the boolean back to `false` (the default) to restore the regular button.

- A `desktop.controls` block replaces the shared controls. Use `accent_saturation_cap` from 0 (grey) to 1 (full saturation, default) and `contrast_boost` from 0 (default) to 1 (strongest).
- The button uses the first available artwork URL in this order. Use the hero, wide cover, cover. While the image loads, or if it is unavailable, the theme button stays visible.
- An explicit primary button color in the pack, a local accent, a local primary color, safe mode or increased system contrast keeps the regular button. Big Screen has its own `bigpicture.auto_accent` setting.
- Regression coverage lives in `game_accent_is_local_and_yields_to_the_active_surface_and_the_user`, `game_accent_stays_legible_after_quantization` and `pack_surface_preserves_contrast_and_reduced_transparency`.

### Background kinds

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

## Desktop text and panels, manifest v2, revision 3

A pack can suggest an interface size and surface treatment without replacing the palette. Choose which to follow in Appearance. Existing profiles keep local values. An explicit size change by slider or keyboard stops following the pack size. System text scaling applies after desktop sizing. Big Screen keeps its own zoom. Increased contrast and system high contrast suppress the hints.

| Key under `desktop` | Type, range and fallback | Live consumer and precedence | Regression test |
| --- | --- | --- | --- |
| `geometry.typography_scale` | Number 0.8 to 1.4, default 1 | Multiplies the desktop base size within 12 to 24 px before zoom and system text scaling. Takes precedence over `layout.typography_scale`. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |
| `geometry.border_width` | Number 0.5 to 4 px, default 1 | Shared tonal cards, recessed panels, popovers and glass panels. Focus indicators keep their own width. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |
| `glass.opacity` | Number 0.3 to 1. Defaults to the component's usual opacity. | Floating panels and popovers raise opacity for readability. Disabling translucency forces a solid fill. | `pack_surface_preserves_contrast_and_reduced_transparency` |
| `glass.tint` | Hex color string, default no tint | Adds up to 18% color to floating surfaces. An unreadable tint is discarded. | `pack_surface_preserves_contrast_and_reduced_transparency` |
| `glass.blur_px` | Number 0 to 48, default same image as the page | Glass panels over game art reuse the cached sharp, standard or soft variant. Reduced transparency skips the effect. | `pack_surface_scales_desktop_without_changing_tv_or_user_zoom` |
| `surfaces.panel` | Hex RGB or RGBA, defaults to the native secondary surface | Raised panels and grouped rows. An explicit `colors["panel.background"]` wins. Transparent fills are composited over the theme. Unreadable combinations keep the native background. | `desktop_surfaces_are_independent_and_scoped` |
| `card.border` | Hex RGB or RGBA, defaults to the quiet outline | Resting library tiles and their preview. Selection and focus keep their stronger outlines. Older palettes also map this shortcut to `window.border`. | `desktop_surfaces_are_independent_and_scoped` |

These seven keys are supported in `requires_features`. Optional numbers are clamped. The percentage displayed beside opacity is the requested value. The effective opacity depends on the active colors and accessibility settings.

To compare the two colors without a seed, use `"desktop":{"surfaces":{"panel":"#384577"},"card":{"border":"#ff9955"}}`. Follow the pack surfaces in Appearance. Inspect a grouped panel and an unselected cover, then move focus to the cover. Turning off pack surfaces restores the native fills and edges. Higher system contrast and Big Screen use their own treatment. The `desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors` test also covers buttons, borders, sidebar colors and corner radii.

## Big Screen Home, manifest v2, revision 4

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
| `osk_key` | Hex color. Character keys use the native tint when omitted. | Big Screen on-screen keyboard. Key faces are opaque. Artwork tint can adjust the color. Label contrast and the active focus outline are protected. High contrast restores native key styling. | `pack_key_color_reaches_character_keys_but_not_focus_or_actions` |
| `glass_opacity` | Number from 0 to 1. Each panel keeps its native opacity when omitted. | Keyboard deck, options, news reader and power menu. Opacity increases if artwork would obscure text. Reduced transparency or high contrast forces an opaque panel. | `pack_glass_reaches_sheet_and_keyboard_safely` |

Each leaf above can be required using its full key in `requires_features`. An optional unsupported choice reports a warning and falls back. A required invalid choice blocks activation. A legacy sizing key never restores a retired layout.

Try `"bigpicture":{"osk_key":"#054452","glass_opacity":1}` in a v2 theme.
Open Library search with a controller and move across the keyboard. Back
returns to the library. Remove the two fields to restore the original fills.
These keys apply to the Big Screen app. The in-game overlay has separate settings.

### Focus color, manifest v2, revision 7

Use `seed.highlight` for a shared color or supply a full independent
`bigpicture.seed` with its own `highlight`. Both fields accept a `#RRGGBB`
string and can be named in `requires_features`. For example, add
`"highlight":"#5AEED5"` beside a warm `"accent":"#FA9B58"` in a dark seed.
Move between Home covers. The focus outline and glow change immediately
while the button stays warm. Contrast protection may adjust the ring on
tinted panels. A personal accent takes priority until you reset it.

The independent seed replaces the entire shared palette on Big Screen.
Without a highlight, focus follows the active accent, including game art.
Sharing omits a redundant highlight when both colors match so they stay
linked. See `shared_and_independent_highlights_reach_focus_without_changing_buttons`,
`sharing_a_screen_keeps_distinct_button_and_focus_colors` and
`inherited_focus_still_follows_game_art_after_sharing`.

## Fonts, manifest v2, revision 5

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

## Game page regions, experimental version 1

Install [Cinema](cinema/manifest.json) or [Compact](compact/manifest.json) in a test profile and select it for Desktop. In Appearance, open Packs and enable Game page (Experimental). Open the same game in both themes. Disable the switch to restore the native page immediately. The switch starts off in new and upgraded profiles.

Cinema centers the logo or title and actions above the media. The background is optional. Without artwork, the cover and default heading remain. Compact puts a narrower cover and actions beside the information on a wide screen. The columns stack on narrower screens. Neither changes the library drawer or embedded Focus mode.

The optional v2 object `desktop.game_page` accepts the following fields.

| Key | Accepted values | Effect |
| --- | --- | --- |
| `version` | `1` | Only this region format is versioned |
| `header` | `cinema`, `compact` | Banner above or host controls at the side |
| `banner` | Boolean | Request banner art, subject to the user's hero and transparency settings |
| `align` | `start`, `center`, `end` | Align the heading and action group |
| `inspector_percent` | Integer from 25 to 40 | Side track share, constrained to 18 through 32 rem |
| `stack_below_rem` | Integer from 62 to 95 | Use one column below this width or when less than 38 rem remains for content |
| `regions` | Four objects in display order | Each contains `block` and an optional `hidden` boolean |

Include exactly one each of `information`, `media`, `achievements` and `extensions`. Information is required. Hiding an optional summary leaves other tabs intact. Extension content comes from the same validated `game_page_section` contributions as Compatibility. Missing content collapses. If the focused contribution disappears, focus moves to the game page. Title, primary actions, status, navigation and installation controls stay native.

Unknown fields, duplicate blocks, unsupported versions and invalid sizes produce a diagnostic and the native layout. Declaring `desktop.game_page` in `requires_features` instead requires a valid implementation at install time. Omit the requirement for a portable theme with a native fallback. Neither example contains code, private data or a new extension permission.

## Big Screen Home regions, experimental version 1

Assign either example to Big Screen. Enable Home shelves (Experimental) under Appearance, Packs. Open Big Screen and compare the first populated shelf. Cinema starts with Continue playing. Compact starts with Installed. Empty groups disappear. Turn off the switch to restore the ordinary pack and personal shelf preferences. This switch is independent of Game page.

The optional `bigpicture.home` object contains `version` 1, `hero`, `density` and `rows`. The two size values accept `small`, `standard` or `large`. They feed the native sizing rules for the selected layout. See the Home preset table above for the layouts that use each rule. An explicit layout keeps its own sizing. A personal shelf list always wins over theme rows.

Include four rows with a unique `shelf` value each, ordered as desired. The values are `installed`, `continue_playing`, `collections` and `extensions`. The last two expand to user collections and cached extension shelves respectively. These are anonymous groups. A theme does not need local names or installed extension IDs. An optional `hidden` boolean can hide any group except Installed. Unavailable groups do not leave blank space. Irori retains the focused game when possible and bounds the selection after a change.

An invalid group, version or dimension restores normal shelf and size resolution. Declare `bigpicture.home` in `requires_features` only if a compatible reader is essential. The feature is opt-in even then. Safe mode and extension suppression still apply.

## Arrange a page in Theme Studio

[Try a look locally or combine installed resources](THEME_STUDIO.md#try-a-look-on-your-profile).

[Edit a scene, export four projects and check compatibility](SCENES.md). Compare [native limits by screen](SCENES.md#destinations-and-native-limits) before using a [scene field](SCENES.md#field-contract).

For the older region format, open Theme Studio, Create, Classic regions and choose Game page or Home shelves. Pick Cinema, Compact or Showcase to start. Drag a row onto its destination or use the up and down buttons. The number shows its new position. Hide an optional block to collapse it. Information and Installed stay available. Default removes the layout request so a reader can use its native view.

Choose Layout preview or press I with the layout editor focused. Try a width of 960, 1280 or 1920 pixels. The diagram uses the current root size and the same column breakpoints as the game page. Click a block to select its row. Switching preview widths leaves the draft and its undo history untouched.

On the game page, try switching the header, banner and alignment. Set the side column between 25% and 40% and the stacking threshold between 62 and 95 rem. For example, a threshold of 82 rem stacks at 1280 and shows columns at 1920. On Home shelves, adjust hero height and density. The diagram approximates the tiles with placeholders. Real artwork, display scaling, zoom and the available library affect the native view.

With the keyboard, use Up and Down to select a row, Left and Right to move it and Enter to toggle visibility. On a controller, switch tabs with the bumpers and surfaces with the triggers. Use the D-pad the same way as the arrows, A to toggle and X to reset. You can undo, redo and save either layout in the draft.

Compare shows an illustration with fictional games. Review the ZIP, test it locally and try the corresponding experimental switch in Appearance, Packs to see the native result. A recipient must choose to enable that switch too. The archive never changes another person's preferences.

## Quick Access overlay, experimental version 1

Select Cinema or Compact as the Desktop theme. In Appearance, Packs, enable Overlay and open Quick Access while playing. Move from Resume to Achievements. Compare the rounded orange focus in Cinema with the square blue focus in Compact. Turn on Overlay transitions separately and move down once. Holding a direction skips repeated effects. Turn off either switch to restore its native behavior. Both switches start off, including after upgrades. A theme cannot opt you in.

| Optional Desktop object | Version 1 fields | Native behavior |
| --- | --- | --- |
| `overlay` | `version` 1, `accent` as opaque #RRGGBB, `radius_rem` from 0 to 0.9, `typography_scale` from 1 to 1.2 | Irori adjusts contrast. Only ordinary row labels change size. The touch target, viewport and keyboard keep their geometry. |
| `transitions` | `version` 1 and optional `open`, `close`, `focus`, `content` | Use `fade` for selection fill, `tint` for a focus ring or `none` (default). These are one-shot effects up to 100 ms. |

Open and close describe entering a pane and returning from it. Content covers changing tabs. Focus follows the current row. Input interrupts the effect. Closing the overlay returns to the game immediately. The host keeps Resume, Stop, display confirmations, alerts and destructive controls. No theme can change a command, run a timer or add script. Reduced motion disables transitions. System high contrast or safe mode restores the native drawer. Bad values restore the affected object independently. Require `desktop.overlay` or `desktop.transitions` only if a reader without that object should reject the pack.

Current appearance exports include followed visual requests. The settings that allow them stay local. Drafts from before these features still work.

## Theme controls, manifest v2, revision 6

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

Copy [Aurora](./aurora/manifest.json) to a new directory, change the ID, then run `irori pack check --hub DIRECTORY`. Start with one field. Keep its ID stable when translating or renaming it.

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

## External colors from v1 packs, compatibility revision 8

A v1 pack can keep its Desktop and Big Screen colors in separate JSON files.
Use these two paths in a v1 manifest alongside its ID, name, targets and version.

```json
{
  "desktop": { "palette": "desktop/palette.json" },
  "bigpicture": { "theme": "bigpicture/theme.json" }
}
```

Try this in `desktop/palette.json`.

```json
{ "background": "#121216", "foreground": "#F2F2F7", "accent": "#5DA9FF" }
```

Try this in `bigpicture/theme.json`.

```json
{ "colors": { "surface": "#200F16", "text": "#FFF0EF", "accent": "#FF9966", "highlight": "#51EECC" } }
```

Each path is a string relative to the pack. The JSON file must stay inside
the pack, contain at most 256 KiB and use regular files and directories.
Either surface accepts the flat object or a `colors` object. A missing
background takes the surface color and vice versa. Supply `foreground` or
its older spelling `text`. The accent defaults to that text color. Without
either a base or readable text, the checker reports an incomplete palette
and Irori keeps its fallback. Prefer opaque `#RRGGBB` values.

The selected surface uses its own file. An inline `seed` or independent
`bigpicture.seed` takes precedence. The file keeps its light or dark scheme.
The app samples these colors in the installed list and applies them to the
corresponding view in development, full preview and after restart. Reload
after a manual change. Unchanged installed palettes are cached until the next
inventory revision. Opening the pack never converts it in place.

Run `irori pack check .` before sharing. Only run `irori pack check . --fix`
on an editable copy after reviewing the suggested changes. A path such as
`bigpicture/theme.json:colors.text` refers to the text field inside that file.
For new themes, put the same colors in a v2 seed.

Regression coverage lives in `crates/packs/src/composition/legacy_tests.rs`.

## Installed artwork, manifest v2, revision 9

Add a still image of a fictional library. Choose a file that you can share
and remove any personal data and metadata before packaging. For example,
include `shots/home.png` in the pack and add this object to your manifest.

```json
{ "assets": { "preview": "shots/home.png" } }
```

Use a local PNG, JPEG or WebP up to 4 MiB, with at most 4,096 pixels per
side and 4,194,304 pixels in total. The relative string takes priority over
the automatic names `preview.webp`, `preview.png` and `preview.jpg`, in
that order. An invalid declaration fails `irori pack check .`. Correct
the path or remove the declaration to use automatic discovery. A broken
automatic image produces a warning and leaves the palette available.

Open the installed item to see the picture above the details. After a
manual edit, reload the pack and reopen its details. Safe mode keeps the
color sample. Opening details never activates the pack. The UI decodes a
single frame on a worker and scales it to fit 768 × 432 pixels. That
conversion happens for display only. The original stays in the archive.

Run the `preview::tests` cases in `irori-packs` and
`installed_thumbnail_appears_only_for_the_reviewed_revision` in
`irori-ui-studio` to check the archive and the mounted sheet.

## Six offline projects and local review

Start with a **new** output directory and an isolated profile. Run the example from the repository root.

```sh
out=$(mktemp -d)
IRORI_HOME="$out/profile" cargo run --locked -p irori-packs --example scene_projects -- "$out/projects" --measure
```

All six start from Aurora. Cinema uses a stage with an image behind its foreground. Compacto uses a sidebar. Vitrine pairs a header with a responsive grid. Orion starts with essential roles and adds a reusable caption and a held keyframe. Farol puts full-width actions first, enlarges text and uses an opaque, high-contrast yellow and black palette. Bolso prioritizes launch and achievements alongside a small cover, collapses its content row below 86 rem and puts recently played games first. The last two omit theme animation. Device accessibility preferences remain authoritative.

The command emits editable drafts, installable visual archives, logical-layout tables and a separate review directory. The review exercise refuses a placeholder license and an unconfirmed save before writing the corrected local packet. Each packet includes a review, the exact archive and a preview. The packet is for review only. Import the **.irori-pack.zip** in the projects folder to try a theme. The rehearsal needs no network, account, production keys or submission.

A second process compares installed geometry, tab order, captions and visibility at ten size and type combinations, with and without media. This includes 2520 × 1080 and 2560 × 720 target widths. See [the gallery guide](gallery/README.md) for the separate screenshot and distribution step.

### Rehearse an update and rollback

The same `--measure` run creates a separate `update/` folder. Open its Compacto draft next to the original. Check the warmer accent and the larger inset on the game screen. Compare the matching rows in `before.tsv` and `after.tsv` for a profile with the cover pinned to the right. Use a separate empty profile for each ZIP. The installer protects an existing copy from replacement.

The offline test publisher creates short-lived signing keys in memory and uses a synthetic clock. It checks the saved preferences with the normal signed preview and Keep path in isolated directories. The run rejects an incomplete download, missing dependency, incompatible host, expired catalog, withdrawn version and stale catalog. It removes only the new test installation’s manifest to force a failed restart. Recovery requires the previous archive to pass verification again under a newer catalog sequence, with the failed release still revoked. A fresh process must reproduce the original layout. This demonstration does not enable automatic updates or establish trust in an official catalog.


### Try a single resource

The example builder also writes five small archives to `resources/`. They pass the same local preview, installation and capability checks as a complete package. Edit the corresponding folder below to make another one. None carries a program, account, custom font binary or external download.

| Source | What to look for |
| --- | --- |
| [Argila](resources/palette/manifest.json) | Warm peach accent on a dark neutral seed |
| [Orbita](resources/icons/manifest.json) | Original round play, pause and stop marks in the [icons directory](resources/icons/icons) |
| [Caderno](resources/font/manifest.json) | Built-in serif on Desktop and system type on Big Screen |
| [Lago](resources/wallpaper/manifest.json) | Three-color desktop gradient when the background follows the pack, with positive strength and transparency enabled |
| [Brisa](resources/motion/manifest.json) | A 180 ms fade on the game page with theme motion enabled and reduced motion off |

Choose the built-in resource to undo a selection. Effects still respect the local safety and accessibility controls.
