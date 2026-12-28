use std::collections::BTreeMap;

use gpui_kit::px;
use irori_core::big_picture_prefs::{BigPicturePrefs, LaunchSplashLayout, StartupIntroMode};
use irori_packs::manifest::{
    BigPicturePackConfig, BpAutoAccent, BpCoverStyle, BpFocusStyle, DerivationControls,
    PackManifest, ThemeModePref, ThemeSeed,
};
use irori_ui::style::{ICON_CONTRAST, TEXT_CONTRAST, contrast};

use super::*;
use crate::colors::Colors;
use crate::layout::HomeLayout;
use crate::shelves::BpShelfSlot;
use crate::theme::{Corners, CoverShape, CoverSize, Rgb, ShelfKind};

fn base_dark_colors() -> Colors {
    let gray = |l: f32| Hsla {
        h: 0.0,
        s: 0.0,
        l,
        a: 1.0,
    };
    Colors {
        pack_keys: None,
        pack_glass: None,
        background: gray(0.08),
        foreground: gray(0.95),
        muted: gray(0.15),
        muted_foreground: gray(0.7),
        ring: gray(0.8),
        border: gray(0.2),
        popover: gray(0.12),
        primary: gray(0.9),
        primary_foreground: gray(0.1),
        danger: gray(0.6),
        red: gray(0.6),
        green: gray(0.6),
        blue: gray(0.6),
        info: gray(0.6),
        yellow: gray(0.6),
        magenta: gray(0.6),
        radius: px(6.),
        radius_lg: px(10.),
    }
}

fn ember_seed() -> ThemeSeed {
    ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: "#ff6b2c".into(),
        highlight: Some("#ff8e53".into()),
    }
}

#[test]
fn derives_bp_surfaces_from_theme_seed_and_enforces_wcag_clamping() {
    let seed = ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#101014".into(),
        surface: "#181820".into(),
        // Deliberately unreadable dark-on-dark foreground & accent.
        foreground: "#1e1e26".into(),
        accent: "#161622".into(),
        highlight: None,
    };
    let bp = BigPicturePackConfig {
        glass_opacity: Some(0.82),
        accent: Some("#1c1c28".into()),
        surface: Some("#20202a".into()),
        osk_key: Some("#282834".into()),
        ..Default::default()
    };
    let resolved = ResolvedBpPack::resolve(
        base_dark_colors(),
        BpPackResolveInput {
            pack_id: "community.low-contrast",
            seed: &seed,
            bp_config: Some(&bp),
            controls: &DerivationControls::default(),
            prefs: &BigPicturePrefs::default(),
            overrides: &BpUserOverrides::default(),
            system_dark: Some(true),
            game_art_accent: None,
        },
    )
    .unwrap();

    assert!(resolved.is_dark);
    assert!((resolved.glass_opacity - 0.82).abs() < 1e-4);
    for surface in [
        resolved.colors.background,
        resolved.colors.popover,
        resolved.colors.muted,
    ] {
        assert!(
            contrast(resolved.colors.foreground, surface) >= TEXT_CONTRAST - 0.01,
            "foreground failed WCAG on surface"
        );
        assert!(
            contrast(resolved.colors.muted_foreground, surface) >= TEXT_CONTRAST - 0.01,
            "muted_foreground failed WCAG on surface"
        );
    }
    assert!(contrast(resolved.colors.ring, resolved.colors.background) >= ICON_CONTRAST - 0.01);
    assert!(contrast(resolved.colors.primary, resolved.colors.background) >= ICON_CONTRAST - 0.01);
    assert!(
        contrast(resolved.colors.primary_foreground, resolved.colors.primary)
            >= TEXT_CONTRAST - 0.01
    );
    assert!(contrast(resolved.osk_key_foreground, resolved.osk_key) >= TEXT_CONTRAST - 0.01);
}

