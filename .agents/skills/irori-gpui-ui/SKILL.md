---
name: irori-gpui-ui
description: GPUI layout, theming, responsive viewports, focus navigation, tactile UI copy, and 19-locale i18n rules for Irori views and components. Read before editing crates/ui-kit, crates/ui, crates/irori, or crates/feature-*.
---

# Irori GPUI UI and Localization

Read `crates/ui/src/{state,theme,i18n,models}.rs`, `crates/ui/src/theming/{style,surface}.rs`, `crates/ui/src/hooks/mod.rs`, and `crates/ui-kit/src/{style,surface,focus_zones,motion,tooltip}.rs`, and verify `gpui-kit = "0.8.0"` signatures in `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}` before calling any component, trait, or style method. Never invent `gpui-kit` APIs.

## Theming, Units, and Reusable Primitives

- Reuse `cx.theme().*` tokens, `UiColors::of(cx)` (`crates/ui/src/theme.rs`), and `crates/ui/src/theming/surface.rs` (`surface`, `glass_panel`, `hairline`, `elevation_shadow`) backed by `assets/themes/irori.json`.
- Prefer existing non-generic primitives in `crates/ui-kit/src/components/` (`action_button.rs`, `pill.rs`, `capsule_tabs.rs`, `modal_shell.rs`, `section_card.rs`, `status_card.rs`, `form_controls.rs`, `dialog_helpers.rs`, `page.rs`) and domain components in `crates/ui/src/components/` (`store_logo.rs`, `system_logo.rs`) over repeating layout boilerplate or introducing generic monomorphization bloat.
- Use `rem` (`1 rem = 18 px` desktop via `DESKTOP_INTERFACE_SCALE = 1.125` in `crates/ui/src/theme.rs`; `1 rem = 16 px * zoom` Big Screen). Forbid raw colors or `px(...)` except `1px` hairlines, `px(999.)` pills, and intrinsic artwork sizes.
- Size windows, dialogs, and overlays from `irori_ui::style::{visible_size,visible_bounds}` (`crates/ui/src/theming/style.rs`, subtracting `20 px` per-side Linux CSD shadow), never `window.viewport_size()`, and use `theme::modal_dim`.

## Responsive Targets (16:10, 16:9, 21:9, 32:9, Narrow)

- Steam Deck (`1280x800`, `16:10`, 100% to 200% scale): auto-enter Big Screen on `XDG_CURRENT_DESKTOP=gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`). Keep primary controls `>= 2.0 rem` tall and primary/body text `>= 0.8125 rem`. Scroll tall regions with `overflow_y_scrollbar()` (`~42.2 rem` desktop height after CSD; Big Screen compacts below `COMPACT_BELOW = 40.0` in `crates/ui-bigpicture/src/layout/mod.rs`). Clamp dialogs to `.min(vis.width - rem * 4.0)` and collapse rails below `sidebar::NARROW_WINDOW_REM` (`68.0 rem` in `crates/irori/src/sidebar.rs`).
- Standard `16:9` (`1920x1080` to `3840x2160`, default `1440x900` in `crates/settings-schema/src/settings/ui.rs`) and narrow windows (`960x600` floor, `800x540` min in `crates/irori/src/placement.rs`): avoid card-in-card cages and button walls, keep at most one `.primary()` CTA per region, enforce WCAG contrast (`style::legible`: `4.5:1` text, `3:1` icons), and leave 30% to 40% label room for translations.
- Ultrawide `21:9` (`2560x1080`, `3440x1440`) and `32:9` (`5120x1440`): expand grids, shelves, Master-Detail, and Bento layouts across `ULTRAWIDE_REM = 112.` / `SUPERWIDE_REM = 155.` (`crates/feature-game/src/page/mod.rs`) and `FOCUS_PAGE_MIN_REM = 50.0` (`crates/feature-library/src/layouts.rs`) with `ObjectFit`. Cap prose/forms at `48` to `52 rem` (`crates/ui-kit/src/components/page.rs`, `crates/feature-settings/src/view.rs`) and rich-media panels/dialogs at `64` to `68 rem` (`crates/ui-dialogs/src/rich_text/news_view.rs`).

## Focus, Motion, and HTML Mockups

