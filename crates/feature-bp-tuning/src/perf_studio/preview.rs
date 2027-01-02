//! Contextual performance previews, Steam/non-Steam launch integration card,
//! and tool-status column for `Overlay::PerfStudio`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, IntoElement, ParentElement as _, SharedString, Styled as _, div, rems};
use gpui_kit::{App, InteractiveElement as _, StatefulInteractiveElement as _};
use irori_services_media_tuning::vkbasalt_packs::VkBasaltStatus;
use irori_ui::i18n::t;

use super::actions::PerfSnapshot;
use super::rows::{
    fps_or_uncapped, gamescope_resolution_label, on_off_label, opti_lflex_label, opti_reflex_label,
    upscaler_label,
};
use super::steam_sync::SteamSyncStatus;
use super::{FrameGenMethod, OptiFsr4Mode, PerfScope, PerfStudioState, PerfTab, active_opti_fsr4};
use irori_ui_bigpicture::Colors;
use irori_ui_bigpicture::row_helpers::{bp_h_box, bp_muted, bp_muted_xs, bp_v_box};
use irori_ui_bigpicture::tab_rail::{bp_bordered_pill, bp_icon_cap};

pub(crate) use irori_ui_bigpicture::performance::render_hud_preview_stage;

pub(crate) fn render_perf_preview(
    st: &PerfStudioState,
    snap: &PerfSnapshot,
    c: Colors,
    hz: Option<u32>,
    hint: Option<SharedString>,
    cx: &mut App,
) -> AnyElement {
    let is_dark = c.background.l < 0.5;
    let body = match st.tab {
        PerfTab::Hud => render_hud_preview(st, snap, c, is_dark, cx),
        PerfTab::FrameGen => render_framegen_preview(st, snap, c, is_dark, hz, cx),
        PerfTab::PostFx => render_postfx_preview(snap, &st.vkbasalt_status, c, is_dark),
        PerfTab::Upscaling => {
            render_upscaling_preview(snap, &st.scope, st.optiscaler_installed, c, is_dark)
        }
        PerfTab::System => render_system_preview(
            snap,
            &st.scope,
            st.mesa_anti_lag_available,
            st.gamemode_available,
            c,
            is_dark,
        ),
    };
    let warning = (st.tab == PerfTab::FrameGen)
        .then(|| st.readiness(snap).warning())
        .flatten();
    let integration = st.tab != PerfTab::FrameGen
        || (warning.is_none() && (snap.lsfg.enabled || snap.afmf.enabled || snap.smooth_motion));
    bp_v_box(
        0.95,
        c.background.opacity(if is_dark { 0.42 } else { 0.65 }),
        c.foreground.opacity(0.09),
    )
    .id("bp-preview-details")
    .track_scroll(&st.preview_scroll)
    .h_full()
    .overflow_y_scroll()
    .p_3()
    .gap_3()
    .justify_between()
    .child(
        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .when_some(warning, |d, text| d.child(requirement(text, c)))
            .child(body)
            .when_some(hint, |d, text| {
                d.child(
                    div()
                        .text_sm()
                        .text_color(c.foreground.opacity(0.86))
                        .child(text),
                )
            }),
    )
    .when(integration, |d| {
        d.child(render_launch_integration_card(st, c, is_dark))
    })
    .into_any_element()
}