#[test]
fn all_four_auto_accent_modes_behave_distinctly_with_wcag_compliance() {
    let seed = ember_seed();
    let game_art = Rgb([0x22, 0xc5, 0x5e]); // bright emerald game art
    let mut results = Vec::new();

    for mode in [
        BpAutoAccent::Off,
        BpAutoAccent::AccentOnly,
        BpAutoAccent::AccentAndTint,
        BpAutoAccent::FullVivaldi,
    ] {
        let bp = BigPicturePackConfig {
            auto_accent: Some(mode),
            ..Default::default()
        };
        let r = ResolvedBpPack::resolve(
            base_dark_colors(),
            BpPackResolveInput {
                pack_id: "community.ember",
                seed: &seed,
                bp_config: Some(&bp),
                controls: &DerivationControls::default(),
                prefs: &BigPicturePrefs::default(),
                overrides: &BpUserOverrides::default(),
                system_dark: Some(true),
                game_art_accent: Some(game_art),
            },
        )
        .unwrap();
        assert_eq!(r.auto_accent, mode);
        assert!(contrast(r.colors.ring, r.colors.background) >= ICON_CONTRAST - 0.01);
        assert!(contrast(r.colors.foreground, r.colors.popover) >= TEXT_CONTRAST - 0.01);
        assert!(contrast(r.osk_key_foreground, r.osk_key) >= TEXT_CONTRAST - 0.01);
        results.push(r);
    }

    let [off, accent_only, accent_and_tint, full_vivaldi] = results.try_into().expect("four modes");

    // Off ignores game art; AccentOnly changes primary/ring while keeping background/surface identical.
    assert_ne!(off.colors.primary, accent_only.colors.primary);
    assert_eq!(off.colors.background, accent_only.colors.background);
    assert_eq!(off.colors.popover, accent_only.colors.popover);

    // AccentAndTint tints popover/osk while keeping background identical to Off.
    assert_eq!(off.colors.background, accent_and_tint.colors.background);
    assert_ne!(accent_only.colors.popover, accent_and_tint.colors.popover);
    assert_ne!(accent_only.osk_key, accent_and_tint.osk_key);

    // FullVivaldi tints even the background and surfaces further than AccentAndTint.
    assert_ne!(
        accent_and_tint.colors.background,
        full_vivaldi.colors.background
    );
    assert_ne!(accent_and_tint.colors.popover, full_vivaldi.colors.popover);
}

#[test]
fn preserves_deprecation_of_spotlight_and_carousel_in_home_layout_visible() {
    assert!(!HomeLayout::VISIBLE.contains(&HomeLayout::Spotlight));
    assert!(!HomeLayout::VISIBLE.contains(&HomeLayout::Carousel));

    assert_eq!(
        CORE_PACK_LAYOUTS.map(HomeLayout::id),
        irori_packs::home::PRESETS
    );
    assert_eq!(
        crate::theme::ShelfKind::ALL.map(crate::theme::ShelfKind::id),
        irori_packs::home::NATIVE_SHELVES
    );
    for active in CORE_PACK_LAYOUTS {
        assert!(HomeLayout::VISIBLE.contains(&active));
        assert_eq!(
            ResolvedBpPack::resolve_layout_preset(Some(active.id())),
            active
        );
    }

    // Deprecated layouts and unknown presets normalize to Cinema.
    assert_eq!(
        ResolvedBpPack::resolve_layout_preset(Some("spotlight")),
        HomeLayout::Cinema
    );
    assert_eq!(
        ResolvedBpPack::resolve_layout_preset(Some("carousel")),
        HomeLayout::Cinema
    );
    assert_eq!(
        ResolvedBpPack::resolve_layout_preset(Some("nonexistent")),
        HomeLayout::Cinema
    );
}

