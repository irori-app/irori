use super::*;

#[gpui_kit::test]
fn every_accent_reads_on_every_surface(cx: &mut TestAppContext) {
    use crate::style::ICON_CONTRAST;

    setup(cx);
    for accent in accents() {
        for mode in [ThemePreference::Dark, ThemePreference::Light] {
            cx.update(|cx| {
                set_accent(&SystemColors::accent(Some(accent)), cx);
                apply(&prefs(mode, ""), None, cx);
                let t = cx.theme();
                let label = format!("{accent:?} {:?}", t.mode);
                let check = |what: &str, fg, on: &[gpui_kit::Hsla], min: f32| {
                    for bg in on {
                        let ratio = contrast(fg, *bg);
                        assert!(ratio >= min - 0.01, "{label} {what}: {ratio:.2}");
                    }
                };
                let surfaces = [t.background, t.sidebar, t.secondary, t.popover];
                check("filled button", t.primary, &surfaces, ICON_CONTRAST);
                check("focus ring", t.ring, &surfaces, ICON_CONTRAST);
                check("caret", t.caret, &surfaces, ICON_CONTRAST);
                check("progress", t.progress_bar, &surfaces, ICON_CONTRAST);
                check("link", t.link, &surfaces, TEXT_CONTRAST);
                check("link hover", t.link_hover, &surfaces, TEXT_CONTRAST);
                check("link active", t.link_active, &surfaces, TEXT_CONTRAST);
                let fills = [t.primary, t.primary_hover, t.primary_active];
                check("button text", t.primary_foreground, &fills, TEXT_CONTRAST);
                check(
                    "sidebar badge",
                    t.sidebar_primary_foreground,
                    &[t.sidebar_primary],
                    TEXT_CONTRAST,
                );
                check(
                    "hover text",
                    t.accent_foreground,
                    &[t.accent],
                    TEXT_CONTRAST,
                );
                check(
                    "page text on hover",
                    t.foreground,
                    &[t.accent],
                    TEXT_CONTRAST,
                );
            });
        }
    }
}

#[gpui_kit::test]
fn sidebar_rows_read_with_every_accent_and_glass(cx: &mut TestAppContext) {
    use crate::glass::{Glass, chrome_surfaces};
    use crate::style::{ICON_CONTRAST, SidebarPalette};

    setup(cx);
    for accent in accents() {
        for mode in [ThemePreference::Dark, ThemePreference::Light] {
            cx.update(|cx| {
                set_accent(&SystemColors::accent(Some(accent)), cx);
                apply(&prefs(mode, ""), None, cx);
            });
            for glass in [
                Glass::Opaque,
                Glass::Subtle { blurred: true },
                Glass::Strong { blurred: false },
            ] {
                cx.update(|cx| cx.set_global(glass));
                cx.read(|cx| {
                    let theme = cx.theme();
                    let p = SidebarPalette::new(cx);
                    let lit = chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx);
                    for bg in lit {
                        let ratio = contrast(p.selected_icon, bg);
                        assert!(
                            ratio >= ICON_CONTRAST - 0.01,
                            "{accent:?} {glass:?}: {ratio:.2}"
                        );
                    }
                });
            }
        }
    }
}

#[gpui_kit::test]
fn turning_the_system_accent_off_brings_irori_back(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    let off = UiPrefs {
        system_accent: false,
        ..prefs(ThemePreference::Dark, "")
    };
    cx.update(|cx| apply(&off, None, cx));
    cx.read(|cx| {
        let own = file_color(DEFAULT_DARK, "primary.background");
        assert_eq!(cx.theme().primary, own);
    });
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().primary, gpui_kit::rgb(0x3584e4).into()));
}

