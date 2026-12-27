//! System tray (StatusNotifierItem) with quick access to recent games, and
//! "Save clip" while the replay buffer records.

use futures::channel::mpsc::UnboundedSender;
use irori_core::TrayIconMode;
use irori_ui::Route;
use irori_ui::i18n::t;
use ksni::TrayMethods as _;

use crate::ShellCommand;
use crate::tray_icons::TrayMenuIcons;
use crate::tray_recent::{MAX_TRAY_RECENT, TrayGameEntry};

const ICON_SVG_ZST: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/irori.svg.zst"));
const SYMBOLIC_ICON_SVG: &[u8] = include_bytes!("../../../packaging/app.irori.Irori-symbolic.svg");
const TRAY_ICON_SIZES: [u32; 3] = [32, 48, 64];
const BASE_TRAY_ICON_SIZE: u32 = 64;

/// Convert a premultiplied `tiny_skia::Pixmap` into a `ksni::Icon` (ARGB32)
/// in-place without allocating a second pixel buffer.
fn icon_from_pixmap_in_place(pixmap: resvg::tiny_skia::Pixmap) -> Option<ksni::Icon> {
    let side = i32::try_from(pixmap.width()).ok()?;
    let mut data = pixmap.take();
    for px in data.chunks_exact_mut(4) {
        if let Some(prem) =
            resvg::tiny_skia::PremultipliedColorU8::from_rgba(px[0], px[1], px[2], px[3])
        {
            let c = prem.demultiply();
            px[0] = c.alpha();
            px[1] = c.red();
            px[2] = c.green();
            px[3] = c.blue();
        }
    }
    Some(ksni::Icon {
        width: side,
        height: side,
        data,
    })
}

/// Area-downsample a square premultiplied RGBA `Pixmap` to `dst_size` and
/// write unpremultiplied ARGB32 directly into a single `ksni::Icon` buffer.
fn downsample_pixmap_to_icon(src: &resvg::tiny_skia::Pixmap, dst_size: u32) -> Option<ksni::Icon> {
    let src_size = src.width();
    if src_size == 0 || dst_size == 0 || src.height() != src_size {
        return None;
    }
    let side = i32::try_from(dst_size).ok()?;
    let src_data = src.data();
    let mut data = Vec::with_capacity((dst_size * dst_size * 4) as usize);
    let scale = src_size as f32 / dst_size as f32;
    for dy in 0..dst_size {
        let (sy0, sy1) = (dy as f32 * scale, (dy + 1) as f32 * scale);
        let (iy0, iy1) = (sy0.floor() as u32, (sy1.ceil() as u32).min(src_size));
        for dx in 0..dst_size {
            let (sx0, sx1) = (dx as f32 * scale, (dx + 1) as f32 * scale);
            let (ix0, ix1) = (sx0.floor() as u32, (sx1.ceil() as u32).min(src_size));
            let (mut acc, mut weight_sum) = ([0.0f32; 4], 0.0f32);
            for sy in iy0..iy1 {
                let wy = (sy1.min((sy + 1) as f32) - sy0.max(sy as f32)).max(0.0);
                let row_off = (sy * src_size) as usize;
                for sx in ix0..ix1 {
                    let w = wy * (sx1.min((sx + 1) as f32) - sx0.max(sx as f32)).max(0.0);
                    let off = (row_off + sx as usize) * 4;
                    if let Some(p) = src_data.get(off..off + 4) {
                        for i in 0..4 {
                            acc[i] += p[i] as f32 * w;
                        }
                        weight_sum += w;
                    }
                }
            }
            let inv = if weight_sum > 0.0 {
                1.0 / weight_sum
            } else {
                0.0
            };
            let a = (acc[3] * inv).round().clamp(0.0, 255.0) as u8;
            if a == 0 {
                data.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let ch = |i: usize| (acc[i] * inv).round().clamp(0.0, a as f32) as u8;
                let (r, g, b) = (ch(0), ch(1), ch(2));
                match resvg::tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, a)
                    .map(|p| p.demultiply())
                {
                    Some(c) => data.extend_from_slice(&[c.alpha(), c.red(), c.green(), c.blue()]),
                    None => data.extend_from_slice(&[a, r, g, b]),
                }
            }
        }
    }
    Some(ksni::Icon {
        width: side,
        height: side,
        data,
    })
}

