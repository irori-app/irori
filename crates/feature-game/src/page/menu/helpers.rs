use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{App, Bounds, Context, Pixels, SharedString, Window};
use irori_core::{InstallPlatform, Runner};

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
/// Steam manages Proton prefixes itself.
pub(crate) fn offers_wine_submenu(
    runner: Runner,
    installed_platform: Option<InstallPlatform>,
    host: irori_core::HostPlatform,
) -> bool {
    runner.manages_installs()
        && host.needs_wine(installed_platform.unwrap_or(InstallPlatform::Windows))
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
