use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Bounds, Context, Entity, Pixels, SharedString, Window};
use irori_core::{GameId, GameInfo, InstallPlatform, Runner};
use irori_services::LaunchParams;
use irori_ui::i18n::t;

use crate::page::GamePage;

/// Build the `Play with >` submenu for the Game Page's unified `Play ▾` menu:
/// store launch options, emulator picker, user actions, sandbox, and one-off
/// launch variants. Returns `menu` unchanged if the game offers none.
pub(super) fn append_play_with_submenu(
    menu: PopupMenu,
    id: &GameId,
    game: &GameInfo,
    page_entity: &Entity<GamePage>,
    playable: bool,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let options = {
        let p = page_entity.read(cx);
        if p.launch_options.len() > 1 {
            p.launch_options.clone()
        } else {
            Vec::new()
        }
    };
    let current = page_entity.read(cx).selected_option.clone();
    let configured_sandbox = page_entity.read(cx).sandbox;
    let emulated = id.runner == Runner::Emulation;
    let can_sandbox = irori_runtime::sandbox::applies_to(id.runner) && game.browser_url.is_none();
    let variants = if id.runner.manages_installs() {
        &super::PLAY_VARIANTS[..]
    } else {
        &[]
    };
    let has_user_actions = !irori_ui::user_actions::list(id, cx).is_empty();
    let has_any =
        !options.is_empty() || emulated || has_user_actions || can_sandbox || !variants.is_empty();
    if !has_any {
        return menu;
    }

    let sub_id = id.clone();
    let sub_page = page_entity.clone();
    submenu(
        menu,
        IconName::Play,
        t("game.hero.play_with"),
        window,
        cx,
        move |mut sub, _, cx| {
            for option in &options {
                let page = sub_page.clone();
                let chosen = option.clone();
                sub = sub.item(
                    PopupMenuItem::new(option.label())
                        .checked(current.as_ref() == Some(option))
                        .disabled(!playable)
                        .on_click(move |_, window, cx| {
                            let chosen = chosen.clone();
                            page.update(cx, |p, cx| p.play(Some(chosen), window, cx));
                        }),
                );
            }
            if !options.is_empty() {
                sub = sub.separator();
            }
            if emulated {
                let i = sub_id.clone();
                sub = sub
                    .item(
                        PopupMenuItem::new(t("game.play_with.menu"))
                            .icon(IconName::Joystick)
                            .on_click(move |_, window, cx| {
                                crate::open_play_with_dialog(i.clone(), window, cx)
                            }),
                    )
                    .separator();
            }
            sub = irori_ui::user_actions::menu_items(sub, &sub_id, true, cx);
            if can_sandbox || !variants.is_empty() {
                sub = sub.separator();
            }
            if can_sandbox {
                let (page, option) = (sub_page.clone(), current.clone());
                sub = sub.item(
                    PopupMenuItem::new(t("game.menu.play_sandboxed"))
                        .icon(IconName::ShieldCheck)
                        .disabled(!playable)
                        .on_click(move |_, window, cx| {
                            let p = crate::page::sandbox::run_sandboxed_params(
                                configured_sandbox,
                                option.clone(),
                            );
                            page.update(cx, |page, cx| page.play_with(p, window, cx));
                        }),
                );
            }
            for &(label, icon, params) in variants {
                let page = sub_page.clone();
                let option = current.clone();
                sub = sub.item(
                    PopupMenuItem::new(t(label))
                        .icon(icon)
                        .disabled(!playable)
                        .on_click(move |_, window, cx| {
                            let p = params(LaunchParams {
                                option: option.clone(),
                                ..Default::default()
                            });
                            page.update(cx, |page, cx| page.play_with(p, window, cx));
                        }),
                );
            }
            sub
        },
    )
    .separator()
}

/// Attach a submenu built via [`PopupMenu::build`]; `PopupMenu::render` wires
/// its parent chain and deferred paint priority automatically.
pub(super) fn submenu(
    menu: PopupMenu,
    icon: IconName,
    label: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    f: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
) -> PopupMenu {
    let sub = PopupMenu::build(window, cx, f);
    menu.item(PopupMenuItem::submenu(label, sub).icon(icon))
}

