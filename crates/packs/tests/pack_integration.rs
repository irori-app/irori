//! End-to-end offline integration tests for `irori-packs`.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::PathBuf;

use irori_packs::cli::{
    PackBuildOptions, PackCheckOptions, PackNewOptions, handle_pack_build, handle_pack_check,
    handle_pack_new,
};
use irori_packs::{
    ColoringMode, DerivationControls, DesktopPackConfig, DiagnosticFix, DiscoveredAssets,
    FontBudgetDecision, FontInfo, FontRestartReason, FontSessionBudget, LocalizedEntry,
    PackManifest, PackTarget, PacksService, SoundCue, ThemeModePref, ValidationProfile,
    ValidationReport, WCAG_ENHANCED_TEXT_MIN, WCAG_TEXT_MIN, WavKind, convert_legacy_theme_json,
    effective_contrast_ratio, parse_hex_rgba, validate_font_bytes, validate_pack_dir,
    validate_pack_dir_with_options, validate_raster_icon_bytes, validate_svg_bytes,
    validate_wav_bytes, vivaldi_derive,
};

fn build_pcm_wav(
    format_tag: u16,
    channels: u16,
    sample_rate: u32,
    bits_per_sample: u16,
    frames: usize,
) -> Vec<u8> {
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(block_align);
    let data_len = (frames * usize::from(block_align)) as u32;
    let riff_size = 36 + data_len;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&format_tag.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    // Fill with deterministic non-constant PCM bytes so realistic audio does
    // not deflate like an all-zero zip bomb (> 100:1 ratio).
    let mut state: u32 = 0x1234_5678;
    for _ in 0..data_len {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.push((state >> 24) as u8);
    }
    out
}

fn minimal_ttf(family_name: &str) -> Vec<u8> {
    let mut head = vec![0u8; 54];
    head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
    head[18..20].copy_from_slice(&1000u16.to_be_bytes());

    let mut maxp = vec![0u8; 6];
    maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
    maxp[4..6].copy_from_slice(&1u16.to_be_bytes());

    let mut hhea = vec![0u8; 36];
    hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    hhea[34..36].copy_from_slice(&1u16.to_be_bytes());

    let utf16: Vec<u8> = family_name
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();
    let mut name = Vec::new();
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&18u16.to_be_bytes());
    name.extend_from_slice(&3u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&0x0409u16.to_be_bytes());
    name.extend_from_slice(&1u16.to_be_bytes());
    name.extend_from_slice(&(utf16.len() as u16).to_be_bytes());
    name.extend_from_slice(&0u16.to_be_bytes());
    name.extend_from_slice(&utf16);

    let tables: [(&[u8; 4], Vec<u8>); 4] = [
        (b"head", head),
        (b"hhea", hhea),
        (b"maxp", maxp),
        (b"name", name),
    ];
    let header_len = 12 + tables.len() * 16;
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&(tables.len() as u16).to_be_bytes());
    out.extend_from_slice(&64u16.to_be_bytes());
    out.extend_from_slice(&2u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    let mut offset = header_len;
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        offset += (data.len() + 3) & !3;
    }
    for (_, data) in &tables {
        out.extend_from_slice(data);
        while out.len() % 4 != 0 {
            out.push(0);
        }
    }
    out
}

fn png_of_size(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([255, 107, 44, 255]));
    let mut cur = Cursor::new(Vec::new());
    if let Err(err) = img.write_to(&mut cur, image::ImageFormat::Png) {
        panic!("encode test png: {err}");
    }
    cur.into_inner()
}

