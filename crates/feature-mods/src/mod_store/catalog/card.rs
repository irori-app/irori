//! Art-led uniform grid cards and single-column list rows for the Mod Store catalog.

use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, Size, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, ElementId, InteractiveElement as _,
    IntoElement as _, ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, rems,
};
use irori_services_mods::{ModStoreAction, ModStoreCard};
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::KeyboardFocusable as _;
use irori_ui::surface::{hairline_strong, surface_box};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn_xs, card, muted_xs, row_between, title_sm};

use super::super::selection::card_skip_reason;
use super::super::{ModStoreSection, ui};
use super::bulk_bar::skip_reason_label;

/// Uniform height for every compact catalog grid card (`uniform_list`).
pub(super) const MOD_CARD_HEIGHT_REM: f32 = 20.5;
/// Uniform height for every compact catalog list row (`uniform_list`).
pub(super) const MOD_LIST_ROW_HEIGHT_REM: f32 = 4.65;

fn loader_or_cat_badge(item: &ModStoreCard, c: &UiColors, cx: &App) -> Option<Div> {
    if is_loader_card(item) {
        Some(ui::tonal_badge(
            t("manage.mod_store.loader_badge"),
            c.info,
            None,
            cx,
        ))
    } else {
        item.categories
            .first()
            .map(|cat| ui::neutral_badge(cat.clone(), None, false, cx))
    }
}

fn stats_strip(item: &ModStoreCard, cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .items_center()
        .gap_2p5()
        .text_xs()
        .font_family(t.mono_font_family.clone())
        .text_color(t.muted_foreground)
        .child(ui::metric_chip(IconName::Download, item.downloads))
        .child(ui::metric_chip(IconName::Heart, item.likes))
}

fn card_art(item: &ModStoreCard, rem: f32, max_px: u32, window: &Window, cx: &mut App) -> Div {
    let art = item
        .icon_url
        .as_deref()
        .and_then(|u| art_img(u, physical_width(rems(rem), window).min(max_px), false, cx));
    ui::sized_art_frame(art, rems(rem), rems(rem), IconName::Puzzle, Size::Small, cx)
}

fn catalog_art(item: &ModStoreCard, window: &Window, cx: &mut App) -> Div {
    let c = UiColors::of(cx);
    let radius = cx.theme().radius;
    let art = item
        .icon_url
        .as_deref()
        .and_then(|url| art_img(url, physical_width(rems(21.), window).min(512), false, cx));
    let frame = div()
        .relative()
        .w_full()
        .h(rems(8.))
        .flex_shrink_0()
        .rounded(radius)
        .overflow_hidden()
        .bg(c.primary.opacity(0.075))
        .flex()
        .items_center()
        .justify_center();
    match art {
        Some(img) => {
            let fit = if matches!(item.action, ModStoreAction::DirectThunderstore { .. }) {
                ObjectFit::Contain
            } else {
                ObjectFit::Cover
            };
            frame.child(img.size_full().rounded(radius).object_fit(fit))
        }
        None => frame.child(Icon::new(IconName::Puzzle).large().text_color(c.primary)),
    }
}

fn selection_indicator(picked: bool, cx: &App) -> Div {
    let c = UiColors::of(cx);
    div()
        .w(rems(1.1))
        .h(rems(1.1))
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .when(picked, |d| {
            d.bg(c.primary)
                .border_color(c.primary)
                .text_color(cx.theme().primary_foreground)
                .child(Icon::new(IconName::Check).xsmall())
        })
        .when(!picked, |d| d.border_color(hairline_strong(cx)))
}

