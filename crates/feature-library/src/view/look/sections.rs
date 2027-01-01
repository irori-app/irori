//! Tab bodies (`Layout` and `Cards`) for Irori's Display studio popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Div, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, div, rems,
};
use irori_settings_schema::{
    LibraryTopSection,
    settings::{
        CoverCaption, CoverCorners, CoverHover, CoverShape, Density, LibraryLayout, ListColumns,
        ListRowSize, UiPrefs,
    },
};
use irori_ui::UiColors;
use irori_ui::components::Pill;
use irori_ui::i18n::t;

use super::card_preview::live_cover_preview;
use super::controls::{labeled_bar, labeled_tiles};
use super::previews::{caption_glyph, corners_glyph, hover_glyph, shape_glyph, visual_tile};
use super::previews::{density_glyph, row_size_glyph};
use super::{
    Segment, TabLookState, control_label, persist_top_section, semantic_toggle_pill, surface_card,
};
use crate::view::{LibraryView, persist_ui};

/// Switch row with a circular tinted icon halo on the left and a Switch on the right.
pub(super) fn switch_row(
    id: &'static str,
    icon: IconName,
    tint: Hsla,
    label: SharedString,
    checked: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let row_bg = c.secondary.opacity(if cx.theme().mode.is_dark() {
        0.36
    } else {
        0.52
    });
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .px_2()
        .py_1p5()
        .rounded(rems(0.65))
        .bg(row_bg)
        .border_1()
        .border_color(c.hairline)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(irori_ui::surface::icon_halo(icon, tint, rems(1.375), cx))
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(c.fg)
                        .min_w_0()
                        .truncate()
                        .child(label),
                ),
        )
        .child(
            Switch::new(id)
                .small()
                .checked(checked)
                .on_click(move |next: &bool, _, cx| on_toggle(*next, cx)),
        )
        .into_any_element()
}

fn group_copies_switch(ui: &UiPrefs, cx: &App) -> AnyElement {
    switch_row(
        "look-group-copies",
        IconName::Layers,
        cx.theme().chart_5,
        t("library.look.group_copies"),
        ui.group_copies,
        |next, cx| persist_ui(cx, move |u| u.group_copies = next),
        cx,
    )
}

fn top_section_control(current: LibraryTopSection, cx: &App) -> AnyElement {
    let c = UiColors::of(cx);
    let selected = match current {
        LibraryTopSection::RecentlyPlayedInstalled => LibraryTopSection::RecentlyPlayed,
        other => other,
    };
    let items = [
        (
            LibraryTopSection::RecentlyPlayed,
            "look-top-recent",
            "library.look.top_recent",
            IconName::Clock,
            c.info,
        ),
        (
            LibraryTopSection::Favourites,
            "look-top-favourites",
            "library.look.top_favourites",
            IconName::Star,
            c.warning,
        ),
        (
            LibraryTopSection::Disabled,
            "look-top-none",
            "library.look.top_none",
            IconName::Ban,
            c.muted,
        ),
    ];
    labeled_bar(
        None,
        control_label(t("library.look.top_of_page"), cx),
        items.into_iter().map(|(value, id, key, icon, tint)| {
            Segment::new(id, t(key), selected == value, move |cx| {
                persist_top_section(cx, value);
            })
            .with_icon(icon, tint, cx)
        }),
        cx,
    )
}

pub(super) fn glyph_bar<T: Copy + PartialEq + 'static>(
    debug_id: Option<&'static str>,
    label_key: &'static str,
    current: T,
    items: &[(T, &'static str, &'static str)],
    glyph: impl Fn(T, bool, &App) -> AnyElement,
    on_pick: impl Fn(T, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    labeled_bar(
        debug_id,
        control_label(t(label_key), cx),
        items.iter().map(|&(value, id, key)| {
            let selected = current == value;
            let on_pick = on_pick.clone();
            Segment::new(id, t(key), selected, move |cx| on_pick(value, cx))
                .with_leading(glyph(value, selected, cx))
        }),
        cx,
    )
}

pub(super) fn density_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    glyph_bar(
        None,
        "library.look.density",
        ui.density,
        &[
            (
                Density::Compact,
                "look-density-compact",
                "library.look.density_compact",
            ),
            (
                Density::Comfortable,
                "look-density-comfortable",
                "library.look.density_comfortable",
            ),
            (
                Density::Spacious,
                "look-density-spacious",
                "library.look.density_spacious",
            ),
        ],
        density_glyph,
        |value, cx| persist_ui(cx, move |u| u.density = value),
        cx,
    )
}

