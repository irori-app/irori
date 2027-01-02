use std::sync::Arc;

use crate::MAX_CATALOG_BYTES;

use super::*;

#[test]
fn groups_competing_recomps_and_hides_non_games() {
    let json = br#"{
        "origins": [{"id": "n64", "name": "Nintendo 64"}],
        "titles": [
            {
                "id": "oot",
                "name": "Ocarina of Time",
                "origin": "n64",
                "pick": "pc:shipwright",
                "why": "Easy Setup",
                "pc": ["oot-alt", "shipwright"]
            }
        ],
        "apps": [
            {"id": "oot-alt", "name": "OoT Alt", "title": "oot", "origin": "n64", "repo": "a/b", "systems": ["windows"]},
            {"id": "shipwright", "name": "Ship of Harkinian", "title": "oot", "origin": "n64", "repo": "HarbourMasters/Shipwright", "systems": ["linux", "windows"]},
            {"id": "tool", "name": "Helper Tool", "origin": "n64", "repo": "c/d", "boot": {"kind": "not-a-game"}},
            {"id": "src", "name": "Source Only", "origin": "n64", "repo": "e/f", "boot": {"kind": "source"}}
        ]
    }"#;
    let catalog = parse_bytes(json).unwrap();
    let grouped = catalog.grouped_entries(false);
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].primary.id, "shipwright");
    assert_eq!(grouped[0].group_name, "Ocarina of Time");
    assert_eq!(grouped[0].why.as_deref(), Some("Easy Setup"));
    assert_eq!(grouped[0].alternatives.len(), 1);
    assert_eq!(grouped[0].alternatives[0].id, "oot-alt");
    assert_eq!(catalog.origin_name("n64"), "Nintendo 64");

    let with_non_games = catalog.grouped_entries(true);
    assert_eq!(with_non_games.len(), 3);
}

#[test]
fn tolerates_non_string_server_field() {
    let json = br#"{
        "apps": [
            {"id": "flagged", "name": "Flagged", "repo": "a/b", "server": true},
            {"id": "hosted", "name": "Hosted", "repo": "c/d", "server": "codeberg.org"}
        ]
    }"#;
    let catalog = parse_bytes(json).unwrap();
    assert_eq!(catalog.apps[0].server, None);
    assert_eq!(catalog.apps[0].github_repo(), Some(("a", "b")));
    assert_eq!(catalog.apps[1].server.as_deref(), Some("codeberg.org"));
}

#[test]
fn parses_github_and_gitlab_repos() {
    let gh = CatalogEntry {
        repo: Some("Zelda64Recomp/Zelda64Recomp".into()),
        ..Default::default()
    };
    assert_eq!(gh.github_repo(), Some(("Zelda64Recomp", "Zelda64Recomp")));
    assert_eq!(
        gh.repo_url().as_deref(),
        Some("https://github.com/Zelda64Recomp/Zelda64Recomp")
    );

    let gl = CatalogEntry {
        gitlab: Some("team/port".into()),
        ..Default::default()
    };
    assert_eq!(gl.github_repo(), None);
    assert_eq!(
        gl.repo_url().as_deref(),
        Some("https://gitlab.com/team/port")
    );
}

#[test]
fn tolerates_php_empty_arrays_and_mixed_files_entries() {
    let json = br#"{
        "origins": [{"id": "wii", "name": "Wii"}],
        "apps": [
            {
                "id": "soon-game",
                "name": "Upcoming Port",
                "origin": "wii",
                "soon": true,
                "assets": [],
                "files": []
            },
            {
                "id": "real-game",
                "name": "Real Port",
                "origin": "wii",
                "size": "45 MB",
                "assets": {"linux": "real-*.AppImage"},
                "files": {
                    "linux": {"name": "real-1.0.AppImage", "sha256": "abc", "scan": "green"},
                    "count": 1,
                    "extra": ["ignored"]
                }
            }
        ]
    }"#;
    let catalog = parse_bytes(json).unwrap();
    assert_eq!(catalog.apps.len(), 2);
    let grouped = catalog.grouped_entries(false);
    assert_eq!(grouped.len(), 1);
    assert_eq!(grouped[0].primary.id, "real-game");
    assert!(
        Arc::ptr_eq(&grouped[0].primary, &catalog.apps[1]),
        "grouped_entries must share Arc<CatalogEntry> without deep-cloning"
    );
    assert_eq!(
        grouped[0].primary.files["linux"].sha256.as_deref(),
        Some("abc")
    );
    let soon = catalog.coming_soon_entries();
    assert_eq!(soon.len(), 1);
    assert_eq!(soon[0].primary.id, "soon-game");
    assert!(Arc::ptr_eq(&soon[0].primary, &catalog.apps[0]));
}

