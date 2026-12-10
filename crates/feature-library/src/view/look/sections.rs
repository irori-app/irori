//! Tab bodies (`Layout`, `Cards`, `Backdrop`) for Irori's original Display studio popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::slider::{Slider, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, WeakEntity, div,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverCaption, CoverCorners, CoverFit, CoverHover, CoverShape, Density, LibraryLayout,
    ListRowSize, UiPrefs,
};
use irori_ui::i18n::t;

use super::previews::{
    caption_glyph, corners_glyph, grid_glyph, hover_glyph, inline_segmented_row, list_glyph,
    shape_glyph, visual_tile,
};
use super::{
    Segment, TabLookState, control_label, persist_top_section, segmented_bar, surface_card,
    toggle_pill,
};
use crate::view::{LibraryView, persist_ui};

/// Inline label + switch toggle row.
pub(super) fn switch_row(
    id: &'static str,
    label: SharedString,
    checked: bool,
    on_toggle: impl Fn(bool, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .py_0p5()
        .child(
            div()
                .text_xs()
                .font_medium()
                .text_color(cx.theme().foreground)
                .min_w_0()
                .truncate()
                .child(label),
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
    let selected = match current {
        LibraryTopSection::RecentlyPlayedInstalled => LibraryTopSection::RecentlyPlayed,
        other => other,
    };
    let items: [(LibraryTopSection, &'static str, &'static str); 3] = [
        (
            LibraryTopSection::RecentlyPlayed,
            "look-top-recent",
            "library.look.top_recent",
        ),
        (
            LibraryTopSection::Favourites,
            "look-top-favourites",
            "library.look.top_favourites",
        ),
        (
            LibraryTopSection::Disabled,
            "look-top-none",
            "library.look.top_none",
        ),
    ];
    v_flex()
        .gap_1()
        .child(control_label(t("library.look.top_of_page"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key)| {
                Segment::new(id, t(key), selected == value, move |cx| {
                    persist_top_section(cx, value);
                })
            }),
            cx,
        ))
        .into_any_element()
}

pub(super) fn density_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    inline_segmented_row(
        t("library.look.density"),
        [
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
        ]
        .into_iter()
        .map(|(value, id, key)| {
            Segment::new(id, t(key), ui.density == value, move |cx| {
                persist_ui(cx, move |u| u.density = value);
            })
        }),
        cx,
    )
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
    let mut pills = vec![
        toggle_pill(
            "look-playtime",
            t("library.look.playtime"),
            ui.cover_playtime,
            |cx| persist_ui(cx, |u| u.cover_playtime = !u.cover_playtime),
            cx,
        ),
        toggle_pill(
            "look-star",
            t("library.look.star"),
            ui.cover_favourite,
            |cx| persist_ui(cx, |u| u.cover_favourite = !u.cover_favourite),
            cx,
        ),
        toggle_pill(
            "look-badges",
            t("library.look.badges"),
            ui.show_store_badges,
            |cx| persist_ui(cx, |u| u.show_store_badges = !u.show_store_badges),
            cx,
        ),
    ];
    if ui.show_store_badges {
        pills.push(toggle_pill(
            "look-badges-always",
            t("library.look.badges_always_short"),
            ui.store_badges_always,
            |cx| persist_ui(cx, |u| u.store_badges_always = !u.store_badges_always),
            cx,
        ));
        pills.push(toggle_pill(
            "look-badges-one-store",
            t("library.look.badges_one_store_short"),
            ui.store_badges_one_store,
            |cx| persist_ui(cx, |u| u.store_badges_one_store = !u.store_badges_one_store),
            cx,
        ));
    }
    if include_grid_only {
        pills.push(toggle_pill(
            "look-compat-badges",
            t("library.look.compat_badges"),
            ui.cover_compat_badges,
            |cx| persist_ui(cx, |u| u.cover_compat_badges = !u.cover_compat_badges),
            cx,
        ));
        pills.push(toggle_pill(
            "look-categories",
            t("library.look.categories"),
            ui.cover_categories,
            |cx| persist_ui(cx, |u| u.cover_categories = !u.cover_categories),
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

/// Visual `Grid` | `List` style selector for Browse mode.
fn browse_style_control(
    layout: LibraryLayout,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> AnyElement {
    let grid_view = view.clone();
    let list_view = view.clone();
    let is_grid = layout == LibraryLayout::Grid;
    let is_list = layout == LibraryLayout::List;
    v_flex()
        .debug_selector(|| "look-section-browse-style".into())
        .gap_1p5()
        .child(control_label(t("library.look.view_style"), cx))
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .child(visual_tile(
                    "look-layout-grid",
                    t("library.toolbar.grid"),
                    is_grid,
                    grid_glyph(is_grid, cx),
                    move |window, cx| {
                        grid_view
                            .update(cx, |this, cx| {
                                this.on_show_layout(LibraryLayout::Grid, window, cx)
                            })
                            .ok();
                    },
                    cx,
                ))
                .child(visual_tile(
                    "look-layout-list",
                    t("library.toolbar.list"),
                    is_list,
                    list_glyph(is_list, cx),
                    move |window, cx| {
                        list_view
                            .update(cx, |this, cx| {
                                this.on_show_layout(LibraryLayout::List, window, cx)
                            })
                            .ok();
                    },
                    cx,
                )),
        )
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
    match layout {
        LibraryLayout::Grid => {
            let px_readout = format!("{} px", (tab_state.tile_rem * rem_px).round() as u32);
            vec![
                surface_card(
                    [
                        browse_style_control(layout, view, cx),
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
                                            .text_xs()
                                            .font_family(mono)
                                            .text_color(muted)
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
                surface_card(
                    [
                        switch_row(
                            "look-open-details",
                            t("library.look.open_details"),
                            ui.library_open_details_on_select,
                            |next, cx| {
                                persist_ui(cx, move |u| u.library_open_details_on_select = next)
                            },
                            cx,
                        ),
                        switch_row(
                            "look-group-copies",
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
        LibraryLayout::Focus => {
            let mut focus = super::focus::build_focus_layout_controls(tab_state, ui, view, cx);
            focus.push(surface_card(
                [switch_row(
                    "look-group-copies",
                    t("library.look.group_copies"),
                    ui.group_copies,
                    |next, cx| persist_ui(cx, move |u| u.group_copies = next),
                    cx,
                )],
                cx,
            ));
            focus
        }
        LibraryLayout::List => {
            let row_size = tab_state.list_row_size;
            let cols = ui.library_list_columns;
            vec![
                surface_card(
                    [
                        browse_style_control(layout, view, cx),
                        div()
                            .debug_selector(|| "look-section-row-size".into())
                            .w_full()
                            .child(inline_segmented_row(
                                t("library.look.row_size"),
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
                                    Segment::new(id, t(key), row_size == value, move |cx| {
                                        view.update(cx, |this, cx| {
                                            this.set_list_row_size(value, cx)
                                        })
                                        .ok();
                                    })
                                }),
                                cx,
                            ))
                            .into_any_element(),
                    ],
                    cx,
                ),
                surface_card(
                    [v_flex()
                        .gap_1()
                        .child(control_label(t("library.look.columns"), cx))
                        .child(
                            h_flex()
                                .debug_selector(|| "look-section-columns".into())
                                .w_full()
                                .flex_wrap()
                                .gap_1p5()
                                .child(toggle_pill(
                                    "look-col-store",
                                    t("library.list.store"),
                                    cols.store,
                                    |cx| {
                                        persist_ui(cx, |u| {
                                            u.library_list_columns.store =
                                                !u.library_list_columns.store
                                        })
                                    },
                                    cx,
                                ))
                                .child(toggle_pill(
                                    "look-col-size",
                                    t("library.list.size"),
                                    cols.size,
                                    |cx| {
                                        persist_ui(cx, |u| {
                                            u.library_list_columns.size =
                                                !u.library_list_columns.size
                                        })
                                    },
                                    cx,
                                ))
                                .child(toggle_pill(
                                    "look-col-playtime",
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
                                .child(toggle_pill(
                                    "look-col-last-played",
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
                                .child(toggle_pill(
                                    "look-col-status",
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
                                .child(toggle_pill(
                                    "look-col-compat",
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
                                .child(toggle_pill(
                                    "look-col-score",
                                    t("library.list.score"),
                                    cols.score,
                                    |cx| {
                                        persist_ui(cx, |u| {
                                            u.library_list_columns.score =
                                                !u.library_list_columns.score
                                        })
                                    },
                                    cx,
                                )),
                        )
                        .into_any_element()],
                    cx,
                ),
                surface_card(
                    [
                        top_section_control(top_section, cx),
                        switch_row(
                            "look-group-copies",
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

/// Tab 2 (`Cards`): cover shape, fit, corners, hover feel, and cover overlay badges.
pub(super) fn build_cards_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let mut style_card = Vec::new();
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
                                "library.look.shape_portrait",
                            ),
                            (
                                CoverShape::Square,
                                "look-shape-square",
                                "library.look.shape_square",
                            ),
                            (
                                CoverShape::Banner,
                                "look-shape-banner",
                                "library.look.shape_banner",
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
            style_card.push(inline_segmented_row(
                t("library.look.fit"),
                [
                    (CoverFit::Crop, "look-fit-crop", "library.look.fit_crop"),
                    (CoverFit::Whole, "look-fit-whole", "library.look.fit_whole"),
                ]
                .into_iter()
                .map(|(value, id, key)| {
                    Segment::new(id, t(key), ui.cover_fit == value, move |cx| {
                        persist_ui(cx, move |u| u.cover_fit = value);
                    })
                }),
                cx,
            ));
        }
    }
    style_card.push(corners_control(ui, cx));
    style_card.push(
        v_flex()
            .gap_1p5()
            .child(control_label(t("library.look.hover"), cx))
            .child(
                h_flex().w_full().gap_2().children(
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
            )
            .into_any_element(),
    );
    vec![
        surface_card(style_card, cx),
        surface_card(
            [v_flex()
                .gap_1()
                .child(control_label(t("library.look.on_covers"), cx))
                .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
                .into_any_element()],
            cx,
        ),
    ]
}
