//! Tabs (`Filters` | `Sort & Group`) and quick-filter sections (`Show only`,
//! `Game mode`, `Controller`, `Release year`) for the library Filters popover.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems, transparent_black,
};
use irori_core::{ControllerSupport, GameMode, InstallPlatform};
use irori_services::LibrarySnapshot;
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::FilterModel;
use super::widgets::{
    FilterSegment, active_accent, collapsible_section_header, filter_card, filter_chip, section,
    segmented_filter_bar,
};
use crate::filter::{Grouping, HiddenMode, InstallFilter, ViewFilter};

/// Active tab inside the Filters & Sort popover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum FiltersTab {
    #[default]
    Filters,
    Organize,
}

/// Editorial underlined tab strip (`Filters` | `Sort & Group`) matching the
/// Display studio popover's tab language.
pub(super) fn render_tabs(
    active: FiltersTab,
    active_filters: usize,
    has_grouping: bool,
    on_select: impl Fn(FiltersTab, &mut App) + 'static + Clone,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let primary = theme.primary;
    let active_fg = active_accent(cx);
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let border = irori_ui::surface::hairline_color(cx);
    let mono = theme.mono_font_family.clone();

    let tabs: [(FiltersTab, &'static str, IconName, SharedString); 2] = [
        (
            FiltersTab::Filters,
            "filters-tab-filters",
            IconName::ListFilter,
            t("library.filters.tab.filters"),
        ),
        (
            FiltersTab::Organize,
            "filters-tab-sort",
            IconName::SlidersHorizontal,
            t("library.filters.tab.organize"),
        ),
    ];

    h_flex()
        .w_full()
        .gap_1()
        .border_b_1()
        .border_color(border)
        .children(tabs.into_iter().map(|(tab, id, icon, label)| {
            let selected = active == tab;
            let on_select = on_select.clone();
            let mono = mono.clone();
            let badge = (tab == FiltersTab::Filters && active_filters > 0).then(|| {
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py(px(1.))
                    .rounded_full()
                    .bg(primary.opacity(0.18))
                    .font_family(mono)
                    .text_size(rems(0.68))
                    .font_semibold()
                    .text_color(active_fg)
                    .child(active_filters.to_string())
            });
            let group_dot = (tab == FiltersTab::Organize && has_grouping)
                .then(|| div().flex_none().size(px(6.)).rounded_full().bg(primary));
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .justify_center()
                .items_center()
                .gap_1p5()
                .pb_2()
                .pt_1()
                .border_b_2()
                .cursor_pointer()
                .keyboard_focusable(cx)
                .text_xs()
                .when(selected, |el| {
                    el.border_color(primary).text_color(fg).font_semibold()
                })
                .when(!selected, |el| {
                    el.border_color(transparent_black())
                        .text_color(muted)
                        .hover(move |s| s.text_color(fg))
                })
                .child(Icon::new(icon).xsmall().flex_shrink_0())
                .child(div().truncate().child(label))
                .children(badge)
                .children(group_dot)
                .on_click(move |_, _, cx| on_select(tab, cx))
        }))
        .into_any_element()
}

/// Collapsible extra boolean filters (`Favourites`, `Works offline`,
/// `No 3rd-party launcher`, plus `Has updates` and `Hide missing` only when
/// relevant games exist or the toggle is already active).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_more_filters(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    has_updates: bool,
    has_missing: bool,
    expanded: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let fav_m = model.clone();
    let upd_m = model.clone();
    let off_m = model.clone();
    let miss_m = model.clone();
    let third_m = model.clone();

    let show_updates = has_updates || f.updates_only;
    let show_missing = has_missing || f.hide_unavailable;
    let active_count = usize::from(f.favourites_only)
        + usize::from(f.updates_only)
        + usize::from(f.offline_only)
        + usize::from(f.hide_unavailable)
        + usize::from(f.hide_third_party);

    v_flex()
        .w_full()
        .min_w_0()
        .gap_2()
        .child(collapsible_section_header(
            "filter-section-more",
            t("library.filters.section.more_filters"),
            active_count,
            expanded,
            on_toggle,
            cx,
        ))
        .when(expanded, |el| {
            el.child(
                h_flex()
                    .debug_selector(|| "library-filters-more".into())
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .gap_1p5()
                    .child(filter_chip(
                        "filter-quick-favourites",
                        Some(IconName::Star),
                        t("library.filters.favourites"),
                        f.favourites_only,
                        move |_, cx| {
                            fav_m.update(cx, |m, cx| {
                                m.update(|f| f.favourites_only = !f.favourites_only, cx)
                            });
                        },
                        cx,
                    ))
                    .when(show_updates, |row| {
                        row.child(filter_chip(
                            "filter-quick-updates",
                            Some(IconName::CircleArrowDown),
                            t("library.filters.updates"),
                            f.updates_only,
                            move |_, cx| {
                                upd_m.update(cx, |m, cx| {
                                    m.update(|f| f.updates_only = !f.updates_only, cx)
                                });
                            },
                            cx,
                        ))
                    })
                    .child(filter_chip(
                        "filter-quick-offline",
                        Some(IconName::WifiOff),
                        t("library.filters.offline"),
                        f.offline_only,
                        move |_, cx| {
                            off_m.update(cx, |m, cx| {
                                m.update(|f| f.offline_only = !f.offline_only, cx)
                            });
                        },
                        cx,
                    ))
                    .when(show_missing, |row| {
                        row.child(filter_chip(
                            "filter-quick-hide-missing",
                            Some(IconName::TriangleAlert),
                            t("library.filters.hide_missing"),
                            f.hide_unavailable,
                            move |_, cx| {
                                miss_m.update(cx, |m, cx| {
                                    m.update(|f| f.hide_unavailable = !f.hide_unavailable, cx)
                                });
                            },
                            cx,
                        ))
                    })
                    .child(filter_chip(
                        "filter-quick-hide-third-party",
                        Some(IconName::Layers),
                        t("library.filters.hide_third_party"),
                        f.hide_third_party,
                        move |_, cx| {
                            third_m.update(cx, |m, cx| {
                                m.update(|f| f.hide_third_party = !f.hide_third_party, cx)
                            });
                        },
                        cx,
                    )),
            )
        })
        .into_any_element()
}

