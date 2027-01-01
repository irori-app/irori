//! Regression cases retained from the v1 extension service.

mod manifest {
    use crate::*;

    #[test]
    fn accepts_v1_manifest_and_ignores_unknown_keys() {
        let json = br#"{
            "manifest_version": 1,
            "id": "community.midnight-shelf",
            "name": "Midnight Shelf",
            "version": "1.0.0",
            "author": "Test",
            "license": "MIT",
            "targets": ["desktop", "bigpicture"],
            "future_field": true
        }"#;
        let m = PackManifest::parse_bytes(json).unwrap();
        assert_eq!(m.id, "community.midnight-shelf");
        assert_eq!(m.targets, vec![PackTarget::Desktop, PackTarget::Bigpicture]);
        assert!(m.extra.contains_key("future_field"));
    }

    #[test]
    fn rejects_unknown_manifest_version_and_path_traversal_id() {
        let bad_ver = br#"{
            "manifest_version": 99,
            "id": "community.midnight",
            "name": "Midnight",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;
        assert!(PackManifest::parse_bytes(bad_ver).is_err());

        let bad_id = br#"{
            "manifest_version": 1,
            "id": "../escape",
            "name": "Bad",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;
        assert!(PackManifest::parse_bytes(bad_id).is_err());
    }
}

mod contrast {
    use crate::*;

    #[test]
    fn enforces_wcag_contrast_and_auto_adjusts_failing_pairs() {
        let ratio = validate_palette_pair("text", "#FFFFFF", "#121216", WCAG_TEXT_MIN).unwrap();
        assert!(ratio > 15.0);
        assert!(validate_palette_pair("low", "#555555", "#444444", WCAG_TEXT_MIN).is_err());

        let adjusted =
            adjust_foreground_for_contrast((0x55, 0x55, 0x55), (0x44, 0x44, 0x44), WCAG_TEXT_MIN);
        assert!(contrast_ratio(adjusted, (0x44, 0x44, 0x44)) >= WCAG_TEXT_MIN);
    }

