//! Native macOS menu-bar and Windows notification-area menus. All native
//! objects stay on GPUI's main thread; callbacks only send shell commands.
use crate::ShellCommand;
use crate::tray_icons::{TRAY_MENU_ICON_SIZE, TrayIconBitmap, TrayMenuIcons};
use crate::tray_recent::{MAX_TRAY_RECENT, TrayGameEntry, truncate_tray_title};
use futures::channel::mpsc::UnboundedSender;
use irori_core::TrayIconMode;
use irori_ui::Route;
use irori_ui::i18n::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Icon as MenuIcon, IconMenuItem, Menu, MenuEvent, PredefinedMenuItem, Submenu},
};

thread_local! {
    static ICON: RefCell<Option<TrayIcon>> = const { RefCell::new(None) };
}

struct TrayState {
    actions: HashMap<String, ShellCommand>,
    recent: Vec<TrayGameEntry>,
    favorites: Vec<TrayGameEntry>,
    dark: bool,
}

#[derive(Clone)]
pub struct TrayHandle {
    state: Arc<Mutex<TrayState>>,
}

fn menu_icon(bitmap: &TrayIconBitmap) -> Option<MenuIcon> {
    MenuIcon::from_rgba(
        bitmap.rgba.clone(),
        TRAY_MENU_ICON_SIZE,
        TRAY_MENU_ICON_SIZE,
    )
    .ok()
}

fn build_menu(
    recent: &[TrayGameEntry],
    favorites: &[TrayGameEntry],
    dark: bool,
) -> anyhow::Result<(Menu, HashMap<String, ShellCommand>)> {
    let menu = Menu::new();
    let mut actions = HashMap::new();
    let icons = TrayMenuIcons::for_theme(dark);

    let mut make_game_item = |prefix: &str, game: &TrayGameEntry| {
        let id = format!("{prefix}:{}", game.id.key());
        let icon = menu_icon(game.icon.as_ref().unwrap_or(&icons.game_fallback));
        let item = IconMenuItem::with_id(
            id.clone(),
            truncate_tray_title(&game.title),
            true,
            icon,
            None,
        );
        actions.insert(id, ShellCommand::Launch(game.id.clone()));
        item
    };
    let shown: Vec<&TrayGameEntry> = recent.iter().take(MAX_TRAY_RECENT).collect();
    for game in &shown {
        menu.append(&make_game_item("recent", game))?;
    }
    if !favorites.is_empty() {
        let submenu = Submenu::with_id("favorites", t("shell.tray.favorites"), true);
        submenu.set_icon(menu_icon(&icons.favorites));
        for game in favorites {
            submenu.append(&make_game_item("fav", game))?;
        }
        menu.append(&submenu)?;
    }
    if !shown.is_empty() || !favorites.is_empty() {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    for (id, label, icon_bmp, command) in [
        (
            "library",
            t("shell.nav.library"),
            &icons.library,
            ShellCommand::OpenRoute(Route::Library),
        ),
        (
            "settings",
            t("shell.nav.settings"),
            &icons.settings,
            ShellCommand::OpenRoute(Route::Settings("general".into())),
        ),
        (
            "big-picture",
            t("shell.nav.big_picture"),
            &icons.big_picture,
            ShellCommand::BigPicture,
        ),
    ] {
        menu.append(&IconMenuItem::with_id(
            id,
            label.as_ref(),
            true,
            menu_icon(icon_bmp),
            None,
        ))?;
        actions.insert(id.into(), command);
    }
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&IconMenuItem::with_id(
        "quit",
        t("shell.tray.exit").as_ref(),
        true,
        menu_icon(&icons.exit),
        None,
    ))?;
    actions.insert("quit".into(), ShellCommand::Quit);
    Ok((menu, actions))
}

fn apply_menu(handle: &TrayHandle) {
    let rebuilt = {
        let Ok(mut state) = handle.state.lock() else {
            return;
        };
        match build_menu(&state.recent, &state.favorites, state.dark) {
            Ok((menu, actions)) => {
                state.actions = actions;
                Ok(menu)
            }
            Err(e) => Err(e),
        }
    };
    match rebuilt {
        Ok(menu) => ICON.with(|slot| {
            if let Some(icon) = slot.borrow().as_ref() {
                icon.set_menu(Some(Box::new(menu)));
            }
        }),
        Err(e) => tracing::warn!("updating tray: {e:#}"),
    }
}