- Register zones via `irori_ui::focus_zones::register_zone` (`ZoneSlot::{Sidebar,SubNav,Content}`, `PrevTab`/`NextTab` `LB`/`RB`, `grid_step` in `crates/ui-kit/src/focus_zones.rs`), mark custom clickables `.keyboard_focusable(cx)` with a stable `id`, call `cx.propagate()` at list/grid edges, and never bind `F24` (`crates/feature-bp-overlay/src/gamepad/pointer.rs`).
- Pair flex text with `.min_w_0()` + `.truncate()` and icons/badges with `.flex_shrink_0()`.
- Run zero idle animations and honor `irori_ui::style::reduce_motion(cx)`.
- Preview UI redesigns in interactive HTML (`/tmp/irori-mockup-<slug>.html` or OS temp dir) across dark/light and `16:10`/`16:9`/`21:9`/`32:9`/narrow before compiling Rust (never commit mockups or PNGs). Desktop uses `assets/themes/irori.json` (`Manrope` / `Noto Sans Mono`, `1 rem = 18 px`); `website/` uses `website/src/styles/global.css`.

## Minimal, Tactile UI Design

- Let hierarchy, icons, and live values carry meaning. Omit intros, decorative subtitles, helper walls, and repeated heading/subtitle/tooltip/badge copy. Keep buttons, tabs, and labels to 1 to 3 words (placeholders for format or search only).
- Cap non-obvious helper text to one short sentence, move technical detail into `(i)` tooltips or disclosures, limit empty states and banners to one line plus an optional CTA, and keep explicit consequence copy on destructive actions, script consent, and actionable errors.
- Default controls, chips, and tabs (`crates/ui-kit/src/components/capsule_tabs.rs`) to `rounded_full()` + `hairline()`, size segmented rails equally (`flex_1().w_0()`), prefer `Switch` for booleans, and wrap `Input::appearance(false)` in a `rounded_full()` hairline shell.
- Use translucent semantic fills over stark `bg(fg)` pills, tinted circular icon halos on category tabs, and hide `0` count badges.
- Prefer tactile controls over plain lists or grey accordions: GPUI wireframes (`crates/feature-library/src/view/look/previews.rs`), semantic icons (`crates/ui/src/formatters/play_status.rs`), official monochrome SVGs (`crates/ui/src/components/{store_logo,system_logo}.rs`, `assets/brand/`), single-row toolbars with collapsible search, and count-backed drill-downs (`crates/feature-library/src/filters_panel/drilldown.rs`).

## Where to start in the code

The following are reuse points in the desktop code. The examples below them
describe expected behavior for new work and reviews. Older screens may still
need changes to meet these checks. Verify the actual implementation first.

| Task | Existing building blocks | What to check |
| --- | --- | --- |
| Play, install or apply | `CapsuleBtn::primary`, `outline`, `ghost`, `danger` in `crates/ui-kit/src/components/action_button.rs` | Match emphasis to risk and frequency. Keep labels legible during loading. |
| Favorite, pin or open settings | `CapsuleBtn::icon_only` | Pass a translated action name for the tooltip and accessible label. Update Pin to Unpin when the state changes. |
| Switch views or choose a value | `CapsuleTabs` and `segmented_rail` in `crates/ui-kit/src/components/` | Distinguish navigation from a saved preference. Test the longest option. |
| Edit a setting | `SettingRow`, `DisclosureRow`, `switch_row`, `input_row`, `select_row` | Align related values. Keep the effective value visible when collapsed. |
| Open a popup | `popover_trigger_pill`, `sort_popover_row`, `popover_switch_row` in `crates/ui-kit/src/popovers.rs` | Check trigger, selection marker, focus return and edge placement. |
| Explain a shortcut | `plain`, `with_kbd`, `info_tip` in `crates/ui-kit/src/tooltip.rs` | Keep the key hint synchronized with the binding. |
| Edit in a dialog | `clamped_modal_width`, `ModalShell::scrollable`, `footer_actions` in `crates/ui-kit/src/components/modal_shell.rs` | Keep the focused field and exit actions reachable under zoom. |
| Group rows or explain missing data | `SectionCard`, `HeroStatusCard`, `EmptyState`, `inline_empty_state` | Show a useful next action without adding another nested panel. |

