//! Unified Steam Launch Options composer helper and reusable UI bar shared
//! across Global Settings, FPS Overlay, Controller Remaps, Frame Interpolation,
//! and Post-Processing so every `Copy for Steam` button produces the exact same
//! combined command reflecting every active feature.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
};
use irori_core::{GameId, Runner};
use irori_services::steam_launch_compose::{
    SteamLaunchComposition, SteamLaunchFeature, SteamLaunchScope,
};
use irori_ui::components::StoreLogo;
use irori_ui::i18n::{t, t_args};
use irori_ui::{backend, models};

use crate::hud::steam_guide::open_steam_launch_guide_dialog;
use crate::widgets::{CAPSULE_RADIUS, group_panel};

/// Process-cached lookup for `mako-launch` / `mako-run` so render stays
/// non-blocking.
pub(crate) fn cached_mako_bin() -> Option<&'static str> {
    irori_services::steam_launch_compose::cached_mako_bin()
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
/// `.txt`, `vkBasalt.conf`) are written on disk off the UI thread when the user
/// copies or saves Steam Launch Options.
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
}

/// Save `line` directly into Steam's `localconfig.vdf` for a Steam game, asking
/// to close Steam first if Steam is currently running.
pub(crate) fn save_to_steam(id: GameId, line: String, window: &mut Window, cx: &mut App) {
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
                    if !state.can_close_steam {
                        window.push_notification(
                            Notification::error(t("settings.steam_launch.session"))
                                .title(t("settings.steam_launch.save_failed")),
                            cx,
                        );
                        return;
                    }
                    let steam = steam.clone();
                    let app_id = app_id.clone();
                    let line = line.clone();
                    let title_dialog = title.clone();
                    window.open_alert_dialog(cx, move |alert, _, _| {
                        let steam = steam.clone();
                        let app_id = app_id.clone();
                        let line = line.clone();
                        let title_save = title_dialog.clone();
                        alert
                            .title(t_args(
                                "settings.steam_launch.close.title",
                                &[("title", &title_dialog)],
                            ))
                            .description(t("settings.steam_launch.close.description"))
                            .show_cancel(true)
                            .cancel_text(t("settings.common.cancel"))
                            .ok_text(t("settings.steam_launch.close.confirm"))
                            .ok_variant(ButtonVariant::Danger)
                            .on_ok(move |_, window, cx| {
                                run_steam_save(
                                    steam.clone(),
                                    app_id.clone(),
                                    title_save.clone(),
                                    line.clone(),
                                    true,
                                    window,
                                    cx,
                                );
                                true
                            })
                    });
                } else {
                    run_steam_save(steam, app_id, title, line, false, window, cx);
                }
            });
        })
        .detach();
}

