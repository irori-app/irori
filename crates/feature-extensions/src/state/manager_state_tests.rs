use std::path::PathBuf;

use irori_packs::{
    ContrastMeasurement, DiagnosticFix, DiagnosticSeverity, DiscoveredAssets, DiscoveredSummary,
    InstalledPack, PackDiagnostic, PackManifest, ThemeModePref, ThemeSeed, ValidationProfile,
    ValidationReport,
};
use irori_settings_schema::settings::PackSlotsPrefs;

use super::*;

fn sample_pack(id: &str, name: &str, author: &str) -> InstalledPack {
    let json = format!(
        r##"{{
            "manifest_version": 2,
            "id": "{id}",
            "name": "{name}",
            "author": "{author}",
            "version": "1.0.0",
            "seed": {{
                "background": "#121016",
                "surface": "#1c1824",
                "foreground": "#f3effa",
                "accent": "#ff6b2c"
            }}
        }}"##
    );
    let manifest = PackManifest::parse_bytes(json.as_bytes()).expect("parse sample manifest");
    InstalledPack {
        manifest,
        dir: PathBuf::from(format!("/packs/{id}")),
    }
}

#[test]
fn effective_slots_falls_back_to_primary_pack_and_tracks_dirty_reset() {
    let mut state = ManagerState::default();
    assert!(!state.is_slots_dirty());
    assert!(!state.has_any_slot_assigned());

    state.set_slot(PackSlotKind::Primary, Some("community.ember".into()));
    state.set_slot(PackSlotKind::Icon, Some("community.icons".into()));
    assert!(state.is_slots_dirty());
    assert!(state.has_any_slot_assigned());
    assert!(PackSlotKind::Desktop.is_inherited(&state.slots));
    assert!(!PackSlotKind::Icon.is_inherited(&state.slots));
    assert!(state.is_pack_active("community.ember"));
    assert!(state.is_pack_active("community.icons"));
    assert!(!state.is_pack_active("community.other"));

    let effective = state.effective_slots();
    assert_eq!(effective.desktop_pack.as_deref(), Some("community.ember"));
    assert_eq!(
        effective.bigpicture_pack.as_deref(),
        Some("community.ember")
    );
    assert_eq!(effective.icon_pack.as_deref(), Some("community.icons"));
    assert_eq!(effective.glyph_pack.as_deref(), Some("community.ember"));
    assert_eq!(effective.sound_pack.as_deref(), Some("community.ember"));

    state.mark_slots_saved();
    assert!(!state.is_slots_dirty());

    state.reset_slot(PackSlotKind::Icon);
    assert!(state.is_slots_dirty());
    assert!(PackSlotKind::Icon.is_inherited(&state.slots));

    state.reset_all_slots();
    assert!(!state.has_any_slot_assigned());
    assert_eq!(state.slots, PackSlotsPrefs::default());
}

#[test]
fn safe_mode_and_pack_dev_indicators_report_live_state() {
    let mut state = ManagerState {
        safe_mode: true,
        ..Default::default()
    };
    assert!(state.safe_mode);
    assert!(!state.has_dev_indicator());

    let parsed_split = parse_pack_dev_flag_from_args(vec![
        "--safe-mode".into(),
        "--pack-dev".into(),
        "/tmp/my-pack".into(),
    ]);
    assert_eq!(parsed_split, Some(PathBuf::from("/tmp/my-pack")));

    let parsed_eq = parse_pack_dev_flag_from_args(vec!["--pack-dev=/tmp/eq-pack".into()]);
    assert_eq!(parsed_eq, Some(PathBuf::from("/tmp/eq-pack")));

    let parsed_blank = parse_pack_dev_flag_from_args(vec!["--pack-dev".into(), "   ".into()]);
    assert_eq!(parsed_blank, None);

    state.pack_dev_dir = parsed_split;
    assert!(state.has_dev_indicator());
    assert_eq!(
        state.effective_pack_dev_dir(),
        Some(&PathBuf::from("/tmp/my-pack"))
    );
}

#[test]
fn diagnostics_auto_fix_plan_counts_replace_color_fixes_and_respects_writable_dir() {
    let report = ValidationReport {
        profile: ValidationProfile::LocalDraft,
        pack_id: Some("community.low".into()),
        diagnostics: vec![
            PackDiagnostic {
                severity: DiagnosticSeverity::Error,
                code: "contrast.too_low".into(),
                field_path: "seed.foreground".into(),
                message: "contrast too low".into(),
                contrast: Some(ContrastMeasurement {
                    measured: 1.4,
                    required: 4.5,
                    foreground: "#222026".into(),
                    background: "#121016".into(),
                }),
                fix: Some(DiagnosticFix::ReplaceColor {
                    field_path: "seed.foreground".into(),
                    old_value: "#222026".into(),
                    new_value: "#d0ced6".into(),
                }),
            },
            PackDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code: "manifest.hint".into(),
                field_path: "description".into(),
                message: "description is empty".into(),
                contrast: None,
                fix: None,
            },
        ],
        discovered_assets: DiscoveredSummary::default(),
    };

    let mut state = ManagerState::default();
    assert!(state.auto_fix_plan().is_none());

    // Archive-only diagnostics cannot run directory auto-fixes.
    state.set_active_diagnostics(
        "community.low",
        "Low Pack",
        PathBuf::from("/tmp/low.irori-pack.zip"),
        false,
        report.clone(),
    );
    assert!(state.auto_fix_plan().is_none());

    // Directory-backed diagnostics expose the auto-fix plan.
    state.set_active_diagnostics(
        "community.low",
        "Low Pack",
        PathBuf::from("/packs/community.low"),
        true,
        report,
    );
    let plan = state.auto_fix_plan().expect("plan exists");
    assert_eq!(plan.pack_id, "community.low");
    assert_eq!(plan.fixable_count, 1);

    state.clear_active_diagnostics();
    assert!(state.auto_fix_plan().is_none());
}

