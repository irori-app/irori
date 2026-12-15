//! `Builds` tab workspace and `Download` catalog pane for the Wine & Proton
//! manager: borderless top strip (`Default` selector + narrow/Deck pane
//! switcher), split/narrow layout, source pills with narrow `More` folding,
//! pinned `-latest` rolling strip, and borderless tonal release tiles.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_runtime::manager::ReleaseKind;
use irori_runtime::release_checks;
use irori_ui::components::EmptyState;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, hover_wash};

use super::ui::{
    PaneSpec, PillTone, capsule_grid, choice_pill, circle_halo, eid, inset_fill, muted_color,
    muted_xs, page_scroll_wrap, pane_shell, wine_capsule_input, wine_capsule_select,
};
use super::{ListState, NarrowPane, SPLIT_MIN_WIDTH_REM, WineManagerView, source_label, sources};
use crate::common::{PILL, info_tip};

const SPLIT_MIN_HEIGHT_REM: f32 = 34.;
const CATALOG_CAPSULE_MIN_REM: f32 = 19.5;
const CATALOG_CAPSULE_MAX_COLS: u16 = 5;

impl WineManagerView {
    fn render_more_sources_popover(
        &self,
        kind: ReleaseKind,
        available: &[ReleaseKind],
        fold_secondary: bool,
        other_selected: bool,
        cx: &mut Context<Self>,
    ) -> Popover {
        let groups = sources::more_sources_groups(available, fold_secondary);
        let (view, toggle) = (cx.entity().downgrade(), cx.entity().downgrade());
        let trigger = Button::new("wine-more-builds")
            .debug_selector(|| "wine-more-builds".into())
            .small()
            .rounded_full()
            .dropdown_caret(true)
            .map(|b| {
                if other_selected {
                    b.primary().label(source_label(kind))
                } else {
                    b.outline().label(t("manage.wine.more_builds"))
                }
            });
        Popover::new("wine-more-builds-popover")
            .appearance(false)
            .anchor(if fold_secondary {
                Anchor::TopLeft
            } else {
                Anchor::TopRight
            })
            .open(self.more_sources_open)
            .on_open_change(move |open, _, cx| {
                let open = *open;
                let _ = toggle.update(cx, |this, cx| {
                    this.more_sources_open = open;
                    cx.notify();
                });
            })
            .trigger(trigger)
            .content(move |_, window, cx| {
                let t = cx.theme();
                let (fg, primary, hover, radius) =
                    (t.foreground, t.primary, hover_wash(cx), rems(0.6));
                let hairline = hairline_color(cx);
                let rem = window.rem_size();
                let max_h = (window.viewport_size().height - rem * 12.)
                    .max(rem * 14.)
                    .min(rem * 36.);
                let mut list = v_flex()
                    .debug_selector(|| "wine-more-builds-list".into())
                    .w_full()
                    .overflow_y_scrollbar()
                    .gap_1p5();
                for (gix, (group, items)) in groups.iter().enumerate() {
                    let mut sec = v_flex()
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .when(gix > 0, |s| s.pt_1p5().border_t_1().border_color(hairline))
                        .child(irori_ui::style::caption(group.label(), cx).px_2());
                    for &source in items {
                        let (sel, v) = (source == kind, view.clone());
                        let desc_tip = sources::source_description(source);
                        let desc_key = format!("more-src-desc-{}", source.type_str());
                        let info_badge = div()
                            .id(eid("more-src-info", source.type_str()))
                            .debug_selector(move || desc_key.clone())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(irori_ui::tooltip::info_tip(
                                format!("wine-src-{}", source.type_str()),
                                desc_tip,
                                cx,
                            ));
                        let item = h_flex()
                            .id(eid("more-src", source.type_str()))
                            .w_full()
                            .min_w_0()
                            .px_2p5()
                            .py_1p5()
                            .gap_2()
                            .items_center()
                            .justify_between()
                            .rounded(radius)
                            .border_1()
                            .cursor_pointer()
                            .map(|d| {
                                if sel {
                                    d.bg(primary.opacity(0.16))
                                        .border_color(primary.opacity(0.45))
                                } else {
                                    d.border_color(gpui_kit::transparent_black())
                                        .hover(move |s| s.bg(hover))
                                }
                            })
                            .on_click(move |_, win, cx| {
                                let _ =
                                    v.update(cx, |this, cx| this.select_source(source, win, cx));
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .font_semibold()
                                    .text_color(if sel { primary } else { fg })
                                    .child(source_label(source)),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1()
                                    .children(sources::source_badge(source).map(|b| b.pill(cx)))
                                    .child(info_badge),
                            );
                        sec = sec.child(item);
                    }
                    list = list.child(sec);
                }
                // Keep `max_h` outside `overflow_y_scrollbar()`: `Scrollable` copies
                // `max_size` onto its inner content element, which otherwise caps
                // height to the viewport and disables vertical scrolling.
                let viewport = v_flex()
                    .debug_selector(|| "wine-more-builds-viewport".into())
                    .w(rems(18.5))
                    .max_h(max_h)
                    .child(
                        v_flex()
                            .flex_1()
                            .w_full()
                            .overflow_hidden()
                            .child(div().flex_1().w_full().overflow_hidden().child(list)),
                    );
                irori_ui::surface::popover_frame(viewport, cx)
            })
    }

    fn render_source(
        &self,
        kind: ReleaseKind,
        inner_scroll: bool,
        fold_secondary: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let muted = muted_color(cx);
        let hairline = hairline_color(cx);
        let query = self.search.read(cx).value().trim().to_string();
        let searching = !query.is_empty();
        let available = ReleaseKind::available();
        let quick = sources::quick_sources(available);
        let inline_secondary = if fold_secondary {
            Vec::new()
        } else {
            sources::secondary_quick_sources(available)
        };
        let more_groups = sources::more_sources_groups(available, fold_secondary);
        let has_more = !more_groups.is_empty();
        let other_selected = !quick.contains(&kind) && !inline_secondary.contains(&kind);
        let expanded = self.show_older.contains(&kind);

        let mut pinned_latest: Option<AnyElement> = None;
        let body: AnyElement = match self.lists.get(&kind) {
            None | Some(ListState::Loading) => h_flex()
                .p_4()
                .gap_2()
                .text_sm()
                .text_color(muted)
                .child(Spinner::new().small())
                .child(t("manage.wine.loading"))
                .into_any_element(),
            Some(ListState::Failed {
                message,
                github_token_hint,
            }) => v_flex()
                .p_3()
                .gap_2()
                .child(Alert::error("wine-list-error", message.clone()))
                .when(*github_token_hint, |col| {
                    col.child(
                        h_flex().child(
                            Button::new("wine-failed-add-token")
                                .outline()
                                .small()
                                .rounded(PILL)
                                .icon(IconName::KeyRound)
                                .label(t("manage.github.add_token"))
                                .on_click(|_, _, cx| crate::common::open_github_token_settings(cx)),
                        ),
                    )
                })
                .into_any_element(),
            Some(ListState::Loaded(list)) if list.is_empty() => div()
                .p_4()
                .child(
                    EmptyState::new(IconName::Wine, t("manage.wine.empty.title"))
                        .description(t("manage.wine.empty.description")),
                )
                .into_any_element(),
            Some(ListState::Loaded(list)) => {
                let visible = sources::visible_releases(kind, list, &query, expanded);
                if visible.items.is_empty() {
                    div()
                        .p_6()
                        .text_sm()
                        .text_color(muted)
                        .child(t("manage.wine.no_match"))
                        .into_any_element()
                } else {
                    let mut tiles = Vec::with_capacity(visible.items.len());
                    for r in visible.items {
                        if !searching && pinned_latest.is_none() && sources::is_latest_release(r) {
                            pinned_latest = Some(self.render_release(kind, r, false, cx));
                        } else {
                            tiles.push(self.render_release(kind, r, searching, cx));
                        }
                    }
                    let show_fewer = visible.hidden_count == 0
                        && expanded
                        && query.is_empty()
                        && sources::visible_releases(kind, list, "", false).hidden_count > 0;
                    let radius = cx.theme().radius;
                    v_flex()
                        .p_3()
                        .gap_2p5()
                        .when(!tiles.is_empty(), |col| {
                            col.child(capsule_grid(
                                &self.catalog_grid_width,
                                CATALOG_CAPSULE_MIN_REM,
                                CATALOG_CAPSULE_MAX_COLS,
                                tiles,
                                window,
                            ))
                        })
                        .when(visible.hidden_count > 0, |col| {
                            col.child(
                                div()
                                    .w_full()
                                    .rounded(radius)
                                    .bg(inset_fill(cx))
                                    .border_1()
                                    .border_color(hairline)
                                    .child(
                                        Button::new("show-older-wine")
                                            .ghost()
                                            .w_full()
                                            .icon(IconName::ChevronDown)
                                            .label(t_args(
                                                "manage.wine.show_older",
                                                &[("count", &visible.hidden_count.to_string())],
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_older(kind, cx)
                                            })),
                                    ),
                            )
                        })
                        .when(show_fewer, |col| {
                            col.child(
                                div()
                                    .w_full()
                                    .rounded(radius)
                                    .bg(inset_fill(cx))
                                    .border_1()
                                    .border_color(hairline)
                                    .child(
                                        Button::new("show-fewer-wine")
                                            .ghost()
                                            .w_full()
                                            .icon(IconName::ChevronUp)
                                            .label(t("manage.wine.show_fewer"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_older(kind, cx)
                                            })),
                                    ),
                            )
                        })
                        .into_any_element()
                }
            }
        };

