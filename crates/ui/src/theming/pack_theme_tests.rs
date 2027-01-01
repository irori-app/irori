use std::path::PathBuf;

use gpui_kit::TestAppContext;
use gpui_kit::component::ActiveTheme as _;
use irori_packs::{
    DesktopPackConfig, DiscoveredAssets, PackManifest, ValidationProfile, WallpaperSpec,
};
use irori_settings_schema::{LibraryBackground, PackSlotsPrefs, ThemePreference, UiPrefs};

use super::*;

fn sample_pack(id: &str, wallpaper: Option<WallpaperSpec>, is_dev: bool) -> LoadedDesktopPack {
    let manifest_json = format!(
        r##"{{
            "manifest_version": 2,
            "id": "{id}",
            "name": "Ember Dusk",
            "version": "1.0.0",
            "seed": {{
                "mode": "dark",
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c",
                "highlight": "#ff8e53"
            }}
        }}"##
    );
    let mut manifest = PackManifest::parse_bytes_with_profile(
        manifest_json.as_bytes(),
        ValidationProfile::LocalDraft,
        Some(id),
        None,
    )
    .expect("valid test pack manifest");
    if let Some(wp) = wallpaper {
        manifest.desktop = Some(DesktopPackConfig {
            wallpaper: Some(wp),
            ..DesktopPackConfig::default()
        });
    }
    LoadedDesktopPack {
        dir: PathBuf::from("/tmp/test-pack"),
        manifest,
        discovered: DiscoveredAssets::default(),
        parts: None,
        is_dev,
    }
}

#[gpui_kit::test]
fn desktop_pack_applies_vivaldi_tokens_and_respects_user_overrides_and_fallback(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
    });

    // 1. Legacy theme_name works when no pack slot is set.
    let legacy_prefs = UiPrefs {
        theme: ThemePreference::Dark,
        theme_name: "Catppuccin Mocha".into(),
        ..UiPrefs::default()
    };
    cx.update(|cx| crate::theme::apply(&legacy_prefs, None, cx));
    let catppuccin_bg = cx.read(|cx| cx.theme().background);

    // 2. Active desktop pack matching `primary_pack` (or `desktop_pack`) overrides legacy `theme_name`.
    let pack = sample_pack(
        "community.ember-dusk",
        Some(WallpaperSpec::Gradient {
            stops: vec!["#121016".into(), "#1c1824".into(), "#2b1d2e".into()],
            angle: 135,
        }),
        false,
    );
    cx.update(|cx| set_active_pack(Some(pack), cx));

    let pack_prefs = UiPrefs {
        theme: ThemePreference::Dark,
        theme_name: "Catppuccin Mocha".into(),
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.ember-dusk".into()),
            ..PackSlotsPrefs::default()
        },
        ..UiPrefs::default()
    };
    cx.update(|cx| crate::theme::apply(&pack_prefs, None, cx));
    let pack_bg = cx.read(|cx| cx.theme().background);
    let pack_primary = cx.read(|cx| cx.theme().primary);
    assert_ne!(pack_bg, catppuccin_bg, "pack background must apply");
    assert!(matches!(
        cx.read(active_backdrop),
        Some(ResolvedDesktopBackdrop::Gradient { stops, angle: 135, weight })
            if stops.len() == 3 && weight > 0.0
    ));

    // 3. Explicit user `accent_color` and `font_family` override the active pack.
    let installed_other_font = cx
        .update(crate::theme::font_names)
        .iter()
        .find(|n| n.as_ref() != crate::theme::FONT_FAMILY)
        .cloned();
    let overridden = UiPrefs {
        accent_color: "#22d3ee".into(),
        font_family: installed_other_font
            .as_ref()
            .map(|s| s.to_string())
            .unwrap_or_default(),
        ..pack_prefs.clone()
    };
    cx.update(|cx| crate::theme::apply(&overridden, None, cx));
    assert_ne!(
        cx.read(|cx| cx.theme().primary),
        pack_primary,
        "explicit UiPrefs::accent_color must override pack accent"
    );
    if let Some(other) = installed_other_font {
        assert_eq!(cx.read(|cx| cx.theme().font_family.clone()), other);
    }

    // 4. `desktop_pack` taking a different id falls back cleanly to legacy `theme_name` when not loaded.
    let fallback_prefs = UiPrefs {
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("community.ember-dusk".into()),
            desktop_pack: Some("community.missing-pack".into()),
            ..PackSlotsPrefs::default()
        },
        ..pack_prefs
    };
    cx.update(|cx| crate::theme::apply(&fallback_prefs, None, cx));
    assert_eq!(
        cx.read(|cx| cx.theme().background),
        catppuccin_bg,
        "unloaded desktop_pack must fall back to legacy theme_name"
    );
    assert!(cx.read(active_backdrop).is_none());
}

