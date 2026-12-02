//! Catalog grid, search/provider/sort controls, quick topic chips (including
//! 1-click Ultrawide filtering), responsive 1/2/3-column uniform cards, and
//! rich side detail Sheet preserving scroll position.

use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_services::{ModStoreAction, ModStoreCard, StoreModProviderKind, format_compact_count};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::{CatalogLoad, ModStoreSection};

impl ModStoreSection {
    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let has_query = !self.query.trim().is_empty();

        let search_box = h_flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .w(rems(19.0))
                    .child(Input::new(&self.search_input).small()),
            )
            .when(has_query, |row| {
                row.child(
                    Button::new("mod-store-clear-search")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .label(t("manage.mod_store.clear_search"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.apply_quick_query("", w, cx);
                        })),
                )
            });

        let provider_group = h_flex()
            .items_center()
            .p_0p5()
            .gap_0p5()
            .rounded(theme.radius)
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.border)
            .children(StoreModProviderKind::FILTERS.iter().copied().map(|prov| {
                let active = self.provider == prov;
                Button::new(ElementId::Name(format!("mod-prov-{prov:?}").into()))
                    .xsmall()
                    .when(active, |b| b.outline())
                    .when(!active, |b| b.ghost())
                    .label(prov.label())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.provider != prov {
                            this.provider = prov;
                            this.load_catalog(1, false, w, cx);
                        }
                    }))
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

        let mut col = v_flex().w_full().gap_3().child(controls_row);

        match &self.catalog {
            CatalogLoad::Idle | CatalogLoad::Loading => {
                col = col.child(
                    h_flex()
                        .p_6()
                        .gap_2()
                        .items_center()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(IconName::Loader).small())
                        .child(t("manage.mod_store.loading")),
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
                    let vp_w: f32 = window.viewport_size().width.into();
                    let cols = if vp_w >= 1500.0 {
                        3
                    } else if vp_w >= 920.0 {
                        2
                    } else {
                        1
                    };
                    let cards_el: Vec<AnyElement> = page
                        .cards
                        .iter()
                        .enumerate()
                        .map(|(ix, card)| self.render_card(ix, card, window, cx))
                        .collect();
                    col = col.child(
                        div()
                            .w_full()
                            .grid()
                            .grid_cols(cols)
                            .gap_3()
                            .children(cards_el),
                    );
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
        card: &ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (bg, border, fg, muted, muted_bg, radius, radius_sm, primary) = {
            let theme = cx.theme();
            (
                theme.secondary,
                theme.border,
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius_lg,
                theme.radius,
                theme.primary,
            )
        };
        let thumb_w = rems(5.5);
        let thumb_h = rems(5.5);

        let art = card
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(thumb_w, window), false, cx));

        let thumb = div()
            .w(thumb_w)
            .h(thumb_h)
            .flex_shrink_0()
            .rounded(radius_sm)
            .overflow_hidden()
            .bg(muted_bg)
            .border_1()
            .border_color(border.opacity(0.6))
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
            });

        let running = self.is_selected_running(cx);
        let is_downloading = self.downloading_card_id.as_deref() == Some(card.id.as_str());
        let any_busy = self.downloading_card_id.is_some();
        let is_loader = is_loader_card(card);
        let is_installed = card.installed_mod_id.is_some();
        let is_free_nexus = matches!(card.action, ModStoreAction::NexusBrowser { .. });

        let card_for_dl = card.clone();
        let card_for_sheet = card.clone();
        let action_controls = if let Some(installed_id) = card.installed_mod_id.clone() {
            let mod_name = card.name.clone();
            let mut row = h_flex().items_center().gap_1p5();
            if card.has_update {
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
                .icon(if is_free_nexus {
                    IconName::ExternalLink
                } else {
                    IconName::Download
                })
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
            &[("author", card.author.as_str())],
        );

        v_flex()
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .w_full()
            .min_w_0()
            .gap_2p5()
            .p_3()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.border_color(primary.opacity(0.65)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_sheet(card_for_sheet.clone(), w, cx);
            }))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_3()
                    .items_start()
                    .child(thumb)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(fg)
                                            .truncate()
                                            .child(card.name.clone()),
                                    )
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
                                    })
                                    .child(
                                        Tag::secondary()
                                            .xsmall()
                                            .outline()
                                            .child(card.provider.label()),
                                    ),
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
                                    .when_some(card.version.clone(), |r, v| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(muted.opacity(0.8))
                                                .child(format!("· {v}")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .min_h(rems(2.1))
                                    .text_xs()
                                    .text_color(muted)
                                    .line_clamp(2)
                                    .child(if card.summary.is_empty() {
                                        t("manage.mod_store.no_description")
                                    } else {
                                        SharedString::from(card.summary.clone())
                                    }),
                            ),
                    ),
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
                            .gap_3()
                            .text_xs()
                            .text_color(muted)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Download).xsmall())
                                    .child(format_compact_count(card.downloads)),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Icon::new(IconName::Star).xsmall())
                                    .child(format_compact_count(card.likes)),
                            ),
                    )
                    .child(action_controls),
            )
            .into_any_element()
    }

    fn open_detail_sheet(&self, card: ModStoreCard, window: &mut Window, cx: &mut Context<Self>) {
        let section = cx.entity().downgrade();
        let running = self.is_selected_running(cx);
        let title = SharedString::from(card.name.clone());
        let is_free_nexus = matches!(card.action, ModStoreAction::NexusBrowser { .. });

        window.open_sheet(cx, move |sheet, w, cx| {
            let art = card
                .icon_url
                .as_deref()
                .and_then(|u| art_img(u, physical_width(rems(5.5), w), false, cx));
            let theme = cx.theme();
            let card_dl = card.clone();
            let sec_dl = section.clone();
            let page_url = card.page_url.clone();

            let dl_stat = t_args(
                "manage.mod_store.sheet.downloads",
                &[("count", &format_compact_count(card.downloads))],
            );
            let like_stat = t_args(
                "manage.mod_store.sheet.likes",
                &[("count", &format_compact_count(card.likes))],
            );

            sheet.title(title.clone()).size(rems(32.0)).child(
                v_flex()
                    .w_full()
                    .gap_4()
                    .p_4()
                    .child(
                        h_flex()
                            .items_start()
                            .gap_3()
                            .child(
                                div()
                                    .w(rems(5.5))
                                    .h(rems(5.5))
                                    .flex_shrink_0()
                                    .rounded(theme.radius)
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
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1p5()
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                Tag::secondary()
                                                    .xsmall()
                                                    .child(card.provider.label()),
                                            )
                                            .when_some(card.version.clone(), |row, v| {
                                                row.child(
                                                    Tag::secondary().xsmall().outline().child(v),
                                                )
                                            }),
                                    )
                                    .child(
                                        div().text_xs().text_color(theme.muted_foreground).child(
                                            t_args(
                                                "manage.mod_store.by_author",
                                                &[("author", card.author.as_str())],
                                            ),
                                        ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_3()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .child(dl_stat)
                                            .child(like_stat),
                                    ),
                            ),
                    )
                    .when(is_free_nexus, |col| {
                        col.child(Alert::info(
                            "mod-sheet-nexus-free",
                            t("manage.mod_store.nexus.free_hint"),
                        ))
                    })
                    .child(
                        div()
                            .p_3()
                            .rounded(theme.radius)
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(theme.border)
                            .text_sm()
                            .text_color(theme.foreground)
                            .child(if card.summary.is_empty() {
                                t("manage.mod_store.no_description")
                            } else {
                                SharedString::from(card.summary.clone())
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .when_some(card.installed_mod_id.clone(), |row, installed_id| {
                                let sec_rm = section.clone();
                                let mod_name = card.name.clone();
                                let card_upd = card.clone();
                                let sec_upd = section.clone();
                                row.when(card.has_update, |r| {
                                    r.child(
                                        Button::new("mod-sheet-update")
                                            .primary()
                                            .icon(IconName::Download)
                                            .label(t("manage.mod_store.update"))
                                            .disabled(running)
                                            .on_click(move |_, w, cx| {
                                                w.close_sheet(cx);
                                                let _ = sec_upd.update(cx, |s, cx| {
                                                    s.download_card(card_upd.clone(), w, cx);
                                                });
                                            }),
                                    )
                                })
                                .child(
                                    Button::new("mod-sheet-remove")
                                        .danger()
                                        .outline()
                                        .icon(IconName::Trash)
                                        .label(t("manage.mod_store.remove"))
                                        .disabled(running)
                                        .on_click(move |_, w, cx| {
                                            w.close_sheet(cx);
                                            let _ = sec_rm.update(cx, |s, cx| {
                                                s.request_remove_mod(
                                                    installed_id.clone(),
                                                    mod_name.clone(),
                                                    w,
                                                    cx,
                                                );
                                            });
                                        }),
                                )
                            })
                            .when(card.installed_mod_id.is_none(), |row| {
                                let btn = Button::new("mod-sheet-download")
                                    .icon(if is_free_nexus {
                                        IconName::ExternalLink
                                    } else {
                                        IconName::Download
                                    })
                                    .label(if is_free_nexus {
                                        t("manage.mod_store.get_on_nexus")
                                    } else {
                                        t("manage.mod_store.download")
                                    })
                                    .disabled(running)
                                    .on_click(move |_, w, cx| {
                                        w.close_sheet(cx);
                                        let _ = sec_dl.update(cx, |s, cx| {
                                            s.download_card(card_dl.clone(), w, cx);
                                        });
                                    });
                                row.child(if is_free_nexus {
                                    btn.outline()
                                } else {
                                    btn.primary()
                                })
                            })
                            .when_some(page_url, |row, url| {
                                row.child(
                                    Button::new("mod-sheet-open-web")
                                        .outline()
                                        .icon(IconName::ExternalLink)
                                        .label(t("manage.mod_store.open_page"))
                                        .on_click(move |_, _, cx| {
                                            if let Some(valid) = irori_ui::web_url(&url) {
                                                cx.open_url(&valid);
                                            }
                                        }),
                                )
                            }),
                    ),
            )
        });
    }
}

fn is_loader_card(card: &ModStoreCard) -> bool {
    let lower = card.name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}
