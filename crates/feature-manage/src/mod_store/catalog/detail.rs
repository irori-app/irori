//! Centered mod detail dialog opened when clicking a card in the Mod Store
//! catalog grid.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, IntoElement as _, ObjectFit, ParentElement as _, SharedString,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_services::{ModStoreAction, ModStoreCard, StoreModProviderKind, format_compact_count};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};

use super::super::{ModStoreSection, nexus_window};

impl ModStoreSection {
    pub(super) fn open_detail_dialog(
        &self,
        item: ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
                    ) => Some(nexus_window::PendingNexusJob {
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
                                    nexus_window::open_nexus_mod_window(
                                        job,
                                        url.clone(),
                                        sec_web.clone(),
                                        w,
                                        cx,
                                    )
                                } else {
                                    nexus_window::open_nexus_page(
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
