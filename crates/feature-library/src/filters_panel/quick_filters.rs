//! Tabs (`Filters` | `Sort & Group`), symmetrical top quick filters (`Install
//! state` in equal thirds + 50/50 `Favorites` / `Works offline`), compact
//! `Hidden` row, and global popover `Reset` footer.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems, transparent_black,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;

use super::FilterModel;
use super::widgets::{
    FilterSegment, active_accent, filter_chip_with_leading, segmented_filter_bar,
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
/// View popover's tab language.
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

/// Top block: equal-thirds `Install state` rail (`All` · `Installed` · `Not
/// installed`) paired with full-width 50/50 quick pills (`Favorites`,
/// `Works offline`, and `Has updates` when updates exist or the toggle is active).
pub(super) fn render_install_and_quick(
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    has_updates: bool,
    cx: &App,
) -> AnyElement {
    let installs = [
        (
            InstallFilter::Any,
            IconName::LayoutGrid,
            t("library.filters.install.all"),
        ),
        (
            InstallFilter::Installed,
            IconName::Check,
            t("library.filters.install.installed"),
        ),
        (
            InstallFilter::NotInstalled,
            IconName::Download,
            t("library.filters.install.not_installed"),
        ),
    ];
    let install_model = model.clone();
    let fav_m = model.clone();
    let off_m = model.clone();
    let upd_m = model.clone();
    let show_updates = has_updates || f.updates_only;

    v_flex()
        .w_full()
        .min_w_0()
        .py_0p5()
        .gap_2()
        .child(segmented_filter_bar(
            installs
                .into_iter()
                .enumerate()
                .map(|(ix, (v, icon, label))| {
                    let m = install_model.clone();
                    FilterSegment::new(
                        SharedString::from(format!("install-{ix}")),
                        Some(icon),
                        label,
                        f.install == v,
                        move |_, cx| {
                            m.update(cx, |m, cx| m.update(move |f| f.install = v, cx));
                        },
                    )
                }),
            cx,
        ))
        .child(
            h_flex()
                .debug_selector(|| "library-filters-quick".into())
                .w_full()
                .min_w_0()
                .gap_1p5()
                .child(filter_chip_with_leading(
                    "filter-quick-favourites",
                    Some(
                        Icon::new(IconName::Star)
                            .xsmall()
                            .flex_shrink_0()
                            .into_any_element(),
                    ),
                    t("library.filters.favourites"),
                    f.favourites_only,
                    true,
                    move |_, cx| {
                        fav_m.update(cx, |m, cx| {
                            m.update(|f| f.favourites_only = !f.favourites_only, cx)
                        });
                    },
                    cx,
                ))
                .child(filter_chip_with_leading(
                    "filter-quick-offline",
                    Some(
                        Icon::new(IconName::WifiOff)
                            .xsmall()
                            .flex_shrink_0()
                            .into_any_element(),
                    ),
                    t("library.filters.offline"),
                    f.offline_only,
                    true,
                    move |_, cx| {
                        off_m.update(cx, |m, cx| {
                            m.update(|f| f.offline_only = !f.offline_only, cx)
                        });
                    },
                    cx,
                ))
                .when(show_updates, |row| {
                    row.child(filter_chip_with_leading(
                        "filter-quick-updates",
                        Some(
                            Icon::new(IconName::CircleArrowDown)
                                .xsmall()
                                .flex_shrink_0()
                                .into_any_element(),
                        ),
                        t("library.filters.updates"),
                        f.updates_only,
                        true,
                        move |_, cx| {
                            upd_m.update(cx, |m, cx| {
                                m.update(|f| f.updates_only = !f.updates_only, cx)
                            });
                        },
                        cx,
                    ))
                }),
        )
        .into_any_element()
}

/// Compact 1-row hidden games control: `Hidden` on the left, equal-thirds
/// `Hide | Show | Only` pill rail + height-matched circular PIN button on the right.
pub(super) fn render_hidden(model: &Entity<FilterModel>, f: &ViewFilter, cx: &App) -> AnyElement {
    use irori_ui::hidden_lock;
    let locked = hidden_lock::locked(cx);
    let pin_set = hidden_lock::pin_set(cx);
    let shown = if locked { HiddenMode::Hide } else { f.hidden };
    let hidden = [
        (HiddenMode::Hide, t("library.filters.hidden.hide")),
        (HiddenMode::Show, t("library.filters.hidden.show")),
        (HiddenMode::Only, t("library.filters.hidden.only_short")),
    ];
    let theme = cx.theme();
    let fg = theme.foreground;
    let muted = theme.muted_foreground;
    let hairline = irori_ui::surface::hairline_color(cx);
    let idle_bg = theme.secondary.opacity(0.45);
    let hover_bg = irori_ui::surface::hover_wash(cx);
    let model = model.clone();

    type CircleClick = Box<dyn Fn(&mut gpui_kit::Window, &mut App)>;
    let circle_action =
        |id: &'static str, icon: IconName, tip: SharedString, on_click: CircleClick| {
            h_flex()
                .id(id)
                .debug_selector(move || id.into())
                .keyboard_focusable(cx)
                .flex_shrink_0()
                .size(rems(1.9))
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(idle_bg)
                .border_1()
                .border_color(hairline)
                .text_color(muted)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(fg))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .child(Icon::new(icon).xsmall())
                .on_click(move |_, window, cx| on_click(window, cx))
        };

    h_flex()
        .w_full()
        .min_w_0()
        .py_0p5()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .text_xs()
                .font_semibold()
                .text_color(muted)
                .child(Icon::new(IconName::EyeOff).xsmall())
                .child(t("library.filters.hidden.short")),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .child(div().w(rems(12.25)).child(segmented_filter_bar(
                    hidden.into_iter().enumerate().map(|(ix, (v, label))| {
                        let model = model.clone();
                        FilterSegment::new(
                            SharedString::from(format!("hidden-{ix}")),
                            (locked && v != HiddenMode::Hide).then_some(IconName::Lock),
                            label,
                            shown == v,
                            move |window, cx| {
                                crate::apply_hidden_mode(model.clone(), v, window, cx)
                            },
                        )
                    }),
                    cx,
                )))
                .when(pin_set && !locked, |row| {
                    row.child(circle_action(
                        "hidden-lock",
                        IconName::Lock,
                        t("library.filters.hidden.lock"),
                        Box::new(|_, cx| hidden_lock::lock(cx)),
                    ))
                })
                .when(!locked, |row| {
                    row.child(circle_action(
                        "hidden-pin",
                        IconName::KeyRound,
                        if pin_set {
                            t("library.filters.hidden.change_pin")
                        } else {
                            t("library.filters.hidden.set_pin")
                        },
                        Box::new(hidden_lock::open_pin_dialog),
                    ))
                }),
        )
        .into_any_element()
}

