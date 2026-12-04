---
name: irori-gpui-ui
description: Build and modify GPUI views, dialogs, themes, controller navigation, and UI tests in crates/ui, crates/feature-*, and crates/irori using gpui-kit 0.8.0.
---

# GPUI and GPUI Kit UI Engineering

Use this skill whenever designing or modifying views, sheets, dialogs, themes, layouts, controller focus, or UI tests in `crates/ui`, `crates/feature-library`, `crates/feature-game`, `crates/feature-manage`, `crates/feature-settings`, `crates/feature-bigpicture`, or `crates/irori`.

## Visual language, surfaces, and capsule hierarchy

- **Tonal elevation over heavy boxes**: Build hierarchy through subtle surface tint steps (`cx.theme().background`, `cx.theme().group_box`, `cx.theme().secondary`), whisper-quiet 1 px hairlines (`irori_ui::surface::hairline_color` / `surface::hairline`), soft elevation shadows (`surface::elevation_shadow`), and generous spacing (`gap_3`, `p_4`) instead of heavy solid borders or nested card-in-card cages. Use `surface::surface`, `surface::surface_box`, `surface::glass_panel`, and `surface::glass_menu_surface` for grouped panels and floating layers.
- **Artwork, OLED comfort, and brand marks**: Keep chrome calm and low-glare (comfortable on OLED panels without harsh static white blocks) so game cover art, blurred backdrops (`ArtBackdrop`), and low-opacity brand watermarks lead visually. Render stores, Wine launchers, external importers, and supported emulators with `StoreLogo` (`crates/ui/src/components/store_logo.rs`, single-color `viewBox="0 0 24 24"` SVGs under `assets/brand/stores/` tinted by `text_color`, see `assets/brand/stores/NOTICE.md`) rather than generic icons.
- **Strict 4-tier shape hierarchy (when to use capsules vs rounded cards)**:
  1. **Full capsule (`rounded_full()` / `px(999.)`)**: `CapsuleTabs` / `CapsuleTab` (`crates/ui/src/components/capsule_tabs.rs`, calling `.translucent()` over artwork), action buttons (`.rounded(px(999.))`), interactive filter/preset chips, KPI counters, and semantic status pills. Never apply `rounded_full()` to multi-line containers, cards, or text areas.
  2. **Rounded container (`theme.radius_lg` / `rems(0.75..1.0)`)**: Bento cards, Master-Detail panes, hero banners, folder path boxes, dialogs, and floating glass panels.
  3. **Compact squircle (`rems(0.45..0.55)`)**: Rail icon tiles (`StoreLogo` badges) and window chrome buttons (`surface::squircle_button`).
  4. **Form inputs and selects (`theme.radius`)**: Single-line `Input` and `Select` controls so form grids stay crisp and aligned.
- **Anti-pill-soup visual weight**: Never line up multiple identical bordered capsules competing for attention. Within any capsule group, enforce clear weight hierarchy: at most **one `primary()`** filled CTA -> **`outline()`** for frequent secondary actions (`Sync all`, `Open`, `Change...`) -> **`ghost()`** for tertiary, cancel, overflow (`...`), or low-emphasis actions (`Disconnect`, `Reset`) -> **non-interactive tonal pills** (no hover wash or pointer cursor, reserved strictly for real semantic state or KPIs, never decorative filler).
- **Capsule responsiveness**: Keep `CapsuleTab` labels concise (1 to 3 words) with `.flex_shrink_0()` icons; wrap multi-pill action/chip rows with `.flex_wrap().gap_1p5()`; and when a quick-filter pill bar can exceed narrow viewports, collapse overflow items using measured container widths via `canvas` (`crates/feature-library/src/chips.rs`). Never stack one `CapsuleTabs` bar inside another; promote rich sub-domains (such as `In-game stats`, `OptiScaler`, and `Replay` in `crates/feature-settings/src/game_view.rs`) to dedicated sidebar items.
- **Strict vertical budget and zero title echo**: On subpages, settings screens, and studio views, use a compact single-row toolbar (`~44px`: left back pill, single-line truncated title, optional inline status note on wide viewports, right-aligned `.small()` pill actions) instead of a tall wrapping `PageHeader`. Never echo the same title across sidebar, page header, sub-tab bar, and card header; drop redundant sub-badges inside locked chips when an icon plus tooltip suffices.
- **Card header symmetry, compact dialogs, and 1-click chrome**: In paired cards (`crates/feature-manage/src/accounts/detail.rs`), place secondary pill actions in the card header row with `.flex_wrap()` so side-by-side cards share equal height. In dialogs (`crates/feature-manage/src/login/mod.rs`), frame waiting/status copy inside a rounded surface and align secondary left actions with right-hand cancel/submit pills on one footer row (`justify_between`). Title-bar pills must trigger the directly useful action when idle (`DownloadsPill` in `crates/feature-manage/src/downloads/indicator.rs`) rather than opening empty popovers.
- **Typography discipline**: Stick to at most 3 body font-size steps per region using weight and `cx.theme().muted_foreground` for hierarchy (never `< 0.8125rem` on primary controls; zero `ALL CAPS` kickers or synthetic `01`/`02` prefixes).

