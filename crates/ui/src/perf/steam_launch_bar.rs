//! Unified Steam Launch Options composer helper and reusable confirmation
//! dialog shared across Global Settings, FPS Overlay, Controller Remaps, Frame
//! Interpolation, and Post-Processing.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClipboardItem, IntoElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div,
};
use irori_core::GameId;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchFeature, SteamLaunchScope,
};

use crate::components::{
    CapsuleBtn, CapsuleBtnExt as _, ModalShellSpec, PillTone, close_modal_button, modal_footer,
    open_modal_shell,
};
use crate::i18n::{t, t_args};
use crate::perf::perf_probes::has_mangohud_bin;
use crate::store_ports::steam::{SteamPort, SteamRunning};
use crate::surface::surface_inset;
use crate::theme::UiColors;
use crate::{backend, models};

pub fn cached_mako_bin() -> Option<&'static str> {
    irori_services::steam_launch_compose::cached_mako_bin()
}

pub fn compose_for_ui_with_extras(
    scope: &SteamLaunchScope,
    extras: &SteamGameLaunchExtras,
    cx: &App,
) -> SteamLaunchComposition {
    backend(cx).compose_steam_launch_with_extras_sync(
        scope,
        has_mangohud_bin(),
        cached_mako_bin(),
        extras,
    )
}

pub fn compose_for_ui(
    scope: &SteamLaunchScope,
    extra_mod_args: &[String],
    cx: &App,
) -> SteamLaunchComposition {
    backend(cx).compose_steam_launch_sync(
        scope,
        has_mangohud_bin(),
        cached_mako_bin(),
        extra_mod_args,
    )
}

pub fn flush_sidecars(comp: &SteamLaunchComposition, scope: &SteamLaunchScope, cx: &App) {
    let b = backend(cx);
    if let Some((profile_id, path)) = comp.controller_file.clone() {
        let ctrl = models(cx).settings.read(cx).app.controller.clone();
        b.spawn_blocking(move || {
            if let Err(err) = ctrl.write_profile_file(&profile_id, &path) {
                tracing::warn!("failed to write Steam controller profile sidecar: {err:#}");
            }
        });
    }
    if comp.vkbasalt_file.is_some() {
        let (game_id, vk_settings) = match scope {
            SteamLaunchScope::PerGame(id) => (Some(id.clone()), b.settings.game(id).vkbasalt),
            SteamLaunchScope::Global => (None, b.settings.app().game.vkbasalt.clone()),
        };
        let b2 = b.clone();
        b.spawn(async move {
            if let Err(err) = b2.sync_vkbasalt_config(game_id.as_ref(), vk_settings).await {
                tracing::warn!("failed to sync Steam vkBasalt sidecar: {err:#}");
            }
        });
    }
    if let Some(sidecar) = comp.mangohud_sidecar.clone() {
        let app = b.settings.app();
        b.spawn(async move {
            if let Err(err) = irori_runtime::hud::write_steam_mangohud_sidecar(
                irori_core::Paths::get(),
                &app,
                &sidecar.conf_name,
                &sidecar.profile,
            )
            .await
            {
                tracing::warn!("failed to write Steam MangoHud sidecar: {err:#}");
            }
        });
    }
}

pub type OnSteamSaved = Arc<dyn Fn(Option<String>, &mut Window, &mut App) + Send + Sync>;

#[derive(Clone)]
struct SteamSaveReq {
    steam: Arc<dyn SteamPort>,
    app_id: String,
    title: SharedString,
    line: Option<String>,
    can_close_steam: bool,
    on_saved: Option<OnSteamSaved>,
}

pub fn save_to_steam(id: GameId, line: String, window: &mut Window, cx: &mut App) {
    save_to_steam_with_callback(id, Some(line), None, window, cx);
}

pub fn save_to_steam_with_callback(
    id: GameId,
    line: Option<String>,
    on_saved: Option<OnSteamSaved>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(steam) = crate::store_ports::steam_port(cx) else {
        return;
    };
    let title: SharedString = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
        .into();
    let app_id = id.app_name.to_string();
    let (steam_check, app_check) = (steam.clone(), app_id.clone());
    let check_task = crate::run(
        cx,
        async move { steam_check.launch_options(&app_check).await },
    );
    window
        .spawn(cx, async move |cx| {
            let state = match check_task.await {
                Ok(s) => s,
                Err(e) => {
                    if let Err(err) = cx.update(|w, cx| {
                        w.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.steam_launch.save_failed")),
                            cx,
                        );
                    }) {
                        tracing::debug!("steam save error notification skipped: {err:#}");
                    }
                    return;
                }
            };
            let req = SteamSaveReq {
                steam,
                app_id,
                title,
                line,
                can_close_steam: state.can_close_steam,
                on_saved,
            };
            if let Err(err) = cx.update(|w, cx| {
                if state.steam_running {
                    open_close_steam_confirm(req, w, cx);
                } else {
                    run_steam_save(req, false, w, cx);
                }
            }) {
                tracing::debug!("steam save dialog update skipped: {err:#}");
            }
        })
        .detach();
}

/// Open the "Close Steam and save launch options" confirmation modal directly
/// (primarily for behavioral UI tests).
pub fn open_close_steam_confirm_dialog(
    steam: Arc<dyn SteamPort>,
    app_id: String,
    title: SharedString,
    line: Option<String>,
    can_close_steam: bool,
    window: &mut Window,
    cx: &mut App,
) {
    open_close_steam_confirm(
        SteamSaveReq {
            steam,
            app_id,
            title,
            line,
            can_close_steam,
            on_saved: None,
        },
        window,
        cx,
    );
}