#[test]
fn backdrop_resolver_handles_solid_gradient_image_game_art_and_legibility() {
    let bg = try_parse_color("#121016").unwrap();
    let fg = try_parse_color("#f3effa").unwrap();
    let muted = try_parse_color("#b6adc8").unwrap();
    let inks = [fg, muted];
    let prefs = UiPrefs::default();

    // Solid color
    let solid_pack = sample_pack(
        "local.solid",
        Some(WallpaperSpec::Solid {
            color: Some("#181420".into()),
        }),
        true,
    );
    let solid = resolve_desktop_backdrop(
        &solid_pack,
        &BackdropInputs {
            bg,
            inks: &inks,
            image_tones: None,
            prefs: &prefs,
            reduce_transparency: false,
        },
    );
    assert_eq!(
        solid,
        ResolvedDesktopBackdrop::Solid {
            color: try_parse_color("#181420").unwrap()
        }
    );

    // Multi-stop gradient (2..=8 stops valid; 1 or 9 stops fall back to solid)
    let grad_pack = sample_pack(
        "local.grad",
        Some(WallpaperSpec::Gradient {
            stops: vec!["#121016".into(), "#1b1428".into(), "#2c1c3d".into()],
            angle: 90,
        }),
        true,
    );
    let grad = resolve_desktop_backdrop(
        &grad_pack,
        &BackdropInputs {
            bg,
            inks: &inks,
            image_tones: None,
            prefs: &prefs,
            reduce_transparency: false,
        },
    );
    match grad {
        ResolvedDesktopBackdrop::Gradient {
            stops,
            angle,
            weight,
        } => {
            assert_eq!(stops.len(), 3);
            assert_eq!(angle, 90);
            assert!(weight > 0.0 && weight <= 1.0);
        }
        other => panic!("expected gradient backdrop, got {other:?}"),
    }

    let bad_grad_pack = sample_pack(
        "local.bad-grad",
        Some(WallpaperSpec::Gradient {
            stops: vec!["#111111".into(); 9],
            angle: 180,
        }),
        true,
    );
    assert!(matches!(
        resolve_desktop_backdrop(
            &bad_grad_pack,
            &BackdropInputs {
                bg,
                inks: &inks,
                image_tones: None,
                prefs: &prefs,
                reduce_transparency: false,
            },
        ),
        ResolvedDesktopBackdrop::Solid { .. }
    ));

    // Static wallpaper image clamps bright image tones via strongest_legible_weight and rejects traversal
    let img_pack = sample_pack(
        "local.img",
        Some(WallpaperSpec::Image {
            path: "wallpaper.webp".into(),
            fit: Some("cover".into()),
            blur_px: Some(12.0),
            opacity: Some(1.0),
            dim: Some(0.2),
        }),
        true,
    );
    let bright_img = resolve_desktop_backdrop(
        &img_pack,
        &BackdropInputs {
            bg,
            inks: &inks,
            image_tones: Some([[240, 240, 240], [255, 255, 255]]),
            prefs: &prefs,
            reduce_transparency: false,
        },
    );
    match bright_img {
        ResolvedDesktopBackdrop::Image {
            path, weight, dim, ..
        } => {
            assert_eq!(path, PathBuf::from("/tmp/test-pack/wallpaper.webp"));
            assert!((dim - 0.2).abs() < 1e-6);
            assert!(
                weight < 0.5,
                "bright wallpaper over dark theme must be clamped by strongest_legible_weight, got {weight}"
            );
        }
        other => panic!("expected image backdrop, got {other:?}"),
    }

    let traversal_pack = sample_pack(
        "local.escape",
        Some(WallpaperSpec::Image {
            path: "../../etc/passwd".into(),
            fit: None,
            blur_px: None,
            opacity: None,
            dim: None,
        }),
        true,
    );
    assert!(matches!(
        resolve_desktop_backdrop(
            &traversal_pack,
            &BackdropInputs {
                bg,
                inks: &inks,
                image_tones: None,
                prefs: &prefs,
                reduce_transparency: false,
            },
        ),
        ResolvedDesktopBackdrop::Solid { .. }
    ));

    // GameArt mode
    let game_art_pack = sample_pack(
        "local.art",
        Some(WallpaperSpec::GameArt {
            blur_px: Some(20.0),
            dim: Some(0.5),
        }),
        true,
    );
    assert_eq!(
        resolve_desktop_backdrop(
            &game_art_pack,
            &BackdropInputs {
                bg,
                inks: &inks,
                image_tones: None,
                prefs: &prefs,
                reduce_transparency: false,
            },
        ),
        ResolvedDesktopBackdrop::GameArt {
            blur_px: 20.0,
            dim: 0.5,
        }
    );

    // reduce_transparency collapses any pack backdrop to solid theme background
    assert_eq!(
        resolve_desktop_backdrop(
            &img_pack,
            &BackdropInputs {
                bg,
                inks: &inks,
                image_tones: None,
                prefs: &prefs,
                reduce_transparency: true,
            },
        ),
        ResolvedDesktopBackdrop::Solid { color: bg }
    );

    // Explicit user Picture override wins over pack wallpaper
    let user_pic_prefs = UiPrefs {
        library_background: LibraryBackground::Picture,
        library_background_picture: "/home/user/bg.png".into(),
        ..UiPrefs::default()
    };
    assert!(matches!(
        resolve_desktop_backdrop(
            &solid_pack,
            &BackdropInputs {
                bg,
                inks: &inks,
                image_tones: None,
                prefs: &user_pic_prefs,
                reduce_transparency: false,
            },
        ),
        ResolvedDesktopBackdrop::Image { path, .. } if path == Path::new("/home/user/bg.png")
    ));

    // User LibraryBackgroundBlur preference controls GameArt wallpaper when pack omits blur_px.
    let auto_blur_pack = sample_pack(
        "community.gameart-auto",
        Some(WallpaperSpec::GameArt {
            blur_px: None,
            dim: Some(0.3),
        }),
        false,
    );
    for (pref, expected) in [
        (irori_settings_schema::LibraryBackgroundBlur::Sharp, 0.0),
        (irori_settings_schema::LibraryBackgroundBlur::Standard, 16.0),
        (irori_settings_schema::LibraryBackgroundBlur::Soft, 32.0),
    ] {
        let p = UiPrefs {
            library_background_blur: pref,
            ..UiPrefs::default()
        };
        assert_eq!(
            resolve_desktop_backdrop(
                &auto_blur_pack,
                &BackdropInputs {
                    bg,
                    inks: &inks,
                    image_tones: None,
                    prefs: &p,
                    reduce_transparency: false,
                },
            ),
            ResolvedDesktopBackdrop::GameArt {
                blur_px: expected,
                dim: 0.3,
            }
        );
    }
}