## Layout archetypes

Choose the archetype matching the screen's information density instead of forcing everything into a narrow vertical column:

1. **Master-Detail Split Hub** (`crates/feature-manage/src/accounts.rs`, `crates/feature-manage/src/wine/mod.rs`): Bounded, independently scrollable left rail (`w(rems(17..26))`, active accent bar, `StoreLogo` tiles, collapsible footer drawer with separate subheadings for turned-off vs undetected items) + fluid `flex_1().min_w_0()` detail canvas.
2. **Split Studio** (`crates/feature-settings/src/hud/panel.rs`): Bounded left column with live preview and quick presets beside a `CapsuleTabs` workbench on the right, stacking vertically below the `rem` width threshold.
3. **Responsive Bento Grid** (`crates/feature-settings/src/optiscaler.rs`, Downloads telemetry, metric bands): Titled cards in `h_flex().flex_wrap().items_stretch().gap_3()` where each card sets `.flex_1().min_w(rems(20.5)).overflow_hidden()` to flow cleanly from 3 -> 2 -> 1 columns.
4. **Linear forms and reading prose**: Cap single-column forms and long prose at `48` to `52 rem` (`74 rem` for wide storage tables) so `21:9` and `32:9` monitors never produce unreadable line lengths.

## Multi-display, HiDPI scaling, and overflow contract

- **Six real-world display classes**: Design and verify every view, sheet, dialog, Big Picture screen, and overlay across:
  1. **Standard desktop & 4K TV (`16:9`)**: `1920x1080`, `2560x1440`, `3840x2160` (including 10-foot controller viewing at 150% to 200% scale).
  2. **Ultrawide (`21:9`) & Super-ultrawide (`32:9`)**: `2560x1080`, `3440x1440`, `5120x1440` (grids, shelves, and Bento/Master-Detail canvases expand fluidly; prose stays capped).
  3. **Handhelds & 16:10 laptops**: `1280x800` (Steam Deck / 7-inch to 8-inch handhelds up to 200% scale) and `1440x900`. Keep primary interactive targets comfortable for touch and gamepad focus (`>= 2.0 rem` height; reserve `.xsmall()` for secondary desktop overflow menus).
  4. **Portrait secondary monitors (`9:16` / `10:16`, `1080x1920`) & narrow tiling panes (`960x600`, `960x1080`)**: When `width < height` or width drops below split thresholds, collapse horizontal splits into vertical stacks and give the main list/grid `flex_1().min_h_0()` so vertical space is used fully.
  5. **Fractional HiDPI & custom font scale (`125%`, `150%`, `175%`, `200%`)**: Never compare raw `px(...)` against `window.viewport_size()`. Always compute usable `rem` dimensions from `irori_ui::style::visible_size(window)` (`crates/ui/src/style.rs`, which subtracts Linux CSD 20 px shadow margins): `let vis = irori_ui::style::visible_size(window); let width_rem = vis.width / window.rem_size(); let height_rem = vis.height / window.rem_size();`, subtracting active sidebars (`~21 rem` when app + section sidebars are open) or measuring exact container width via `canvas`.
  6. **Short-viewport height guard (`height_rem < 42.0`)**: On `960x600`, `1366x768`, or `1280x800` at high scale, tighten vertical padding/preview height and provide internal `overflow_y_scrollbar()` scroll regions inside dialogs, onboarding steps, and studio panes so footers and primary CTAs never clip off-screen.
- **Mandatory overflow & i18n guards**: Put `.overflow_hidden()` on Bento/studio cards; put `.min_w_0()` (and `.min_h_0()` vertically) plus `.truncate()` on every flex child carrying variable or translated text; put `.flex_shrink_0()` on pills, badges, and icons; add `.flex_wrap()` on card headers and control rows; leave 30% to 40% horizontal slack for German/Russian/Portuguese strings; stack descriptive text above action pills in narrow columns (`<= 30 rem`); and preserve image aspect ratios without stretching.

## GPUI engineering and runtime rules

