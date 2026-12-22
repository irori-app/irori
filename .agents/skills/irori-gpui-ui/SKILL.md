---
name: irori-gpui-ui
description: GPUI layout, theming, responsive viewports, focus navigation, tactile UI copy, and 19-locale i18n rules for Irori views and components. Read before editing crates/ui-kit, crates/ui, crates/irori, or crates/feature-*.
---

# Irori GPUI UI and Localization

Read `crates/ui/src/{state,style,surface,theme,i18n,models}.rs`, `crates/ui/src/hooks/mod.rs`, and `crates/ui-kit/src/{style,surface,focus_zones,motion,tooltip}.rs`, and verify `gpui-kit = "0.8.0"` signatures in `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}` before calling any component, trait, or style method. Never invent `gpui-kit` APIs.

## Theming, Units, and Reusable Primitives

- Reuse `cx.theme().*` tokens, `UiColors::of(cx)` (`crates/ui/src/theme.rs`), and `crates/ui/src/surface.rs` (`surface`, `glass_panel`, `hairline`, `elevation_shadow`) backed by `assets/themes/irori.json`.
- Prefer existing non-generic primitives in `crates/ui-kit/src/components/` (`action_button.rs`, `pill.rs`, `capsule_tabs.rs`, `modal_shell.rs`, `section_card.rs`, `status_card.rs`, `form_controls.rs`, `dialog_helpers.rs`, `page.rs`) and domain components in `crates/ui/src/components/` (`store_logo.rs`, `system_logo.rs`) over repeating layout boilerplate or introducing generic monomorphization bloat.
- Use `rem` (`1 rem = 18 px` desktop via `DESKTOP_INTERFACE_SCALE = 1.125` in `crates/ui/src/theme.rs`; `1 rem = 16 px * zoom` Big Picture). Forbid raw colors or `px(...)` except `1px` hairlines, `px(999.)` pills, and intrinsic artwork sizes.
- Size windows, dialogs, and overlays from `irori_ui::style::{visible_size,visible_bounds}` (`crates/ui/src/style.rs`, subtracting `20 px` per-side Linux CSD shadow), never `window.viewport_size()`, and use `theme::modal_dim`.

## Responsive Targets (16:10, 16:9, 21:9, 32:9, Narrow)

- Steam Deck (`1280x800`, `16:10`, 100% to 200% scale): auto-enter Big Picture on `XDG_CURRENT_DESKTOP=gamescope` or `SteamGamepadUI=1` (`crates/core/src/platform.rs`). Keep primary controls `>= 2.0 rem` tall and primary/body text `>= 0.8125 rem`. Scroll tall regions with `overflow_y_scrollbar()` (`~42.2 rem` desktop height after CSD; Big Picture compacts below `COMPACT_BELOW = 40.0` in `crates/feature-bigpicture/src/layout/mod.rs`). Clamp dialogs to `.min(vis.width - rem * 4.0)` and collapse rails below `sidebar::NARROW_WINDOW_REM` (`68.0 rem` in `crates/irori/src/sidebar.rs`).
- Standard `16:9` (`1920x1080` to `3840x2160`, default `1440x900` in `crates/core/src/settings/ui.rs`) and narrow windows (`960x600` floor, `800x540` min in `crates/irori/src/placement.rs`): avoid card-in-card cages and button walls, keep at most one `.primary()` CTA per region, enforce WCAG contrast (`style::legible`: `4.5:1` text, `3:1` icons), and leave 30% to 40% label room for translations.
- Ultrawide `21:9` (`2560x1080`, `3440x1440`) and `32:9` (`5120x1440`): expand grids, shelves, Master-Detail, and Bento layouts across `ULTRAWIDE_REM = 112.` / `SUPERWIDE_REM = 155.` (`crates/feature-game/src/page/mod.rs`) and `FOCUS_PAGE_MIN_REM = 50.0` (`crates/feature-library/src/layouts.rs`) with `ObjectFit`. Cap prose/forms at `48` to `52 rem` (`crates/ui-kit/src/components/page.rs`, `crates/feature-settings/src/view.rs`) and rich-media panels/dialogs at `64` to `68 rem` (`crates/ui/src/rich_text/news_view.rs`).

