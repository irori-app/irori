//! Catalog grid, search/provider/sort controls, `Recomp`-style horizontal
//! artwork cards with standardized primary `"Download"` button, and side detail
//! Sheet preserving scroll position.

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
use irori_services::{
    ModStoreAction, ModStoreCard, StoreModProviderKind, StoreModSort, format_compact_count,
};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::{CatalogLoad, ModStoreSection};

impl ModStoreSection {
    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let controls = h_flex()
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .w(rems(16.0))
                    .child(Input::new(&self.search_input).small()),
            )
            .child(h_flex().flex_wrap().items_center().gap_1().children(
                StoreModProviderKind::FILTERS.iter().copied().map(|prov| {
                    let active = self.provider == prov;
                    Button::new(ElementId::Name(format!("mod-prov-{prov:?}").into()))
                        .xsmall()
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.outline())
                        .label(prov.label())
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if this.provider != prov {
                                this.provider = prov;
                                this.load_catalog(1, false, w, cx);
                            }
                        }))
                }),
            ))
            .child(h_flex().flex_wrap().items_center().gap_1().children(
                StoreModSort::ALL.iter().copied().map(|s| {
                    let active = self.sort == s;
                    Button::new(ElementId::Name(format!("mod-sort-{s:?}").into()))
                        .xsmall()
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.ghost())
                        .label(sort_label(s))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if this.sort != s {
                                this.sort = s;
                                this.load_catalog(1, false, w, cx);
                            }
                        }))
                }),
            ));

        let mut col = v_flex().w_full().gap_3().child(controls);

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
                            .rounded(theme.radius)
                            .bg(theme.secondary)
                            .border_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.foreground)
                                    .child(t("manage.mod_store.empty_catalog")),
                            )
                            .when(needs_nexus, |box_el| {
                                box_el.child(
                                    h_flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Button::new("mod-store-empty-connect-nexus")
                                                .primary()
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
                                        ),
                                )
                            }),
                    );
                } else {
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
                            .grid_cols(2)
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
        window: &Window,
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
        let thumb_w = rems(6.0);
        let thumb_h = rems(6.0);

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

        let btn_label = if card.installed_mod_id.is_some() && !card.has_update {
            t("manage.mod_store.installed_badge")
        } else if card.has_update {
            t("manage.mod_store.update")
        } else {
            t("manage.mod_store.download")
        };

        let card_for_dl = card.clone();
        let card_for_sheet = card.clone();
        let action_btn = Button::new(ElementId::Name(format!("mod-dl-{ix}").into()))
            .small()
            .when(card.installed_mod_id.is_none() || card.has_update, |b| {
                b.primary()
            })
            .when(card.installed_mod_id.is_some() && !card.has_update, |b| {
                b.outline()
            })
            .icon(if card.installed_mod_id.is_some() && !card.has_update {
                IconName::Check
            } else {
                IconName::Download
            })
            .loading(is_downloading)
            .disabled(running || any_busy)
            .label(btn_label)
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                this.download_card(card_for_dl.clone(), w, cx);
            }));

        let stats_text = format!(
            "{} · {} ★",
            format_compact_count(card.downloads),
            format_compact_count(card.likes)
        );
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", card.author.as_str())],
        );

        h_flex()
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .w_full()
            .min_w_0()
            .gap_3()
            .p_3()
            .rounded(radius)
            .bg(bg)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.border_color(primary.opacity(0.6)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_sheet(card_for_sheet.clone(), w, cx);
            }))
            .child(thumb)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .justify_between()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_0p5()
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
                                    .child(
                                        Tag::secondary()
                                            .xsmall()
                                            .outline()
                                            .child(card.provider.label()),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .truncate()
                                    .child(by_author),
                            )
                            .when(!card.summary.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .line_clamp(2)
                                        .child(card.summary.clone()),
                                )
                            }),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .pt_1()
                            .child(div().text_xs().text_color(muted).child(stats_text))
                            .child(action_btn),
                    ),
            )
            .into_any_element()
    }

    fn open_detail_sheet(&self, card: ModStoreCard, window: &mut Window, cx: &mut Context<Self>) {
        let section = cx.entity().downgrade();
        let running = self.is_selected_running(cx);
        let title = SharedString::from(card.name.clone());
        let is_free_nexus = matches!(card.action, ModStoreAction::NexusBrowser { .. });

        window.open_sheet(cx, move |sheet, _, cx| {
            let theme = cx.theme();
            let card_dl = card.clone();
            let sec_dl = section.clone();
            let page_url = card.page_url.clone();

            sheet.title(title.clone()).size(rems(30.0)).child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .p_4()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .child(Tag::secondary().xsmall().child(card.provider.label()))
                            .when_some(card.version.clone(), |row, v| {
                                row.child(Tag::secondary().xsmall().outline().child(v))
                            })
                            .child(div().text_xs().text_color(theme.muted_foreground).child(
                                t_args(
                                    "manage.mod_store.by_author",
                                    &[("author", card.author.as_str())],
                                ),
                            )),
                    )
                    .when(is_free_nexus, |col| {
                        col.child(Alert::info(
                            "mod-sheet-nexus-free",
                            t("manage.mod_store.nexus.free_hint"),
                        ))
                    })
                    .child(div().text_sm().text_color(theme.foreground).child(
                        if card.summary.is_empty() {
                            t("manage.mod_store.no_description")
                        } else {
                            SharedString::from(card.summary.clone())
                        },
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .pt_2()
                            .child(
                                Button::new("mod-sheet-download")
                                    .primary()
                                    .icon(IconName::Download)
                                    .label(t("manage.mod_store.download"))
                                    .disabled(running)
                                    .on_click(move |_, w, cx| {
                                        w.close_sheet(cx);
                                        let _ = sec_dl.update(cx, |s, cx| {
                                            s.download_card(card_dl.clone(), w, cx);
                                        });
                                    }),
                            )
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

fn sort_label(sort: StoreModSort) -> SharedString {
    match sort {
        StoreModSort::Popular => t("manage.mod_store.sort.popular"),
        StoreModSort::Updated => t("manage.mod_store.sort.updated"),
        StoreModSort::Downloads => t("manage.mod_store.sort.downloads"),
        StoreModSort::Endorsements => t("manage.mod_store.sort.endorsements"),
    }
}
