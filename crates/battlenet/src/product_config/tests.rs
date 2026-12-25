// SPDX-License-Identifier: GPL-3.0-or-later
//! Unit tests for Battle.net CDN product config parsing, pack selection, and launch resolution.

use super::*;

#[test]
fn parses_windows_and_macos_platforms() {
    let doc = serde_json::json!({
        "all": {
            "config": {
                "product": "wow",
                "supported_locales": ["enUS", "ptBR", "deDE"],
                "shared_container_default_subfolder": "_retail_",
                "data_dir": "Data"
            }
        },
        "platform": {
            "win": {
                "config": {
                    "tags": ["Windows"],
                    "tags_64bit": ["x86_64"],
                    "binaries": {
                        "game": {
                            "relative_path": "Wow.exe",
                            "relative_path_64": "Wow.exe",
                            "launch_arguments": ["-launcherlogin"]
                        }
                    },
                    "form": { "game_dir": { "dirname": "World of Warcraft", "required_space": 120_000_000_000u64 } }
                }
            },
            "mac": {
                "config": {
                    "tags": ["OSX"],
                    "tags_64bit": ["x86_64"],
                    "tags_arm64": ["arm64"],
                    "binaries": {
                        "game": {
                            "relative_path": "World of Warcraft.app",
                            "launch_arguments": ["-macos"]
                        }
                    }
                }
            }
        }
    });
    let cfg = ProductConfig::parse(doc.to_string().as_bytes()).expect("parse");
    assert_eq!(cfg.product, "wow");
    assert_eq!(cfg.supported_locales, ["enUS", "ptBR", "deDE"]);
    assert_eq!(cfg.shared_subfolder, Some(PathBuf::from("_retail_")));
    assert!(cfg.supports_platform(TargetPlatform::Windows));
    assert!(cfg.supports_platform(TargetPlatform::MacOs));
    let expected_mac_arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    assert_eq!(cfg.macos.tags, ["OSX", expected_mac_arch]);
    assert_eq!(
        select_arch_tags(
            TargetPlatform::MacOs,
            true,
            false,
            &["x86_64".into()],
            &["arm64".into()]
        ),
        ["arm64"]
    );
    assert_eq!(
        select_arch_tags(
            TargetPlatform::MacOs,
            false,
            false,
            &["x86_64".into()],
            &["arm64".into()]
        ),
        ["x86_64"]
    );
    assert_eq!(
        select_arch_tags(
            TargetPlatform::Windows,
            true,
            false,
            &["x86_64".into()],
            &["arm64".into()]
        ),
        ["x86_64"]
    );
    assert_eq!(
        cfg.game_binary(TargetPlatform::Windows)
            .expect("win game")
            .launch_arguments,
        ["-launcherlogin"]
    );
    assert_eq!(
        cfg.game_binary(TargetPlatform::MacOs)
            .expect("mac game")
            .relative_path,
        PathBuf::from("World of Warcraft.app")
    );
    assert_eq!(cfg.resolve_locale("ptBR"), "ptBR");
    assert_eq!(cfg.resolve_locale("frFR"), "enUS");
    assert!(
        cfg.tags_for(TargetPlatform::MacOs, "eu", "ptBR")
            .contains("OSX")
    );
    assert!(
        cfg.tags_for(TargetPlatform::Windows, "us", "enUS")
            .contains("Windows")
    );
}

#[test]
fn resolves_macos_app_bundle_executable_from_info_plist() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bundle = dir.path().join("_retail_/World of Warcraft.app");
    let macos = bundle.join("Contents/MacOS");
    std::fs::create_dir_all(&macos).expect("mkdir");
    std::fs::write(
        bundle.join("Contents/Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>World of Warcraft</string></dict></plist>",
    )
    .expect("plist");
    let exe = macos.join("World of Warcraft");
    std::fs::write(&exe, b"macho").expect("exe");

    let doc = serde_json::json!({
        "all": { "config": { "product": "wow", "shared_container_default_subfolder": "_retail_" } },
        "platform": { "osx": { "config": {
            "tags": ["OSX"],
            "binaries": { "game": { "relative_path": "World of Warcraft.app" } }
        } } }
    });
    let cfg = ProductConfig::parse(doc.to_string().as_bytes()).expect("parse");
    let launch = cfg
        .resolve_launch(dir.path(), TargetPlatform::MacOs)
        .expect("resolve launch");
    assert_eq!(launch.app_bundle.as_deref(), Some(bundle.as_path()));
    assert_eq!(launch.executable, exe);
}

