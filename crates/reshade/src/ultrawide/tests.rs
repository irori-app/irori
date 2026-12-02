use std::path::Path;
use std::sync::Once;

use irori_core::{GameId, Paths, Runner};

use super::*;

static INIT_PATHS: Once = Once::new();

fn init_test_paths() {
    INIT_PATHS.call_once(|| {
        let tmp = std::env::temp_dir().join("irori-reshade-ultrawide-tests");
        let _ = std::fs::create_dir_all(&tmp);
        let _ = Paths::init(Paths::under(&tmp));
    });
}

#[test]
fn hex_aspect_math_and_wildcard_patch_work_and_validate_match_count() {
    assert_eq!(aspect_f32_le_hex(3440, 1440), "8E E3 18 40");
    assert_eq!(aspect_f32_le_hex(5120, 1440), "39 8E 63 40");

    let binary = [
        0x90, 0xF3, 0x0F, 0x10, 0x39, 0x8E, 0xE3, 0x3F, 0xCC, 0x39, 0x8E, 0xE3, 0x3F,
    ];
    let preview =
        preview_hex_patch(&binary, HEX_PRESET_16_9_F32, "{aspect_f32_le}", 3440, 1440).unwrap();
    assert_eq!(preview.matches, 2);
    assert_eq!(preview.offsets, vec![4, 9]);
    assert_eq!(preview.computed_replace, "8E E3 18 40");

    // Wrong expected count aborts safely.
    assert!(
        apply_hex_patch_bytes(
            &binary,
            HEX_PRESET_16_9_F32,
            "{aspect_f32_le}",
            Some(1),
            3440,
            1440,
        )
        .is_err()
    );

    let (patched, count) = apply_hex_patch_bytes(
        &binary,
        HEX_PRESET_16_9_F32,
        "{aspect_f32_le}",
        Some(2),
        3440,
        1440,
    )
    .unwrap();
    assert_eq!(count, 2);
    assert_eq!(&patched[4..8], &[0x8E, 0xE3, 0x18, 0x40]);
    assert_eq!(&patched[9..13], &[0x8E, 0xE3, 0x18, 0x40]);
}

#[test]
fn ini_patch_preserves_comments_and_replaces_or_appends_keys() {
    let original = "; user comment\n[Resolution]\nWidth=1920\nHeight=1080\n";
    let patches = vec![
        IniPatch {
            file: String::new(),
            section: "Resolution".into(),
            key: "Width".into(),
            value: "{width}".into(),
        },
        IniPatch {
            file: String::new(),
            section: "Resolution".into(),
            key: "Height".into(),
            value: "{height}".into(),
        },
        IniPatch {
            file: String::new(),
            section: "Camera".into(),
            key: "FOVScale".into(),
            value: "{fov}".into(),
        },
    ];
    let patched = patch_ini_text(original, &patches, 3440, 1440, 1.15, true);
    assert!(patched.contains("; user comment"));
    assert!(patched.contains("Width=3440"));
    assert!(patched.contains("Height=1440"));
    assert!(patched.contains("[Camera]\nFOVScale=1.15"));
}

#[test]
fn discovers_unreal_engine_ini_inside_proton_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let game_dir = dir.path().join("ClairObscur");
    let exe = game_dir.join("Sandfall/Binaries/Win64/Sandfall-Win64-Shipping.exe");
    let prefix = dir.path().join("compatdata/12345");
    let ini = prefix
        .join("pfx/drive_c/users/steamuser/AppData/Local/Sandfall/Saved/Config/Windows/Engine.ini");
    std::fs::create_dir_all(ini.parent().unwrap()).unwrap();
    std::fs::write(&ini, "[Core.System]\nPaths=foo\n").unwrap();

    let found = discover_unreal_engine_ini(&game_dir, Some(&exe), Some(&prefix));
    assert_eq!(found, Some(ini));
}

#[test]
fn ranks_catalog_above_live_above_generic_engine() {
    let catalog = UltrawideCatalog {
        version: 1,
        entries: vec![UltrawideCatalogEntry {
            id: "cat-co33".into(),
            title: "Clair Obscur".into(),
            version: "1.0.0".into(),
            steam_app_ids: vec!["1903340".into()],
            strategy: Some(FixStrategy::LaunchArgs {
                args: vec!["-ultrawide".into()],
            }),
            ..Default::default()
        }],
    };
    let live = vec![UltrawideFixCandidate {
        id: "lyall-clairobscurfix".into(),
        name: "ClairObscurFix".into(),
        version: "latest".into(),
        source: FixSourceKind::LyallCodeberg,
        homepage: None,
        notes: None,
        strategy: FixStrategy::LaunchArgs { args: vec![] },
        rank_score: 0,
    }];
    let ranked = match_and_rank(
        "Clair Obscur",
        Some("1903340"),
        None,
        Some(Path::new("Sandfall-Win64-Shipping.exe")),
        None,
        &["Unreal Engine 5".into()],
        &catalog,
        &live,
    );
    assert_eq!(ranked.len(), 3);
    assert_eq!(ranked[0].source, FixSourceKind::CommunityCatalog);
    assert_eq!(ranked[1].source, FixSourceKind::LyallCodeberg);
    assert_eq!(ranked[2].source, FixSourceKind::GenericEngine);
}

