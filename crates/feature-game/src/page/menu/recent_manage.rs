//! Manage submenu and visual identity header for the sidebar Recent context
//! menu (split from `recent.rs` to stay below the per-module size ceiling).

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ObjectFit, ParentElement as _, SharedString, Styled as _,
    StyledImage as _, Window, div, rems,
};
use irori_core::settings::CoverShape;
use irori_core::{ClientAction, GameId, GameInfo, InstallPlatform, Runner};
use irori_services::LaunchParams;
use irori_ui::art::LruImageCache;
use irori_ui::backend;
use irori_ui::components::{ArtImage, GameCover, art_image};
use irori_ui::i18n::{t, t_args};

use super::helpers::{group, submenu};
use super::recent::ManageFlags;
use super::{PLAY_VARIANTS, launch};
use crate::ops;

fn can_prepare_prefix(game: &GameInfo, flags: ManageFlags) -> bool {
    game.is_installed
        && !flags.viewer
        && game.browser_url.is_none()
        && flags.idle
        && game.runner().manages_installs()
        && game.runner() != Runner::Emulation
        && game
            .installed_platform()
            .is_none_or(|p| p == InstallPlatform::Windows)
}

pub(super) fn build_manage_submenu(
    mut sub: PopupMenu,
    id: &GameId,
    game: &Arc<GameInfo>,
    flags: ManageFlags,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let item = |key: &str, icon: IconName| PopupMenuItem::new(t(key)).icon(icon);

    // Group 1: Diagnostics/Logs, Folders, Verify, Check & prepare prefix.
    let mut has_files_group = false;
    if game.is_installed {
        has_files_group = true;
        if id.runner.manages_installs() {
            let i = id.clone();
            sub = sub.item(
                item("game.menu.diagnostics", IconName::Stethoscope)
                    .on_click(move |_, window, cx| crate::open_diagnostics(i.clone(), window, cx)),
            );
        }
        let i = id.clone();
        sub = sub.item(
            item("game.menu.open_install_folder", IconName::FolderOpen)
                .disabled(game.install_path().is_none())
                .on_click(move |_, window, cx| ops::open_install_folder(&i, window, cx)),
        );
        let i = id.clone();
        sub = sub.item(
            item("game.menu.captures_folder", IconName::Camera)
                .on_click(move |_, window, cx| ops::open_captures_folder(&i, window, cx)),
        );
        if !flags.viewer {
            let store_managed = !flags.sideload
                && id.runner != Runner::Emulation
                && game.third_party_managed_app.is_none()
                && flags.manages_installs;
            if store_managed {
                let i = id.clone();
                sub = sub.item(
                    item("game.menu.verify", IconName::ShieldCheck)
                        .disabled(!flags.idle)
                        .on_click(move |_, window, cx| ops::verify(&i, window, cx).detach()),
                );
            } else if flags.client {
                let i = id.clone();
                sub = sub.item(
                    PopupMenuItem::new(t_args(
                        "game.menu.verify_in_client",
                        &[("store", id.runner.store_name())],
                    ))
                    .icon(IconName::ShieldCheck)
                    .disabled(!flags.idle)
                    .on_click(move |_, window, cx| {
                        ops::client_action(&i, ClientAction::Verify, window, cx)
                    }),
                );
            }
        }
        if can_prepare_prefix(game, flags) {
            let i = id.clone();
            let info = cx.theme().info;
            sub = sub.item(
                PopupMenuItem::element(move |_, cx| {
                    h_flex()
                        .h(rems(1.85))
                        .items_center()
                        .font_medium()
                        .text_color(cx.theme().info)
                        .child(t("game.menu.prepare_prefix"))
                })
                .icon(Icon::new(IconName::Wrench).text_color(info))
                .on_click(move |_, window, cx| {
                    irori_ui::hooks::prepare_game(i.clone(), window, cx)
                }),
            );
        }
    }

    // Group 2: Mods, Shortcuts & Steam >, Saves >, Launch options >.
    let show_mod_store = game.browser_url.is_none() && game.system.is_none();
    let has_mid_group = show_mod_store || (!flags.viewer && game.is_installed);
    if has_mid_group {
        if has_files_group {
            sub = sub.separator();
        }
        if show_mod_store {
            let i = id.clone();
            sub = sub.item(item("game.menu.mods_store", IconName::Puzzle).on_click(
                move |_, window, cx| irori_ui::hooks::open_mod_store(i.clone(), window, cx),
            ));
        }
        if !flags.viewer && game.is_installed {
            let mut shortcuts = vec![
                {
                    let i = id.clone();
                    item("game.menu.add_shortcuts", IconName::Link).on_click(
                        move |_, window, cx| ops::add_shortcuts(&i, false, window, cx).detach(),
                    )
                },
                {
                    let i = id.clone();
                    item("game.menu.remove_shortcuts", IconName::Link2Off).on_click(
                        move |_, window, cx| ops::remove_shortcuts(&i, window, cx).detach(),
                    )
                },
            ];
            if id.runner != Runner::Steam {
                let i = id.clone();
                shortcuts.push(item("game.menu.add_to_steam", IconName::Gamepad2).on_click(
                    move |_, window, cx| ops::add_shortcuts(&i, true, window, cx).detach(),
                ));
                let i = id.clone();
                shortcuts.push(
                    item("game.menu.remove_from_steam", IconName::CircleMinus).on_click(
                        move |_, window, cx| ops::remove_from_steam(&i, window, cx).detach(),
                    ),
                );
            }
            sub = group(
                sub,
                IconName::FolderSymlink,
                t("game.menu.shortcuts"),
                shortcuts,
                window,
                cx,
            );

            let offers_sync = crate::sync_saves::offers_sync(game, cx);
            let offers_backups = irori_ui::save_backups::offers_backups(game);
            if offers_sync || offers_backups {
                let saves_id = id.clone();
                let saves_game = game.clone();
                sub = submenu(
                    sub,
                    IconName::DatabaseBackup,
                    t("game.menu.group_saves"),
                    window,
                    cx,
                    move |ssub, _, cx| {
                        let sync_cb = offers_sync.then(
                            || -> irori_ui::save_backups_menu::SyncSavesCallback {
                                let i = saves_id.clone();
                                Box::new(move |window, cx| {
                                    crate::sync_saves::sync_saves_now(&i, window, cx)
                                })
                            },
                        );
                        irori_ui::save_backups_menu::populate_saves_submenu(
                            ssub,
                            &saves_id,
                            &saves_game,
                            true,
                            sync_cb,
                            cx,
                        )
                    },
                );
            }

            let mut launch_items: Vec<PopupMenuItem> = Vec::new();
            if id.runner.manages_installs() {
                for &(label, icon, params) in &PLAY_VARIANTS {
                    let i = id.clone();
                    launch_items.push(item(label, icon).disabled(!flags.playable).on_click(
                        move |_, window, cx| {
                            launch(None, &i, params(LaunchParams::default()), window, cx)
                        },
                    ));
                }
            }
            if irori_runtime::sandbox::applies_to(id.runner) && game.browser_url.is_none() {
                let (i, cfg) = (id.clone(), backend(cx).sandbox_of(id));
                launch_items.push(
                    item("game.menu.play_sandboxed", IconName::ShieldCheck)
                        .disabled(!flags.playable)
                        .on_click(move |_, window, cx| {
                            let p = super::super::sandbox::run_sandboxed_params(cfg, None);
                            launch(None, &i, p, window, cx)
                        }),
                );
            }
            let user_actions = !irori_ui::user_actions::list(id, cx).is_empty();
            if !launch_items.is_empty() || user_actions {
                let action_id = id.clone();
                sub = submenu(
                    sub,
                    IconName::SquareTerminal,
                    t("game.menu.launch_group"),
                    window,
                    cx,
                    move |mut lsub, _, cx| {
                        for li in launch_items {
                            lsub = lsub.item(li);
                        }
                        if user_actions {
                            lsub = irori_ui::user_actions::menu_items(lsub, &action_id, false, cx);
                        }
                        lsub
                    },
                );
            }
        }
    }

    // Group 3: Edit playtime, Links, Link to Steam, Copies, Hide.
    if has_files_group || has_mid_group {
        sub = sub.separator();
    }
    {
        let i = id.clone();
        sub = sub.item(item("game.menu.edit_playtime", IconName::Timer).on_click(
            move |_, window, cx| crate::playtime_edit::open_playtime_dialog(i.clone(), window, cx),
        ));
    }
    {
        let i = id.clone();
        sub =
            sub.item(item("game.menu.links", IconName::ExternalLink).on_click(
                move |_, window, cx| crate::links::open_links_dialog(i.clone(), window, cx),
            ));
    }
    if !matches!(id.runner, Runner::Steam | Runner::Emulation) {
        let i = id.clone();
        sub = sub.item(item("game.menu.steam_link", IconName::Link).on_click(
            move |_, window, cx| crate::steam_match::open_steam_link_dialog(i.clone(), window, cx),
        ));
    }
    if id.runner == Runner::Emulation {
        let i = id.clone();
        sub = sub.item(item("game.menu.ra_link", IconName::Trophy).on_click(
            move |_, window, cx| crate::ra_link::open_ra_link_dialog(i.clone(), window, cx),
        ));
    }
    if irori_ui::copies::of(id, cx).len() > 1 {
        let copy_id = id.clone();
        sub = submenu(
            sub,
            IconName::Layers,
            t("game.menu.copies"),
            window,
            cx,
            move |csub, _, cx| irori_ui::copies::menu_items(csub, &copy_id, cx),
        );
    }
    let i = id.clone();
    sub.item(
        item(
            if flags.hidden {
                "game.menu.show_in_library"
            } else {
                "game.menu.hide_from_library"
            },
            if flags.hidden {
                IconName::Eye
            } else {
                IconName::EyeOff
            },
        )
        .on_click(move |_, _, cx| ops::set_hidden(&i, !flags.hidden, cx)),
    )
}