fn render_launch_integration_card(
    st: &PerfStudioState,
    c: Colors,
    is_dark: bool,
) -> impl IntoElement {
    let (icon, accent, headline, note): (
        IconName,
        gpui_kit::Hsla,
        SharedString,
        Option<SharedString>,
    ) = match (&st.scope, &st.steam_sync) {
        (PerfScope::Global, _) => (
            IconName::Globe,
            c.muted_foreground,
            t("bigpicture.perf.scope_global"),
            Some(t("bigpicture.perf.steam_global_note")),
        ),
        (_, SteamSyncStatus::NotSteam) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.auto_launch_note"),
            None,
        ),
        (_, SteamSyncStatus::AureliaDirect) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.steam_aurelia_note"),
            None,
        ),
        (_, SteamSyncStatus::Loading) => (
            IconName::RefreshCw,
            c.muted_foreground,
            t("bigpicture.perf.steam_loading"),
            None,
        ),
        (_, SteamSyncStatus::Synced) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.steam_synced"),
            None,
        ),
        (
            _,
            SteamSyncStatus::OutOfSync {
                steam_running,
                can_close_steam,
            },
        ) => (
            IconName::TriangleAlert,
            c.primary,
            t("bigpicture.perf.steam_out_of_sync"),
            Some(t(if *steam_running && !*can_close_steam {
                "bigpicture.perf.steam_deck_note"
            } else {
                "bigpicture.perf.steam_apply"
            })),
        ),
        (_, SteamSyncStatus::Unavailable(err)) => (
            IconName::TriangleAlert,
            c.muted_foreground,
            t("bigpicture.perf.steam_unavailable"),
            Some(err.clone()),
        ),
    };

    bp_v_box(
        0.75,
        accent.opacity(if is_dark { 0.11 } else { 0.08 }),
        accent.opacity(0.32),
    )
    .p_3()
    .gap_1p5()
    .child(
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .items_center()
            .text_xs()
            .font_semibold()
            .text_color(c.foreground)
            .child(Icon::new(icon).xsmall().text_color(accent))
            .child(div().flex_1().min_w_0().child(headline)),
    )
    .when_some(note, |d, n| {
        d.child(bp_muted_xs(n, c).line_height(rems(1.1)))
    })
}

fn render_hud_preview(
    st: &PerfStudioState,
    snap: &PerfSnapshot,
    c: Colors,
    is_dark: bool,
    cx: &mut App,
) -> AnyElement {
    let profile = &snap.hud_profile;
    let count = super::hud_customizer::active_hud_metric_count(profile);
    let metrics = irori_ui::i18n::t_args(
        "bigpicture.perf.hud_metric_count",
        &[("count", &count.to_string())],
    );
    v_flex()
        .gap_3()
        .child(bp_icon_cap(
            IconName::Monitor,
            t("bigpicture.perf.preview"),
            c,
        ))
        .child(render_hud_preview_stage(
            snap,
            c,
            st.scope.game_id(),
            if st.preview_only { 18. } else { 15.0 },
            cx,
        ))
        .when(snap.hud_enabled, |d| {
            d.child(pill_kv(
                super::hud_preset_label(profile.preset),
                metrics,
                c,
                is_dark,
            ))
        })
        .when(cfg!(target_os = "windows"), |d| {
            let (label, ..) = super::rows::rtss_status_card_copy(&st.rtss_status);
            d.child(pill_kv("RTSS", label, c, is_dark))
        })
        .into_any_element()
}