#[test]
fn full_pack_with_assets_passes_build_install_and_hub_dir_check() {
    let tmp = tempfile::tempdir().unwrap();
    let pack_dir = tmp.path().join("community.ember-full");

    let created = handle_pack_new(&PackNewOptions {
        dir: pack_dir.clone(),
        name: Some("Ember Full".to_string()),
        id: Some("community.ember-full".to_string()),
        author: Some("Irori QA".to_string()),
    })
    .unwrap();
    assert_eq!(created.exit_code, 0);

    // Populate folder-convention assets: icons, glyphs, sounds, intro, ambient, font, preview.
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path d="M4 12h16"/></svg>"#;
    std::fs::create_dir_all(pack_dir.join("icons/stores")).unwrap();
    std::fs::create_dir_all(pack_dir.join("icons/systems")).unwrap();
    std::fs::create_dir_all(pack_dir.join("icons/brand")).unwrap();
    std::fs::create_dir_all(pack_dir.join("glyphs/xbox")).unwrap();
    std::fs::create_dir_all(pack_dir.join("sounds")).unwrap();
    std::fs::create_dir_all(pack_dir.join("fonts")).unwrap();

    std::fs::write(pack_dir.join("preview.png"), png_of_size(64, 64)).unwrap();
    std::fs::write(pack_dir.join("wallpaper.png"), png_of_size(64, 64)).unwrap();
    std::fs::write(pack_dir.join("icons/play.svg"), svg).unwrap();
    std::fs::write(pack_dir.join("icons/stores/steam.svg"), svg).unwrap();
    std::fs::write(pack_dir.join("icons/systems/snes.svg"), svg).unwrap();
    std::fs::write(pack_dir.join("icons/brand/mark.svg"), svg).unwrap();
    std::fs::write(pack_dir.join("glyphs/xbox/a.png"), png_of_size(64, 64)).unwrap();
    std::fs::write(
        pack_dir.join("sounds/deck_ui_navigation.wav"),
        build_pcm_wav(1, 1, 22_050, 16, 4_410),
    )
    .unwrap();
    std::fs::write(
        pack_dir.join("sounds/intro.wav"),
        build_pcm_wav(1, 2, 44_100, 16, 44_100 * 2),
    )
    .unwrap();
    std::fs::write(pack_dir.join("sounds/ambient.ogg"), b"OggS-stub").unwrap();
    std::fs::write(
        pack_dir.join("fonts/EmberDisplay.ttf"),
        minimal_ttf("Ember Display"),
    )
    .unwrap();

    // Auto-discovery picks up everything with zero JSON asset mapping.
    let discovered = DiscoveredAssets::discover_dir(&pack_dir).unwrap();
    assert_eq!(discovered.icons.total_count(), 4);
    assert_eq!(
        discovered.sounds.cues.get(&SoundCue::Move),
        Some(&PathBuf::from("sounds/deck_ui_navigation.wav"))
    );
    assert!(discovered.sounds.intro.is_some());
    assert!(discovered.sounds.ambient.is_some());
    assert_eq!(discovered.fonts.len(), 1);

    // HubStrict validation with dir_name == manifest.id passes.
    let strict = validate_pack_dir_with_options(&pack_dir, ValidationProfile::HubStrict, true);
    assert!(
        strict.is_ok(),
        "unexpected errors: {:?}",
        strict.diagnostics
    );

    // Mismatched dir_name fails when enforce_dir_name_match is true.
    let wrong_dir = tmp.path().join("wrong-folder-name");
    std::fs::create_dir_all(&wrong_dir).unwrap();
    std::fs::copy(
        pack_dir.join("manifest.json"),
        wrong_dir.join("manifest.json"),
    )
    .unwrap();
    let mismatch = validate_pack_dir_with_options(&wrong_dir, ValidationProfile::HubStrict, true);
    assert!(!mismatch.is_ok());
    assert!(
        mismatch
            .diagnostics
            .iter()
            .any(|d| d.code == "manifest.id_dir_mismatch")
    );

    // Build archive, check archive, install via PacksService, list, uninstall.
    let zip_path = tmp.path().join("community.ember-full.irori-pack.zip");
    let build = handle_pack_build(&PackBuildOptions {
        source_dir: pack_dir,
        output: Some(zip_path.clone()),
    })
    .unwrap();
    assert_eq!(build.exit_code, 0);

    let zip_check = handle_pack_check(&PackCheckOptions {
        target: zip_path.clone(),
        fix: false,
        hub: true,
        json: true,
    })
    .unwrap();
    assert_eq!(zip_check.exit_code, 0);
    let report: ValidationReport = serde_json::from_str(&zip_check.stdout).unwrap();
    assert_eq!(report.discovered_assets.icon_count, 4);
    assert_eq!(report.discovered_assets.font_count, 1);

    let packs_root = tmp.path().join("installed-packs");
    let svc = PacksService::new(packs_root);
    let installed = svc.install_zip(&zip_path).unwrap();
    assert_eq!(installed.manifest.id, "community.ember-full");
    assert_eq!(svc.list_installed().len(), 1);
    svc.uninstall("community.ember-full").unwrap();
    assert!(svc.list_installed().is_empty());
}

