//! Visual header and styled row helpers for the per-game context menu.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, ParentElement as _, Styled as _, rems,
};

use irori_core::{GameId, GameInfo, HostPlatform, InstallPlatform, Runner};
use irori_services::PlayStatus;
use irori_ui::{art::LruImageCache, i18n::t, theme::UiColors};

use crate::commands::GameState;

/// Banner, cover and live status for the game menu.
pub(super) fn game_menu_header(
    game: Arc<GameInfo>,
    state: GameState,
    playtime_minutes: u64,
    width: gpui_kit::Pixels,
    images: Entity<LruImageCache>,
) -> PopupMenuItem {
    PopupMenuItem::element(move |window, cx| {
        render_header_inner(&game, &state, playtime_minutes, &images, width, window, cx)
    })
    .disabled(true)
}

fn render_header_inner(
    game: &Arc<GameInfo>,
    state: &GameState,
    playtime_minutes: u64,
    images: &Entity<LruImageCache>,
    width: gpui_kit::Pixels,
    window: &gpui_kit::Window,
    cx: &mut App,
) -> AnyElement {
    let c = UiColors::of(cx);
    let dot_color = if state.is_playing() || state.installed {
        c.success
    } else if state.unavailable || (state.has_update && !state.sideload) {
        c.warning
    } else {
        c.muted.opacity(0.45)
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

    irori_ui::components::context_game::game_identity(
        game,
        meta_parts.join(" · ").into(),
        dot_color,
        images,
        width,
        window,
        cx,
    )
}

/// Whether `game` supports checking and preparing a Wine/Proton prefix from `Manage >`.
pub(super) fn can_prepare_prefix(game: &GameInfo, state: &GameState) -> bool {
    can_prepare_prefix_on(game, state, HostPlatform::current())
}

pub(super) fn can_prepare_prefix_on(
    game: &GameInfo,
    state: &GameState,
    host: HostPlatform,
) -> bool {
    state.installed
        && !state.viewer_mode
        && !state.browser
        && !state.is_busy()
        && game.runner().manages_installs()
        && game.runner() != Runner::Emulation
        && host.needs_wine(
            game.installed_platform()
                .unwrap_or(InstallPlatform::Windows),
        )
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
            .debug_selector(|| "manage-submenu-mods".into())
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
