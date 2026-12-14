//! Contextual right-hand live preview, Steam/non-Steam launch integration card,
//! and tool-status column for `Overlay::PerfStudio`.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, IntoElement, ParentElement as _, SharedString, Styled as _, div, px, rems,
};
use irori_core::{HudOrientation, HudPosition};
use irori_services::frame_gen::FrameGenToolStatus;
use irori_services::vkbasalt::VkBasaltStatus;
use irori_ui::i18n::t;

use super::actions::PerfSnapshot;
use super::rows::{gamescope_resolution_label, upscaler_label, vsync_label};
use super::steam_sync::SteamSyncStatus;
use super::{
    FrameGenMethod, OptiFsr4Mode, PerfScope, PerfStudioState, PerfTab, active_frame_gen_method,
    active_opti_fsr4,
};
use crate::view::Colors;

/// Sample vertical offsets (top margin in px inside a 16px plot) matching
/// MangoHud's jagged green frametime waveform.
const FRAMETIME_WAVE_TOP_PX: [f32; 28] = [
    8.0, 8.0, 7.0, 9.0, 6.0, 9.0, 8.0, 7.0, 8.0, 8.0, 8.0, 7.0, 9.0, 7.0, 8.0, 8.0, 6.0, 9.0, 7.0,
    8.0, 8.0, 7.0, 8.0, 5.0, 10.0, 7.0, 8.0, 8.0,
];

pub(crate) fn render_perf_preview(
    st: &PerfStudioState,
    snap: &PerfSnapshot,
    c: Colors,
) -> AnyElement {
    let is_dark = c.background.l < 0.5;
    let body = match st.tab {
        PerfTab::Hud => render_hud_preview(snap, c, is_dark),
        PerfTab::FrameGen => render_framegen_preview(snap, &st.frame_gen_status, c, is_dark),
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
    let launch_card = render_launch_integration_card(st, c, is_dark);
    v_flex()
        .w_full()
        .h_full()
        .p_4()
        .gap_3()
        .justify_between()
        .rounded(rems(0.95))
        .bg(c.background.opacity(if is_dark { 0.42 } else { 0.65 }))
        .border_1()
        .border_color(c.foreground.opacity(0.09))
        .child(v_flex().w_full().min_w_0().gap_3().child(body))
        .child(launch_card)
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
        (PerfScope::Game(_, _), SteamSyncStatus::NotSteam) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.auto_launch_note"),
            None,
        ),
        (PerfScope::Game(_, _), SteamSyncStatus::AureliaDirect) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.steam_aurelia_note"),
            None,
        ),
        (PerfScope::Game(_, _), SteamSyncStatus::Loading) => (
            IconName::RefreshCw,
            c.muted_foreground,
            t("bigpicture.perf.steam_loading"),
            None,
        ),
        (PerfScope::Game(_, _), SteamSyncStatus::Synced) => (
            IconName::CircleCheck,
            c.green,
            t("bigpicture.perf.steam_synced"),
            None,
        ),
        (
            PerfScope::Game(_, _),
            SteamSyncStatus::OutOfSync {
                steam_running,
                can_close_steam,
            },
        ) => (
            IconName::TriangleAlert,
            c.primary,
            t("bigpicture.perf.steam_out_of_sync"),
            Some(if *steam_running && !*can_close_steam {
                t("bigpicture.perf.steam_deck_note")
            } else {
                t("bigpicture.perf.steam_apply")
            }),
        ),
        (PerfScope::Game(_, _), SteamSyncStatus::Unavailable(err)) => (
            IconName::TriangleAlert,
            c.muted_foreground,
            t("bigpicture.perf.steam_unavailable"),
            Some(err.clone()),
        ),
    };

    v_flex()
        .w_full()
        .p_3()
        .gap_1p5()
        .rounded(rems(0.75))
        .bg(accent.opacity(if is_dark { 0.11 } else { 0.08 }))
        .border_1()
        .border_color(accent.opacity(0.32))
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
            d.child(
                div()
                    .text_xs()
                    .text_color(c.muted_foreground)
                    .line_height(rems(1.1))
                    .child(n),
            )
        })
}

