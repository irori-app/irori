use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use gpui_kit::assets::IconName;

use super::*;

const CUSTOM_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2h20v20H2z"/></svg>"#;

fn collect_rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn all_workspace_icon_names_are_bundled() {
    let workspace_crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/ parent");
    let bundled: BTreeSet<&str> = BUNDLED_ICON_NAMES.iter().copied().collect();
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace_crates)
        .expect("read crates/")
        .flatten()
    {
        let src = entry.path().join("src");
        if src.is_dir() {
            collect_rs_files(&src, &mut files);
        }
    }
    assert!(!files.is_empty(), "expected workspace Rust source files");

    let mut referenced = BTreeSet::new();
    for file in files {
        let content = fs::read_to_string(&file).expect("read source file");
        let mut rest = content.as_str();
        while let Some((_, after)) = rest.split_once("IconName::") {
            let ident_len = after
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                .count();
            let ident = after.get(..ident_len).unwrap_or_default();
            if ident.starts_with(|c: char| c.is_ascii_uppercase()) && ident != "ALL" {
                referenced.insert(ident.to_owned());
            }
            rest = after.get(ident_len..).unwrap_or_default();
        }
    }

    let missing: Vec<&str> = referenced
        .iter()
        .map(String::as_str)
        .filter(|name| !bundled.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "IconName variants referenced in crates/*/src/ but missing from crates/irori/src/icons.rs: {missing:?}"
    );
}

#[test]
fn irori_assets_loads_bundled_lucide_store_system_and_brand_icons() {
    let assets = IroriAssets::bundled();
    for icon in [
        IconName::Gamepad2,
        IconName::Settings,
        IconName::Search,
        IconName::ChevronDown,
        IconName::WindowClose,
    ] {
        let path = icon.path();
        let loaded = assets
            .load(path.as_ref())
            .expect("asset load should not error");
        assert!(
            loaded.is_some_and(|b| !b.is_empty()),
            "expected non-empty SVG for {icon:?} ({path})"
        );
    }

    assert_eq!(StoreLogo::ALL.len(), 29);
    for logo in StoreLogo::ALL {
        let path = format!("icons/stores/{}.svg", logo.asset_id());
        let loaded = assets.load(&path).expect("store load");
        assert_eq!(loaded.as_deref(), Some(logo.svg()), "store {logo:?}");
    }

    let system_ids: Vec<&str> = SystemLogo::all_ids().collect();
    assert_eq!(system_ids.len(), 67);
    for id in system_ids {
        let path = format!("icons/systems/{id}.svg");
        let loaded = assets.load(&path).expect("system load");
        assert!(
            loaded.is_some_and(|b| !b.is_empty()),
            "missing embedded system logo {id}"
        );
    }

    let console_ids = console_icons::all_ids();
    assert_eq!(console_ids.len(), 67);
    for id in console_ids {
        let path = format!("icons/consoles/{id}.svg");
        let loaded = assets.load(&path).expect("console load");
        assert!(
            loaded.is_some_and(|b| !b.is_empty()),
            "missing embedded console icon {id}"
        );
    }

    for brand in [
        "icons/brand/mark.svg",
        "icons/brand/wordmark.svg",
        "icons/brand/protondb.svg",
    ] {
        let loaded = assets.load(brand).expect("brand load");
        assert!(loaded.is_some_and(|b| !b.is_empty()), "missing {brand}");
    }
}