/// Whether the library has any game carrying controller support metadata.
pub(super) fn library_has_controller_data(library: &LibrarySnapshot) -> bool {
    library
        .games
        .iter()
        .any(|g| library.controller_support(g).is_some())
}

/// Distinct game modes present in the library, in canonical order.
pub(super) fn library_present_modes(library: &LibrarySnapshot) -> Vec<GameMode> {
    const ORDER: [GameMode; 5] = [
        GameMode::Single,
        GameMode::Coop,
        GameMode::Local,
        GameMode::Online,
        GameMode::Mmo,
    ];
    ORDER
        .into_iter()
        .filter(|mode| {
            library
                .games
                .iter()
                .any(|g| library.game_modes(g).contains(mode))
        })
        .collect()
}

/// Collapsible controller support filter (`Any` | `Partial+` | `Full`).
pub(super) fn render_controller(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    has_data: bool,
    expanded: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    if !has_data && f.controller.is_none() {
        return None;
    }
    let active_count = usize::from(f.controller.is_some());
    let options: [(Option<ControllerSupport>, &'static str, SharedString); 3] = [
        (None, "filter-ctrl-any", t("library.filters.platform.any")),
        (
            Some(ControllerSupport::Partial),
            "filter-ctrl-partial",
            t("library.controller.any"),
        ),
        (
            Some(ControllerSupport::Full),
            "filter-ctrl-full",
            t("library.controller.full"),
        ),
    ];
    let model = model.clone();
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(collapsible_section_header(
                "filter-section-controller",
                t("library.filters.section.controller"),
                active_count,
                expanded,
                on_toggle,
                cx,
            ))
            .when(expanded, |el| {
                el.child(segmented_filter_bar(
                    options.into_iter().map(|(val, id, label)| {
                        let m = model.clone();
                        FilterSegment::new(id, None, label, f.controller == val, move |_, cx| {
                            m.update(cx, |m, cx| m.update(move |f| f.controller = val, cx));
                        })
                    }),
                    cx,
                ))
            })
            .into_any_element(),
    )
}

/// Collapsible game-mode multi-select filter (`Single`, `Co-op`, `Local`, `Online`, `MMO`).
pub(super) fn render_game_modes(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    present: &[GameMode],
    expanded: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let mut modes: Vec<GameMode> = present.to_vec();
    for picked in &f.modes {
        if !modes.contains(picked) {
            modes.push(*picked);
        }
    }
    if modes.is_empty() {
        return None;
    }
    let active_count = f.modes.len();
    let model = model.clone();
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(collapsible_section_header(
                "filter-section-modes",
                t("library.filters.section.game_mode"),
                active_count,
                expanded,
                on_toggle,
                cx,
            ))
            .when(expanded, |el| {
                el.child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                    modes.into_iter().map(|mode| {
                        let m = model.clone();
                        filter_chip(
                            SharedString::from(format!("filter-mode-{mode:?}")),
                            Some(IconName::Gamepad2),
                            irori_ui::game_mode::label(mode),
                            f.modes.contains(&mode),
                            move |_, cx| {
                                m.update(cx, |m, cx| {
                                    m.update(
                                        move |f| {
                                            if !f.modes.remove(&mode) {
                                                f.modes.insert(mode);
                                            }
                                        },
                                        cx,
                                    )
                                });
                            },
                            cx,
                        )
                    }),
                ))
            })
            .into_any_element(),
    )
}

