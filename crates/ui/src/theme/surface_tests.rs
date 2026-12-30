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
        parts: None,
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
        ui.translucency = irori_settings_schema::settings::Translucency::Off;
        apply(&ui, None, cx);
        assert_eq!(panel_fill(cx.theme().popover.opacity(0.6), cx).a, 1.);
        assert_eq!(panel_blur(cx), None);
        ui.translucency = irori_settings_schema::settings::Translucency::Auto;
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

#[gpui_kit::test]
fn desktop_surfaces_are_independent_and_scoped(cx: &mut TestAppContext) {
    use crate::pack_theme::stage_active_pack;
    use crate::surface::{cover_edge, raised_fill};
    use gpui_kit::component::try_parse_color;
    setup(cx);
    cx.update(|cx| {
        let mut ui = prefs(ThemePreference::Dark, "");
        ui.pack_layout.surfaces = true;
        let mut pack = surface_pack();
        pack.manifest.desktop = Some(
            serde_json::from_value(serde_json::json!({
                "card":{"border":"#13adba88"}, "surfaces":{"panel":"#202338"}
            }))
            .unwrap(),
        );
        stage_active_pack(Some(pack.clone()), cx);
        apply(&ui, None, cx);
        let secondary = cx.theme().secondary;
        let expected = try_parse_color("#202338").unwrap();
        let edge = try_parse_color("#13adba88").unwrap();
        assert!(crate::style::contrast(raised_fill(cx), cx.theme().foreground) >= 4.5);
        assert_eq!(
            crate::appearance::hex(raised_fill(cx)),
            crate::appearance::hex(expected)
        );
        assert_eq!(cover_edge(cx), Some(edge));
        assert_eq!(crate::surface::grid_cover_edge(cx), edge);
        assert_ne!(raised_fill(cx), secondary);
        set_zoom(Some(1.5), cx);
        assert_eq!(raised_fill(cx), secondary);
        assert_eq!(cover_edge(cx), None);
        set_zoom(None, cx);
        assert_eq!(cover_edge(cx), Some(edge));
        ui.pack_layout.surfaces = false;
        apply(&ui, None, cx);
        assert_eq!(raised_fill(cx), secondary);
        assert_eq!(cover_edge(cx), None);
        ui.pack_layout.surfaces = true;
        let mut override_pack = pack.clone();
        override_pack
            .manifest
            .desktop
            .as_mut()
            .unwrap()
            .colors
            .insert("panel.background".into(), "#251324".into());
        stage_active_pack(Some(override_pack), cx);
        apply(&ui, None, cx);
        assert_eq!(
            crate::appearance::hex(raised_fill(cx)),
            crate::appearance::hex(try_parse_color("#251324").unwrap())
        );
        assert_eq!(cx.theme().secondary, secondary);
        pack.manifest
            .desktop
            .as_mut()
            .unwrap()
            .surfaces
            .as_mut()
            .unwrap()
            .panel = Some(crate::appearance::hex(cx.theme().foreground));
        stage_active_pack(Some(pack), cx);
        apply(&ui, None, cx);
        assert_eq!(raised_fill(cx), secondary, "illegible surface falls back");
        cx.set_global(SystemLook {
            more_contrast: true,
            revision: 8,
            ..Default::default()
        });
        apply(&ui, None, cx);
        assert_eq!(cover_edge(cx), None);
        stage_active_pack(None, cx);
        apply(&ui, None, cx);
        assert_eq!(cover_edge(cx), None);
        assert_eq!(raised_fill(cx), cx.theme().secondary);
    });
}

#[gpui_kit::test]
fn desktop_shortcuts_change_painted_tokens_and_yield_to_direct_colors(cx: &mut TestAppContext) {
    use crate::pack_theme::stage_active_pack;
    use serde_json::json;
    setup(cx);
    cx.update(|cx| {
        let mut pack = surface_pack();
        pack.manifest.seed = Some(
            serde_json::from_value(json!({
                "mode":"dark","background":"#121016","surface":"#1c1824",
                "foreground":"#f3effa","accent":"#ff8d55","highlight":"#ffac6e"
            }))
            .unwrap(),
        );
        let ui = prefs(ThemePreference::Dark, "");
        type Token = fn(&App) -> gpui_kit::Hsla;
        let cases: &[(&str, &str, &str, &str, Token)] = &[
            (
                "buttons",
                "primary_background",
                "primary.background",
                "#7aebc3",
                |cx| cx.theme().button_primary,
            ),
            (
                "buttons",
                "primary_foreground",
                "primary.foreground",
                "#502055",
                |cx| cx.theme().button_primary_foreground,
            ),
            (
                "buttons",
                "secondary_background",
                "secondary.background",
                "#763030",
                |cx| cx.theme().button_secondary,
            ),
            (
                "buttons",
                "secondary_foreground",
                "secondary.foreground",
                "#ffbd83",
                |cx| cx.theme().button_secondary_foreground,
            ),
            (
                "surfaces",
                "panel",
                "panel.background",
                "#384577",
                crate::surface::raised_fill,
            ),
            ("surfaces", "muted", "muted.background", "#294438", |cx| {
                cx.theme().muted
            }),
            (
                "surfaces",
                "popover",
                "popover.background",
                "#77503f",
                |cx| cx.theme().popover,
            ),
            ("surfaces", "border", "border", "#ffbf88", |cx| {
                cx.theme().border
            }),
            (
                "sidebar",
                "background",
                "sidebar.background",
                "#573648",
                |cx| cx.theme().sidebar,
            ),
            (
                "sidebar",
                "foreground",
                "sidebar.foreground",
                "#ffbb94",
                |cx| cx.theme().sidebar_foreground,
            ),
            ("sidebar", "border", "sidebar.border", "#73deb7", |cx| {
                cx.theme().sidebar_border
            }),
        ];
        for &(group, field, token, value, read) in cases {
            let mut render = |desktop| {
                pack.manifest.desktop = Some(serde_json::from_value(desktop).unwrap());
                stage_active_pack(Some(pack.clone()), cx);
                apply(&ui, None, cx);
                crate::appearance::hex(read(cx))
            };
            let original = render(json!({}));
            let edited = render(json!({(group):{(field):value}}));
            assert_ne!(original, edited, "desktop.{group}.{field}");
            let direct = render(json!({(group):{(field):value},"colors":{(token):original}}));
            assert_eq!(original, direct, "{token} must take precedence");
        }
        for (small, large) in [(0., 0.), (24., 32.)] {
            pack.manifest.desktop = Some(
                serde_json::from_value(json!({
                    "layout":{"corner_radius_scale":1.6},
                    "geometry":{"radius":small,"radius_lg":large}
                }))
                .unwrap(),
            );
            stage_active_pack(Some(pack.clone()), cx);
            apply(&ui, None, cx);
            assert_eq!(cx.theme().radius, px(small));
            assert_eq!(cx.theme().radius_lg, px(large));
        }
    });
}