#[test]
fn cover_style_focus_knobs_and_big_picture_prefs_override_precedence() {
    let mut extra = BTreeMap::new();
    extra.insert("launch_splash".into(), serde_json::json!("cinema"));
    extra.insert("startup_intro".into(), serde_json::json!("chime_only"));

    let bp = BigPicturePackConfig {
        layout_preset: Some("wall".into()),
        auto_accent: Some(BpAutoAccent::Off),
        covers: Some(BpCoverStyle {
            shape: Some("landscape".into()),
            size: Some("large".into()),
            corners: Some("round".into()),
            expand_focused_cover: Some(true),
        }),
        focus: Some(BpFocusStyle {
            style: Some("both".into()),
            scale: Some(1.24),
            border_width_px: Some(4.5),
        }),
        shelves: Some(vec![
            "continue_playing".into(),
            "installed".into(),
            "all_collections".into(),
        ]),
        extra,
        ..Default::default()
    };
    let manifest = PackManifest {
        options: None,
        schema: None,
        manifest_version: 2,
        id: "community.console".into(),
        name: "Console".into(),
        description: String::new(),
        version: "1.0.0".into(),
        author: String::new(),
        license: String::new(),
        targets: vec![irori_packs::PackTarget::Bigpicture],
        seed: Some(ember_seed()),
        controls: None,
        desktop: None,
        bigpicture: Some(bp),
        assets: Default::default(),
        l10n: BTreeMap::new(),
        extra: BTreeMap::new(),
    };

    // With default prefs, pack defaults take effect cleanly.
    let from_pack = ResolvedBpPack::from_manifest(
        &manifest,
        base_dark_colors(),
        &BigPicturePrefs::default(),
        &BpUserOverrides::default(),
        Some(true),
        None,
    )
    .unwrap();
    assert_eq!(from_pack.layout, HomeLayout::Wall);
    assert_eq!(from_pack.covers.shape, CoverShape::Landscape);
    assert_eq!(from_pack.covers.size, CoverSize::Large);
    assert_eq!(from_pack.covers.corners, Corners::Round);
    assert!(from_pack.covers.expand_focused_cover);
    assert_eq!(from_pack.focus.style, FocusIndicatorStyle::Both);
    assert!((from_pack.focus.scale - 1.24).abs() < 1e-4);
    assert!((from_pack.focus.border_width_px - 4.5).abs() < 1e-4);
    assert_eq!(from_pack.launch_splash, LaunchSplashLayout::Cinema);
    assert_eq!(from_pack.startup_intro, StartupIntroMode::ChimeOnly);
    assert_eq!(
        from_pack.shelves,
        vec![
            BpShelfSlot::Native(ShelfKind::ContinuePlaying),
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::AllCollections,
        ]
    );

    // Explicit BigPicturePrefs overrides win over pack defaults.
    let user_prefs = BigPicturePrefs {
        cover_shape: Some("square".into()),
        auto_accent: true,
        launch_splash: LaunchSplashLayout::Off,
        startup_intro: StartupIntroMode::VisualOnly,
        ..BigPicturePrefs::default()
    };
    let with_prefs = ResolvedBpPack::from_manifest(
        &manifest,
        base_dark_colors(),
        &user_prefs,
        &BpUserOverrides::default(),
        Some(true),
        None,
    )
    .unwrap();
    assert_eq!(with_prefs.covers.shape, CoverShape::Square);
    assert_eq!(with_prefs.auto_accent, BpAutoAccent::AccentOnly);
    assert_eq!(with_prefs.launch_splash, LaunchSplashLayout::Off);
    assert_eq!(with_prefs.startup_intro, StartupIntroMode::VisualOnly);

    // Explicit BpUserOverrides can even disable expand_focused_cover or pin Centred splash.
    let overrides = BpUserOverrides {
        expand_focused_cover: Some(false),
        launch_splash: Some(LaunchSplashLayout::Centred),
        startup_intro: Some(StartupIntroMode::VoiceAndChime),
        ..Default::default()
    };
    let with_overrides = ResolvedBpPack::from_manifest(
        &manifest,
        base_dark_colors(),
        &user_prefs,
        &overrides,
        Some(true),
        None,
    )
    .unwrap();
    assert!(!with_overrides.covers.expand_focused_cover);
    assert_eq!(with_overrides.launch_splash, LaunchSplashLayout::Centred);
    assert_eq!(
        with_overrides.startup_intro,
        StartupIntroMode::VoiceAndChime
    );
}

