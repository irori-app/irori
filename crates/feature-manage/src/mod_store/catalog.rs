//! Catalog grid, search/provider controls, `Recomp`-grade visual artwork cards
//! with responsive 1/2/3/4-column layout, inline Remove on installed mods, and
//! a centered detail dialog.

mod detail;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, linear_color_stop, linear_gradient, rems, uniform_list,
};
use irori_services::{ModStoreAction, ModStoreCard, StoreModProviderKind, format_compact_count};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

use crate::common::{capsule_input, card, info_tip, segmented_pill, segmented_track};

use super::game_rail::GAME_RAIL_WIDTH_REM;
use super::{CatalogLoad, ModStoreSection, ui};

/// Fixed height for every catalog card so `uniform_list` measures a stable row
/// height instead of collapsing cards with `overflow_hidden()`.
const MOD_CARD_HEIGHT_REM: f32 = 19.5;

impl ModStoreSection {
    pub(super) fn render_catalog(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let primary = theme.primary;
        let muted = theme.muted_foreground;
        let has_query = !self.query.trim().is_empty();

        let search_icon = Icon::new(IconName::Search)
            .xsmall()
            .text_color(muted.opacity(0.85))
            .into_any_element();
        let search_box = div().w(rems(16.0)).flex_shrink_0().child(capsule_input(
            &self.search_input,
            Some(search_icon),
            true,
            true,
            window,
            cx,
        ));

        let provider_group = segmented_track(cx).id("mod-store-providers").children(
            StoreModProviderKind::FILTERS
                .iter()
                .copied()
                .enumerate()
                .map(|(ix, prov)| {
                    let active = self.provider == prov;
                    segmented_pill(
                        ElementId::Name(format!("mod-store-prov-{ix}").into()),
                        active,
                        primary,
                        cx,
                    )
                    .child(prov.label())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.provider != prov {
                            this.provider = prov;
                            this.load_catalog(1, false, w, cx);
                        }
                    }))
                }),
        );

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

        let game_title = self.selected_game_title();
        let controls_row = h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                h_flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when_some(game_title, |row, title| {
                        row.child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .max_w(rems(16.0))
                                .truncate()
                                .child(title),
                        )
                    })
                    .when_some(results_summary, |row, summary| {
                        row.child(ui::neutral_badge(summary, None, true, cx))
                    })
                    .child(provider_group),
            )
            .child(search_box);

        let mut col = v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_3()
            .child(controls_row);

        let rem_px: f32 = window.rem_size().into();
        let vis_w_px: f32 = irori_ui::style::visible_size(window).width.into();
        let avail_rem = (vis_w_px / rem_px.max(1.0) - GAME_RAIL_WIDTH_REM - 4.5).max(16.0);
        let cols = ((avail_rem / 16.5).floor() as u16).clamp(1, 6);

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
                                .child(div().w(rems(6.5)).h(rems(1.75)).rounded_full().bg(pulse)),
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
                col = col.child(ui::status_banner(
                    "mod-store-err",
                    IconName::TriangleAlert,
                    theme.warning,
                    err.clone(),
                    None,
                    cx,
                ));
            }
            CatalogLoad::Ready(page) => {
                for (ix, w) in page.warnings.iter().enumerate() {
                    col = col.child(ui::status_banner(
                        ElementId::Name(format!("mod-store-warn-{ix}").into()),
                        IconName::TriangleAlert,
                        theme.warning,
                        SharedString::from(w.clone()),
                        None,
                        cx,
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
                            .border_color(hairline_color(cx))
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
                                                    .rounded_full()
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
                                                    .rounded_full()
                                                    .icon(IconName::Link)
                                                    .label(t("manage.mod_store.nexus.connect_btn"))
                                                    .on_click(cx.listener(|this, _, w, cx| {
                                                        this.open_nexus_connect_dialog(w, cx);
                                                    })),
                                            )
                                            .child(
                                                info_tip(
                                                    "mod-store-empty-nexus",
                                                    t("manage.mod_store.empty_nexus_hint"),
                                                    cx,
                                                ),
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
                                        .pr_1()
                                        .grid()
                                        .grid_cols(cols)
                                        .gap_3p5()
                                        .children(row_cards)
                                        .into_any_element()
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.catalog_scroll);
                    col = col.child(div().flex_1().min_h_0().w_full().child(list));
                }

                if page.has_more {
                    let next_page = self.page + 1;
                    col = col.child(
                        h_flex()
                            .w_full()
                            .flex_shrink_0()
                            .justify_center()
                            .pt_1()
                            .child(
                                Button::new("mod-store-load-more")
                                    .outline()
                                    .small()
                                    .rounded_full()
                                    .icon(IconName::ChevronDown)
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
            .and_then(|u| art_img(u, physical_width(banner_w, window).min(480), false, cx));

        let (bg, fg, muted, muted_bg, radius, primary, success, info) = {
            let theme = cx.theme();
            (
                theme.background,
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.primary,
                theme.success,
                theme.info,
            )
        };
        let hairline = hairline_color(cx);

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
                        .rounded_full()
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
                    .rounded_full()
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
                .rounded_full()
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
            .flex_shrink_0()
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
                                r.child(ui::tonal_badge(
                                    t("manage.mod_store.installed_badge"),
                                    success,
                                    Some(IconName::Check),
                                    cx,
                                ))
                            })
                            .when(is_loader, |r| {
                                r.child(ui::tonal_badge(
                                    t("manage.mod_store.loader_badge"),
                                    info,
                                    None,
                                    cx,
                                ))
                            }),
                    )
                    .child(ui::neutral_badge(item.provider.label(), None, false, cx)),
            );

        card(cx)
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .w_full()
            .h(rems(MOD_CARD_HEIGHT_REM))
            .min_w_0()
            .p_3()
            .gap_2p5()
            .cursor_pointer()
            .hover(move |s| s.border_color(primary.opacity(0.55)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_dialog(card_for_dialog.clone(), w, cx);
            }))
            .child(banner)
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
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
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(hairline)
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
}

fn is_loader_card(card: &ModStoreCard) -> bool {
    let lower = card.name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}