## Focus, Motion, and HTML Mockups

- Register zones via `irori_ui::focus_zones::register_zone` (`ZoneSlot::{Sidebar,SubNav,Content}`, `PrevTab`/`NextTab` `LB`/`RB`, `grid_step` in `crates/ui-kit/src/focus_zones.rs`), mark custom clickables `.keyboard_focusable(cx)` with a stable `id`, call `cx.propagate()` at list/grid edges, and never bind `F24` (`crates/feature-bigpicture/src/gamepad/pointer.rs`).
- Pair flex text with `.min_w_0()` + `.truncate()` and icons/badges with `.flex_shrink_0()`.
- Run zero idle animations and honor `irori_ui::style::reduce_motion(cx)`.
- Preview UI redesigns in interactive HTML (`/tmp/irori-mockup-<slug>.html` or OS temp dir) across dark/light and `16:10`/`16:9`/`21:9`/`32:9`/narrow before compiling Rust (never commit mockups or PNGs). Desktop uses `assets/themes/irori.json` (`Manrope` / `Noto Sans Mono`, `1 rem = 18 px`); `website/` uses `website/src/styles/global.css`.

## Minimal, Tactile UI Design

- Let hierarchy, icons, and live values carry meaning. Omit intros, decorative subtitles, helper walls, and repeated heading/subtitle/tooltip/badge copy. Keep buttons, tabs, and labels to 1 to 3 words (placeholders for format or search only).
- Cap non-obvious helper text to one short sentence, move technical detail into `(i)` tooltips or disclosures, limit empty states and banners to one line plus an optional CTA, and keep explicit consequence copy on destructive actions, script consent, and actionable errors.
- Default controls, chips, and tabs (`crates/ui-kit/src/components/capsule_tabs.rs`) to `rounded_full()` + `hairline()`, size segmented rails equally (`flex_1().w_0()`), prefer `Switch` for booleans, and wrap `Input::appearance(false)` in a `rounded_full()` hairline shell.
- Use translucent semantic fills over stark `bg(fg)` pills, tinted circular icon halos on category tabs, and hide `0` count badges.
- Prefer tactile controls over plain lists or grey accordions: GPUI wireframes (`crates/feature-library/src/view/look/previews.rs`), semantic icons (`crates/ui/src/play_status.rs`), official monochrome SVGs (`crates/ui/src/components/{store_logo,system_logo}.rs`, `assets/brand/`), single-row toolbars with collapsible search, and count-backed drill-downs (`crates/feature-library/src/filters_panel/drilldown.rs`).

## Localization Across All 19 Languages

- Forbid hardcoded user-facing strings in Rust. Pass static key literals directly inside `irori_ui::i18n::{t,t_args}` (`t("game.uninstall.title")`, and `if count == 1 { t_args("..._one", ...) } else { t_args("..._other", ...) }`), never `format!` keys or `let key = ...` bindings (`crates/feature-manage/src/i18n.rs` scans `t("...")`/`t_args("...", ...)` calls directly).
- Use complete localized templates (no fragment concatenation), `snake_case` `{placeholder}` tokens, and unaltered brand/tool names (`Steam`, `GOG`, `Proton`, `Wine`, `DXVK`).
- Route backend notices in `crates/services` via `irori_core::Notice` `.keys("shell.notice....", ...)` (`crates/core/src/events.rs`), translated across all 19 `crates/irori/locales/*.json` files.
- Refresh retained widget labels (`Input`, `Select`) via `irori_ui::i18n::LanguageStamp` on live switches.
- Every PR adding, editing, renaming, or removing a UI key must update all 19 `<lang>.json` files in that crate's `locales/` directory with exact `{placeholder}` parity and delete unused keys (`resolve_locale` in `crates/ui/src/i18n.rs` falls back to `en.json` only for legacy untranslated keys). See `docs/FEATURE_MAP.md` for the 7 catalog directories and prefixes.
- Verify with `python3 .github/scripts/pr_rules.py --check-i18n` and `xvfb-run -a cargo test --locked -p irori-ui -p irori -p irori-library -p irori-game -p irori-manage -p irori-settings -p irori-bigpicture --profile ci` (omit `xvfb-run -a` outside headless Linux).