#[test]
fn rejects_malicious_svg_font_wav_and_oversized_raster_glyph_in_pack_validation() {
    let tmp = tempfile::tempdir().unwrap();
    let pack_dir = tmp.path().join("bad-assets");
    std::fs::create_dir_all(pack_dir.join("icons")).unwrap();
    std::fs::create_dir_all(pack_dir.join("glyphs/xbox")).unwrap();
    std::fs::create_dir_all(pack_dir.join("fonts")).unwrap();
    std::fs::create_dir_all(pack_dir.join("sounds")).unwrap();

    std::fs::write(
        pack_dir.join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "name": "Bad Assets",
            "seed": {
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .unwrap();
    std::fs::write(
        pack_dir.join("icons/bad.svg"),
        b"<svg viewBox=\"0 0 24 24\"><script>evil()</script></svg>",
    )
    .unwrap();
    std::fs::write(pack_dir.join("glyphs/xbox/a.png"), png_of_size(300, 300)).unwrap();
    std::fs::write(pack_dir.join("fonts/spoof.ttf"), minimal_ttf("Manrope")).unwrap();
    std::fs::write(
        pack_dir.join("sounds/move.wav"),
        build_pcm_wav(3, 1, 44_100, 16, 1000),
    )
    .unwrap();

    let report = validate_pack_dir(&pack_dir, ValidationProfile::LocalDraft);
    assert!(!report.is_ok());
    let codes: Vec<&str> = report.diagnostics.iter().map(|d| d.code.as_str()).collect();
    assert!(codes.contains(&"svg.invalid"), "codes: {codes:?}");
    assert!(codes.contains(&"glyph.invalid"), "codes: {codes:?}");
    assert!(codes.contains(&"font.invalid"), "codes: {codes:?}");
    assert!(codes.contains(&"wav.invalid"), "codes: {codes:?}");

    // Direct guard sanity checks.
    assert!(validate_raster_icon_bytes(&png_of_size(256, 256)).is_ok());
    assert!(validate_raster_icon_bytes(&png_of_size(257, 64)).is_err());
    assert!(validate_svg_bytes(b"<svg viewBox=\"0 0 24 24\"><text>x</text></svg>").is_err());
    assert!(validate_font_bytes(&minimal_ttf(".ZedMono")).is_err());
    assert!(validate_wav_bytes(&build_pcm_wav(1, 1, 16_000, 8, 60_000), WavKind::Cue).is_err());
}

#[test]
fn l10n_and_vivaldi_derive_and_fix_and_legacy_conversion_work_together() {
    let mut l10n = BTreeMap::new();
    l10n.insert(
        "PT-BR".to_string(),
        LocalizedEntry {
            name: Some("Brasa".to_string()),
            description: Some("Tema escuro".to_string()),
        },
    );
    l10n.insert(
        "zh-Hans".to_string(),
        LocalizedEntry {
            name: Some("余烬".to_string()),
            description: None,
        },
    );
    l10n.insert(
        "zh-Hant".to_string(),
        LocalizedEntry {
            name: Some("餘燼".to_string()),
            description: None,
        },
    );

    let json = serde_json::json!({
        "manifest_version": 2,
        "name": "Ember",
        "description": "Dark theme",
        "seed": {
            "mode": "auto",
            "background": "#121016",
            "surface": "#1c1824",
            "foreground": "#f3effa",
            "accent": "#ff6b2c"
        },
        "l10n": l10n
    });
    let manifest = PackManifest::parse_bytes_with_profile(
        serde_json::to_vec(&json).unwrap().as_slice(),
        ValidationProfile::LocalDraft,
        Some("ember"),
        None,
    )
    .unwrap();
    assert_eq!(
        manifest.targets,
        vec![PackTarget::Desktop, PackTarget::Bigpicture]
    );
    assert_eq!(manifest.localized_name("pt_BR"), "Brasa");
    assert_eq!(manifest.localized_name("zh_Hans"), "余烬");
    assert_eq!(manifest.localized_name("zh_Hant"), "餘燼");

    // vivaldi_derive + contrast_boost + translucent override
    let seed = manifest.seed.as_ref().unwrap();
    let mut desktop = DesktopPackConfig::default();
    desktop
        .colors
        .insert("sidebar.foreground".to_string(), "#ffffff05".to_string());
    let controls = DerivationControls {
        coloring_mode: ColoringMode::AccentOnChrome,
        contrast_boost: 1.0,
        ..DerivationControls::default()
    };
    let derived = vivaldi_derive(seed, &controls, Some(&desktop), None, None).unwrap();
    let sfg = parse_hex_rgba(&derived.colors["sidebar.foreground"]).unwrap();
    let sbg = parse_hex_rgba(&derived.colors["sidebar.background"]).unwrap();
    assert!(effective_contrast_ratio(sfg, sbg) >= WCAG_ENHANCED_TEXT_MIN);

    // Session font budget check
    let mut budget = FontSessionBudget::new();
    let info = FontInfo {
        primary_family: "Ember".to_string(),
        family_names: vec!["Ember".to_string()],
        sha256_hex: "aaa".to_string(),
        byte_len: 9 * 1024 * 1024,
        face_count: 1,
    };
    assert_eq!(budget.register(&info), FontBudgetDecision::Accepted);
    assert_eq!(budget.register(&info), FontBudgetDecision::AlreadyLoaded);
    let info2 = FontInfo {
        primary_family: "Ember Two".to_string(),
        family_names: vec!["Ember Two".to_string()],
        sha256_hex: "bbb".to_string(),
        byte_len: 9 * 1024 * 1024,
        face_count: 1,
    };
    assert!(matches!(
        budget.register(&info2),
        FontBudgetDecision::RestartRequired(FontRestartReason::SessionBudgetExceeded { .. })
    ));

    // Legacy .irori-theme.json conversion produces a valid Pack v2 manifest.
    let legacy = r##"{
        "format": "irori-bigpicture-theme",
        "version": 1,
        "name": "Glacier",
        "author": "Irori",
        "colors": {
            "background": "#0e1726",
            "foreground": "#e8f1ff",
            "accent": "#5cb3ff",
            "surface": "#162338"
        },
        "font": "irori",
        "background": { "kind": "art" },
        "covers": { "shape": "portrait", "size": "medium", "corners": "rounded" },
        "shelves": ["installed"]
    }"##;
    let conv = convert_legacy_theme_json(legacy, Some("community.glacier")).unwrap();
    assert_eq!(conv.manifest.id, "community.glacier");
    let conv_seed = conv.manifest.seed.as_ref().unwrap();
    assert_eq!(conv_seed.mode, ThemeModePref::Auto);
    let fg = parse_hex_rgba(&conv_seed.foreground).unwrap();
    let bg = parse_hex_rgba(&conv_seed.background).unwrap();
    assert!(effective_contrast_ratio(fg, bg) >= WCAG_TEXT_MIN);

    // Verify DiagnosticFix::ReplaceColor is emitted on low contrast.
    let tmp = tempfile::tempdir().unwrap();
    let low_dir = tmp.path().join("low");
    std::fs::create_dir_all(&low_dir).unwrap();
    std::fs::write(
        low_dir.join("manifest.json"),
        r##"{
            "manifest_version": 2,
            "name": "Low",
            "seed": {
                "background": "#000000",
                "surface": "#111111",
                "foreground": "#ffffff02",
                "accent": "#ff6b2c"
            }
        }"##,
    )
    .unwrap();
    let report = validate_pack_dir(&low_dir, ValidationProfile::LocalDraft);
    assert!(report.diagnostics.iter().any(|d| matches!(
        d.fix,
        Some(DiagnosticFix::ReplaceColor { ref field_path, .. }) if field_path == "seed.foreground"
    )));
}

