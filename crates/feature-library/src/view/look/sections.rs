//! Tab bodies (`Layout` and `Cards`) for Irori's Display studio popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, div, px, rems,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverCaption, CoverCorners, CoverFit, CoverHover, CoverShape, Density, LibraryLayout,
    ListRowSize, UiPrefs,
};
use irori_ui::i18n::t;

use super::card_preview::{density_glyph, fit_glyph, live_cover_preview, row_size_glyph};
use super::previews::{caption_glyph, corners_glyph, hover_glyph, shape_glyph, visual_tile};
use super::{
    Segment, TabLookState, control_label, persist_top_section, segmented_bar, semantic_icon_color,
    semantic_toggle_pill, surface_card,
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
    let theme = cx.theme();
    let border = irori_ui::surface::hairline_color(cx);
    let row_bg = theme
        .secondary
        .opacity(if theme.mode.is_dark() { 0.36 } else { 0.52 });
    let icon_color = semantic_icon_color(tint, cx);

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
        .border_color(border)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .w(px(22.))
                        .h(px(22.))
                        .rounded_full()
                        .bg(tint.opacity(0.16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .child(Icon::new(icon).xsmall().text_color(icon_color)),
                )
                .child(
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(theme.foreground)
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

fn top_section_control(current: LibraryTopSection, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let selected = match current {
        LibraryTopSection::RecentlyPlayedInstalled => LibraryTopSection::RecentlyPlayed,
        other => other,
    };
    let items: [(
        LibraryTopSection,
        &'static str,
        &'static str,
        IconName,
        Hsla,
    ); 3] = [
        (
            LibraryTopSection::RecentlyPlayed,
            "look-top-recent",
            "library.look.top_recent",
            IconName::Clock,
            theme.info,
        ),
        (
            LibraryTopSection::Favourites,
            "look-top-favourites",
            "library.look.top_favourites",
            IconName::Star,
            theme.warning,
        ),
        (
            LibraryTopSection::Disabled,
            "look-top-none",
            "library.look.top_none",
            IconName::Ban,
            theme.muted_foreground,
        ),
    ];
    v_flex()
        .gap_1()
        .child(control_label(t("library.look.top_of_page"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key, icon, tint)| {
                Segment::new(id, t(key), selected == value, move |cx| {
                    persist_top_section(cx, value);
                })
                .with_icon(icon, tint, cx)
            }),
            cx,
        ))
        .into_any_element()
}

pub(super) fn density_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    let items: [(Density, &'static str, &'static str); 3] = [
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
    ];
    v_flex()
        .gap_1()
        .child(control_label(t("library.look.density"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key)| {
                let selected = ui.density == value;
                Segment::new(id, t(key), selected, move |cx| {
                    persist_ui(cx, move |u| u.density = value);
                })
                .with_leading(density_glyph(value, selected, cx))
            }),
            cx,
        ))
        .into_any_element()
}

