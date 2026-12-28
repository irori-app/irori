//! Drive Home through the live Big Screen view, including gamepad routing.
use super::*;
use crate::layout::HomeLayout;
use irori_ui::pack_theme::{load_installed_pack, media};
use irori_ui_bigpicture::pack_runtime::{ActiveBpPack, resolve_bp_pack_from_loaded};

fn mount(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    view: &Entity<BigPictureView>,
    layout: &str,
    density: &str,
    height: &str,
) {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("example.home");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        format!(
            r#"{{
        "manifest_version":2,"id":"example.home","name":"Home","version":"1.0.0",
        "targets":["bigpicture"],"bigpicture":{{
        "layout_preset":"{layout}","carousel_density":"{density}","spotlight_height":"{height}",
        "covers":{{"shape":"square","corners":"sharp","size":"medium","expand_focused_cover":true}},
        "focus":{{"scale":1.35,"style":"both","border_width_px":4}},
        "home":{{"version":1,"density":"small","hero":"small","rows":[
        {{"shelf":"collections"}},{{"shelf":"extensions"}},{{"shelf":"installed"}},{{"shelf":"continue_playing","hidden":true}}]}},
        "shelves":["installed"]}}
    }}"#
        ),
    )
    .unwrap();
    let loaded = media::prepare(
        load_installed_pack(root.path(), "example.home").unwrap(),
        true,
    );
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| {
            let resolved = resolve_bp_pack_from_loaded(
                &loaded,
                Colors::base(cx),
                &models(cx).settings.read(cx).app,
                &v.look.pack_overrides(),
                true,
                None,
            )
            .unwrap();
            // This synchronous fixture replaces the initial asynchronous inventory.
            // Reject that older completion just as a subsequent load would.
            v.packs.load_gen = v.packs.load_gen.wrapping_add(1);
            v.look.pack = Some(ActiveBpPack {
                loaded,
                is_trial: true,
                resolved,
            });
            v.refresh(cx);
            cx.notify();
        })
    })
    .unwrap();
    draw_window(cx, handle);
}

#[gpui_kit::test]
fn pack_home_geometry_reaches_draw_and_controller(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    for layout in HomeLayout::VISIBLE {
        mount(cx, handle, &view, layout.id(), "standard", "medium");
        cx.update_window(handle, |_, w, cx| {
            let v = view.read(cx);
            assert_eq!(v.look.layout(), layout);
            assert_eq!(v.look.effective_focus_style().scale, 1.35);
            assert_eq!(v.metrics(w).ratio, 1.);
            assert_eq!(v.rows.len(), 1);
            assert_eq!(v.shelves_expand_wide(), layout == HomeLayout::Shelves);
        })
        .unwrap();
        let title = focused_title(&view, cx);
        if matches!(layout, HomeLayout::Compact | HomeLayout::Crossbar) {
            cx.dispatch_action(handle, gamepad::Down);
            cx.dispatch_action(handle, gamepad::Up);
        } else {
            cx.dispatch_action(handle, gamepad::Right);
            cx.dispatch_action(handle, gamepad::Left);
        }
        draw_window(cx, handle);
        assert_eq!(focused_title(&view, cx), title, "{layout:?}");
    }
    for old in ["spotlight", "carousel", "new-layout"] {
        mount(cx, handle, &view, old, "standard", "medium");
        cx.read(|cx| assert_eq!(view.read(cx).look.layout(), HomeLayout::Cinema));
    }
}

#[gpui_kit::test]
fn pack_home_legacy_geometry_controls_change_current_layouts(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    let mut metrics = |name, density, height| {
        mount(cx, handle, &view, name, density, height);
        cx.update_window(handle, |_, w, cx| view.read(cx).metrics(w))
            .unwrap()
    };
    let dense = metrics("shelves", "compact", "medium");
    let roomy = metrics("shelves", "spacious", "medium");
    assert!(dense.tile < roomy.tile, "{dense:?} {roomy:?}");
    assert_eq!(dense.grid_cols, roomy.grid_cols);
    let low = metrics("cinema", "standard", "small").cinema();
    let high = metrics("cinema", "standard", "large").cinema();
    assert!(low.strip > high.strip, "{low:?} {high:?}");
}

