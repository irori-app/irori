use super::get;

#[test]
fn wave1_engines_defaults_and_host_fallbacks() {
    use crate::{EngineRef, Host, Os, RecommendationReason};

    let _ = crate::test_root("wave1-defaults");
    let linux_x64 = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    let linux_arm = Host {
        os: Os::Linux,
        arch: "aarch64",
    };
    let mac_arm = Host {
        os: Os::Macos,
        arch: "aarch64",
    };
    let mac_x64 = Host {
        os: Os::Macos,
        arch: "x86_64",
    };
    let win_x64 = Host {
        os: Os::Windows,
        arch: "x86_64",
    };
    let win_arm = Host {
        os: Os::Windows,
        arch: "aarch64",
    };

    let choice_strings = |sys_id: &str| -> Vec<String> {
        crate::choices_for(sys_id)
            .iter()
            .map(|r| r.to_string())
            .collect()
    };
    let pick = |sys_id: &str, host: Host, has_flatpak: bool| -> Option<String> {
        crate::default_choice_for_host(sys_id, None, host, has_flatpak, |_| false)
            .map(|c| c.to_string())
    };

    // Saturn: Ymir recommended for accuracy on every host.
    assert_eq!(
        choice_strings("saturn"),
        [
            "ymir",
            "retroarch:mednafen_saturn",
            "retroarch:yabasanshiro"
        ]
    );
    let saturn = get("saturn").unwrap();
    assert_eq!(saturn.recommended_reason, RecommendationReason::Accuracy);
    for host in [linux_x64, linux_arm, mac_arm, mac_x64, win_x64, win_arm] {
        assert_eq!(pick("saturn", host, false).as_deref(), Some("ymir"));
    }

    // Jaguar: BigPEmu (closed-source) recommended for compatibility on Linux/Windows;
    // falls back to RetroArch Virtual Jaguar on macOS where BigPEmu has no desktop build.
    assert_eq!(
        choice_strings("jaguar"),
        ["bigpemu", "retroarch:virtualjaguar"]
    );
    let jaguar = get("jaguar").unwrap();
    assert_eq!(
        jaguar.recommended_reason,
        RecommendationReason::Compatibility
    );
    assert!(crate::engine("bigpemu").unwrap().is_closed_source());
    for host in [linux_x64, linux_arm, win_x64, win_arm] {
        assert_eq!(pick("jaguar", host, false).as_deref(), Some("bigpemu"));
    }
    for host in [mac_arm, mac_x64] {
        assert_eq!(
            pick("jaguar", host, false).as_deref(),
            Some("retroarch:virtualjaguar")
        );
        let fallback = jaguar.recommended_engine_for(host, false).unwrap();
        assert_eq!(fallback.to_string(), "retroarch:virtualjaguar");
        assert_eq!(
            jaguar.recommendation_reason_for(&fallback),
            RecommendationReason::Default
        );
    }

    // MSX: openMSX recommended for accuracy on macOS, Windows x64, and Linux with Flatpak;
    // falls back to RetroArch blueMSX on Linux x64 without Flatpak.
    assert_eq!(
        choice_strings("msx"),
        ["openmsx", "retroarch:bluemsx", "ares"]
    );
    let msx = get("msx").unwrap();
    assert_eq!(msx.recommended_reason, RecommendationReason::Accuracy);
    assert_eq!(pick("msx", linux_x64, true).as_deref(), Some("openmsx"));
    assert_eq!(
        pick("msx", linux_x64, false).as_deref(),
        Some("retroarch:bluemsx")
    );
    assert_eq!(pick("msx", mac_arm, false).as_deref(), Some("openmsx"));
    assert_eq!(pick("msx", win_x64, false).as_deref(), Some("openmsx"));

    // N64, GB/GBC, NAOMI, and all 14 ares systems.
    assert_eq!(
        choice_strings("n64"),
        ["retroarch:mupen64plus_next", "gopher64", "rmg", "ares"]
    );
    for gb_sys in ["gb", "gbc"] {
        assert_eq!(
            choice_strings(gb_sys),
            ["mgba", "retroarch:gambatte", "sameboy", "retroarch:sameboy"]
        );
    }
    let ra = crate::engine("retroarch").unwrap();
    let sameboy_core = ra.core("sameboy").expect("sameboy libretro core");
    assert_eq!(sameboy_core.systems, ["gb", "gbc"]);

    assert_eq!(choice_strings("naomi"), ["flycast", "retroarch:flycast"]);

    for ares_sys in [
        "n64",
        "snes",
        "genesis",
        "segacd",
        "32x",
        "sms",
        "gamegear",
        "sg1000",
        "pce",
        "pcecd",
        "wonderswan",
        "ngp",
        "coleco",
        "msx",
    ] {
        assert!(
            choice_strings(ares_sys).iter().any(|c| c == "ares"),
            "ares missing from {ares_sys}"
        );
    }

    // Existing per-system / per-game user choices stay intact.
    for (sys_id, kept) in [
        ("saturn", "retroarch:mednafen_saturn"),
        ("jaguar", "retroarch:virtualjaguar"),
        ("msx", "retroarch:bluemsx"),
        ("naomi", "retroarch:flycast"),
        ("n64", "gopher64"),
        ("gb", "retroarch:gambatte"),
    ] {
        let picked = crate::default_choice_for_host(sys_id, Some(kept), linux_x64, true, |_| false);
        assert_eq!(picked, EngineRef::parse(kept));
    }
}

