//! Offline cross-platform tests for macOS compatibility runtimes (Wine-Staging,
//! Sikarugir `WS12`, DXMT `WINEDLLPATH` + builtin overrides, and MetalFX DLSS).

use std::path::{Path, PathBuf};

use irori_core::{AppSettings, GameSettings, HostPlatform, WineInstallation, WineKind};

use crate::discovery::{is_valid, wine_app_bin, wine_build};
use crate::dxmt::{self, Compatibility};
use crate::env::EnvMap;
use crate::manager::{
    GhAsset, GhRelease, Release, ReleaseKind, install_base, releases_from_github,
};
use crate::metalfx::{self, Translation};
use crate::sikarugir;

fn touch(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn asset(name: &str, updated_at: Option<&str>) -> GhAsset {
    GhAsset {
        name: name.into(),
        browser_download_url: format!("https://github.com/t/r/releases/download/v1.0/{name}"),
        size: 100,
        updated_at: updated_at.map(str::to_string),
    }
}

fn rel(tag: &str, pre: bool, assets: &[&str]) -> GhRelease {
    GhRelease {
        tag_name: tag.into(),
        published_at: Some("2026-10-25T10:00:00Z".into()),
        html_url: format!("https://github.com/t/r/releases/tag/{tag}"),
        draft: false,
        prerelease: pre,
        assets: assets.iter().map(|n| asset(n, None)).collect(),
    }
}

fn mk_wine(bin: impl Into<String>, kind: WineKind) -> WineInstallation {
    WineInstallation {
        bin: bin.into(),
        kind,
        ..Default::default()
    }
}

fn populate_dxmt(root: &Path, with_nvext: bool) {
    touch(&root.join("x86_64-unix/winemetal.so"), b"macho");
    for dll in ["d3d10core.dll", "d3d11.dll", "dxgi.dll", "winemetal.dll"] {
        touch(&root.join("x86_64-windows").join(dll), b"pe64");
        touch(&root.join("i386-windows").join(dll), b"pe32");
    }
    if with_nvext {
        touch(&root.join("x86_64-windows/nvngx.dll"), b"dxmt-ngx");
        touch(&root.join("x86_64-windows/nvapi64.dll"), b"dxmt-nvapi");
    }
}

#[test]
fn mac_sources_and_asset_architectures() {
    use ReleaseKind::*;
    assert!(ReleaseKind::for_host(HostPlatform::Windows).is_empty());
    let mac = [GamePortingToolkit, Sikarugir, WineCrossover, WineStagingMac];
    assert_eq!(ReleaseKind::for_host(HostPlatform::Mac), &mac);
    let cases: &[(ReleaseKind, &str, &[&str], &str)] = &[
        (
            WineCrossover,
            "23.7.1-1",
            &["Wine-Crossover-23.7.1-1.tar.xz"],
            "Wine-Crossover-23.7.1-1.tar.xz",
        ),
        (
            WineStagingMac,
            "11.21",
            &[
                "wine-devel-11.21-macos-x64.tar.xz",
                "wine-staging-11.21-macos-x64.tar.xz",
            ],
            "wine-staging-11.21-macos-x64.tar.xz",
        ),
        (
            WineStagingMac,
            "10.18",
            &[
                "wine-devel-10.18-osx64.tar.xz",
                "wine-staging-10.18-osx64.tar.xz",
            ],
            "wine-staging-10.18-osx64.tar.xz",
        ),
        (
            GamePortingToolkit,
            "Game-Porting-Toolkit-3.0-3",
            &["game-porting-toolkit-3.0-3.tar.xz"],
            "game-porting-toolkit-3.0-3.tar.xz",
        ),
    ];
    for &(kind, tag, assets, selected) in cases {
        let fixture = vec![rel(tag, false, assets)];
        let arm = releases_from_github(kind, fixture.clone(), "aarch64");
        assert_eq!(arm.len(), 2, "failed for {kind:?} {tag}");
        assert!(
            arm[1].download.ends_with(selected),
            "got {}",
            arm[1].download
        );
        assert_eq!(arm[0].kind, kind.type_str());
        let intel = releases_from_github(kind, fixture, "x86_64");
        assert_eq!(intel.is_empty(), kind == GamePortingToolkit);
    }
}

#[test]
fn mac_bundle_runtime_layouts_and_wow64_wine_app_discovery() {
    let layouts = [
        "Contents/Resources/wine",
        "Wine.app/Contents/Resources/wine",
        "Contents/Resources",
        "wswine.bundle",
        "",
    ];
    for layout in layouts {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join(layout);
        touch(&root.join("bin/wine64"), b"");
        touch(&root.join("bin/wineserver"), b"");
        let inst = wine_build(dir.path(), "macOS Wine");
        assert_eq!(Path::new(&inst.bin), root.join("bin/wine64"));
        assert!(is_valid(&inst));
    }

    let apps = tempfile::tempdir().unwrap();
    let p = apps.path();
    let staging = p.join("Wine Staging.app");
    let staging_wine = staging.join("Contents/Resources/wine/bin/wine");
    touch(&staging_wine, b"");
    assert_eq!(wine_app_bin(&staging), Some(staging_wine));

    let stable = p.join("Wine Stable.app");
    let stable_w64 = stable.join("Contents/Resources/wine/bin/wine64");
    touch(&stable.join("Contents/Resources/wine/bin/wine"), b"");
    touch(&stable_w64, b"");
    assert_eq!(wine_app_bin(&stable), Some(stable_w64));

    let empty = p.join("Wine Devel.app");
    std::fs::create_dir_all(empty.join("Contents/Resources")).unwrap();
    assert_eq!(wine_app_bin(&empty), None);
}

#[test]
fn latest_builds_show_the_version_they_hold() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let latest = d.join("Wine-Crossover-latest");
    touch(&latest.join("Contents/Resources/wine/bin/wine64"), b"");
    let mut info = plist::Dictionary::new();
    info.insert("CFBundleShortVersionString".into(), "23.7.1".into());
    plist::Value::Dictionary(info)
        .to_file_xml(latest.join("Contents/Info.plist"))
        .unwrap();
    let numbered = d.join("Wine-Crossover-23.7.1");
    std::fs::create_dir_all(&numbered).unwrap();
    assert_eq!(
        wine_build(&latest, "Wine-Crossover-latest").name,
        "Wine-Crossover-latest (23.7.1)"
    );
    assert_eq!(
        wine_build(&numbered, "Wine-Crossover-23.7.1").name,
        "Wine-Crossover-23.7.1"
    );

    let sik = d.join("Sikarugir-latest");
    touch(&sik.join("bin/wine"), b"");
    touch(&sik.join("version"), b"WS12WineSikarugir11.0_1\n");
    let got = wine_build(&sik, "Sikarugir-latest").name;
    assert_eq!(got, "Sikarugir-latest (WS12WineSikarugir11.0_1)");

    let bare = d.join("GE-latest");
    touch(&bare.join("bin/wine"), b"");
    assert_eq!(wine_build(&bare, "GE-latest").name, "GE-latest");
}