#[test]
fn focus_knobs_clamp_extreme_or_nan_values() {
    let clamped = ResolvedFocusStyle::from_pack(Some(&BpFocusStyle {
        style: Some("glow".into()),
        scale: Some(9.0),
        border_width_px: Some(0.1),
    }));
    assert_eq!(clamped.style, FocusIndicatorStyle::Glow);
    assert!((clamped.scale - 1.35).abs() < 1e-4);
    assert!((clamped.border_width_px - 1.0).abs() < 1e-4);

    let nan_fallback = ResolvedFocusStyle::from_pack(Some(&BpFocusStyle {
        style: Some("unknown".into()),
        scale: Some(f32::NAN),
        border_width_px: Some(f32::INFINITY),
    }));
    assert_eq!(nan_fallback, ResolvedFocusStyle::default());
}

#[test]
fn backdrop_blur_and_opacity_compose_with_pack_game_art_precedence() {
    use crate::backdrop_style::{BackdropArtSource, BackdropBlur, BackdropViewKind};
    use irori_packs::manifest::WallpaperSpec;
    use irori_ui::art::AmbientBlur;

    let bp = BigPicturePackConfig {
        background: Some(WallpaperSpec::GameArt {
            blur_px: Some(24.0),
            dim: Some(0.35),
        }),
        ..Default::default()
    };
    let seed = ember_seed();

    // 1. Pack defaults apply when prefs and overrides are Auto/None.
    let from_pack = ResolvedBpPack::resolve(
        base_dark_colors(),
        BpPackResolveInput {
            pack_id: "community.art",
            seed: &seed,
            bp_config: Some(&bp),
            controls: &DerivationControls::default(),
            prefs: &BigPicturePrefs::default(),
            overrides: &BpUserOverrides::default(),
            system_dark: Some(true),
            game_art_accent: None,
        },
    )
    .unwrap();
    assert_eq!(from_pack.backdrop_blur, BackdropBlur::Soft);
    assert_eq!(from_pack.backdrop_opacity, Some(65));
    let home_art = from_pack.resolve_backdrop_art(BackdropViewKind::Home, false, None);
    assert_eq!(
        home_art.source,
        BackdropArtSource::Ambient(AmbientBlur::Soft)
    );
    assert!((home_art.image_opacity - 0.65).abs() < 1e-4);

    // 2. Explicit BigPicturePrefs win over pack GameArt defaults.
    let prefs = BigPicturePrefs {
        backdrop_blur: Some("standard".into()),
        backdrop_opacity: Some(40),
        ..BigPicturePrefs::default()
    };
    let from_prefs = ResolvedBpPack::resolve(
        base_dark_colors(),
        BpPackResolveInput {
            pack_id: "community.art",
            seed: &seed,
            bp_config: Some(&bp),
            controls: &DerivationControls::default(),
            prefs: &prefs,
            overrides: &BpUserOverrides::default(),
            system_dark: Some(true),
            game_art_accent: None,
        },
    )
    .unwrap();
    assert_eq!(from_prefs.backdrop_blur, BackdropBlur::Standard);
    assert_eq!(from_prefs.backdrop_opacity, Some(40));

    // 3. Explicit BpUserOverrides win over both prefs and pack defaults.
    let overrides = BpUserOverrides {
        backdrop_blur: Some(BackdropBlur::Off),
        backdrop_opacity: Some(100),
        ..Default::default()
    };
    let from_override = ResolvedBpPack::resolve(
        base_dark_colors(),
        BpPackResolveInput {
            pack_id: "community.art",
            seed: &seed,
            bp_config: Some(&bp),
            controls: &DerivationControls::default(),
            prefs: &prefs,
            overrides: &overrides,
            system_dark: Some(true),
            game_art_accent: None,
        },
    )
    .unwrap();
    assert_eq!(from_override.backdrop_blur, BackdropBlur::Off);
    assert_eq!(from_override.backdrop_opacity, Some(100));
    let details_art = from_override.resolve_backdrop_art(
        BackdropViewKind::GameDetails { subview: false },
        false,
        None,
    );
    assert_eq!(details_art.source, BackdropArtSource::Crisp);
    assert!((details_art.image_opacity - 1.0).abs() < 1e-4);
}

