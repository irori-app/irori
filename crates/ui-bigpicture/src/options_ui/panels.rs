//! Read-only profile summaries, game identity, and actionable notices.
use crate::Colors;
use crate::hooks::PagePerfSnapshot;
use crate::model::GameState;
use crate::page_helpers::trunc;
use crate::row_helpers::bp_h_box;
use crate::tab_rail::bp_status_banner;
use crate::text::{status_label, store_name};
use crate::types::{
    FrameGenMethod, OptiFsr4Mode, OptionsTab, PerfSnapshot, active_frame_gen_method,
    active_opti_fsr4, fps_cap_label, frame_gen_method_label,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, rems,
};
use irori_core::GameInfo;
use irori_ui::components::{GameCover, RowClickFn};
use irori_ui::i18n::{t, t_args};
use std::sync::Arc;

pub struct PerfSummaryFlags {
    pub fg_method: FrameGenMethod,
    pub opti_active: bool,
    pub fsr4_mode: OptiFsr4Mode,
    pub optifg_active: bool,
}

pub fn perf_flags(
    page_snap: Option<&PagePerfSnapshot>,
    snap: &PerfSnapshot,
    allow_unknown_enabled: bool,
) -> PerfSummaryFlags {
    let opti_active = page_snap.is_some_and(|s| {
        s.optiscaler_installed == Some(true)
            && if allow_unknown_enabled {
                s.optiscaler_enabled != Some(false)
            } else {
                s.optiscaler_enabled == Some(true)
            }
    });
    let opti_anr_fg = page_snap.is_some_and(|s| s.optiscaler_anr_fg);
    let fg_out = snap.optiscaler.fg_output.trim();
    let optifg_active = opti_active
        && (opti_anr_fg
            || snap.optiscaler.force_mlfg_rdna3
            || (!fg_out.is_empty()
                && !fg_out.eq_ignore_ascii_case("auto")
                && !fg_out.eq_ignore_ascii_case("nofg")));
    PerfSummaryFlags {
        fg_method: active_frame_gen_method(&snap.lsfg, &snap.afmf),
        opti_active,
        fsr4_mode: active_opti_fsr4(
            snap.fsr4_upgrade,
            snap.fsr4_rdna3_upgrade,
            snap.optiscaler.force_fsr4_i8,
            snap.optiscaler.fsr4_gpu_mode,
        ),
        optifg_active,
    }
}

pub fn clickable_action_banner(
    id: &'static str,
    icon: IconName,
    copy: (SharedString, SharedString, SharedString),
    glyph_el: AnyElement,
    c: Colors,
    on_click: RowClickFn,
) -> AnyElement {
    let (title, desc, btn_label) = copy;
    bp_status_banner(icon, c.primary, title, Some(desc), c)
        .id(id)
        .cursor_pointer()
        .hover(|s| s.bg(c.primary.opacity(0.22)))
        .child(
            h_flex()
                .flex_shrink_0()
                .px_3()
                .py_1()
                .gap_1p5()
                .items_center()
                .rounded_full()
                .bg(c.primary)
                .text_color(c.primary_foreground)
                .text_xs()
                .font_bold()
                .child(glyph_el)
                .child(btn_label),
        )
        .on_click(move |ev, window, cx| on_click(ev, window, cx))
        .into_any_element()
}

pub fn rail_identity(
    game: &Arc<GameInfo>,
    size: Option<String>,
    c: Colors,
    compact: bool,
) -> impl IntoElement {
    let store = store_name(game.runner());
    let detail = match size {
        Some(size) => SharedString::from(format!("{store}  ·  {size}")),
        None => store,
    };
    h_flex()
        .flex_shrink_0()
        .mx_1()
        .pt_1()
        .pb_3p5()
        .gap_3p5()
        .border_b_1()
        .border_color(c.foreground.opacity(0.11))
        .child(
            GameCover::new(game.clone())
                .when(c.hearth, |el| {
                    el.jacket(crate::hearth::edition(c, &game.title))
                })
                .width(rems(if compact { 2.25 } else { 3.4 }))
                .radius(c.radius),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    trunc(game.title.clone())
                        .text_color(c.foreground)
                        .font_extrabold()
                        .text_size(rems(if compact { 1.12 } else { 1.35 }))
                        .line_height(rems(1.65)),
                )
                .child(trunc(detail).text_sm().text_color(c.muted_foreground)),
        )
}

