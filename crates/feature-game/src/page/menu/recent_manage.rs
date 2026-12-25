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
use irori_core::{GameId, GameInfo};
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtImage, GameCover, art_image};
use irori_ui::i18n::t;
use irori_ui::theme::UiColors;

use super::helpers::{self, IdItems, MenuFlags, submenu};
use super::id_item;
use crate::ops;
use crate::page::ui::{trunc_sm, trunc_xs};

pub(super) fn build_manage_submenu(
    mut sub: PopupMenu,
    id: &Arc<GameId>,
    game: &Arc<GameInfo>,
    flags: MenuFlags,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    // Group 1: Diagnostics/Logs, Folders, Verify, Check & prepare prefix.
    let has_files_group = game.is_installed;
    if game.is_installed {
        let mut g1 = IdItems::new(id, false);
        g1.push_owned(
            id.runner.manages_installs(),
            "game.menu.diagnostics",
            IconName::Stethoscope,
            crate::open_diagnostics,
        );
        g1.push(id_item(
            id,
            t("game.menu.open_install_folder"),
            IconName::FolderOpen,
            game.install_path().is_none(),
            ops::open_install_folder,
        ));
        g1.push_ref(
            true,
            "game.menu.captures_folder",
            IconName::Camera,
            ops::open_captures_folder,
        );
        sub = g1.into_vec().into_iter().fold(sub, |m, i| m.item(i));
        if !flags.viewer {
            if helpers::store_managed_install(
                flags.sideload,
                id.runner.clone(),
                game,
                flags.manages_installs,
            ) {
                sub = sub.item(id_item(
                    id,
                    t("game.menu.verify"),
                    IconName::ShieldCheck,
                    !flags.idle,
                    |id, w, cx| ops::verify(id, w, cx).detach(),
                ));
            } else if flags.client {
                sub = sub.item(helpers::verify_client_item(id, !flags.idle));
            }
        }
        if !flags.viewer
            && flags.idle
            && helpers::can_prepare_prefix(id, game, irori_core::HostPlatform::current())
        {
            let (i, info) = (Arc::clone(id), cx.theme().info);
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
                    irori_ui::hooks::prepare_game((*i).clone(), window, cx)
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
            sub = sub.item(super::id_item_owned(
                id,
                t("game.menu.mods_store"),
                IconName::Puzzle,
                false,
                irori_ui::hooks::open_mod_store,
            ));
        }
        if !flags.viewer && game.is_installed {
            sub = helpers::append_shortcuts_submenu(sub, id, None, window, cx);
            sub = helpers::append_saves_submenu(sub, id, game, true, window, cx);
            let mut launch_items = helpers::play_variant_items(id, None, None, flags.playable);
            if let Some(sb) =
                helpers::sandbox_launch_item(id, game, None, None, None, flags.playable, cx)
            {
                launch_items.push(sb);
            }
            let user_actions = !irori_ui::user_actions::list(id, cx).is_empty();
            if !launch_items.is_empty() || user_actions {
                let action_id = Arc::clone(id);
                sub = submenu(
                    sub,
                    IconName::SquareTerminal,
                    t("game.menu.launch_group"),
                    window,
                    cx,
                    move |lsub, _, cx| {
                        let lsub = launch_items.into_iter().fold(lsub, |m, li| m.item(li));
                        if user_actions {
                            irori_ui::user_actions::menu_items(lsub, &action_id, false, cx)
                        } else {
                            lsub
                        }
                    },
                );
            }
        }
    }

    // Group 3: Edit playtime, Links, Link to Steam, Copies, Hide.
    if has_files_group || has_mid_group {
        sub = sub.separator();
    }
    let mut edit_items = Vec::new();
    helpers::push_common_edit_items(&mut edit_items, id, true);
    sub = edit_items.into_iter().fold(sub, |m, i| m.item(i));
    sub = helpers::append_copies_submenu(sub, id, None, window, cx);
    sub.item(helpers::hide_toggle_item(id, flags.hidden))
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
    let c = UiColors::of(cx);
    let (mono, icon_radius) = {
        let theme = cx.theme();
        (theme.mono_font_family.clone(), theme.radius * 0.55)
    };
    let dot_color = if playing || game.is_installed {
        c.success
    } else {
        c.muted.opacity(0.45)
    };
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
            .border_color(c.hairline)
            .bg(c.muted_bg)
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
            .border_color(c.hairline)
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
            format!("{hrs:.0}h")
        } else if playtime_minutes >= 60 {
            format!("{hrs:.1}h")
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
                        .child(trunc_sm(game.title.clone(), c.fg).flex_1().font_semibold())
                        .when(favourite, |r| {
                            r.child(Icon::new(IconName::StarFill).xsmall().text_color(c.warning))
                        }),
                )
                .child(
                    h_flex()
                        .items_center()
                        .gap_1p5()
                        .child(div().size_1p5().rounded_full().bg(dot_color))
                        .child(trunc_xs(meta, c.muted).flex_1().font_family(mono)),
                ),
        )
        .into_any_element()
}