#[test]
fn assisted_hex_patch_and_ini_fix_toggle_and_revert_cleanly() {
    init_test_paths();
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("Game.exe");
    let orig = vec![0x00, 0x39, 0x8E, 0xE3, 0x3F, 0xFF];
    std::fs::write(&exe, &orig).unwrap();

    let id = GameId::new(Runner::Sideload, "uw-hex-test");
    let spec = HexPatchSpec {
        target_file: "Game.exe".into(),
        find_pattern: HEX_PRESET_16_9_F32.into(),
        replace_pattern: "{aspect_f32_le}".into(),
        expected_matches: Some(1),
    };
    let (rec, count) = apply_assisted_hex_fix(
        &id,
        "Manual Hex".into(),
        FixSourceKind::LocalManual,
        dir.path(),
        &exe,
        &spec,
        UltrawideConfig::default(),
    )
    .unwrap();
    assert_eq!(count, 1);
    assert!(rec.enabled);
    assert_eq!(
        std::fs::read(&exe).unwrap(),
        vec![0x00, 0x8E, 0xE3, 0x18, 0x40, 0xFF]
    );

    // Pause restores original bytes cleanly.
    set_enabled(&id, false).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), orig);

    // Re-enable restores patched bytes.
    set_enabled(&id, true).unwrap();
    assert_eq!(
        std::fs::read(&exe).unwrap(),
        vec![0x00, 0x8E, 0xE3, 0x18, 0x40, 0xFF]
    );

    // Full 1-click revert restores original and deletes journal & backup.
    remove_fix(&id).unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), orig);
    assert!(read_record(&id).unwrap().is_none());
}

#[test]
fn proxy_conflict_auto_selects_free_dll_when_renamable() {
    init_test_paths();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("winmm.dll"), b"occupied").unwrap();
    let id = GameId::new(Runner::Sideload, "uw-proxy-test");
    let c = detect_proxy_conflict(&id, dir.path(), "winmm.dll", true);
    assert!(c.auto_resolved);
    assert_eq!(c.chosen, "version.dll");
}

#[test]
fn parses_p1xel8ted_releases_and_avoids_sequel_false_matches() {
    let json = r#"[
        {
            "tag_name": "MousePiForHire",
            "name": "MOUSE: P.I. For Hire",
            "html_url": "https://github.com/p1xel8ted/UltrawideFixes/releases/tag/MousePiForHire",
            "assets": [{
                "name": "01.MousePiForHire_v0.1.0_BepInEx.7z",
                "browser_download_url": "https://github.com/p1xel8ted/UltrawideFixes/releases/download/MousePiForHire/01.MousePiForHire_v0.1.0_BepInEx.7z"
            }]
        },
        {
            "tag_name": "GraveyardKeeper",
            "name": "Graveyard Keeper",
            "assets": [{
                "name": "download-link-nexus.txt",
                "browser_download_url": "https://example.invalid/nexus.txt"
            }]
        },
        {
            "tag_name": "DeadIsland",
            "name": "Dead Island",
            "assets": [{
                "name": "DeadIsland.zip",
                "browser_download_url": "https://example.invalid/di.zip"
            }]
        }
    ]"#;
    let live = crate::ultrawide::sources::parse_p1xel8ted_releases(json);
    assert_eq!(live.len(), 2);
    assert_eq!(live[0].source, FixSourceKind::P1xel8ted);

    let matched = match_and_rank(
        "MOUSE: P.I. For Hire",
        None,
        None,
        None,
        None,
        &[],
        &UltrawideCatalog::default(),
        &live,
    );
    assert!(matched.iter().any(|c| c.id == "p1xel8ted-mousepiforhire"));

    let sequel = match_and_rank(
        "Dead Island 2",
        None,
        None,
        None,
        None,
        &[],
        &UltrawideCatalog::default(),
        &live,
    );
    assert!(sequel.iter().all(|c| c.id != "p1xel8ted-deadisland"));
}