- **1-Click UX Litmus Test**: Apply `AGENTS.md` and `docs/UI_CONVENTIONS.md` to every screen, dialog, and empty/error state: keep the primary path to 1 click ("Play", "Install", "Fix"), auto-fill safe defaults instead of multi-step wizards, tuck expert knobs under progressive disclosure, pair failures with plain-language copy plus a direct 1-click recovery button, and require an explicit 1-click confirmation for destructive tasks or heavy downloads.
- **Verify real crate APIs**: Check every GPUI or GPUI Kit type, trait, icon, and builder method against `~/.cargo/registry/src/index.crates.io-*/{gpui-kit-0.8.0,gpui-component-0.8.0,gpui-base-0.8.0,gpui-pre-0.3.9}` before writing code. Never guess method names from other UI frameworks.
- **Zero blocking on the UI thread & VRR/idle hygiene**: Never run filesystem, SQLite, network, keyring, or subprocess calls on the GPUI UI thread, and never await a backend future directly without `irori_ui::run` or `irori_ui::run_infallible`. Use `motion::{QUICK, STANDARD}` with zero idle animation loops (preserving 0% idle GPU/CPU on high-refresh 120 to 240 Hz VRR displays, honoring `style::reduce_motion(cx)`, and never writing `transition: all` in HTML mockups or `website/`).
- **Safe dialog callbacks and notifications**: Never call `WindowHandle::update` directly inside a dialog or sheet callback targeting that same window; wrap re-entrant updates in `cx.defer`. Always pass `cx` as the second argument to `window.push_notification(note, cx)`, and use `.ok_variant(ButtonVariant::Danger)` with a specific `.ok_text(...)` verb when confirming destructive actions.
- **Scoped reactive subscriptions & pure `Render::render`**: Subscribe only to rendered models (`models(cx)` in `crates/ui/src/models.rs`), keep handles in `_subscriptions: Vec<Subscription>`, wait for `Event::LibraryUpdated` rather than `Event::LibraryChanged`, never compile `Regex` or clone/re-sort `LibrarySnapshot` in `render`, and virtualize lists/grids past ~50 items (`v_virtual_list`, `List`, `DataTable`).
- **Theme tokens & Linux CSD**: Style exclusively with `cx.theme().*` tokens and `rem` helpers (`px(...)` allowed only for `1px` hairlines, `px(999.)` pill radius, and explicit art dimensions). On Linux CSD windows, read modal dimming from `theme::modal_dim` and size full-window overlays from `style::visible_bounds` / `style::visible_size`. Use `glass::chrome(..)` and `glass::page(..)` for translucency.
- **Keyboard, controller, and UI test rules**: Never bind `F24` (`crates/feature-bigpicture/src/gamepad/pointer.rs`), and call `cx.propagate()` when arrow handlers hit the edge of a grid or list so controller focus never traps. In `#[gpui_kit::test]` (`crates/feature-library/src/ui_tests.rs`), never enable `gpui-kit/test-support`; depend on `gpui = { package = "gpui-pre", version = "=0.3.9", features = ["test-support"] }` under `[dev-dependencies]`, run headless Linux tests under `xvfb-run -a`, acquire `lock_tour_test()` when rendering `title_bar::content` or `irori_ui::tour::mark` in `crates/irori/src/shell.rs`, and serialize/restore shared `Paths::init` mutations on `Drop` (`crates/feature-bigpicture/src/view/tests.rs`).

## Visual change workflow (HTML mockup and screenshots)

1. **HTML mockup before editing or compiling Rust**: For any meaningful visual change (new screens, layouts, new components, dialogs, redesigns, or visual changes under `website/`), create a single self-contained HTML mockup outside the repository (`/tmp/irori-mockup-<slug>.html`) before editing or compiling Rust code. Pull exact `Irori Night` and `Irori Day` hex colors, radii, and font stacks from `DESIGN.md`, include a working `Irori Night` / `Irori Day` toggle, a display/viewport switcher (`16:9`, `21:9`, `16:10`, `32:9`, portrait/narrow `960x600`), and key states (empty, error, hover), audit it against the capsule, display, and overflow rules above, and pause for approval before writing Rust. Skip for trivial one-line fixes; never commit mockups.
2. **Post-build visual verification**: After compiling, inspect both `Irori Night` and `Irori Day` across affected aspect ratios in an isolated `IRORI_HOME` (`website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori <route> /tmp/irori-pr-shots` on headless Linux, or browser desktop/ultrawide + `390x844` mobile captures for `website/`). Inspect the PNGs before opening the PR, attach them under `## Screenshots` (or open as Draft via CLI `gh` with `/tmp/irori-pr-shots/` paths), and never commit screenshots to the branch.

## Few-shot examples

