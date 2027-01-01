use std::borrow::Cow;
use std::sync::Arc;

use gpui::{
    AtlasKey, BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges, ImageId, Path,
    PathBuilder, PlatformAtlas as _, Point, Quad, RenderImageParams, Scene, Size, block_on, point,
    px,
};
use gpui_wgpu::{WgpuAtlas, scene_has_drawable_paths, wgpu};

fn test_device_and_queue() -> anyhow::Result<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
    block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN | wgpu::Backends::GL,
            flags: wgpu::InstanceFlags::default(),
            backend_options: wgpu::BackendOptions::default(),
            memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
            display: None,
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .map_err(|error| anyhow::anyhow!("failed to request adapter: {error}"))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("vram_patches_test_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits())
                    .using_alignment(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Manual {
                    suballocated_device_memory_block_size: (4 * 1024 * 1024)..(16 * 1024 * 1024),
                },
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::disabled(),
            })
            .await
            .map_err(|error| anyhow::anyhow!("failed to request device: {error}"))?;
        Ok((Arc::new(device), Arc::new(queue)))
    })
}

fn make_image_key(image_id: usize) -> AtlasKey {
    AtlasKey::Image(RenderImageParams {
        image_id: ImageId(image_id),
        frame_index: 0,
    })
}

fn insert_tile(atlas: &WgpuAtlas, key: AtlasKey, width: i32, height: i32) -> gpui::AtlasTile {
    let size = Size {
        width: DevicePixels(width),
        height: DevicePixels(height),
    };
    let byte_count = (width as usize) * (height as usize) * 4;
    atlas
        .get_or_insert_with(key, &mut || {
            Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
        })
        .expect("allocation should succeed")
        .expect("callback returns Some")
}

#[test]
fn oversized_tiles_stay_isolated_and_free_immediately_on_remove() -> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

    let hero_key = make_image_key(1);
    let shot_key = make_image_key(2);
    let small_key_a = make_image_key(3);
    let small_key_b = make_image_key(4);

    let hero_tile = insert_tile(&atlas, hero_key.clone(), 1280, 413);
    let shot_tile = insert_tile(&atlas, shot_key.clone(), 1920, 620);
    let small_a = insert_tile(&atlas, small_key_a, 64, 64);
    let small_b = insert_tile(&atlas, small_key_b, 128, 128);

    // Small tiles must share a standard 1024x1024 page and never pack into oversized pages.
    assert_eq!(small_a.texture_id, small_b.texture_id);
    assert_ne!(hero_tile.texture_id, small_a.texture_id);
    assert_ne!(shot_tile.texture_id, small_a.texture_id);
    assert_ne!(hero_tile.texture_id, shot_tile.texture_id);

    // Oversized pages are sized tightly to the requested dimensions.
    assert_eq!(
        atlas.texture_dimensions(hero_tile.texture_id),
        Some((1280, 413))
    );
    assert_eq!(
        atlas.texture_dimensions(shot_tile.texture_id),
        Some((1920, 620))
    );
    assert_eq!(
        atlas.texture_dimensions(small_a.texture_id),
        Some((1024, 1024))
    );

    // Evicting oversized images drops their dedicated textures immediately while preserving small tiles.
    atlas.remove(&hero_key);
    atlas.remove(&shot_key);
    assert!(atlas.get_texture_info(hero_tile.texture_id).is_none());
    assert!(atlas.get_texture_info(shot_tile.texture_id).is_none());
    assert!(atlas.get_texture_info(small_a.texture_id).is_some());

    // Clearing the atlas (minimize / unconfigure) drops remaining pages cleanly.
    atlas.clear();
    assert!(atlas.get_texture_info(small_a.texture_id).is_none());
    Ok(())
}

