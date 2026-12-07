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
    CoverCaption, CoverCorners, CoverFit, CoverHover, CoverShape, Density, FocusCoverSize,
    LibraryBackground, LibraryLayout, ListRowSize, Translucency, UiPrefs,
};
use irori_ui::i18n::t;

use super::{
    Segment, TabLookState, control_label, offers_background, persist_top_section, segmented_bar,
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

fn density_control(ui: &UiPrefs, cx: &App) -> AnyElement {
    v_flex()
        .gap_1()
        .child(control_label(t("library.look.density"), cx))
        .child(segmented_bar(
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
        ))
        .into_any_element()
}

fn caption_control(current: CoverCaption, for_focus: bool, cx: &App) -> AnyElement {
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
        .gap_1()
        .child(control_label(t("library.look.under_covers"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key)| {
                Segment::new(id, t(key), current == value, move |cx| {
                    persist_ui(cx, move |u| {
                        if for_focus {
                            u.library_focus_cover_caption = Some(value);
                        } else {
                            u.cover_caption = value;
                        }
                    });
                })
            }),
            cx,
        ))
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
        .gap_1()
        .child(control_label(t("library.look.corners"), cx))
        .child(segmented_bar(
            items.into_iter().map(|(value, id, key)| {
                Segment::new(id, t(key), corners == value, move |cx| {
                    persist_ui(cx, move |u| u.cover_corners = value);
                })
            }),
            cx,
        ))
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
    let mut items = match layout {
        LibraryLayout::Grid => {
            let px_readout = format!("{} px", (tab_state.tile_rem * rem_px).round() as u32);
            vec![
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
                                            .accessibility_label(t("library.toolbar.tile_size"))
                                            .w_full(),
                                    ),
                            )
                            .child(Icon::new(IconName::Grid2x2).xsmall().text_color(muted)),
                    )
                    .into_any_element(),
                caption_control(ui.cover_caption, false, cx),
                top_section_control(top_section, cx),
                density_control(ui, cx),
                switch_row(
                    "look-open-details",
                    t("library.look.open_details"),
                    ui.library_open_details_on_select,
                    |next, cx| persist_ui(cx, move |u| u.library_open_details_on_select = next),
                    cx,
                ),
            ]
        }
        LibraryLayout::Focus => {
            let focus_size = tab_state.focus_cover_size;
            let focus_columns = ui.library_focus_columns.min(3);
            vec![
                v_flex()
                    .debug_selector(|| "look-section-focus-size".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_size"), cx))
                    .child(segmented_bar(
                        [
                            (
                                FocusCoverSize::Small,
                                "look-focus-small",
                                "library.look.focus_small",
                            ),
                            (
                                FocusCoverSize::Medium,
                                "look-focus-medium",
                                "library.look.focus_medium",
                            ),
                            (
                                FocusCoverSize::Large,
                                "look-focus-large",
                                "library.look.focus_large",
                            ),
                        ]
                        .into_iter()
                        .map(|(value, id, key)| {
                            let view = view.clone();
                            Segment::new(id, t(key), focus_size == value, move |cx| {
                                view.update(cx, |this, cx| this.set_focus_cover_size(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
                    .debug_selector(|| "look-section-focus-columns".into())
                    .gap_1()
                    .child(control_label(t("library.look.focus_columns"), cx))
                    .child(segmented_bar(
                        [
                            (
                                0u32,
                                "look-focus-cols-auto",
                                t("library.look.focus_columns_auto"),
                            ),
                            (1, "look-focus-cols-1", SharedString::from("1")),
                            (2, "look-focus-cols-2", SharedString::from("2")),
                            (3, "look-focus-cols-3", SharedString::from("3")),
                        ]
                        .into_iter()
                        .map(|(value, id, label)| {
                            let view = view.clone();
                            Segment::new(id, label, focus_columns == value, move |cx| {
                                view.update(cx, |this, cx| {
                                    this.set_focus_columns(value as usize, cx)
                                })
                                .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                caption_control(ui.focus_cover_caption(), true, cx),
                density_control(ui, cx),
            ]
        }
        LibraryLayout::List => {
            let row_size = tab_state.list_row_size;
            let cols = ui.library_list_columns;
            vec![
                v_flex()
                    .debug_selector(|| "look-section-row-size".into())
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
                            Segment::new(id, t(key), row_size == value, move |cx| {
                                view.update(cx, |this, cx| this.set_list_row_size(value, cx))
                                    .ok();
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
                v_flex()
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
                                        u.library_list_columns.store = !u.library_list_columns.store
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
                                        u.library_list_columns.size = !u.library_list_columns.size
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
                                        u.library_list_columns.score = !u.library_list_columns.score
                                    })
                                },
                                cx,
                            )),
                    )
                    .into_any_element(),
                top_section_control(top_section, cx),
            ]
        }
    };
    items.push(switch_row(
        "look-group-copies",
        t("library.look.group_copies"),
        ui.group_copies,
        |next, cx| persist_ui(cx, move |u| u.group_copies = next),
        cx,
    ));
    items
}

/// Tab 2 (`Cards`): cover shape, fit, corners, hover feel, and cover overlay badges.
pub(super) fn build_cards_tab(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let mut items = Vec::new();
    if layout == LibraryLayout::Grid {
        items.push(
            v_flex()
                .gap_1()
                .child(control_label(t("library.look.shape"), cx))
                .child(segmented_bar(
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
                        Segment::new(id, t(key), tab_state.cover_shape == value, move |cx| {
                            view.update(cx, |this, cx| this.set_cover_shape(value, cx))
                                .ok();
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
        );
        if tab_state.cover_shape == CoverShape::Portrait {
            items.push(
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
                            Segment::new(id, t(key), ui.cover_fit == value, move |cx| {
                                persist_ui(cx, move |u| u.cover_fit = value);
                            })
                        }),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
    }
    items.push(corners_control(ui, cx));
    items.push(
        v_flex()
            .gap_1()
            .child(control_label(t("library.look.hover"), cx))
            .child(segmented_bar(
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
                    Segment::new(id, t(key), ui.cover_hover == value, move |cx| {
                        persist_ui(cx, move |u| u.cover_hover = value);
                    })
                }),
                cx,
            ))
            .into_any_element(),
    );
    items.push(
        v_flex()
            .gap_1()
            .child(control_label(t("library.look.on_covers"), cx))
            .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
            .into_any_element(),
    );
    items
}

/// Tab 3 (`Backdrop`): ambient library art, intensity, darkening, and window glass.
pub(super) fn build_backdrop_tab(ui: &UiPrefs, cx: &App) -> Vec<AnyElement> {
    let bg_items: [(LibraryBackground, &'static str, &'static str); 3] = [
        (
            LibraryBackground::None,
            "look-bg-none",
            "library.look.background_none",
        ),
        (
            LibraryBackground::GameArt,
            "look-bg-art",
            "library.look.background_art",
        ),
        (
            LibraryBackground::Picture,
            "look-bg-picture",
            "library.look.background_picture",
        ),
    ];
    let mut items = vec![
        v_flex()
            .debug_selector(|| "look-section-background".into())
            .gap_1()
            .child(control_label(t("library.look.background"), cx))
            .child(segmented_bar(
                bg_items
                    .into_iter()
                    .filter(|&(value, _, _)| offers_background(ui, value))
                    .map(|(value, id, key)| {
                        Segment::new(id, t(key), ui.library_background == value, move |cx| {
                            persist_ui(cx, move |u| u.library_background = value);
                        })
                    }),
                cx,
            ))
            .into_any_element(),
    ];
    if ui.library_background != LibraryBackground::None {
        let strength = ui.library_background_strength;
        let dim = ui.library_background_dim;
        items.push(
            v_flex()
                .gap_1()
                .child(control_label(t("library.look.bg_strength"), cx))
                .child(segmented_bar(
                    [
                        (35u32, "look-bg-str-35", "35%"),
                        (55, "look-bg-str-55", "55%"),
                        (70, "look-bg-str-70", "70%"),
                        (100, "look-bg-str-100", "100%"),
                    ]
                    .into_iter()
                    .map(|(val, id, lbl)| {
                        let active = (strength as i32 - val as i32).abs() <= 10;
                        Segment::new(id, lbl.into(), active, move |cx| {
                            persist_ui(cx, move |u| u.library_background_strength = val);
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
        );
        items.push(
            v_flex()
                .gap_1()
                .child(control_label(t("library.look.bg_dim"), cx))
                .child(segmented_bar(
                    [
                        (0u32, "look-bg-dim-0", "0%"),
                        (20, "look-bg-dim-20", "20%"),
                        (40, "look-bg-dim-40", "40%"),
                        (65, "look-bg-dim-65", "65%"),
                    ]
                    .into_iter()
                    .map(|(val, id, lbl)| {
                        let active = (dim as i32 - val as i32).abs() <= 10;
                        Segment::new(id, lbl.into(), active, move |cx| {
                            persist_ui(cx, move |u| u.library_background_dim = val);
                        })
                    }),
                    cx,
                ))
                .into_any_element(),
        );
    }
    items.push(
        v_flex()
            .gap_1()
            .child(control_label(t("library.look.window_glass"), cx))
            .child(segmented_bar(
                [
                    (
                        Translucency::Auto,
                        "look-panel-auto",
                        "library.look.panels_auto",
                    ),
                    (
                        Translucency::Off,
                        "look-panel-solid",
                        "library.look.panels_solid",
                    ),
                    (
                        Translucency::Subtle,
                        "look-panel-subtle",
                        "library.look.panels_subtle",
                    ),
                    (
                        Translucency::Strong,
                        "look-panel-strong",
                        "library.look.panels_strong",
                    ),
                ]
                .into_iter()
                .map(|(value, id, key)| {
                    Segment::new(id, t(key), ui.translucency == value, move |cx| {
                        persist_ui(cx, move |u| u.translucency = value);
                    })
                }),
                cx,
            ))
            .into_any_element(),
    );
    items
}