fn selection_status_badge(item: &ModStoreCard, cx: &App) -> Option<AnyElement> {
    if item.installed_mod_id.is_some() && !item.has_update {
        return Some(
            ui::tonal_badge(
                t("manage.mod_store.installed_badge"),
                cx.theme().success,
                Some(IconName::Check),
                cx,
            )
            .into_any_element(),
        );
    }
    if item.installed_mod_id.is_some() && item.has_update {
        let label = match item.version.as_deref() {
            Some(v) if !v.is_empty() => t_args("manage.mod_store.update_badge", &[("version", v)]),
            _ => t("manage.mod_store.update"),
        };
        return Some(
            ui::tonal_badge(label, UiColors::of(cx).info, Some(IconName::RefreshCw), cx)
                .into_any_element(),
        );
    }
    if matches!(item.action, ModStoreAction::NexusBrowser { .. }) {
        return Some(
            ui::neutral_badge(t("manage.mod_store.get_on_nexus"), None, false, cx)
                .into_any_element(),
        );
    }
    None
}

impl ModStoreSection {
    fn card_action_control(
        &self,
        id_prefix: &'static str,
        ix: usize,
        item: &ModStoreCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running = self.is_selected_running(cx);
        let is_downloading = self.downloading_card_id.as_deref() == Some(item.id.as_str());
        let disabled = running || self.downloading_card_id.is_some() || self.bulk.is_some();
        let is_workshop = matches!(item.action, ModStoreAction::SteamWorkshopSubscribe { .. });
        let card_for_dl = item.clone();

        if item.installed_mod_id.is_some() && is_workshop {
            return CapsuleBtn {
                loading: is_downloading,
                disabled,
                ..cap_btn_xs(
                    ElementId::Name(format!("{id_prefix}-unsub-{ix}").into()),
                    CapsuleBtnVariant::Outline,
                    Some(IconName::Trash),
                    t("manage.mod_store.workshop.unsubscribe"),
                    cx.listener(move |this, _, w, cx| {
                        cx.stop_propagation();
                        this.unsubscribe_workshop_card(card_for_dl.clone(), w, cx);
                    }),
                )
            }
            .into_any_element();
        }
        if item.installed_mod_id.is_some() && !item.has_update {
            return ui::tonal_badge(
                t("manage.mod_store.installed_badge"),
                cx.theme().success,
                Some(IconName::Check),
                cx,
            )
            .into_any_element();
        }
        let (id_part, icon, label) = if item.installed_mod_id.is_some() {
            let label = match item.version.as_deref() {
                Some(v) if !v.is_empty() => {
                    t_args("manage.mod_store.update_badge", &[("version", v)])
                }
                _ => t("manage.mod_store.update"),
            };
            ("upd", IconName::RefreshCw, label)
        } else {
            let label = if matches!(item.action, ModStoreAction::NexusBrowser { .. }) {
                t("manage.mod_store.get_on_nexus")
            } else {
                t("manage.mod_store.install")
            };
            ("inst", IconName::Download, label)
        };
        CapsuleBtn {
            loading: is_downloading,
            disabled,
            ..cap_btn_xs(
                ElementId::Name(format!("{id_prefix}-{id_part}-{ix}").into()),
                CapsuleBtnVariant::Primary,
                Some(icon),
                label,
                cx.listener(move |this, _, w, cx| {
                    cx.stop_propagation();
                    this.download_card(card_for_dl.clone(), w, cx);
                }),
            )
        }
        .into_any_element()
    }

    pub(super) fn render_card(
        &self,
        ix: usize,
        item: &ModStoreCard,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", item.author.as_str())],
        );
        let selecting = self.selection.is_active();
        let skip_reason = selecting.then(|| card_skip_reason(item)).flatten();
        let ineligible = skip_reason.is_some();
        let picked = selecting && !ineligible && self.selection.contains(&item.id);
        let card_for_click = item.clone();
        let footer_control: Option<AnyElement> = if selecting {
            selection_status_badge(item, cx)
        } else {
            Some(self.card_action_control("mod-card", ix, item, cx))
        };