fn render_pixmap(tree: &resvg::usvg::Tree, size: u32) -> Option<resvg::tiny_skia::Pixmap> {
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    // The brand SVG already carries a subtle optical bleed around the mark, so
    // render edge-to-edge to avoid double padding against neighboring panel icons.
    let transform = resvg::tiny_skia::Transform::from_scale(
        size as f32 / tree.size().width(),
        size as f32 / tree.size().height(),
    );
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Some(pixmap)
}

#[cfg(test)]
fn render_icon(tree: &resvg::usvg::Tree, size: u32) -> Option<ksni::Icon> {
    icon_from_pixmap_in_place(render_pixmap(tree, size)?)
}

fn render_tray_icons(monochrome: bool) -> Vec<ksni::Icon> {
    let decoded;
    let svg: &[u8] = if monochrome {
        SYMBOLIC_ICON_SVG
    } else {
        match zstd::stream::decode_all(ICON_SVG_ZST) {
            Ok(bytes) => {
                decoded = bytes;
                &decoded
            }
            Err(e) => {
                tracing::warn!("could not decompress tray icon SVG: {e}");
                return Vec::new();
            }
        }
    };
    let tree = match resvg::usvg::Tree::from_data(svg, &Default::default()) {
        Ok(tree) => tree,
        Err(e) => {
            tracing::warn!("could not parse tray icon SVG: {e}");
            return Vec::new();
        }
    };
    // Rasterize the SVG once at the highest exported size (64x64) and area-downsample
    // the smaller sizes from that pixmap, cutting startup resvg path allocations by 2/3.
    let Some(base) = render_pixmap(&tree, BASE_TRAY_ICON_SIZE) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(TRAY_ICON_SIZES.len());
    for size in TRAY_ICON_SIZES {
        if size == BASE_TRAY_ICON_SIZE {
            continue;
        }
        if let Some(icon) = downsample_pixmap_to_icon(&base, size) {
            out.push(icon);
        }
    }
    if let Some(icon) = icon_from_pixmap_in_place(base) {
        out.push(icon);
    }
    out
}

struct TrayIcon {
    name: String,
    pixmap: Vec<ksni::Icon>,
}

fn build_tray_icon(mode: TrayIconMode) -> TrayIcon {
    if mode == TrayIconMode::Generic {
        return TrayIcon {
            name: "applications-games".into(),
            pixmap: Vec::new(),
        };
    }
    let pixmap = render_tray_icons(mode == TrayIconMode::Silhouette);
    let name = if pixmap.is_empty() {
        "app.irori.Irori".into()
    } else {
        // Leave `icon_name` empty when providing pixmaps so StatusNotifier
        // hosts always show Irori's embedded mark even if a desktop icon
        // theme has no `app.irori.Irori` entry (e.g. AppImage or `cargo run`).
        String::new()
    };
    TrayIcon { name, pixmap }
}

pub struct IroriTray {
    tx: UnboundedSender<ShellCommand>,
    recent: Vec<TrayGameEntry>,
    favorites: Vec<TrayGameEntry>,
    icon: TrayIcon,
    icon_rev: u64,
    /// Theme-matched custom 24x24 Lucide icons for static menu entries.
    menu_icons: TrayMenuIcons,
    /// The replay buffer records, so a clip can be saved.
    replay: bool,
}

impl IroriTray {
    fn apply_icon(&mut self, icon: TrayIcon, rev: u64) {
        if rev >= self.icon_rev {
            self.icon_rev = rev;
            self.icon = icon;
        }
    }
}

/// Handle to update the tray menu.
pub type TrayHandle = ksni::Handle<IroriTray>;

impl ksni::Tray for IroriTray {
    fn id(&self) -> String {
        "irori".into()
    }