/// Describe the saved profile separately from both keyboard focus and live readings.
pub fn profile_summary(
    game: &GameInfo,
    tab: OptionsTab,
    snap: &PerfSnapshot,
    flags: &PerfSummaryFlags,
    c: Colors,
    row_bg: Hsla,
) -> Option<AnyElement> {
    let (title, desc) = match tab {
        OptionsTab::Performance if !cfg!(windows) => (
            fps_cap_label(snap.hud_profile.fps_limit),
            if snap.gamescope.is_enabled() {
                t("bigpicture.perf.fps_gamescope_desc")
            } else {
                t("bigpicture.options.session_hint")
            },
        ),
        OptionsTab::Compatibility => {
            let platform = game.installed_platform()?;
            let description = match platform {
                irori_core::InstallPlatform::Linux => t("bigpicture.page.compat_linux_native"),
                irori_core::InstallPlatform::Mac => t("bigpicture.page.compat_mac_native"),
                irori_core::InstallPlatform::Windows if !cfg!(windows) => {
                    t("bigpicture.page.compat_windows_proton")
                }
                _ => return None,
            };
            (
                format!("{} · {}", store_name(game.runner()), platform.label()).into(),
                description,
            )
        }
        OptionsTab::FrameGen => (
            if flags.optifg_active {
                "OptiFG".into()
            } else {
                frame_gen_method_label(flags.fg_method)
            },
            t("bigpicture.perf.auto_launch_note"),
        ),
        OptionsTab::DisplayScaling if snap.gamescope.is_enabled() => {
            ("Gamescope".into(), t("bigpicture.perf.auto_launch_note"))
        }
        OptionsTab::DisplayScaling if flags.opti_active => {
            ("OptiScaler".into(), t("bigpicture.perf.auto_launch_note"))
        }
        OptionsTab::PostFx if snap.vkbasalt.enabled => {
            ("vkBasalt".into(), t("bigpicture.perf.next_launch_note"))
        }
        _ => return None,
    };
    Some(
        bp_h_box(
            0.9,
            row_bg.blend(c.green.opacity(0.10)),
            c.green.opacity(0.28),
        )
        .flex_shrink_0()
        .min_h(rems(4.625))
        .py_2p5()
        .px_4()
        .gap_4()
        .child(
            Icon::new(tab.icon())
                .size(rems(1.5))
                .flex_shrink_0()
                .text_color(c.green),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    trunc(title)
                        .text_size(rems(1.1))
                        .line_height(rems(1.4))
                        .font_extrabold()
                        .text_color(c.green),
                )
                .child(
                    div()
                        .text_size(rems(0.9375))
                        .line_height(rems(1.25))
                        .line_clamp(2)
                        .text_color(c.foreground.opacity(0.87))
                        .child(desc),
                ),
        )
        .into_any_element(),
    )
}

pub fn options_pending_banner(
    active_tab: OptionsTab,
    ludusavi_missing: bool,
    c: Colors,
) -> Option<AnyElement> {
    if active_tab == OptionsTab::Saves && ludusavi_missing {
        Some(
            bp_status_banner(
                IconName::TriangleAlert,
                c.danger,
                t("bigpicture.options.ludusavi_missing_title"),
                Some(t("bigpicture.options.ludusavi_missing_desc")),
                c,
            )
            .into_any_element(),
        )
    } else if active_tab == OptionsTab::Controller && irori_core::platform::in_steam_gamepad_ui() {
        Some(
            bp_status_banner(
                IconName::Gamepad2,
                c.primary,
                t("bigpicture.options.steam_input_notice_title"),
                Some(t("bigpicture.options.steam_input_notice_desc")),
                c,
            )
            .into_any_element(),
        )
    } else {
        None
    }
}

fn game_status(state: GameState) -> SharedString {
    if state.playing {
        t("bigpicture.status.playing")
    } else if let Some(kind) = state.busy {
        status_label(kind)
    } else if !state.installed {
        t("bigpicture.state.not_installed")
    } else if state.has_update {
        t("bigpicture.state.update_available")
    } else {
        t("bigpicture.state.installed")
    }
}

pub fn context_line(game: &GameInfo, state: GameState, tab: OptionsTab) -> SharedString {
    if tab == OptionsTab::Manage {
        return format!("{} · {}", store_name(game.runner()), game_status(state)).into();
    }
    let profile = t_args("bigpicture.options.profile_name", &[("title", &game.title)]);
    if tab == OptionsTab::Performance && state.playing {
        return profile;
    }
    if matches!(
        tab,
        OptionsTab::Compatibility
            | OptionsTab::Controller
            | OptionsTab::FrameGen
            | OptionsTab::DisplayScaling
            | OptionsTab::PostFx
            | OptionsTab::Performance
    ) {
        format!("{profile} · {}", t("bigpicture.perf.fps_next_launch_badge")).into()
    } else {
        profile
    }
}