#[gpui_kit::test]
fn safe_mode_suppression_clears_pack_slots_and_dev_pack(cx: &mut TestAppContext) {
    let dir = Box::leak(Box::new(tempfile::tempdir().expect("tempdir")));
    let _ = irori_core::Paths::init(irori_core::Paths::under(dir.path()));
    let backend =
        irori_services::Backend::start_for_tests(|_, _| vec![]).expect("isolated backend");

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::state::AppState::install(backend.clone(), cx);
        crate::theme::install(cx);
        set_active_pack(Some(sample_pack("local.dev", None, true)), cx);
    });

    let prefs = UiPrefs {
        theme: ThemePreference::Dark,
        pack_slots: PackSlotsPrefs {
            primary_pack: Some("local.dev".into()),
            ..PackSlotsPrefs::default()
        },
        ..UiPrefs::default()
    };
    cx.update(|cx| crate::theme::apply(&prefs, None, cx));
    let pack_bg = cx.read(|cx| cx.theme().background);

    // Suppress addons (as `--safe-mode` / crash recovery does): pack must be ignored.
    backend.ext_host.set_suppressed(true);
    cx.update(|cx| crate::theme::apply(&prefs, None, cx));
    assert!(cx.read(active_backdrop).is_none());
    let safe_bg = cx.read(|cx| cx.theme().background);
    assert_ne!(
        safe_bg, pack_bg,
        "safe mode must suppress active pack colors"
    );
}

#[gpui_kit::test]
fn pack_layout_card_geometry_respects_local_choice_and_motion(cx: &mut TestAppContext) {
    use irori_settings_schema::settings::{CoverHover, PackLayoutPrefs};
    let mut pack = sample_pack("community.layout", None, true);
    pack.manifest.desktop = Some(
        serde_json::from_value(serde_json::json!({"card":{"radius":18,"hover_lift":6}})).unwrap(),
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(false);
        stage_active_pack(Some(pack), cx);
        let mut prefs = UiPrefs::default();
        assert_eq!(cover_geometry(&prefs, cx), (gpui_kit::px(18.), 6.));
        prefs.cover_hover = CoverHover::Outline;
        assert_eq!(cover_geometry(&prefs, cx).1, 0.);
        prefs.cover_hover = CoverHover::Lift;
        cx.set_reduce_motion(true);
        assert_eq!(cover_geometry(&prefs, cx).1, 0.);
        prefs.pack_layout = PackLayoutPrefs::default();
        assert_eq!(active_layout(&prefs, cx), DesktopLayout::default());
        assert_eq!(requested_layout(&prefs, cx).lift, Some(6.));
    });
}