#[test]
fn sikarugir_engine_list_and_single_release_mapping() {
    let raw = "# engines\nWS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS11WineCX23.7.1_1\n\nWS12WineCX24.0.7_7\nWS12WineCX23.7.1_4\nWS12WineSikarugir11.0_1\n../WS12Bad\nWS12/Sub\n";
    let expected = [
        "WS12WineSikarugir11.0_1",
        "WS12WineSikarugir10.0_8",
        "WS12WineCX24.0.7_7",
        "WS12WineCX23.7.1_4",
    ];
    assert_eq!(sikarugir::parse_engine_list(raw), expected);
    assert!(sikarugir::parse_engine_list("WS11WineCX22.1.1\n").is_empty());
    assert_eq!(ReleaseKind::Sikarugir.list_url(50), sikarugir::RELEASE_URL);
    assert!(!ReleaseKind::Sikarugir.is_proton());
    assert_eq!(
        ReleaseKind::from_type("Sikarugir"),
        Some(ReleaseKind::Sikarugir)
    );

    let d1 = Some("2026-02-01T12:00:00Z");
    let d2 = Some("2026-03-01T12:00:00Z");
    let d3 = Some("2026-03-10T12:00:00Z");
    let gh = GhRelease {
        tag_name: "v1.0".into(),
        published_at: Some("2025-01-01T00:00:00Z".into()),
        html_url: "https://github.com/Sikarugir-App/Engines/releases/tag/v1.0".into(),
        draft: false,
        prerelease: false,
        assets: vec![
            asset("WS12WineCX23.7.1_4.tar.xz", d1),
            asset("WS12WineCX24.0.7_7.tar.xz", d2),
            asset("WS12WineSikarugir10.0_8.tar.xz", d3),
            asset("WS12WineSikarugir11.0_1.tar.xz", d3),
            asset("WS12WineSikarugir11.0_1.sha256sum", d3),
            asset("WS11WineCX22.1.1.tar.xz", Some("2026-03-15T12:00:00Z")),
            asset("WS12WineUnlisted9.0.tar.xz", Some("2026-03-20T12:00:00Z")),
        ],
    };
    let list = "WS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS12WineCX24.0.7_7\nWS12WineCX23.7.1_4\nWS12Missing\nWS11WineCX22.1.1\n";
    let releases = sikarugir::releases_from_release(gh.clone(), Some(list));
    let versions: Vec<&str> = releases.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(versions, [&["Sikarugir-latest"][..], &expected].concat());
    assert_eq!(releases[0].download, releases[1].download);
    assert_eq!(releases[1].date, "2026-03-10");
    assert!(releases[1].checksum.ends_with(".sha256sum"));

    let fallback = sikarugir::releases_from_release(gh, None);
    assert!(fallback.iter().all(|r| !r.version.starts_with("WS11")));
    assert!(fallback.iter().any(|r| r.version == "WS12WineUnlisted9.0"));

    let app = AppSettings {
        compat_tools_path: "/mnt/compat".into(),
        ..Default::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let engine = dir.path().join("WS12WineSikarugir11.0_1");
    touch(&engine.join("bin/wine"), b"");
    touch(&engine.join("bin/wineserver"), b"");
    touch(&engine.join("dxmt_extescape"), b"");
    let rec = Release {
        version: "WS12WineSikarugir11.0_1".into(),
        kind: "Sikarugir".into(),
        install_dir: Some(engine.to_string_lossy().into_owned()),
        is_installed: Some(true),
        ..Default::default()
    };
    assert_eq!(install_base(&rec, &app), Path::new("/mnt/compat/wine"));
    let inst = rec.installation().expect("installed Sikarugir wine");
    assert_eq!(inst.kind, WineKind::Wine);
    assert!(is_valid(&inst) && sikarugir::has_dxmt_extescape(&inst));
}

#[test]
fn sikarugir_macho_candidate_detection_skips_scripts_dlls_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let macho64 = [0xcf, 0xfa, 0xed, 0xfe, 0, 0, 0, 0];
    let fat_macho = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 0];
    assert!(sikarugir::is_macho_magic(&macho64) && sikarugir::is_macho_magic(&fat_macho));
    assert!(!sikarugir::is_macho_magic(b"MZ\x90\x00") && !sikarugir::is_macho_magic(b"#!/bin/sh"));

    let wine_bin = d.join("bin/wine");
    let so = d.join("x86_64-unix/winemetal.so");
    let dylib = d.join("lib/libwine.dylib");
    touch(&wine_bin, &macho64);
    touch(&d.join("bin/wineboot"), b"#!/bin/sh\n");
    touch(&so, &fat_macho);
    touch(&dylib, &macho64);
    touch(&d.join("x86_64-windows/d3d11.dll"), b"MZ\x90\x00");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&wine_bin, d.join("bin/wine64")).unwrap();

    assert_eq!(
        sikarugir::collect_macho_candidates(d),
        vec![wine_bin, dylib, so]
    );
}