Trace a real task across boundaries. For example, inspect `game_menu_header`
in `crates/feature-library/src/view/menu_header.rs` alongside its sidebar entry.
Compare `crates/feature-import-dialogs/src/dialogs/sideload/artwork.rs` with
the saved library card. For store connection states start at
`crates/ui-dialogs/src/store_cards.rs` and `crates/feature-manage/src/stores.rs`.
Check `crates/feature-discover/src/news/my_games_toolbar.rs` for compact
toolbar behavior and `crates/feature-onboarding/src/onboarding/hub.rs` for
the checklist. Follow current module paths when moving a feature.

## Review the whole task

Before changing a screen, record its entry points, visible actions, secondary
menus, shortcuts, saved choices and exit paths. Run the same task before and
after with the same data, theme, language, window size and scale. Count clicks,
scrolls and focus moves to the goal. Explain any increase and show where a
relocated action lives. Preserve user edits, undo, deep links and keyboard paths.
A mockup illustrates intent. Verify the running application.

Use these patterns when they fit the task:

- **Stores**. Let people recognize a store, see its connection state and act in
  the same place. Distinguish unavailable, disconnected and still loading.
  Show credentials only during setup. Keep secrets out of logs and screenshots.
- **Artwork and media**. Keep the game and media type visible while searching.
  Mark the selection, preview the result and update the thumbnail and count on
  Apply. Cancel restores the previous choice. Avoid stacked search icons.
- **Getting started**. Keep unfinished steps visible. Let people reopen a
  completed step without resetting it. Continue later preserves progress.
  Reserve Done for completion. Never collapse a section during an active edit.
- **Settings**. Mirror global and per-game navigation where applicable. Show
  the effective value, its source and a scoped reset. Preserve explicit choices
  equal to defaults. Put specialized controls beside their prerequisite. Link
  to the missing setup from a disabled choice. Name the affected game or scope.
- **Library and Big Screen**. Preserve selection, filters, scroll and focused
  item across navigation. Respect controller prompts and input conventions.
  Use the same labels, status and actions across surfaces for the same object.

## Component decisions and acceptance checks

### Actions and feedback

- **Buttons**. Use a verb and the affected object when unclear. Reserve the
  filled accent for the main action in the current region. Use a quiet outline
  for alternatives and a ghost button for low-risk utilities. Put uncommon
  actions in an overflow menu. Keep frequent actions visible. Give icon-only
  actions a localized accessible name, focus hint and a hit area larger than
  the icon. Maintain consistent height, padding and alignment across a row.
- **State**. Check resting, hover, pressed, keyboard focus, selected, disabled,
  busy, success and error as applicable. Keep focus distinct from selection.
  Pair color with text, shape or a check mark. Explain disabled actions and
  provide a reachable remedy. Prevent duplicate submissions. Keep button width
  stable while waiting. Confirm success only after the operation succeeds.
- **Risk and recovery**. Separate destructive actions, name the target and
  consequence, and focus the safe action first. Prefer Undo when reversible.
  Require explicit consent for scripts, irreversible actions and large downloads.
  Do not ask twice. Never turn dismissal into consent.
- **Status**. Use inline feedback for field errors, a banner for a persistent
  problem and a short toast for transient success. Keep a remedy available
  after the toast expires. Loading, empty library, no results, offline, denied,
  failed and partial results need distinct messages and applicable next steps.
  Count the same unit in progress and totals. Use indeterminate progress when
  the total is unknown. Explain what pause, retry or cancel affects.

### Popups, menus and dialogs

- **Tooltips** explain an unfamiliar term on hover and focus. Keep essential
  instructions and risks visible. Avoid obscuring the next target. A tooltip
  must never be the only way to discover a required action.
- **Popover** for a small contextual choice, such as a palette beside the
  preview. Anchor to the trigger, flip or clamp at all four edges and recompute
  on resize or scale change. Keep one transient layer active per task. Avoid
  stacking a color picker over another picker. Dismiss safe popovers on outside
  click, Escape or controller Back and restore focus to the trigger.
- **Menus** list commands in task order. Group related actions with dividers,
  mark the current value, indicate submenus and align shortcuts. Support arrows,
  Enter and opening by keyboard. Back closes the deepest submenu first. Keep
  parent and child reachable across the pointer path. Scroll long menus while
  keeping focus visible. Reuse game actions across sidebar and library.
- **Context headers** share the menu width, padding and clipping boundary.
  Crop the banner inside the rounded frame. Reserve room for the cover, status
  and trailing controls. Give long game titles up to two lines with ellipsis
  and an accessible full name. Test missing artwork and a very long title.
