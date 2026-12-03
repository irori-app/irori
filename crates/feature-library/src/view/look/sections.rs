//! Collapsible accordion sections and visual shape pickers for the Display popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div, px, rems,
};
use irori_core::LibraryTopSection;
use irori_core::settings::{
    CoverCorners, CoverFit, CoverHover, CoverShape, Density, LibraryBackground, LibraryLayout,
    Translucency, UiPrefs,
};
use irori_ui::i18n::t;
use irori_ui::style::KeyboardFocusable as _;

use super::{
    LookAccordion, Segment, TabLookState, active_accent, control_label, offers_background,
    persist_top_section, segmented_bar, toggle_pill,
};
use crate::view::{LibraryView, persist_ui};

/// Inline label + switch toggle row used across Display controls.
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

struct AccordionHeader {
    id: &'static str,
    debug_id: &'static str,
    icon: IconName,
    title: SharedString,
    summary: SharedString,
    expanded: bool,
}

/// Collapsible obsidian accordion card with an icon badge, title, live summary,
/// and chevron header.
fn accordion_card(
    header: AccordionHeader,
    on_toggle: impl Fn(&mut App) + 'static,
    body: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    let AccordionHeader {
        id,
        debug_id,
        icon,
        title,
        summary,
        expanded,
    } = header;
    let theme = cx.theme();
    let border = irori_ui::surface::hairline_color(cx);
    let hover = irori_ui::surface::hover_wash(cx);
    let surface_bg = theme.secondary.opacity(if expanded { 0.36 } else { 0.28 });
    let icon_bg = theme.secondary.opacity(0.65);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;

    v_flex()
        .debug_selector(move || debug_id.into())
        .w_full()
        .rounded(rems(0.65))
        .bg(surface_bg)
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .child(
            h_flex()
                .id(id)
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .px_2p5()
                .py_2()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .hover(move |s| s.bg(hover))
                .on_click(move |_, _, cx| on_toggle(cx))
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .justify_center()
                                .size(rems(1.5))
                                .rounded(rems(0.4))
                                .bg(icon_bg)
                                .text_color(fg)
                                .child(Icon::new(icon).xsmall()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(fg)
                                .truncate()
                                .child(title),
                        ),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .flex_shrink_0()
                        .max_w(rems(11.5))
                        .child(div().text_xs().text_color(muted).truncate().child(summary))
                        .child(
                            Icon::new(if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .xsmall()
                            .text_color(muted)
                            .flex_shrink_0(),
                        ),
                ),
        )
        .when(expanded, |card| {
            card.child(
                v_flex()
                    .w_full()
                    .px_2p5()
                    .pb_2p5()
                    .pt_1()
                    .gap_2p5()
                    .border_t_1()
                    .border_color(border)
                    .children(body),
            )
        })
        .into_any_element()
}

/// Live summary label for the Background accordion header.
fn background_summary(ui: &UiPrefs) -> SharedString {
    match ui.library_background {
        LibraryBackground::None => t("library.look.background_none"),
        LibraryBackground::GameArt => t("library.look.background_art"),
        LibraryBackground::Picture => t("library.look.background_picture"),
    }
}

/// Live summary label for the Covers accordion header (e.g. "2:3 · Rounded · Comfortable").
fn covers_summary(shape: CoverShape, ui: &UiPrefs) -> SharedString {
    let ratio = match shape {
        CoverShape::Portrait => t("library.look.shape_ratio_portrait"),
        CoverShape::Square => t("library.look.shape_ratio_square"),
        CoverShape::Banner => t("library.look.shape_ratio_banner"),
    };
    let corners = match ui.cover_corners {
        CoverCorners::Square => t("library.look.corners_square"),
        CoverCorners::Rounded => t("library.look.corners_rounded"),
        CoverCorners::Round => t("library.look.corners_round"),
    };
    let density = match ui.density {
        Density::Compact => t("library.look.density_compact"),
        Density::Comfortable => t("library.look.density_comfortable"),
        Density::Spacious => t("library.look.density_spacious"),
    };
    SharedString::from(format!("{ratio} · {corners} · {density}"))
}

/// Live summary label for the Panels accordion header.
fn panels_summary(ui: &UiPrefs) -> SharedString {
    match ui.translucency {
        Translucency::Auto => t("library.look.panels_auto"),
        Translucency::Off => t("library.look.panels_solid"),
        Translucency::Subtle => t("library.look.panels_subtle"),
        Translucency::Strong => t("library.look.panels_strong"),
    }
}