#[test]
fn icon_overlay_store_overrides_all_categories_and_falls_back_cleanly_while_tray_stays_untouched() {
    let handle = IconOverlayHandle::default();
    let assets = IroriAssets::with_overlay(handle.0.clone());
    let lucide_path = IconName::Play.path();
    let store_path = "icons/stores/steam.svg";
    let system_path = "icons/systems/snes.svg";
    let console_path = "icons/consoles/snes.svg";
    let brand_paths = [
        "icons/brand/mark.svg",
        "icons/brand/wordmark.svg",
        "icons/brand/protondb.svg",
    ];

    let orig_lucide = assets
        .load(lucide_path.as_ref())
        .unwrap()
        .unwrap()
        .into_owned();
    let orig_store = assets.load(store_path).unwrap().unwrap().into_owned();
    let orig_system = assets.load(system_path).unwrap().unwrap().into_owned();
    let orig_console = assets.load(console_path).unwrap().unwrap().into_owned();
    let orig_brand: Vec<Vec<u8>> = brand_paths
        .iter()
        .map(|p| assets.load(p).unwrap().unwrap().into_owned())
        .collect();
    let tray_before = crate::tray_icons::TrayMenuIcons::for_theme(true);

    // Load overrides via conventional pack directory layout (including alias `epic.svg` + unsafe SVG rejection).
    let tmp = tempfile::tempdir().unwrap();
    for (rel, bytes) in [
        ("icons/play.svg", CUSTOM_SVG),
        ("icons/settings.svg", CUSTOM_SVG),
        ("icons/stores/steam.svg", CUSTOM_SVG),
        ("icons/stores/epic.svg", CUSTOM_SVG),
        ("icons/systems/snes.svg", CUSTOM_SVG),
        ("icons/consoles/snes.svg", CUSTOM_SVG),
        ("icons/brand/mark.svg", CUSTOM_SVG),
        ("icons/brand/wordmark.svg", CUSTOM_SVG),
        ("icons/brand/protondb.svg", CUSTOM_SVG),
        (
            "icons/search.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#
                .as_slice(),
        ),
    ] {
        let full = tmp.path().join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, bytes).unwrap();
    }
    let discovered = DiscoveredAssets::discover_dir(tmp.path()).unwrap();
    let store = IconOverlayStore::load_from_pack_dir(tmp.path(), &discovered);
    assert!(
        store.get("icons/search.svg").is_none(),
        "svg_guard must reject <script> SVG"
    );
    assert_eq!(store.get("icons/stores/epicgames.svg"), Some(CUSTOM_SVG));
    *handle.0.write() = store;

    // Overridden assets return CUSTOM_SVG.
    assert_eq!(
        assets.load(lucide_path.as_ref()).unwrap().as_deref(),
        Some(CUSTOM_SVG)
    );
    assert_eq!(
        assets.load(store_path).unwrap().as_deref(),
        Some(CUSTOM_SVG)
    );
    assert_eq!(
        assets.load(system_path).unwrap().as_deref(),
        Some(CUSTOM_SVG)
    );
    assert_eq!(
        assets.load(console_path).unwrap().as_deref(),
        Some(CUSTOM_SVG)
    );
    for p in brand_paths {
        assert_eq!(assets.load(p).unwrap().as_deref(), Some(CUSTOM_SVG));
    }

    // TrayMenuIcons uses bundled-only assets and stays completely unaffected.
    let tray_after = crate::tray_icons::TrayMenuIcons::for_theme(true);
    #[cfg(target_os = "linux")]
    assert_eq!(tray_before.settings.png, tray_after.settings.png);
    #[cfg(not(target_os = "linux"))]
    assert_eq!(tray_before.settings.rgba, tray_after.settings.rgba);

    // Clearing restores every embedded asset cleanly.
    handle.0.write().clear();
    assert_eq!(
        assets.load(lucide_path.as_ref()).unwrap().as_deref(),
        Some(orig_lucide.as_slice())
    );
    assert_eq!(
        assets.load(store_path).unwrap().as_deref(),
        Some(orig_store.as_slice())
    );
    assert_eq!(
        assets.load(console_path).unwrap().as_deref(),
        Some(orig_console.as_slice())
    );
    assert_eq!(
        assets.load(system_path).unwrap().as_deref(),
        Some(orig_system.as_slice())
    );
    for (p, orig) in brand_paths.iter().zip(orig_brand.iter()) {
        assert_eq!(assets.load(p).unwrap().as_deref(), Some(orig.as_slice()));
    }
}