#[gpui_kit::test]
fn pack_home_reserves_fixed_focus_space_and_reacts_to_local_overrides(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    mount(cx, handle, &view, "shelves", "compact", "large");
    for scale in [100, 175, 200] {
        set_bp_scale(cx, handle, scale);
        for shape in [Some("portrait"), None] {
            cx.update_window(handle, |_, _, cx| {
                models(cx).settings.clone().update(cx, |settings, cx| {
                    Arc::make_mut(&mut settings.app).big_picture.cover_shape =
                        shape.map(str::to_owned);
                    cx.notify();
                });
            })
            .unwrap();
            draw_window(cx, handle);
            let mut vcx = VisualTestContext::from_window(handle, cx);
            let bounds = vcx
                .debug_bounds("bp-focused-cover-slot")
                .expect("focused cover");
            cx.update_window(handle, |_, w, cx| {
                let v = view.read(cx);
                let m = v.metrics(w);
                assert_eq!(m.ratio, if shape.is_some() { 1.5 } else { 1.0 });
                let gap = crate::layout::TILE_GAP;
                let w_slot = bounds.size.width / w.rem_size() - gap;
                let h_slot = bounds.size.height / w.rem_size() - gap;
                assert!(
                    (h_slot / w_slot - m.ratio).abs() < 0.035,
                    "{bounds:?} at {scale}% {m:?}"
                );
                assert!(
                    bounds.bottom() <= irori_ui::style::visible_size(w).height,
                    "{bounds:?} at {scale}%"
                );
                assert!((w_slot - m.tile * crate::layout::FOCUS_SCALE).abs() < 0.15);
            })
            .unwrap();
        }
    }
}

#[gpui_kit::test]
fn pack_home_dock_preserves_rail_and_actions_at_large_zoom(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    for scale in [100, 150, 175, 200] {
        set_bp_scale(cx, handle, scale);
        mount(cx, handle, &view, "dock", "spacious", "large");
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let bounds = ["dock-shelf", "dock-header", "dock-strip", "dock-actions"]
            .map(|id| vcx.debug_bounds(id).unwrap());
        for pair in bounds.windows(2) {
            assert!(
                pair[0].bottom() <= pair[1].top() + px(1.),
                "{scale}% {bounds:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn pack_home_editor_preserves_inheritance_and_palette_invalidation(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    mount(cx, handle, &view, "dock", "compact", "medium");
    cx.update_window(handle, |_, _, cx| {
        view.update(cx, |v, cx| {
            let old = v.look.resolved_colors(None, cx);
            v.open_editor(cx);
            assert_eq!(v.look.layout(), HomeLayout::Dock);
            v.close_editor(cx);
            assert!(!v.look.layout_explicit);
            v.look.accent = Some(irori_ui_bigpicture::theme::Rgb([40, 255, 128]));
            let expected = v
                .look
                .pack
                .as_ref()
                .unwrap()
                .resolve_colors(&v.look.pack_overrides(), None, cx)
                .unwrap();
            assert_ne!(old.primary, expected.primary);
            assert_eq!(expected, v.look.resolved_colors(None, cx));
            v.look.accent = None;
            assert_eq!(old, v.look.resolved_colors(None, cx));
        });
    })
    .unwrap();
    cx.run_until_parked();
    mount(cx, handle, &view, "compact", "compact", "medium");
    cx.read(|cx| assert_eq!(view.read(cx).look.layout(), HomeLayout::Compact));
}

#[gpui_kit::test]
fn experimental_shelves_collapse_empty_groups_and_preserve_focus_on_reset(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 1280., 800., vec![]);
    mount(cx, handle, &view, "cinema", "standard", "medium");
    let title = focused_title(&view, cx);
    for enabled in [true, false] {
        cx.update_window(handle, |_, _, cx| {
            models(cx).settings.clone().update(cx, |s, cx| {
                Arc::make_mut(&mut s.app).ui.pack_layout.home_regions = enabled;
                cx.notify();
            });
        })
        .unwrap();
        draw_window(cx, handle);
        cx.read(|cx| {
            let v = view.read(cx);
            assert_eq!(
                v.look.effective_pack_shelves().unwrap().len(),
                if enabled { 3 } else { 1 }
            );
            assert!(!v.rows.is_empty());
            assert!(v.rows.iter().all(|r| !r.games.is_empty()));
        });
        cx.dispatch_action(handle, gamepad::Right);
        cx.dispatch_action(handle, gamepad::Left);
        draw_window(cx, handle);
        assert_eq!(focused_title(&view, cx), title);
    }
}

#[gpui_kit::test]
fn keyboard_back_hint_fits_at_handheld_zoom_and_closes(cx: &mut TestAppContext) {
    let (_dir, _power, handle, view) = open_at_size(cx, 960., 600., vec![]);
    for scale in [100, 150, 200] {
        set_bp_scale(cx, handle, scale);
        cx.update(|cx| {
            view.update(cx, |v, cx| {
                v.tab = Tab::Library;
                v.open_osk(cx);
            });
        });
        draw_window(cx, handle);
        let mut vcx = VisualTestContext::from_window(handle, cx);
        let close = vcx.debug_bounds("bp-osk-close-hint").unwrap();
        assert!(
            close.right() <= px(960.) && close.size.width > px(32.),
            "{scale}% {close:?}"
        );
        cx.dispatch_action(handle, gamepad::Back);
        draw_window(cx, handle);
        cx.read(|cx| assert!(view.read(cx).active_osk().is_none()));
    }
}