#[test]
fn lazy_path_intermediate_predicate_skips_quad_only_and_empty_path_scenes() {
    let empty_scene = Scene::default();
    assert!(!scene_has_drawable_paths(&empty_scene));

    let bounds = Bounds {
        origin: Point {
            x: 0.0.into(),
            y: 0.0.into(),
        },
        size: Size {
            width: 32.0.into(),
            height: 32.0.into(),
        },
    };
    let mut quad_scene = Scene::default();
    quad_scene.insert_primitive(Quad {
        order: 0,
        border_style: BorderStyle::Solid,
        bounds,
        content_mask: ContentMask { bounds },
        background: gpui::red().into(),
        border_color: gpui::red(),
        corner_radii: Corners::default(),
        border_widths: Edges::default(),
    });
    quad_scene.finish();
    assert!(!scene_has_drawable_paths(&quad_scene));

    // A path with zero vertices does not require intermediate/MSAA targets.
    let mut empty_path_scene = Scene::default();
    let empty_path = Path::new(point(px(0.0), px(0.0))).scale(1.0);
    empty_path_scene.insert_primitive(empty_path);
    empty_path_scene.finish();
    assert!(!scene_has_drawable_paths(&empty_path_scene));

    // A path with triangulated vertices triggers lazy intermediate/MSAA allocation.
    let mut builder = PathBuilder::fill();
    builder.move_to(point(px(0.0), px(0.0)));
    builder.line_to(point(px(32.0), px(0.0)));
    builder.line_to(point(px(32.0), px(32.0)));
    builder.close();
    let built = builder.build().expect("path build should succeed");
    let mut scaled_path = built.scale(1.0);
    scaled_path.color = gpui::blue().into();
    scaled_path.content_mask = ContentMask { bounds };
    let mut path_scene = Scene::default();
    path_scene.insert_primitive(scaled_path);
    path_scene.finish();
    assert!(scene_has_drawable_paths(&path_scene));
}

#[cfg(all(target_os = "linux", feature = "test-support"))]
#[test]
fn magnified_image_samples_only_its_own_atlas_tile() -> anyhow::Result<()> {
    use gpui::{PlatformHeadlessRenderer, PolychromeSprite, size};
    use gpui_wgpu::WgpuHeadlessRenderer;

    let mut renderer = WgpuHeadlessRenderer::new()?;
    // Red neighbours around a black/white 2x2 tile, independent of atlas packing.
    let mut bgra = [[0u8, 0, 255, 255]; 16];
    for row in [1, 2] {
        bgra[row * 4 + 1] = [0, 0, 0, 255];
        bgra[row * 4 + 2] = [255; 4];
    }
    let square = |side| size(DevicePixels(side), DevicePixels(side));
    let mut tile = renderer
        .sprite_atlas()
        .get_or_insert_with(make_image_key(1), &mut || {
            Ok(Some((square(4), Cow::Borrowed(bgra.as_flattened()))))
        })?
        .expect("test image should be allocated");
    tile.bounds.origin.x += DevicePixels(1);
    tile.bounds.origin.y += DevicePixels(1);
    tile.bounds.size = square(2);
    let bounds = Bounds {
        origin: Point::default(),
        size: size(8.0.into(), 8.0.into()),
    };
    let mut scene = Scene::default();
    scene.insert_primitive(PolychromeSprite {
        order: 0,
        pad: 0,
        grayscale: false.into(),
        opacity: 1.,
        bounds,
        content_mask: ContentMask { bounds },
        corner_radii: Corners::default(),
        tile,
    });
    scene.finish();
    let image = renderer.render_scene_to_image(&scene, square(8))?;
    // The interior must retain its linear ramp, even on the top and bottom rows.
    for (x, gray) in [0, 0, 32, 96, 159, 223, 255, 255].into_iter().enumerate() {
        for y in 0..8 {
            let pixel = image.get_pixel(x as u32, y).0;
            assert!(
                pixel[..3].iter().all(|c| c.abs_diff(gray) <= 3) && pixel[3] == 255,
                "pixel ({x}, {y}) was {pixel:?}, expected gray {gray}"
            );
        }
    }
    Ok(())
}
