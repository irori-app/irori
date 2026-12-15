//! Ambient brand-tinted Store Hero card with semantic capability capsules and
//! a 4-cell KPI strip for connected stores.

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, div, linear_color_stop, linear_gradient, rems,
};
use irori_core::Runner;
use irori_ui::i18n::t;
use irori_ui::style::{ICON_CONTRAST, legible};
use irori_ui::surface::{hairline_color, hairline_strong};

use crate::common::info_tip;

use super::super::model::*;

pub(super) struct StoreHeroProps {
    pub runner: Runner,
    pub is_connected: bool,
    pub steam_connected: bool,
    pub state_pill: gpui_kit::Div,
    pub blurb: SharedString,
    pub sync_action: Option<AnyElement>,
    pub open_store: Option<AnyElement>,
    pub primary_cta: AnyElement,
    pub turn_off: Option<AnyElement>,
    pub games: usize,
    pub installed: usize,
    pub accounts_count: usize,
    pub priority_rank: Option<usize>,
}

pub(super) fn render_store_hero(props: StoreHeroProps, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let muted = theme.muted_foreground;
    let hairline = hairline_color(cx);
    let border_strong = hairline_strong(cx);
    let radius_lg = theme.radius_lg;
    let radius = theme.radius;
    let secondary = theme.secondary;
    let mono = theme.mono_font_family.clone();
    let accent = store_accent(props.runner, cx);
    let accent_icon = legible(
        accent,
        &[theme.background, theme.secondary],
        ICON_CONTRAST,
        cx,
    );

    let caps = store_capability_tags(props.runner);
    let caps_row = (!caps.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .children(caps.into_iter().map(|(icon, label)| {
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .px_2p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(theme.background.opacity(0.55))
                    .border_1()
                    .border_color(hairline)
                    .text_xs()
                    .font_medium()
                    .text_color(muted)
                    .child(Icon::new(icon).xsmall().text_color(accent_icon))
                    .child(label)
            }))
    });

    let kpi_strip = props.is_connected.then(|| {
        let priority_val: SharedString = props
            .priority_rank
            .map(|ix| format!("#{}", ix + 1).into())
            .unwrap_or_else(|| "-".into());
        let accounts_val: SharedString = if props.accounts_count > 0 {
            props.accounts_count.to_string().into()
        } else if props.runner == Runner::Steam {
            t("manage.accounts.state.local")
        } else {
            "0".into()
        };
        let cells: [(SharedString, SharedString); 4] = [
            (
                props.games.to_string().into(),
                t("manage.accounts.kpi.games"),
            ),
            (
                props.installed.to_string().into(),
                t("manage.accounts.kpi.installed"),
            ),
            (accounts_val, t("manage.accounts.kpi.accounts")),
            (priority_val, t("manage.accounts.kpi.priority")),
        ];
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_2p5()
            .pt_3()
            .border_t_1()
            .border_color(hairline)
            .children(cells.into_iter().map(|(val, lbl)| {
                v_flex()
                    .flex_1()
                    .min_w(rems(8.5))
                    .px_3()
                    .py_2()
                    .gap_0p5()
                    .rounded(radius)
                    .bg(theme.background.opacity(0.45))
                    .border_1()
                    .border_color(hairline)
                    .child(
                        div()
                            .font_family(mono.clone())
                            .text_base()
                            .font_bold()
                            .truncate()
                            .child(val),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(lbl))
            }))
    });

    let runner = props.runner;
    let ambient = if props.is_connected {
        linear_gradient(
            135.,
            linear_color_stop(accent.opacity(0.14), 0.0),
            linear_color_stop(secondary, 0.55),
        )
    } else {
        linear_gradient(
            135.,
            linear_color_stop(accent.opacity(0.06), 0.0),
            linear_color_stop(secondary, 0.45),
        )
    };

    v_flex()
        .id(ElementId::Name(
            format!("store-detail-hero-{}", runner.id()).into(),
        ))
        .debug_selector(move || format!("store-detail-{}", runner.id()))
        .w_full()
        .p_4()
        .gap_3()
        .rounded(radius_lg)
        .bg(ambient)
        .border_1()
        .border_color(border_strong)
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(rems(14.))
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .w_11()
                                .h_11()
                                .rounded_full()
                                .bg(if props.is_connected {
                                    accent.opacity(0.18)
                                } else {
                                    theme.background.opacity(0.6)
                                })
                                .border_1()
                                .border_color(if props.is_connected {
                                    accent.opacity(0.48)
                                } else {
                                    hairline
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .child(store_icon(runner).size(rems(1.35)).text_color(
                                    if props.is_connected {
                                        accent_icon
                                    } else {
                                        muted
                                    },
                                )),
                        )
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xl()
                                        .font_bold()
                                        .truncate()
                                        .child(runner.store_name()),
                                )
                                .child(
                                    div()
                                        .when(props.steam_connected, |d| {
                                            d.debug_selector(|| "store-connected-steam".into())
                                        })
                                        .child(props.state_pill),
                                )
                                .child(info_tip(
                                    format!("store-blurb-{}", runner.id()),
                                    props.blurb,
                                    cx,
                                )),
                        ),
                )
                .child(
                    h_flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .children(props.sync_action)
                        .children(props.open_store)
                        .child(props.primary_cta)
                        .children(props.turn_off),
                ),
        )
        .children(caps_row)
        .children(kpi_strip)
        .into_any_element()
}

fn store_capability_tags(runner: Runner) -> Vec<(IconName, SharedString)> {
    match runner {
        Runner::Steam => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Clock, t("manage.accounts.cap.playtime")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Heart, t("manage.accounts.cap.friends")),
            (IconName::Wrench, t("manage.accounts.cap.workshop")),
        ],
        Runner::Legendary => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Layers, t("manage.accounts.cap.epic_overlay")),
        ],
        Runner::Gog => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::ShieldCheck, t("manage.accounts.cap.drm_free")),
            (IconName::Cloud, t("manage.accounts.cap.cloud_saves")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
        ],
        Runner::Xbox => vec![
            (IconName::Gamepad2, t("manage.accounts.cap.game_pass")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Heart, t("manage.accounts.cap.friends")),
            (IconName::WifiOff, t("manage.accounts.cap.pc_offline")),
        ],
        Runner::Nile => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.prime_gaming")),
        ],
        Runner::Itch => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.indies")),
            (IconName::Download, t("manage.accounts.cap.installers")),
        ],
        Runner::GameJolt => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::Sparkles, t("manage.accounts.cap.indies")),
            (IconName::Trophy, t("manage.accounts.cap.achievements")),
            (IconName::Download, t("manage.accounts.cap.installers")),
        ],
        Runner::Zoom => vec![
            (IconName::Users, t("manage.accounts.cap.multi_account")),
            (IconName::ShieldCheck, t("manage.accounts.cap.drm_free")),
            (IconName::Package, t("manage.accounts.cap.classics")),
        ],
        Runner::Psn => vec![
            (IconName::Eye, t("manage.accounts.cap.read_only")),
            (IconName::Gamepad2, t("manage.accounts.cap.ps_consoles")),
            (IconName::Clock, t("manage.accounts.cap.playtime")),
        ],
        _ => Vec::new(),
    }
}
