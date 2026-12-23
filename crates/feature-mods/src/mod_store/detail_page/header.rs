//! Top breadcrumb bar and hero header card for the inline Mod Detail page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Size, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Styled as _, Window, div, rems,
};
use irori_services_mods::ModsServiceExt as _;
use irori_services_mods::{ModStoreAction, ModStoreCard, ModStoreDetail};
use irori_ui::backend;
use irori_ui::components::{CapsuleBtn, CapsuleBtnVariant, art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::theme::UiColors;

use crate::common::{cap_btn, muted_xs, row_between, tonal_secondary_btn};

use super::super::{ModStoreSection, ui};

impl ModStoreSection {
    /// Render the breadcrumb top bar and hero header card for `card`.
    pub(super) fn render_detail_header(
        &self,
        card: &ModStoreCard,
        loaded: Option<&ModStoreDetail>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        let icon_art = card
            .icon_url
            .as_deref()
            .and_then(|u| art_img(u, physical_width(rems(4.5), window).min(256), false, cx));
        let c = UiColors::of(cx);
        let mono = cx.theme().mono_font_family.clone();
        let disabled = !self.selected_game_info().is_some_and(|g| g.is_installed)
            || self.is_selected_running(cx)
            || self.downloading_card_id.is_some();
        let is_downloading = self.downloading_card_id.as_deref() == Some(card.id.as_str());
        let is_free_nexus = matches!(card.action, ModStoreAction::NexusBrowser { .. });
        let is_workshop = matches!(card.action, ModStoreAction::SteamWorkshopSubscribe { .. });

        let game_title = self
            .selected_game_title()
            .unwrap_or_else(|| t("manage.mod_store.tab.catalog"));
        let top_bar = h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(cap_btn(
                "mod-detail-back",
                CapsuleBtnVariant::Outline,
                Some(IconName::ArrowLeft),
                game_title,
                cx.listener(|this, _, _, cx| this.close_detail_page(cx)),
            ))
            .child(muted_xs("/", cx))
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(c.fg)
                    .truncate()
                    .child(SharedString::from(card.name.clone())),
            )
            .into_any_element();

        let categories = loaded
            .map(|d| d.categories.as_slice())
            .filter(|cats| !cats.is_empty())
            .unwrap_or(card.categories.as_slice());
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", card.author.as_str())],
        );

        let primary_cta: AnyElement = if let Some(ins_ver) = card.installed_version.as_deref() {
            if card.has_update
                && let Some(latest) = card.version.as_deref()
            {
                let c_dl = card.clone();
                CapsuleBtn {
                    loading: is_downloading,
                    disabled,
                    ..cap_btn(
                        "mod-detail-update",
                        CapsuleBtnVariant::Primary,
                        Some(IconName::RefreshCw),
                        t_args(
                            "manage.mod_store.detail.update_range",
                            &[("from", ins_ver), ("to", latest)],
                        ),
                        cx.listener(move |this, _, w, cx| this.download_card(c_dl.clone(), w, cx)),
                    )
                }
                .into_any_element()
            } else {
                let badge_label = if ins_ver.is_empty() {
                    t("manage.mod_store.installed_badge")
                } else {
                    t_args(
                        "manage.mod_store.detail.installed_version",
                        &[("version", ins_ver)],
                    )
                };
                ui::tonal_badge(badge_label, c.success, Some(IconName::Check), cx)
                    .into_any_element()
            }
        } else if card.installed_mod_id.is_some() {
            if is_workshop {
                let c_unsub = card.clone();
                CapsuleBtn {
                    loading: is_downloading,
                    disabled: self.is_selected_running(cx) || self.downloading_card_id.is_some(),
                    ..cap_btn(
                        "mod-detail-unsubscribe",
                        CapsuleBtnVariant::Outline,
                        Some(IconName::Trash),
                        t("manage.mod_store.workshop.unsubscribe"),
                        cx.listener(move |this, _, w, cx| {
                            this.unsubscribe_workshop_card(c_unsub.clone(), w, cx);
                        }),
                    )
                }
                .into_any_element()
            } else {
                ui::tonal_badge(
                    t("manage.mod_store.installed_badge"),
                    c.success,
                    Some(IconName::Check),
                    cx,
                )
                .into_any_element()
            }
        } else {
            let c_dl = card.clone();
            CapsuleBtn {
                loading: is_downloading,
                disabled,
                ..cap_btn(
                    "mod-detail-install",
                    CapsuleBtnVariant::Primary,
                    Some(IconName::Download),
                    if is_free_nexus {
                        t("manage.mod_store.get_on_nexus")
                    } else {
                        t("manage.mod_store.install")
                    },
                    cx.listener(move |this, _, w, cx| this.download_card(c_dl.clone(), w, cx)),
                )
            }
            .into_any_element()
        };

        let open_folder_btn = (!is_workshop)
            .then(|| card.installed_mod_id.clone())
            .flatten()
            .map(|mid| {
                let gid = self.selected_game.clone();
                tonal_secondary_btn(
                    "mod-detail-open-folder",
                    IconName::FolderOpen,
                    t("manage.mod_store.config.open_folder"),
                    0.85,
                    cx,
                )
                .border_color(c.hairline)
                .on_click(move |_, w, cx| {
                    if let Some(game_id) = &gid {
                        match backend(cx).mod_folder_path(game_id, &mid) {
                            Ok(path) => cx.open_with_system(&path),
                            Err(e) => ui::push_error_toast(&e, w, cx),
                        }
                    }
                })
                .into_any_element()
            });

        let size_text = loaded
            .and_then(|d| d.size_bytes)
            .map(irori_core::util::format_bytes);

        let header_inner = row_between()
            .relative()
            .min_h(rems(7.25))
            .flex_wrap()
            .gap_4()
            .px_5()
            .py_4()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3p5()
                    .child(ui::sized_art_frame(
                        icon_art,
                        rems(4.25),
                        rems(4.25),
                        IconName::Puzzle,
                        Size::Large,
                        cx,
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(c.fg)
                                    .truncate()
                                    .child(SharedString::from(card.name.clone())),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!card.author.is_empty(), |r| {
                                        r.child(muted_xs(by_author, cx))
                                    })
                                    .child(ui::tonal_badge(card.provider.label(), c.info, None, cx))
                                    .children(categories.iter().take(4).map(|cat| {
                                        ui::neutral_badge(cat.clone(), None, false, cx)
                                    })),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_3()
                                    .text_xs()
                                    .font_family(mono)
                                    .text_color(c.muted)
                                    .when(card.downloads > 0, |r| {
                                        r.child(ui::metric_chip(IconName::Download, card.downloads))
                                    })
                                    .when(card.likes > 0, |r| {
                                        r.child(ui::metric_chip(IconName::Heart, card.likes))
                                    })
                                    .when_some(card.version.clone(), |r, v| r.child(v))
                                    .when_some(size_text, |r, sz| r.child(sz)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(primary_cta)
                    .children(open_folder_btn),
            )
            .into_any_element();
        let header_card = self
            .render_game_banner_shell(header_inner, cx)
            .debug_selector(|| "mod-detail-header".into())
            .into_any_element();

        (top_bar, header_card)
    }
}