fn tile_picker<T: Copy + PartialEq + 'static>(
    label_key: &'static str,
    current: T,
    items: impl IntoIterator<Item = (T, &'static str, &'static str)>,
    glyph: impl Fn(T, bool, &App) -> AnyElement,
    on_pick: impl Fn(T, &mut App) + Clone + 'static,
    cx: &App,
) -> AnyElement {
    labeled_tiles(
        None,
        t(label_key),
        items.into_iter().map(|(value, id, key)| {
            let selected = current == value;
            let on_pick = on_pick.clone();
            visual_tile(
                id,
                t(key),
                selected,
                glyph(value, selected, cx),
                move |_, cx| on_pick(value, cx),
                cx,
            )
        }),
        cx,
    )
}

pub(super) fn caption_control(current: CoverCaption, for_focus: bool, cx: &App) -> AnyElement {
    let items = [
        (
            CoverCaption::Full,
            "look-cap-full",
            "look-fcap-full",
            "library.look.caption_full",
        ),
        (
            CoverCaption::Title,
            "look-cap-title",
            "look-fcap-title",
            "library.look.caption_title",
        ),
        (
            CoverCaption::Hover,
            "look-cap-hover",
            "look-fcap-hover",
            "library.look.caption_hover",
        ),
        (
            CoverCaption::None,
            "look-cap-none",
            "look-fcap-none",
            "library.look.caption_none",
        ),
    ]
    .map(|(v, gid, fid, k)| (v, if for_focus { fid } else { gid }, k));
    tile_picker(
        "library.look.under_covers",
        current,
        items,
        caption_glyph,
        move |value, cx| {
            persist_ui(cx, move |u| {
                if for_focus {
                    u.library_focus_cover_caption = Some(value);
                } else {
                    u.cover_caption = value;
                }
            });
        },
        cx,
    )
}

fn corners_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    tile_picker(
        "library.look.corners",
        ui.cover_corners,
        [
            (
                CoverCorners::Square,
                "look-corners-square",
                "library.look.corners_square",
            ),
            (
                CoverCorners::Rounded,
                "look-corners-rounded",
                "library.look.corners_rounded",
            ),
            (
                CoverCorners::Round,
                "look-corners-round",
                "library.look.corners_round",
            ),
        ],
        corners_glyph,
        |value, cx| persist_ui(cx, move |u| u.cover_corners = value),
        cx,
    )
}

type UiToggle = fn(&mut UiPrefs);

fn toggle_pill_wrap<T: Copy + 'static>(
    items: impl IntoIterator<Item = (&'static str, IconName, Hsla, &'static str, bool, T)>,
    on_toggle: impl Fn(T, &mut App) + Copy + 'static,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_1p5()
        .children(
            items
                .into_iter()
                .map(|(id, icon, tint, key, checked, arg)| {
                    semantic_toggle_pill(
                        id,
                        Some(icon),
                        tint,
                        t(key),
                        checked,
                        move |cx| on_toggle(arg, cx),
                        cx,
                    )
                }),
        )
}

fn on_covers_pills(ui: &UiPrefs, include_grid_only: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let specs: &[(
        &'static str,
        IconName,
        Hsla,
        &'static str,
        bool,
        bool,
        UiToggle,
    )] = &[
        (
            "look-playtime",
            IconName::Timer,
            theme.chart_5,
            "library.look.playtime",
            ui.cover_playtime,
            false,
            |u| u.cover_playtime = !u.cover_playtime,
        ),
        (
            "look-star",
            IconName::Star,
            theme.warning,
            "library.look.star",
            ui.cover_favourite,
            false,
            |u| u.cover_favourite = !u.cover_favourite,
        ),
        (
            "look-badges",
            IconName::Store,
            theme.info,
            "library.look.badges",
            ui.show_store_badges,
            false,
            |u| u.show_store_badges = !u.show_store_badges,
        ),
        (
            "look-compat-badges",
            IconName::ShieldCheck,
            theme.success,
            "library.look.compat_badges",
            ui.cover_compat_badges,
            true,
            |u| u.cover_compat_badges = !u.cover_compat_badges,
        ),
        (
            "look-categories",
            IconName::Tag,
            theme.chart_5,
            "library.look.categories",
            ui.cover_categories,
            true,
            |u| u.cover_categories = !u.cover_categories,
        ),
    ];
    let pills = toggle_pill_wrap(
        specs.iter().filter(|s| !s.5 || include_grid_only).map(
            |&(id, icon, tint, key, checked, _, toggle)| (id, icon, tint, key, checked, toggle),
        ),
        |toggle, cx| persist_ui(cx, toggle),
        cx,
    );
    let store_visibility = ui.show_store_badges.then(|| {
        div().w_full().pt_1().child(labeled_bar(
            None,
            control_label(t("library.look.store_badge_visibility"), cx),
            [
                Segment::new(
                    "look-badges-hover",
                    t("library.look.badges_hover_short"),
                    !ui.store_badges_always,
                    |cx| {
                        persist_ui(cx, |u| {
                            u.store_badges_always = false;
                            u.store_badges_one_store = false;
                        })
                    },
                ),
                Segment::new(
                    "look-badges-always",
                    t("library.look.badges_always_short"),
                    ui.store_badges_always,
                    |cx| {
                        persist_ui(cx, |u| {
                            u.store_badges_always = true;
                            u.store_badges_one_store = true;
                        })
                    },
                ),
            ],
            cx,
        ))
    });
    v_flex()
        .w_full()
        .gap_1p5()
        .child(pills)
        .children(store_visibility)
        .into_any_element()
}