        card(cx)
            .id(ElementId::Name(format!("mod-card-{ix}").into()))
            .debug_selector(move || format!("mod-catalog-tile-{ix}"))
            .keyboard_focusable(cx)
            .w_full()
            .h(rems(MOD_CARD_HEIGHT_REM))
            .min_w_0()
            .p_3()
            .gap_2p5()
            .when(picked, |s| {
                s.border_color(c.primary).bg(c.primary.opacity(0.06))
            })
            .when(ineligible, |s| s.opacity(0.55).cursor_default())
            .when(!ineligible, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.border_color(c.primary.opacity(0.55)))
            })
            .when_some(skip_reason, |s, reason| {
                let tip = skip_reason_label(reason);
                s.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.handle_card_click(card_for_click.clone(), e.modifiers(), w, cx);
            }))
            .child(
                catalog_art(item, window, cx).child(
                    h_flex()
                        .absolute()
                        .top_2()
                        .left_2()
                        .right_2()
                        .justify_between()
                        .when(selecting && !ineligible, |r| {
                            r.child(
                                div()
                                    .rounded_full()
                                    .bg(c.bg)
                                    .child(selection_indicator(picked, cx)),
                            )
                        }),
                ),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .w_full()
                    .gap_0p5()
                    .flex_shrink_0()
                    .child(
                        title_sm(item.name.clone())
                            .w_full()
                            .truncate()
                            .text_color(c.fg),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .min_w_0()
                            .child(muted_xs(by_author, cx).min_w_0().truncate())
                            .child(
                                muted_xs(format!("· {}", item.provider.label()), cx)
                                    .flex_shrink_0(),
                            ),
                    ),
            )
            .child(
                muted_xs(
                    if item.summary.is_empty() {
                        t("manage.mod_store.no_description")
                    } else {
                        SharedString::from(item.summary.clone())
                    },
                    cx,
                )
                .flex_1()
                .w_full()
                .min_h(rems(2.0))
                .overflow_hidden()
                .line_clamp(2),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(rems(1.4))
                    .overflow_hidden()
                    .children(loader_or_cat_badge(item, &c, cx)),
            )
            .child(
                row_between()
                    .flex_shrink_0()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(c.hairline)
                    .child(stats_strip(item, cx))
                    .children(footer_control),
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
        let c = UiColors::of(cx);
        let selecting = self.selection.is_active();
        let skip_reason = selecting.then(|| card_skip_reason(item)).flatten();
        let ineligible = skip_reason.is_some();
        let picked = selecting && !ineligible && self.selection.contains(&item.id);
        let card_for_click = item.clone();
        let trailing_control: Option<AnyElement> = if selecting {
            selection_status_badge(item, cx)
        } else {
            Some(self.card_action_control("mod-row", ix, item, cx))
        };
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

        surface_box(cx)
            .flex()
            .flex_row()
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
            .when(picked, |s| {
                s.border_color(c.primary).bg(c.primary.opacity(0.06))
            })
            .when(ineligible, |s| s.opacity(0.55).cursor_default())
            .when(!ineligible, |s| {
                s.cursor_pointer()
                    .hover(move |s| s.border_color(c.primary.opacity(0.55)))
            })
            .when_some(skip_reason, |s, reason| {
                let tip = skip_reason_label(reason);
                s.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                this.handle_card_click(card_for_click.clone(), e.modifiers(), w, cx);
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3()
                    .when(selecting && !ineligible, |r| {
                        r.child(selection_indicator(picked, cx))
                    })
                    .child(card_art(item, 2.6, 128, window, cx))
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
                                    .child(title_sm(item.name.clone()).min_w_0().text_color(c.fg))
                                    .children(loader_or_cat_badge(item, &c, cx)),
                            )
                            .child(muted_xs(subline, cx).truncate()),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2p5()
                    .child(stats_strip(item, cx).gap_2())
                    .children(trailing_control),
            )
            .into_any_element()
    }
}

pub(in super::super) fn is_loader_card(card: &ModStoreCard) -> bool {
    let lower = card.name.to_ascii_lowercase();
    lower.contains("bepinexpack") || lower == "melonloader"
}
