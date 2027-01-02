//! Cloud debrid sub-views inside the `+ Add download` modal:
//! - Compact inline `Cloud | Local P2P` capsule switcher
//! - One shared route card for magnets and torrent files
//! - Two-option tactile choice tiles (`Cloud debrid` vs `Local P2P`) when both are off

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme as _, Icon, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, rems, transparent_black,
};
use irori_services::{DownloadSource, WebDownloadTransport};
use irori_settings_schema::DebridProvider;
use irori_ui::components::{Pill, PillTone, RowClickFn};
use irori_ui::i18n::{t, t_args};
use irori_ui::style::{ICON_CONTRAST, KeyboardFocusable as _, TEXT_CONTRAST, legible};
use irori_ui::surface::{hairline_strong, icon_halo};
use irori_ui::theme::UiColors;

use super::add_dialog::AddDownloadDialog;

fn route_pill(
    id: &'static str,
    icon: IconName,
    icon_tone: Hsla,
    label: SharedString,
    active: bool,
    on_click: RowClickFn,
    cx: &App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let hover_bg = cx.theme().secondary_hover;
    let surfaces = [c.bg, c.secondary];
    let active_fg = legible(c.primary, &surfaces, TEXT_CONTRAST, cx);
    let icon_ink = legible(icon_tone, &surfaces, ICON_CONTRAST, cx);
    h_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .keyboard_focusable(cx)
        .cursor_pointer()
        .items_center()
        .gap_1p5()
        .px_3()
        .py_1p5()
        .rounded_full()
        .border_1()
        .text_xs()
        .whitespace_nowrap()
        .when(active, |d| {
            d.bg(c.primary.opacity(0.18))
                .border_color(c.primary)
                .text_color(active_fg)
                .font_semibold()
        })
        .when(!active, |d| {
            d.border_color(transparent_black())
                .text_color(c.muted)
                .hover(move |s| s.bg(hover_bg).text_color(c.fg))
        })
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .child(
            Icon::new(icon)
                .xsmall()
                .text_color(if active { icon_ink } else { c.muted }),
        )
        .child(label)
        .into_any_element()
}

struct ChoiceTileSpec {
    id: &'static str,
    icon: IconName,
    tone: Hsla,
    title: SharedString,
    badge: Option<AnyElement>,
    body: SharedString,
    cta: SharedString,
    on_click: RowClickFn,
}

fn choice_tile(spec: ChoiceTileSpec, cx: &App) -> AnyElement {
    let ChoiceTileSpec {
        id,
        icon,
        tone,
        title,
        badge,
        body,
        cta,
        on_click,
    } = spec;
    let c = UiColors::of(cx);
    let theme = cx.theme();
    let hover_bg = theme.secondary_hover;
    v_flex()
        .id(id)
        .debug_selector(move || id.to_string())
        .keyboard_focusable(cx)
        .flex_1()
        .min_w(rems(14.))
        .p_3()
        .gap_2p5()
        .justify_between()
        .rounded(rems(0.85))
        .bg(c.secondary)
        .border_1()
        .border_color(c.hairline)
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg).border_color(tone.opacity(0.55)))
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .child(
            h_flex()
                .items_start()
                .gap_2p5()
                .child(icon_halo(icon, tone, rems(2.), cx))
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
                                .child(div().text_sm().font_semibold().child(title))
                                .children(badge),
                        )
                        .child(div().text_xs().text_color(c.muted).child(body)),
                ),
        )
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .text_xs()
                .font_medium()
                .rounded_full()
                .px_3()
                .py_1p5()
                .bg(c.bg)
                .border_1()
                .border_color(c.hairline)
                .text_color(legible(tone, &[c.bg], TEXT_CONTRAST, cx))
                .child(cta)
                .child(Icon::new(IconName::ChevronRight).xsmall()),
        )
        .into_any_element()
}