fn render_hud_preview(snap: &PerfSnapshot, c: Colors, is_dark: bool) -> AnyElement {
    let p = &snap.hud_profile;
    let sim_fps = p.fps_limit.filter(|&v| v > 0).unwrap_or(120);
    let sim_ms = 1000.0_f32 / (sim_fps as f32);
    let mut lines: Vec<(&'static str, SharedString)> = Vec::new();
    // Follow MangoHud's real top-to-bottom row order: GPU, VRAM, CPU, RAM, BAT, FPS, 1% Low, Frametime graph.
    if p.gpu_stats || p.gpu_temp || p.gpu_junction_temp {
        let gpu_line = if p.gpu_junction_temp {
            "74% 72°C Jnc"
        } else if p.gpu_temp {
            "74% 64°C"
        } else {
            "74%"
        };
        lines.push(("GPU", gpu_line.into()));
    }
    if p.vram {
        lines.push(("VRAM", "6.2GB".into()));
    }
    if p.cpu_stats || p.cpu_temp {
        lines.push(("CPU", "38% 58°C".into()));
    }
    if p.ram {
        lines.push(("RAM", "11.4GB".into()));
    }
    if p.device_battery || p.gamepad_battery {
        lines.push(("BAT", "84%".into()));
    }
    if p.fps || p.frametime {
        let fps_val: SharedString = if p.frametime || p.frame_timing {
            format!("{sim_fps} FPS {sim_ms:.1}ms").into()
        } else {
            format!("{sim_fps} FPS").into()
        };
        lines.push(("DXVK", fps_val));
    }
    if p.fps_1_low {
        let low = ((sim_fps as f32) * 0.82).round() as u32;
        lines.push(("1% Low", format!("{low} FPS").into()));
    }
    if lines.is_empty() && !p.frame_timing {
        lines.push(("FPS", format!("{sim_fps}").into()));
    }

    let font_px = (10.5 * p.font_scale.clamp(0.75, 1.50)).round();
    let alpha = p.background_alpha.clamp(0.0, 1.0);
    let corner_px = f32::from(p.round_corners.min(14));
    let horizontal = p.orientation == HudOrientation::Horizontal;
    let show_graph = p.frame_timing;
    let graph_color = gpui_kit::hsla(135.0 / 360.0, 0.78, 0.56, 1.0);
    let minmax: SharedString = format!(
        "min: {:.1}ms  max: {:.1}ms",
        (sim_ms * 0.72).max(0.1),
        sim_ms * 1.38
    )
    .into();

    let hud_box = if horizontal {
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_2p5()
            .py_1()
            .rounded(px(corner_px))
            .bg(gpui_kit::black().opacity(alpha))
            .border_1()
            .border_color(gpui_kit::white().opacity(if alpha > 0.1 { 0.14 } else { 0.0 }))
            .text_size(px(font_px))
            .children(lines.into_iter().map(|(k, v)| {
                h_flex()
                    .gap_1()
                    .child(div().text_color(c.primary).font_semibold().child(k))
                    .child(div().text_color(gpui_kit::white()).child(v))
            }))
            .when(show_graph, |d| {
                d.child(h_flex().w(px(44.0)).h(px(12.0)).items_start().children(
                    FRAMETIME_WAVE_TOP_PX.iter().take(14).map(|&top| {
                        div()
                            .flex_1()
                            .h_full()
                            .pt(px((top - 2.0).max(1.0)))
                            .child(div().w_full().h(px(1.5)).bg(graph_color))
                    }),
                ))
            })
            .into_any_element()
    } else {
        v_flex()
            .min_w(rems(9.5))
            .gap_0p5()
            .px_2p5()
            .py_1p5()
            .rounded(px(corner_px))
            .bg(gpui_kit::black().opacity(alpha))
            .border_1()
            .border_color(gpui_kit::white().opacity(if alpha > 0.1 { 0.14 } else { 0.0 }))
            .text_size(px(font_px))
            .children(lines.into_iter().map(|(k, v)| {
                h_flex()
                    .gap_2()
                    .justify_between()
                    .child(div().text_color(c.primary).font_semibold().child(k))
                    .child(div().text_color(gpui_kit::white()).child(v))
            }))
            .when(show_graph, |d| {
                d.child(
                    v_flex()
                        .w_full()
                        .pt_1()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .gap_2()
                                .text_size(px((font_px * 0.82).max(8.0)))
                                .child(
                                    div()
                                        .text_color(c.primary)
                                        .font_semibold()
                                        .child("Frametime"),
                                )
                                .child(
                                    div()
                                        .text_color(gpui_kit::white().opacity(0.85))
                                        .child(minmax),
                                ),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .h(px(16.0))
                                .items_start()
                                .bg(gpui_kit::white().opacity(0.05))
                                .rounded(px(2.0))
                                .children(FRAMETIME_WAVE_TOP_PX.iter().map(|&top| {
                                    div()
                                        .flex_1()
                                        .h_full()
                                        .pt(px(top))
                                        .child(div().w_full().h(px(1.5)).bg(graph_color))
                                })),
                        ),
                )
            })
            .into_any_element()
    };

    let stage = div()
        .w_full()
        .h(rems(12.5))
        .p_3()
        .rounded(rems(0.8))
        .bg(gpui_kit::hsla(
            222.0 / 360.0,
            0.28,
            if is_dark { 0.08 } else { 0.14 },
            1.0,
        ))
        .border_1()
        .border_color(c.foreground.opacity(0.10))
        .flex()
        .map(|d| match p.position {
            HudPosition::TopLeft => d.items_start().justify_start(),
            HudPosition::TopCenter => d.items_start().justify_center(),
            HudPosition::TopRight => d.items_start().justify_end(),
            HudPosition::BottomLeft => d.items_end().justify_start(),
            HudPosition::BottomCenter => d.items_end().justify_center(),
            HudPosition::BottomRight => d.items_end().justify_end(),
            HudPosition::MiddleLeft => d.items_center().justify_start(),
            HudPosition::MiddleRight => d.items_center().justify_end(),
        })
        .when(snap.hud_enabled, |d| d.child(hud_box))
        .when(!snap.hud_enabled, |d| {
            d.items_center().justify_center().child(
                div()
                    .px_3()
                    .py_1()
                    .rounded_full()
                    .bg(gpui_kit::white().opacity(0.08))
                    .text_sm()
                    .text_color(gpui_kit::white().opacity(0.65))
                    .child(t("bigpicture.perf.hud_off_preview")),
            )
        });

    let fps_str = match p.fps_limit {
        Some(fps) => SharedString::from(format!("{fps} FPS")),
        None => t("bigpicture.quick.fps_uncapped"),
    };

    v_flex()
        .gap_3()
        .child(section_title(
            t("bigpicture.perf.preview"),
            IconName::Monitor,
            c,
        ))
        .child(stage)
        .child(
            v_flex()
                .gap_1p5()
                .child(pill_kv(t("bigpicture.perf.fps_limit"), fps_str, c, is_dark))
                .child(pill_kv("VSync", vsync_label(p.vsync), c, is_dark)),
        )
        .child(info_note(t("bigpicture.perf.live_reload_note"), c))
        .into_any_element()
}