type ColToggle = fn(&mut ListColumns);

fn grid_steps(
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Div {
    use crate::grid;
    use gpui_kit::component::Disableable as _;
    use gpui_kit::component::button::Button;
    let width = tab_state.grid_width;
    let metrics = |size| {
        grid::grid_metrics_shaped(
            width,
            size,
            ui.density,
            ui.cover_caption,
            tab_state.cover_shape,
        )
    };
    let current = metrics(tab_state.tile_rem);
    let cols = current.columns;
    let step = |id: &'static str, label: SharedString, target: Option<usize>| {
        let view = view.clone();
        let gap = current.gap_rem;
        let size = target.map_or_else(
            || UiPrefs::default().tile_size,
            |n| {
                (((width + gap) / n.max(1) as f32 - gap - 0.001)
                    / (ui.density.cover_scale() * tab_state.cover_shape.width_scale()))
                .clamp(grid::MIN_TILE_REM, grid::MAX_TILE_REM)
            },
        );
        Button::new(id)
            .small()
            .outline()
            .rounded_full()
            .label(label)
            .disabled(target.is_some_and(|n| n == 0 || metrics(size).columns != n))
            .on_click(move |_, _, cx| {
                view.update(cx, |this, cx| {
                    this.tile_slider_dirty = true;
                    this.set_tile_size(size, cx);
                })
                .ok();
            })
    };
    h_flex()
        .gap_2()
        .items_center()
        .justify_between()
        .child(control_label(t("library.look.focus_columns"), cx))
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(step("grid-minus", "−".into(), Some(cols.saturating_sub(1))))
                .child(cols.to_string())
                .child(step("grid-plus", "+".into(), Some(cols + 1)))
                .child(step(
                    "grid-auto",
                    t("library.look.focus_columns_auto"),
                    None,
                )),
        )
}