impl AddDownloadDialog {
    /// Compact inline `<Provider> | Local P2P` capsule switcher shown whenever
    /// a torrent/magnet is detected and a cloud debrid provider is configured.
    pub(super) fn render_route_switcher(
        &self,
        provider: DebridProvider,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = UiColors::of(cx);
        let cloud_active = self.using_debrid();
        h_flex()
            .id("add-route-switcher")
            .debug_selector(|| "add-route-switcher".into())
            .flex_shrink_0()
            .p_0p5()
            .gap_0p5()
            .rounded_full()
            .bg(c.bg)
            .border_1()
            .border_color(hairline_strong(cx))
            .child(route_pill(
                "add-route-debrid",
                IconName::CloudDownload,
                c.success,
                provider.display_name().into(),
                cloud_active,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.set_transport(WebDownloadTransport::Debrid(provider), window, cx);
                })),
                cx,
            ))
            .child(route_pill(
                "add-route-local",
                IconName::Globe,
                c.info,
                t("manage.downloads.add.via.local_p2p"),
                !cloud_active,
                Box::new(cx.listener(|this, _, window, cx| {
                    this.set_transport(WebDownloadTransport::Local, window, cx);
                })),
                cx,
            ))
            .into_any_element()
    }

    /// Keep the route available even when preview or aria2 status changes.
    pub(super) fn render_route_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let provider = self.active_debrid?;
        if !self.is_bt_source() {
            return None;
        }
        let cloud = self.using_debrid();
        let title = match &self.detected {
            Some(DownloadSource::Magnet {
                display_name,
                info_hash,
                ..
            }) => display_name
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| SharedString::from(s.to_owned()))
                .unwrap_or_else(|| {
                    t_args(
                        "manage.downloads.add.debrid.magnet_fallback",
                        &[("hash", info_hash.get(..8).unwrap_or(info_hash.as_str()))],
                    )
                }),
            _ => t("manage.downloads.add.debrid.choose_method"),
        };
        let subtitle = cloud.then(|| {
            t_args(
                "manage.downloads.add.debrid.magnet_summary",
                &[("provider", provider.display_name())],
            )
        });

        let c = UiColors::of(cx);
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
                .rounded(rems(0.85))
                .bg(c.secondary)
                .border_1()
                .border_color(c.hairline)
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(12.))
                        .items_center()
                        .gap_2p5()
                        .child(icon_halo(
                            if cloud {
                                IconName::CloudDownload
                            } else {
                                IconName::Globe
                            },
                            if cloud { c.success } else { c.info },
                            rems(2.),
                            cx,
                        ))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_0p5()
                                .child(div().text_sm().font_semibold().truncate().child(title))
                                .when_some(subtitle, |col, text| {
                                    col.child(div().text_xs().text_color(c.muted).child(text))
                                }),
                        ),
                )
                .child(self.render_route_switcher(provider, cx))
                .into_any_element(),
        )
    }

    /// Two tactile choice tiles (`Cloud debrid` vs `Local P2P`) shown when a
    /// torrent/magnet is pasted while both local BitTorrent and cloud debrid are off.
    pub(super) fn render_bt_choice_tiles(&self, cx: &mut Context<Self>) -> AnyElement {
        let c = UiColors::of(cx);
        let cloud_tile = choice_tile(
            ChoiceTileSpec {
                id: "add-bt-setup-debrid",
                icon: IconName::CloudDownload,
                tone: c.success,
                title: t("manage.downloads.add.debrid.choice_title"),
                badge: Some(
                    Pill::tonal(
                        t("manage.downloads.add.debrid.private_ip_badge"),
                        PillTone::Success,
                    )
                    .into_any_element(),
                ),
                body: t("manage.downloads.add.debrid.choice_body"),
                cta: t("manage.downloads.add.debrid.setup_cta"),
                on_click: Box::new(cx.listener(|this, _, window, cx| {
                    this.cleanup(cx);
                    window.close_dialog(cx);
                    irori_ui::navigate(irori_ui::Route::Settings("general/downloads".into()), cx);
                })),
            },
            cx,
        );
        let p2p_tile = choice_tile(
            ChoiceTileSpec {
                id: "add-bt-enable",
                icon: IconName::Globe,
                tone: c.info,
                title: t("manage.downloads.add.bt.choice_title"),
                badge: None,
                body: t("manage.downloads.add.bt.consent"),
                cta: t("manage.downloads.add.bt.enable"),
                on_click: Box::new(cx.listener(|this, _, _, cx| this.enable_bittorrent(cx))),
            },
            cx,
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
                    .text_color(c.muted)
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
