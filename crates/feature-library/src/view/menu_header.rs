//! Visual header and styled row helpers for the per-game context menu.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Entity, IntoElement, ObjectFit, ParentElement as _, SharedString, Styled as _,
    StyledImage as _, div, px, rems,
};
use irori_core::settings::CoverShape;
use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
use irori_services::PlayStatus;
use irori_ui::art::LruImageCache;
use irori_ui::components::{ArtImage, GameCover, art_image};
use irori_ui::i18n::t;

use crate::commands::GameState;

/// Non-clickable visual identity header at the top of a game's context menu:
/// square icon/cover thumbnail, truncated title (with favourite star), and a
/// compact mono metadata line (store/system, install/playing state, playtime).
pub(super) fn game_menu_header(
    game: Arc<GameInfo>,
    state: GameState,
    playtime_minutes: u64,
    images: Entity<LruImageCache>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        render_header_inner(&game, &state, playtime_minutes, &images, cx)
    })
    .disabled(true)
}

fn render_header_inner(
    game: &Arc<GameInfo>,
    state: &GameState,
    playtime_minutes: u64,
    images: &Entity<LruImageCache>,
    cx: &mut App,
) -> AnyElement {
    let (fg, muted, muted_bg, mono, icon_radius, warning, dot_color) = {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let dot_color = if state.is_playing() || state.installed {
            theme.success
        } else if state.unavailable || (state.has_update && !state.sideload) {
            theme.warning
        } else {
            muted.opacity(0.45)
        };
        (
            theme.foreground,
            muted,
            theme.muted,
            theme.mono_font_family.clone(),
            theme.radius * 0.55,
            theme.warning,
            dot_color,
        )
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
    // Popup menus paint inside GPUI `deferred()`, where `window.image_cache_stack`
    // is empty, so attach the bounded cache directly inside the deferred subtree.
    let hairline = irori_ui::surface::hairline_color(cx);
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
    let mut meta_parts = vec![store_text];
    if state.is_playing() {
        meta_parts.push(t("library.status.playing").to_string());
    } else if state.unavailable {
        meta_parts.push(t("library.caption.files_missing").to_string());
    } else if !state.installed {
        meta_parts.push(t("library.caption.not_installed").to_string());
    }
    if let Some(pt) = crate::format::playtime(playtime_minutes) {
        meta_parts.push(pt);
    }

    h_flex()
        .flex_1()
        .min_w_0()
        .max_w(rems(18.5))
        .py_1()
        .gap_2()
        .items_center()
        .child(thumb)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .font_semibold()
                                .text_color(fg)
                                .truncate()
                                .child(game.title.clone()),
                        )
                        .when(state.favourite, |el| {
                            el.child(
                                Icon::new(IconName::StarFill)
                                    .xsmall()
                                    .flex_shrink_0()
                                    .text_color(warning),
                            )
                        }),
                )
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(div().flex_none().size(px(6.)).rounded_full().bg(dot_color))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .font_family(mono)
                                .text_color(muted)
                                .truncate()
                                .child(SharedString::from(meta_parts.join(" · "))),
                        ),
                ),
        )
        .into_any_element()
}

/// Whether `game` supports running first-launch / prefix setup from `Manage >`.
pub(super) fn can_prepare_prefix(game: &GameInfo, state: &GameState) -> bool {
    state.installed
        && !state.viewer_mode
        && !state.browser
        && !state.is_busy()
        && game.runner().manages_installs()
        && game.runner() != Runner::Emulation
        && game
            .installed_platform()
            .is_none_or(|p| p == InstallPlatform::Windows)
}

/// Menu row triggering `irori_ui::hooks::prepare_game` for Wine/Proton prefixes.
pub(super) fn prepare_prefix_item(id: GameId, cx: &App) -> PopupMenuItem {
    let info = cx.theme().info;
    PopupMenuItem::element(move |_, cx| {
        h_flex()
            .h(rems(1.85))
            .items_center()
            .font_medium()
            .text_color(cx.theme().info)
            .child(t("library.menu.prepare_prefix"))
    })
    .icon(Icon::new(IconName::Wrench).text_color(info))
    .on_click(move |_, window, cx| {
        irori_ui::hooks::prepare_game(id.clone(), window, cx);
    })
}

/// Menu row opening the PC Mod Store pre-focused on `id`.
pub(super) fn mods_item(id: GameId) -> PopupMenuItem {
    PopupMenuItem::element(move |_, _| {
        h_flex()
            .h(rems(1.85))
            .items_center()
            .child(t("library.menu.mods"))
    })
    .icon(Icon::new(IconName::Puzzle))
    .on_click(move |_, window, cx| {
        irori_ui::hooks::open_mod_store(id.clone(), window, cx);
    })
}

/// Semantic icon for the `Play status >` submenu, tinted with the active status color.
pub(super) fn play_status_submenu_icon(status: Option<PlayStatus>, cx: &App) -> Icon {
    match status {
        Some(st) => {
            let color = irori_ui::play_status::color(st, cx);
            Icon::new(irori_ui::play_status::icon(st)).text_color(color)
        }
        None => Icon::new(IconName::Flag),
    }
}