fn grid_sizing(
    tab_state: &TabLookState,
    ui: &UiPrefs,
    tile_slider: &Entity<SliderState>,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    if tab_state.icons.grid_icons {
        surface_card(
            icon_controls(tab_state.icons.grid_icon_style, false, view, cx),
            cx,
        )
    } else {
        surface_card(
            [
                v_flex()
                    .debug_selector(|| "look-section-tile-size".into())
                    .child(grid_steps(tab_state, ui, view, cx))
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .child(control_label(t("library.toolbar.tile_size"), cx))
                            .child(Pill::neutral(tile_readout(tab_state, ui).into()).mono()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .gap_1()
                            .child(Icon::new(IconName::Grid3x3).xsmall().text_color(c.muted))
                            .child(
                                div()
                                    .debug_selector(|| "look-tile-slider-wrap".into())
                                    .flex_1()
                                    .min_w_0()
                                    .px_2p5()
                                    .py_0p5()
                                    .child(
                                        Slider::new(tile_slider)
                                            .accessibility_label(t("library.toolbar.tile_size"))
                                            .w_full(),
                                    ),
                            )
                            .child(Icon::new(IconName::Grid2x2).xsmall().text_color(c.muted)),
                    )
                    .into_any_element(),
                caption_control(ui.cover_caption, false, cx),
            ],
            cx,
        )
    }
}
/// Tab 1 (`Layout`): sizing, spacing, top section, and behavior toggles for the active layout.
pub(super) fn build_layout_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    top_section: LibraryTopSection,
    tile_slider: &Entity<SliderState>,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let c = UiColors::of(cx);
    let theme = cx.theme();
    let mut items = match layout {
        LibraryLayout::Grid => {
            vec![
                grid_sizing(tab_state, ui, tile_slider, view, cx),
                surface_card(
                    [
                        top_section_control(top_section, cx),
                        density_control(ui, cx),
                    ],
                    cx,
                ),
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(switch_row(
                        "look-open-details",
                        IconName::PanelRightOpen,
                        c.info,
                        t("library.look.open_details"),
                        ui.library_open_details_on_select,
                        |next, cx| persist_ui(cx, move |u| u.library_open_details_on_select = next),
                        cx,
                    ))
                    .child(group_copies_switch(ui, cx))
                    .into_any_element(),
            ]
        }
        LibraryLayout::Focus => {
            let mut focus = super::focus::build_focus_layout_controls(tab_state, ui, view, cx);
            focus.push(group_copies_switch(ui, cx));
            focus
        }
        LibraryLayout::List => {
            let row_size = tab_state.list_row_size;
            let cols = ui.library_list_columns;
            let col_specs: &[(&'static str, IconName, Hsla, &'static str, bool, ColToggle)] = &[
                (
                    "look-col-store",
                    IconName::Store,
                    c.info,
                    "library.list.store",
                    cols.store,
                    |lc| lc.store = !lc.store,
                ),
                (
                    "look-col-size",
                    IconName::HardDrive,
                    c.warning,
                    "library.list.size",
                    cols.size,
                    |lc| lc.size = !lc.size,
                ),
                (
                    "look-col-playtime",
                    IconName::Timer,
                    theme.chart_5,
                    "library.list.playtime",
                    cols.playtime,
                    |lc| lc.playtime = !lc.playtime,
                ),
                (
                    "look-col-last-played",
                    IconName::Clock,
                    c.info,
                    "library.list.last_played",
                    cols.last_played,
                    |lc| lc.last_played = !lc.last_played,
                ),
                (
                    "look-col-status",
                    IconName::Flag,
                    c.success,
                    "library.list.status",
                    cols.status,
                    |lc| lc.status = !lc.status,
                ),
                (
                    "look-col-compat",
                    IconName::ShieldCheck,
                    c.success,
                    "library.list.compat",
                    cols.compat,
                    |lc| lc.compat = !lc.compat,
                ),
                (
                    "look-col-score",
                    IconName::Trophy,
                    c.warning,
                    "library.list.score",
                    cols.score,
                    |lc| lc.score = !lc.score,
                ),
            ];
            let row_view = view.clone();
            vec![
                icons::thumbnail(tab_state, view, cx),
                glyph_bar(
                    Some("look-section-row-size"),
                    "library.look.row_size",
                    row_size,
                    &[
                        (
                            ListRowSize::Compact,
                            "look-row-compact",
                            "library.look.row_size_compact",
                        ),
                        (
                            ListRowSize::Medium,
                            "look-row-medium",
                            "library.look.row_size_medium",
                        ),
                        (
                            ListRowSize::Large,
                            "look-row-large",
                            "library.look.row_size_large",
                        ),
                    ],
                    row_size_glyph,
                    move |value, cx| {
                        row_view
                            .update(cx, |this, cx| this.set_list_row_size(value, cx))
                            .ok();
                    },
                    cx,
                ),
                v_flex()
                    .gap_1p5()
                    .child(control_label(t("library.look.columns"), cx))
                    .child(
                        toggle_pill_wrap(
                            col_specs.iter().copied(),
                            |toggle, cx| {
                                persist_ui(cx, move |u| toggle(&mut u.library_list_columns))
                            },
                            cx,
                        )
                        .debug_selector(|| "look-section-columns".into()),
                    )
                    .into_any_element(),
                surface_card(
                    [
                        top_section_control(top_section, cx),
                        group_copies_switch(ui, cx),
                    ],
                    cx,
                ),
            ]
        }
    };
    items.push(
        v_flex()
            .w_full()
            .gap_1p5()
            .child(switch_row(
                "look-quick-controls",
                IconName::SlidersHorizontal,
                c.info,
                t("settings.field.ui_library_quick_controls.label"),
                ui.library_quick_controls,
                |next, cx| persist_ui(cx, move |u| u.library_quick_controls = next),
                cx,
            ))
            .child(switch_row(
                "look-auto-layout",
                IconName::PanelRightOpen,
                c.info,
                t("settings.field.ui_auto_layout.label"),
                ui.library_auto_layout,
                |next, cx| persist_ui(cx, move |u| u.library_auto_layout = next),
                cx,
            ))
            .into_any_element(),
    );
    items
}

mod cards;
pub(super) use cards::build_cards_tab;
fn tile_readout(tab_state: &TabLookState, ui: &UiPrefs) -> String {
    format!(
        "{} px",
        (tab_state.tile_rem
            * ui.density.cover_scale()
            * tab_state.cover_shape.width_scale()
            * tab_state.rem_px)
            .round() as u32
    )
}

mod icons;
pub(super) use icons::icon_controls;