#[test]
fn gpui_pre_sprite_atlas_evict_prefix_releases_only_matching_svg_tiles() {
    use gpui::{
        AtlasBackend, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind, AtlasTile, Bounds,
        DevicePixels, HeadlessAtlas, ImageId, PlatformAtlas as _, Point, RenderImageParams,
        RenderSvgParams, Size, TileId,
    };

    #[derive(Default)]
    struct RecordingBackend {
        next_id: u32,
        removed: Vec<AtlasTile>,
    }

    impl AtlasBackend for RecordingBackend {
        fn insert(
            &mut self,
            kind: AtlasTextureKind,
            size: Size<DevicePixels>,
            _bytes: &[u8],
        ) -> gpui::Result<AtlasTile> {
            self.next_id += 1;
            let texture_id = self.next_id;
            self.next_id += 1;
            let tile_id = self.next_id;
            Ok(AtlasTile {
                texture_id: AtlasTextureId {
                    index: texture_id,
                    kind,
                },
                tile_id: TileId(tile_id),
                padding: 0,
                bounds: Bounds {
                    origin: Point::default(),
                    size,
                },
            })
        }

        fn remove(&mut self, tile: AtlasTile) {
            self.removed.push(tile);
        }
    }

    let tile_size = Size {
        width: DevicePixels(24),
        height: DevicePixels(24),
    };
    let mut build_tile = || {
        Ok(Some((
            tile_size,
            std::borrow::Cow::Borrowed(&[255u8; 4][..]),
        )))
    };
    let svg_key = |path: &'static str, px: i32| {
        AtlasKey::Svg(RenderSvgParams {
            path: gpui::SharedString::from(path),
            size: Size {
                width: DevicePixels(px),
                height: DevicePixels(px),
            },
        })
    };
    let img_key = AtlasKey::Image(RenderImageParams {
        image_id: ImageId(42),
        frame_index: 0,
    });

    let mut state = AtlasState::new(RecordingBackend::default());
    let k_play_24 = svg_key("icons/play.svg", 24);
    let k_play_48 = svg_key("icons/play.svg", 48);
    let k_store = svg_key("icons/stores/steam.svg", 24);
    let k_other = svg_key("badges/other.svg", 24);

    let t1 = state
        .get_or_insert_with(k_play_24.clone(), &mut build_tile)
        .unwrap()
        .unwrap();
    let t2 = state
        .get_or_insert_with(k_play_48.clone(), &mut build_tile)
        .unwrap()
        .unwrap();
    let t3 = state
        .get_or_insert_with(k_store.clone(), &mut build_tile)
        .unwrap()
        .unwrap();
    state
        .get_or_insert_with(k_other.clone(), &mut build_tile)
        .unwrap()
        .unwrap();
    state
        .get_or_insert_with(img_key.clone(), &mut build_tile)
        .unwrap()
        .unwrap();

    // Evicting `icons/stores/` removes only the store tile and invokes AtlasBackend::remove.
    assert_eq!(state.evict_prefix("icons/stores/"), 1);
    assert!(!state.contains(&k_store));
    assert!(state.contains(&k_play_24));
    assert!(state.contains(&k_play_48));
    assert!(state.contains(&k_other));
    assert!(state.contains(&img_key));
    assert_eq!(state.backend.removed, vec![t3]);

    // Evicting `icons/` removes remaining icon tiles across all sizes without touching other assets.
    assert_eq!(state.evict_prefix("icons/"), 2);
    assert!(!state.contains(&k_play_24));
    assert!(!state.contains(&k_play_48));
    assert!(state.contains(&k_other));
    assert!(state.contains(&img_key));
    assert_eq!(state.backend.removed.len(), 3);
    assert!(state.backend.removed.contains(&t1));
    assert!(state.backend.removed.contains(&t2));
    assert_eq!(state.evict_prefix("icons/"), 0);

    // HeadlessAtlas delegates evict_prefix through PlatformAtlas.
    let headless = HeadlessAtlas::default();
    headless
        .get_or_insert_with(k_play_24.clone(), &mut build_tile)
        .unwrap();
    headless
        .get_or_insert_with(k_other.clone(), &mut build_tile)
        .unwrap();
    assert_eq!(headless.evict_prefix("icons/"), 1);
    assert!(!headless.contains(&k_play_24));
    assert!(headless.contains(&k_other));
}

#[gpui_kit::test]
fn icon_overlay_swap_and_clear_trigger_window_atlas_prefix_eviction(
    cx: &mut gpui_kit::TestAppContext,
) {
    let handle = IconOverlayHandle::default();
    let mut overlay = IconOverlayStore::default();
    overlay
        .insert_svg("icons/play.svg", CUSTOM_SVG.to_vec())
        .unwrap();

    let vcx = cx.add_empty_window();
    let evicted_on_swap = vcx.update(|_, cx| handle.swap(overlay, cx));
    assert_eq!(evicted_on_swap, 0);
    assert_eq!(handle.0.read().get("icons/play.svg"), Some(CUSTOM_SVG));

    let evicted_on_clear = vcx.update(|_, cx| handle.clear(cx));
    assert_eq!(evicted_on_clear, 0);
    assert!(handle.0.read().is_empty());
}