fn run_steam_save(
    steam: std::sync::Arc<irori_steam::SteamStore>,
    app_id: String,
    title: SharedString,
    line: String,
    close_steam: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let task = irori_ui::run(cx, async move {
        if close_steam {
            steam.close_steam().await?;
        }
        steam.set_launch_options(&app_id, Some(line)).await
    });
    window
        .spawn(cx, async move |cx| {
            let res = task.await;
            let _ = cx.update(|window, cx| match res {
                Ok(()) => window.push_notification(
                    Notification::success(t_args(
                        "settings.steam_launch.saved",
                        &[("title", &title)],
                    )),
                    cx,
                ),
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
        SteamLaunchFeature::Controller(name) => format!("+ Controller: {name}").into(),
        SteamLaunchFeature::Hud(name) => format!("+ {name}").into(),
        SteamLaunchFeature::FrameGen(name) => format!("+ {name}").into(),
        SteamLaunchFeature::VkBasalt => SharedString::new_static("+ vkBasalt"),
        SteamLaunchFeature::ModArgs => t("settings.steam_bar.badge_args"),
    }
}

/// Reusable unified Steam Launch Options bar showing active feature pills, the
/// exact combined command, **Copy for Steam**, optional 1-click **Save in Steam**
/// (on per-game Steam views), and **How to paste**.
pub(crate) fn render_steam_launch_bar(
    id_prefix: &'static str,
    scope: SteamLaunchScope,
    extra_mod_args: &[String],
    cx: &App,
) -> Option<AnyElement> {
    let comp = compose_for_ui(&scope, extra_mod_args, cx);
    let command = comp.command.clone()?;
    let command_ss: SharedString = command.clone().into();
    let (radius, muted_bg, border, muted_fg, mono_font) = {
        let th = cx.theme();
        (
            th.radius,
            th.muted,
            th.border,
            th.muted_foreground,
            th.mono_font_family.clone(),
        )
    };

    let steam_game_id = match &scope {
        SteamLaunchScope::PerGame(id)
            if id.runner == Runner::Steam && crate::stores::steam(cx).is_some() =>
        {
            Some(id.clone())
        }
        _ => None,
    };

    let comp_copy = comp.clone();
    let scope_copy = scope.clone();
    let cmd_copy = command.clone();
    let copy_btn = Button::new(ElementId::Name(format!("{id_prefix}-copy").into()))
        .primary()
        .small()
        .rounded(CAPSULE_RADIUS)
        .icon(IconName::Copy)
        .label(t("settings.hud.steam.copy"))
        .on_click(move |_, window, cx| {
            flush_sidecars(&comp_copy, &scope_copy, cx);
            cx.write_to_clipboard(ClipboardItem::new_string(cmd_copy.clone()));
            window.push_notification(Notification::success(t("settings.hud.steam.copied")), cx);
        });

    let save_btn = steam_game_id.map(|gid| {
        let comp_save = comp.clone();
        let scope_save = scope.clone();
        let cmd_save = command.clone();
        Button::new(ElementId::Name(format!("{id_prefix}-save").into()))
            .outline()
            .small()
            .rounded(CAPSULE_RADIUS)
            .icon(IconName::Check)
            .label(t("settings.steam_launch.save"))
            .on_click(move |_, window, cx| {
                flush_sidecars(&comp_save, &scope_save, cx);
                save_to_steam(gid.clone(), cmd_save.clone(), window, cx);
            })
    });

    let guide_cmd = command_ss.clone();
    let guide_scope = scope.clone();
    let guide_btn = Button::new(ElementId::Name(format!("{id_prefix}-how-to").into()))
        .outline()
        .small()
        .rounded(CAPSULE_RADIUS)
        .icon(IconName::CircleQuestionMark)
        .label(t("settings.hud.steam.how_to_paste"))
        .on_click(move |_, window, cx| {
            let game_title = match &guide_scope {
                SteamLaunchScope::PerGame(id) => backend(cx)
                    .game(id)
                    .map(|g| SharedString::from(g.title.clone())),
                SteamLaunchScope::Global => None,
            };
            open_steam_launch_guide_dialog(
                None,
                guide_cmd.clone(),
                game_title,
                t("settings.hud.steam.copy"),
                t("settings.hud.steam.copied"),
                window,
                cx,
            );
        });

    let is_global = matches!(scope, SteamLaunchScope::Global);
    let global_tag = is_global.then(|| {
        Tag::secondary()
            .xsmall()
            .outline()
            .child(t("settings.steam_bar.scope_global"))
    });
    let global_note = is_global.then(|| {
        div()
            .text_xs()
            .text_color(muted_fg)
            .child(t("settings.steam_bar.scope_global_note"))
    });
    let badges = comp.features.iter().map(|f| {
        Tag::primary()
            .xsmall()
            .outline()
            .child(feature_badge_label(f))
    });

    Some(
        group_panel(cx)
            .min_w_0()
            .p_3p5()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(StoreLogo::Steam.icon().small().text_color(muted_fg))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_semibold()
                                            .child(t("settings.field.panel_steam_launch.label")),
                                    )
                                    .children(global_tag)
                                    .children(badges),
                            )
                            .child(
                                h_flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(copy_btn)
                                    .children(save_btn)
                                    .child(guide_btn),
                            ),
                    )
                    .children(global_note)
                    .child(
                        div()
                            .id(ElementId::Name(format!("{id_prefix}-snippet").into()))
                            .w_full()
                            .min_w_0()
                            .px_3()
                            .py_2()
                            .rounded(radius)
                            .bg(muted_bg)
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .truncate()
                            .text_xs()
                            .font_family(mono_font)
                            .tooltip({
                                let full = command_ss.clone();
                                move |window, cx| Tooltip::new(full.clone()).build(window, cx)
                            })
                            .child(command_ss),
                    ),
            )
            .into_any_element(),
    )
}