fn render_framegen_preview(
    st: &PerfStudioState,
    snap: &PerfSnapshot,
    c: Colors,
    is_dark: bool,
    hz: Option<u32>,
    cx: &mut App,
) -> AnyElement {
    let status = &st.frame_gen_status;
    let method = irori_ui_dialogs::perf::perf_domain::active_frame_gen_method(
        &snap.lsfg,
        &snap.afmf,
        snap.smooth_motion,
    );
    let summary: SharedString = match method {
        FrameGenMethod::Off => t("bigpicture.perf.inactive"),
        FrameGenMethod::LsfgVk => {
            let flow = if snap.lsfg.flow_scale == 0 {
                100
            } else {
                snap.lsfg.flow_scale
            };
            let hdr_suffix = if snap.lsfg.is_hdr_color_space() {
                " · HDR"
            } else {
                ""
            };
            format!(
                "LSFG-VK · {}× · {}%{hdr_suffix}",
                snap.lsfg.multiplier.clamp(2, 20),
                flow
            )
            .into()
        }
        FrameGenMethod::Mako
            if snap.lsfg.adaptive_mode && snap.lsfg.adaptive_target_refresh_rate =>
        {
            format!("MAKO · {}", t("bigpicture.perf.auto")).into()
        }
        FrameGenMethod::Mako if snap.lsfg.adaptive_mode => {
            format!("MAKO · {} FPS", snap.lsfg.target_fps.clamp(30, 480)).into()
        }
        FrameGenMethod::Mako => format!("MAKO · {}×", snap.lsfg.multiplier.clamp(2, 5)).into(),
        FrameGenMethod::Afmf => "AFMF".into(),
        FrameGenMethod::SmoothMotion => "Smooth Motion".into(),
    };
    let scaling_badge = (method == FrameGenMethod::Mako
        && !snap.lsfg.scaling_method.trim().is_empty())
    .then(|| {
        pill_kv(
            t("bigpicture.perf.spatial_scaling"),
            format!(
                "{} {}%",
                snap.lsfg.scaling_method.to_uppercase(),
                snap.lsfg.scaling_sharpness
            )
            .into(),
            c,
            is_dark,
        )
    });

    v_flex()
        .gap_3()
        .when(st.preview_only || method != FrameGenMethod::Off, |d| {
            d.child(irori_ui_bigpicture::performance::frame_stage(
                st.scope.game_id(),
                snap,
                st.sample_fps,
                hz,
                c,
                cx,
            ))
        })
        .when(
            method != FrameGenMethod::Off && st.readiness(snap).warning().is_none(),
            |d| d.child(bp_muted_xs(t("bigpicture.perf.next_launch_note"), c)),
        )
        .child(
            v_flex()
                .gap_1p5()
                .child(pill_kv(t("bigpicture.perf.method"), summary, c, is_dark))
                .children(scaling_badge),
        )
        .when(st.preview_only && st.layer_check == Some(true), |d| {
            d.child(bp_icon_cap(
                IconName::Layers,
                t("bigpicture.perf.layers"),
                c,
            ))
            .children(
                [
                    (
                        status
                            .lsfg_vk_version
                            .as_deref()
                            .map(|v| format!("LSFG-VK v{v}"))
                            .unwrap_or_else(|| "LSFG-VK".to_string()),
                        status.lsfg_vk_installed,
                    ),
                    (
                        status
                            .mako_version
                            .as_deref()
                            .map(|v| format!("MAKO v{v}"))
                            .unwrap_or_else(|| "MAKO".to_string()),
                        status.mako_installed,
                    ),
                    (
                        status
                            .afmf_version
                            .as_deref()
                            .map(|v| format!("AFMF v{v}"))
                            .unwrap_or_else(|| "AFMF".to_string()),
                        status.afmf_installed,
                    ),
                ]
                .into_iter()
                .map(|(name, ok)| tool_status_row(&name, ok, c, is_dark)),
            )
        })
        .into_any_element()
}

fn render_postfx_preview(
    snap: &PerfSnapshot,
    vk_status: &VkBasaltStatus,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let mut chain: Vec<SharedString> = [
        ("SMAA", snap.vkbasalt.smaa),
        ("FXAA", snap.vkbasalt.fxaa),
        ("CAS", snap.vkbasalt.cas),
        ("DLS", snap.vkbasalt.dls),
    ]
    .into_iter()
    .filter(|(_, v)| *v > 0)
    .map(|(name, v)| format!("{name} {v}%").into())
    .collect();
    chain.extend(
        snap.vkbasalt
            .effects
            .iter()
            .cloned()
            .map(SharedString::from),
    );

    let layer_label = if vk_status.availability.via_mako {
        "vkBasalt (MAKO)"
    } else {
        "vkBasalt"
    };
    v_flex()
        .gap_3()
        .child(bp_icon_cap(
            IconName::Palette,
            t("bigpicture.perf.pipeline"),
            c,
        ))
        .child(tool_status_row(
            layer_label,
            vk_status.availability.available,
            c,
            is_dark,
        ))
        .child(if !snap.vkbasalt.enabled || chain.is_empty() {
            bp_muted(t("bigpicture.perf.no_effects"), c).into_any_element()
        } else {
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(chain.into_iter().map(|item| {
                    bp_bordered_pill(item, c.primary, if is_dark { 0.2 } else { 0.14 }, 0.45)
                        .py_1()
                        .font_semibold()
                        .text_color(c.foreground)
                }))
                .into_any_element()
        })
        .child(bp_muted_xs(t("bigpicture.perf.next_launch_note"), c))
        .into_any_element()
}