fn open_close_steam_confirm(req: SteamSaveReq, window: &mut Window, cx: &mut App) {
    let spec = ModalShellSpec {
        icon: Some((IconName::TriangleAlert, PillTone::Warning)),
        ..ModalShellSpec::new(t("settings.steam_launch.close.title_short"), 32.0)
    };
    let body_req = req.clone();
    let body = Rc::new(move |_: &mut Window, cx: &mut App| {
        let (c, mono) = (UiColors::of(cx), cx.theme().mono_font_family.clone());
        let desc = match (body_req.can_close_steam, body_req.line.is_none()) {
            (true, true) => t("settings.steam_launch.close.body_clear"),
            (true, false) => t("settings.steam_launch.close.body_short"),
            (false, _) => t("settings.steam_launch.session"),
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(div().text_sm().text_color(c.muted).child(desc))
            .when_some(body_req.line.as_ref(), |col, cmd| {
                col.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .child(
                            surface_inset(cx)
                                .w_full()
                                .p_3()
                                .rounded_lg()
                                .border_1()
                                .border_color(c.hairline)
                                .font_family(mono)
                                .text_xs()
                                .text_color(c.fg)
                                .child(SharedString::from(cmd.clone())),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c.muted)
                                .child(t("settings.steam_launch.close.manual_hint")),
                        ),
                )
            })
            .into_any_element()
    });
    let footer = Rc::new(move |_: &mut Window, cx: &mut App| {
        let mut actions: Vec<AnyElement> = vec![close_modal_button(
            "steam-close-cancel",
            t("settings.common.cancel"),
        )];
        if let Some(cmd) = req.line.clone() {
            actions.push(
                CapsuleBtn::outline("steam-close-copy-manual", t("settings.common.copy"))
                    .md()
                    .btn_icon(IconName::Copy)
                    .on_press(move |_, w, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                        w.push_notification(
                            Notification::success(t("settings.hud.steam.copied")),
                            cx,
                        );
                        w.close_dialog(cx);
                    })
                    .into_any_element(),
            );
        }
        if req.can_close_steam {
            let label = if req.line.is_none() {
                t("settings.steam_launch.close.confirm_clear")
            } else {
                t("settings.steam_launch.close.confirm_short")
            };
            let save_req = req.clone();
            actions.push(
                CapsuleBtn::danger("steam-close-and-save", label)
                    .md()
                    .btn_icon(IconName::Check)
                    .on_press(move |_, w, cx| {
                        w.close_dialog(cx);
                        let save_req = save_req.clone();
                        w.defer(cx, move |w, cx| run_steam_save(save_req, true, w, cx));
                    })
                    .into_any_element(),
            );
        }
        modal_footer(None, actions, cx)
    });
    open_modal_shell(spec, body, Some(footer), window, cx);
}

fn run_steam_save(req: SteamSaveReq, close_steam: bool, window: &mut Window, cx: &mut App) {
    let (steam_bg, app_bg, line_bg) = (req.steam.clone(), req.app_id.clone(), req.line.clone());
    let task = crate::run(cx, async move {
        if close_steam {
            steam_bg.close_steam().await?;
        }
        steam_bg.set_launch_options(&app_bg, line_bg).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            if let Err(err) = cx.update(|w, cx| match res {
                Ok(()) => {
                    if let Some(cb) = &req.on_saved {
                        cb(req.line.clone(), w, cx);
                    }
                    let msg = if req.line.is_some() {
                        t_args("settings.steam_launch.saved", &[("title", &req.title)])
                    } else {
                        t_args("settings.steam_launch.cleared", &[("title", &req.title)])
                    };
                    w.push_notification(Notification::success(msg), cx);
                }
                Err(e) if e.downcast_ref::<SteamRunning>().is_some() && !close_steam => {
                    open_close_steam_confirm(req, w, cx);
                }
                Err(e) => w.push_notification(
                    Notification::error(format!("{e:#}"))
                        .title(t("settings.steam_launch.save_failed")),
                    cx,
                ),
            }) {
                tracing::debug!("steam save result notification skipped: {err:#}");
            }
        })
        .detach();
}

pub fn feature_badge_label(feat: &SteamLaunchFeature) -> SharedString {
    match feat {
        SteamLaunchFeature::Controller(name) => {
            t_args("settings.steam_bar.badge_controller", &[("name", name)])
        }
        SteamLaunchFeature::Gamescope => t("settings.steam_bar.badge_gamescope"),
        SteamLaunchFeature::GameMode => t("settings.steam_bar.badge_gamemode"),
        SteamLaunchFeature::FpsCap(fps) => t_args(
            "settings.steam_bar.badge_fps_cap",
            &[("fps", &fps.to_string())],
        ),
        SteamLaunchFeature::Vsync => t("settings.steam_bar.badge_vsync"),
        SteamLaunchFeature::Hud(name) | SteamLaunchFeature::FrameGen(name) => {
            format!("+ {name}").into()
        }
        SteamLaunchFeature::VkBasalt => SharedString::new_static("+ vkBasalt"),
        SteamLaunchFeature::OptiScaler => t("settings.steam_bar.badge_optiscaler"),
        SteamLaunchFeature::ReShade => t("settings.steam_bar.badge_reshade"),
        SteamLaunchFeature::ModDlls => t("settings.steam_bar.badge_mods"),
        SteamLaunchFeature::ProtonDisplay => t("settings.steam_bar.badge_proton_display"),
        SteamLaunchFeature::ProtonUpscalers => t("settings.steam_bar.badge_proton_upscalers"),
        SteamLaunchFeature::GpuOffload => t("settings.steam_bar.badge_gpu"),
        SteamLaunchFeature::ModArgs => t("settings.steam_bar.badge_args"),
    }
}
