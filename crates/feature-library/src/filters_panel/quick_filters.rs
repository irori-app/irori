//! Tabs (`Filters` | `Sort & Group`), symmetrical top quick filters (`Install
//! state` in equal thirds + 50/50 `Favorites` / `Works offline`), compact
//! `Hidden` row, and global popover `Reset` footer.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px, rems,
};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::theme::UiColors;

use super::FilterModel;
use super::widgets::{active_accent, filter_chip, filter_chip_with_leading};
use crate::filter::{Grouping, HiddenMode, InstallFilter, ViewFilter};
use crate::view::look::{Segment, segmented_bar};

/// Active tab inside the Filters & Sort popover.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum FiltersTab {
    #[default]
    Filters,
    Organize,
}

/// Keep the filter count and grouping indicator visible on both tabs.
pub(super) fn render_tabs(
    active: FiltersTab,
    active_filters: usize,
    has_grouping: bool,
    on_select: impl Fn(FiltersTab, &mut App) + 'static + Clone,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let active_fg = active_accent(cx);
    let mono = cx.theme().mono_font_family.clone();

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

    segmented_bar(
        tabs.into_iter().map(|(tab, id, icon, label)| {
            let on_select = on_select.clone();
            let mono = mono.clone();
            let trailing = if tab == FiltersTab::Filters && active_filters > 0 {
                Some(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py(px(1.))
                        .rounded_full()
                        .bg(c.primary.opacity(0.18))
                        .font_family(mono)
                        .text_size(rems(0.68))
                        .font_semibold()
                        .text_color(active_fg)
                        .child(active_filters.to_string())
                        .into_any_element(),
                )
            } else if tab == FiltersTab::Organize && has_grouping {
                Some(
                    div()
                        .flex_none()
                        .size(px(6.))
                        .rounded_full()
                        .bg(c.primary)
                        .into_any_element(),
                )
            } else {
                None
            };
            Segment::new(id, label, active == tab, move |cx| on_select(tab, cx))
                .with_plain_icon(Some(icon))
                .with_trailing(trailing)
        }),
        cx,
    )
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
            "library.filters.install.all",
        ),
        (
            InstallFilter::Installed,
            IconName::Check,
            "library.filters.install.installed",
        ),
        (
            InstallFilter::NotInstalled,
            IconName::Download,
            "library.filters.install.not_installed",
        ),
    ];
    type QuickToggleSpec = (
        &'static str,
        IconName,
        &'static str,
        bool,
        bool,
        fn(&mut ViewFilter),
    );
    let quick: [QuickToggleSpec; 3] = [
        (
            "filter-quick-favourites",
            IconName::Star,
            "library.filters.favourites",
            f.favourites_only,
            true,
            |f| f.favourites_only = !f.favourites_only,
        ),
        (
            "filter-quick-offline",
            IconName::WifiOff,
            "library.filters.offline",
            f.offline_only,
            true,
            |f| f.offline_only = !f.offline_only,
        ),
        (
            "filter-quick-updates",
            IconName::CircleArrowDown,
            "library.filters.updates",
            f.updates_only,
            has_updates || f.updates_only,
            |f| f.updates_only = !f.updates_only,
        ),
    ];

    v_flex()
        .w_full()
        .min_w_0()
        .py_0p5()
        .gap_2()
        .child(segmented_bar(
            installs
                .into_iter()
                .enumerate()
                .map(|(ix, (v, icon, key))| {
                    let m = model.clone();
                    Segment::new(format!("install-{ix}"), t(key), f.install == v, move |cx| {
                        m.update(cx, |m, cx| m.update(move |f| f.install = v, cx));
                    })
                    .with_plain_icon(Some(icon))
                }),
            cx,
        ))
        .child(
            h_flex()
                .debug_selector(|| "library-filters-quick".into())
                .w_full()
                .min_w_0()
                .gap_1p5()
                .children(quick.into_iter().filter(|q| q.4).map(
                    |(id, icon, key, selected, _, toggle)| {
                        let m = model.clone();
                        filter_chip_with_leading(
                            id,
                            Some(Icon::new(icon).xsmall().flex_shrink_0().into_any_element()),
                            t(key),
                            selected,
                            true,
                            move |_, cx| m.update(cx, |m, cx| m.update(toggle, cx)),
                            cx,
                        )
                    },
                )),
        )
        .into_any_element()
}