/// Windows' default blue, with its shade for each mode.
fn windows_blue() -> SystemColors {
    let accent = |shades: [u32; 4]| desktop_accent::Accent {
        shades: shades.map(gpui_kit::rgb).to_vec(),
        selection: None,
    };
    SystemColors {
        light: Some(accent([0x0078d4, 0x005a9e, 0x004275, 0x001a68])),
        dark: Some(accent([0x0078d4, 0x429ce3, 0x76b9ed, 0x99ebff])),
        transparency: Some(true),
        ..SystemColors::default()
    }
}

#[gpui_kit::test]
fn each_mode_takes_the_systems_shade_for_it(cx: &mut TestAppContext) {
    setup(cx);
    let colors = windows_blue();
    cx.update(|cx| set_accent(&colors, cx));
    for (mode, accent) in [
        (ThemePreference::Light, &colors.light),
        (ThemePreference::Dark, &colors.dark),
    ] {
        cx.update(|cx| apply(&prefs(mode, ""), None, cx));
        let shades: Vec<gpui_kit::Hsla> = accent
            .as_ref()
            .unwrap()
            .shades
            .iter()
            .map(|c| (*c).into())
            .collect();
        cx.read(|cx| {
            let primary = cx.theme().primary;
            assert!(shades.contains(&primary), "{mode:?} {primary:?}");
        });
    }
}

fn use_system(colors: SystemColors, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| set_system(&colors, cx))
}

#[gpui_kit::test]
fn more_contrast_draws_borders_that_are_seen(cx: &mut TestAppContext) {
    setup(cx);
    for mode in [ThemePreference::Dark, ThemePreference::Light] {
        for name in ["", "Catppuccin Latte", "Tokyo Storm"] {
            use_system(SystemColors::default(), cx);
            let p = prefs(mode, name);
            cx.update(|cx| apply(&p, None, cx));
            let faint = cx.read(|cx| cx.theme().border);
            use_system(
                SystemColors {
                    more_contrast: true,
                    ..SystemColors::default()
                },
                cx,
            );
            cx.update(|cx| apply(&p, None, cx));
            cx.read(|cx| {
                let t = cx.theme();
                for (what, border) in [
                    ("border", t.border),
                    ("input", t.input),
                    ("sidebar", t.sidebar_border),
                    ("title bar", t.title_bar_border),
                ] {
                    for surface in [t.background, t.secondary, t.popover, t.sidebar] {
                        let ratio = contrast(border, surface);
                        assert!(ratio >= ICON_CONTRAST, "{name} {mode:?} {what}: {ratio}");
                    }
                }
                assert_ne!(t.border, faint, "{name} {mode:?}");
            });
        }
    }
}

fn night_sky() -> ContrastColors {
    let c = gpui_kit::rgb;
    ContrastColors {
        window: c(0x000000),
        window_text: c(0xffffff),
        highlight: c(0xd6b4fd),
        highlight_text: c(0x2b2b2b),
        hotlight: c(0x8080ff),
        gray_text: c(0xa6a6a6),
        button_face: c(0x000000),
        button_text: c(0xffffff),
    }
}

