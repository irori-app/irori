use crate::{
    form::{FormTarget, SettingsForm},
    registry::FieldSection,
    ui_tests::open,
};
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext, VisualTestContext, px, size};
use irori_core::{GameId, Runner};

fn performance(cx: &mut TestAppContext, game: bool) -> (AnyWindowHandle, Entity<SettingsForm>) {
    open(cx, move |window, cx| {
        let target = if game {
            FormTarget::Game(GameId::new(Runner::Sideload, "monitor"))
        } else {
            FormTarget::Defaults
        };
        let mut form = SettingsForm::new(target, window, cx);
        form.set_sections(vec![FieldSection::Gpu, FieldSection::Performance], cx);
        form.set_subtab(Some(if game { "display-perf" } else { "performance" }), cx);
        form
    })
}

fn resize(vcx: &mut VisualTestContext, width: f32) {
    vcx.simulate_resize(size(px(width), px(1320.)));
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

#[gpui_kit::test]
fn performance_cache_presets_and_wayland_reflow(cx: &mut TestAppContext) {
    let (handle, _) = performance(cx, false);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    for width in [1440., 960., 1920.] {
        resize(&mut vcx, width);
        let cache = vcx.debug_bounds("row-iroriShaderCacheSize").unwrap();
        let wayland = vcx.debug_bounds("row-enableWineWayland").unwrap();
        let hdr = vcx
            .debug_bounds("row-enableHDR")
            .expect("HDR is discoverable beside Wayland");
        assert!(wayland.bottom() <= hdr.top());
        let choices = vcx
            .debug_bounds("shader-cache-sizes")
            .expect("select preset or custom size");
        assert!(choices.left() >= cache.left() && choices.right() <= cache.right());
        assert!(choices.bottom() <= cache.bottom() && cache.right() <= px(width));
        if width > 1000. {
            assert!(cache.right() < wayland.left());
        } else {
            assert!(cache.bottom() < wayland.top());
        }
    }
}

#[gpui_kit::test]
fn performance_pin_uses_the_inherited_game_value(cx: &mut TestAppContext) {
    let (handle, form) = performance(cx, true);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    resize(&mut vcx, 1440.);
    let cache = vcx.debug_bounds("row-iroriShaderCacheSize").unwrap();
    let pin = vcx
        .debug_bounds("pin-iroriShaderCacheSize")
        .expect("pin game value");
    assert!(pin.left() >= cache.left() && pin.right() <= cache.right());
    let before = vcx.read(|cx| form.read(cx).value("iroriShaderCacheSize").cloned());
    vcx.simulate_click(pin.center(), Default::default());
    vcx.run_until_parked();
    vcx.simulate_keystrokes("down enter");
    vcx.run_until_parked();
    vcx.read(|cx| {
        let f = form.read(cx);
        assert!(f.is_overridden(crate::registry::find("iroriShaderCacheSize").unwrap()));
        assert_eq!(f.value("iroriShaderCacheSize"), before.as_ref());
    });
}

#[gpui_kit::test]
fn performance_resume_hdr_enables_only_wayland(cx: &mut TestAppContext) {
    let (handle, form) = performance(cx, true);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    resize(&mut vcx, 1440.);
    assert!(vcx.debug_bounds("row-enableHDR").is_some());
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.write("enableWineWayland", false.into(), window, cx);
            f.write("enableHDR", true.into(), window, cx);
        })
    });
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert!(
            form.read(cx)
                .disabled_reason(crate::registry::find("enableHDR").unwrap())
                .is_some()
        )
    });
    let fix = vcx
        .debug_bounds("resolve-enableWineWayland")
        .expect("direct action for suspended HDR");
    vcx.simulate_click(fix.center(), Default::default());
    vcx.run_until_parked();
    vcx.read(|cx| {
        let f = form.read(cx);
        assert!(f.bool_value("enableWineWayland") && f.bool_value("enableHDR"));
    });
    assert!(vcx.debug_bounds("row-enableHDR").is_some());
    assert!(vcx.debug_bounds("resolve-enableWineWayland").is_none());
}