/// Proportional visual ratio tiles (2:3, 1:1, 16:9) for the Grid cover shape picker.
fn shape_ratio_tiles(current: CoverShape, view: &WeakEntity<LibraryView>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.36);
    let hover = irori_ui::surface::hover_wash(cx);

    let options: [(CoverShape, &'static str, &'static str, f32, f32); 3] = [
        (
            CoverShape::Portrait,
            "look-shape-portrait",
            "library.look.shape_ratio_portrait",
            14.,
            20.,
        ),
        (
            CoverShape::Square,
            "look-shape-square",
            "library.look.shape_ratio_square",
            18.,
            18.,
        ),
        (
            CoverShape::Banner,
            "look-shape-banner",
            "library.look.shape_ratio_banner",
            28.,
            16.,
        ),
    ];

    h_flex()
        .w_full()
        .gap_1p5()
        .children(options.into_iter().map(|(shape, id, label_key, w, h)| {
            let selected = current == shape;
            let view = view.clone();
            let rect_color = if selected {
                primary.opacity(0.85)
            } else {
                muted.opacity(0.45)
            };
            v_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .gap_1()
                .py_2()
                .rounded(rems(0.55))
                .border_1()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .when(selected, |el| {
                    el.bg(primary.opacity(0.14))
                        .border_color(primary.opacity(0.7))
                        .text_color(active_fg)
                        .font_semibold()
                })
                .when(!selected, |el| {
                    el.bg(idle_bg)
                        .border_color(border)
                        .text_color(muted)
                        .hover(move |s| s.bg(hover).text_color(fg))
                })
                .child(
                    div()
                        .h(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(w)).h(px(h)).rounded(px(3.)).bg(rect_color)),
                )
                .child(div().text_xs().child(t(label_key)))
                .on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| this.set_cover_shape(shape, cx))
                        .ok();
                })
        }))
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

/// Build the collapsible Background, Covers (Grid/Focus), and Panels accordion cards.
pub(super) fn build_accordions(
    layout: LibraryLayout,
    tab_state: &TabLookState,
    ui: &UiPrefs,
    top_section: LibraryTopSection,
    open_section: Option<LookAccordion>,
    view: &WeakEntity<LibraryView>,
    cx: &App,
) -> Vec<AnyElement> {
    let toggle = |target: LookAccordion| {
        let view = view.clone();
        move |cx: &mut App| {
            view.update(cx, |this, cx| {
                this.look_section = if this.look_section == Some(target) {
                    None
                } else {
                    Some(target)
                };
                cx.notify();
            })
            .ok();
        }
    };

    // 1. Background accordion
    let mut bg_body = Vec::new();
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
    bg_body.push(segmented_bar(
        bg_items
            .into_iter()
            .filter(|&(value, _, _)| offers_background(ui, value))
            .map(|(value, id, key)| {
                Segment::new(id, t(key), ui.library_background == value, move |cx| {
                    persist_ui(cx, move |u| u.library_background = value);
                })
            }),
        cx,
    ));
    if ui.library_background != LibraryBackground::None {
        let strength = ui.library_background_strength;
        let dim = ui.library_background_dim;
        bg_body.push(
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
        bg_body.push(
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
    let mut cards = vec![accordion_card(
        AccordionHeader {
            id: "look-accordion-background",
            debug_id: "look-section-background",
            icon: IconName::Image,
            title: t("library.look.background"),
            summary: background_summary(ui),
            expanded: open_section == Some(LookAccordion::Background),
        },
        toggle(LookAccordion::Background),
        bg_body,
        cx,
    )];

    // 2. Covers accordion (Grid and Focus)
    if matches!(layout, LibraryLayout::Grid | LibraryLayout::Focus) {
        let mut covers_body = Vec::new();
        if layout == LibraryLayout::Grid {
            covers_body.push(shape_ratio_tiles(tab_state.cover_shape, view, cx));
        }
        covers_body.push(
            v_flex()
                .gap_1()
                .child(control_label(t("library.look.on_covers"), cx))
                .child(on_covers_pills(ui, layout == LibraryLayout::Grid, cx))
                .into_any_element(),
        );
        if layout == LibraryLayout::Grid && tab_state.cover_shape == CoverShape::Portrait {
            covers_body.push(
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
        covers_body.push(corners_control(ui, cx));
        covers_body.push(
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
                .into_any_element(),
        );
        covers_body.push(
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
        cards.push(accordion_card(
            AccordionHeader {
                id: "look-accordion-covers",
                debug_id: "look-section-covers",
                icon: IconName::LayoutGrid,
                title: t("library.look.section.covers"),
                summary: covers_summary(tab_state.cover_shape, ui),
                expanded: open_section == Some(LookAccordion::Covers),
            },
            toggle(LookAccordion::Covers),
            covers_body,
            cx,
        ));
    }

    // 3. Panels accordion (Translucency + page options)
    let mut panels_body = vec![segmented_bar(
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
    )];
    if layout != LibraryLayout::Focus {
        panels_body.push(top_section_control(top_section, cx));
    }
    if layout == LibraryLayout::Grid {
        panels_body.push(switch_row(
            "look-open-details",
            t("library.look.open_details"),
            ui.library_open_details_on_select,
            |next, cx| persist_ui(cx, move |u| u.library_open_details_on_select = next),
            cx,
        ));
    }
    cards.push(accordion_card(
        AccordionHeader {
            id: "look-accordion-panels",
            debug_id: "look-section-panels",
            icon: IconName::PanelLeft,
            title: t("library.look.section.panels"),
            summary: panels_summary(ui),
            expanded: open_section == Some(LookAccordion::Panels),
        },
        toggle(LookAccordion::Panels),
        panels_body,
        cx,
    ));

    cards
}