fn render_framegen_preview(
    snap: &PerfSnapshot,
    status: &FrameGenToolStatus,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let method = active_frame_gen_method(&snap.lsfg, &snap.afmf);
    let summary = match method {
        FrameGenMethod::Off => t("bigpicture.toggle.off"),
        FrameGenMethod::LsfgVk => SharedString::from(format!(
            "LSFG-VK · {}x · {}%",
            snap.lsfg.multiplier.max(2),
            if snap.lsfg.flow_scale == 0 {
                100
            } else {
                snap.lsfg.flow_scale
            }
        )),
        FrameGenMethod::Mako => {
            if snap.lsfg.adaptive_mode {
                SharedString::from(format!("MAKO · {} FPS", snap.lsfg.target_fps.max(60)))
            } else {
                SharedString::from(format!("MAKO · {}x", snap.lsfg.multiplier.max(2)))
            }
        }
        FrameGenMethod::Afmf => SharedString::from("AFMF"),
    };

    let scaling_badge = (method == FrameGenMethod::Mako
        && !snap.lsfg.scaling_method.trim().is_empty())
    .then(|| {
        pill_kv(
            t("bigpicture.perf.spatial_scaling"),
            SharedString::from(format!(
                "{} {}%",
                snap.lsfg.scaling_method.to_uppercase(),
                snap.lsfg.scaling_sharpness
            )),
            c,
            is_dark,
        )
    });

    v_flex()
        .gap_3()
        .child(section_title(
            t("bigpicture.perf.pipeline"),
            IconName::Scaling,
            c,
        ))
        .child(
            v_flex()
                .gap_1p5()
                .child(pill_kv(t("bigpicture.perf.method"), summary, c, is_dark))
                .children(scaling_badge),
        )
        .child(section_title(
            t("bigpicture.perf.layers"),
            IconName::Layers,
            c,
        ))
        .child(tool_status_row(
            "LSFG-VK",
            status.lsfg_vk_installed,
            c,
            is_dark,
        ))
        .child(tool_status_row("MAKO", status.mako_installed, c, is_dark))
        .child(tool_status_row("AFMF", status.afmf_installed, c, is_dark))
        .child(info_note(t("bigpicture.perf.next_launch_note"), c))
        .into_any_element()
}

