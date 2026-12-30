use super::super::tests::ensure_catalog_test_paths;
use super::*;
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, Bounds, Modifiers, TestAppContext, VisualTestContext, WindowBounds,
    WindowOptions, px, size,
};
use irori_extensions::ExtensionStatus;
use irori_packs::PackManifest;

fn fixture() -> InstalledExtensionInfo {
    InstalledExtensionInfo{
        manifest:serde_json::from_value(serde_json::json!({"manifest_version":1,"id":"private.test","version":"1.0.2","api_version":"1","entry":"index.js","name":"Personal email","permissions":{"library_read":true,"hosts":["https://private.example.org"]}})).unwrap(),
        bundle_dir:"/home/private/account".into(),
        bundle_sha256:"privatehash".into(),
        grant:None,pending_upgrade:None,enabled:false,suppressed:false,auto_disabled:false,
        status:ExtensionStatus::GrantError("sensitive error path /home/private/token".into()),
    }
}

#[test]
fn diagnostic_ignores_user_content_even_inside_an_error() {
    let info = fixture();
    let data = extension_report(&info);
    let fields: serde_json::Value = serde_json::from_str(&data).unwrap();
    assert_eq!(fields["state"], "settings.addons.status.grant_error");
    assert_eq!(fields["requested_hosts"], 1);
    assert!(!data.contains("private") && !data.contains("sensitive") && !data.contains("Personal"));
    assert!(!data.contains('/') && !data.contains("token"));
}

#[gpui_kit::test]
fn installed_sheets_copy_only_safe_counters_and_close_without_applying(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let start = backend.settings.app().ui.pack_slots.clone();
    let m=PackManifest::parse_bytes(br#"{"manifest_version":2,"id":"private.theme","name":"Private pack","author":"Sensitive","version":"1.0.0","targets":["desktop"]}"#).unwrap();
    let installed = InstalledPack {
        manifest: m,
        dir: "/home/private/pack".into(),
    };
    for ext in [true, false] {
        // Keep the feedback toast from one copy outside the next hit test.
        let (handle, _) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(790.), px(720.)),
                    cx,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |w, cx| {
                let body = cx.new(|_| crate::catalog::CatalogBrowserView::default());
                cx.new(|cx| Root::new(body, w, cx))
            })
            .unwrap()
        });
        let mut vcx = VisualTestContext::from_window(handle, cx);
        vcx.update(|w, cx| {
            if ext {
                extension(fixture(), w, cx);
            } else {
                pack(&installed, w, cx);
            }
        });
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        assert!(vcx.debug_bounds("addon-details").is_some());
        let action = if ext {
            "addon-details-access"
        } else {
            "addon-details-apply"
        };
        assert!(vcx.debug_bounds(action).is_some());
        let copy = vcx.debug_bounds("addon-details-copy").unwrap();
        vcx.simulate_click(copy.center(), Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            let data = cx.read_from_clipboard().unwrap().text().unwrap();
            assert!(!data.contains("private") && !data.contains("Sensitive"));
            let fields: serde_json::Value = serde_json::from_str(&data).unwrap();
            assert_eq!(fields["kind"], if ext { "extension" } else { "pack" });
            w.close_dialog(cx);
        });
        vcx.run_until_parked();
    }
    assert_eq!(start, backend.settings.app().ui.pack_slots);
}

#[gpui_kit::test]
fn installed_thumbnail_appears_only_for_the_reviewed_revision(cx: &mut TestAppContext) {
    use irori_packs::share::{Desktop, Draft, Scope, Screen};
    cx.executor().allow_parking();
    ensure_catalog_test_paths();
    let backend = irori_services::Backend::start_for_tests(|_, _| vec![]).unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        irori_ui::init(backend.clone(), cx);
        crate::init(cx);
        cx.set_reduce_motion(true);
    });
    let temp = tempfile::tempdir().unwrap();
    let seed = irori_packs::ThemeSeed {
        mode: irori_packs::ThemeModePref::Dark,
        background: "#14141d".into(),
        surface: "#232331".into(),
        foreground: "#eeeeff".into(),
        accent: "#ff8940".into(),
        highlight: None,
    };
    let draft = Draft {
        name: "Evening".into(),
        scope: Scope::Both,
        desktop: Desktop::new(seed.clone()),
        screen: Screen::new(seed),
    };
    let review = draft.review(&[]).unwrap();
    let manifest = review.manifest();
    let dir = temp.path().join(&manifest.id);
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec(manifest).unwrap(),
    )
    .unwrap();
    std::fs::write(dir.join("preview.png"), review.preview().unwrap()).unwrap();
    let packs = irori_packs::PacksService::new(temp.path().to_path_buf());
    let installed = packs.inventory().get(&manifest.id).unwrap().clone();
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(WindowOptions::default(), cx, |w, cx| {
            let body = thumbnail::Thumbnail::preview(&installed, packs.clone(), w, cx);
            cx.new(|cx| Root::new(body, w, cx))
        })
        .unwrap()
    });
    let mut vcx = VisualTestContext::from_window(handle, cx);
    let drawn = |vcx: &mut VisualTestContext| {
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            let _ = w.draw(cx);
        });
        vcx.debug_bounds("addon-local-preview").is_some()
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !drawn(&mut vcx) {
        assert!(
            std::time::Instant::now() < deadline,
            "missing preview in installed pack"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    packs.invalidate_inventory();
    assert!(!drawn(&mut vcx));
}