#[test]
fn wave1_engine_manifests_match_verified_release_assets() {
    use crate::{Host, Os};

    let _ = crate::test_root("wave1-assets");
    let cases: &[(&str, Os, &str, &str)] = &[
        (
            "ymir",
            Os::Linux,
            "x86_64",
            "ymir-linux-x86_64-SSE2-v0.4.1.tar.xz",
        ),
        (
            "ymir",
            Os::Linux,
            "aarch64",
            "ymir-linux-AArch64-NEON-v0.4.1.tar.xz",
        ),
        ("ymir", Os::Macos, "aarch64", "ymir-macos-arm64-v0.4.1.zip"),
        ("ymir", Os::Macos, "x86_64", "ymir-macos-x64-v0.4.1.zip"),
        (
            "ymir",
            Os::Windows,
            "x86_64",
            "ymir-windows-x86_64-SSE2-v0.4.1.zip",
        ),
        (
            "ymir",
            Os::Windows,
            "aarch64",
            "ymir-windows-ARM64-v0.4.1.zip",
        ),
        (
            "bigpemu",
            Os::Linux,
            "x86_64",
            "https://www.richwhitehouse.com/jaguar/builds/BigPEmu_Linux64_v1221.tar.gz",
        ),
        (
            "bigpemu",
            Os::Linux,
            "aarch64",
            "https://www.richwhitehouse.com/jaguar/builds/BigPEmu_LinuxARM64_v1221.tar.gz",
        ),
        (
            "bigpemu",
            Os::Windows,
            "x86_64",
            "https://www.richwhitehouse.com/jaguar/builds/BigPEmu_v1221.zip",
        ),
        (
            "bigpemu",
            Os::Windows,
            "aarch64",
            "https://www.richwhitehouse.com/jaguar/builds/BigPEmu_WinARM64_v1221.zip",
        ),
        ("ares", Os::Macos, "aarch64", "ares-macos-universal.zip"),
        ("ares", Os::Macos, "x86_64", "ares-macos-universal.zip"),
        ("ares", Os::Windows, "x86_64", "ares-windows-x64.zip"),
        (
            "ares",
            Os::Windows,
            "aarch64",
            "ares-windows-clang-cl-arm64.zip",
        ),
        (
            "rmg",
            Os::Linux,
            "x86_64",
            "RMG-Portable-Linux64-v0.9.1.AppImage",
        ),
        (
            "rmg",
            Os::Windows,
            "x86_64",
            "RMG-Portable-Windows64-v0.9.1.zip",
        ),
        ("sameboy", Os::Macos, "aarch64", "sameboy_cocoa_v1.0.5.zip"),
        ("sameboy", Os::Macos, "x86_64", "sameboy_cocoa_v1.0.5.zip"),
        (
            "sameboy",
            Os::Windows,
            "x86_64",
            "sameboy_winsdl_v1.0.5.zip",
        ),
        (
            "openmsx",
            Os::Macos,
            "aarch64",
            "openmsx-22.0-mac-aarch64-bin.dmg",
        ),
        (
            "openmsx",
            Os::Macos,
            "x86_64",
            "openmsx-22.0-mac-x86_64-bin.dmg",
        ),
        (
            "openmsx",
            Os::Windows,
            "x86_64",
            "openmsx-22.0-windows-vc-x64-bin.zip",
        ),
    ];
    for &(id, os, arch, asset) in cases {
        let m = crate::engine(id).unwrap_or_else(|| panic!("missing manifest {id}"));
        let host = Host { os, arch };
        let pattern = m
            .sources
            .iter()
            .find_map(|s| s.asset_for(host))
            .unwrap_or_else(|| panic!("{id} missing asset pattern for {os:?} {arch}"));
        assert!(
            regex::Regex::new(pattern).unwrap().is_match(asset),
            "{id}: pattern {pattern} did not match {asset}"
        );
    }

    // Negative regex checks: debug/dev/secondary assets must not match.
    let rejected: &[(&str, Os, &str, &str)] = &[
        (
            "bigpemu",
            Os::Windows,
            "x86_64",
            "https://www.richwhitehouse.com/jaguar/builds/BigPEmu_v1221-DEV.zip",
        ),
        (
            "sameboy",
            Os::Windows,
            "x86_64",
            "sameboy_winsdl_v1.0.3.zip.js",
        ),
        ("ares", Os::Windows, "x86_64", "ares-windows-x64-PDBs.zip"),
        (
            "openmsx",
            Os::Windows,
            "x86_64",
            "openmsx-22.0-windows-vc-x64-msi.zip",
        ),
    ];
    for &(id, os, arch, asset) in rejected {
        let m = crate::engine(id).unwrap();
        let pattern = m
            .sources
            .iter()
            .find_map(|s| s.asset_for(Host { os, arch }))
            .unwrap();
        assert!(
            !regex::Regex::new(pattern).unwrap().is_match(asset),
            "{id}: pattern {pattern} unexpectedly matched {asset}"
        );
    }

    // Linux 1-click Flathub install for engines without native Linux GitHub archives.
    let linux_x64 = Host {
        os: Os::Linux,
        arch: "x86_64",
    };
    for id in ["ares", "sameboy", "openmsx"] {
        let m = crate::engine(id).unwrap();
        assert!(m.installable_via_flatpak(linux_x64, true), "{id}");
        assert!(!m.installable_via_flatpak(linux_x64, false), "{id}");
    }
}

