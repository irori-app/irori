use super::*;
use crate::ui_tests::{open_root_window, setup};
use gpui_kit::px;
use gpui_kit::{TestAppContext, VisualTestContext, size};
use irori_services_emulation::InstalledTexturePack;

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let b = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    vcx.simulate_click(b.center(), Default::default());
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn textures_distinguish_installed_from_active_and_reflow(cx: &mut TestAppContext) {
    setup(cx);
    let (mut vcx, panel) = open_root_window(cx, 1440., 1000., |_, _| {
        let mut p = EmuTexturesPanel::new(GameId::new(irori_core::Runner::Emulation, "texture-ui"));
        p.load = LoadState::Ready(Box::new(TexturePackStatus {
            engine_id: "dolphin".into(),
            serial: Some("GIRA01".into()),
            target_dir: None,
            ini_enabled: false,
            available: vec![],
            installed: Some(InstalledTexturePack {
                id: "fixture".into(),
                name: "Local".into(),
                size_bytes: 10,
                sha1: None,
                source: "local".into(),
                installed_dir: PathBuf::from("Load/Textures/GIRA01"),
            }),
        }));
        p
    });
    for width in [1440., 960., 1920.] {
        vcx.simulate_resize(size(px(width), px(1280.)));
        vcx.run_until_parked();
        vcx.update(|w, cx| {
            w.refresh();
            w.draw(cx).clear(cx);
        });
        let remove = vcx.debug_bounds("tex-remove").unwrap();
        let archive = vcx.debug_bounds("tex-install-archive").unwrap();
        if width > 1000. {
            assert!(
                remove.right() < archive.left(),
                "Installed pack belongs to the left of local install"
            )
        } else {
            assert!(remove.bottom() < archive.top());
        }
        assert!(vcx.debug_bounds("tex-inactive").is_some());
        click(&mut vcx, "tex-remove");
        assert!(vcx.debug_bounds("tex-remove-confirm").is_some());
        click(&mut vcx, "tex-remove-cancel");
        assert!(!vcx.read(|cx| panel.read(cx).confirm_remove));
    }

    vcx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let LoadState::Ready(st) = &mut panel.load else {
                panic!("missing pack")
            };
            st.ini_enabled = true;
            panel.review_install(PathBuf::from("fixtures/replacement.zip"), window, cx);
            cx.notify();
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("tex-confirm-local").is_some());
    click(&mut vcx, "tex-cancel-local");
    assert!(vcx.debug_bounds("tex-active").is_some());
    assert!(vcx.debug_bounds("tex-inactive").is_none());
    assert!(vcx.read(|cx| panel.read(cx).busy_cancel.is_none()));
    let cancel = CancellationToken::new();
    vcx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.busy_cancel = Some(cancel.clone());
            panel.progress = Some(TextureInstallProgress {
                stage: TextureStage::Downloading,
                downloaded: 42,
                total: Some(100),
            });
            cx.notify();
        })
    });
    vcx.run_until_parked();
    click(&mut vcx, "tex-cancel");
    assert!(cancel.is_cancelled());
}