/// Collapsible release-year multi-select filter populated from the actual
/// release years present in the library (newest first).
pub(super) fn render_release_years(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    present: &[i32],
    expanded: bool,
    on_toggle: impl Fn(&mut App) + 'static,
    cx: &App,
) -> Option<AnyElement> {
    let mut years: Vec<i32> = present.to_vec();
    for &picked in &f.release_years {
        if !years.contains(&picked) {
            years.push(picked);
        }
    }
    if years.is_empty() {
        return None;
    }
    irori_core::util::sort_by(&mut years, |a, b| b.cmp(a));
    let active_count = f.release_years.len();
    let model = model.clone();
    Some(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(collapsible_section_header(
                "filter-section-release-years",
                t("library.filters.section.release_year"),
                active_count,
                expanded,
                on_toggle,
                cx,
            ))
            .when(expanded, |el| {
                el.child(
                    v_flex().w_full().min_w_0().max_h(rems(8.5)).child(
                        v_flex().flex_1().overflow_hidden().child(
                            div().flex_1().overflow_hidden().child(
                                v_flex()
                                    .id("filter-release-years-scroll")
                                    .size_full()
                                    .overflow_y_scrollbar()
                                    .pr_2()
                                    .child(
                                        h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                                            years.into_iter().map(|year| {
                                                let m = model.clone();
                                                let selected = f.release_years.contains(&year);
                                                filter_chip(
                                                    SharedString::from(format!(
                                                        "release-year-{year}"
                                                    )),
                                                    None,
                                                    year.to_string(),
                                                    selected,
                                                    move |_, cx| {
                                                        m.update(cx, |m, cx| {
                                                            m.update(
                                                                move |f| {
                                                                    if !f
                                                                        .release_years
                                                                        .remove(&year)
                                                                    {
                                                                        f.release_years
                                                                            .insert(year);
                                                                    }
                                                                },
                                                                cx,
                                                            )
                                                        });
                                                    },
                                                    cx,
                                                )
                                            }),
                                        ),
                                    ),
                            ),
                        ),
                    ),
                )
            })
            .into_any_element(),
    )
}