#[test]
fn independent_big_screen_palette_falls_back_to_shared_seed() {
    let mut m = PackManifest::parse_bytes_with_profile(
        include_bytes!("../../../packs/examples/aurora/manifest.json"),
        irori_packs::ValidationProfile::HubStrict,
        None,
        None,
    )
    .unwrap();
    let mut cool = ember_seed();
    cool.accent = "#66ffff".into();
    cool.highlight = None;
    m.seed = Some(cool);
    m.bigpicture = Some(BigPicturePackConfig::default());
    let resolve = |m: &PackManifest| {
        ResolvedBpPack::from_manifest(
            m,
            base_dark_colors(),
            &BigPicturePrefs::default(),
            &BpUserOverrides::default(),
            Some(true),
            None,
        )
        .unwrap()
        .colors
        .primary
    };
    let shared = resolve(&m);
    m.bigpicture.as_mut().unwrap().seed = Some(ember_seed());
    let warm = resolve(&m);
    assert_ne!(shared, warm);
    m.seed = None;
    assert_eq!(resolve(&m), warm);
}

#[test]
fn home_regions_opt_in_and_explicit_user_fields_win() {
    use irori_packs::home::{HomeSizing, Step};
    use irori_ui::pack_theme::LoadedDesktopPack;
    let mut loaded = LoadedDesktopPack {
        dir: Default::default(),
        discovered: Default::default(),
        is_dev: true,
        manifest: serde_json::from_slice(include_bytes!(
            "../../../packs/examples/cinema/manifest.json"
        ))
        .unwrap(),
    };
    let resolve = |pack: &LoadedDesktopPack, enabled, overrides: &BpUserOverrides| {
        let mut app = irori_core::AppSettings::default();
        app.ui.pack_layout.home_regions = enabled;
        crate::pack_runtime::resolve_bp_pack_from_loaded(
            pack,
            base_dark_colors(),
            &app,
            overrides,
            true,
            None,
        )
        .unwrap()
    };
    let standard = resolve(&loaded, false, &Default::default());
    let chosen = resolve(&loaded, true, &Default::default());
    assert_eq!(standard.sizing, HomeSizing::default());
    assert_eq!(chosen.sizing.height, Step::Large);
    assert_eq!(
        chosen.shelves,
        vec![
            BpShelfSlot::Native(ShelfKind::ContinuePlaying),
            BpShelfSlot::Native(ShelfKind::Installed),
            BpShelfSlot::AllExtensionShelves,
            BpShelfSlot::AllCollections
        ]
    );
    let overrides = BpUserOverrides {
        layout: Some(HomeLayout::Dock),
        shelves: Some(vec![BpShelfSlot::Native(ShelfKind::Favourites)]),
        ..Default::default()
    };
    let local = resolve(&loaded, true, &overrides);
    assert_eq!(local.sizing, standard.sizing);
    assert_eq!(Some(local.shelves), overrides.shelves);
    assert_eq!(local.layout, HomeLayout::Dock);
    loaded
        .manifest
        .bigpicture
        .as_mut()
        .unwrap()
        .extra
        .insert("home".into(), serde_json::json!({"version":9}));
    assert_eq!(resolve(&loaded, true, &Default::default()), standard);
}

fn deck_colors(key: Option<&str>, opacity: Option<f32>) -> Colors {
    let bp = BigPicturePackConfig {
        osk_key: key.map(str::to_owned),
        glass_opacity: opacity,
        ..Default::default()
    };
    ResolvedBpPack::resolve(
        base_dark_colors(),
        BpPackResolveInput {
            pack_id: "community.ember",
            seed: &ember_seed(),
            bp_config: Some(&bp),
            controls: &DerivationControls::default(),
            prefs: &BigPicturePrefs::default(),
            overrides: &BpUserOverrides::default(),
            system_dark: Some(true),
            game_art_accent: None,
        },
    )
    .unwrap()
    .colors
}

