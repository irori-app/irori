//! Unified Steam Launch Options composer helper and reusable UI bar shared
//! across Global Settings, FPS Overlay, Controller Remaps, Frame Interpolation,
//! and Post-Processing so every `Copy for Steam` button produces the exact same
//! combined command reflecting every active feature.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClipboardItem, IntoElement as _, ParentElement as _, SharedString, Styled as _, Window,
    div, rems,
};
use irori_core::GameId;
use irori_services::steam_launch_compose::{
    SteamGameLaunchExtras, SteamLaunchComposition, SteamLaunchFeature, SteamLaunchScope,
};
use irori_steam::SteamRunning;
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::surface::{hairline_color, surface_inset};
use irori_ui::{backend, models};

use crate::widgets::CAPSULE_RADIUS;

/// Process-cached lookup for `mako-launch` / `mako-run` so render stays
/// non-blocking.
pub(crate) fn cached_mako_bin() -> Option<&'static str> {
    irori_services::steam_launch_compose::cached_mako_bin()
}

/// Compose the canonical Steam Launch Options for `scope` synchronously using
/// pre-loaded extras and cached host probes (zero blocking I/O on UI thread).
pub(crate) fn compose_for_ui_with_extras(
    scope: &SteamLaunchScope,
    extras: &SteamGameLaunchExtras,
    cx: &App,
) -> SteamLaunchComposition {
    let has_mangohud_bin = irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective()
        .is_some_and(|e| e.mangohud_bin_path.is_some());
    backend(cx).compose_steam_launch_with_extras_sync(
        scope,
        has_mangohud_bin,
        cached_mako_bin(),
        extras,
    )
}

/// Compose the canonical Steam Launch Options for `scope` synchronously using
/// cached host probes (zero blocking I/O on the UI thread).
pub(crate) fn compose_for_ui(
    scope: &SteamLaunchScope,
    extra_mod_args: &[String],
    cx: &App,
) -> SteamLaunchComposition {
    let has_mangohud_bin = irori_runtime::hud::hardware_linux::cached_linux_hud_env_effective()
        .is_some_and(|e| e.mangohud_bin_path.is_some());
    backend(cx).compose_steam_launch_sync(
        scope,
        has_mangohud_bin,
        cached_mako_bin(),
        extra_mod_args,
    )
}

/// Ensure sidecar config files referenced by `comp` (SDL controller profile
/// `.txt`, `vkBasalt.conf`, `MangoHud.conf` + `presets.conf`) are written on
/// disk off the UI thread when the user copies or saves Steam Launch Options.
pub(crate) fn flush_sidecars(comp: &SteamLaunchComposition, scope: &SteamLaunchScope, cx: &App) {
    let b = backend(cx);
    if let Some((profile_id, path)) = comp.controller_file.clone() {
        let ctrl = models(cx).settings.read(cx).app.controller.clone();
        b.spawn_blocking(move || {
            let _ = ctrl.write_profile_file(&profile_id, &path);
        });
    }
    if comp.vkbasalt_file.is_some() {
        let vk_settings = match scope {
            SteamLaunchScope::PerGame(id) => b.settings.game(id).vkbasalt,
            SteamLaunchScope::Global => b.settings.app().game.vkbasalt.clone(),
        };
        let game_id = match scope {
            SteamLaunchScope::PerGame(id) => Some(id.clone()),
            SteamLaunchScope::Global => None,
        };
        let b2 = b.clone();
        b.spawn(async move {
            let _ = b2.sync_vkbasalt_config(game_id.as_ref(), vk_settings).await;
        });
    }
    if let Some(sidecar) = comp.mangohud_sidecar.clone() {
        let app = b.settings.app();
        b.spawn(async move {
            let _ = irori_runtime::hud::write_steam_mangohud_sidecar(
                irori_core::Paths::get(),
                &app,
                &sidecar.conf_name,
                &sidecar.profile,
            )
            .await;
        });
    }
}

pub(crate) type OnSteamSaved = Arc<dyn Fn(Option<String>, &mut Window, &mut App) + Send + Sync>;

/// Save `line` directly into Steam's `localconfig.vdf` for a Steam game, asking
/// to close Steam first if Steam is currently running.
pub(crate) fn save_to_steam(id: GameId, line: String, window: &mut Window, cx: &mut App) {
    save_to_steam_with_callback(id, Some(line), None, window, cx);
}

/// Save or clear (`None`) a Steam game's `LaunchOptions` in `localconfig.vdf`,
/// notifying `on_saved` on success so UI surfaces stay in sync.
pub(crate) fn save_to_steam_with_callback(
    id: GameId,
    line: Option<String>,
    on_saved: Option<OnSteamSaved>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(steam) = crate::stores::steam(cx) else {
        return;
    };
    let title: SharedString = backend(cx)
        .game(&id)
        .map(|g| g.title.clone())
        .unwrap_or_else(|| id.app_name.to_string())
        .into();
    let app_id = id.app_name.to_string();
    let steam_check = steam.clone();
    let app_check = app_id.clone();
    let check_task = irori_ui::run(
        cx,
        async move { steam_check.launch_options(&app_check).await },
    );
    window
        .spawn(cx, async move |cx| {
            let state = match check_task.await {
                Ok(s) => s,
                Err(e) => {
                    let _ = cx.update(|window, cx| {
                        window.push_notification(
                            Notification::error(format!("{e:#}"))
                                .title(t("settings.steam_launch.save_failed")),
                            cx,
                        );
                    });
                    return;
                }
            };
            let _ = cx.update(|window, cx| {
                if state.steam_running {
                    open_close_steam_confirm(
                        steam,
                        app_id,
                        title,
                        line,
                        state.can_close_steam,
                        on_saved,
                        window,
                        cx,
                    );
                } else {
                    run_steam_save(
                        steam,
                        app_id,
                        title,
                        line,
                        false,
                        state.can_close_steam,
                        on_saved,
                        window,
                        cx,
                    );
                }
            });
        })
        .detach();
}

