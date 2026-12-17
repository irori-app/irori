//! Top breadcrumb bar and hero header card for the inline Mod Detail page.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ObjectFit, ParentElement as _,
    SharedString, Styled as _, StyledImage as _, Window, div, rems,
};
use irori_services::{ModStoreAction, ModStoreCard, ModStoreDetail, format_compact_count};
use irori_ui::backend;
use irori_ui::components::{art_img, physical_width};
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::hairline_color;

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

        let (
            fg,
            muted,
            muted_bg,
            radius,
            secondary,
            secondary_hover,
            secondary_active,
            success,
            info,
            mono,
        ) = {
            let theme = cx.theme();
            (
                theme.foreground,
                theme.muted_foreground,
                theme.muted,
                theme.radius,
                theme.secondary,
                theme.secondary_hover,
                theme.secondary_active,
                theme.success,
                theme.info,
                theme.mono_font_family.clone(),
            )
        };
        let hairline = hairline_color(cx);
        let running = self.is_selected_running(cx);
        let game_installed = self.selected_game_info().is_some_and(|g| g.is_installed);
        let any_busy = self.downloading_card_id.is_some();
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
            .child(
                Button::new("mod-detail-back")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::ArrowLeft)
                    .label(game_title)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_detail_page(cx);
                    })),
            )
            .child(div().text_xs().text_color(muted).child("/"))
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .font_semibold()
                    .text_color(fg)
                    .truncate()
                    .child(SharedString::from(card.name.clone())),
            )
            .into_any_element();

        let categories = loaded
            .map(|d| d.categories.as_slice())
            .filter(|c| !c.is_empty())
            .unwrap_or(card.categories.as_slice());
        let by_author = t_args(
            "manage.mod_store.by_author",
            &[("author", card.author.as_str())],
        );

        let primary_cta: AnyElement = if let Some(ins_ver) = card.installed_version.as_deref() {
            if card.has_update
                && let Some(latest) = card.version.as_deref()
            {
                let c = card.clone();
                Button::new("mod-detail-update")
                    .primary()
                    .small()
                    .rounded_full()
                    .icon(IconName::RefreshCw)
                    .loading(is_downloading)
                    .disabled(!game_installed || running || any_busy)
                    .label(t_args(
                        "manage.mod_store.detail.update_range",
                        &[("from", ins_ver), ("to", latest)],
                    ))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.download_card(c.clone(), w, cx);
                    }))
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
                ui::tonal_badge(badge_label, success, Some(IconName::Check), cx).into_any_element()
            }
        } else if card.installed_mod_id.is_some() {
            if is_workshop {
                let c = card.clone();
                Button::new("mod-detail-unsubscribe")
                    .outline()
                    .small()
                    .rounded_full()
                    .icon(IconName::Trash)
                    .loading(is_downloading)
                    .disabled(running || any_busy)
                    .label(t("manage.mod_store.workshop.unsubscribe"))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.unsubscribe_workshop_card(c.clone(), w, cx);
                    }))
                    .into_any_element()
            } else {
                ui::tonal_badge(
                    t("manage.mod_store.installed_badge"),
                    success,
                    Some(IconName::Check),
                    cx,
                )
                .into_any_element()
            }
        } else {
            let c = card.clone();
            Button::new("mod-detail-install")
                .primary()
                .small()
                .rounded_full()
                .icon(IconName::Download)
                .loading(is_downloading)
                .disabled(!game_installed || running || any_busy)
                .label(if is_free_nexus {
                    t("manage.mod_store.get_on_nexus")
                } else {
                    t("manage.mod_store.install")
                })
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.download_card(c.clone(), w, cx);
                }))
                .into_any_element()
        };

        let open_folder_btn = (!is_workshop)
            .then(|| card.installed_mod_id.clone())
            .flatten()
            .map(|mid| {
                let gid = self.selected_game.clone();
                let variant = ButtonCustomVariant::new(cx)
                    .color(secondary.opacity(0.85))
                    .foreground(fg)
                    .hover(secondary_hover)
                    .active(secondary_active);
                Button::new("mod-detail-open-folder")
                    .small()
                    .custom(variant)
                    .border_1()
                    .border_color(hairline)
                    .rounded_full()
                    .icon(IconName::FolderOpen)
                    .label(t("manage.mod_store.config.open_folder"))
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

        let header_inner = h_flex()
            .relative()
            .w_full()
            .min_h(rems(7.25))
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_4()
            .px_5()
            .py_4()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_3p5()
                    .child(
                        div()
                            .w(rems(4.25))
                            .h(rems(4.25))
                            .flex_shrink_0()
                            .rounded(radius)
                            .overflow_hidden()
                            .bg(muted_bg)
                            .border_1()
                            .border_color(hairline)
                            .child(match icon_art {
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
                            }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xl()
                                    .font_bold()
                                    .text_color(fg)
                                    .truncate()
                                    .child(SharedString::from(card.name.clone())),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .when(!card.author.is_empty(), |r| {
                                        r.child(div().text_xs().text_color(muted).child(by_author))
                                    })
                                    .child(ui::tonal_badge(card.provider.label(), info, None, cx))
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
                                    .text_color(muted)
                                    .when(card.downloads > 0, |r| {
                                        r.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Icon::new(IconName::Download)
                                                        .xsmall()
                                                        .flex_shrink_0(),
                                                )
                                                .child(format_compact_count(card.downloads)),
                                        )
                                    })
                                    .when(card.likes > 0, |r| {
                                        r.child(
                                            h_flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Icon::new(IconName::Heart)
                                                        .xsmall()
                                                        .flex_shrink_0(),
                                                )
                                                .child(format_compact_count(card.likes)),
                                        )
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