const ICON_SVG_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/irori.svg.zst"));
const SYMBOLIC_ICON_SVG: &[u8] = include_bytes!("../../../packaging/app.irori.Irori-symbolic.svg");
const TRAY_ICON_SIZE: u32 = if cfg!(target_os = "macos") { 44 } else { 64 };
const TRAY_ICON_INSET: u32 = 0;

fn render_icon(mode: TrayIconMode) -> anyhow::Result<Icon> {
    let decoded;
    let svg: &[u8] = if mode == TrayIconMode::Silhouette {
        SYMBOLIC_ICON_SVG
    } else {
        decoded = zstd::stream::decode_all(ICON_SVG_ZST)?;
        &decoded
    };
    let tree = resvg::usvg::Tree::from_data(svg, &Default::default())?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(TRAY_ICON_SIZE, TRAY_ICON_SIZE)
        .ok_or_else(|| anyhow::anyhow!("Could not allocate the tray icon"))?;
    let inner = (TRAY_ICON_SIZE - TRAY_ICON_INSET * 2) as f32;
    let transform = resvg::tiny_skia::Transform::from_scale(
        inner / tree.size().width(),
        inner / tree.size().height(),
    )
    .post_translate(TRAY_ICON_INSET as f32, TRAY_ICON_INSET as f32);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    Ok(Icon::from_rgba(
        pixmap.data().to_vec(),
        TRAY_ICON_SIZE,
        TRAY_ICON_SIZE,
    )?)
}

fn build(
    tx: UnboundedSender<ShellCommand>,
    mode: TrayIconMode,
    dark: bool,
) -> anyhow::Result<TrayHandle> {
    let (menu, actions) = build_menu(&[], &[], dark)?;
    let handle = TrayHandle {
        state: Arc::new(Mutex::new(TrayState {
            actions,
            recent: Vec::new(),
            favorites: Vec::new(),
            dark,
        })),
    };
    let state = handle.state.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let command = state
            .lock()
            .ok()
            .and_then(|s| s.actions.get(event.id.as_ref()).cloned());
        if let Some(command) = command {
            let _ = tx.unbounded_send(command);
        }
    }));
    let icon = render_icon(mode)?;
    let builder = TrayIconBuilder::new()
        .with_tooltip("Irori")
        .with_menu(Box::new(menu));
    #[cfg(target_os = "macos")]
    let builder = if mode == TrayIconMode::Silhouette {
        builder.with_icon_templated(icon)
    } else {
        builder.with_icon(icon)
    };
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    let tray = builder.build()?;
    ICON.with(|slot| *slot.borrow_mut() = Some(tray));
    Ok(handle)
}

pub fn start(
    tx: UnboundedSender<ShellCommand>,
    mode: TrayIconMode,
    dark: bool,
) -> Option<TrayHandle> {
    match build(tx, mode, dark) {
        Ok(handle) => Some(handle),
        Err(e) => {
            tracing::warn!("system tray unavailable: {e:#}");
            None
        }
    }
}

pub fn set_icon(mode: TrayIconMode) {
    let icon = match render_icon(mode) {
        Ok(icon) => icon,
        Err(e) => {
            tracing::warn!("rendering tray icon: {e:#}");
            return;
        }
    };
    ICON.with(|slot| {
        if let Some(tray) = slot.borrow().as_ref() {
            #[cfg(target_os = "macos")]
            let res = if mode == TrayIconMode::Silhouette {
                tray.set_icon_templated(Some(icon))
            } else {
                tray.set_icon(Some(icon))
            };
            #[cfg(not(target_os = "macos"))]
            let res = tray.set_icon(Some(icon));
            if let Err(e) = res {
                tracing::warn!("updating tray icon: {e:#}");
            }
        }
    });
}

pub fn set_dark(handle: &TrayHandle, dark: bool) {
    if let Ok(mut state) = handle.state.lock() {
        if state.dark == dark {
            return;
        }
        state.dark = dark;
    }
    apply_menu(handle);
}

pub fn stop() {
    ICON.with(|slot| *slot.borrow_mut() = None);
}

pub fn set_games(handle: &TrayHandle, recent: Vec<TrayGameEntry>, favorites: Vec<TrayGameEntry>) {
    if let Ok(mut state) = handle.state.lock() {
        state.recent = recent;
        state.favorites = favorites;
    }
    apply_menu(handle);
}
