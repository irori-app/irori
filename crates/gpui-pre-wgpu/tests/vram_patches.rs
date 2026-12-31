use std::borrow::Cow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AtlasKey, AtlasTextureKind, BorderStyle, Bounds, ContentMask, Corners, DevicePixels, Edges,
    ImageId, Path, PathBuilder, PlatformAtlas as _, Point, Quad, RenderImageParams, Scene, Size,
    block_on, point, px,
};
use gpui_wgpu::{
    DeviceErrorState, FrameErrorAction, GpuErrorRecovery, MAX_SOFT_RESET_FAILURES, WgpuAtlas,
    scene_has_drawable_paths, wgpu,
};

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

#[test]
fn device_error_state_mark_device_lost_and_record_error_notify_observers() {
    let errors = Arc::new(DeviceErrorState::default());
    let sibling = Arc::clone(&errors);
    assert!(!errors.device_lost());
    assert!(!sibling.device_lost());

    let mut generation = 0;
    assert_eq!(errors.observe_error(&mut generation), None);
    errors.record_error("Out of Memory: In Device::create_texture".into());
    assert_eq!(
        errors.observe_error(&mut generation).as_deref(),
        Some("Out of Memory: In Device::create_texture")
    );
    assert_eq!(errors.observe_error(&mut generation), None);

    errors.mark_device_lost();
    assert!(errors.device_lost());
    assert!(sibling.device_lost());
}

#[test]
fn error_recovery_soft_resets_then_escalates_instead_of_looping() {
    let mut recovery = GpuErrorRecovery::default();
    for expected_count in 1..=MAX_SOFT_RESET_FAILURES {
        assert_eq!(
            recovery.on_frame_error(true),
            (expected_count, FrameErrorAction::SoftReset)
        );
    }
    assert_eq!(
        recovery.on_frame_error(true),
        (
            MAX_SOFT_RESET_FAILURES + 1,
            FrameErrorAction::EscalateToDeviceRecovery
        )
    );
    assert_eq!(
        recovery.on_frame_error(true),
        (
            MAX_SOFT_RESET_FAILURES + 2,
            FrameErrorAction::EscalateToDeviceRecovery
        )
    );
}

#[test]
fn error_recovery_stops_retrying_without_device_recovery() {
    let mut recovery = GpuErrorRecovery::default();
    for expected_count in 1..=MAX_SOFT_RESET_FAILURES {
        assert_eq!(
            recovery.on_frame_error(false),
            (expected_count, FrameErrorAction::SoftReset)
        );
    }
    assert_eq!(
        recovery.on_frame_error(false),
        (MAX_SOFT_RESET_FAILURES + 1, FrameErrorAction::StopRetrying)
    );
}

#[test]
fn error_recovery_resets_after_clean_frame_and_preserves_backoff_across_install() {
    let mut recovery = GpuErrorRecovery::default();
    let t0 = Instant::now();

    assert_eq!(
        recovery.on_frame_error(true),
        (1, FrameErrorAction::SoftReset)
    );
    assert_eq!(
        recovery.on_frame_error(true),
        (2, FrameErrorAction::SoftReset)
    );
    recovery.on_frame_succeeded();
    assert_eq!(
        recovery.on_frame_error(true),
        (1, FrameErrorAction::SoftReset)
    );

    recovery.record_recovery_attempt(t0);
    assert_eq!(recovery.consecutive_recoveries(), 1);
    assert_eq!(recovery.backoff_remaining(t0), Some(Duration::from_secs(1)));

    // Installing a fresh renderer clears the frame-error count while keeping backoff active
    // until a frame actually presents cleanly.
    recovery.on_recovery_installed();
    assert_eq!(recovery.consecutive_recoveries(), 1);
    assert_eq!(recovery.backoff_remaining(t0), Some(Duration::from_secs(1)));
    assert_eq!(
        recovery.on_frame_error(true),
        (1, FrameErrorAction::SoftReset)
    );

    recovery.on_frame_succeeded();
    assert_eq!(recovery.consecutive_recoveries(), 0);
    assert_eq!(recovery.backoff_remaining(t0), None);
}

#[test]
fn recovery_backoff_grows_exponentially_and_caps() {
    let mut recovery = GpuErrorRecovery::default();
    let mut now = Instant::now();
    assert_eq!(recovery.backoff_remaining(now), None);

    let expected = [
        Duration::from_secs(1),
        Duration::from_secs(2),
        Duration::from_secs(4),
        Duration::from_secs(5),
        Duration::from_secs(5),
        Duration::from_secs(5),
    ];
    for delay in expected {
        recovery.record_recovery_attempt(now);
        assert_eq!(recovery.backoff_remaining(now), Some(delay));
        assert_eq!(
            recovery.backoff_remaining(now + delay - Duration::from_millis(1)),
            Some(Duration::from_millis(1))
        );
        now += delay;
        assert_eq!(recovery.backoff_remaining(now), None);
    }
}

#[test]
fn failed_atlas_texture_creation_does_not_cache_invalid_texture_or_break_subsequent_inserts()
-> anyhow::Result<()> {
    let (device, queue) = test_device_and_queue()?;
    let errors = Arc::new(DeviceErrorState::default());
    let atlas = WgpuAtlas::new_with_errors(
        device.clone(),
        queue,
        wgpu::TextureFormat::Bgra8Unorm,
        Some(Arc::clone(&errors)),
    );

    // Raise max_texture_size above the real device limit so push_texture requests an invalid
    // extent and deterministically triggers a wgpu::Device::create_texture failure without
    // losing the device (mirroring non-fatal OutOfMemory on VRAM exhaustion).
    let oversized_width = device.limits().max_texture_dimension_2d + 1;
    atlas.set_max_texture_size_for_test(oversized_width);

    let failed_key = make_image_key(100);
    let failed_size = Size {
        width: DevicePixels(oversized_width as i32),
        height: DevicePixels(1),
    };
    let failed_bytes = vec![0u8; (oversized_width as usize) * 4];
    let result = atlas.get_or_insert_with(failed_key.clone(), &mut || {
        Ok(Some((failed_size, Cow::Borrowed(&failed_bytes))))
    });
    assert!(result.is_err(), "invalid atlas creation must return Err");
    assert!(!atlas.contains_key(&failed_key));
    assert_eq!(atlas.page_count(AtlasTextureKind::Polychrome), 0);

    // The create_texture failure is recorded for WgpuRenderer::draw, without cascading into
    // Queue::write_texture invalid-texture validation errors.
    let mut generation = 0;
    let recorded = errors
        .observe_error(&mut generation)
        .expect("create_texture failure should be recorded in DeviceErrorState");
    assert!(
        !recorded.contains("Queue::write_texture"),
        "unexpected cascading write_texture error: {recorded}"
    );

    // Subsequent valid tile insertion on the same atlas succeeds cleanly.
    let valid_tile = insert_tile(&atlas, make_image_key(101), 64, 64);
    assert!(atlas.get_texture_info(valid_tile.texture_id).is_some());
    assert_eq!(atlas.page_count(AtlasTextureKind::Polychrome), 1);
    assert_eq!(errors.observe_error(&mut generation), None);
    Ok(())
}