#[gpui_kit::test]
fn high_contrast_beats_every_theme_and_decides_the_mode(cx: &mut TestAppContext) {
    setup(cx);
    use_accent(0x3584e4, cx);
    let on = SystemColors {
        more_contrast: true,
        transparency: Some(false),
        high_contrast: Some(night_sky()),
        ..SystemColors::default()
    };
    assert!(use_system(on.clone(), cx));
    assert!(!use_system(on, cx), "nothing to change");
    for p in [
        prefs(ThemePreference::Light, ""),
        prefs(ThemePreference::Light, "Catppuccin Latte"),
    ] {
        cx.update(|cx| apply(&p, None, cx));
        cx.read(|cx| {
            let t = cx.theme();
            assert_eq!(t.theme_name().as_ref(), desktop_theme::HIGH_CONTRAST);
            assert!(t.mode.is_dark());
            assert_eq!(t.background, gpui_kit::rgb(0x000000).into());
            assert_eq!(t.primary, gpui_kit::rgb(0xd6b4fd).into());
            assert_eq!(t.border, gpui_kit::rgb(0xffffff).into());
        });
    }
    assert!(use_system(SystemColors::default(), cx));
    cx.update(|cx| apply(&prefs(ThemePreference::Light, "Catppuccin Latte"), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Catppuccin Latte"));
}

#[gpui_kit::test]
fn the_systems_transparency_switch_is_its_frost(cx: &mut TestAppContext) {
    setup(cx);
    assert!(!use_system(portal(0x3584e4), cx), "an accent asks nothing");
    cx.read(|cx| assert_eq!(desktop_frost(cx), None));
    for on in [false, true] {
        use_system(
            SystemColors {
                transparency: Some(on),
                ..SystemColors::default()
            },
            cx,
        );
        cx.read(|cx| assert_eq!(desktop_frost(cx), Some(Frost { on, opacity: None })));
    }
    // A followed desktop's own setting comes first.
    let frosted = Frost {
        on: true,
        opacity: Some(0xc2),
    };
    cx.update(|cx| {
        let mut themes = omarchy::themes(OMARCHY_DARK).unwrap();
        themes.frost = Some(frosted);
        set_desktop(Desktop::Omarchy, themes, cx);
    });
    cx.read(|cx| assert_eq!(desktop_frost(cx), Some(frosted)));
}

fn use_cosmic(is_dark: bool, cx: &mut TestAppContext) {
    let themes = cosmic::themes(&cosmic::test_fixtures::files(is_dark)).unwrap();
    cx.update(|cx| set_desktop(Desktop::Cosmic, themes, cx));
}

#[gpui_kit::test]
fn cosmic_is_the_default_and_decides_the_mode(cx: &mut TestAppContext) {
    setup(cx);
    use_cosmic(false, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "COSMIC Light");
        assert_eq!(followed_desktop(cx), Some(Desktop::Cosmic));
    });

    use_cosmic(true, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "COSMIC Dark"));
}

#[gpui_kit::test]
fn a_forced_mode_uses_cosmics_theme_for_it(cx: &mut TestAppContext) {
    setup(cx);
    use_cosmic(true, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Light, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "COSMIC Light"));
}

#[gpui_kit::test]
fn a_theme_the_user_picked_beats_cosmic(cx: &mut TestAppContext) {
    setup(cx);
    use_cosmic(true, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, "Tokyo Storm"), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Storm"));
}

fn use_kde(globals: &str, cx: &mut TestAppContext) {
    let themes = kde::themes(&kde::test_fixtures::files(globals)).unwrap();
    cx.update(|cx| set_desktop(Desktop::Kde, themes, cx));
}

#[gpui_kit::test]
fn kde_is_the_default_and_decides_the_mode(cx: &mut TestAppContext) {
    setup(cx);
    use_kde(kde::test_fixtures::LIGHT, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "KDE Plasma");
        assert!(!cx.theme().mode.is_dark());
        assert_eq!(followed_desktop(cx), Some(Desktop::Kde));
    });

    use_kde(kde::test_fixtures::DARK, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
    cx.read(|cx| assert!(cx.theme().mode.is_dark()));
}

#[gpui_kit::test]
fn a_new_kde_scheme_of_the_same_mode_shows_at_once(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::System, "");
    use_kde(kde::test_fixtures::DARK, cx);
    cx.update(|cx| apply(&p, None, cx));
    let before = cx.read(|cx| cx.theme().background);

    use_kde(
        &kde::test_fixtures::DARK.replace("20,22,24", "40,20,20"),
        cx,
    );
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_ne!(cx.theme().background, before));
}

#[gpui_kit::test]
fn a_forced_mode_kde_is_not_in_gets_irori(cx: &mut TestAppContext) {
    setup(cx);
    use_kde(kde::test_fixtures::LIGHT, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), DEFAULT_DARK));
}