pub(super) fn caption_control(current: CoverCaption, for_focus: bool, cx: &App) -> AnyElement {
    let items: [(CoverCaption, &'static str, &'static str); 4] = [
        (
            CoverCaption::Full,
            if for_focus {
                "look-fcap-full"
            } else {
                "look-cap-full"
            },
            "library.look.caption_full",
        ),
        (
            CoverCaption::Title,
            if for_focus {
                "look-fcap-title"
            } else {
                "look-cap-title"
            },
            "library.look.caption_title",
        ),
        (
            CoverCaption::Hover,
            if for_focus {
                "look-fcap-hover"
            } else {
                "look-cap-hover"
            },
            "library.look.caption_hover",
        ),
        (
            CoverCaption::None,
            if for_focus {
                "look-fcap-none"
            } else {
                "look-cap-none"
            },
            "library.look.caption_none",
        ),
    ];
    v_flex()
        .gap_1p5()
        .child(control_label(t("library.look.under_covers"), cx))
        .child(
            h_flex()
                .w_full()
                .gap_1p5()
                .children(items.into_iter().map(|(value, id, key)| {
                    let selected = current == value;
                    visual_tile(
                        id,
                        t(key),
                        selected,
                        caption_glyph(value, selected, cx),
                        move |_, cx| {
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
                })),
        )
        .into_any_element()
}

fn corners_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    let corners = ui.cover_corners;
    let items: [(CoverCorners, &'static str, &'static str); 3] = [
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
    ];
    v_flex()
        .gap_1p5()
        .child(control_label(t("library.look.corners"), cx))
        .child(
            h_flex()
                .w_full()
                .gap_1p5()
                .children(items.into_iter().map(|(value, id, key)| {
                    let selected = corners == value;
                    visual_tile(
                        id,
                        t(key),
                        selected,
                        corners_glyph(value, selected, cx),
                        move |_, cx| persist_ui(cx, move |u| u.cover_corners = value),
                        cx,
                    )
                })),
        )
        .into_any_element()
}

fn on_covers_pills(ui: &UiPrefs, include_grid_only: bool, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let mut pills = vec![
        semantic_toggle_pill(
            "look-playtime",
            Some(IconName::Timer),
            theme.chart_5,
            t("library.look.playtime"),
            ui.cover_playtime,
            |cx| persist_ui(cx, |u| u.cover_playtime = !u.cover_playtime),
            cx,
        ),
        semantic_toggle_pill(
            "look-star",
            Some(IconName::Star),
            theme.warning,
            t("library.look.star"),
            ui.cover_favourite,
            |cx| persist_ui(cx, |u| u.cover_favourite = !u.cover_favourite),
            cx,
        ),
        semantic_toggle_pill(
            "look-badges",
            Some(IconName::Store),
            theme.info,
            t("library.look.badges"),
            ui.show_store_badges,
            |cx| persist_ui(cx, |u| u.show_store_badges = !u.show_store_badges),
            cx,
        ),
    ];
    if include_grid_only {
        pills.push(semantic_toggle_pill(
            "look-compat-badges",
            Some(IconName::ShieldCheck),
            theme.success,
            t("library.look.compat_badges"),
            ui.cover_compat_badges,
            |cx| persist_ui(cx, |u| u.cover_compat_badges = !u.cover_compat_badges),
            cx,
        ));
        pills.push(semantic_toggle_pill(
            "look-categories",
            Some(IconName::Tag),
            theme.chart_5,
            t("library.look.categories"),
            ui.cover_categories,
            |cx| persist_ui(cx, |u| u.cover_categories = !u.cover_categories),
            cx,
        ));
    }
    if ui.show_store_badges {
        pills.push(semantic_toggle_pill(
            "look-badges-always",
            None,
            theme.info,
            t("library.look.badges_always_short"),
            ui.store_badges_always,
            |cx| persist_ui(cx, |u| u.store_badges_always = !u.store_badges_always),
            cx,
        ));
        pills.push(semantic_toggle_pill(
            "look-badges-one-store",
            None,
            theme.info,
            t("library.look.badges_one_store_short"),
            ui.store_badges_one_store,
            |cx| persist_ui(cx, |u| u.store_badges_one_store = !u.store_badges_one_store),
            cx,
        ));
    }
    h_flex()
        .w_full()
        .flex_wrap()
        .gap_1p5()
        .children(pills)
        .into_any_element()
}

/// Tab 1 (`Layout`): sizing, spacing, top section, and behavior toggles for the active layout.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_layout_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    top_section: LibraryTopSection,
    tile_slider: &Entity<SliderState>,
    rem_px: f32,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let mono = theme.mono_font_family.clone();
    let border = irori_ui::surface::hairline_color(cx);
    match layout {
        LibraryLayout::Grid => {
            let px_readout = format!("{} px", (tab_state.tile_rem * rem_px).round() as u32);
            vec![
                surface_card(
                    [
                        v_flex()
                            .debug_selector(|| "look-section-tile-size".into())
                            .gap_1()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .child(control_label(t("library.toolbar.tile_size"), cx))
                                    .child(
                                        div()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_full()
                                            .bg(theme.secondary.opacity(0.65))
                                            .border_1()
                                            .border_color(border)
                                            .text_xs()
                                            .font_family(mono)
                                            .text_color(theme.foreground)
                                            .child(px_readout),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Grid3x3).xsmall().text_color(muted))
                                    .child(
                                        div()
                                            .debug_selector(|| "look-tile-slider-wrap".into())
                                            .flex_1()
                                            .min_w_0()
                                            .px_2p5()
                                            .py_0p5()
                                            .child(
                                                Slider::new(tile_slider)
                                                    .accessibility_label(t(
                                                        "library.toolbar.tile_size",
                                                    ))
                                                    .w_full(),
                                            ),
                                    )
                                    .child(Icon::new(IconName::Grid2x2).xsmall().text_color(muted)),
                            )
                            .into_any_element(),
                        caption_control(ui.cover_caption, false, cx),
                    ],
                    cx,
                ),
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
                        theme.info,
                        t("library.look.open_details"),
                        ui.library_open_details_on_select,
                        |next, cx| persist_ui(cx, move |u| u.library_open_details_on_select = next),
                        cx,
                    ))
                    .child(switch_row(
                        "look-group-copies",
                        IconName::Layers,
                        theme.chart_5,
                        t("library.look.group_copies"),
                        ui.group_copies,
                        |next, cx| persist_ui(cx, move |u| u.group_copies = next),
                        cx,
                    ))
                    .into_any_element(),
            ]
        }
        LibraryLayout::Focus => {
            let mut focus = super::focus::build_focus_layout_controls(tab_state, ui, view, cx);
            focus.push(switch_row(
                "look-group-copies",
                IconName::Layers,
                theme.chart_5,
                t("library.look.group_copies"),
                ui.group_copies,
                |next, cx| persist_ui(cx, move |u| u.group_copies = next),
                cx,
            ));
            focus
        }
        LibraryLayout::List => {
            let row_size = tab_state.list_row_size;
            let cols = ui.library_list_columns;
            vec![
                v_flex()
                    .debug_selector(|| "look-section-row-size".into())
                    .w_full()
                    .gap_1()
                    .child(control_label(t("library.look.row_size"), cx))
                    .child(segmented_bar(
                        [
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
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            let selected = row_size == value;
                            Segment::new(id, t(key), selected, move |cx| {
                                view.update(cx, |this, cx| this.set_list_row_size(value, cx))
                                    .ok();
                            })
                            .with_leading(row_size_glyph(value, selected, cx))
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
                    .gap_1p5()
                    .child(control_label(t("library.look.columns"), cx))
                    .child(
                        h_flex()
                            .debug_selector(|| "look-section-columns".into())
                            .w_full()
                            .flex_wrap()
                            .gap_1p5()
                            .child(semantic_toggle_pill(
                                "look-col-store",
                                Some(IconName::Store),
                                theme.info,
                                t("library.list.store"),
                                cols.store,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.store = !u.library_list_columns.store
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-size",
                                Some(IconName::HardDrive),
                                theme.warning,
                                t("library.list.size"),
                                cols.size,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.size = !u.library_list_columns.size
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-playtime",
                                Some(IconName::Timer),
                                theme.chart_5,
                                t("library.list.playtime"),
                                cols.playtime,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.playtime =
                                            !u.library_list_columns.playtime
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-last-played",
                                Some(IconName::Clock),
                                theme.info,
                                t("library.list.last_played"),
                                cols.last_played,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.last_played =
                                            !u.library_list_columns.last_played
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-status",
                                Some(IconName::Flag),
                                theme.success,
                                t("library.list.status"),
                                cols.status,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.status =
                                            !u.library_list_columns.status
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-compat",
                                Some(IconName::ShieldCheck),
                                theme.success,
                                t("library.list.compat"),
                                cols.compat,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.compat =
                                            !u.library_list_columns.compat
                                    })
                                },
                                cx,
                            ))
                            .child(semantic_toggle_pill(
                                "look-col-score",
                                Some(IconName::Trophy),
                                theme.warning,
                                t("library.list.score"),
                                cols.score,
                                |cx| {
                                    persist_ui(cx, |u| {
                                        u.library_list_columns.score = !u.library_list_columns.score
                                    })
                                },
                                cx,
                            )),
                    )
                    .into_any_element(),
                surface_card(
                    [
                        top_section_control(top_section, cx),
                        switch_row(
                            "look-group-copies",
                            IconName::Layers,
                            theme.chart_5,
                            t("library.look.group_copies"),
                            ui.group_copies,
                            |next, cx| persist_ui(cx, move |u| u.group_copies = next),
                            cx,
                        ),
                    ],
                    cx,
                ),
            ]
        }
    }
}