#[test]
fn pack_key_color_reaches_character_keys_but_not_focus_or_actions() {
    use crate::{osk::OskKey, osk_deck::osk_key_colors};
    let stock = deck_colors(None, None);
    let letter = OskKey::Char("q");
    let idle = |c| osk_key_colors(letter, false, false, c);
    for hex in ["#FAB676", "#054452", "#777777", "#ffffff", "#000000"] {
        let pack = deck_colors(Some(hex), None);
        let (bg, _, fg, hover) = idle(pack);
        assert_eq!(bg, Rgb::parse(hex).unwrap().hsla());
        assert_ne!(bg, idle(stock).0);
        assert!(contrast(fg, bg) >= TEXT_CONTRAST);
        assert!(contrast(fg, hover.unwrap()) >= TEXT_CONTRAST);
        for (key, focus, shift) in [
            (letter, true, false),
            (OskKey::Done, false, false),
            (OskKey::Shift, false, true),
        ] {
            assert_eq!(
                osk_key_colors(key, focus, shift, pack),
                osk_key_colors(key, focus, shift, stock)
            );
        }
    }
    assert_eq!(idle(stock), idle(deck_colors(None, None)));
}

#[gpui_kit::test]
fn pack_glass_reaches_sheet_and_keyboard_safely(cx: &mut gpui_kit::TestAppContext) {
    use crate::tab_rail::bp_modal_surface;
    cx.update(|cx| {
        let surface = |opacity| bp_modal_surface(deck_colors(None, opacity), 0.92, 0.92, cx);
        assert_eq!(surface(None).a, 0.92);
        assert_eq!(surface(Some(1.)).a, 1.);
        let c = deck_colors(None, Some(0.));
        let protected = surface(Some(0.));
        assert_eq!(crate::tab_rail::modal_fill(c, 0.92, 0.92, true), c.popover);
        assert!(protected.a > 0. && protected.a < 1.);
        for under in [gpui_kit::white(), gpui_kit::black()] {
            for text in [c.foreground, c.muted_foreground] {
                assert!(contrast(text, under.blend(protected)) >= TEXT_CONTRAST - 0.01);
            }
        }
        assert_eq!(surface(None).a, 0.92);
    });
}

#[test]
fn character_key_contrast_survives_quantization_and_hover() {
    use crate::{osk::OskKey, osk_deck::osk_key_colors};
    let values = [0, 32, 64, 96, 112, 120, 144, 192, 224, 255];
    for r in values {
        for g in values {
            for b in values {
                let color = Rgb([r, g, b]);
                let pack = deck_colors(Some(&color.hex()), None);
                let (bg, _, text, hover) = osk_key_colors(OskKey::Char("q"), false, false, pack);
                assert_eq!(bg, color.hsla());
                for fill in [bg, hover.unwrap()] {
                    assert!(contrast(text, fill) >= TEXT_CONTRAST, "{color:?}");
                }
            }
        }
    }
}