#[gpui_kit::test]
fn a_theme_the_user_picked_beats_kde(cx: &mut TestAppContext) {
    setup(cx);
    use_kde(kde::test_fixtures::DARK, cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, "Tokyo Storm"), None, cx));
    cx.read(|cx| assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Storm"));
}

#[gpui_kit::test]
fn sidebar_rows_read_on_kde(cx: &mut TestAppContext) {
    use crate::style::{SidebarPalette, TEXT_CONTRAST, contrast};

    setup(cx);
    for scheme in [kde::test_fixtures::DARK, kde::test_fixtures::LIGHT] {
        use_kde(scheme, cx);
        cx.update(|cx| apply(&prefs(ThemePreference::System, ""), None, cx));
        cx.read(|cx| {
            let theme = cx.theme();
            let p = SidebarPalette::new(cx);
            assert!(contrast(p.text, theme.sidebar) >= TEXT_CONTRAST - 0.01);
            assert!(contrast(p.selected_text, theme.sidebar_accent) >= TEXT_CONTRAST - 0.01);
        });
    }
}

#[gpui_kit::test]
fn resizing_keeps_the_theme(cx: &mut TestAppContext) {
    setup(cx);
    let mut p = prefs(ThemePreference::Dark, "Tokyo Storm");
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().font_size, px(16.0 * DESKTOP_INTERFACE_SCALE));
    });
    p.font_size = 20.0;
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().theme_name().as_ref(), "Tokyo Storm");
        assert_eq!(cx.theme().font_size, px(20.0 * DESKTOP_INTERFACE_SCALE));
    });
}

#[test]
fn interface_sizes_step_within_their_bounds() {
    use SizeStep::*;
    assert_eq!(interface_size_step(16.0, Larger), 18.0);
    assert_eq!(interface_size_step(16.0, Smaller), 15.0);
    assert_eq!(interface_size_step(17.0, Larger), 18.0);
    assert_eq!(interface_size_step(17.0, Smaller), 16.0);
    assert_eq!(interface_size_step(24.0, Larger), 24.0);
    assert_eq!(interface_size_step(12.0, Smaller), 12.0);
    assert_eq!(interface_size_step(22.0, Reset), 16.0);
}

#[gpui_kit::test]
fn the_systems_text_size_scales_the_interface(cx: &mut TestAppContext) {
    setup(cx);
    let p = prefs(ThemePreference::Dark, "");
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().font_size, px(18.0));
        assert_eq!(cx.theme().notification.width, notification_width(18.0));
    });
    cx.update(|cx| set_text_scale(1.25, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().font_size, px(18.0 * 1.25));
        assert_eq!(
            cx.theme().notification.width,
            notification_width(18.0 * 1.25)
        );
    });
    cx.update(|cx| set_text_scale(1.5, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().font_size, px(18.0 * 1.5));
        assert_eq!(cx.theme().notification.width, px(560.0));
    });
    cx.update(|cx| set_zoom(Some(1.5), cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(36.0)));
    cx.update(|cx| set_zoom(None, cx));
    cx.update(|cx| set_text_scale(1.0, cx));
    cx.read(|cx| {
        assert_eq!(cx.theme().font_size, px(18.0));
        assert_eq!(cx.theme().notification.width, notification_width(18.0));
    });
}

#[gpui_kit::test]
fn zoom_scales_the_interface_size(cx: &mut TestAppContext) {
    setup(cx);
    let mut p = prefs(ThemePreference::Dark, "");
    cx.update(|cx| apply(&p, None, cx));
    // Desktop default 100% renders at 18 px; Big Picture 100% stays 16 px.
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(18.0)));
    cx.update(|cx| set_zoom(Some(1.0), cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(16.0)));
    cx.update(|cx| set_zoom(Some(1.5), cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(24.0)));
    p.font_size = 20.0;
    cx.update(|cx| apply(&p, None, cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(30.0)));
    cx.update(|cx| set_zoom(Some(1.0), cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(20.0)));
    cx.update(|cx| set_zoom(None, cx));
    cx.read(|cx| assert_eq!(cx.theme().font_size, px(22.5)));
}

