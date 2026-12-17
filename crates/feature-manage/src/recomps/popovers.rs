//! Tactile popover controls for `Stores -> Recomp`:
//! Platforms & filters, semantic-icon Sort, and 3-card wireframe Layout.

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::{Popover, PopoverState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, WeakEntity,
    Window, rems,
};
use irori_core::HostPlatform;
use irori_ui::components::CapsuleBtnVariant;
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn_xs, heading_xs, row_between, tonal_pill_surface};
use crate::popovers::{
    LayoutPreviewKind, popover_switch_row, popover_trigger_pill, sort_popover_row,
    wireframe_layout_card,
};

use super::actions::{ALL_SORTS, layout_label, sort_label};
use super::toolbar::count_chip;
use super::{PAGE, RecompSort, RecompsSection, ViewMode};

pub(super) fn native_filter_label() -> SharedString {
    match HostPlatform::current() {
        HostPlatform::Linux => t("manage.recomps.filter.linux_only"),
        HostPlatform::Mac => t("manage.recomps.filter.macos_only"),
        HostPlatform::Windows => t("manage.recomps.filter.native_only"),
    }
}

fn sort_icon_and_tone(sort: RecompSort, cx: &App) -> (IconName, Hsla) {
    let c = UiColors::of(cx);
    match sort {
        RecompSort::Popular => (IconName::Flame, c.warning),
        RecompSort::Rating => (IconName::Star, c.primary),
        RecompSort::Downloads => (IconName::Download, c.info),
        RecompSort::Updated => (IconName::Clock, c.success),
        RecompSort::Alpha => (IconName::ArrowDownAZ, c.muted),
    }
}

fn layout_icon(mode: ViewMode) -> IconName {
    match mode {
        ViewMode::Grid => IconName::LayoutGrid,
        ViewMode::Wide => IconName::Rows3,
        ViewMode::List => IconName::List,
    }
}