/// Attach `items` as a submenu, or inline when there is just one.
pub(super) fn group(
    menu: PopupMenu,
    icon: IconName,
    label: impl Into<SharedString>,
    items: Vec<PopupMenuItem>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    if items.len() < 2 {
        return items.into_iter().fold(menu, |m, i| m.item(i));
    }
    submenu(menu, icon, label, window, cx, move |sub, _, _| {
        items.into_iter().fold(sub, |m, i| m.item(i))
    })
}

/// Whether the game menu offers Irori's Wine entries (prefix folder, run exe,
/// winecfg, Winetricks). Only managed stores have Irori-managed Wine prefixes;
/// Steam manages Proton prefixes itself and emulated ROMs never use Wine.
pub(crate) fn offers_wine_submenu(
    runner: Runner,
    installed_platform: Option<InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs()
        && runner != Runner::Emulation
        && host.needs_wine(installed_platform.unwrap_or(InstallPlatform::Windows))
}

/// Whether the actions menu offers `Sync RomM` for `id`.
pub(crate) fn offers_romm_sync(id: &GameId, viewer: bool, romm_configured: bool) -> bool {
    !viewer && crate::is_romm_game(id) && romm_configured
}

/// Whether the actions menu offers `Remove from library…` for a RomM game.
pub(crate) fn offers_romm_remove(id: &GameId, viewer: bool) -> bool {
    !viewer && crate::is_romm_game(id)
}

/// Trigger an on-demand RomM library sync and report the result with a toast.
pub(super) fn sync_romm(window: &mut Window, cx: &mut App) {
    if irori_ui::models::viewer_mode(cx) {
        return;
    }
    let Some(task) = irori_ui::hooks::sync_romm(cx) else {
        return;
    };
    window
        .spawn(cx, async move |cx| {
            let result = task.await;
            let _ = cx.update(|window, cx| match result {
                Ok(summary) => {
                    let msg = if summary.games == 1 {
                        t("game.romm.sync_done_one")
                    } else {
                        irori_ui::i18n::t_args(
                            "game.romm.sync_done_other",
                            &[("count", &summary.games.to_string())],
                        )
                    };
                    crate::ops::notify_success(window, cx, msg);
                }
                Err(e) => crate::ops::notify_error(window, cx, t("game.romm.sync_failed"), &e),
            });
        })
        .detach();
}

/// Vertical clearance between an anchored menu and the bottom of `visible`:
/// popover trigger gap (`0.25rem`), menu padding/border (`~0.75rem`), and
/// breathing room above the window edge.
const MENU_ANCHOR_CLEARANCE_REM: f32 = 1.75;
/// Total vertical clearance kept around a viewport-clamped menu.
const MENU_VIEWPORT_CLEARANCE_REM: f32 = 2.5;
/// Minimum comfortable height below a trigger before falling back to the full
/// visible viewport (which lets the popover clamp upward cleanly).
const MENU_MIN_COMFORTABLE_REM: f32 = 12.;

/// Maximum scrollable height for a game menu so it never overflows `visible`.
///
/// When opened from a trigger whose bottom edge is known (`anchor_bottom`),
/// sizes to the room below that trigger whenever at least
/// [`MENU_MIN_COMFORTABLE_REM`] fits, keeping the dropdown beneath the button
/// without upward viewport clamping. Falls back to the visible viewport height
/// for context menus or triggers near the bottom edge.
pub(in crate::page) fn menu_max_height(
    visible: Bounds<Pixels>,
    anchor_bottom: Option<Pixels>,
    rem: Pixels,
) -> Pixels {
    let viewport_cap = (visible.size.height - rem * MENU_VIEWPORT_CLEARANCE_REM)
        .max(rem * 8.)
        .min(visible.size.height);
    let min_comfortable = (rem * MENU_MIN_COMFORTABLE_REM).min(viewport_cap);
    let Some(bottom) = anchor_bottom else {
        return viewport_cap;
    };
    let room_below = visible.bottom() - bottom - rem * MENU_ANCHOR_CLEARANCE_REM;
    if room_below >= min_comfortable {
        room_below.min(viewport_cap)
    } else {
        viewport_cap
    }
}