/// Tab 2 (`Cards`): live mini-card preview, cover shape, fit, corners, hover
/// feel, and cover overlay badges.
pub(super) fn build_cards_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let mut style_card = vec![live_cover_preview(layout, tab_state, ui, cx)];
    if layout == LibraryLayout::Grid {
        style_card.push(
            v_flex()
                .gap_1p5()
                .child(control_label(t("library.look.shape"), cx))
                .child(
                    h_flex().w_full().gap_1p5().children(
                        [
                            (
                                CoverShape::Portrait,
                                "look-shape-portrait",
                                "library.look.shape_ratio_portrait",
                            ),
                            (
                                CoverShape::Square,
                                "look-shape-square",
                                "library.look.shape_ratio_square",
                            ),
                            (
                                CoverShape::Banner,
                                "look-shape-banner",
                                "library.look.shape_ratio_banner",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            let selected = tab_state.cover_shape == value;
                            visual_tile(
                                id,
                                t(key),
                                selected,
                                shape_glyph(value, selected, cx),
                                move |_, cx| {
                                    view.update(cx, |this, cx| this.set_cover_shape(value, cx))
                                        .ok();
                                },
                                cx,
                            )
                        }),
                    ),
                )
                .into_any_element(),
        );
        if tab_state.cover_shape == CoverShape::Portrait {
            style_card.push(
                v_flex()
                    .gap_1()
                    .child(control_label(t("library.look.fit"), cx))
                    .child(segmented_bar(
                        [
                            (CoverFit::Crop, "look-fit-crop", "library.look.fit_crop"),
                            (CoverFit::Whole, "look-fit-whole", "library.look.fit_whole"),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let selected = ui.cover_fit == value;
                            Segment::new(id, t(key), selected, move |cx| {
                                persist_ui(cx, move |u| u.cover_fit = value);
                            })
                            .with_leading(fit_glyph(value, selected, cx))
                        }),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
    }
    let corners_and_hover = h_flex()
        .w_full()
        .items_start()
        .gap_2()
        .child(div().flex_1().min_w_0().child(corners_control(ui, cx)))
        .child(
            v_flex()
                .w(rems(8.2))
                .flex_shrink_0()
                .gap_1p5()
                .child(control_label(t("library.look.hover"), cx))
                .child(
                    h_flex().w_full().gap_1p5().children(
                        [
                            (
                                CoverHover::Lift,
                                "look-hover-lift",
                                "library.look.hover_lift",
                            ),
                            (
                                CoverHover::Outline,
                                "look-hover-outline",
                                "library.look.hover_outline",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let selected = ui.cover_hover == value;
                            visual_tile(
                                id,
                                t(key),
                                selected,
                                hover_glyph(value, selected, cx),
                                move |_, cx| persist_ui(cx, move |u| u.cover_hover = value),
                                cx,
                            )
                        }),
                    ),
                ),
        )
        .into_any_element();
    style_card.push(corners_and_hover);
    vec![
        surface_card(style_card, cx),
        v_flex()
            .w_full()
            .gap_1p5()
            .child(control_label(t("library.look.on_covers"), cx))
            .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
            .into_any_element(),
    ]
}
