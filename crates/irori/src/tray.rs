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
const SYMBOLIC_ICON_SVG: &[u8] = include_bytes!("../../../packaging/irori-symbolic.svg");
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
        let sy0 = dy as f32 * scale;
        let sy1 = (dy + 1) as f32 * scale;
        let iy0 = sy0.floor() as u32;
        let iy1 = (sy1.ceil() as u32).min(src_size);
        for dx in 0..dst_size {
            let sx0 = dx as f32 * scale;
            let sx1 = (dx + 1) as f32 * scale;
            let ix0 = sx0.floor() as u32;
            let ix1 = (sx1.ceil() as u32).min(src_size);
            let mut acc = [0.0f32; 4];
            let mut weight_sum = 0.0f32;
            for sy in iy0..iy1 {
                let wy = (sy1.min((sy + 1) as f32) - sy0.max(sy as f32)).max(0.0);
                let row_off = (sy * src_size) as usize;
                for sx in ix0..ix1 {
                    let wx = (sx1.min((sx + 1) as f32) - sx0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    let off = (row_off + sx as usize) * 4;
                    if let Some(p) = src_data.get(off..off + 4) {
                        acc[0] += p[0] as f32 * w;
                        acc[1] += p[1] as f32 * w;
                        acc[2] += p[2] as f32 * w;
                        acc[3] += p[3] as f32 * w;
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
                let r = (acc[0] * inv).round().clamp(0.0, a as f32) as u8;
                let g = (acc[1] * inv).round().clamp(0.0, a as f32) as u8;
                let b = (acc[2] * inv).round().clamp(0.0, a as f32) as u8;
                let c = resvg::tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, a)
                    .map(|p| p.demultiply());
                match c {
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
        "irori".into()
    } else {
        // Leave `icon_name` empty when providing pixmaps so StatusNotifier
        // hosts always show Irori's embedded mark even if a desktop icon
        // theme has no `irori` entry (e.g. AppImage or `cargo run`).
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
        let mut items: Vec<ksni::MenuItem<Self>> = Vec::new();
        for game in self.recent.iter().take(MAX_TRAY_RECENT) {
            let id = game.id.clone();
            let icon_data = game
                .icon
                .as_ref()
                .map(|b| b.png.clone())
                .unwrap_or_else(|| self.menu_icons.game_fallback.png.clone());
            items.push(
                StandardItem {
                    label: crate::tray_recent::truncate_tray_title(&game.title),
                    icon_data,
                    activate: Box::new(move |t: &mut Self| {
                        let _ = t.tx.unbounded_send(ShellCommand::Launch(id.clone()));
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if !self.favorites.is_empty() {
            let submenu = self
                .favorites
                .iter()
                .map(|game| {
                    let id = game.id.clone();
                    let icon_data = game
                        .icon
                        .as_ref()
                        .map(|b| b.png.clone())
                        .unwrap_or_else(|| self.menu_icons.game_fallback.png.clone());
                    StandardItem {
                        label: crate::tray_recent::truncate_tray_title(&game.title),
                        icon_data,
                        activate: Box::new(move |t: &mut Self| {
                            let _ = t.tx.unbounded_send(ShellCommand::Launch(id.clone()));
                        }),
                        ..Default::default()
                    }
                    .into()
                })
                .collect();
            items.push(
                SubMenu {
                    label: t("shell.tray.favorites").to_string(),
                    icon_data: self.menu_icons.favorites.png.clone(),
                    submenu,
                    ..Default::default()
                }
                .into(),
            );
        }
        if self.replay {
            items.push(
                StandardItem {
                    label: t("shell.tray.save_clip").to_string(),
                    icon_data: self.menu_icons.save_clip.png.clone(),
                    activate: Box::new(|t: &mut Self| {
                        let _ = t.tx.unbounded_send(ShellCommand::SaveClip);
                    }),
                    ..Default::default()
                }
                .into(),
            );
        }
        if !items.is_empty() {
            items.push(ksni::MenuItem::Separator);
        }
        items.extend([
            StandardItem {
                label: t("shell.nav.library").to_string(),
                icon_data: self.menu_icons.library.png.clone(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.unbounded_send(ShellCommand::OpenRoute(Route::Library));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: t("shell.nav.settings").to_string(),
                icon_data: self.menu_icons.settings.png.clone(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t
                        .tx
                        .unbounded_send(ShellCommand::OpenRoute(Route::Settings("general".into())));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: t("shell.nav.big_picture").to_string(),
                icon_data: self.menu_icons.big_picture.png.clone(),
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.unbounded_send(ShellCommand::BigPicture);
                }),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: t("shell.tray.exit").to_string(),
                icon_data: self.menu_icons.exit.png.clone(),
                disposition: Disposition::Alert,
                activate: Box::new(|t: &mut Self| {
                    let _ = t.tx.unbounded_send(ShellCommand::Quit);
                }),
                ..Default::default()
            }
            .into(),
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
                name: "irori".into(),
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
mod tests {
    use super::*;
    use irori_core::GameId;
    use ksni::Tray as _;

    #[test]
    fn renders_color_and_monochrome_tray_pixmaps() {
        let color = render_tray_icons(false);
        assert_eq!(color.len(), TRAY_ICON_SIZES.len());
        assert_eq!((color[0].width, color[0].height), (32, 32));
        assert_eq!((color[1].width, color[1].height), (48, 48));
        assert_eq!((color[2].width, color[2].height), (64, 64));

        for icon in &color {
            let expected_len = usize::try_from(icon.width * icon.height * 4).unwrap();
            assert_eq!(icon.data.len(), expected_len);
            // Outer corners remain transparent outside the rounded tile while the
            // tight-cropped mark renders edge-to-edge without extra inset padding.
            let w = icon.width as usize;
            let h = icon.height as usize;
            for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)] {
                assert_eq!(icon.data[(y * w + x) * 4], 0);
            }
            // Center of the 1024x1024 SVG is the warm orange flame.
            let center = ((icon.height / 2) * icon.width + (icon.width / 2)) as usize * 4;
            let [a, r, g, b] = icon.data[center..center + 4] else {
                unreachable!();
            };
            assert_eq!(a, 255);
            assert!(r != g || g != b);
        }

        let monochrome = render_tray_icons(true);
        assert_eq!(monochrome.len(), TRAY_ICON_SIZES.len());
        for icon in &monochrome {
            let expected_len = usize::try_from(icon.width * icon.height * 4).unwrap();
            assert_eq!(icon.data.len(), expected_len);
            assert_eq!(icon.data[0], 0);
            for &[_, r, g, b] in icon.data.as_chunks::<4>().0 {
                assert_eq!(r, g);
                assert_eq!(g, b);
            }
            let mid_row = (icon.height / 2) as usize * icon.width as usize * 4;
            let row_slice = &icon.data[mid_row..mid_row + icon.width as usize * 4];
            assert!(
                row_slice
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|&[a, _, _, _]| a == 255),
                "center row should contain solid opaque silhouette pixels"
            );
        }

        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let mut with_pixmap = IroriTray {
            tx: tx.clone(),
            recent: Vec::new(),
            favorites: Vec::new(),
            icon: build_tray_icon(TrayIconMode::Show),
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(true),
            replay: false,
        };
        assert_eq!(with_pixmap.icon_name(), "");
        assert_eq!(with_pixmap.icon_pixmap().len(), TRAY_ICON_SIZES.len());
        let tip = with_pixmap.tool_tip();
        assert_eq!(tip.title, "Irori");
        assert!(tip.description.is_empty());

        // Live updates switch cleanly and ignore stale out-of-order revisions.
        with_pixmap.apply_icon(build_tray_icon(TrayIconMode::Generic), 2);
        assert_eq!(with_pixmap.icon_name(), "applications-games");
        assert!(with_pixmap.icon_pixmap().is_empty());
        with_pixmap.apply_icon(build_tray_icon(TrayIconMode::Show), 1);
        assert_eq!(with_pixmap.icon_name(), "applications-games");
        assert!(with_pixmap.icon_pixmap().is_empty());

        with_pixmap.apply_icon(build_tray_icon(TrayIconMode::Silhouette), 3);
        assert_eq!(with_pixmap.icon_name(), "");
        assert_eq!(with_pixmap.icon_pixmap().len(), TRAY_ICON_SIZES.len());

        let fallback = IroriTray {
            tx,
            recent: Vec::new(),
            favorites: Vec::new(),
            icon: TrayIcon {
                name: "irori".into(),
                pixmap: Vec::new(),
            },
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(true),
            replay: false,
        };
        assert_eq!(fallback.icon_name(), "irori");
        assert!(fallback.icon_pixmap().is_empty());
    }

    #[test]
    fn symbolic_tray_svg_renders_crisp_flat_silhouette() {
        let tree = resvg::usvg::Tree::from_data(SYMBOLIC_ICON_SVG, &Default::default())
            .expect("symbolic tray SVG parses cleanly");
        assert_eq!(tree.size().width(), tree.size().height());

        for size in [16u32, 22, 32, 64] {
            let icon = render_icon(&tree, size).expect("symbolic icon renders at tray size");
            let total = (size * size) as usize;
            assert_eq!(icon.data.len(), total * 4);
            // Outer corners stay transparent outside the silhouette.
            assert_eq!(icon.data[0], 0);
            assert_eq!(icon.data[(size as usize - 1) * 4], 0);

            let mut opaque = 0usize;
            let mut visible = 0usize;
            for &[a, r, g, b] in icon.data.as_chunks::<4>().0 {
                if a == 0 {
                    assert_eq!([r, g, b], [0, 0, 0]);
                } else {
                    visible += 1;
                    // Every visible pixel comes from the flat white silhouette with no
                    // muddy mid-gray shading from BT.709 conversion of the colored logo.
                    assert_eq!(r, g);
                    assert_eq!(g, b);
                    assert!(
                        r >= 250,
                        "expected flat high-contrast symbolic pixel at {size}px, got luma={r} (alpha={a})"
                    );
                    if a == 255 {
                        opaque += 1;
                    }
                }
            }
            assert!(
                visible > total / 4 && opaque > total / 20 && opaque < (total * 3) / 4,
                "expected crisp non-empty silhouette at {size}px, got {opaque}/{total} opaque ({visible} visible)"
            );
            if size >= 32 {
                assert!(
                    opaque >= total / 10,
                    "expected solid silhouette coverage at {size}px, got {opaque}/{total} opaque"
                );
            }
            let mid_row = (size / 2) as usize * size as usize * 4;
            let row_slice = &icon.data[mid_row..mid_row + size as usize * 4];
            assert!(
                row_slice
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|&[a, _, _, _]| a == 255),
                "center row should contain solid opaque silhouette pixels at {size}px"
            );
        }

        // Monochrome tray mode uses the dedicated symbolic SVG, so every visible
        // pixel across both exported StatusNotifierItem sizes stays flat high-contrast.
        let monochrome = render_tray_icons(true);
        assert_eq!(monochrome.len(), TRAY_ICON_SIZES.len());
        for icon in &monochrome {
            let visible_pixels: Vec<_> = icon
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .copied()
                .filter(|&[a, _, _, _]| a > 0)
                .collect();
            assert!(!visible_pixels.is_empty());
            assert!(
                visible_pixels
                    .iter()
                    .all(|&[_, r, g, b]| r == g && g == b && r >= 250),
                "monochrome tray pixmap must not contain muddy mid-gray shaded pixels"
            );
        }
    }

    #[test]
    fn tray_menu_places_up_to_five_recent_games_above_navigation_and_exit() {
        irori_ui::i18n::register(crate::strings::CATALOGS);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let recent: Vec<TrayGameEntry> = (1..=7)
            .map(|n| TrayGameEntry {
                id: GameId::new(irori_core::Runner::Steam, format!("{n}")),
                title: format!("Game {n}"),
                icon: None,
            })
            .collect();
        let mut tray = IroriTray {
            tx,
            recent,
            favorites: Vec::new(),
            icon: build_tray_icon(TrayIconMode::Generic),
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(true),
            replay: false,
        };

        let items = tray.menu();
        let labels: Vec<String> = items
            .iter()
            .map(|item| match item {
                ksni::MenuItem::Standard(s) => {
                    assert!(
                        s.icon_name.is_empty(),
                        "menu items must use custom icon_data instead of OS theme icon_name"
                    );
                    assert!(
                        s.icon_data.starts_with(b"\x89PNG\r\n\x1a\n"),
                        "every tray menu item must embed a valid PNG icon"
                    );
                    s.label.clone()
                }
                ksni::MenuItem::Separator => "---".into(),
                _ => "other".into(),
            })
            .collect();

        assert_eq!(
            labels,
            vec![
                "Game 1".to_string(),
                "Game 2".into(),
                "Game 3".into(),
                "Game 4".into(),
                "Game 5".into(),
                "---".into(),
                t("shell.nav.library").to_string(),
                t("shell.nav.settings").to_string(),
                t("shell.nav.big_picture").to_string(),
                "---".into(),
                t("shell.tray.exit").to_string(),
            ]
        );

        // Static navigation items omit shortcut hints; Exit carries Alert disposition.
        if let ksni::MenuItem::Standard(ref item) = items[6] {
            assert!(item.shortcut.is_empty());
            (item.activate)(&mut tray);
        }
        if let ksni::MenuItem::Standard(ref item) = items[7] {
            assert!(item.shortcut.is_empty());
            (item.activate)(&mut tray);
        }
        if let ksni::MenuItem::Standard(ref item) = items[8] {
            assert!(item.shortcut.is_empty());
        }
        if let ksni::MenuItem::Standard(ref item) = items[10] {
            assert_eq!(item.disposition, ksni::menu::Disposition::Alert);
        }
        assert!(matches!(
            rx.try_recv().ok(),
            Some(ShellCommand::OpenRoute(Route::Library))
        ));
        assert!(matches!(
            rx.try_recv().ok(),
            Some(ShellCommand::OpenRoute(Route::Settings(_)))
        ));
    }

    #[test]
    fn tray_menu_without_recent_games_starts_at_library_and_supports_replay() {
        irori_ui::i18n::register(crate::strings::CATALOGS);
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let empty_tray = IroriTray {
            tx: tx.clone(),
            recent: Vec::new(),
            favorites: Vec::new(),
            icon: build_tray_icon(TrayIconMode::Generic),
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(false),
            replay: false,
        };
        let empty_items = empty_tray.menu();
        let empty_labels: Vec<String> = empty_items
            .iter()
            .map(|item| match item {
                ksni::MenuItem::Standard(s) => {
                    assert!(s.icon_name.is_empty());
                    assert!(s.icon_data.starts_with(b"\x89PNG\r\n\x1a\n"));
                    s.label.clone()
                }
                ksni::MenuItem::Separator => "---".into(),
                _ => "other".into(),
            })
            .collect();
        assert_eq!(
            empty_labels,
            vec![
                t("shell.nav.library").to_string(),
                t("shell.nav.settings").to_string(),
                t("shell.nav.big_picture").to_string(),
                "---".into(),
                t("shell.tray.exit").to_string(),
            ]
        );

        let replay_tray = IroriTray {
            tx: tx.clone(),
            recent: Vec::new(),
            favorites: Vec::new(),
            icon: build_tray_icon(TrayIconMode::Generic),
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(true),
            replay: true,
        };
        let replay_items = replay_tray.menu();
        let replay_labels: Vec<String> = replay_items
            .iter()
            .map(|item| match item {
                ksni::MenuItem::Standard(s) => s.label.clone(),
                ksni::MenuItem::Separator => "---".into(),
                _ => "other".into(),
            })
            .collect();
        assert_eq!(
            replay_labels,
            vec![
                t("shell.tray.save_clip").to_string(),
                "---".into(),
                t("shell.nav.library").to_string(),
                t("shell.nav.settings").to_string(),
                t("shell.nav.big_picture").to_string(),
                "---".into(),
                t("shell.tray.exit").to_string(),
            ]
        );

        let fav_tray = IroriTray {
            tx,
            recent: Vec::new(),
            favorites: vec![TrayGameEntry {
                id: GameId::new(irori_core::Runner::Steam, "730"),
                title: "Counter-Strike 2".into(),
                icon: None,
            }],
            icon: build_tray_icon(TrayIconMode::Generic),
            icon_rev: 0,
            menu_icons: TrayMenuIcons::for_theme(true),
            replay: false,
        };
        let fav_items = fav_tray.menu();
        match &fav_items[0] {
            ksni::MenuItem::SubMenu(sub) => {
                assert_eq!(sub.label, t("shell.tray.favorites").to_string());
                assert!(sub.icon_data.starts_with(b"\x89PNG\r\n\x1a\n"));
                assert_eq!(sub.submenu.len(), 1);
            }
            other => panic!("expected Favorites submenu at top, got {other:?}"),
        }
    }
}
