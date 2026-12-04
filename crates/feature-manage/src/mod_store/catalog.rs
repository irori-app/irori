//! Catalog grid, search/provider controls, `Recomp`-grade visual artwork cards
//! with responsive 1/2/3/4-column layout, inline Remove on installed mods, and
//! a centered detail dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems, uniform_list,
};
use irori_services::{ModStoreAction, ModStoreCard, StoreModProviderKind, format_compact_count};
use irori_ui::components::{CapsuleTab, CapsuleTabs, art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use crate::common::card;

use super::{CatalogLoad, ModStoreSection};

impl ModStoreSection {
    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let has_query = !self.query.trim().is_empty();

        let search_box = div().w(rems(24.0)).child(
            Input::new(&self.search_input)
                .px_3()
                .prefix(
                    div().pl_1().pr_0p5().flex().items_center().child(
                        Icon::new(IconName::Search)
                            .xsmall()
                            .text_color(theme.muted_foreground.opacity(0.85)),
                    ),
                )
                .cleanable(true)
                .rounded_full(),
        );

        let selected_prov_ix = StoreModProviderKind::FILTERS
            .iter()
            .position(|&p| p == self.provider)
            .unwrap_or(0);
        let provider_group = CapsuleTabs::new("mod-store-providers")
            .selected_index(selected_prov_ix)
            .children(
                StoreModProviderKind::FILTERS
                    .iter()
                    .copied()
                    .map(|prov| CapsuleTab::new(prov.label())),
            )
            .on_click(cx.listener(|this, ix: &usize, w, cx| {
                if let Some(&prov) = StoreModProviderKind::FILTERS.get(*ix)
                    && this.provider != prov
                {
                    this.provider = prov;
                    this.load_catalog(1, false, w, cx);
                }
            }));

        let results_summary = match &self.catalog {
            CatalogLoad::Ready(page) if !page.cards.is_empty() => {
                let shown = page.cards.len().to_string();
                let total = format_compact_count(page.total.max(page.cards.len()) as u64);
                Some(t_args(
                    "manage.mod_store.results_summary",
                    &[("shown", shown.as_str()), ("total", total.as_str())],
                ))
            }
            _ => None,
        };

        let controls_row = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(search_box)
                    .child(provider_group),
            )
            .when_some(results_summary, |row, summary| {
                row.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(summary),
                )
            });

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(controls_row);

        let vp_w: f32 = window.viewport_size().width.into();
        let cols = if vp_w >= 1550.0 {
            4
        } else if vp_w >= 1080.0 {
            3
        } else if vp_w >= 700.0 {
            2
        } else {
            1
        };

        match &self.catalog {
            CatalogLoad::Idle | CatalogLoad::Loading => {
                let skeleton_count = (cols as usize) * 2;
                let pulse = theme.muted.opacity(0.65);
                let pulse_soft = theme.muted.opacity(0.4);
                let sk_radius = theme.radius;
                let skeletons = (0..skeleton_count).map(|_| {
                    card(cx)
                        .w_full()
                        .gap_3()
                        .child(
                            div()
                                .w_full()
                                .h(rems(9.0))
                                .rounded(sk_radius)
                                .bg(pulse_soft),
                        )
                        .child(
                            v_flex()
                                .gap_1p5()
                                .child(div().w(rems(12.0)).h(rems(0.95)).rounded_sm().bg(pulse))
                                .child(
                                    div().w(rems(7.5)).h(rems(0.75)).rounded_sm().bg(pulse_soft),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1()
                                .child(div().w_full().h(rems(0.7)).rounded_sm().bg(pulse_soft))
                                .child(
                                    div().w(rems(14.0)).h(rems(0.7)).rounded_sm().bg(pulse_soft),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .items_center()
                                .justify_between()
                                .pt_1()
                                .child(div().w(rems(5.5)).h(rems(0.8)).rounded_sm().bg(pulse_soft))
                                .child(
                                    div()
                                        .w(rems(6.5))
                                        .h(rems(1.75))
                                        .rounded(sk_radius)
                                        .bg(pulse),
                                ),
                        )
                });
                col = col.child(
                    div()
                        .w_full()
                        .grid()
                        .grid_cols(cols)
                        .gap_3p5()
                        .children(skeletons),
                );
            }
            CatalogLoad::Failed(err) => {
                col = col.child(Alert::warning("mod-store-err", err.clone()));
            }
            CatalogLoad::Ready(page) => {
                for (ix, w) in page.warnings.iter().enumerate() {
                    col = col.child(Alert::warning(
                        ElementId::Name(format!("mod-store-warn-{ix}").into()),
                        SharedString::from(w.clone()),
                    ));
                }

                if page.cards.is_empty() {
                    let needs_nexus = self.nexus_user.is_none();
                    col = col.child(
                        v_flex()
                            .w_full()
                            .gap_2p5()
                            .p_6()
                            .rounded(theme.radius_lg)
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.foreground)
                                    .child(t("manage.mod_store.empty_catalog")),
                            )
                            .when(has_query || needs_nexus, |box_el| {
                                box_el.child(
                                    h_flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_2()
                                        .when(has_query, |r| {
                                            r.child(
                                                Button::new("mod-store-empty-clear")
                                                    .outline()
                                                    .small()
                                                    .icon(IconName::X)
                                                    .label(t("manage.mod_store.clear_search"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.apply_quick_query("", w, cx);
                                                    })),
                                            )
                                        })
                                        .when(needs_nexus, |r| {
                                            r.child(
                                                Button::new("mod-store-empty-connect-nexus")
                                                    .outline()
                                                    .small()
                                                    .icon(IconName::Link)
                                                    .label(t("manage.mod_store.nexus.connect_btn"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.open_nexus_connect_dialog(w, cx);
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(theme.muted_foreground)
                                                    .child(t("manage.mod_store.empty_nexus_hint")),
                                            )
                                        }),
                                )
                            }),
                    );
                } else {
                    let cols_usize = (cols as usize).max(1);
                    let row_count = page.cards.len().div_ceil(cols_usize);
                    let list = uniform_list(
                        "mod-store-catalog-rows",
                        row_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                            let CatalogLoad::Ready(page) = &this.catalog else {
                                return Vec::new();
                            };
                            let cards = page.cards.clone();
                            range
                                .map(|row_ix| {
                                    let start = row_ix * cols_usize;
                                    let end = (start + cols_usize).min(cards.len());
                                    let row_cards: Vec<AnyElement> = (start..end)
                                        .map(|ix| this.render_card(ix, &cards[ix], window, cx))
                                        .collect();
                                    div()
                                        .w_full()
                                        .pb_3p5()
                                        .grid()
                                        .grid_cols(cols)
                                        .gap_3p5()
                                        .children(row_cards)
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .track_scroll(&self.catalog_scroll);
                    col = col.child(list);
                }

                if page.has_more {
                    let next_page = self.page + 1;
                    col = col.child(
                        h_flex().w_full().justify_center().pt_1().child(
                            Button::new("mod-store-load-more")
                                .outline()
                                .small()
                                .loading(self.loading_more)
                                .disabled(self.loading_more)
                                .label(t("manage.mod_store.load_more"))
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.load_catalog(next_page, true, w, cx);
                                })),
                        ),
                    );
                }
            }
        }

        col.into_any_element()
    }

    fn render_card(
        &self,
        ix: usize,
        item: &ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let banner_w = rems(18.0);
        let art = item
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(banner_w, window), false, cx));

        let (bg, border, fg, muted, muted_bg, radius, primary) = {
            let theme = cx.theme();
            (
                theme.background,
                theme.border,
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.primary,
            )
        };

        let running = self.is_selected_running(cx);
        let is_downloading = self.downloading_card_id.as_deref() == Some(item.id.as_str());
        let any_busy = self.downloading_card_id.is_some();
        let is_loader = is_loader_card(item);
        let is_installed = item.installed_mod_id.is_some();
        let is_free_nexus = matches!(item.action, ModStoreAction::NexusBrowser { .. });

        let card_for_dl = item.clone();
        let card_for_dialog = item.clone();
        let action_controls = if let Some(installed_id) = item.installed_mod_id.clone() {
            let mod_name = item.name.clone();
            let mut row = h_flex().items_center().gap_1p5();
            if item.has_update {
                row = row.child(
                    Button::new(ElementId::Name(format!("mod-upd-{ix}").into()))
                        .primary()
                        .small()
                        .icon(IconName::Download)
                        .loading(is_downloading)
                        .disabled(running || any_busy)
                        .label(t("manage.mod_store.update"))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            cx.stop_propagation();
                            this.download_card(card_for_dl.clone(), w, cx);
                        })),
                );
            }
            row.child(
                Button::new(ElementId::Name(format!("mod-rm-{ix}").into()))
                    .danger()
                    .outline()
                    .small()
                    .icon(IconName::Trash)
                    .disabled(running || any_busy)
                    .label(t("manage.mod_store.remove"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.request_remove_mod(installed_id.clone(), mod_name.clone(), w, cx);
                    })),
            )
            .into_any_element()
        } else {
            let btn = Button::new(ElementId::Name(format!("mod-dl-{ix}").into()))
                .small()
                .icon(IconName::Download)
                .loading(is_downloading)
                .disabled(running || any_busy)
                .label(if is_free_nexus {
                    t("manage.mod_store.get_on_nexus")
                } else {
                    t("manage.mod_store.download")
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.download_card(card_for_dl.clone(), w, cx);
                }));
            if is_free_nexus {
                btn.outline().into_any_element()
            } else {
                btn.primary().into_any_element()
            }
        };

        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", item.author.as_str())],
        );

        let banner = div()
            .relative()
            .w_full()
            .h(rems(9.0))
            .rounded(radius)
            .overflow_hidden()
            .bg(muted_bg)
            .child(match art {
                Some(img) => img
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(muted)
                    .child(Icon::new(IconName::Puzzle).large())
                    .into_any_element(),
            })
            .child(div().absolute().inset_0().bg(linear_gradient(
                180.,
                linear_color_stop(bg.opacity(0.0), 0.45),
                linear_color_stop(bg.opacity(0.75), 1.0),
            )))
            .child(
                h_flex()
                    .absolute()
                    .top_2()
                    .left_2()
                    .right_2()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .when(is_installed, |r| {
                                r.child(
                                    Tag::success()
                                        .xsmall()
                                        .child(t("manage.mod_store.installed_badge")),
                                )
                            })
                            .when(is_loader, |r| {
                                r.child(
                                    Tag::info()
                                        .xsmall()
                                        .child(t("manage.mod_store.loader_badge")),
                                )
                            }),
                    )
                    .child(Tag::secondary().xsmall().child(item.provider.label())),
            );

        card(cx)
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .w_full()
            .min_w_0()
            .p_3()
            .gap_2p5()
            .cursor_pointer()
            .hover(move |s| s.border_color(primary))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_dialog(card_for_dialog.clone(), w, cx);
            }))
            .child(banner)
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(fg)
                            .truncate()
                            .child(item.name.clone()),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .truncate()
                                    .child(by_author),
                            )
                            .when_some(item.version.clone(), |r, v| {
                                r.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted.opacity(0.8))
                                        .child(format!("· {v}")),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h(rems(2.1))
                    .overflow_hidden()
                    .text_xs()
                    .text_color(muted)
                    .line_clamp(2)
                    .child(if item.summary.is_empty() {
                        t("manage.mod_store.no_description")
                    } else {
                        SharedString::from(item.summary.clone())
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(border.opacity(0.5))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2p5()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Download).xsmall())
                                    .child(format_compact_count(item.downloads)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Star).xsmall())
                                    .child(format_compact_count(item.likes)),
                            ),
                    )
                    .child(action_controls),
            )
            .into_any_element()
    }

    fn open_detail_dialog(&self, item: ModStoreCard, window: &mut Window, cx: &mut Context<Self>) {
        let section = cx.entity().downgrade();
        let selected_game = self.selected_game.clone();
        let running = self.is_selected_running(cx);
        let title = SharedString::from(item.name.clone());
        let is_free_nexus = matches!(item.action, ModStoreAction::NexusBrowser { .. });
        let width = window.rem_size() * 38.;
        let images = self.images.clone();

        window.open_dialog(cx, move |dialog, w, cx| {
            let art = item
                .icon_url
                .as_deref()
                .and_then(|u| art_img(u, physical_width(rems(34.0), w), false, cx));
            let theme = cx.theme();
            let card_dl = item.clone();
            let sec_dl = section.clone();
            let page_url = item.page_url.clone();
            let show_open_page =
                page_url.is_some() && !(is_free_nexus && item.installed_mod_id.is_none());

            let dl_stat = t_args(
                "manage.mod_store.sheet.downloads",
                &[("count", &format_compact_count(item.downloads))],
            );
            let like_stat = t_args(
                "manage.mod_store.sheet.likes",
                &[("count", &format_compact_count(item.likes))],
            );

            let mut footer = DialogFooter::new();
            if show_open_page && let Some(url) = page_url {
                let is_nexus = item.provider == StoreModProviderKind::Nexus;
                let nexus_job = match (&item.action, selected_game.clone()) {
                    (
                        ModStoreAction::NexusBrowser { domain, mod_id, .. }
                        | ModStoreAction::DirectNexus { domain, mod_id, .. },
                        Some(game_id),
                    ) => Some(super::nexus_window::PendingNexusJob {
                        game_id,
                        domain: domain.clone(),
                        mod_id: *mod_id,
                        mod_name: item.name.clone(),
                        version: item.version.clone(),
                        author: (!item.author.is_empty()).then(|| item.author.clone()),
                        summary: (!item.summary.is_empty()).then(|| item.summary.clone()),
                    }),
                    _ => None,
                };
                let sec_web = section.clone();
                footer = footer.child(
                    Button::new("mod-dialog-open-web")
                        .outline()
                        .rounded(gpui_kit::px(999.0))
                        .icon(IconName::ExternalLink)
                        .label(t("manage.mod_store.open_page"))
                        .on_click(move |_, w, cx| {
                            if is_nexus {
                                let opened = if let Some(job) = nexus_job.clone() {
                                    super::nexus_window::open_nexus_mod_window(
                                        job,
                                        url.clone(),
                                        sec_web.clone(),
                                        w,
                                        cx,
                                    )
                                } else {
                                    super::nexus_window::open_nexus_page(
                                        url.clone(),
                                        sec_web.clone(),
                                        w,
                                        cx,
                                    )
                                };
                                if opened {
                                    return;
                                }
                            }
                            if let Some(valid) = irori_ui::web_url(&url) {
                                cx.open_url(&valid);
                            }
                        }),
                );
            }

            if let Some(installed_id) = item.installed_mod_id.clone() {
                let sec_rm = section.clone();
                let mod_name = item.name.clone();
                let card_upd = item.clone();
                let sec_upd = section.clone();
                if item.has_update {
                    footer = footer.child(
                        Button::new("mod-dialog-update")
                            .primary()
                            .rounded(gpui_kit::px(999.0))
                            .icon(IconName::Download)
                            .label(t("manage.mod_store.update"))
                            .disabled(running)
                            .on_click(move |_, w, cx| {
                                w.close_dialog(cx);
                                let _ = sec_upd.update(cx, |s, cx| {
                                    s.download_card(card_upd.clone(), w, cx);
                                });
                            }),
                    );
                }
                footer = footer.child(
                    Button::new("mod-dialog-remove")
                        .danger()
                        .outline()
                        .rounded(gpui_kit::px(999.0))
                        .icon(IconName::Trash)
                        .label(t("manage.mod_store.remove"))
                        .disabled(running)
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = sec_rm.update(cx, |s, cx| {
                                s.request_remove_mod(installed_id.clone(), mod_name.clone(), w, cx);
                            });
                        }),
                );
            } else {
                footer = footer.child(
                    Button::new("mod-dialog-download")
                        .primary()
                        .rounded(gpui_kit::px(999.0))
                        .icon(IconName::Download)
                        .label(if is_free_nexus {
                            t("manage.mod_store.get_on_nexus")
                        } else {
                            t("manage.mod_store.download")
                        })
                        .disabled(running)
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = sec_dl.update(cx, |s, cx| {
                                s.download_card(card_dl.clone(), w, cx);
                            });
                        }),
                );
            }

            let summary_text = if item.summary.is_empty() {
                t("manage.mod_store.no_description")
            } else {
                SharedString::from(item.summary.clone())
            };
            let long_summary = item.summary.len() > 260;
            let desc_box: AnyElement = {
                let base = div()
                    .w_full()
                    .p_3p5()
                    .rounded(theme.radius)
                    .bg(theme.secondary)
                    .border_1()
                    .border_color(theme.border)
                    .text_sm()
                    .text_color(theme.foreground)
                    .child(summary_text);
                if long_summary {
                    base.max_h(rems(12.0))
                        .overflow_y_scrollbar()
                        .into_any_element()
                } else {
                    base.into_any_element()
                }
            };

            dialog.title(title.clone()).width(width).child(
                v_flex()
                    .image_cache(images.clone())
                    .w_full()
                    .gap_3p5()
                    .child(
                        div()
                            .relative()
                            .flex_shrink_0()
                            .w_full()
                            .h(rems(14.5))
                            .rounded(theme.radius_lg)
                            .overflow_hidden()
                            .bg(theme.muted)
                            .border_1()
                            .border_color(theme.border)
                            .child(match art {
                                Some(img) => img
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(theme.muted_foreground)
                                    .child(Icon::new(IconName::Puzzle).large())
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(Tag::secondary().xsmall().child(item.provider.label()))
                                    .when_some(item.version.clone(), |row, v| {
                                        row.child(Tag::secondary().xsmall().outline().child(v))
                                    })
                                    .when(item.installed_mod_id.is_some(), |row| {
                                        row.child(
                                            Tag::success()
                                                .xsmall()
                                                .child(t("manage.mod_store.installed_badge")),
                                        )
                                    })
                                    .child(
                                        div().text_xs().text_color(theme.muted_foreground).child(
                                            t_args(
                                                "manage.mod_store.by_author",
                                                &[("author", item.author.as_str())],
                                            ),
                                        ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_3()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1()
                                            .child(Icon::new(IconName::Download).xsmall())
                                            .child(dl_stat),
                                    )
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .gap_1()
                                            .child(Icon::new(IconName::Star).xsmall())
                                            .child(like_stat),
                                    ),
                            ),
                    )
                    .child(desc_box)
                    .when(is_free_nexus && item.installed_mod_id.is_none(), |col| {
                        col.child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t("manage.mod_store.nexus.free_hint")),
                        )
                    })
                    .child(footer),
            )
        });
    }
}

fn is_loader_card(card: &ModStoreCard) -> bool {
    let lower = card.name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}