#[test]
fn dxmt_assets_layout_and_conflicts() {
    let releases = vec![
        rel("v0.70-rc1", true, &["dxmt-v0.70-rc1-builtin.tar.gz"]),
        rel(
            "v0.60",
            false,
            &["dxmt-v0.60.tar.gz", "dxmt-v0.60-builtin.tar.gz"],
        ),
        rel("v0.50", false, &["dxmt-v0.50.tar.gz"]),
    ];
    let picked = dxmt::select_builtin_asset(&releases[1].assets).unwrap();
    assert_eq!(picked.name, "dxmt-v0.60-builtin.tar.gz");
    assert!(dxmt::select_builtin_asset(&releases[2].assets).is_none());
    assert_eq!(dxmt::installable_tags(&releases), vec!["v0.60"]);

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let nested = d.join("staging");
    populate_dxmt(&nested.join("dxmt-v0.60-builtin"), true);
    assert!(!dxmt::is_valid_dxmt_dir(&nested));
    dxmt::normalize_extracted_root(&nested).unwrap();
    assert!(dxmt::is_valid_dxmt_dir(&nested));
    assert_eq!(
        dxmt::builtin_dll_stems(&nested),
        ["d3d10core", "d3d11", "dxgi", "winemetal"]
    );

    let broken = d.join("broken");
    touch(&broken.join("x86_64-windows/d3d11.dll"), b"pe64");
    assert!(dxmt::normalize_extracted_root(&broken).is_err());

    touch(&d.join("sik/dxmt_extescape"), b"");
    let sik = mk_wine(d.join("sik/bin/wine").to_string_lossy(), WineKind::Wine);
    assert_eq!(
        dxmt::check_wine_compatibility(&sik),
        Compatibility::Supported { extescape: true }
    );

    touch(&d.join("d3dm/lib/external/d3d11.dll"), b"d3dm");
    let d3dm = mk_wine(d.join("d3dm/bin/wine64").to_string_lossy(), WineKind::Wine);
    let gptk = mk_wine("/gptk/bin/wine64", WineKind::Toolkit);
    let cx = mk_wine("/cx/bin/wine", WineKind::Crossover);
    for w in [&d3dm, &gptk, &cx] {
        assert!(matches!(
            dxmt::check_wine_compatibility(w),
            Compatibility::Unavailable(_)
        ));
    }

    assert_eq!(
        dxmt::prepend_colon_path("/dxmt", "/other:/dxmt:/more"),
        "/dxmt:/other:/more"
    );
    let mut vars = EnvMap::from([(
        "WINEDLLOVERRIDES".into(),
        "dinput8=n,b;d3d11=n;dxgi=n,b".into(),
    )]);
    dxmt::Applied {
        dll_dir: Some(PathBuf::from("/tools/dxmt/dxmt-v0.60-builtin")),
        dlls: ["d3d10core", "d3d11", "dxgi", "winemetal"]
            .map(str::to_string)
            .into(),
        unavailable: None,
    }
    .add_to(&mut vars, Some("/host/wine/lib"));
    assert_eq!(
        vars["WINEDLLPATH"],
        "/tools/dxmt/dxmt-v0.60-builtin:/host/wine/lib"
    );
    let ov = &vars["WINEDLLOVERRIDES"];
    for expected in [
        "dinput8=n,b",
        "d3d10core=b",
        "d3d11=b",
        "dxgi=b",
        "winemetal=b",
    ] {
        assert!(ov.contains(expected), "{ov}");
    }
    assert!(!ov.contains("d3d11=n") && !ov.contains("dxgi=n,b"), "{ov}");
}

