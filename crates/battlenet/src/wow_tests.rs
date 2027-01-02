// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline unit tests for World of Warcraft variant definitions, `.flavor.info`
//! parsing, subfolder discovery, and `COMPAT_TABLE` parity.

use prost::Message as _;

use super::*;
use crate::detect::{
    BUILD_INFO_FILE, DetectionSource, detect_install_dir, locate_install_dir, scan_macos_shared,
    scan_windows_program_data, scan_wine_prefix,
};
use crate::product_db::{
    AgentDatabase, BaseProductState, CachedProductState, ProductInstall, UserSettings,
};

fn agent_record(uid: &str, code: &str, path: &str, tags: &str) -> ProductInstall {
    ProductInstall {
        uid: uid.into(),
        product_code: code.into(),
        settings: Some(UserSettings {
            install_path: path.into(),
            play_region: "eu".into(),
            language_setting_type: 0,
            selected_text_language: String::new(),
            selected_speech_language: String::new(),
            languages: Vec::new(),
            branch: String::new(),
        }),
        cached_product_state: Some(CachedProductState {
            base_product_state: Some(BaseProductState {
                installed: true,
                playable: true,
                update_complete: true,
                current_version_str: "11.1.0".into(),
                active_build_key: "aaaa".into(),
                installed_build_key: "aaaa".into(),
                active_tag_string: tags.into(),
            }),
        }),
    }
}

#[test]
fn every_wow_variant_matches_compat_table_single_source_of_truth() {
    for v in VARIANTS {
        let entry = compat::lookup(v.product_code)
            .unwrap_or_else(|| panic!("missing COMPAT_TABLE entry for {}", v.product_code));
        assert_eq!(entry.product_code, v.product_code);
        assert_eq!(entry.uid, v.uid);
        assert_eq!(entry.title, v.title);
        assert_eq!(entry.launch_code, v.launch_code);
        assert!(entry.native_macos);
        assert!(entry.linux_compatible);
        assert!(is_wow_product(v.product_code));
        assert_eq!(compat::bgs_program_code(v.product_code), "WoW");
        assert_eq!(compat::install_uid(v.product_code), v.uid);
    }
    for &code in MAIN_PLAYABLE_PRODUCTS {
        assert!(
            by_product(code).is_some(),
            "MAIN_PLAYABLE_PRODUCTS entry {code} missing from VARIANTS"
        );
        assert!(
            compat::lookup(code).is_some(),
            "MAIN_PLAYABLE_PRODUCTS entry {code} missing from COMPAT_TABLE"
        );
    }
}

#[test]
fn detects_all_standard_and_custom_subfolders_and_ignores_leftover_wtf_dirs() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("World of Warcraft");
    std::fs::create_dir_all(root.join("_retail_")).expect("mkdir retail");
    std::fs::create_dir_all(root.join("_classic_")).expect("mkdir classic");
    std::fs::create_dir_all(root.join("_classic_era_")).expect("mkdir classic_era");
    std::fs::create_dir_all(root.join("_forever_")).expect("mkdir forever");
    std::fs::create_dir_all(root.join("_ptr_")).expect("mkdir ptr");
    std::fs::create_dir_all(root.join("_classic_ptr_")).expect("mkdir classic_ptr");
    std::fs::create_dir_all(root.join("_classic_titan_")).expect("mkdir classic_titan");
    // Uninstalled flavor leaving only WTF/Interface behind must be ignored.
    std::fs::create_dir_all(root.join("_beta_/WTF")).expect("mkdir beta wtf");
    std::fs::write(root.join("_beta_/WTF/Config.wtf"), b"SET portal \"US\"").expect("wtf");
    std::fs::write(root.join("_beta_/WowVoiceProxy.exe"), b"MZ-voice").expect("voice proxy");

    std::fs::write(root.join("_retail_/Wow.exe"), b"MZ-retail").expect("retail");
    std::fs::write(root.join("_classic_/WowClassic.exe"), b"MZ-classic").expect("classic");
    std::fs::write(root.join("_classic_era_/WowClassic.exe"), b"MZ-era").expect("era");
    std::fs::write(root.join("_forever_/WowClassic.exe"), b"MZ-forever").expect("forever");
    std::fs::write(root.join("_ptr_/WowT.exe"), b"MZ-ptr").expect("ptr");
    std::fs::write(root.join("_classic_ptr_/WowClassicT.exe"), b"MZ-cptr").expect("cptr");
    std::fs::write(root.join("_classic_titan_/WowClassic.exe"), b"MZ-titan").expect("titan");

    // No `.build.info` at all: pure subfolder detection still discovers every installed flavor.
    let found = detect_install_dir(&root).expect("detect without build.info");
    let by_code: std::collections::BTreeMap<&str, &DetectedInstall> =
        found.iter().map(|d| (d.product_code.as_str(), d)).collect();

    assert_eq!(
        by_code.keys().copied().collect::<Vec<_>>(),
        vec![
            "wow",
            "wow_classic",
            "wow_classic_era",
            "wow_classic_ptr",
            "wow_classic_titan",
            "wowf",
            "wowt",
        ]
    );
    assert!(!by_code.contains_key("wow_beta"));
    assert_eq!(
        by_code["wow"].executable.as_deref(),
        Some(root.join("_retail_/Wow.exe").as_path())
    );
    assert_eq!(
        by_code["wow_classic"].executable.as_deref(),
        Some(root.join("_classic_/WowClassic.exe").as_path())
    );
    assert_eq!(
        by_code["wow_classic_era"].executable.as_deref(),
        Some(root.join("_classic_era_/WowClassic.exe").as_path())
    );
    assert_eq!(
        by_code["wowf"].executable.as_deref(),
        Some(root.join("_forever_/WowClassic.exe").as_path())
    );
    assert_eq!(by_code["wowf"].title, "World of Warcraft Forever");
    assert_eq!(
        by_code["wowt"].executable.as_deref(),
        Some(root.join("_ptr_/WowT.exe").as_path())
    );
    assert_eq!(
        by_code["wow_classic_ptr"].executable.as_deref(),
        Some(root.join("_classic_ptr_/WowClassicT.exe").as_path())
    );
    assert_eq!(
        by_code["wow_classic_titan"].title,
        "World of Warcraft (Classic Titan)"
    );
    assert_eq!(by_code["wowf"].source, DetectionSource::WowSubfolder);
    assert!(is_classic_family("wowf"));
    assert!(is_classic_family("wow_classic_ptr"));
    assert!(is_classic_family("wow_classic_titan"));
    assert!(!is_classic_family("wow"));
    assert!(!is_classic_family("wowt"));

    // Pointing `locate_install_dir` directly at `_forever_/` walks up to the root cleanly.
    let located = locate_install_dir(&root.join("_forever_")).expect("locate from subfolder");
    assert!(located.iter().any(|d| d.product_code == "wowf"));
}