#[test]
fn rejects_traversal_paths() {
    for bad in [
        "../evil.exe",
        "a/../../evil.exe",
        "/etc/passwd",
        r"\\server\share\a.exe",
        "C:/Windows/cmd.exe",
        "",
        "./",
    ] {
        assert!(safe_relative_path(bad).is_err(), "{bad:?} should fail");
    }
    assert_eq!(
        safe_relative_path(r"x86_64\Game.exe").expect("valid"),
        PathBuf::from("x86_64/Game.exe")
    );
}

#[test]
fn pack_id_and_display_title_fallbacks() {
    let mut titles = BTreeMap::new();
    titles.insert("enUS".to_owned(), "High-Resolution Assets".to_owned());
    titles.insert("deDE".to_owned(), "Hochaufloesende Assets".to_owned());
    let pack = Pack {
        tags: vec!["  ".to_owned(), "HD".to_owned(), "Ultra_4K?".to_owned()],
        is_default: true,
        is_licensed: false,
        titles,
        blurbs: BTreeMap::new(),
    };
    assert_eq!(pack.id(), "hd-ultra_4k");
    assert_eq!(pack.display_title("deDE"), "Hochaufloesende Assets");
    assert_eq!(pack.display_title("frFR"), "High-Resolution Assets");

    let first_val_pack = Pack {
        tags: vec!["hd".to_owned()],
        is_default: false,
        is_licensed: false,
        titles: BTreeMap::from([
            ("esES".to_owned(), "Activos HD".to_owned()),
            ("frFR".to_owned(), "Ressources HD".to_owned()),
        ]),
        blurbs: BTreeMap::new(),
    };
    assert_eq!(first_val_pack.display_title("ptBR"), "Activos HD");

    let tag_fallback_pack = Pack {
        tags: vec!["hd".to_owned(), "movies".to_owned()],
        is_default: false,
        is_licensed: false,
        titles: BTreeMap::new(),
        blurbs: BTreeMap::new(),
    };
    assert_eq!(tag_fallback_pack.display_title("enUS"), "hd, movies");
}

#[test]
fn tags_for_packs_handles_default_selected_and_opt_out() {
    let doc = serde_json::json!({
        "all": {
            "config": {
                "product": "fenris",
                "supported_locales": ["enUS", "deDE"],
                "opaque_complex_data": {
                    "tags_config_uri": {
                        "install_packages": [
                            {
                                "tags": ["hd"],
                                "default_checked": true,
                                "title_string": {
                                    "enUS": "High-Resolution Assets",
                                    "deDE": "Hochaufloesende Assets"
                                }
                            },
                            {
                                "tags": ["cinematics"],
                                "default_checked": false,
                                "title_string": { "enUS": "4K Cinematics" }
                            }
                        ]
                    }
                }
            }
        },
        "platform": {
            "win": {
                "config": {
                    "tags": ["Windows"],
                    "tags_64bit": ["x86_64"],
                    "binaries": { "game": { "relative_path": "Diablo IV.exe" } }
                }
            }
        }
    });
    let cfg = ProductConfig::parse(doc.to_string().as_bytes()).expect("parse");

    // None preserves default_pack_tags() (hd?).
    let default_tags = cfg.tags_for_packs(TargetPlatform::Windows, "us", "enUS", None);
    assert_eq!(
        default_tags,
        cfg.tags_for(TargetPlatform::Windows, "us", "enUS")
    );
    assert_eq!(
        default_tags,
        "Windows x86_64 hd? US? enUS speech?:Windows x86_64 hd? US? enUS text?"
    );

    // Some(&[]) cleanly opts out of default optional packs (no hd?).
    let opted_out = cfg.tags_for_packs(TargetPlatform::Windows, "us", "enUS", Some(&[]));
    assert_eq!(
        opted_out,
        "Windows x86_64 US? enUS speech?:Windows x86_64 US? enUS text?"
    );

    // Explicit pack tags deduplicate, normalize trailing `?`, and skip blanks.
    let explicit = cfg.tags_for_packs(
        TargetPlatform::Windows,
        "eu",
        "deDE",
        Some(&[
            "  ".to_owned(),
            "hd".to_owned(),
            "hd?".to_owned(),
            "cinematics?".to_owned(),
            "bad tag".to_owned(),
        ]),
    );
    assert_eq!(
        explicit,
        "Windows x86_64 hd? cinematics? EU? deDE speech?:Windows x86_64 hd? cinematics? EU? deDE text?"
    );
}

#[test]
fn find_case_insensitive_preserves_existing_parent_casing_for_new_leaf() {
    let dir = tempfile::tempdir().expect("tempdir");
    let lower_dir = dir.path().join("data");
    std::fs::create_dir_all(&lower_dir).expect("mkdir");
    let resolved = find_case_insensitive(dir.path(), Path::new("Data/NewFile.dll"));
    assert_eq!(resolved, lower_dir.join("NewFile.dll"));
}