#[gpui_kit::test]
fn performance_custom_shader_cache_accepts_1024_rejects_1025_and_recovers(cx: &mut TestAppContext) {
    const CACHE: &str = "iroriShaderCacheSize";
    let (handle, form) = performance(cx, false);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    resize(&mut vcx, 1440.);
    let choose = |vcx: &mut VisualTestContext, keys: &str| {
        let button = vcx.debug_bounds("shader-cache-sizes").unwrap();
        vcx.simulate_click(button.center(), Default::default());
        vcx.run_until_parked();
        vcx.simulate_keystrokes(keys);
        vcx.run_until_parked();
    };
    choose(&mut vcx, "down down down down down enter");
    assert!(vcx.debug_bounds("shader-cache-custom").is_some());
    vcx.read(|cx| {
        assert_eq!(
            irori_ui::backend(cx).settings.app().game.shader_cache_size,
            irori_settings_schema::DEFAULT_SHADER_CACHE_GIB
        )
    });
    for (input, valid) in [("1024", true), ("1025", false)] {
        vcx.update(|window, cx| {
            form.update(cx, |f, cx| {
                f.texts[CACHE].update(cx, |s, cx| s.set_value(input, window, cx));
            })
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| form.update(cx, |f, cx| f.commit_text(CACHE, window, cx)));
        vcx.run_until_parked();
        vcx.read(|cx| {
            assert_eq!(form.read(cx).errors.contains_key(CACHE), !valid);
            assert_eq!(
                irori_ui::backend(cx).settings.app().game.shader_cache_size,
                1024
            );
        });
    }
    choose(&mut vcx, "down enter");
    vcx.read(|cx| {
        assert!(!form.read(cx).errors.contains_key(CACHE));
        assert_eq!(
            irori_ui::backend(cx).settings.app().game.shader_cache_size,
            0
        );
    });
    assert!(vcx.debug_bounds("shader-cache-custom").is_none());
    vcx.update(|window, cx| form.update(cx, |f, cx| f.write(CACHE, 13.into(), window, cx)));
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("shader-cache-custom").is_some());
}

#[gpui_kit::test]
fn performance_hybrid_gpu_preserves_nvapi_and_automatic_prime_constraints(cx: &mut TestAppContext) {
    use irori_runtime::graphics::{GpuAdapter, HostGraphics};
    let (handle, form) = performance(cx, true);
    let mut vcx = VisualTestContext::from_window(handle, cx);
    resize(&mut vcx, 1440.);
    // Both real probes run on the backend executor. Wait for both before
    // installing the test adapters so they cannot replace the fixture later.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while vcx.read(|cx| {
        let f = form.read(cx);
        f.graphics.is_none() || f.gamemode_available.is_none()
    }) {
        assert!(
            std::time::Instant::now() < deadline,
            "host probes did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
        vcx.run_until_parked();
    }
    let integrated = "0000:00:02.0";
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.graphics = Some(
                HostGraphics {
                    adapters: vec![
                        GpuAdapter {
                            slot: integrated.into(),
                            vendor: 0x8086,
                            driver: "i915".into(),
                            ..Default::default()
                        },
                        GpuAdapter {
                            slot: "0000:01:00.0".into(),
                            vendor: 0x10de,
                            driver: "nvidia".into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }
                .into(),
            );
            f.gamemode_available = Some(true);
            f.write("autoInstallDxvkNvapi", true.into(), window, cx);
        })
    });
    vcx.run_until_parked();
    let gpu = vcx.debug_bounds("row-iroriGpu").unwrap();
    let prime = vcx.debug_bounds("row-nvidiaPrime").unwrap();
    let nvapi = vcx.debug_bounds("row-autoInstallDxvkNvapi").unwrap();
    let reflex = vcx.debug_bounds("row-iroriNvidiaReflex").unwrap();
    assert!(prime.bottom() <= nvapi.top() && nvapi.bottom() <= reflex.top());
    let mode = vcx.debug_bounds("row-useGameMode").unwrap();
    assert!(
        gpu.bottom() <= prime.top()
            && prime.bottom() <= reflex.top()
            && reflex.bottom() <= mode.top()
    );
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.write("iroriGpu", integrated.into(), window, cx);
            f.write("iroriNvidiaReflex", true.into(), window, cx);
            f.write("autoInstallDxvkNvapi", false.into(), window, cx);
            f.write("useGameMode", true.into(), window, cx);
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-nvidiaPrime").is_none());
    assert!(vcx.debug_bounds("row-iroriNvidiaReflex").is_none());
    assert!(vcx.debug_bounds("row-autoInstallDxvkNvapi").is_some());
    vcx.read(|cx| {
        let f = form.read(cx);
        assert!(f.bool_value("useGameMode"));
        assert_eq!(f.string_value("iroriGpu"), integrated);
        assert!(
            f.disabled_reason(crate::registry::find("iroriNvidiaReflex").unwrap())
                .is_some()
        );
    });
    vcx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.write("autoInstallDxvkNvapi", true.into(), window, cx)
        })
    });
    vcx.run_until_parked();
    assert!(vcx.debug_bounds("row-iroriNvidiaReflex").is_some());
    vcx.read(|cx| assert!(form.read(cx).bool_value("iroriNvidiaReflex")));
}