pub(super) fn identity_header(
    game: Arc<GameInfo>,
    favourite: bool,
    playing: bool,
    playtime_minutes: u64,
    images: Entity<LruImageCache>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        render_identity(&game, favourite, playing, playtime_minutes, &images, cx)
    })
    .disabled(true)
}

fn render_identity(
    game: &Arc<GameInfo>,
    favourite: bool,
    playing: bool,
    playtime_minutes: u64,
    images: &Entity<LruImageCache>,
    cx: &mut App,
) -> AnyElement {
    let (fg, muted, muted_bg, mono, icon_radius, warning, dot_color) = {
        let theme = cx.theme();
        let dot_color = if playing || game.is_installed {
            theme.success
        } else {
            theme.muted_foreground.opacity(0.45)
        };
        (
            theme.foreground,
            theme.muted_foreground,
            theme.muted,
            theme.mono_font_family.clone(),
            theme.radius * 0.55,
            theme.warning,
            dot_color,
        )
    };
    let hairline = irori_ui::surface::hairline_color(cx);
    let thumb_rem = 2.15;
    let icon_img =
        game.art_icon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(|url| match art_image(url, 96, true, cx) {
                ArtImage::Ready(img) => Some(img),
                _ => None,
            });
    let thumb: AnyElement = match icon_img {
        Some(img) => div()
            .size(rems(thumb_rem))
            .flex_shrink_0()
            .rounded(icon_radius)
            .overflow_hidden()
            .border_1()
            .border_color(hairline)
            .bg(muted_bg)
            .child(
                img.image_cache(images)
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
        None => div()
            .image_cache(images.clone())
            .rounded(icon_radius)
            .border_1()
            .border_color(hairline)
            .child(
                GameCover::new(game.clone())
                    .shape(CoverShape::Square)
                    .width(rems(thumb_rem))
                    .radius(icon_radius),
            )
            .into_any_element(),
    };

    let store_text = game
        .system
        .as_deref()
        .and_then(irori_engines::systems::get)
        .map_or_else(
            || game.runner().short_name().to_string(),
            |s| s.name.clone(),
        );
    let mut parts = vec![store_text];
    if playing {
        parts.push(t("game.action.play").to_string());
    }
    if playtime_minutes > 0 {
        let hrs = playtime_minutes as f64 / 60.0;
        let pt = if hrs >= 10.0 {
            format!("{:.0}h", hrs)
        } else if playtime_minutes >= 60 {
            format!("{:.1}h", hrs)
        } else {
            format!("{playtime_minutes}m")
        };
        parts.push(pt);
    }
    let meta: SharedString = parts.join(" · ").into();

    h_flex()
        .w_full()
        .items_center()
        .gap_2p5()
        .py_1()
        .child(thumb)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_semibold()
                                .text_color(fg)
                                .child(game.title.clone()),
                        )
                        .when(favourite, |r| {
                            r.child(Icon::new(IconName::StarFill).xsmall().text_color(warning))
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().size_1p5().rounded_full().bg(dot_color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(mono)
                                .text_xs()
                                .text_color(muted)
                                .child(meta),
                        ),
                ),
        )
        .into_any_element()
}