#[gpui_kit::test]
fn hero_media_honors_local_opt_out(cx: &mut TestAppContext) {
    let mut pack = sample_pack("example.hero", None, true);
    pack.manifest.desktop = Some(
        serde_json::from_value(serde_json::json!({
            "hero":{"backdrop":"blurred","dim":0.36,"fit":"contain","blur_px":32},
            "layout":{"hero_backdrop":"none"}
        }))
        .unwrap(),
    );
    cx.update(|cx| {
        stage_active_pack(Some(pack), cx);
        let mut ui = UiPrefs::default();
        let h = media::hero(&ui, cx);
        assert_eq!(h.fit, media::Fit::Contain);
        assert_eq!(h.blur, Some(crate::art::AmbientBlur::Soft));
        assert_eq!(h.dim, 0.36);
        assert!(!h.hidden);
        ui.pack_layout.use_local("iroriUi.heroBannerStrength");
        assert_eq!(media::hero(&ui, cx), media::Hero::default());
    });
}

#[gpui_kit::test]
fn pack_typeface_follows_two_slots_without_leaking_into_local_choices(cx: &mut TestAppContext) {
    use irori_packs::typeface::Status;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        let mut pack = sample_pack("community.font", None, false);
        pack.manifest.desktop = Some(DesktopPackConfig {
            font: Some("mono".into()),
            ..Default::default()
        });
        pack.manifest.bigpicture = Some(irori_packs::BigPicturePackConfig {
            font: Some("system".into()),
            ..Default::default()
        });
        let mut prefs = UiPrefs::default();
        prefs.pack_slots.primary_pack = Some(pack.manifest.id.clone());
        let desktop = media::prepare(pack.clone(), false);
        let tv = media::prepare(pack.clone(), true);
        stage_prepared_pack(Some(desktop.clone()), cx);
        fonts::apply(Some(&tv), true, cx);
        assert_eq!(
            fonts::family(&prefs, false, cx).as_deref(),
            Some(crate::theme::MONO_FONT_FAMILY)
        );
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::MONO_FONT_FAMILY);
        assert_eq!(fonts::family(&prefs, true, cx).unwrap(), ".SystemUIFont");
        prefs.pack_layout.font = false;
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::FONT_FAMILY);
        assert!(fonts::family(&prefs, true, cx).is_none());
        prefs.font_family = crate::theme::FONT_FAMILY.into();
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::FONT_FAMILY);
        prefs.pack_layout.font = true;
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::MONO_FONT_FAMILY);
        assert_eq!(prefs.font_family, crate::theme::FONT_FAMILY);
        prefs.font_family.clear();
        prefs.pack_slots.desktop_pack = Some(PackSlotsPrefs::BUILTIN.into());
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::FONT_FAMILY);
        prefs.pack_slots.desktop_pack = None;
        pack.manifest.desktop.as_mut().unwrap().font = Some("Missing face".into());
        stage_prepared_pack(Some(media::prepare(pack, false)), cx);
        assert_eq!(fonts::status(cx, false), Some(&Status::Unavailable));
        stage_prepared_pack(Some(desktop), cx);
        crate::theme::apply(&prefs, None, cx);
        assert_eq!(cx.theme().font_family, crate::theme::MONO_FONT_FAMILY);
        stage_prepared_pack(None, cx);
        fonts::apply(None, true, cx);
        crate::theme::apply(&prefs, None, cx);
        assert!(fonts::status(cx, true).is_none());
        assert_eq!(cx.theme().font_family, crate::theme::FONT_FAMILY);
    });
}