#[gpui_kit::test]
fn sidebar_rows_read_in_every_theme_and_glass(cx: &mut TestAppContext) {
    use crate::glass::{Glass, chrome_surfaces};
    use crate::style::{ICON_CONTRAST, SidebarPalette, TEXT_CONTRAST, contrast};

    setup(cx);
    for (name, dark) in cx.read(theme_names) {
        let mode = if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
        cx.update(|cx| apply(&prefs(mode, &name), None, cx));
        for glass in [
            Glass::Opaque,
            Glass::Subtle { blurred: true },
            Glass::Strong { blurred: true },
            Glass::Subtle { blurred: false },
            Glass::Strong { blurred: false },
            Glass::Desktop { opacity: 0x60 },
            Glass::Desktop { opacity: 0xe6 },
        ] {
            cx.update(|cx| cx.set_global(glass));
            cx.read(|cx| {
                let theme = cx.theme();
                let p = SidebarPalette::new(cx);
                let idle = chrome_surfaces(&[theme.sidebar], cx);
                let lit = chrome_surfaces(&[theme.sidebar, theme.sidebar_accent], cx);
                let check = |what: &str, fg, on: &[gpui_kit::Hsla], min| {
                    for bg in on {
                        let ratio = contrast(fg, *bg);
                        assert!(ratio >= min - 0.01, "{name} {glass:?} {what}: {ratio:.2}");
                    }
                };
                check("text", p.text, &idle, TEXT_CONTRAST);
                check("icon", p.icon, &idle, ICON_CONTRAST);
                check("hovered icon", p.icon, &lit, ICON_CONTRAST);
                check("caption", p.caption, &idle, TEXT_CONTRAST);
                check("selected text", p.selected_text, &lit, TEXT_CONTRAST);
                check("selected icon", p.selected_icon, &lit, ICON_CONTRAST);
            });
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_modal_dim_never_reaches_gpui_kit(cx: &mut TestAppContext) {
    setup(cx);
    for (name, dark) in cx.read(theme_names) {
        let mode = if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        };
        cx.update(|cx| apply(&prefs(mode, &name), None, cx));
        // Anything left here dims the shadow margin around the window.
        cx.read(|cx| assert_eq!(cx.theme().overlay.a, 0., "{name}"));
        let dim = cx.read(|cx| cx.global::<ModalDim>().0);
        assert!(dim.a > 0., "{name} lost its dim");
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui_kit::test]
fn the_modal_dim_lasts_as_long_as_a_dialog_or_sheet(cx: &mut TestAppContext) {
    use gpui_kit::AppContext as _;
    use gpui_kit::component::WindowExt as _;

    setup(cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, ""), None, cx));
    let (handle, _) = cx.update(|cx| {
        gpui_kit::open_window(gpui_kit::WindowOptions::default(), cx, |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
        .expect("open test window")
    });
    let dim = |cx: &mut TestAppContext| {
        cx.update_window(handle, |_, window, cx| modal_dim(window, cx))
            .expect("window is open")
    };
    assert_eq!(dim(cx), None);

    cx.update_window(handle, |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog);
    })
    .expect("window is open");
    cx.run_until_parked();
    assert!(dim(cx).is_some(), "a dialog is open");
    cx.update_window(handle, |_, window, cx| window.close_dialog(cx))
        .expect("window is open");
    cx.run_until_parked();
    assert_eq!(dim(cx), None);

    cx.update_window(handle, |_, window, cx| {
        window.open_sheet(cx, |sheet, _, _| sheet);
    })
    .expect("window is open");
    cx.run_until_parked();
    assert!(dim(cx).is_some(), "a sheet is open");
}

