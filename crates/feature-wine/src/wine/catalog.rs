//! `Builds` tab workspace and `Download` catalog pane for the Wine & Proton
//! manager: borderless top strip (`Default` selector + narrow/Deck pane
//! switcher), split/narrow layout, source pills with narrow `More` folding,
//! pinned `-latest` rolling strip, and borderless tonal release tiles.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, rems,
};
use irori_runtime::manager::ReleaseKind;
use irori_runtime::release_checks;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hover_wash;
use irori_ui::theme::UiColors;

use super::ui::{
    PaneSpec, capsule_grid, choice_pill, eid, empty_state_box, inset_fill, loading_row,
    muted_color, muted_xs, no_match_row, page_scroll_wrap, pane_shell, pill_btn, search_input,
    wine_capsule_select,
};
use super::{ListState, NarrowPane, WineManagerView, source_label, sources};
use crate::common::{info_tip, row_between, title_sm};

const SPLIT_MIN_HEIGHT_REM: f32 = 34.;
const CATALOG_CAPSULE_MIN_REM: f32 = 19.5;
const CATALOG_CAPSULE_MAX_COLS: u16 = 4;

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
                let c = UiColors::of(cx);
                let (hover, radius) = (hover_wash(cx), rems(0.6));
                let rem = window.rem_size();
                let max_h = (irori_ui::style::visible_size(window).height - rem * 12.)
                    .max(rem * 14.)
                    .min(rem * 36.);
                let list = v_flex()
                    .debug_selector(|| "wine-more-builds-list".into())
                    .w_full()
                    .overflow_y_scrollbar()
                    .gap_1p5()
                    .children(groups.iter().enumerate().map(|(gix, (group, items))| {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .when(gix > 0, |s| {
                                s.pt_1p5().border_t_1().border_color(c.hairline)
                            })
                            .child(irori_ui::style::caption(group.label(), cx).px_2())
                            .children(items.iter().map(|&source| {
                                let (sel, v) = (source == kind, view.clone());
                                let desc_key = format!("more-src-desc-{}", source.type_str());
                                let info_badge = div()
                                    .id(eid("more-src-info", source.type_str()))
                                    .debug_selector(move || desc_key.clone())
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(irori_ui::tooltip::info_tip(
                                        format!("wine-src-{}", source.type_str()),
                                        sources::source_description(source),
                                        cx,
                                    ));
                                h_flex()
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
                                            d.bg(c.primary.opacity(0.16))
                                                .border_color(c.primary.opacity(0.45))
                                        } else {
                                            d.border_color(gpui_kit::transparent_black())
                                                .hover(move |s| s.bg(hover))
                                        }
                                    })
                                    .on_click(move |_, win, cx| {
                                        let _ = v.update(cx, |this, cx| {
                                            this.select_source(source, win, cx)
                                        });
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_xs()
                                            .font_semibold()
                                            .text_color(if sel { c.primary } else { c.fg })
                                            .child(source_label(source)),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .children(
                                                sources::source_badge(source).map(|b| b.pill(cx)),
                                            )
                                            .child(info_badge),
                                    )
                            }))
                    }));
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

    fn toggle_older_bar(
        &self,
        id: &'static str,
        icon: IconName,
        label: SharedString,
        kind: ReleaseKind,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        div()
            .w_full()
            .rounded(cx.theme().radius)
            .bg(inset_fill(cx))
            .border_1()
            .border_color(UiColors::of(cx).hairline)
            .child(
                Button::new(id)
                    .ghost()
                    .w_full()
                    .icon(icon)
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_older(kind, cx))),
            )
    }

    fn render_source(
        &self,
        kind: ReleaseKind,
        inner_scroll: bool,
        fold_secondary: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let muted = muted_color(cx);
        let query = self.search.read(cx).value().trim().to_string();
        let searching = !query.is_empty();
        let available = ReleaseKind::available();
        let quick = sources::quick_sources(available);
        let inline_secondary = if fold_secondary {
            Vec::new()
        } else {
            sources::secondary_quick_sources(available)
        };
        let has_more = !sources::more_sources_groups(available, fold_secondary).is_empty();
        let other_selected = !quick.contains(&kind) && !inline_secondary.contains(&kind);
        let expanded = self.show_older.contains(&kind);

        let mut pinned_latest: Option<AnyElement> = None;
        let body: AnyElement = match self.lists.get(&kind) {
            None | Some(ListState::Loading) => loading_row(t("manage.wine.loading"), cx),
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
                            pill_btn("wine-failed-add-token", t("manage.github.add_token"))
                                .outline()
                                .icon(IconName::KeyRound)
                                .on_click(|_, _, cx| crate::common::open_github_token_settings(cx)),
                        ),
                    )
                })
                .into_any_element(),
            Some(ListState::Loaded(list)) if list.is_empty() => empty_state_box(
                t("manage.wine.empty.title"),
                t("manage.wine.empty.description"),
            ),
            Some(ListState::Loaded(list)) => {
                let visible = sources::visible_releases(kind, list, &query, expanded);
                if visible.items.is_empty() {
                    no_match_row(t("manage.wine.no_match"), cx).into_any_element()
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
                            col.child(self.toggle_older_bar(
                                "show-older-wine",
                                IconName::ChevronDown,
                                t_args(
                                    "manage.wine.show_older",
                                    &[("count", &visible.hidden_count.to_string())],
                                ),
                                kind,
                                cx,
                            ))
                        })
                        .when(show_fewer, |col| {
                            col.child(self.toggle_older_bar(
                                "show-fewer-wine",
                                IconName::ChevronUp,
                                t("manage.wine.show_fewer"),
                                kind,
                                cx,
                            ))
                        })
                        .into_any_element()
                }
            }
        };

        let source_pill = |q: ReleaseKind, cx: &mut Context<Self>| {
            choice_pill(
                eid("wine-source", q.type_str()),
                source_label(q),
                q == kind,
                cx,
                cx.listener(move |this, _, w, cx| this.select_source(q, w, cx)),
            )
        };
        let source_bar = h_flex()
            .gap_1p5()
            .flex_wrap()
            .items_center()
            .children(quick.iter().map(|&q| source_pill(q, cx)))
            .when(!inline_secondary.is_empty(), |bar| {
                bar.child(div().w(px(1.)).h(rems(1.)).mx_0p5().bg(c.hairline))
                    .children(inline_secondary.iter().map(|&q| source_pill(q, cx)))
            })
            .when(has_more, |bar| {
                bar.child(self.render_more_sources_popover(
                    kind,
                    available,
                    fold_secondary,
                    other_selected,
                    cx,
                ))
            });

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
            .child(div().w(px(1.)).h(rems(0.95)).bg(c.hairline))
            .child(title_sm(source_label(kind)))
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
                row_between().gap_2().flex_wrap().child(title_group).child(
                    div().w(rems(13.5)).flex_shrink_0().child(search_input(
                        &self.search,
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
                            pill_btn(
                                eid("wine-match", source.type_str()),
                                source_label(source).into(),
                            )
                            .outline()
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.select_source(source, window, cx),
                            ))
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
        let c = UiColors::of(cx);
        let picker: AnyElement = if total_installed > 0 {
            div()
                .w(if is_narrow { rems(16.5) } else { rems(22.5) })
                .max_w_full()
                .child(wine_capsule_select(&self.default_select, false, window, cx))
                .into_any_element()
        } else {
            muted_xs(t("manage.wine.controls.default_none"), cx).into_any_element()
        };
        use gpui_kit::{Image, ImageFormat, img, linear_color_stop, linear_gradient};
        use std::sync::{Arc, OnceLock};
        static ART: OnceLock<Arc<Image>> = OnceLock::new();
        let app = &irori_ui::models(cx).settings.read(cx).app;
        let bin = &app.game.wine_version.bin;
        let mut policy = None;
        let mut games = Vec::new();
        if let Some(super::SystemState::Loaded {
            managed,
            detected,
            pinned_games,
            ..
        }) = &self.system
            && !bin.is_empty()
        {
            if let Some(r) = managed
                .iter()
                .find(|r| r.installation().is_some_and(|w| w.bin == *bin))
            {
                policy = Some(super::update_policy(r, cx));
                games = super::pinned_games_for_release(r, pinned_games);
            } else if detected
                .iter()
                .flat_map(|(_, list)| list)
                .any(|w| w.bin == *bin)
            {
                policy = Some(t("manage.wine.external"));
                games = pinned_games.get(bin).cloned().unwrap_or_default();
            }
        }
        let pinned = super::installed_rows::pinned_games_chip(
            "wine-hero-games".into(),
            "wine-hero-games".into(),
            games,
            true,
            cx,
        );
        let art = self.viewport_dims(window).width / window.rem_size() > 40.;
        div()
            .px_6()
            .pt_3()
            .w_full()
            .child(
                h_flex()
                    .id("wine-controls")
                    .debug_selector(|| "wine-controls".into())
                    .w_full()
                    .rounded(rems(1.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(c.hairline)
                    .bg(linear_gradient(
                        115.,
                        linear_color_stop(cx.theme().blue.opacity(0.11), 0.),
                        linear_color_stop(cx.theme().magenta.opacity(0.23), 1.),
                    ))
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .p_4()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(c.primary)
                                    .child(Icon::new(IconName::Star).small())
                                    .child(t("manage.wine.controls.default_label")),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .flex_wrap()
                                    .child(picker)
                                    .children(pinned),
                            )
                            .when_some(policy, |col, label| {
                                col.child(div().text_xs().font_semibold().child(label))
                            })
                            .when(total_installed > 0, |col| {
                                col.child(muted_xs(
                                    t("manage.wine.installed.default_inherit_note"),
                                    cx,
                                ))
                            })
                            .when(
                                total_installed == 0 && self.selected_source.is_some() && is_narrow,
                                |col| {
                                    col.child(
                                        h_flex().child(
                                            pill_btn(
                                                "wine-get-started",
                                                t("manage.wine.pane.download"),
                                            )
                                            .primary()
                                            .icon(IconName::Download)
                                            .on_click(
                                                cx.listener(|this, _, _, cx| {
                                                    this.narrow_pane = NarrowPane::Download;
                                                    cx.notify();
                                                }),
                                            ),
                                        ),
                                    )
                                },
                            ),
                    )
                    .when(art, |row| {
                        row.child(
                            img(ART
                                .get_or_init(|| {
                                    Arc::new(Image::from_bytes(
                                        ImageFormat::Svg,
                                        include_bytes!("layers.svg").to_vec(),
                                    ))
                                })
                                .clone())
                            .w(rems(15.))
                            .h(rems(8.2)),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_builds(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let (total_installed, _) = self.build_counts();
        let dims = self.viewport_dims(window);
        let (width, height) = (dims.width, dims.height);
        let rem = window.rem_size();
        let width_rem = width / rem;
        let is_narrow = self.is_narrow_builds(window) || self.selected_source.is_none();
        let page_scroll = is_narrow || (height > px(0.) && height / rem < SPLIT_MIN_HEIGHT_REM);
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
            (Some(kind), true) => div()
                .w_full()
                .child(match self.narrow_pane {
                    NarrowPane::Installed => self.render_installed_pane(false, false, window, cx),
                    NarrowPane::Download => self.render_source(kind, false, true, window, cx),
                })
                .into_any_element(),
        };

        let padded_workbench = v_flex()
            .w_full()
            .when(inner_scroll, |d| d.flex_1().min_h_0())
            .px_6()
            .py_3p5()
            .child(workbench);

        let content = v_flex()
            .id("wine-content")
            .debug_selector(|| "wine-content".into())
            .w_full()
            .children(controls)
            .child(padded_workbench);
        if page_scroll {
            page_scroll_wrap("wine-content-scroll", content)
        } else {
            content.flex_1().min_h_0().into_any_element()
        }
    }
}