#[test]
fn coming_soon_entries_excludes_non_games() {
    let json = br#"{
        "apps": [
            {"id": "soon-game", "name": "Upcoming", "soon": true},
            {"id": "soon-tool", "name": "Tool", "soon": true, "boot": {"kind": "not-a-game"}},
            {"id": "ready-game", "name": "Ready", "soon": false}
        ]
    }"#;
    let catalog = parse_bytes(json).unwrap();
    let soon = catalog.coming_soon_entries();
    assert_eq!(soon.len(), 1);
    assert_eq!(soon[0].primary.id, "soon-game");
}

#[test]
fn de_arc_entries_streams_empty_and_multiple_entries_with_roundtrip() {
    let empty = parse_bytes(br#"{"apps": []}"#).unwrap();
    assert!(empty.apps.is_empty());

    let json = br#"{
        "catalogVersion": 1,
        "apps": [
            {"id": "a", "name": "Alpha", "origin": "n64"},
            {"id": "b", "name": "Beta", "origin": "ps2", "stars": 42}
        ]
    }"#;
    let parsed = parse_bytes(json).unwrap();
    assert_eq!(parsed.apps.len(), 2);
    assert_eq!(parsed.apps[0].id, "a");
    assert_eq!(parsed.apps[1].id, "b");
    assert_eq!(parsed.apps[1].stars, Some(42));

    let encoded = serde_json::to_vec(&parsed).unwrap();
    let reparsed = parse_bytes(&encoded).unwrap();
    assert_eq!(reparsed.apps.len(), 2);
    assert_eq!(reparsed.apps[0].name, "Alpha");
    assert_eq!(reparsed.apps[1].name, "Beta");
}

