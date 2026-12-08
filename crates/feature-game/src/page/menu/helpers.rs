use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{Context, Window};
use irori_core::{GameId, InstallPlatform, Runner};
use irori_ui::i18n::t;
use irori_ui::models::models;

use crate::ops;

/// "Your rating" with the star counts and "Clear rating", for the page's own
/// menus (the rating's stars sit on the page too).
pub(crate) fn rating_submenu(
    menu: PopupMenu,
    id: &GameId,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let current = models(cx).library.read(cx).rating(id);
    let id = id.clone();
    menu.separator().submenu_with_icon(
        Some(IconName::Star.into()),
        t("game.rating.label"),
        window,
        cx,
        move |mut menu, _, _| {
            for stars in 1..=irori_services::userdata::MAX_RATING {
                let i = id.clone();
                menu = menu.item(
                    PopupMenuItem::new(super::super::hero::rate_label(stars))
                        .checked(current == Some(stars))
                        .on_click(move |_, _, cx| ops::set_rating(&i, Some(stars), cx)),
                );
            }
            let i = id.clone();
            menu.separator().item(
                PopupMenuItem::new(t("game.rating.clear"))
                    .disabled(current.is_none())
                    .on_click(move |_, _, cx| ops::set_rating(&i, None, cx)),
            )
        },
    )
}

/// Whether the game menu shows Irori's Wine submenu (prefix folder, run exe,
/// winecfg, Winetricks). Only managed stores have Irori-managed Wine prefixes;
/// Steam manages Proton prefixes itself.
pub(crate) fn offers_wine_submenu(
    runner: Runner,
    installed_platform: Option<InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs()
        && host.needs_wine(installed_platform.unwrap_or(InstallPlatform::Windows))
}