fn render_postfx_preview(
    snap: &PerfSnapshot,
    vk_status: &VkBasaltStatus,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let mut chain: Vec<SharedString> = Vec::new();
    if snap.vkbasalt.smaa > 0 {
        chain.push(format!("SMAA {}%", snap.vkbasalt.smaa).into());
    }
    if snap.vkbasalt.fxaa > 0 {
        chain.push(format!("FXAA {}%", snap.vkbasalt.fxaa).into());
    }
    if snap.vkbasalt.cas > 0 {
        chain.push(format!("CAS {}%", snap.vkbasalt.cas).into());
    }
    if snap.vkbasalt.dls > 0 {
        chain.push(format!("DLS {}%", snap.vkbasalt.dls).into());
    }
    for fx in &snap.vkbasalt.effects {
        chain.push(SharedString::from(fx.clone()));
    }

    let layer_label = if vk_status.availability.via_mako {
        "vkBasalt (MAKO)"
    } else {
        "vkBasalt"
    };

    v_flex()
        .gap_3()
        .child(section_title(
            t("bigpicture.perf.pipeline"),
            IconName::Palette,
            c,
        ))
        .child(tool_status_row(
            layer_label,
            vk_status.availability.available,
            c,
            is_dark,
        ))
        .child(if !snap.vkbasalt.enabled || chain.is_empty() {
            div()
                .text_sm()
                .text_color(c.muted_foreground)
                .child(t("bigpicture.perf.no_effects"))
                .into_any_element()
        } else {
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .children(chain.into_iter().map(|item| {
                    div()
                        .px_2p5()
                        .py_1()
                        .rounded_full()
                        .bg(c.primary.opacity(if is_dark { 0.2 } else { 0.14 }))
                        .border_1()
                        .border_color(c.primary.opacity(0.45))
                        .text_xs()
                        .font_semibold()
                        .text_color(c.foreground)
                        .child(item)
                }))
                .into_any_element()
        })
        .child(info_note(t("bigpicture.perf.next_launch_note"), c))
        .into_any_element()
}