#[test]
fn wave1_engine_bios_checks_and_linking() {
    use crate::bios::{BiosIndex, IndexedFile, link_with_layout};
    use crate::launch::BiosMissing;

    let _ = crate::test_root("wave1-bios");
    let empty = BiosIndex::default();

    // openMSX boots via bundled C-BIOS; ares requires MSX, ColecoVision, and NGP BIOSes.
    let openmsx = crate::engine("openmsx").unwrap();
    let ares = crate::engine("ares").unwrap();
    let ymir = crate::engine("ymir").unwrap();
    let flycast = crate::engine("flycast").unwrap();
    let retroarch = crate::engine("retroarch").unwrap();

    assert!(BiosMissing::check_for_engine(get("msx").unwrap(), &openmsx, &empty).is_ok());
    assert!(BiosMissing::check_for_engine(get("msx").unwrap(), &ares, &empty).is_err());
    assert!(BiosMissing::check_for_engine(get("coleco").unwrap(), &ares, &empty).is_err());
    assert!(BiosMissing::check_for_engine(get("ngp").unwrap(), &ares, &empty).is_err());
    assert!(BiosMissing::check_for_engine(get("saturn").unwrap(), &ymir, &empty).is_err());

    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let make_file = |name: &str| {
        let p = src.join(name);
        std::fs::write(&p, b"bios").unwrap();
        IndexedFile {
            path: p,
            size: 4,
            mtime: 0,
            md5: String::new(),
            detected_system: None,
        }
    };
    let index = BiosIndex {
        version: crate::bios::BIOS_INDEX_VERSION,
        root: src.clone(),
        roots: vec![src.clone()],
        files: vec![
            make_file("MSX.ROM"),
            make_file("colecovision.rom"),
            make_file("ngpc_bios.rom"),
            make_file("mpr-17933.bin"),
            make_file("naomi.zip"),
        ],
    };

    assert!(BiosMissing::check_for_engine(get("msx").unwrap(), &ares, &index).is_ok());
    assert!(BiosMissing::check_for_engine(get("coleco").unwrap(), &ares, &index).is_ok());
    assert!(BiosMissing::check_for_engine(get("ngp").unwrap(), &ares, &index).is_ok());
    assert!(BiosMissing::check_for_engine(get("saturn").unwrap(), &ymir, &index).is_ok());

    // Flycast standalone ignores `naomi`'s RetroArch `dc/` subdir; RetroArch keeps `dc/`.
    let flycast_dir = dir.path().join("flycast-data");
    let ra_dir = dir.path().join("ra-system");
    let naomi = get("naomi").unwrap();
    let flycast_report =
        link_with_layout(naomi, &index, &flycast_dir, &flycast.bios_layout).unwrap();
    assert_eq!(flycast_report.linked, 1);
    assert!(flycast_dir.join("naomi.zip").exists());
    assert!(!flycast_dir.join("dc/naomi.zip").exists());

    let ra_report = link_with_layout(naomi, &index, &ra_dir, &retroarch.bios_layout).unwrap();
    assert_eq!(ra_report.linked, 1);
    assert!(ra_dir.join("dc/naomi.zip").exists());

    // openMSX links optional user MSX ROMs flat into systemroms; ares links flat into Firmware.
    let openmsx_dir = dir.path().join("openmsx-systemroms");
    let openmsx_report = link_with_layout(
        get("msx").unwrap(),
        &index,
        &openmsx_dir,
        &openmsx.bios_layout,
    )
    .unwrap();
    assert_eq!(openmsx_report.linked, 1);
    assert!(openmsx_dir.join("MSX.ROM").exists());

    let ares_dir = dir.path().join("ares-firmware");
    let ares_report =
        link_with_layout(get("coleco").unwrap(), &index, &ares_dir, &ares.bios_layout).unwrap();
    assert_eq!(ares_report.linked, 1);
    assert!(ares_dir.join("colecovision.rom").exists());
}
