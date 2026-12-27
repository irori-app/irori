use gpui_kit::{
    Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds, WindowOptions, px, size,
};

use super::*;

fn wait_for(vcx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..150 {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            let _ = w.draw(cx);
        });
        if vcx.debug_bounds(selector).is_some() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("missing {selector}");
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let button = vcx.debug_bounds(id).expect("button");
    vcx.simulate_click(button.center(), Modifiers::none());
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn local_catalog_review_cancel_and_approve_the_original_selection(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    crate::i18n::register();
    let (handle, dialog) = cx.update(|cx| {
        cx.set_reduce_motion(true);
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(540.), px(460.)),
                cx,
            ))),
            ..Default::default()
        };
        gpui_kit::open_window(opts, cx, |w, cx| cx.new(|cx| CatalogsDialog::new(w, cx)))
            .expect("window opens")
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.json");
    let sample = |id: &str| {
        serde_json::json!({
            "id": id, "name": id, "license":"MIT", "systems":["nes"],
            "sources":[{"type":"github","repo":"example/emu","assets":{"linux-x86_64":"^emu$"}}]
        })
    };
    let id = "custom-approval-test";
    let json = serde_json::json!([sample(id), sample("pcsx2"), sample(id)]);
    std::fs::write(&path, json.to_string()).unwrap();
    let open = |vcx: &mut VisualTestContext| {
        vcx.update(|w, cx| dialog.update(cx, |view, cx| view.import_json(w, cx)));
        vcx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        wait_for(vcx, "catalog-review-confirm");
        assert!(vcx.debug_bounds("catalog-review-skip-1").is_some());
        assert!(vcx.debug_bounds("catalog-review-skip-2").is_some());
        assert!(irori_engines::engine(id).is_none());
    };
    open(&mut vcx);
    click(&mut vcx, "catalog-review-cancel");
    wait_for(&mut vcx, "catalogs-dialog");
    assert!(irori_engines::engine(id).is_none());
    open(&mut vcx);
    std::fs::write(&path, sample("custom-replaced-file").to_string()).unwrap();
    click(&mut vcx, "catalog-review-confirm");
    wait_for(&mut vcx, "catalogs-dialog");
    assert!(irori_engines::engine(id).is_some());
    assert!(irori_engines::engine("custom-replaced-file").is_none());
    assert_eq!(irori_engines::engine("pcsx2").unwrap().name, "PCSX2");
    irori_engines::custom::remove(id).unwrap();
}

#[gpui_kit::test]
fn inline_error_for_unknown_catalog_system_allows_a_second_review(cx: &mut TestAppContext) {
    crate::ui_tests::setup(cx);
    crate::i18n::register();
    let (mut vcx, dialog) = crate::ui_tests::open_root_window(cx, 540., 460., CatalogsDialog::new);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catalog.json");
    for (system, selector) in [
        ("missing-console", "emulator-system-error"),
        ("nes", "catalog-review-confirm"),
    ] {
        let sample = serde_json::json!({
            "id": "custom-test-bad-system", "name": "Test", "license":"MIT", "systems":[system],
            "sources":[{"type":"github","repo":"example/emu","assets":{"linux-x86_64":"^emu$"}}]
        });
        std::fs::write(&path, sample.to_string()).unwrap();
        vcx.update(|w, cx| dialog.update(cx, |d, cx| d.import_json(w, cx)));
        vcx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        wait_for(&mut vcx, selector);
        assert!(irori_engines::engine("custom-test-bad-system").is_none());
    }
    assert!(vcx.debug_bounds("emulator-system-error").is_none());
    click(&mut vcx, "catalog-review-cancel");
    wait_for(&mut vcx, "catalogs-dialog");
    assert!(vcx.debug_bounds("emulator-system-error").is_none());
}