#[test]
fn uninstall_confirmation_and_state_removal_scrub_orphaned_slots() {
    let mut state = ManagerState::default();
    state
        .installed_packs
        .push(sample_pack("community.ember", "Ember Dusk", "Ada"));
    state.set_slot(PackSlotKind::Primary, Some("community.ember".into()));
    state.set_slot(PackSlotKind::Sound, Some("community.ember".into()));
    state.mark_slots_saved();

    assert!(state.pack_manifest("community.ember").is_some());
    assert!(state.pack_by_id("community.ember").is_some());

    state.request_uninstall_pack("community.ember", "Ember Dusk");
    assert_eq!(
        state.pending_uninstall,
        Some(PendingPackUninstall {
            id: "community.ember".into(),
            name: "Ember Dusk".into(),
        })
    );

    let taken = state.take_pending_uninstall();
    assert!(taken.is_some());
    assert!(state.pending_uninstall.is_none());

    state.remove_pack_from_state("community.ember");
    assert!(state.installed_packs.is_empty());
    assert!(state.slots.is_empty());
    assert!(state.saved_slots.is_empty());

    state.request_uninstall_pack("community.ember", "Ember Dusk");
    state.cancel_uninstall();
    assert!(state.pending_uninstall.is_none());
}

#[test]
fn sync_from_settings_and_asset_flags_filter_compatible_packs_per_slot() {
    let mut state = ManagerState::default();
    let theme_pack = sample_pack("community.theme", "Theme Only", "Ada");
    let sound_pack = sample_pack("community.sfx", "Deck Sounds", "Ada");

    let theme_flags = PackAssetFlags::from_manifest_and_assets(
        &theme_pack.manifest,
        &DiscoveredAssets::default(),
    );
    let sound_discovered =
        DiscoveredAssets::from_relative_paths([std::path::Path::new("sounds/move.wav")]);
    let sound_flags =
        PackAssetFlags::from_manifest_and_assets(&sound_pack.manifest, &sound_discovered);

    state.installed_packs = vec![theme_pack, sound_pack];
    state
        .pack_assets
        .insert("community.theme".into(), theme_flags);
    state
        .pack_assets
        .insert("community.sfx".into(), sound_flags);

    assert_eq!(
        state.eligible_packs_for_slot(PackSlotKind::Primary).len(),
        2
    );
    assert_eq!(state.eligible_packs_for_slot(PackSlotKind::Sound).len(), 1);
    assert_eq!(
        state.eligible_packs_for_slot(PackSlotKind::Sound)[0]
            .manifest
            .id,
        "community.sfx"
    );
    assert!(state.eligible_packs_for_slot(PackSlotKind::Icon).is_empty());

    let next_prefs = PackSlotsPrefs {
        primary_pack: Some("community.theme".into()),
        sound_pack: Some("community.sfx".into()),
        ..Default::default()
    };
    assert!(state.sync_from_settings(&next_prefs));
    assert!(!state.sync_from_settings(&next_prefs));
    assert!(!state.is_slots_dirty());
    assert_eq!(non_zero_count_badge(0), None);
    assert_eq!(non_zero_count_badge(3).as_deref(), Some("3"));

    // Verify ThemeSeed construction compiles cleanly alongside asset flags.
    let _seed = ThemeSeed {
        mode: ThemeModePref::Dark,
        background: "#121016".into(),
        surface: "#1c1824".into(),
        foreground: "#f3effa".into(),
        accent: "#ff6b2c".into(),
        highlight: None,
    };
}

#[test]
fn inferred_targets_do_not_turn_assets_into_theme_choices() {
    for (asset, correct, incorrect) in [
        (
            "sounds/move.wav",
            PackSlotKind::Sound,
            PackSlotKind::BigPicture,
        ),
        ("icons/play.svg", PackSlotKind::Icon, PackSlotKind::Desktop),
    ] {
        let discovery = DiscoveredAssets::from_relative_paths([std::path::Path::new(asset)]);
        let manifest = PackManifest::parse_bytes_with_profile(
            br#"{"manifest_version":2,"name":"Test","id":"example.resources","version":"1.0.0"}"#,
            ValidationProfile::HubStrict,
            None,
            Some(&discovery),
        )
        .unwrap();
        assert!(!manifest.targets.is_empty());
        let flags = PackAssetFlags::from_manifest_and_assets(&manifest, &discovery);
        assert!(flags.supports_slot(correct));
        assert!(!flags.supports_slot(incorrect));
    }
}
