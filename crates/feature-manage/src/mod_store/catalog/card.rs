//! Compact uniform 1:1 grid cards and single-column list rows for the Mod
//! Store catalog.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement as _, ObjectFit,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_services::{ModStoreAction, ModStoreCard, format_compact_count};
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::hairline_color;

use crate::common::card;

use super::super::{ModStoreSection, ui};

/// Uniform height for every compact catalog grid card (`uniform_list`).
pub(super) const MOD_CARD_HEIGHT_REM: f32 = 11.25;
/// Uniform height for every compact catalog list row (`uniform_list`).
pub(super) const MOD_LIST_ROW_HEIGHT_REM: f32 = 4.65;

impl ModStoreSection {
    fn card_action_control(
        &self,
        id_prefix: &'static str,
        ix: usize,
        item: &ModStoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let running = self.is_selected_running(cx);
        let is_downloading = self.downloading_card_id.as_deref() == Some(item.id.as_str());
        let any_busy = self.downloading_card_id.is_some();
        let is_free_nexus = matches!(item.action, ModStoreAction::NexusBrowser { .. });
        let is_workshop = matches!(item.action, ModStoreAction::SteamWorkshopSubscribe { .. });
        let card_for_dl = item.clone();

        if item.installed_mod_id.is_some() {
            if is_workshop {
                Button::new(ElementId::Name(format!("{id_prefix}-unsub-{ix}").into()))
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::Trash)
                    .loading(is_downloading)
                    .disabled(running || any_busy)
                    .label(t("manage.mod_store.workshop.unsubscribe"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.unsubscribe_workshop_card(card_for_dl.clone(), w, cx);
                    }))
                    .into_any_element()
            } else if item.has_update {
                let label = match item.version.as_deref() {
                    Some(v) if !v.is_empty() => {
                        t_args("manage.mod_store.update_badge", &[("version", v)])
                    }
                    _ => t("manage.mod_store.update"),
                };
                Button::new(ElementId::Name(format!("{id_prefix}-upd-{ix}").into()))
                    .outline()
                    .xsmall()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .loading(is_downloading)
                    .disabled(running || any_busy)
                    .label(label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.download_card(card_for_dl.clone(), w, cx);
                    }))
                    .into_any_element()
            } else {
                ui::tonal_badge(
                    t("manage.mod_store.installed_badge"),
                    theme.success,
                    Some(IconName::Check),
                    cx,
                )
                .into_any_element()
            }
        } else {
            Button::new(ElementId::Name(format!("{id_prefix}-inst-{ix}").into()))
                .outline()
                .xsmall()
                .rounded_full()
                .icon(IconName::Download)
                .loading(is_downloading)
                .disabled(running || any_busy)
                .label(if is_free_nexus {
                    t("manage.mod_store.get_on_nexus")
                } else {
                    t("manage.mod_store.install")
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.download_card(card_for_dl.clone(), w, cx);
                }))
                .into_any_element()
        }
    }

    pub(super) fn render_card(
        &self,
        ix: usize,
        item: &ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_px = physical_width(rems(3.1), window).min(192);
        let art = item
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, icon_px, false, cx));

        let theme = cx.theme();
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let muted_bg = theme.muted;
        let radius = theme.radius;
        let primary = theme.primary;
        let info = theme.info;
        let mono = theme.mono_font_family.clone();
        let hairline = hairline_color(cx);

        let is_loader = is_loader_card(item);
        let first_cat = item.categories.first().cloned();
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", item.author.as_str())],
        );
        let card_for_detail = item.clone();
        let action_control = self.card_action_control("mod-card", ix, item, cx);

        card(cx)
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .keyboard_focusable(cx)
            .w_full()
            .h(rems(MOD_CARD_HEIGHT_REM))
            .min_w_0()
            .p_3()
            .gap_2p5()
            .cursor_pointer()
            .hover(move |s| s.border_color(primary.opacity(0.55)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_page(card_for_detail.clone(), w, cx);
            }))
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_start()
                    .gap_2p5()
                    .min_w_0()
                    .child(
                        div()
                            .w(rems(3.1))
                            .h(rems(3.1))
                            .flex_shrink_0()
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .border_1()
                            .border_color(hairline)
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
                                    .child(Icon::new(IconName::Puzzle).small())
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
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
                                            .child(SharedString::from(item.name.clone())),
                                    )
                                    .when(is_loader, |r| {
                                        r.child(ui::tonal_badge(
                                            t("manage.mod_store.loader_badge"),
                                            info,
                                            None,
                                            cx,
                                        ))
                                    })
                                    .when(!is_loader, |r| {
                                        r.when_some(first_cat, |r, cat| {
                                            r.child(ui::neutral_badge(cat, None, false, cx))
                                        })
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .truncate()
                                    .child(by_author),
                            )
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2p5()
                                    .text_xs()
                                    .font_family(mono)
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
                                            .child(Icon::new(IconName::Heart).xsmall())
                                            .child(format_compact_count(item.likes)),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h(rems(2.0))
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
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(muted)
                            .child(item.provider.label()),
                    )
                    .child(action_control),
            )
            .into_any_element()
    }

    pub(super) fn render_list_row(
        &self,
        ix: usize,
        item: &ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let icon_px = physical_width(rems(2.6), window).min(128);
        let art = item
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, icon_px, false, cx));

        let (fg, muted, muted_bg, radius, radius_lg, secondary, primary, info, mono) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.radius_lg,
                theme.secondary,
                theme.primary,
                theme.info,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = hairline_color(cx);
        let is_loader = is_loader_card(item);
        let first_cat = item.categories.first().cloned();
        let card_for_detail = item.clone();
        let action_control = self.card_action_control("mod-row", ix, item, cx);

        let subline = format!(
            "{} · {}{}",
            t_args(
                "manage.mod_store.by_author",
                &[("author", item.author.as_str())]
            ),
            item.provider.label(),
            if item.summary.is_empty() {
                String::new()
            } else {
                format!(" · {}", item.summary)
            }
        );

        h_flex()
            .id(ElementId::Name(format!("mod-list-row-{ix}").into()))
            .keyboard_focusable(cx)
            .w_full()
            .h(rems(MOD_LIST_ROW_HEIGHT_REM))
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded(radius_lg)
            .bg(secondary)
            .border_1()
            .border_color(hairline)
            .cursor_pointer()
            .hover(move |s| s.border_color(primary.opacity(0.55)))
            .on_click(cx.listener(move |this, _, w, cx| {
                this.open_detail_page(card_for_detail.clone(), w, cx);
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(rems(2.6))
                            .h(rems(2.6))
                            .flex_shrink_0()
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .border_1()
                            .border_color(hairline)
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
                                    .child(Icon::new(IconName::Puzzle).small())
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .font_semibold()
                                            .text_color(fg)
                                            .truncate()
                                            .child(SharedString::from(item.name.clone())),
                                    )
                                    .when(is_loader, |r| {
                                        r.child(ui::tonal_badge(
                                            t("manage.mod_store.loader_badge"),
                                            info,
                                            None,
                                            cx,
                                        ))
                                    })
                                    .when(!is_loader, |r| {
                                        r.when_some(first_cat, |r, cat| {
                                            r.child(ui::neutral_badge(cat, None, false, cx))
                                        })
                                    }),
                            )
                            .child(div().text_xs().text_color(muted).truncate().child(subline)),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .font_family(mono)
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
                                    .child(Icon::new(IconName::Heart).xsmall())
                                    .child(format_compact_count(item.likes)),
                            ),
                    )
                    .child(action_control),
            )
            .into_any_element()
    }
}

pub(in super::super) fn is_loader_card(card: &ModStoreCard) -> bool {
    let lower = card.name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}