- **Modal dialogs** are for a focused task or decision. Name the task, give
  initial focus to the first useful control, contain focus and block background
  input. Keep the footer reachable while the body scrolls. Use explicit Apply
  and Cancel for staged edits. Close, Back and Escape must preserve unsaved
  work or offer a way to discard it. Restore focus to the opener or its nearest
  surviving neighbor. Avoid a second modal when an inline step will do.

### Inputs and selection

- **Switches** apply a single immediate preference. **Checkboxes** select
  independent items or staged choices. For a small exclusive set, use a
  segmented selector with one selected state. Use a dropdown for longer sets.
  Show the current choice on the trigger. Keep label and target clickable.
- **Text and number fields** keep a persistent label, units and valid range.
  Allow intermediate input. Validate beside the field without clearing it.
  For inline edits, Enter commits valid input and Escape cancels. Apply on blur
  only when safe. A custom FPS field can replace its plus button in place.
  Sliders need an exact value, keyboard steps and a scoped reset.
- **Tabs, chips and filters**. Tabs switch peer views. Chips toggle filters.
  Show active filters, a scoped clear action and counts with a clear unit.
  Avoid duplicate sort rows, search boxes for tiny sets and empty tabs. Keep
  essential choices visible on narrow windows. Preserve selection on return.
- **Color, media and drag controls**. A preview must respond to the setting it
  represents. Distinguish sample data from live data. Expose editable targets
  on hover and focus. Clicking a value edits that value, not an adjacent label.
  Supply keyboard alternatives for dragging, visible drop targets and reset.
  Preserve separate orders when switching between grouped and individual modes.

### Composition and performance

- Use a list for scanning comparable values, a grid for visual recognition,
  a split view for browsing with a persistent preview and a form for edits.
  Cards group related actions. A collapsed section shows its effective state.
  Maintain a clear title, primary action and reading order when columns stack.
- Clip thumbnails, gradients and overlays to the same radius. Provide a
  fallback for missing media. Preserve aspect ratio and reserve space during
  loading. Stop playback when hidden. Bound image caches, virtualize long
  collections and keep file, network and decoding work off the UI thread.
- Test empty, one-item and large libraries, long localized values, light and
  dark themes, high scale, reduced motion and a disconnected controller.
  Traverse the entire task using keyboard alone and controller where supported.
  Check clipping, contrast, focus visibility and recovery at each breakpoint.

## Evidence for review

Use the UI section of the pull request template. Compare the same task at the
same scale. Include the entry point for a new screen and the destination for a
removed one. Show transient states in a short recording where useful. Describe
untested hardware and platforms. Reviewers verify the content of the captures,
the quality of the copy and preservation of behavior. Automation checks the
presence of evidence and completed declarations only.

## Localization Across All 19 Languages

- Forbid hardcoded user-facing strings in Rust. Pass static key literals directly inside `irori_ui::i18n::{t,t_args}` (`t("game.uninstall.title")`, and `if count == 1 { t_args("..._one", ...) } else { t_args("..._other", ...) }`), never `format!` keys or `let key = ...` bindings (`crates/feature-manage/src/i18n.rs` scans `t("...")`/`t_args("...", ...)` calls directly).
- Use complete localized templates (no fragment concatenation), `snake_case` `{placeholder}` tokens, and unaltered brand/tool names (`Steam`, `GOG`, `Proton`, `Wine`, `DXVK`).
- Route backend notices in `crates/services` via `irori_core::Notice` `.keys("shell.notice....", ...)` (`crates/core/src/events.rs`), translated across all 19 `crates/irori/locales/*.json` files.
- Refresh retained widget labels (`Input`, `Select`) via `irori_ui::i18n::LanguageStamp` on live switches.
- Every PR adding, editing, renaming, or removing a UI key must update all 19 `<lang>.json` files in that crate's `locales/` directory with exact `{placeholder}` parity and delete unused keys (`resolve_locale` in `crates/ui/src/i18n.rs` falls back to `en.json` only for legacy untranslated keys). See `docs/FEATURE_MAP.md` for the auto-discovered shared core and co-located feature catalog directories.
- Verify with `python3 .github/scripts/pr_rules.py --check-i18n` and `xvfb-run -a cargo test --locked -p irori-ui -p irori -p irori-library -p irori-game -p irori-manage -p irori-settings -p irori-bigpicture --profile ci` (omit `xvfb-run -a` outside headless Linux).
