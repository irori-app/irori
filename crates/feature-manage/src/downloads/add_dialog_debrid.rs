//! Cloud debrid sub-views inside the `+ Add download` modal:
//! - Compact inline `Cloud | Local P2P` capsule switcher
//! - Merged single-row cloud route card for `magnet:` links
//! - Two-option tactile choice tiles (`Cloud debrid` vs `Local P2P`) when both are off

use gpui_kit::assets::IconName;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, rems, transparent_black,
};
use irori_core::DebridProvider;
use irori_services::{DownloadSource, WebDownloadTransport};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};

use super::add_dialog::AddDownloadDialog;

impl AddDownloadDialog {
    /// Compact inline `<Provider> | Local P2P` capsule switcher shown whenever
    /// a torrent/magnet is detected and a cloud debrid provider is configured.
    pub(super) fn render_route_switcher(
        &self,
        provider: DebridProvider,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let bg = theme.background;
        let surface = theme.secondary;
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let hover_bg = theme.secondary_hover;
        let border = irori_ui::surface::hairline_strong(cx);
        let active_fg = legible(primary, &[bg, surface], TEXT_CONTRAST, cx);
        let success_ink = legible(theme.success, &[bg, surface], ICON_CONTRAST, cx);
        let info_ink = legible(theme.info, &[bg, surface], ICON_CONTRAST, cx);
        let cloud_active = self.using_debrid();

        h_flex()
            .id("add-route-switcher")
            .debug_selector(|| "add-route-switcher".into())
            .flex_shrink_0()
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(bg)
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .id("add-route-debrid")
                    .debug_selector(|| "add-route-debrid".into())
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .whitespace_nowrap()
                    .when(cloud_active, |d| {
                        d.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(!cloud_active, |d| {
                        d.border_color(transparent_black())
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_transport(WebDownloadTransport::Debrid(provider), window, cx);
                    }))
                    .child(
                        Icon::new(IconName::CloudDownload)
                            .xsmall()
                            .text_color(if cloud_active { success_ink } else { muted }),
                    )
                    .child(provider.display_name()),
            )
            .child(
                h_flex()
                    .id("add-route-local")
                    .debug_selector(|| "add-route-local".into())
                    .keyboard_focusable(cx)
                    .cursor_pointer()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .text_xs()
                    .whitespace_nowrap()
                    .when(!cloud_active, |d| {
                        d.bg(primary.opacity(0.18))
                            .border_color(primary)
                            .text_color(active_fg)
                            .font_semibold()
                    })
                    .when(cloud_active, |d| {
                        d.border_color(transparent_black())
                            .text_color(muted)
                            .hover(move |s| s.bg(hover_bg).text_color(fg))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_transport(WebDownloadTransport::Local, window, cx);
                    }))
                    .child(
                        Icon::new(IconName::Globe)
                            .xsmall()
                            .text_color(if !cloud_active { info_ink } else { muted }),
                    )
                    .child(t("manage.downloads.add.via.local_p2p")),
            )
            .into_any_element()
    }

    /// Merged single-row route card for `magnet:` links when a cloud debrid
    /// provider is active (no local `aria2c` or P2P swarm preview needed).
    pub(super) fn render_debrid_magnet_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let provider = self.active_debrid?;
        if !self.using_debrid() {
            return None;
        }
        let Some(DownloadSource::Magnet {
            display_name,
            info_hash,
            ..
        }) = &self.detected
        else {
            return None;
        };

        let title: SharedString = display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| SharedString::from(s.to_string()))
            .unwrap_or_else(|| {
                let prefix = info_hash.get(..8).unwrap_or(info_hash.as_str());
                t_args(
                    "manage.downloads.add.debrid.magnet_fallback",
                    &[("hash", prefix)],
                )
            });
        let subtitle = t_args(
            "manage.downloads.add.debrid.magnet_summary",
            &[("provider", provider.display_name())],
        );

        let theme = cx.theme();
        let bg = theme.background;
        let surface = theme.secondary;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let border = irori_ui::surface::hairline_color(cx);
        let radius_lg = theme.radius_lg;
        let success_ink = legible(success, &[bg, surface], ICON_CONTRAST, cx);

        Some(
            h_flex()
                .id("add-debrid-route-card")
                .debug_selector(|| "add-debrid-route-card".into())
                .w_full()
                .px_3p5()
                .py_2p5()
                .gap_3()
                .flex_wrap()
                .items_center()
                .justify_between()
                .rounded(radius_lg)
                .bg(surface)
                .border_1()
                .border_color(border)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(12.))
                        .items_center()
                        .gap_2p5()
                        .child(
                            div()
                                .flex_shrink_0()
                                .w(px(28.))
                                .h(px(28.))
                                .rounded_full()
                                .bg(success.opacity(0.15))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    Icon::new(IconName::CloudDownload)
                                        .xsmall()
                                        .text_color(success_ink),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_xs().font_semibold().truncate().child(title))
                                .child(
                                    div().text_xs().text_color(muted).truncate().child(subtitle),
                                ),
                        ),
                )
                .child(self.render_route_switcher(provider, cx))
                .into_any_element(),
        )
    }

    /// Two tactile choice tiles (`Cloud debrid` vs `Local P2P`) shown when a
    /// torrent/magnet is pasted while both local BitTorrent and cloud debrid are off.
    pub(super) fn render_bt_choice_tiles(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let bg = theme.background;
        let surface = theme.secondary;
        let hover_bg = theme.secondary_hover;
        let primary = theme.primary;
        let fg = theme.foreground;
        let muted = theme.muted_foreground;
        let success = theme.success;
        let info = theme.info;
        let border = irori_ui::surface::hairline_color(cx);
        let radius_lg = theme.radius_lg;

        let success_ink = legible(success, &[bg, surface], ICON_CONTRAST, cx);
        let success_text = legible(success, &[bg, surface], TEXT_CONTRAST, cx);
        let info_ink = legible(info, &[bg, surface], ICON_CONTRAST, cx);
        let primary_text = legible(primary, &[bg, surface], TEXT_CONTRAST, cx);

        let private_tag = Tag::custom(success.opacity(0.14), success_text, success.opacity(0.32))
            .xsmall()
            .rounded_full()
            .flex_shrink_0()
            .whitespace_nowrap()
            .child(t("manage.downloads.add.debrid.private_ip_badge"));

        let cloud_tile = v_flex()
            .id("add-bt-setup-debrid")
            .debug_selector(|| "add-bt-setup-debrid".into())
            .keyboard_focusable(cx)
            .flex_1()
            .min_w(rems(14.))
            .p_3p5()
            .gap_3()
            .justify_between()
            .rounded(radius_lg)
            .bg(surface)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).border_color(primary.opacity(0.45)))
            .on_click(cx.listener(|this, _, window, cx| {
                this.cleanup(cx);
                window.close_dialog(cx);
                irori_ui::navigate(irori_ui::Route::Settings("general/downloads".into()), cx);
            }))
            .child(
                h_flex()
                    .items_start()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_full()
                            .bg(success.opacity(0.15))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Icon::new(IconName::CloudDownload)
                                    .xsmall()
                                    .text_color(success_ink),
                            ),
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
                                    .flex_wrap()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("manage.downloads.add.debrid.choice_title")),
                                    )
                                    .child(private_tag),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.downloads.add.debrid.choice_body")),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .font_medium()
                    .text_color(primary_text)
                    .child(t("manage.downloads.add.debrid.setup_cta"))
                    .child(Icon::new(IconName::ChevronRight).xsmall()),
            );

        let p2p_tile = v_flex()
            .id("add-bt-enable")
            .debug_selector(|| "add-bt-enable".into())
            .keyboard_focusable(cx)
            .flex_1()
            .min_w(rems(14.))
            .p_3p5()
            .gap_3()
            .justify_between()
            .rounded(radius_lg)
            .bg(surface)
            .border_1()
            .border_color(border)
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg).border_color(primary.opacity(0.45)))
            .on_click(cx.listener(|this, _, _, cx| this.enable_bittorrent(cx)))
            .child(
                h_flex()
                    .items_start()
                    .gap_2p5()
                    .child(
                        div()
                            .flex_shrink_0()
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_full()
                            .bg(info.opacity(0.15))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Icon::new(IconName::Globe).xsmall().text_color(info_ink)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_semibold()
                                    .child(t("manage.downloads.add.bt.choice_title")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(t("manage.downloads.add.bt.consent")),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .font_medium()
                    .text_color(fg)
                    .child(t("manage.downloads.add.bt.enable"))
                    .child(Icon::new(IconName::ChevronRight).xsmall()),
            );

        v_flex()
            .id("add-bt-choice-tiles")
            .debug_selector(|| "add-bt-choice-tiles".into())
            .w_full()
            .gap_1p5()
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(t("manage.downloads.add.debrid.choose_method")),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_stretch()
                    .gap_2p5()
                    .child(cloud_tile)
                    .child(p2p_tile),
            )
            .into_any_element()
    }
}