fn pick_and_dismiss<E>(
    weak: WeakEntity<RecompsSection>,
    popover: WeakEntity<PopoverState>,
    f: impl Fn(&mut RecompsSection, &E, &mut Window, &mut Context<RecompsSection>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    move |ev, w, cx| {
        let _ = weak.update(cx, |this, cx| f(this, ev, w, cx));
        let _ = popover.update(cx, |s, cx| s.dismiss(w, cx));
    }
}

impl RecompsSection {
    /// Unified `Platforms & filters` popover.
    pub(super) fn render_filters_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let non_pc_origin = self
            .selected_origin
            .as_deref()
            .is_some_and(|o| !o.eq_ignore_ascii_case("pc"));
        let active_count =
            usize::from(non_pc_origin) + usize::from(!cfg!(windows) && self.native_only);
        let label = if active_count > 0 {
            t_args(
                "manage.recomps.filters.title_count",
                &[("count", &active_count.to_string())],
            )
        } else {
            t("manage.recomps.filters.title")
        };

        let trigger = popover_trigger_pill(
            "recomp-filters-trigger",
            IconName::SlidersHorizontal,
            Some(label),
            active_count > 0,
            cx,
        )
        .debug_selector(|| "recomp-filters-trigger".to_string());

        let weak = cx.entity().downgrade();
        let origins: Vec<(String, String, usize)> = self
            .origin_counts
            .iter()
            .filter(|(id, _, count)| *count > 0 && !id.eq_ignore_ascii_case("pc"))
            .cloned()
            .collect();
        let selected_origin = self.selected_origin.clone();
        let (native_only, show_native) = (self.native_only, !cfg!(windows));

        Popover::new("recomp-filters-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let c = UiColors::of(cx);
                let popover = cx.entity().downgrade();

                v_flex()
                    .w(rems(22.))
                    .gap_3()
                    .child(
                        row_between()
                            .gap_2()
                            .child(heading_xs(t("manage.recomps.filters.platforms"), cx))
                            .when(active_count > 0, |row| {
                                row.child(cap_btn_xs(
                                    "recomp-filters-reset",
                                    CapsuleBtnVariant::Ghost,
                                    Some(IconName::RotateCcw),
                                    t("manage.recomps.action.clear_filters"),
                                    pick_and_dismiss(
                                        weak.clone(),
                                        popover.clone(),
                                        |t, _, w, cx| {
                                            t.clear_filters(w, cx);
                                        },
                                    ),
                                ))
                            }),
                    )
                    .when(!origins.is_empty(), |col| {
                        col.child(
                            h_flex()
                                .w_full()
                                .flex_wrap()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    tonal_pill_surface(
                                        "recomp-origin-all",
                                        selected_origin.is_none(),
                                        c.primary,
                                        cx,
                                    )
                                    .debug_selector(|| "recomp-origin-all".to_string())
                                    .child(t("manage.recomps.origins.all_platforms"))
                                    .on_click(
                                        pick_and_dismiss(
                                            weak.clone(),
                                            popover.clone(),
                                            |t, _, _, cx| t.select_origin(None, cx),
                                        ),
                                    ),
                                )
                                .children(origins.iter().map(|(id, name, count)| {
                                    let active = selected_origin.as_deref() == Some(id.as_str());
                                    let id_click = id.clone();
                                    let pill_id = format!("recomp-origin-{id}");
                                    let sel = pill_id.clone();
                                    let count_bg = if active {
                                        c.primary.opacity(0.20)
                                    } else {
                                        c.fg.opacity(0.07)
                                    };
                                    tonal_pill_surface(
                                        ElementId::Name(pill_id.into()),
                                        active,
                                        c.primary,
                                        cx,
                                    )
                                    .debug_selector(move || sel.clone())
                                    .child(name.clone())
                                    .child(count_chip(*count, count_bg, cx))
                                    .on_click(
                                        pick_and_dismiss(
                                            weak.clone(),
                                            popover.clone(),
                                            move |t, _, _, cx| {
                                                t.select_origin(
                                                    (!active).then(|| id_click.clone()),
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                })),
                        )
                    })
                    .when(show_native, |col| {
                        col.child(
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(heading_xs(t("manage.recomps.filters.options"), cx))
                                .child(popover_switch_row(
                                    "recomp-native-row",
                                    "recomp-native-only",
                                    native_filter_label(),
                                    native_only,
                                    pick_and_dismiss(
                                        weak.clone(),
                                        popover.clone(),
                                        |t, checked: &bool, _, cx| {
                                            t.native_only = *checked;
                                            t.visible = PAGE;
                                            t.persist_prefs(cx);
                                            cx.notify();
                                        },
                                    ),
                                    cx,
                                )),
                        )
                    })
            })
            .into_any_element()
    }

    /// Semantic-icon `Sort` popover.
    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.sort;
        let trigger = popover_trigger_pill(
            "recomp-sort-trigger",
            IconName::ArrowDownUp,
            Some(sort_label(current)),
            current != RecompSort::Popular,
            cx,
        )
        .debug_selector(|| "recomp-sort-trigger".to_string());

        let weak = cx.entity().downgrade();
        Popover::new("recomp-sort-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let popover = cx.entity().downgrade();
                v_flex()
                    .w(rems(14.5))
                    .gap_0p5()
                    .children(ALL_SORTS.into_iter().map(|opt| {
                        let (icon, tone) = sort_icon_and_tone(opt, cx);
                        sort_popover_row(
                            ElementId::Name(format!("recomp-sort-{opt:?}").into()),
                            icon,
                            tone,
                            sort_label(opt),
                            current == opt,
                            pick_and_dismiss(weak.clone(), popover.clone(), move |t, _, _, cx| {
                                if t.sort != opt {
                                    t.sort = opt;
                                    t.visible = PAGE;
                                    t.persist_prefs(cx);
                                    cx.notify();
                                }
                            }),
                            cx,
                        )
                    }))
            })
            .into_any_element()
    }

    /// Single `Layout` popover expanding into 3 geometric wireframe miniature cards.
    pub(super) fn render_layout_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.layout;
        let tip = layout_label(current);
        let trigger = popover_trigger_pill(
            "recomp-layout-trigger",
            layout_icon(current),
            None,
            false,
            cx,
        )
        .debug_selector(|| "recomp-layout-trigger".to_string())
        .tooltip(tip.clone())
        .accessibility_label(tip);

        let weak = cx.entity().downgrade();
        Popover::new("recomp-layout-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let popover = cx.entity().downgrade();
                let modes = [
                    (
                        "recomp-layout-grid",
                        LayoutPreviewKind::Cover,
                        ViewMode::Grid,
                    ),
                    (
                        "recomp-layout-wide",
                        LayoutPreviewKind::Wide,
                        ViewMode::Wide,
                    ),
                    (
                        "recomp-layout-list",
                        LayoutPreviewKind::List,
                        ViewMode::List,
                    ),
                ];
                v_flex()
                    .w(rems(20.5))
                    .gap_2()
                    .child(heading_xs(t("manage.deals.layout_title"), cx))
                    .child(h_flex().w_full().gap_2().children(modes.into_iter().map(
                        |(id, kind, mode)| {
                            wireframe_layout_card(
                                id,
                                kind,
                                layout_label(mode),
                                current == mode,
                                pick_and_dismiss(
                                    weak.clone(),
                                    popover.clone(),
                                    move |t, _, _, cx| {
                                        if t.layout != mode {
                                            t.layout = mode;
                                            t.persist_prefs(cx);
                                            cx.notify();
                                        }
                                    },
                                ),
                                cx,
                            )
                        },
                    )))
            })
            .into_any_element()
    }
}