<example>
<input>
Task: Confirm a destructive uninstall action in a GPUI view, run `Backend::uninstall` off the UI thread, and notify the user on error without triggering a re-entrant `WindowHandle::update` failure.
</input>
<output>
```rust
let view = cx.entity().downgrade();
let game_title = game.title.clone();
let game_id = game.id();

window.open_alert_dialog(cx, move |alert, _, _| {
    let view = view.clone();
    let game_id = game_id.clone();
    let game_title = game_title.clone();
    alert
        .title(t_args("game.uninstall.title", &[("title", &game_title)]))
        .description(t("game.uninstall.description"))
        .show_cancel(true)
        .cancel_text(t("game.common.cancel"))
        .ok_text(t("game.uninstall.confirm"))
        .ok_variant(ButtonVariant::Danger)
        .on_ok(move |_, window, cx| {
            let view = view.clone();
            let game_id = game_id.clone();
            let game_title = game_title.clone();
            let handle = window.window_handle();
            // Dialog callbacks run inside the window update; defer follow-up window access.
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let backend = irori_ui::backend(cx);
                    let args = RemoveArgs {
                        delete_files: true,
                        ..RemoveArgs::default()
                    };
                    let task = irori_ui::run(cx, async move {
                        backend.uninstall(&game_id, args).await
                    });
                    let _ = view.update(cx, |this, cx| {
                        this.busy = true;
                        cx.spawn_in(window, async move |this, cx| {
                            let result = task.await;
                            let _ = this.update_in(cx, |this, window, cx| {
                                this.busy = false;
                                if let Err(e) = result {
                                    window.push_notification(
                                        Notification::error(format!("{e:#}")).title(t_args(
                                            "game.uninstall.failed",
                                            &[("title", &game_title)],
                                        )),
                                        cx,
                                    );
                                }
                                cx.notify();
                            });
                        })
                        .detach();
                    });
                });
            });
            true
        })
});
```
</output>
</example>

<example>
<input>
Task: Render a compact single-row subpage toolbar using CSD-aware `rem` width detection, a ghost back pill, truncated title, conditional inline status, and right-aligned secondary outline pill without wasting vertical budget or overflowing on narrow/scaled displays.
</input>
<output>
```rust
const PILL: Pixels = px(999.);
let vis = irori_ui::style::visible_size(window);
let width_rem = vis.width / window.rem_size();
let show_inline_note = width_rem >= 68.0;

h_flex()
    .w_full()
    .items_center()
    .justify_between()
    .gap_3()
    .px_4()
    .py_2()
    .border_b_1()
    .border_color(irori_ui::surface::hairline_color(cx))
    .child(
        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .child(
                Button::new("back-to-game")
                    .small()
                    .ghost()
                    .rounded(PILL)
                    .icon(IconName::ArrowLeft)
                    .tooltip(t("settings.game.back"))
                    .on_click(cx.listener(Self::on_back)),
            )
            .child(div().min_w_0().truncate().text_base().font_semibold().child(title))
            .when(show_inline_note, |row| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(status_note),
                )
            }),
    )
    .child(
        h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_1p5()
            .child(
                Button::new("reset-all")
                    .small()
                    .outline()
                    .rounded(PILL)
                    .icon(IconName::RotateCcw)
                    .label(t("settings.game.reset_all"))
                    .on_click(cx.listener(Self::on_reset_all)),
            ),
    )
```
</output>
</example>

<example>
<input>
Task: Build a responsive Bento grid and Split Studio view using `CapsuleTabs` that adapts across Steam Deck (`1280x800` at 150% scale), narrow/portrait (`960x600`, `1080x1920`), `16:9`, and `21:9` / `32:9` ultrawide without overflow or nested tab bars.
</input>
<output>
1. Measure CSD-safe `rem` bounds (`let vis = irori_ui::style::visible_size(window); let width_rem = vis.width / window.rem_size(); let height_rem = vis.height / window.rem_size();`): switch to Split Studio at `width_rem >= 84.0` (or `>= 104.0` for a 2-column Bento beside a sticky preview), compact preview padding when `height_rem < 42.0`, and stack vertically on narrow or portrait monitors (`crates/feature-settings/src/hud/panel.rs`).
2. Render top-level workbench switching with a single `CapsuleTabs` bar (`crates/ui/src/components/capsule_tabs.rs`), never nested inside another tab strip, and lay out grouped settings in `h_flex().flex_wrap().items_stretch().gap_3()` where each Bento card carries `.flex_1().min_w(rems(20.5)).overflow_hidden()` and `surface::hairline_color(cx)` borders (`crates/feature-settings/src/optiscaler.rs`).
3. Verify geometry in `ui_tests.rs` at narrow (`960x600`), `16:9` (`1920x1080`), and `21:9` (`2560x1080`) window bounds, and capture dark/light previews with `website/scripts/screenshots/pr_shot.sh --preset matrix target/quick/irori irori://settings /tmp/irori-pr-shots`.
</output>
</example>