/// Contextual footer bar for the Filters popover: shows active filter count
/// and resets filters on `Filters`, or shows current Sort/Group summary and
/// resets sorting/grouping on `Sort & Group`.
pub(super) fn render_footer(
    active_tab: FiltersTab,
    f: &ViewFilter,
    model: &Entity<FilterModel>,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let active_count = f.active_count();
    let (status_text, btn_id, btn_tooltip, disabled, is_organize) = match active_tab {
        FiltersTab::Filters => {
            let status = match active_count {
                0 => t("library.filters.active_none"),
                1 => t("library.filters.active_one"),
                n => t_args("library.filters.active_other", &[("count", &n.to_string())]),
            };
            (
                status,
                "filter-reset",
                t("library.filters.reset"),
                active_count == 0,
                false,
            )
        }
        FiltersTab::Organize => {
            let order = crate::i18n::sort_summary_label(f.sort, f.score_provider);
            let mut parts = vec![
                t_args("library.toolbar.filters_sort_summary", &[("order", &order)]).to_string(),
            ];
            if f.group != Grouping::None {
                parts.push(
                    t_args(
                        "library.toolbar.filters_group_summary",
                        &[("group", &f.group.label())],
                    )
                    .to_string(),
                );
            }
            (
                SharedString::from(parts.join(" · ")),
                "filter-reset-organize",
                t("library.sort.reset"),
                !f.has_custom_organize(),
                true,
            )
        }
    };
    let model = model.clone();
    h_flex()
        .items_center()
        .justify_between()
        .gap_2()
        .pt_2()
        .border_t_1()
        .border_color(irori_ui::surface::hairline_color(cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(status_text),
        )
        .child(
            Button::new(btn_id)
                .debug_selector(move || btn_id.into())
                .small()
                .ghost()
                .rounded_full()
                .icon(IconName::RotateCcw)
                .label(t("library.filters.reset_short"))
                .tooltip(btn_tooltip)
                .disabled(disabled)
                .on_click(move |_, _, cx| {
                    model.update(cx, |m, cx| {
                        if is_organize {
                            m.update(ViewFilter::reset_organize, cx);
                        } else {
                            m.update(ViewFilter::reset_filters, cx);
                        }
                    });
                }),
        )
        .into_any_element()
}

/// Tonal card grouping `Install state` and `Platform` filters.
pub(super) fn render_install_and_platform(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    has_browser: bool,
    cx: &App,
) -> AnyElement {
    let mut platforms: Vec<(Option<InstallPlatform>, SharedString)> = vec![
        (None, t("library.filters.platform.any")),
        (
            Some(InstallPlatform::Windows),
            InstallPlatform::Windows.label().into(),
        ),
        (
            Some(InstallPlatform::Linux),
            InstallPlatform::Linux.label().into(),
        ),
        (
            Some(InstallPlatform::Mac),
            InstallPlatform::Mac.label().into(),
        ),
    ];
    if has_browser || f.platform == Some(InstallPlatform::Browser) {
        platforms.push((
            Some(InstallPlatform::Browser),
            t("library.platform.browser"),
        ));
    }
    let installs = [
        (InstallFilter::Any, t("library.filters.install.all")),
        (
            InstallFilter::Installed,
            t("library.filters.install.installed"),
        ),
        (
            InstallFilter::NotInstalled,
            t("library.filters.install.not_installed"),
        ),
    ];
    let install_model = model.clone();
    let platform_model = model.clone();
    filter_card(
        [
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .child(section(t("library.filters.section.install"), cx))
                .child(segmented_filter_bar(
                    installs.into_iter().enumerate().map(|(ix, (v, label))| {
                        let m = install_model.clone();
                        FilterSegment::new(
                            SharedString::from(format!("install-{ix}")),
                            None,
                            label,
                            f.install == v,
                            move |_, cx| {
                                m.update(cx, |m, cx| m.update(move |f| f.install = v, cx));
                            },
                        )
                    }),
                    cx,
                ))
                .into_any_element(),
            v_flex()
                .w_full()
                .min_w_0()
                .gap_1p5()
                .child(section(t("library.filters.section.platform"), cx))
                .child(h_flex().w_full().min_w_0().flex_wrap().gap_1p5().children(
                    platforms.into_iter().enumerate().map(|(ix, (p, label))| {
                        let m = platform_model.clone();
                        filter_chip(
                            SharedString::from(format!("platform-{ix}")),
                            None,
                            label,
                            f.platform == p,
                            move |_, cx| {
                                m.update(cx, |m, cx| m.update(move |f| f.platform = p, cx));
                            },
                            cx,
                        )
                    }),
                ))
                .into_any_element(),
        ],
        cx,
    )
}

/// Hide / show / only hidden games, behind the PIN when one is set, and
/// the PIN itself: set it, lock again, or change it.
pub(super) fn render_hidden(model: &Entity<FilterModel>, f: &ViewFilter, cx: &App) -> AnyElement {
    use irori_ui::hidden_lock;
    let locked = hidden_lock::locked(cx);
    let pin_set = hidden_lock::pin_set(cx);
    let shown = if locked { HiddenMode::Hide } else { f.hidden };
    let hidden = [
        (HiddenMode::Hide, t("library.filters.hidden.hide")),
        (HiddenMode::Show, t("library.filters.hidden.show")),
        (HiddenMode::Only, t("library.filters.hidden.only")),
    ];
    let model = model.clone();
    filter_card(
        [
            h_flex()
                .gap_2()
                .justify_between()
                .child(section(t("library.filters.section.hidden"), cx))
                .child(
                    h_flex()
                        .gap_1()
                        .when(pin_set && !locked, |row| {
                            row.child(
                                Button::new("hidden-lock")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Lock)
                                    .label(t("library.filters.hidden.lock"))
                                    .on_click(|_, _, cx| hidden_lock::lock(cx)),
                            )
                        })
                        .when(!locked, |row| {
                            row.child(
                                Button::new("hidden-pin")
                                    .ghost()
                                    .xsmall()
                                    .label(if pin_set {
                                        t("library.filters.hidden.change_pin")
                                    } else {
                                        t("library.filters.hidden.set_pin")
                                    })
                                    .on_click(|_, window, cx| {
                                        hidden_lock::open_pin_dialog(window, cx)
                                    }),
                            )
                        }),
                )
                .into_any_element(),
            segmented_filter_bar(
                hidden.into_iter().enumerate().map(|(ix, (v, label))| {
                    let model = model.clone();
                    FilterSegment::new(
                        SharedString::from(format!("hidden-{ix}")),
                        (locked && v != HiddenMode::Hide).then_some(IconName::Lock),
                        label,
                        shown == v,
                        move |window, cx| crate::apply_hidden_mode(model.clone(), v, window, cx),
                    )
                }),
                cx,
            ),
        ],
        cx,
    )
}