fn render_upscaling_preview(
    snap: &PerfSnapshot,
    scope: &PerfScope,
    opti_installed: Option<bool>,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let gs_state = if !snap.gamescope.is_enabled() {
        t("bigpicture.toggle.off")
    } else if snap.gamescope.enable_upscaling && !snap.gamescope.upscale_method.is_empty() {
        let up = snap.gamescope.upscale_method.to_uppercase();
        if snap.gamescope.game_width.trim().is_empty() {
            up.into()
        } else {
            let res =
                gamescope_resolution_label(&snap.gamescope.game_width, &snap.gamescope.game_height);
            format!("{up} · {res}").into()
        }
    } else {
        t("bigpicture.toggle.on")
    };
    let fsr4: SharedString = match active_opti_fsr4(
        snap.fsr4_upgrade,
        snap.fsr4_rdna3_upgrade,
        snap.optiscaler.force_fsr4_i8,
        snap.optiscaler.fsr4_gpu_mode,
    ) {
        OptiFsr4Mode::Off => t("bigpicture.toggle.off"),
        OptiFsr4Mode::Rdna4 => "RDNA 4 (FP8)".into(),
        OptiFsr4Mode::Rdna23 => "RDNA 2/3 (INT8)".into(),
        OptiFsr4Mode::Int8Lite => "INT8 Lite".into(),
    };
    let opti_status_el: AnyElement = match (scope, opti_installed) {
        (PerfScope::Global, _) => pill_kv(
            "OptiScaler",
            t("bigpicture.perf.opti_global_defaults"),
            c,
            is_dark,
        )
        .into_any_element(),
        (PerfScope::Game(_, _), Some(installed)) => tool_status_row_label(
            "OptiScaler",
            installed,
            t(if installed {
                "bigpicture.perf.opti_installed_game"
            } else {
                "bigpicture.perf.opti_missing_game"
            }),
            c,
            is_dark,
        )
        .into_any_element(),
        (PerfScope::Game(_, _), None) => pill_kv(
            "OptiScaler",
            t("bigpicture.perf.opti_missing_game"),
            c,
            is_dark,
        )
        .into_any_element(),
    };

    let mut rows: Vec<(SharedString, SharedString)> = vec![
        (
            "DX12".into(),
            upscaler_label(&snap.optiscaler.dx12_upscaler),
        ),
        (
            "DX11 / VK".into(),
            upscaler_label(&snap.optiscaler.dx11_upscaler),
        ),
        ("FSR 4".into(), fsr4),
    ];
    if cfg!(target_os = "linux") {
        rows.push((
            t("bigpicture.perf.xess_upgrade"),
            on_off_label(snap.xess_upgrade),
        ));
    }
    rows.extend([
        (
            "Reflex".into(),
            opti_reflex_label(snap.optiscaler.force_reflex),
        ),
        (
            "LatencyFlex".into(),
            opti_lflex_label(
                snap.optiscaler.force_latency_flex,
                snap.optiscaler.latency_flex_mode,
            ),
        ),
    ]);

    v_flex()
        .gap_3()
        .child(bp_icon_cap(
            IconName::Monitor,
            t("bigpicture.perf.pipeline"),
            c,
        ))
        .child(
            v_flex()
                .gap_1p5()
                .child(pill_kv("Gamescope", gs_state, c, is_dark))
                .child(opti_status_el)
                .children(rows.into_iter().map(|(k, v)| pill_kv(k, v, c, is_dark))),
        )
        .child(bp_muted_xs(t("bigpicture.perf.next_launch_note"), c))
        .into_any_element()
}

fn render_system_preview(
    snap: &PerfSnapshot,
    scope: &PerfScope,
    mesa_anti_lag_available: bool,
    gamemode_available: bool,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let gamemode_val = if gamemode_available {
        on_off_label(snap.game_mode)
    } else {
        t("bigpicture.perf.missing")
    };
    let anti_lag_val = if snap.amd_anti_lag {
        t("bigpicture.toggle.on")
    } else if mesa_anti_lag_available {
        t("bigpicture.toggle.off")
    } else {
        t("bigpicture.perf.missing")
    };
    let mut rows: Vec<(SharedString, SharedString)> = Vec::new();
    if cfg!(target_os = "linux") {
        rows.push(("GameMode".into(), gamemode_val));
        rows.push((t("bigpicture.perf.amd_anti_lag"), anti_lag_val));
        if matches!(scope, PerfScope::Game(_, _)) {
            rows.push((
                t("bigpicture.perf.mesa_glthread"),
                on_off_label(snap.mesa_glthread),
            ));
        }
    }
    rows.extend([
        (t("bigpicture.perf.bg_mute"), on_off_label(snap.bg_mute)),
        (
            t("bigpicture.perf.bg_fps"),
            fps_or_uncapped(snap.bg_fps_cap),
        ),
        (
            t("bigpicture.perf.bg_pause"),
            on_off_label(snap.bg_pause_playtime),
        ),
    ]);

    v_flex()
        .gap_3()
        .child(bp_icon_cap(
            IconName::Flame,
            t("bigpicture.perf.tab.system"),
            c,
        ))
        .child(kv_list(rows, c, is_dark))
        .into_any_element()
}