#[test]
fn dxmt_planned_and_metalfx_dlss_integration() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let wine = mk_wine(d.join("wine/bin/wine").to_string_lossy(), WineKind::Wine);
    let dxmt_root = d.join("tools/dxmt");
    let dxmt_v = dxmt_root.join("dxmt-v0.60-builtin");
    populate_dxmt(&dxmt_v, true);
    touch(&dxmt_root.join("latest_dxmt"), b"dxmt-v0.60-builtin\n");

    let mut gs = GameSettings {
        use_dxmt: true,
        metal_fx_dlss: true,
        ..Default::default()
    };
    let plan = dxmt::planned_in(&dxmt_root, &wine, &gs);
    assert_eq!(plan.dll_dir.as_deref(), Some(dxmt_v.as_path()));
    assert_eq!(plan.unavailable, None);

    assert!(metalfx::translation_with_dxmt(&wine, None).is_none());
    assert!(
        metalfx::planned_with_dxmt(&wine, None, true)
            .unavailable
            .is_some()
    );
    let found = metalfx::translation_with_dxmt(&wine, plan.dll_dir.as_deref());
    assert!(matches!(found, Some(Translation::Dxmt { .. })));
    let fx = metalfx::planned_with_dxmt(&wine, plan.dll_dir.as_deref(), true);
    assert_eq!(fx.switch, Some("DXMT_ENABLE_NVEXT"));
    assert_eq!(fx.unavailable, None);

    let old_dxmt = dxmt_root.join("dxmt-v0.40-builtin");
    populate_dxmt(&old_dxmt, false);
    assert!(metalfx::translation_with_dxmt(&wine, Some(&old_dxmt)).is_none());

    gs.use_dxmt = false;
    assert_eq!(
        dxmt::planned_in(&dxmt_root, &wine, &gs),
        dxmt::Applied::default()
    );
}