#[test]
fn tolerates_schema_type_drift_across_all_catalog_fields() {
    let json = br#"{
        "catalogVersion": true,
        "platform": 42,
        "updated": ["2026-12-09"],
        "origins": [
            null,
            true,
            {"id": "n64", "name": "Nintendo 64"},
            {"id": 123, "name": false}
        ],
        "titles": [
            "stray",
            {
                "id": "t1",
                "name": "Title One",
                "origin": true,
                "pick": 99,
                "why": {"nested": "ignored"},
                "pc": ["drifted", null, 42, false, {"k": "v"}]
            }
        ],
        "apps": [
            null,
            true,
            "not-an-entry",
            {
                "id": "drifted",
                "name": "Drifted Entry",
                "game": true,
                "title": 123,
                "origin": ["n64"],
                "repo": {"owner": "a"},
                "gitlab": false,
                "server": true,
                "version": 1.5,
                "tag": false,
                "released": 2026,
                "size": true,
                "downloads": [],
                "stars": {"bad": 1},
                "blurb": false,
                "adds": 0,
                "description": ["line1"],
                "needs": true,
                "author": 7,
                "icon": false,
                "cover": 1,
                "hero": [],
                "logo": {},
                "systems": ["linux", null, true, 5, "windows"],
                "assets": {"linux": "app.AppImage", "bad_bool": true, "bad_obj": {}},
                "files": {
                    "linux": {"name": true, "sha256": "deadbeef", "scan": 1},
                    "stray": true
                },
                "features": false,
                "tags": {"not": "a-list"},
                "license": true,
                "genre": 42,
                "soon": "yes",
                "boot": {
                    "kind": true,
                    "start": 123,
                    "start_is": false,
                    "files": {
                        "how": 99,
                        "folder": true,
                        "flag": [],
                        "env": {},
                        "accepts": 0,
                        "what": false
                    },
                    "player_note": true
                },
                "support": {
                    "sdk": true,
                    "easy_setup": 1,
                    "settings": [],
                    "verified": false
                },
                "about": {
                    "summary": true,
                    "developer": 1,
                    "publisher": [],
                    "released": 1998,
                    "genres": ["Action", 12, null],
                    "modes": false,
                    "rating": true,
                    "series": false,
                    "url": 404
                },
                "handheld": {
                    "ok": "yes",
                    "devices": ["Steam Deck", false, 3],
                    "n": true
                }
            },
            {
                "id": "php-empty-structs",
                "name": "PHP Empty Arrays",
                "boot": [],
                "support": true,
                "about": [],
                "handheld": false
            },
            {
                "id": "unknown-enums",
                "name": "Future Enum Values",
                "boot": {
                    "kind": "future-bundle",
                    "start_is": "future-runner",
                    "files": {"how": "future-mode"}
                }
            }
        ]
    }"#;

    let catalog = parse_bytes(json).unwrap();
    assert_eq!(catalog.catalog_version, 0);
    assert_eq!(catalog.platform, None);
    assert_eq!(catalog.updated, None);
    assert_eq!(catalog.origins.len(), 2);
    assert_eq!(catalog.origins[0].id, "n64");
    assert_eq!(catalog.origins[1].id, "");
    assert_eq!(catalog.titles.len(), 1);
    assert_eq!(catalog.titles[0].pc, vec!["drifted"]);

    assert_eq!(catalog.apps.len(), 3);

    let drifted = &catalog.apps[0];
    assert_eq!(drifted.id, "drifted");
    assert_eq!(drifted.server, None);
    assert_eq!(drifted.size, None);
    assert_eq!(drifted.downloads, None);
    assert_eq!(drifted.stars, None);
    assert!(!drifted.soon);
    assert_eq!(drifted.systems, vec!["linux", "windows"]);
    assert_eq!(drifted.assets.len(), 1);
    assert_eq!(drifted.assets["linux"], "app.AppImage");
    assert_eq!(drifted.files.len(), 1);
    assert_eq!(drifted.files["linux"].name, None);
    assert_eq!(drifted.files["linux"].sha256.as_deref(), Some("deadbeef"));
    assert_eq!(drifted.files["linux"].scan, None);
    assert!(drifted.features.is_empty());
    assert!(drifted.tags.is_empty());

    let boot = drifted.boot.as_ref().unwrap();
    assert_eq!(boot.kind, BootKind::Unknown);
    assert_eq!(boot.start, None);
    assert_eq!(boot.start_is, None);
    assert_eq!(boot.player_note, None);
    let boot_files = boot.files.as_ref().unwrap();
    assert_eq!(boot_files.how, FileMode::Unknown);
    assert_eq!(boot_files.folder, None);

    let about = drifted.about.as_ref().unwrap();
    assert_eq!(about.genres, vec!["Action"]);
    assert!(about.modes.is_empty());
    assert_eq!(about.rating, None);

    let handheld = drifted.handheld.as_ref().unwrap();
    assert!(!handheld.ok);
    assert_eq!(handheld.devices, vec!["Steam Deck"]);
    assert_eq!(handheld.reports, None);

    let php_empty = &catalog.apps[1];
    assert_eq!(php_empty.boot, None);
    assert_eq!(php_empty.support, None);
    assert_eq!(php_empty.about, None);
    assert_eq!(php_empty.handheld, None);

    let future = &catalog.apps[2];
    let future_boot = future.boot.as_ref().unwrap();
    assert_eq!(future_boot.kind, BootKind::Unknown);
    assert_eq!(future_boot.start_is, Some(StartIs::Unknown));
    assert_eq!(future_boot.files.as_ref().unwrap().how, FileMode::Unknown);
}

#[test]
fn tolerates_non_sequence_top_level_collections() {
    let json = br#"{
        "apps": false,
        "origins": null,
        "titles": {}
    }"#;
    let catalog = parse_bytes(json).unwrap();
    assert!(catalog.apps.is_empty());
    assert!(catalog.origins.is_empty());
    assert!(catalog.titles.is_empty());
}