fn kv_list(
    rows: impl IntoIterator<Item = (SharedString, SharedString)>,
    c: Colors,
    is_dark: bool,
) -> impl IntoElement {
    v_flex()
        .gap_1p5()
        .children(rows.into_iter().map(|(k, v)| pill_kv(k, v, c, is_dark)))
}

fn tool_status_row(
    label: &str,
    installed: bool,
    c: Colors,
    is_dark: bool,
) -> impl IntoElement + use<> {
    let badge = t(if installed {
        "bigpicture.perf.installed"
    } else {
        "bigpicture.perf.missing"
    });
    tool_status_row_label(label, installed, badge, c, is_dark)
}

fn tool_status_row_label(
    label: &str,
    installed: bool,
    badge: SharedString,
    c: Colors,
    is_dark: bool,
) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .justify_between()
        .items_center()
        .rounded(rems(0.7))
        .bg(c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }))
        .child(div().text_sm().font_medium().child(label.to_string()))
        .child(
            h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .font_semibold()
                .text_color(if installed {
                    c.primary
                } else {
                    c.muted_foreground
                })
                .child(
                    Icon::new(if installed {
                        IconName::CircleCheck
                    } else {
                        IconName::TriangleAlert
                    })
                    .xsmall(),
                )
                .child(badge),
        )
}

fn pill_kv(
    k: impl Into<SharedString>,
    v: SharedString,
    c: Colors,
    is_dark: bool,
) -> impl IntoElement {
    h_flex()
        .px_3()
        .py_1p5()
        .gap_2()
        .justify_between()
        .items_center()
        .rounded(rems(0.7))
        .bg(c.foreground.opacity(if is_dark { 0.05 } else { 0.04 }))
        .text_sm()
        .child(div().text_color(c.muted_foreground).child(k.into()))
        .child(div().font_semibold().text_color(c.foreground).child(v))
}

fn requirement(text: SharedString, c: Colors) -> impl IntoElement + use<> {
    bp_h_box(0.65, c.primary.opacity(0.10), c.primary.opacity(0.36))
        .px_3()
        .py_2()
        .gap_2()
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(c.primary),
        )
        .child(div().flex_1().text_sm().font_semibold().child(text))
}

pub(super) fn compact_summary(
    st: &PerfStudioState,
    snap: &PerfSnapshot,
    hz: Option<u32>,
    c: Colors,
) -> AnyElement {
    use irori_ui_dialogs::perf::frame_preview::FramePreview;
    let summary = match st.tab {
        PerfTab::FrameGen => {
            if let Some(warning) = st.readiness(snap).warning() {
                return requirement(warning, c).into_any_element();
            }
            if !(snap.lsfg.enabled || snap.afmf.enabled) {
                return div().into_any_element();
            }
            let p = FramePreview::new(
                &snap.lsfg,
                &snap.afmf,
                snap.smooth_motion,
                st.sample_fps,
                hz,
            );
            let prefix = if p.adaptive { "≤" } else { "" };
            format!(
                "{}  ·  {} → {prefix}{} FPS",
                t("bigpicture.perf.preview"),
                st.sample_fps,
                p.output
            )
        }
        _ if snap.hud_enabled => format!(
            "{}  ·  {}",
            super::hud_preset_label(snap.hud_profile.preset),
            irori_ui_bigpicture::types::hud_position_label(snap.hud_profile.position)
        ),
        _ => t("bigpicture.perf.hud_off_preview").to_string(),
    };
    div()
        .text_sm()
        .font_semibold()
        .text_color(c.muted_foreground)
        .child(summary)
        .into_any_element()
}