#[allow(clippy::too_many_arguments)]
fn open_close_steam_confirm(
    steam: std::sync::Arc<irori_steam::SteamStore>,
    app_id: String,
    title: SharedString,
    line: Option<String>,
    can_close_steam: bool,
    on_saved: Option<OnSteamSaved>,
    window: &mut Window,
    cx: &mut App,
) {
    let title_dialog = title.clone();
    let width = window.rem_size() * 32.;
    window.open_dialog(cx, move |dialog, _, cx| {
        let (warning, fg, muted_fg, mono_font) = {
            let th = cx.theme();
            (
                th.warning,
                th.foreground,
                th.muted_foreground,
                th.mono_font_family.clone(),
            )
        };
        let border = hairline_color(cx);
        let steam = steam.clone();
        let app_id = app_id.clone();
        let line_for_save = line.clone();
        let line_for_copy = line.clone();
        let title_save = title_dialog.clone();
        let on_saved = on_saved.clone();

        let title_el = h_flex()
            .items_center()
            .gap_2p5()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .size(rems(1.9))
                    .rounded_full()
                    .bg(warning.opacity(0.14))
                    .border_1()
                    .border_color(warning.opacity(0.35))
                    .child(StoreLogo::Steam.icon().small().text_color(warning)),
            )
            .child(t("settings.steam_launch.close.title_short"));

        let is_clear = line.is_none();
        let description: SharedString = if can_close_steam {
            if is_clear {
                t("settings.steam_launch.close.body_clear")
            } else {
                t("settings.steam_launch.close.body_short")
            }
        } else {
            t("settings.steam_launch.session")
        };

        let command_preview = line.as_ref().map(|cmd| {
            let cmd_text: SharedString = cmd.clone().into();
            v_flex()
                .w_full()
                .gap_1p5()
                .child(
                    surface_inset(cx)
                        .w_full()
                        .p_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .font_family(mono_font)
                        .text_xs()
                        .text_color(fg)
                        .child(cmd_text),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(t("settings.steam_launch.close.manual_hint")),
                )
        });

        let copy_btn = line_for_copy.map(|cmd| {
            Button::new("steam-close-copy-manual")
                .outline()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Copy)
                .label(t("settings.common.copy"))
                .on_click(move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()));
                    window.push_notification(
                        Notification::success(t("settings.hud.steam.copied")),
                        cx,
                    );
                    window.close_dialog(cx);
                })
        });

        let close_and_save_btn = can_close_steam.then(|| {
            let confirm_label = if is_clear {
                t("settings.steam_launch.close.confirm_clear")
            } else {
                t("settings.steam_launch.close.confirm_short")
            };
            Button::new("steam-close-and-save")
                .danger()
                .rounded(CAPSULE_RADIUS)
                .icon(IconName::Check)
                .label(confirm_label)
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    run_steam_save(
                        steam.clone(),
                        app_id.clone(),
                        title_save.clone(),
                        line_for_save.clone(),
                        true,
                        true,
                        on_saved.clone(),
                        window,
                        cx,
                    );
                })
        });

        dialog.title(title_el).w(width).child(
            v_flex()
                .w_full()
                .gap_3()
                .child(div().text_sm().text_color(muted_fg).child(description))
                .when_some(command_preview, |col, preview| col.child(preview))
                .child(
                    DialogFooter::new()
                        .child(
                            Button::new("steam-close-cancel")
                                .ghost()
                                .rounded(CAPSULE_RADIUS)
                                .label(t("settings.common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .children(copy_btn)
                        .children(close_and_save_btn),
                )
                .into_any_element(),
        )
    });
}

#[allow(clippy::too_many_arguments)]
fn run_steam_save(
    steam: std::sync::Arc<irori_steam::SteamStore>,
    app_id: String,
    title: SharedString,
    line: Option<String>,
    close_steam: bool,
    can_close_steam: bool,
    on_saved: Option<OnSteamSaved>,
    window: &mut Window,
    cx: &mut App,
) {
    let steam_bg = steam.clone();
    let app_bg = app_id.clone();
    let line_bg = line.clone();
    let task = irori_ui::run(cx, async move {
        if close_steam {
            steam_bg.close_steam().await?;
        }
        steam_bg.set_launch_options(&app_bg, line_bg).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(()) => {
                    if let Some(cb) = &on_saved {
                        cb(line.clone(), window, cx);
                    }
                    let key = if line.is_some() {
                        "settings.steam_launch.saved"
                    } else {
                        "settings.steam_launch.cleared"
                    };
                    window.push_notification(
                        Notification::success(t_args(key, &[("title", &title)])),
                        cx,
                    );
                }
                Err(e) if e.downcast_ref::<SteamRunning>().is_some() && !close_steam => {
                    open_close_steam_confirm(
                        steam,
                        app_id,
                        title,
                        line,
                        can_close_steam,
                        on_saved,
                        window,
                        cx,
                    );
                }
                Err(e) => window.push_notification(
                    Notification::error(format!("{e:#}"))
                        .title(t("settings.steam_launch.save_failed")),
                    cx,
                ),
            });
        })
        .detach();
}

/// Human-readable short pill text for one included feature badge.
pub(crate) fn feature_badge_label(feat: &SteamLaunchFeature) -> SharedString {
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
        SteamLaunchFeature::Hud(name) => format!("+ {name}").into(),
        SteamLaunchFeature::FrameGen(name) => format!("+ {name}").into(),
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
