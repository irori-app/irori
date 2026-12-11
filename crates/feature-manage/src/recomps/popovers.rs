//! Tactile popover controls for `Stores -> Recomp`:
//! - Unified `Platforms & filters` popover (console platform chips with counts,
//!   native-only Switch, Ready-now Switch, and Reset).
//! - Semantic-icon `Sort` popover.
//! - Single `Layout` popover opening 3 geometric wireframe miniature cards
//!   (`Cover grid`, `Wide banner`, `List view`).

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, App, Context, ElementId, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::HostPlatform;
use irori_ui::i18n::{t, t_args};

use crate::common::tonal_pill_surface;
use crate::popovers::{
    LayoutPreviewKind, popover_switch_row, popover_trigger_pill, sort_popover_row,
    wireframe_layout_card,
};

use super::{PAGE, RecompSort, RecompsSection, ViewMode};

pub(super) fn native_filter_label() -> SharedString {
    match HostPlatform::current() {
        HostPlatform::Linux => t("manage.recomps.filter.linux_only"),
        HostPlatform::Mac => t("manage.recomps.filter.macos_only"),
        HostPlatform::Windows => t("manage.recomps.filter.native_only"),
    }
}

fn sort_icon_and_tone(sort: RecompSort, cx: &App) -> (IconName, Hsla) {
    let theme = cx.theme();
    match sort {
        RecompSort::Popular => (IconName::Flame, theme.warning),
        RecompSort::Rating => (IconName::Star, theme.primary),
        RecompSort::Downloads => (IconName::Download, theme.info),
        RecompSort::Updated => (IconName::Clock, theme.success),
        RecompSort::Alpha => (IconName::ArrowDownAZ, theme.muted_foreground),
    }
}

fn layout_icon(mode: ViewMode) -> IconName {
    match mode {
        ViewMode::Grid => IconName::LayoutGrid,
        ViewMode::Wide => IconName::Rows3,
        ViewMode::List => IconName::List,
    }
}