fn render_upscaling_preview(
    snap: &PerfSnapshot,
    scope: &PerfScope,
    opti_installed: Option<bool>,
    c: Colors,
    is_dark: bool,
) -> AnyElement {
    let gs_state = if snap.gamescope.is_enabled() {
        if snap.gamescope.enable_upscaling && !snap.gamescope.upscale_method.is_empty() {
            let res =
                gamescope_resolution_label(&snap.gamescope.game_width, &snap.gamescope.game_height);
            if !snap.gamescope.game_width.trim().is_empty() {
                SharedString::from(format!(
                    "{} · {res}",
                    snap.gamescope.upscale_method.to_uppercase()
                ))
            } else {
                SharedString::from(snap.gamescope.upscale_method.to_uppercase())
            }
        } else {
            t("bigpicture.toggle.on")
        }
    } else {
        t("bigpicture.toggle.off")
    };
    let reflex = match snap.optiscaler.force_reflex {
        1 => t("bigpicture.toggle.off"),
        2 => t("bigpicture.toggle.on"),
        _ => t("bigpicture.perf.auto"),
    };
    let lflex = if !snap.optiscaler.force_latency_flex {
        t("bigpicture.toggle.off")
    } else if snap.optiscaler.latency_flex_mode == 1 {
        t("bigpicture.perf.aggressive")
    } else {
        t("bigpicture.perf.conservative")
    };

    let dx12 = upscaler_label(&snap.optiscaler.dx12_upscaler);
    let dx11 = upscaler_label(&snap.optiscaler.dx11_upscaler);
    let fsr4: SharedString = match active_opti_fsr4(
        snap.fsr4_upgrade,
        snap.fsr4_rdna3_upgrade,
        snap.optiscaler.force_fsr4_i8,
    ) {
        OptiFsr4Mode::Off => t("bigpicture.toggle.off"),
        OptiFsr4Mode::Rdna4 => "RDNA 4 (FP8)".into(),
        OptiFsr4Mode::Rdna23 => "RDNA 2/3 (INT8)".into(),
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

    v_flex()
        .gap_3()
        .child(section_title(
            t("bigpicture.perf.pipeline"),
            IconName::Monitor,
            c,
        ))
        .child(
            v_flex()
                .gap_1p5()
                .child(pill_kv("Gamescope", gs_state, c, is_dark))
                .child(opti_status_el)
                .child(pill_kv("DX12", dx12, c, is_dark))
                .child(pill_kv("DX11 / VK", dx11, c, is_dark))
                .child(pill_kv("FSR 4", fsr4, c, is_dark))
                .when(cfg!(target_os = "linux"), |d| {
                    d.child(pill_kv(
                        t("bigpicture.perf.xess_upgrade"),
                        t(if snap.xess_upgrade {
                            "bigpicture.toggle.on"
                        } else {
                            "bigpicture.toggle.off"
                        }),
                        c,
                        is_dark,
                    ))
                })
                .child(pill_kv("Reflex", reflex, c, is_dark))
                .child(pill_kv("LatencyFlex", lflex, c, is_dark)),
        )
        .child(info_note(t("bigpicture.perf.next_launch_note"), c))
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
    let bg_fps = if snap.bg_fps_cap == 0 {
        t("bigpicture.quick.fps_uncapped")
    } else {
        SharedString::from(format!("{} FPS", snap.bg_fps_cap))
    };
    let on_off = |on: bool| {
        t(if on {
            "bigpicture.toggle.on"
        } else {
            "bigpicture.toggle.off"
        })
    };
    let gamemode_val = if !gamemode_available {
        t("bigpicture.perf.missing")
    } else {
        on_off(snap.game_mode)
    };
    let anti_lag_val = if snap.amd_anti_lag {
        t("bigpicture.toggle.on")
    } else if mesa_anti_lag_available {
        t("bigpicture.toggle.off")
    } else {
        t("bigpicture.perf.missing")
    };

    v_flex()
        .gap_3()
        .child(section_title(
            t("bigpicture.perf.tab.system"),
            IconName::Flame,
            c,
        ))
        .child(
            v_flex()
                .gap_1p5()
                .when(cfg!(target_os = "linux"), |d| {
                    d.child(pill_kv("GameMode", gamemode_val, c, is_dark))
                        .child(pill_kv(
                            t("bigpicture.perf.amd_anti_lag"),
                            anti_lag_val,
                            c,
                            is_dark,
                        ))
                        .when(matches!(scope, PerfScope::Game(_, _)), |d| {
                            d.child(pill_kv(
                                t("bigpicture.perf.mesa_glthread"),
                                on_off(snap.mesa_glthread),
                                c,
                                is_dark,
                            ))
                        })
                })
                .child(pill_kv(
                    t("bigpicture.perf.bg_mute"),
                    on_off(snap.bg_mute),
                    c,
                    is_dark,
                ))
                .child(pill_kv(t("bigpicture.perf.bg_fps"), bg_fps, c, is_dark))
                .child(pill_kv(
                    t("bigpicture.perf.bg_pause"),
                    on_off(snap.bg_pause_playtime),
                    c,
                    is_dark,
                )),
        )
        .into_any_element()
}

fn section_title(label: SharedString, icon: IconName, c: Colors) -> impl IntoElement {
    h_flex()
        .gap_2()
        .items_center()
        .text_sm()
        .font_semibold()
        .text_color(c.muted_foreground)
        .child(Icon::new(icon).small().text_color(c.primary))
        .child(label)
}

fn tool_status_row(label: &str, installed: bool, c: Colors, is_dark: bool) -> impl IntoElement {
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
) -> impl IntoElement {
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

fn info_note(text: SharedString, c: Colors) -> impl IntoElement {
    div().text_xs().text_color(c.muted_foreground).child(text)
}
