use super::super::tests::{SETTINGS_LOCK, open_with_backend, start_backend, wait_for};
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext};
use irori_ui::models;
use std::sync::Arc;

#[gpui_kit::test]
fn menu_uses_the_active_pack_then_restores_the_original_aspect(cx: &mut TestAppContext) {
    let backend = start_backend();
    let _settings = SETTINGS_LOCK.write();
    let root = backend.packs.packs_root();
    std::fs::create_dir_all(root).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("example.quick")
        .rand_bytes(0)
        .tempdir_in(root)
        .unwrap();
    std::fs::write(
        dir.path().join("manifest.json"),
        r#"{"manifest_version":2,"id":"example.quick","name":"Quick","version":"1.0.0",
        "targets":["bigpicture"],"bigpicture":{"covers":{"shape":"square"}}}"#,
    )
    .unwrap();
    let (window, view) = open_with_backend(cx, backend.clone());
    let mut visual = VisualTestContext::from_window(window, cx);
    cx.simulate_keystrokes(window, "m");
    let original = backend.settings.app().ui.pack_slots.bigpicture_pack.clone();
    assert!(original.is_none());
    for active in [true, false] {
        let id = active.then(|| "example.quick".to_owned());
        backend
            .settings
            .update_app(|app| app.ui.pack_slots.bigpicture_pack = id.clone());
        cx.update_window(window, |_, w, cx| {
            models(cx).settings.clone().update(cx, |s, cx| {
                Arc::make_mut(&mut s.app).ui.pack_slots.bigpicture_pack = id;
                cx.notify();
            });
            view.update(cx, |v, cx| v.sync_packs_runtime(w, cx));
        })
        .unwrap();
        wait_for(cx, |cx| view.read(cx).look.pack.is_some() == active);
        let expected = if active {
            1.0
        } else {
            cx.read(|cx| view.read(cx).look.theme().covers.shape.ratio())
        };
        visual.update(|w, cx| w.draw(cx).clear(cx));
        let tile = visual.debug_bounds("bp-menu-cover-0").unwrap().size;
        let actual = f32::from(tile.height) / f32::from(tile.width);
        assert!(
            (actual - expected).abs() < 0.02,
            "active={active}, got {actual}, expected {expected}"
        );
    }
}