    #[test]
    fn accounts_for_alpha_channel_in_hex_colors() {
        // Near-invisible white over black must fail WCAG contrast instead of passing at 21:1.
        assert!(validate_palette_pair("text", "#FFFFFF01", "#000000", WCAG_TEXT_MIN).is_err());
        assert!(validate_palette_pair("ui", "#FFFFFF01", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("text", "#FFFFFF02", "#000000", WCAG_TEXT_MIN).is_err());
        assert!(validate_palette_pair("ui", "#FFFFFF02", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("zero", "#FFFFFF00", "#000000", WCAG_UI_MIN).is_err());
        assert!(validate_palette_pair("quarter", "#FFFFFF40", "#000000", WCAG_UI_MIN).is_err());

        // Semi-transparent foreground that still composites above 4.5:1 passes.
        let half = validate_palette_pair("half", "#FFFFFF80", "#000000", WCAG_TEXT_MIN).unwrap();
        assert!((WCAG_TEXT_MIN..6.0).contains(&half));

        // Fully opaque #RRGGBBAA matches #RRGGBB.
        let opaque =
            validate_palette_pair("opaque", "#FFFFFFFF", "#000000FF", WCAG_TEXT_MIN).unwrap();
        assert!((opaque - 21.0).abs() < 0.01);

        // Translucent background is checked against worst-case light/dark backdrops.
        assert!(validate_palette_pair("clear-bg", "#FFFFFF", "#00000002", WCAG_TEXT_MIN).is_err());

        // Malformed alpha digits are rejected by both parsers.
        assert!(parse_hex_rgba("#FFFFFFZZ").is_err());
        assert!(parse_hex_rgb("#FFFFFFZZ").is_err());
    }
}

mod archive {
    use std::io::Write as _;

    use crate::archive::staging_dir_name;
    use crate::*;
    use std::path::Path;

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default();
        for (name, bytes) in entries {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn installs_valid_pack_and_rejects_traversal_and_low_contrast() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        let good_zip = tmp.path().join("good.irori-pack.zip");
        write_zip(
            &good_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.midnight",
                        "name": "Midnight",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#121216","foreground":"#F2F2F7","accent":"#5DA9FF"}"##,
                ),
            ],
        );
        let installed = install_pack_archive(&good_zip, &packs_root).unwrap();
        assert_eq!(installed.manifest.id, "community.midnight");
        assert!(installed.dir.join("desktop/palette.json").is_file());

        let service = PacksService::new(packs_root.clone());
        let local::LocalReview::Pack(reviewed) = local::review_local_source(&good_zip).unwrap()
        else {
            panic!("expected a visual pack");
        };
        let saved = installed.dir.join("unrelated.txt");
        std::fs::write(&saved, b"keep").unwrap();
        assert!(reviewed.install(&service).is_err());
        assert_eq!(std::fs::read(saved).unwrap(), b"keep");
        service.uninstall(&reviewed.manifest().id).unwrap();
        assert!(service.list_installed().is_empty());
        std::fs::write(&good_zip, b"changed after review").unwrap();
        reviewed.install(&service).unwrap();
        assert_eq!(service.list_installed().len(), 1);

        // Path traversal rejected.
        let bad_path_zip = tmp.path().join("traversal.irori-pack.zip");
        write_zip(
            &bad_path_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.bad",
                        "name": "Bad",
                        "version": "1.0.0",
                        "targets": ["desktop"]
                    }"#,
                ),
                ("../escape.txt", b"nope"),
            ],
        );
        assert!(install_pack_archive(&bad_path_zip, &packs_root).is_err());

        // Low-contrast palette rejected cleanly.
        let low_contrast_zip = tmp.path().join("low.irori-pack.zip");
        write_zip(
            &low_contrast_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.low",
                        "name": "Low",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#222222","foreground":"#2A2A2A"}"##,
                ),
            ],
        );
        assert!(install_pack_archive(&low_contrast_zip, &packs_root).is_err());

        // Confined uninstall refuses escaping paths and removes valid packs cleanly.
        let outside = tmp.path().join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let escaped = packs_root.join("community.midnight/../../outside");
        assert!(uninstall_pack_dir(&packs_root, &escaped).is_err());
        assert!(outside.is_dir());
        assert!(uninstall_pack_dir(&packs_root, &packs_root).is_err());
        uninstall_pack_dir(&packs_root, &installed.dir).unwrap();
        assert!(!installed.dir.exists());
    }

    #[test]
    fn rejects_duplicate_entries_and_case_insensitive_collisions() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        let manifest = br#"{
            "manifest_version": 1,
            "id": "community.collide",
            "name": "Collide",
            "version": "1.0.0",
            "targets": ["desktop"]
        }"#;

        // Exact normalized duplicate (`manifest.json` and `./manifest.json`) rejected.
        let norm_dup_zip = tmp.path().join("norm-dup.irori-pack.zip");
        write_zip(
            &norm_dup_zip,
            &[("manifest.json", manifest), ("./manifest.json", manifest)],
        );
        let err = install_pack_archive(&norm_dup_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Raw byte-identical duplicate ZIP entry (as crafted by external tools) rejected.
        let raw_dup_zip = tmp.path().join("raw-dup.irori-pack.zip");
        write_zip(
            &raw_dup_zip,
            &[("manifest.json", manifest), ("Xanifest.json", manifest)],
        );
        let mut raw_bytes = std::fs::read(&raw_dup_zip).unwrap();
        let needle = b"Xanifest.json";
        let repl = b"manifest.json";
        for i in 0..=raw_bytes.len().saturating_sub(needle.len()) {
            if &raw_bytes[i..i + needle.len()] == needle {
                raw_bytes[i..i + needle.len()].copy_from_slice(repl);
            }
        }
        std::fs::write(&raw_dup_zip, raw_bytes).unwrap();
        let err = install_pack_archive(&raw_dup_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Case-insensitive root collision (`Manifest.json` vs `manifest.json`) rejected.
        let case_zip = tmp.path().join("case.irori-pack.zip");
        write_zip(
            &case_zip,
            &[("manifest.json", manifest), ("Manifest.json", b"{}")],
        );
        let err = install_pack_archive(&case_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("duplicate or case-colliding"),
            "unexpected error: {err:#}"
        );

        // Case-insensitive nested collision rejected.
        let nested_zip = tmp.path().join("nested.irori-pack.zip");
        write_zip(
            &nested_zip,
            &[
                ("manifest.json", manifest),
                ("desktop/palette.json", b"{}"),
                ("Desktop/Palette.json", b"{}"),
            ],
        );
        assert!(install_pack_archive(&nested_zip, &packs_root).is_err());

        // File vs directory prefix collision rejected.
        let prefix_zip = tmp.path().join("prefix.irori-pack.zip");
        write_zip(
            &prefix_zip,
            &[
                ("manifest.json", manifest),
                ("desktop", b"file"),
                ("Desktop/palette.json", b"{}"),
            ],
        );
        assert!(install_pack_archive(&prefix_zip, &packs_root).is_err());
    }

    #[test]
    fn staging_dir_uses_unique_uuid_suffix() {
        let first = staging_dir_name("community.midnight");
        let second = staging_dir_name("community.midnight");
        assert_ne!(first, second);
        let suffix = first
            .strip_prefix(".staging-community.midnight-")
            .expect("uuid staging prefix");
        assert!(uuid::Uuid::parse_str(suffix).is_ok());
    }

    #[test]
    fn rejects_decompression_ratio_bomb_and_alpha_invisible_palette() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");

        // 512 KiB of zeros deflates to ~550 bytes (ratio ~950:1 > 100:1).
        let bomb_payload = vec![0u8; 512 * 1024];
        let bomb_zip = tmp.path().join("bomb.irori-pack.zip");
        {
            let file = std::fs::File::create(&bomb_zip).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("manifest.json", opts).unwrap();
            zip.write_all(
                br#"{
                    "manifest_version": 1,
                    "id": "community.bomb",
                    "name": "Bomb",
                    "version": "1.0.0",
                    "targets": ["desktop"]
                }"#,
            )
            .unwrap();
            zip.start_file("assets/zeros.bin", opts).unwrap();
            zip.write_all(&bomb_payload).unwrap();
            zip.finish().unwrap();
        }
        let err = install_pack_archive(&bomb_zip, &packs_root).unwrap_err();
        assert!(
            format!("{err:#}").contains("decompression ratio"),
            "unexpected error: {err:#}"
        );
        // No leftover staging directories remain after rejection.
        let leftover: Vec<_> = std::fs::read_dir(&packs_root).unwrap().flatten().collect();
        assert!(leftover.is_empty());

        // Archive palette with near-transparent foreground fails contrast check.
        let alpha_zip = tmp.path().join("alpha.irori-pack.zip");
        write_zip(
            &alpha_zip,
            &[
                (
                    "manifest.json",
                    br#"{
                        "manifest_version": 1,
                        "id": "community.alpha",
                        "name": "Alpha",
                        "version": "1.0.0",
                        "targets": ["desktop"],
                        "desktop": { "palette": "desktop/palette.json" }
                    }"#,
                ),
                (
                    "desktop/palette.json",
                    br##"{"background":"#000000","foreground":"#FFFFFF02"}"##,
                ),
            ],
        );
        assert!(install_pack_archive(&alpha_zip, &packs_root).is_err());
    }
}