    fn title(&self) -> String {
        "Irori".into()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Irori".into(),
            ..Default::default()
        }
    }

    fn icon_name(&self) -> String {
        self.icon.name.clone()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icon.pixmap.clone()
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.unbounded_send(ShellCommand::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::{Disposition, StandardItem, SubMenu};
        let cmd_item = |label: String,
                        icon_data: Vec<u8>,
                        disposition: Disposition,
                        cmd: ShellCommand|
         -> ksni::MenuItem<Self> {
            StandardItem {
                label,
                icon_data,
                disposition,
                activate: Box::new(move |t: &mut Self| {
                    let _ = t.tx.unbounded_send(cmd.clone());
                }),
                ..Default::default()
            }
            .into()
        };
        let game_item = |game: &TrayGameEntry| {
            let icon = game
                .icon
                .as_ref()
                .map(|b| b.png.clone())
                .unwrap_or_else(|| self.menu_icons.game_fallback.png.clone());
            cmd_item(
                crate::tray_recent::truncate_tray_title(&game.title),
                icon,
                Disposition::Normal,
                ShellCommand::Launch(game.id.clone()),
            )
        };
        let mut items: Vec<ksni::MenuItem<Self>> = self
            .recent
            .iter()
            .take(MAX_TRAY_RECENT)
            .map(game_item)
            .collect();
        if !self.favorites.is_empty() {
            items.push(
                SubMenu {
                    label: t("shell.tray.favorites").to_string(),
                    icon_data: self.menu_icons.favorites.png.clone(),
                    submenu: self.favorites.iter().map(game_item).collect(),
                    ..Default::default()
                }
                .into(),
            );
        }
        if self.replay {
            items.push(cmd_item(
                t("shell.tray.save_clip").to_string(),
                self.menu_icons.save_clip.png.clone(),
                Disposition::Normal,
                ShellCommand::SaveClip,
            ));
        }
        if !items.is_empty() {
            items.push(ksni::MenuItem::Separator);
        }
        items.extend([
            cmd_item(
                t("shell.nav.library").to_string(),
                self.menu_icons.library.png.clone(),
                Disposition::Normal,
                ShellCommand::OpenRoute(Route::Library),
            ),
            cmd_item(
                t("shell.nav.settings").to_string(),
                self.menu_icons.settings.png.clone(),
                Disposition::Normal,
                ShellCommand::OpenRoute(Route::Settings("general".into())),
            ),
            cmd_item(
                t("shell.nav.big_picture").to_string(),
                self.menu_icons.big_picture.png.clone(),
                Disposition::Normal,
                ShellCommand::BigPicture,
            ),
            ksni::MenuItem::Separator,
            cmd_item(
                t("shell.tray.exit").to_string(),
                self.menu_icons.exit.png.clone(),
                Disposition::Alert,
                ShellCommand::Quit,
            ),
        ]);
        items
    }
}

/// Start the tray on the backend runtime. Returns `None` when no tray host is
/// available (the app then quits on window close regardless of settings).
pub async fn start(
    tx: UnboundedSender<ShellCommand>,
    mode: TrayIconMode,
    dark: bool,
) -> Option<TrayHandle> {
    let (icon, menu_icons) = irori_core::task::spawn_blocking(move || {
        (build_tray_icon(mode), TrayMenuIcons::for_theme(dark))
    })
    .await
    .unwrap_or_else(|_| {
        (
            TrayIcon {
                name: "app.irori.Irori".into(),
                pixmap: Vec::new(),
            },
            TrayMenuIcons::default(),
        )
    });
    let tray = IroriTray {
        tx,
        recent: Vec::new(),
        favorites: Vec::new(),
        icon,
        icon_rev: 0,
        menu_icons,
        replay: false,
    };
    match tray.spawn().await {
        Ok(handle) => Some(handle),
        Err(e) => {
            tracing::info!("system tray unavailable: {e}");
            None
        }
    }
}

/// Remove the tray icon cleanly from the desktop StatusNotifier host.
pub async fn stop(handle: &TrayHandle) {
    handle.shutdown().await;
}

/// Switch the tray icon between Irori's full-color logo, the desktop theme's
/// generic games icon, and Irori's monochrome silhouette.
/// Ignores stale updates with a lower `rev` so rapid switches always converge.
pub async fn set_icon(handle: &TrayHandle, mode: TrayIconMode, rev: u64) {
    let Ok(icon) = irori_core::task::spawn_blocking(move || build_tray_icon(mode)).await else {
        return;
    };
    handle.update(move |t| t.apply_icon(icon, rev)).await;
}

/// Refresh menu item SVG icon colors when the active theme switches Light/Dark.
pub async fn set_dark(handle: &TrayHandle, dark: bool) {
    let Ok(icons) = irori_core::task::spawn_blocking(move || TrayMenuIcons::for_theme(dark)).await
    else {
        return;
    };
    handle.update(move |t| t.menu_icons = icons).await;
}

/// Replace the recent and favorite games shown in the tray menu.
pub async fn set_games(
    handle: &TrayHandle,
    recent: Vec<TrayGameEntry>,
    favorites: Vec<TrayGameEntry>,
) {
    handle
        .update(move |t| {
            t.recent = recent;
            t.favorites = favorites;
        })
        .await;
}

/// Show or hide "Save clip".
pub async fn set_replay(handle: &TrayHandle, replay: bool) {
    handle.update(move |t| t.replay = replay).await;
}

#[cfg(test)]
mod tests;
