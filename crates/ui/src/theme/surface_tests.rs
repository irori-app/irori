use super::*;

fn surface_pack() -> crate::pack_theme::LoadedDesktopPack {
    let manifest = serde_json::json!({
        "manifest_version":2,"id":"example.scale","name":"Scale","version":"1.0.0",
        "targets":["desktop"],
        "desktop":{"geometry":{"typography_scale":1.25,"border_width":3.0},
                   "glass":{"opacity":0.6,"tint":"#448acb","blur_px":32.0}}
    });
    crate::pack_theme::LoadedDesktopPack {
        dir: Default::default(),
        discovered: Default::default(),
        is_dev: true,
        manifest: serde_json::from_value(manifest).unwrap(),
    }
}

#[gpui_kit::test]
fn pack_surface_scales_desktop_without_changing_tv_or_user_zoom(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        let mut ui = prefs(ThemePreference::Dark, "");
        let zoomed = |base: f32| px(base * DESKTOP_INTERFACE_SCALE);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(16.));
        crate::pack_theme::stage_active_pack(Some(surface_pack()), cx);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(20.));
        assert_eq!(crate::surface::panel_border(cx), px(3.));
        assert_eq!(crate::surface::panel_blur(cx), Some(32.));
        set_zoom(Some(1.), cx);
        assert_eq!(cx.theme().font_size, px(16.));
        assert_eq!(crate::surface::panel_border(cx), px(1.));
        set_zoom(None, cx);
        assert_eq!(cx.theme().font_size, zoomed(20.));
        set_text_scale(1.5, cx);
        assert_eq!(cx.theme().font_size, zoomed(30.));
        set_text_scale(1., cx);
        ui.font_size = 18.;
        ui.pack_layout.use_local("iroriUi.fontSize");
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(18.));
        crate::pack_theme::stage_active_pack(None, cx);
        apply(&ui, None, cx);
        assert_eq!(cx.theme().font_size, zoomed(18.));
        assert_eq!(crate::surface::panel_blur(cx), None);
    });
}

#[gpui_kit::test]
fn pack_surface_preserves_contrast_and_reduced_transparency(cx: &mut TestAppContext) {
    use crate::surface::{panel_blur, panel_border, panel_fill};
    setup(cx);
    cx.update(|cx| {
        let mut ui = prefs(ThemePreference::Dark, "");
        let mut pack = surface_pack();
        pack.manifest.controls = Some(irori_packs::DerivationControls {
            accent_from_game_art: true,
            ..Default::default()
        });
        crate::pack_theme::stage_active_pack(Some(pack), cx);
        assert!(crate::pack_theme::game_accent(&ui, cx).is_some());
        for mode in [ThemePreference::Dark, ThemePreference::Light] {
            ui.theme = mode;
            apply(&ui, None, cx);
            let t = cx.theme();
            let color = panel_fill(t.popover, cx);
            assert!(color.a >= 0.6 && color.a <= 1.);
            for bg in [gpui_kit::black(), gpui_kit::white()] {
                assert!(crate::style::contrast(bg.blend(color), t.popover_foreground) >= 4.5);
            }
        }
        ui.translucency = irori_core::settings::Translucency::Off;
        apply(&ui, None, cx);
        assert_eq!(panel_fill(cx.theme().popover.opacity(0.6), cx).a, 1.);
        assert_eq!(panel_blur(cx), None);
        ui.translucency = irori_core::settings::Translucency::Auto;
        cx.set_global(SystemLook {
            more_contrast: true,
            revision: 10,
            ..Default::default()
        });
        apply(&ui, None, cx);
        assert_eq!(panel_fill(cx.theme().popover.opacity(0.6), cx).a, 1.);
        assert_eq!(panel_border(cx), px(1.));
        assert!(crate::pack_theme::game_accent(&ui, cx).is_none());
        assert_eq!(cx.theme().font_size, px(16. * DESKTOP_INTERFACE_SCALE));
    });
}