#[test]
fn rejects_invalid_or_non_object_json() {
    assert!(parse_bytes(br#"{"apps": [{"id": "truncated""#).is_err());
    assert!(parse_bytes(br#"[]"#).is_err());
    assert!(parse_bytes(br#"<html>502 Bad Gateway</html>"#).is_err());
}

#[test]
fn accepts_catalog_above_legacy_16_mib_cap() {
    const TARGET_BYTES: usize = 17 * 1024 * 1024;
    let prefix = br#"{"apps":[{"id":"large","name":"Large Catalog"}]}"#;
    let mut payload = Vec::with_capacity(TARGET_BYTES);
    payload.extend_from_slice(&prefix[..prefix.len() - 1]);
    payload.resize(TARGET_BYTES - 1, b' ');
    payload.push(b'}');

    let catalog = parse_bytes(&payload).unwrap();
    assert_eq!(catalog.apps.len(), 1);
    assert_eq!(catalog.apps[0].id, "large");
}

#[test]
fn rejects_catalog_above_max_catalog_bytes() {
    let oversized = vec![b' '; MAX_CATALOG_BYTES + 1];
    let err = parse_bytes(&oversized).unwrap_err();
    assert!(
        err.to_string().contains("48 MiB safety limit"),
        "unexpected error: {err:#}"
    );
}

#[test]
fn supports_replaced_ids_os_specific_tags_scan_verification_and_streaming_reader() {
    let json = br#"\xEF\xBB\xBF"#;
    let _ = json;
    let payload = [
        b"\xEF\xBB\xBF".as_slice(),
        br#"{
            "replaced": {"old-soh": "soh", "cycle-a": "cycle-b", "cycle-b": "cycle-a"},
            "apps": [{
                "id": "soh",
                "name": "Ship of Harkinian",
                "repo": "HarbourMasters/Shipwright",
                "tag": "9.3.1",
                "linux_tag": "9.3.2-linux",
                "windows_tag": "9.3.1-win",
                "files": {
                    "linux": {"name": "soh.AppImage", "sha256": "aa", "scan": "green"},
                    "windows": {"name": "soh.zip", "sha256": "bb", "scan": "yellow", "reviewed": true},
                    "macos": {"name": "soh.dmg", "sha256": "cc", "scan": "pending", "reviewed": false}
                }
            }]
        }"#,
    ]
    .concat();

    let cat = parse_reader(std::io::Cursor::new(&payload)).unwrap();
    let soh = cat.find("old-soh").unwrap();
    assert_eq!(soh.id, "soh");
    assert_eq!(cat.resolve_id("cycle-a"), "cycle-a");
    assert_eq!(soh.tag_for_os(crate::Os::Linux), Some("9.3.2-linux"));
    assert_eq!(soh.tag_for_os(crate::Os::Windows), Some("9.3.1-win"));
    assert_eq!(soh.tag_for_os(crate::Os::Mac), Some("9.3.1"));

    assert!(soh.files["linux"].is_verified());
    assert!(!soh.files["linux"].is_blocked_unverified());
    assert!(soh.files["windows"].is_verified());
    assert!(!soh.files["windows"].is_blocked_unverified());
    assert!(!soh.files["macos"].is_verified());
    assert!(soh.files["macos"].is_blocked_unverified());
}

#[test]
fn matches_project_key_matches_project_key_across_hosts() {
    let entries = [
        CatalogEntry {
            id: "gh".into(),
            repo: Some("HarbourMasters/Shipwright".into()),
            ..Default::default()
        },
        CatalogEntry {
            id: "gl".into(),
            gitlab: Some("/OpenMW/openmw/".into()),
            ..Default::default()
        },
        CatalogEntry {
            id: "custom".into(),
            server: Some("https://codeberg.org/".into()),
            repo: Some("/Team/Port/".into()),
            ..Default::default()
        },
        CatalogEntry {
            id: "empty".into(),
            ..Default::default()
        },
    ];
    for entry in &entries {
        if let Some(key) = entry.project_key() {
            assert!(
                entry.matches_project_key(&key),
                "expected {} to match {}",
                entry.id,
                key
            );
            assert!(!entry.matches_project_key("github.com/other/repo"));
        } else {
            assert!(!entry.matches_project_key("github.com/other/repo"));
        }
    }
    let cat = Catalog {
        apps: entries.into_iter().map(Arc::new).collect(),
        ..Default::default()
    };
    assert_eq!(
        cat.find_by_repo("harbourmasters/shipwright")
            .map(|e| e.id.as_str()),
        Some("gh")
    );
}

#[test]
fn parses_banners_banner_info_apps_min_forgejo_and_keeps_cross_origin_titles_separate() {
    let sha = "a1".repeat(32);
    let json = serde_json::json!({
        "origins": [
            {"id": "n64", "name": "Nintendo 64"},
            {"id": "switch2", "name": "Nintendo Switch 2"}
        ],
        "titles": [
            {
                "id": "oot",
                "name": "The Legend of Zelda: Ocarina of Time",
                "origin": "n64",
                "pick": "pc:shipwright",
                "pc": ["shipwright", "longshot"]
            }
        ],
        "banner": ["longshot", "shipwright"],
        "banners": {
            "linux": ["longshot", "shipwright"],
            "windows": ["shipwright"]
        },
        "bannerInfo": {
            "longshot": {"tag": "Trending", "kind": "rising", "rank": 1},
            "shipwright": {"tag": "Playing Now", "kind": "playing"}
        },
        "apps": [
            {
                "id": "shipwright",
                "name": "Ship of Harkinian",
                "title": "oot",
                "origin": "n64",
                "repo": "HarbourMasters/Shipwright",
                "systems": ["linux", "windows"]
            }
        ],
        "apps_min": [
            {
                "min": "99.0.0",
                "apps": [
                    {
                        "id": "android-only",
                        "name": "Android Port",
                        "origin": "gc",
                        "repo": "team/android",
                        "systems": ["android"]
                    }
                ]
            },
            {
                "min": "0.90.0-beta.44",
                "apps": [
                    {
                        "id": "longshot",
                        "name": "Longshot",
                        "game": "The Legend of Zelda: Ocarina of Time",
                        "title": "oot",
                        "origin": "switch2",
                        "host": "forgejo",
                        "repo": "git.magicbean.dev/MagicBeanDev/Longshot",
                        "tag": "v4.3.1",
                        "players": 7752,
                        "systems": ["windows", "linux"],
                        "files": {
                            "linux": {
                                "name": "longshot-linux.zip",
                                "sha256": sha,
                                "scan": "green"
                            }
                        }
                    },
                    {
                        "id": "unverified-forgejo",
                        "name": "Unverified",
                        "origin": "switch2",
                        "host": "forgejo",
                        "repo": "git.example.org/team/app",
                        "systems": ["linux"],
                        "files": {
                            "linux": {
                                "name": "app.zip",
                                "sha256": sha,
                                "scan": "pending"
                            }
                        }
                    }
                ]
            }
        ]
    });
    let bytes = serde_json::to_vec(&json).unwrap();
    let cat = parse_bytes(&bytes).unwrap();
    assert_eq!(cat.banner, vec!["longshot", "shipwright"]);
    assert_eq!(cat.banners["linux"], vec!["longshot", "shipwright"]);
    assert_eq!(cat.banner_info["longshot"].kind.as_deref(), Some("rising"));
    assert_eq!(cat.banner_info["longshot"].rank, Some(1));
    assert!(cat.find("android-only").is_none());
    assert!(cat.find("unverified-forgejo").is_none());

    let ls = cat
        .find("longshot")
        .expect("longshot absorbed from apps_min");
    assert_eq!(
        ls.forgejo_repo(),
        Some(("git.magicbean.dev", "MagicBeanDev", "Longshot"))
    );
    assert_eq!(
        ls.repo_url().as_deref(),
        Some("https://git.magicbean.dev/MagicBeanDev/Longshot")
    );
    assert_eq!(
        ls.project_key().as_deref(),
        Some("git.magicbean.dev/magicbeandev/longshot")
    );
    assert!(ls.matches_project_key("git.magicbean.dev/magicbeandev/longshot"));

    let grouped = cat.grouped_entries(false);
    assert_eq!(
        grouped.len(),
        2,
        "Switch 2 Longshot must not be folded into N64 Shipwright"
    );
    let ids: Vec<&str> = grouped.iter().map(|g| g.primary.id.as_str()).collect();
    assert!(ids.contains(&"shipwright"));
    assert!(ids.contains(&"longshot"));
}