#[test]
fn flavor_info_parses_custom_product_and_guards_canonical_collisions() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path().join("World of Warcraft");
    std::fs::create_dir_all(root.join("_classic_era_")).expect("mkdir era");
    std::fs::create_dir_all(root.join("_forever_")).expect("mkdir forever");
    std::fs::create_dir_all(root.join("_custom_")).expect("mkdir custom");

    std::fs::write(root.join("_classic_era_/WowClassic.exe"), b"MZ").expect("era exe");
    std::fs::write(root.join("_forever_/WowClassic.exe"), b"MZ").expect("forever exe");
    // Even if `_forever_/.flavor.info` claims `wow_classic_era`, `_classic_era_` already owns it.
    std::fs::write(
        root.join("_forever_/.flavor.info"),
        "Product Flavor!STRING:0\nwow_classic_era\n",
    )
    .expect("forever flavor");
    std::fs::write(root.join("_custom_/WowCustom.exe"), b"MZ").expect("custom exe");
    std::fs::write(
        root.join("_custom_/.flavor.info"),
        "Product Flavor!STRING:0\nwow_anniversary\n",
    )
    .expect("custom flavor");

    let found = detect_subfolders(&root, Some(TargetPlatform::Windows));
    let codes: Vec<&str> = found.iter().map(|d| d.product_code.as_str()).collect();
    assert_eq!(codes, vec!["wow_classic_era", "wow_anniversary", "wowf"]);
    assert_eq!(
        find_variant_executable(&root, "wow_anniversary", TargetPlatform::Windows).as_deref(),
        Some(root.join("_custom_/WowCustom.exe").as_path())
    );
}