#[gpui_kit::test]
fn status_colours_read_as_text_on_every_bundled_theme(cx: &mut TestAppContext) {
    setup(cx);
    for json in BUNDLED {
        for (name, dark) in family_members(json).members {
            cx.update(|cx| {
                let theme = if dark {
                    ThemePreference::Dark
                } else {
                    ThemePreference::Light
                };
                apply(&prefs(theme, &name), None, cx);
                let t = cx.theme();
                for (what, color, on_it) in [
                    ("warning", t.warning, t.warning_foreground),
                    ("danger", t.danger, t.danger_foreground),
                    ("info", t.info, t.info_foreground),
                    ("success", t.success, t.success_foreground),
                ] {
                    for surface in [t.background, t.popover] {
                        let alert = contrast(color, tint(surface, color));
                        assert!(alert >= 4.5, "{name} {what}: {alert}");
                    }
                    let filled = contrast(on_it, color);
                    assert!(filled >= 4.5, "{name} {what} filled: {filled}");
                }
            });
        }
    }
}

#[gpui_kit::test]
fn status_colours_that_read_stay_as_the_theme_has_them(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| {
        apply(&prefs(ThemePreference::Dark, DEFAULT_DARK), None, cx);
        assert_eq!(
            cx.theme().warning,
            file_color(DEFAULT_DARK, "warning.background")
        );
    });
}

#[test]
fn gpui_kits_unstyled_defaults_are_not_offered() {
    // Covered by `theme_names` filtering `is_default`; the bundled files
    // must not reuse those names either.
    for json in BUNDLED {
        for (name, _) in family_members(json).members {
            assert!(!name.starts_with("Default "), "{name}");
        }
    }
}

#[test]
fn hsla_to_hex6_strips_hash_and_alpha() {
    let mut translucent: Hsla = gpui_kit::rgb(0x2e9762).into();
    translucent.a = 0.35;
    let hex = hsla_to_hex6(translucent);
    assert_eq!(hex.len(), 6);
    assert!(!hex.starts_with('#'));
    assert!(hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')));
    assert_eq!(hex, "2E9762");

    let mut pure_black: Hsla = gpui_kit::rgb(0x000000).into();
    pure_black.a = 0.0;
    assert_eq!(hsla_to_hex6(pure_black), "000000");

    let mut pure_white: Hsla = gpui_kit::rgb(0xffffff).into();
    pure_white.a = 0.5;
    assert_eq!(hsla_to_hex6(pure_white), "FFFFFF");
}

#[gpui_kit::test]
fn theme_hud_colors_emit_six_digit_uppercase_hex(cx: &mut TestAppContext) {
    setup(cx);
    cx.update(|cx| apply(&prefs(ThemePreference::Dark, DEFAULT_DARK), None, cx));
    let colors = cx.read(|cx| theme_hud_colors(cx.theme()));

    let all = [
        &colors.background_color,
        &colors.text_color,
        &colors.gpu_color,
        &colors.cpu_color,
        &colors.vram_color,
        &colors.ram_color,
        &colors.engine_color,
        &colors.frametime_color,
        &colors.io_color,
        &colors.battery_color,
        &colors.accent_color,
    ];
    for hex in all {
        assert_eq!(hex.len(), 6, "expected 6 hex digits, got {hex}");
        assert!(!hex.starts_with('#'), "unexpected # prefix in {hex}");
        assert!(
            hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'A'..=b'F')),
            "expected uppercase hex in {hex}"
        );
    }
}

#[test]
fn windows_scrollbar_mode_reveals_on_hover_when_auto_hide_is_enabled() {
    use gpui_kit::component::scroll::ScrollbarMode;
    assert_eq!(windows_scrollbar_mode(true), ScrollbarMode::Hover);
    assert_eq!(windows_scrollbar_mode(false), ScrollbarMode::Always);
}