#[path = "integration/authoring.rs"]
mod authoring;

#[path = "integration/local_import.rs"]
mod local_import;

#[path = "integration/scene_releases.rs"]
mod scene_releases;

#[test]
fn packs_and_widget_schema_public_contracts_stay_wired() {
    use irori_packs::cli::check_with_policy;
    use irori_packs::composition::PreviewStamp;
    use irori_packs::drawer::Transitions;
    use irori_packs::home::HomeSizing;
    use irori_packs::layout::DesktopLayout;
    use irori_packs::options::ProfileOptions;
    use irori_packs::regions::Align;
    use irori_packs::scenes::check_project;
    use irori_packs::share::history::{recent_projects, remember_projects};
    use irori_packs::share::studio::{LocalGallery, PackVersion};
    use irori_packs::share::{Attachment, Sample, load_card, load_widget, save_widget};
    use irori_packs::validate::{read_bounded_no_symlink, save_widget_art};
    use irori_packs::wallpaper::Decoded;
    use irori_settings_schema::settings::widgets::evaluation::{ImageSpec, Inheritance};
    use irori_settings_schema::settings::widgets::{Arrangement, Presentation};

    let _ = recent_projects();
    remember_projects(&[]);
    assert!(check_project(&Default::default()).is_ok());
    fn assert_inheritance<T: Inheritance>() {}
    assert_inheritance::<irori_settings_schema::settings::widgets::Panel>();
    let _ = std::mem::size_of::<(
        PreviewStamp,
        Transitions,
        HomeSizing,
        DesktopLayout,
        ProfileOptions,
        Align,
        Attachment,
        Sample,
        LocalGallery,
        PackVersion,
        Decoded,
        Arrangement,
        Presentation,
        ImageSpec,
    )>();
    let _ = (
        check_with_policy as fn(_, _) -> _,
        load_card as fn(_) -> _,
        load_widget as fn(_) -> _,
        save_widget as fn(_, _) -> _,
        read_bounded_no_symlink as fn(_, _) -> _,
        save_widget_art as fn(_, _, _) -> _,
    );
}