impl RecompsSection {
    /// Unified `Platforms & filters` popover replacing sprawling console chips
    /// and the raw `Select` dropdown.
    pub(super) fn render_filters_popover(
        &self,
        ready_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let non_pc_origin = self
            .selected_origin
            .as_deref()
            .is_some_and(|o| !o.eq_ignore_ascii_case("pc"));
        let active_count = usize::from(non_pc_origin)
            + usize::from(!cfg!(windows) && self.native_only)
            + usize::from(self.ready_only);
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
        let native_only = self.native_only;
        let ready_only = self.ready_only;
        let show_native = !cfg!(windows);
        let show_ready = ready_count > 0 || ready_only;

        Popover::new("recomp-filters-popover")
            .anchor(Anchor::TopRight)
            .trigger(trigger)
            .content(move |_state, _window, cx| {
                let theme = cx.theme();
                let muted = theme.muted_foreground;
                let primary = theme.primary;
                let fg = theme.foreground;
                let mono = theme.mono_font_family.clone();
                let popover = cx.entity().downgrade();
                let weak_reset = weak.clone();
                let state_reset = popover.clone();
                let all_active = selected_origin.is_none();
                let weak_all = weak.clone();
                let state_all = popover.clone();

                v_flex()
                    .w(rems(22.))
                    .gap_3()
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(muted)
                                    .child(t("manage.recomps.filters.platforms")),
                            )
                            .when(active_count > 0, |row| {
                                row.child(
                                    Button::new("recomp-filters-reset")
                                        .ghost()
                                        .xsmall()
                                        .rounded_full()
                                        .icon(IconName::RotateCcw)
                                        .label(t("manage.recomps.action.clear_filters"))
                                        .on_click(move |_, window, cx| {
                                            let _ = weak_reset.update(cx, |this, cx| {
                                                this.clear_filters(window, cx);
                                            });
                                            let _ = state_reset
                                                .update(cx, |s, cx| s.dismiss(window, cx));
                                        }),
                                )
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
                                        all_active,
                                        primary,
                                        cx,
                                    )
                                    .debug_selector(|| "recomp-origin-all".to_string())
                                    .child(t("manage.recomps.origins.all_platforms"))
                                    .on_click(
                                        move |_, window, cx| {
                                            let _ = weak_all.update(cx, |this, cx| {
                                                this.select_origin(None, cx);
                                            });
                                            let _ =
                                                state_all.update(cx, |s, cx| s.dismiss(window, cx));
                                        },
                                    ),
                                )
                                .children(origins.iter().map(|(id, name, count)| {
                                    let active = selected_origin.as_deref() == Some(id.as_str());
                                    let id_click = id.clone();
                                    let pill_id = format!("recomp-origin-{id}");
                                    let sel = pill_id.clone();
                                    let weak_chip = weak.clone();
                                    let state_chip = popover.clone();
                                    let count_bg = if active {
                                        primary.opacity(0.20)
                                    } else {
                                        fg.opacity(0.07)
                                    };
                                    tonal_pill_surface(
                                        ElementId::Name(pill_id.into()),
                                        active,
                                        primary,
                                        cx,
                                    )
                                    .debug_selector(move || sel.clone())
                                    .child(name.clone())
                                    .child(
                                        div()
                                            .px_1p5()
                                            .rounded_full()
                                            .bg(count_bg)
                                            .font_family(mono.clone())
                                            .text_xs()
                                            .child(count.to_string()),
                                    )
                                    .on_click(
                                        move |_, window, cx| {
                                            let next =
                                                if active { None } else { Some(id_click.clone()) };
                                            let _ = weak_chip.update(cx, |this, cx| {
                                                this.select_origin(next, cx);
                                            });
                                            let _ = state_chip
                                                .update(cx, |s, cx| s.dismiss(window, cx));
                                        },
                                    )
                                })),
                        )
                    })
                    .when(show_native || show_ready, |col| {
                        let weak_native = weak.clone();
                        let state_native = popover.clone();
                        let weak_ready = weak.clone();
                        let state_ready = popover.clone();
                        col.child(
                            v_flex()
                                .w_full()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_semibold()
                                        .text_color(muted)
                                        .child(t("manage.recomps.filters.options")),
                                )
                                .when(show_native, |opts| {
                                    opts.child(popover_switch_row(
                                        "recomp-native-row",
                                        "recomp-native-only",
                                        native_filter_label(),
                                        native_only,
                                        move |checked, window, cx| {
                                            let next = *checked;
                                            let _ = weak_native.update(cx, |this, cx| {
                                                this.native_only = next;
                                                this.visible = PAGE;
                                                this.persist_prefs(cx);
                                                cx.notify();
                                            });
                                            let _ = state_native
                                                .update(cx, |s, cx| s.dismiss(window, cx));
                                        },
                                        cx,
                                    ))
                                })
                                .when(show_ready, |opts| {
                                    opts.child(popover_switch_row(
                                        "recomp-ready-row",
                                        "recomp-ready-only",
                                        t("manage.recomps.filters.ready_only"),
                                        ready_only,
                                        move |checked, window, cx| {
                                            let next = *checked;
                                            let _ = weak_ready.update(cx, |this, cx| {
                                                this.ready_only = next;
                                                this.visible = PAGE;
                                                cx.notify();
                                            });
                                            let _ = state_ready
                                                .update(cx, |s, cx| s.dismiss(window, cx));
                                        },
                                        cx,
                                    ))
                                }),
                        )
                    })
            })
            .into_any_element()
    }

    /// Semantic-icon `Sort` popover replacing the raw `sort_select` dropdown.
    pub(super) fn render_sort_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.sort;
        let trigger = popover_trigger_pill(
            "recomp-sort-trigger",
            IconName::ArrowDownUp,
            Some(current.label()),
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
                    .children(RecompSort::ALL.into_iter().map(|opt| {
                        let (icon, tone) = sort_icon_and_tone(opt, cx);
                        let weak_row = weak.clone();
                        let state_row = popover.clone();
                        sort_popover_row(
                            ElementId::Name(format!("recomp-sort-{opt:?}").into()),
                            icon,
                            tone,
                            opt.label(),
                            current == opt,
                            move |_, window, cx| {
                                let _ = weak_row.update(cx, |this, cx| {
                                    if this.sort != opt {
                                        this.sort = opt;
                                        this.visible = PAGE;
                                        this.persist_prefs(cx);
                                        cx.notify();
                                    }
                                });
                                let _ = state_row.update(cx, |s, cx| s.dismiss(window, cx));
                            },
                            cx,
                        )
                    }))
            })
            .into_any_element()
    }

    /// Single `Layout` popover expanding into 3 geometric wireframe miniature
    /// cards (`Cover grid`, `Wide banner`, `List view`).
    pub(super) fn render_layout_popover(&self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.layout;
        let tip = current.label();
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
                let muted = cx.theme().muted_foreground;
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
                    .child(
                        div()
                            .text_xs()
                            .font_semibold()
                            .text_color(muted)
                            .child(t("manage.deals.layout_title")),
                    )
                    .child(h_flex().w_full().gap_2().children(modes.into_iter().map(
                        |(id, kind, mode)| {
                            let weak_opt = weak.clone();
                            let state_opt = popover.clone();
                            wireframe_layout_card(
                                id,
                                kind,
                                mode.label(),
                                current == mode,
                                move |_, window, cx| {
                                    let _ = weak_opt.update(cx, |this, cx| {
                                        if this.layout != mode {
                                            this.layout = mode;
                                            this.persist_prefs(cx);
                                            cx.notify();
                                        }
                                    });
                                    let _ = state_opt.update(cx, |s, cx| s.dismiss(window, cx));
                                },
                                cx,
                            )
                        },
                    )))
            })
            .into_any_element()
    }
}