mod inventory {
    use crate::*;
    use std::path::Path;

    fn write_manifest(dir: &Path, id: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let json = format!(
            r#"{{
                "manifest_version": 1,
                "id": "{id}",
                "name": "Pack {id}",
                "version": "1.0.0",
                "targets": ["desktop"]
            }}"#
        );
        std::fs::write(dir.join("manifest.json"), json).unwrap();
    }

    #[test]
    fn list_installed_rejects_mismatched_dir_name_and_staging_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        write_manifest(&packs_root.join("community.good"), "community.good");
        write_manifest(&packs_root.join("spoofed.dir"), "community.spoofed");
        write_manifest(
            &packs_root.join(".staging-community.good-1234"),
            "community.good",
        );

        let svc = PacksService::new(packs_root);
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.good");
    }

    #[cfg(unix)]
    #[test]
    fn list_installed_rejects_symlinks_for_pack_dir_manifest_and_root() {
        let tmp = tempfile::tempdir().unwrap();
        let packs_root = tmp.path().join("packs");
        let outside = tmp.path().join("outside");
        write_manifest(&outside.join("community.linked"), "community.linked");
        write_manifest(&packs_root.join("community.valid"), "community.valid");

        // Symlinked pack directory must be ignored.
        std::os::unix::fs::symlink(
            outside.join("community.linked"),
            packs_root.join("community.linked"),
        )
        .unwrap();

        // Real directory with symlinked manifest.json must be ignored.
        let sym_manifest_dir = packs_root.join("community.symmanifest");
        std::fs::create_dir_all(&sym_manifest_dir).unwrap();
        write_manifest(&outside.join("target"), "community.symmanifest");
        std::os::unix::fs::symlink(
            outside.join("target/manifest.json"),
            sym_manifest_dir.join("manifest.json"),
        )
        .unwrap();

        let svc = PacksService::new(packs_root.clone());
        let listed = svc.list_installed();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].manifest.id, "community.valid");

        // Symlinked packs_root itself must yield an empty list.
        let linked_root = tmp.path().join("linked-packs");
        std::os::unix::fs::symlink(&packs_root, &linked_root).unwrap();
        assert!(PacksService::new(linked_root).list_installed().is_empty());
    }
}