/// Push conditional one-click quick pills (`Hide missing`, `cnc-ddraw`) into
/// the `Filter by` grid only when relevant games exist or the filter is active.
pub(super) fn push_conditional_facet_pills(
    pills: &mut Vec<AnyElement>,
    model: &Entity<FilterModel>,
    f: &ViewFilter,
    has_missing: bool,
    has_cnc_ddraw: bool,
    cx: &App,
) {
    if has_missing || f.hide_unavailable {
        let m = model.clone();
        pills.push(filter_chip(
            "filter-quick-hide-missing",
            Some(IconName::TriangleAlert),
            t("library.filters.hide_missing"),
            f.hide_unavailable,
            move |_, cx| {
                m.update(cx, |m, cx| {
                    m.update(|f| f.hide_unavailable = !f.hide_unavailable, cx)
                });
            },
            cx,
        ));
    }
    if has_cnc_ddraw || f.cnc_ddraw_only {
        let m = model.clone();
        pills.push(filter_chip(
            "filter-quick-cnc-ddraw",
            Some(IconName::Layers),
            t("library.filters.cnc_ddraw"),
            f.cnc_ddraw_only,
            move |_, cx| {
                m.update(cx, |m, cx| {
                    m.update(|f| f.cnc_ddraw_only = !f.cnc_ddraw_only, cx)
                });
            },
            cx,
        ));
    }
}

/// Compact 1-row hidden games control: `Hidden` on the left, equal-thirds
/// `Hide | Show | Only` pill rail + height-matched circular PIN button on the right.
pub(super) fn render_hidden(model: &Entity<FilterModel>, f: &ViewFilter, cx: &App) -> AnyElement {
    use irori_ui_dialogs::hidden_lock;
    let locked = hidden_lock::locked(cx);
    let pin_set = hidden_lock::pin_set(cx);
    let shown = if locked { HiddenMode::Hide } else { f.hidden };
    let hidden = [
        (HiddenMode::Hide, t("library.filters.hidden.hide")),
        (HiddenMode::Show, t("library.filters.hidden.show")),
        (HiddenMode::Only, t("library.filters.hidden.only_short")),
    ];
    let c = UiColors::of(cx);
    let idle_bg = c.secondary.opacity(0.45);
    let model = model.clone();

    let hover_bg = irori_ui::surface::hover_wash(cx);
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
                .border_color(c.hairline)
                .text_color(c.muted)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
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
                .text_color(c.muted)
                .child(Icon::new(IconName::EyeOff).xsmall())
                .child(t("library.filters.hidden.short")),
        )
        .child(
            h_flex()
                .items_center()
                .gap_1p5()
                .flex_shrink_0()
                .child(div().w(rems(12.25)).child(segmented_bar(
                    hidden.into_iter().enumerate().map(|(ix, (v, label))| {
                        let model = model.clone();
                        Segment::with_window(
                            format!("hidden-{ix}"),
                            label,
                            shown == v,
                            move |window, cx| {
                                crate::apply_hidden_mode(model.clone(), v, window, cx)
                            },
                        )
                        .with_plain_icon(
                            (locked && v != HiddenMode::Hide).then_some(IconName::Lock),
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

/// Summary parts for active sort order and optional grouping ("Sorted by …", "Grouped by …").
pub(crate) fn organize_summary(f: &ViewFilter) -> Vec<String> {
    let order = crate::i18n::sort_summary_label(f.sort, f.score_provider);
    let mut parts =
        vec![t_args("library.toolbar.filters_sort_summary", &[("order", &order)]).to_string()];
    if f.group != Grouping::None {
        parts.push(
            t_args(
                "library.toolbar.filters_group_summary",
                &[("group", &f.group.label())],
            )
            .to_string(),
        );
    }
    parts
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
            parts.extend(organize_summary(f));
        }
        SharedString::from(parts.join(" · "))
    };

    let model = model.clone();
    let summary = status_text.clone();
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
                .id("filter-summary")
                .tooltip(move |w, cx| Tooltip::new(summary.clone()).build(w, cx))
                .child(status_text),
        )
        .child(irori_ui::components::CapsuleBtn {
            debug_id: Some("filter-reset".into()),
            icon: Some(IconName::RotateCcw),
            tooltip: Some(t("library.filters.reset_all")),
            disabled,
            on_click: Some(Box::new(move |_, _, cx| {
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
            })),
            ..irori_ui::components::CapsuleBtn::outline(
                "filter-reset",
                t("library.filters.reset_short"),
            )
        })
        .into_any_element()
}