#[test]
fn all_five_desktop_stage_editions_validate_and_roundtrip() {
    use irori_packs::share::studio::{self, editions};

    let tmp = tempfile::tempdir().unwrap();
    for idx in 3..8 {
        let design = editions::edition(idx).unwrap_or_else(|e| panic!("edition {idx}: {e:#}"));
        let review = design
            .review()
            .unwrap_or_else(|e| panic!("edition {idx} review failed: {e:#}"));
        let mut diags = Vec::new();
        let _compiled = irori_packs::scenes::Compiled::read(review.manifest(), &mut diags);
        assert!(
            diags.is_empty(),
            "edition {idx} ({}) scene issues: {:?}",
            review.manifest().name,
            diags
        );
        let draft_path = tmp.path().join(format!("edition-{idx}.irori-draft"));
        design.save_new(&draft_path).unwrap();
        let reloaded = studio::Design::load(&draft_path, true).unwrap();
        assert_eq!(reloaded.draft.name, design.draft.name);
    }

    let downloads_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/stage/downloads");
    for name in ["console", "cinema", "minimal", "arcade", "dashboard"] {
        let zip_path = downloads_dir.join(format!("{name}.irori-pack.zip"));
        let report =
            irori_packs::archive::validate_pack_zip(&zip_path, ValidationProfile::HubStrict)
                .unwrap_or_else(|e| panic!("validate {name}.irori-pack.zip: {e:#}"));
        assert!(
            report.is_ok(),
            "{name}.irori-pack.zip diagnostics: {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn aurora_unified_example_dts_matches_sdk_and_compiles_when_ext_host_present() {
    let example_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/aurora-unified");
    let dts = std::fs::read_to_string(example_dir.join("irori-pack.d.ts")).unwrap();
    assert_eq!(
        dts,
        irori_pack_scenes::IRORI_PACK_DTS,
        "examples/aurora-unified/irori-pack.d.ts drifted from crates/pack-scenes/assets/irori-pack.d.ts"
    );

    let compiled_val = match irori_pack_scenes::compiler::compile_project_dir(&example_dir, None) {
        Ok(val) => val,
        Err(err) if format!("{err:#}").contains("irori-ext-host") => {
            assert_eq!(
                irori_pack_scenes::compiler::detect_project_entry(&example_dir),
                Some(irori_pack_scenes::compiler::ProjectEntry::TypeScript(
                    PathBuf::from("pack.ts")
                ))
            );
            return;
        }
        Err(err) => panic!("compile aurora-unified failed: {err:#}"),
    };

    let bytes = serde_json::to_vec(&compiled_val).unwrap();
    let manifest =
        PackManifest::parse_bytes_with_profile(&bytes, ValidationProfile::HubStrict, None, None)
            .unwrap();
    assert_eq!(manifest.id, "community.aurora-unified");
    let mut diags = Vec::new();
    let compiled = irori_packs::scenes::Compiled::read(&manifest, &mut diags);
    assert!(
        diags.is_empty(),
        "aurora-unified v2 scenes reported issues: {:?}",
        diags
    );
    for surface in [
        "desktop.library",
        "desktop.game",
        "screen.home",
        "screen.library",
        "screen.launch",
    ] {
        assert!(
            compiled.0.get(surface).is_some_and(|p| p.v2.is_some()),
            "aurora-unified missing compiled v2 scene for {surface}"
        );
    }

    let report = validate_pack_dir(&example_dir, ValidationProfile::HubStrict);
    assert!(report.is_ok(), "{:?}", report.diagnostics);

    let tmp = tempfile::tempdir().unwrap();
    let zip_out = tmp.path().join("aurora-unified.irori-pack.zip");
    let built = handle_pack_build(&PackBuildOptions {
        source_dir: example_dir,
        output: Some(zip_out.clone()),
    })
    .unwrap();
    assert_eq!(built.exit_code, 0, "stderr: {}", built.stderr);

    let file = std::fs::File::open(&zip_out).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();
    assert_eq!(names, vec!["manifest.json".to_string()]);
}