/// Unified global footer bar for the Filters & Sort popover: summarizes both
/// active filters and custom sorting/grouping, and resets everything in one click.
pub(super) fn render_footer(
    f: &ViewFilter,
    model: &Entity<FilterModel>,
    on_reset: impl Fn(&mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let active_count = f.active_count();
    let custom_organize = f.has_custom_organize();
    let disabled = active_count == 0 && !custom_organize;

    let status_text: SharedString = if disabled {
        t("library.filters.active_none")
    } else {
        let mut parts: Vec<String> = Vec::new();
        if active_count > 0 {
            parts.push(match active_count {
                1 => t("library.filters.active_one").to_string(),
                n => {
                    t_args("library.filters.active_other", &[("count", &n.to_string())]).to_string()
                }
            });
        }
        if custom_organize {
            let order = crate::i18n::sort_summary_label(f.sort, f.score_provider);
            parts.push(
                t_args("library.toolbar.filters_sort_summary", &[("order", &order)]).to_string(),
            );
            if f.group != Grouping::None {
                parts.push(
                    t_args(
                        "library.toolbar.filters_group_summary",
                        &[("group", &f.group.label())],
                    )
                    .to_string(),
                );
            }
        }
        SharedString::from(parts.join(" · "))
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
            Button::new("filter-reset")
                .debug_selector(|| "filter-reset".into())
                .small()
                .outline()
                .rounded_full()
                .icon(IconName::RotateCcw)
                .label(t("library.filters.reset_short"))
                .tooltip(t("library.filters.reset_all"))
                .disabled(disabled)
                .on_click(move |_, _, cx| {
                    model.update(cx, |m, cx| {
                        m.update(
                            |f| {
                                f.reset_filters();
                                f.reset_organize();
                            },
                            cx,
                        );
                    });
                    on_reset(cx);
                }),
        )
        .into_any_element()
}