#[test]
fn shared_and_independent_highlights_reach_focus_without_changing_buttons() {
    let mut pack = PackManifest::parse_bytes_with_profile(
        include_bytes!("../../../packs/examples/aurora/manifest.json"),
        irori_packs::ValidationProfile::HubStrict,
        None,
        None,
    )
    .unwrap();
    let resolve = |manifest: &PackManifest, accent| {
        ResolvedBpPack::from_manifest(
            manifest,
            base_dark_colors(),
            &BigPicturePrefs::default(),
            &BpUserOverrides {
                accent,
                ..Default::default()
            },
            Some(true),
            None,
        )
        .unwrap()
        .colors
    };
    let mut seed = ember_seed();
    seed.highlight = None;
    pack.seed = Some(seed.clone());
    pack.bigpicture = Some(BigPicturePackConfig::default());
    let native = resolve(&pack, None);
    assert_eq!(native.ring, native.primary);
    let cyan = Rgb([90, 238, 213]);
    pack.seed.as_mut().unwrap().highlight = Some(cyan.hex());
    let shared = resolve(&pack, None);
    assert_eq!(shared.ring, cyan.hsla());
    assert_eq!(shared.primary, native.primary);
    seed.highlight = Some("#db97ff".into());
    pack.bigpicture.as_mut().unwrap().seed = Some(seed);
    let independent = resolve(&pack, None);
    assert_ne!(independent.ring, shared.ring);
    assert_eq!(independent.primary, shared.primary);
    let custom = resolve(&pack, Some(Rgb([250, 211, 108])));
    assert_eq!(custom.ring, custom.primary);
    assert_ne!(custom.ring, independent.ring);
    assert_eq!(resolve(&pack, None), independent);
    pack.bigpicture.as_mut().unwrap().seed = None;
    assert_eq!(resolve(&pack, None), shared);
    pack.seed.as_mut().unwrap().highlight = Some("#141016".into());
    let protected = resolve(&pack, None);
    assert!(contrast(protected.ring, protected.background) >= ICON_CONTRAST - 0.01);
    assert!(contrast(protected.ring, protected.popover) >= ICON_CONTRAST - 0.01);
    let light = pack.seed.as_mut().unwrap();
    light.mode = ThemeModePref::Light;
    light.background = "#fffbef".into();
    light.surface = "#f3f3ed".into();
    light.foreground = "#201321".into();
    light.highlight = Some("#fffde4".into());
    let protected = resolve(&pack, None);
    assert!(contrast(protected.ring, protected.background) >= ICON_CONTRAST - 0.01);
    assert!(contrast(protected.ring, protected.popover) >= ICON_CONTRAST - 0.01);
}

#[test]
fn sharing_a_screen_keeps_distinct_button_and_focus_colors() {
    use irori_packs::share::{Desktop, Draft, Scope};
    let mut colors = base_dark_colors();
    colors.background = Rgb([24, 18, 25]).hsla();
    colors.popover = Rgb([66, 39, 72]).hsla();
    colors.foreground = Rgb([255, 246, 255]).hsla();
    colors.primary = Rgb([250, 155, 88]).hsla();
    colors.ring = Rgb([90, 238, 213]).hsla();
    let screen = crate::appearance::visuals(
        colors,
        Default::default(),
        Default::default(),
        false,
        BpAutoAccent::Off,
    );
    let review = Draft {
        name: "Evening".into(),
        scope: Scope::BigScreen,
        desktop: Desktop::new(ember_seed()),
        screen,
    }
    .review(&[])
    .unwrap();
    let reloaded = PackManifest::parse_bytes_with_profile(
        &serde_json::to_vec(review.manifest()).unwrap(),
        irori_packs::ValidationProfile::HubStrict,
        None,
        None,
    )
    .unwrap();
    let applied = ResolvedBpPack::from_manifest(
        &reloaded,
        base_dark_colors(),
        &BigPicturePrefs::default(),
        &BpUserOverrides::default(),
        Some(true),
        None,
    )
    .unwrap();
    assert_eq!(applied.colors.ring, colors.ring);
    assert_eq!(applied.colors.primary, colors.primary);
}

#[test]
fn inherited_focus_still_follows_game_art_after_sharing() {
    use irori_packs::share::{Desktop, Draft, Scope};
    let mut colors = base_dark_colors();
    colors.primary = Rgb([250, 155, 88]).hsla();
    colors.ring = colors.primary;
    let screen = crate::appearance::visuals(
        colors,
        Default::default(),
        Default::default(),
        false,
        BpAutoAccent::AccentOnly,
    );
    assert!(screen.seed.highlight.is_none());
    let review = Draft {
        name: "Motion".into(),
        scope: Scope::BigScreen,
        desktop: Desktop::new(ember_seed()),
        screen,
    }
    .review(&[])
    .unwrap();
    let applied = ResolvedBpPack::from_manifest(
        review.manifest(),
        base_dark_colors(),
        &BigPicturePrefs::default(),
        &BpUserOverrides::default(),
        Some(true),
        Some(Rgb([90, 238, 213])),
    )
    .unwrap();
    assert_ne!(applied.colors.primary, colors.primary);
    assert_eq!(applied.colors.ring, applied.colors.primary);
}