#[gpui_kit::test]
fn game_accent_is_local_and_yields_to_the_active_surface_and_the_user(cx: &mut TestAppContext) {
    use irori_packs::DerivationControls;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        let mut pack = sample_pack("community.game", None, false);
        let mut prefs = UiPrefs::default();
        prefs.pack_slots.primary_pack = Some(pack.manifest.id.clone());
        stage_active_pack(Some(pack.clone()), cx);
        assert!(game_accent(&prefs, cx).is_none());
        let controls = DerivationControls {
            accent_from_game_art: true,
            ..Default::default()
        };
        pack.manifest.controls = Some(controls.clone());
        stage_active_pack(Some(pack.clone()), cx);
        let original = cx.theme().primary;
        let action = game_accent(&prefs, cx).unwrap();
        assert_ne!(action.colors([0, 255, 0]), action.colors([0, 0, 255]));
        assert_eq!(original, cx.theme().primary);
        assert!(game_accent(&UiPrefs::default(), cx).is_none());
        prefs.accent_color = "#33aaff".into();
        assert!(game_accent(&prefs, cx).is_none());
        prefs.accent_color.clear();
        pack.manifest.desktop = Some(DesktopPackConfig {
            controls: Some(DerivationControls::default()),
            ..Default::default()
        });
        stage_active_pack(Some(pack.clone()), cx);
        assert!(game_accent(&prefs, cx).is_none());
        pack.manifest.desktop.as_mut().unwrap().controls = Some(DerivationControls {
            accent_saturation_cap: Some(0.),
            ..controls
        });
        stage_active_pack(Some(pack.clone()), cx);
        assert!(game_accent(&prefs, cx).unwrap().colors([0, 255, 0]).fill.s < 0.001);
        pack.manifest
            .desktop
            .as_mut()
            .unwrap()
            .colors
            .insert("primary.background".into(), "#ff7733".into());
        stage_active_pack(Some(pack.clone()), cx);
        assert!(game_accent(&prefs, cx).is_none());
        pack.manifest.desktop = None;
        stage_active_pack(Some(pack), cx);
        for (key, enabled) in [("primary.background", false), ("border", true)] {
            let text = serde_json::json!({"colors": { (key): "#5522cc"}}).to_string();
            let appearance = crate::appearance::parse(&text).unwrap();
            cx.set_global(crate::appearance::Override {
                appearance: Rc::new(appearance),
                revision: 1,
            });
            assert_eq!(game_accent(&prefs, cx).is_some(), enabled);
        }
        stage_active_pack(None, cx);
        assert!(game_accent(&prefs, cx).is_none());
    });
}

#[test]
fn both_desktop_resolvers_use_the_same_discovery_fallback() {
    let mut pack = sample_pack("community.forest", None, false);
    pack.discovered.wallpaper = Some("forest.png".into());
    assert!(matches!(pack.wallpaper(false).as_deref(),
        Some(WallpaperSpec::Image{path, ..}) if path == "forest.png"));
    assert!(pack.wallpaper(true).is_none());
    pack.manifest.desktop = Some(DesktopPackConfig {
        wallpaper: Some(WallpaperSpec::Solid { color: None }),
        ..Default::default()
    });
    assert!(matches!(
        pack.wallpaper(false).as_deref(),
        Some(WallpaperSpec::Solid { .. })
    ));
    assert!(matches!(
        media::prepare(pack, false).media,
        Some(media::Wallpaper::Solid(None))
    ));
}

#[gpui_kit::test]
fn derived_pair_matches_the_legacy_three_derivations(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        let mut pack = sample_pack("community.mode", None, false);
        let ui = UiPrefs::default();
        let base = ThemeConfig::default();
        for mode in [
            ThemeModePref::Dark,
            ThemeModePref::Light,
            ThemeModePref::Auto,
        ] {
            pack.manifest.seed.as_mut().unwrap().mode = mode;
            for prioritize_system_scheme in [true, false] {
                let controls = irori_packs::DerivationControls {
                    prioritize_system_scheme,
                    ..Default::default()
                };
                pack.manifest.controls = Some(controls.clone());
                for system in [false, true] {
                    let current = resolve_desktop_pack(&pack, &ui, &base, &base, system, false)
                        .unwrap()
                        .unwrap();
                    let seed = pack.manifest.seed.as_ref().unwrap();
                    let mut forced = controls.clone();
                    forced.prioritize_system_scheme = true;
                    for (dark, theme) in [(true, &current.dark), (false, &current.light)] {
                        let derived =
                            vivaldi_derive(seed, &forced, None, Some(dark), None).unwrap();
                        let expected = apply_derived_to_config(&base, &pack.manifest.id, &derived);
                        assert_eq!(
                            serde_json::to_value(theme).unwrap(),
                            serde_json::to_value(expected).unwrap()
                        );
                    }
                    let chosen = vivaldi_derive(seed, &controls, None, Some(system), None).unwrap();
                    assert_eq!(current.derived, chosen);
                }
            }
        }
    });
}