#[test]
fn build_info_and_agent_product_db_expand_sibling_subfolders_on_windows_and_macos() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let win_wow = tmp.path().join("Games/World of Warcraft");
    std::fs::create_dir_all(win_wow.join("_retail_")).expect("mkdir retail");
    std::fs::create_dir_all(win_wow.join("_classic_")).expect("mkdir classic");
    std::fs::create_dir_all(win_wow.join("_forever_")).expect("mkdir forever");
    std::fs::write(win_wow.join("_retail_/Wow.exe"), b"MZ-r").expect("retail exe");
    std::fs::write(win_wow.join("_classic_/WowClassic.exe"), b"MZ-c").expect("classic exe");
    std::fs::write(win_wow.join("_forever_/WowClassic.exe"), b"MZ-f").expect("forever exe");
    std::fs::write(
        win_wow.join(BUILD_INFO_FILE),
        "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|CDN Path!STRING:0|Tags!STRING:0|Version!STRING:0|Product!STRING:0\n\
         eu|1|1111|2222|tpr/wow|Windows x86_64 EU? deDE|11.1.0|wow\n\
         eu|1|3333|4444|tpr/wow|Windows x86_64 EU? deDE|4.4.2|wow_classic\n",
    )
    .expect("write build.info");

    // Agent `product.db` only lists `wow`, yet scanning expands `wow_classic` (with `.build.info`
    // metadata!) and `wowf` (from `_forever_/`) with exact per-variant executables.
    let prog_data = tmp.path().join("ProgramData");
    let agent_dir = prog_data.join("Battle.net/Agent");
    std::fs::create_dir_all(&agent_dir).expect("mkdir agent");
    let db = AgentDatabase {
        product_installs: vec![agent_record(
            "wow",
            "wow",
            win_wow.to_str().expect("utf8"),
            "Windows x86_64 EU? deDE",
        )],
    };
    std::fs::write(agent_dir.join("product.db"), db.encode_to_vec()).expect("write db");

    let win_found = scan_windows_program_data(&prog_data).expect("scan win");
    let win_map: std::collections::BTreeMap<&str, &DetectedInstall> = win_found
        .iter()
        .map(|d| (d.product_code.as_str(), d))
        .collect();
    assert_eq!(
        win_map.keys().copied().collect::<Vec<_>>(),
        vec!["wow", "wow_classic", "wowf"]
    );
    assert_eq!(
        win_map["wow"].executable.as_deref(),
        Some(win_wow.join("_retail_/Wow.exe").as_path())
    );
    assert_eq!(win_map["wow_classic"].version, "4.4.2");
    assert_eq!(win_map["wow_classic"].build_key, "3333");
    assert_eq!(
        win_map["wow_classic"].executable.as_deref(),
        Some(win_wow.join("_classic_/WowClassic.exe").as_path())
    );
    assert_eq!(win_map["wowf"].region, "eu");
    assert_eq!(
        win_map["wowf"].executable.as_deref(),
        Some(win_wow.join("_forever_/WowClassic.exe").as_path())
    );

    // macOS shared root with two `.app` bundles resolves each variant to its OWN `.app` Mach-O.
    let mac_shared = tmp.path().join("Shared");
    let mac_agent = mac_shared.join("Battle.net/Agent");
    let mac_wow = tmp.path().join("MacWoW");
    let retail_bin =
        mac_wow.join("_retail_/World of Warcraft.app/Contents/MacOS/World of Warcraft");
    let classic_bin = mac_wow
        .join("_classic_/World of Warcraft Classic.app/Contents/MacOS/World of Warcraft Classic");
    std::fs::create_dir_all(&mac_agent).expect("mkdir mac agent");
    std::fs::create_dir_all(retail_bin.parent().expect("parent")).expect("mkdir retail app");
    std::fs::create_dir_all(classic_bin.parent().expect("parent")).expect("mkdir classic app");
    std::fs::write(&retail_bin, b"macho-retail").expect("retail bin");
    std::fs::write(&classic_bin, b"macho-classic").expect("classic bin");

    let mac_db = AgentDatabase {
        product_installs: vec![
            agent_record(
                "wow",
                "wow",
                mac_wow.to_str().expect("utf8"),
                "OSX arm64 enUS",
            ),
            agent_record(
                "wow_classic",
                "wow_classic",
                mac_wow.to_str().expect("utf8"),
                "OSX arm64 enUS",
            ),
        ],
    };
    std::fs::write(mac_agent.join("product.db"), mac_db.encode_to_vec()).expect("write mac db");

    let mac_found = scan_macos_shared(&mac_shared).expect("scan mac");
    let mac_map: std::collections::BTreeMap<&str, &DetectedInstall> = mac_found
        .iter()
        .map(|d| (d.product_code.as_str(), d))
        .collect();
    assert_eq!(
        mac_map["wow"].executable.as_deref(),
        Some(retail_bin.as_path())
    );
    assert_eq!(
        mac_map["wow_classic"].executable.as_deref(),
        Some(classic_bin.as_path())
    );
}

#[test]
fn scans_wine_prefix_without_product_db_for_standard_wow_folder() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let prefix = tmp.path().join("bnet-prefix");
    let wow_dir = prefix.join("pfx/drive_c/Program Files (x86)/World of Warcraft");
    std::fs::create_dir_all(wow_dir.join("_retail_")).expect("mkdir retail");
    std::fs::create_dir_all(wow_dir.join("_classic_era_")).expect("mkdir era");
    std::fs::write(wow_dir.join("_retail_/Wow.exe"), b"MZ").expect("retail");
    std::fs::write(wow_dir.join("_classic_era_/WowClassic.exe"), b"MZ").expect("era");

    let found = scan_wine_prefix(&prefix).expect("scan wine prefix");
    let codes: Vec<&str> = found.iter().map(|d| d.product_code.as_str()).collect();
    assert_eq!(codes, vec!["wow_classic_era", "wow"]);
}