        let mut source_bar = h_flex().gap_1p5().flex_wrap().items_center();
        for &q in &quick {
            source_bar = source_bar.child(choice_pill(
                eid("wine-source", q.type_str()),
                source_label(q),
                q == kind,
                cx,
                cx.listener(move |this, _, w, cx| this.select_source(q, w, cx)),
            ));
        }
        if !inline_secondary.is_empty() {
            source_bar = source_bar.child(div().w(px(1.)).h(rems(1.)).mx_0p5().bg(hairline));
            for &q in &inline_secondary {
                source_bar = source_bar.child(choice_pill(
                    eid("wine-source", q.type_str()),
                    source_label(q),
                    q == kind,
                    cx,
                    cx.listener(move |this, _, w, cx| this.select_source(q, w, cx)),
                ));
            }
        }
        if has_more {
            source_bar = source_bar.child(self.render_more_sources_popover(
                kind,
                available,
                fold_secondary,
                other_selected,
                cx,
            ));
        }

        let title_group = h_flex()
            .gap_2()
            .min_w_0()
            .flex_wrap()
            .items_center()
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .flex_shrink_0()
                    .child(Icon::new(IconName::Download).xsmall().text_color(muted))
                    .child(irori_ui::style::caption(t("manage.wine.pane.download"), cx)),
            )
            .child(div().w(px(1.)).h(rems(0.95)).bg(hairline))
            .child(
                div()
                    .text_sm()
                    .font_semibold()
                    .truncate()
                    .child(source_label(kind)),
            )
            .when_some(sources::source_badge(kind), |row, badge| {
                row.child(badge.pill(cx))
            })
            .child(info_tip(
                format!("wine-active-src-{}", kind.type_str()),
                sources::source_description(kind),
                cx,
            ));

        let matched_sources = sources::matching_sources(available, kind, &query);
        let header = v_flex()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .child(title_group)
                    .child(
                        div()
                            .w(rems(13.5))
                            .flex_shrink_0()
                            .child(wine_capsule_input(
                                &self.search,
                                true,
                                true,
                                false,
                                window,
                                cx,
                            )),
                    ),
            )
            .child(source_bar)
            .when(!matched_sources.is_empty(), |col| {
                col.child(
                    h_flex()
                        .gap_1p5()
                        .flex_wrap()
                        .items_center()
                        .child(muted_xs(
                            format!("{}:", t("manage.wine.matching_sources")),
                            cx,
                        ))
                        .children(matched_sources.into_iter().map(|source| {
                            Button::new(eid("wine-match", source.type_str()))
                                .small()
                                .outline()
                                .rounded_full()
                                .label(source_label(source))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_source(source, window, cx)
                                }))
                        })),
                )
            })
            .when_some(
                release_checks::is_github(kind.url())
                    .then(|| {
                        crate::common::github_rate_limit_banner_for_reset(
                            "wine-rate-limit",
                            self.limited_until,
                            None,
                            cx,
                        )
                    })
                    .flatten(),
                |col, banner| col.child(banner),
            );

        pane_shell(
            PaneSpec {
                id: "wine-catalog-pane",
                scroll: "wine-catalog-scroll",
                inner_scroll,
                recessed: false,
            },
            header,
            pinned_latest,
            body,
            cx,
        )
    }

    fn render_top_strip(
        &self,
        total_installed: usize,
        is_narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picker: AnyElement = if total_installed > 0 {
            div()
                .w(if is_narrow { rems(16.5) } else { rems(22.5) })
                .max_w_full()
                .child(wine_capsule_select(&self.default_select, false, window, cx))
                .into_any_element()
        } else {
            muted_xs(t("manage.wine.controls.default_none"), cx).into_any_element()
        };
        let default_cluster = h_flex()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(circle_halo(
                IconName::Star,
                Some(PillTone::Accent),
                rems(1.65),
                cx,
            ))
            .child(muted_xs(t("manage.wine.controls.default_label"), cx).font_semibold())
            .child(picker);

        h_flex()
            .id("wine-controls")
            .debug_selector(|| "wine-controls".into())
            .w_full()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_3()
            .flex_wrap()
            .child(default_cluster)
            .into_any_element()
    }

    pub(super) fn render_builds(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (total_installed, _) = self.build_counts();
        let measured = self.viewport_size.get();
        let fallback = irori_ui::style::visible_size(window);
        let width = if measured.width > px(0.) {
            measured.width
        } else {
            fallback.width
        };
        let height = if measured.height > px(0.) {
            measured.height
        } else {
            fallback.height
        };
        let rem = window.rem_size();
        let width_rem = width / rem;
        let height_rem = height / rem;
        let is_narrow = width > px(0.) && width_rem < SPLIT_MIN_WIDTH_REM;
        let page_scroll = is_narrow || (height > px(0.) && height_rem < SPLIT_MIN_HEIGHT_REM);
        let inner_scroll = !page_scroll;
        let installed_width = if width_rem >= 96. {
            rems(28.)
        } else if width_rem >= 74. {
            rems(25.5)
        } else {
            rems(24.)
        };
        let show_controls = !(is_narrow
            && self.selected_source.is_some()
            && self.narrow_pane == NarrowPane::Download);
        let controls =
            show_controls.then(|| self.render_top_strip(total_installed, is_narrow, window, cx));

        let workbench: AnyElement = match (self.selected_source, is_narrow) {
            (None, _) => div()
                .w_full()
                .when(inner_scroll, |d| d.flex_1().min_h_0())
                .child(self.render_installed_pane(inner_scroll, false, window, cx))
                .into_any_element(),
            (Some(kind), false) => h_flex()
                .w_full()
                .gap_3p5()
                .when(inner_scroll, |r| r.flex_1().min_h_0().items_stretch())
                .when(!inner_scroll, |r| r.items_start())
                .child(
                    div()
                        .w(installed_width)
                        .min_w(rems(22.))
                        .flex_shrink_0()
                        .when(inner_scroll, |d| d.h_full().min_h_0())
                        .child(self.render_installed_pane(inner_scroll, true, window, cx)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .when(inner_scroll, |d| d.h_full().min_h_0())
                        .child(self.render_source(kind, inner_scroll, false, window, cx)),
                )
                .into_any_element(),
            (Some(kind), true) => {
                let pane_el = match self.narrow_pane {
                    NarrowPane::Installed => self.render_installed_pane(false, false, window, cx),
                    NarrowPane::Download => self.render_source(kind, false, true, window, cx),
                };
                div().w_full().child(pane_el).into_any_element()
            }
        };

        let content = v_flex()
            .id("wine-content")
            .debug_selector(|| "wine-content".into())
            .w_full()
            .px_6()
            .py_3p5()
            .gap_3()
            .children(controls)
            .child(workbench);
        if page_scroll {
            page_scroll_wrap("wine-content-scroll", content)
        } else {
            content.flex_1().min_h_0().into_any_element()
        }
    }
}
