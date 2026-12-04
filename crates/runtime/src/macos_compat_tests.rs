//! Offline tests for macOS Wine-Staging, Sikarugir `WS12`, DXMT, and MetalFX.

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

fn touch(p: &Path, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

fn ga(name: &str, ts: Option<&str>) -> GhAsset {
    GhAsset {
        name: name.into(),
        browser_download_url: format!("https://github.com/t/r/releases/download/v1.0/{name}"),
        size: 100,
        updated_at: ts.map(str::to_string),
    }
}

fn gr(tag: &str, pre: bool, assets: Vec<GhAsset>) -> GhRelease {
    GhRelease {
        tag_name: tag.into(),
        published_at: Some("2026-10-25T10:00:00Z".into()),
        html_url: format!("https://github.com/t/r/releases/tag/{tag}"),
        draft: false,
        prerelease: pre,
        assets,
    }
}

fn wine(bin: impl Into<String>, kind: WineKind) -> WineInstallation {
    WineInstallation {
        bin: bin.into(),
        kind,
        ..Default::default()
    }
}

fn populate_dxmt(root: &Path, nv: bool) {
    touch(&root.join("x86_64-unix/winemetal.so"), b"macho");
    for dll in ["d3d10core.dll", "d3d11.dll", "dxgi.dll", "winemetal.dll"] {
        touch(&root.join("x86_64-windows").join(dll), b"pe64");
        touch(&root.join("i386-windows").join(dll), b"pe32");
    }
    if nv {
        touch(&root.join("x86_64-windows/nvngx.dll"), b"dxmt-nv");
        touch(&root.join("x86_64-windows/nvapi64.dll"), b"dxmt-nv");
    }
}

#[test]
fn mac_sources_layouts_and_wow64_discovery() {
    use ReleaseKind::*;
    assert!(ReleaseKind::for_host(HostPlatform::Windows).is_empty());
    let mac = [GamePortingToolkit, Sikarugir, WineCrossover, WineStagingMac];
    assert_eq!(ReleaseKind::for_host(HostPlatform::Mac), &mac);
    let chk = |k: ReleaseKind, tag: &str, names: &[&str], want: &str| {
        let f = vec![gr(tag, false, names.iter().map(|n| ga(n, None)).collect())];
        let a = releases_from_github(k, f.clone(), "aarch64");
        assert!(a.len() == 2 && a[1].download.ends_with(want) && a[0].kind == k.type_str());
        assert!(releases_from_github(k, f, "x86_64").is_empty() == (k == GamePortingToolkit));
    };
    let cx = ["Wine-Crossover-23.7.1-1.tar.xz"];
    let gp = ["game-porting-toolkit-3.0-3.tar.xz"];
    let s11 = [
        "wine-devel-11.21-macos-x64.tar.xz",
        "wine-staging-11.21-macos-x64.tar.xz",
    ];
    let s10 = [
        "wine-devel-10.18-osx64.tar.xz",
        "wine-staging-10.18-osx64.tar.xz",
    ];
    chk(WineCrossover, "23.7.1-1", &cx, "23.7.1-1.tar.xz");
    chk(WineStagingMac, "11.21", &s11, "11.21-macos-x64.tar.xz");
    chk(WineStagingMac, "10.18", &s10, "10.18-osx64.tar.xz");
    chk(GamePortingToolkit, "GPTK-3.0-3", &gp, "3.0-3.tar.xz");

    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let p = |s: &str| d.join(s);
    let sw = p("Wine Staging.app/Contents/Resources/wine/bin/wine");
    touch(&sw, b"");
    assert_eq!(wine_app_bin(&p("Wine Staging.app")), Some(sw));
    let w64 = p("Wine Stable.app/Contents/Resources/wine/bin/wine64");
    touch(&p("Wine Stable.app/Contents/Resources/wine/bin/wine"), b"");
    touch(&w64, b"");
    assert_eq!(wine_app_bin(&p("Wine Stable.app")), Some(w64));
    assert_eq!(wine_app_bin(&p("Wine Devel.app")), None);

    let lat = p("Wine-Crossover-latest");
    touch(&lat.join("Contents/Resources/wine/bin/wine64"), b"");
    let xml = b"<plist version=\"1.0\"><dict><key>CFBundleShortVersionString</key><string>23.7.1</string></dict></plist>";
    touch(&lat.join("Contents/Info.plist"), xml);
    let cxl = wine_build(&lat, "Wine-Crossover-latest").name;
    let cxn = wine_build(&p("cx"), "Wine-Crossover-23.7.1").name;
    assert!(cxl == "Wine-Crossover-latest (23.7.1)" && cxn == "Wine-Crossover-23.7.1");
    let sik = p("Sikarugir-latest");
    touch(&sik.join("bin/wine"), b"");
    touch(&sik.join("version"), b"WS12WineSikarugir11.0_1\n");
    let sn = wine_build(&sik, "Sikarugir-latest").name;
    let gn = wine_build(&p("GE-latest"), "GE-latest").name;
    assert!(sn == "Sikarugir-latest (WS12WineSikarugir11.0_1)" && gn == "GE-latest");
}

#[test]
fn sikarugir_engines_and_macho_candidates() {
    let raw = "#\nWS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS11WineCX23.7.1_1\n\n\
               WS12WineCX24.0.7_7\nWS12WineCX23.7.1_4\nWS12WineSikarugir11.0_1\n../WS12B\nWS12/S\n";
    let exp = [
        "WS12WineSikarugir11.0_1",
        "WS12WineSikarugir10.0_8",
        "WS12WineCX24.0.7_7",
        "WS12WineCX23.7.1_4",
    ];
    assert_eq!(sikarugir::parse_engine_list(raw), exp);
    assert!(sikarugir::parse_engine_list("WS11WineCX22.1.1\n").is_empty());
    let sk = ReleaseKind::Sikarugir;
    assert!(sk.list_url(50) == sikarugir::RELEASE_URL && !sk.is_proton());
    assert_eq!(ReleaseKind::from_type("Sikarugir"), Some(sk));

    let items = [
        ("WS12WineCX23.7.1_4.tar.xz", "2026-04-03T12:00:00Z"),
        ("WS12WineCX24.0.7_7.tar.xz", "2025-11-20T12:00:00Z"),
        ("WS12WineSikarugir10.0_8.tar.xz", "2026-10-02T23:13:00Z"),
        ("WS12WineSikarugir11.0_1.tar.xz", "2026-10-01T01:30:00Z"),
        ("WS12WineSikarugir11.0_1.sha256sum", "2026-10-01T01:30:00Z"),
        ("WS11WineCX22.1.1.tar.xz", "2026-10-15T12:00:00Z"),
        ("WS12WineUnlisted9.0.tar.xz", "2026-10-20T12:00:00Z"),
    ];
    let gh = gr("v1.0", false, items.map(|(n, d)| ga(n, Some(d))).into());
    let list = "WS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS12WineCX24.0.7_7\n\
                WS12WineCX23.7.1_4\nWS12Missing\nWS11WineCX22.1.1\n";
    let rels = sikarugir::releases_from_release(gh.clone(), Some(list));
    let vers: Vec<&str> = rels.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(vers, [&["Sikarugir-latest"][..], &exp].concat());
    assert!(rels[0].download == rels[1].download && rels[1].date == "2026-10-01");
    assert!(rels[1].checksum.ends_with(".sha256sum"));
    assert_eq!(
        sikarugir::releases_from_release(gh.clone(), Some("<html>"))
            .get(1)
            .unwrap()
            .version,
        exp[0]
    );
    let fb = sikarugir::releases_from_release(gh, None);
    assert!(fb.iter().all(|r| !r.version.starts_with("WS11")) && fb[1].version == exp[0]);

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let eng = d.join(exp[0]);
    let _ = ["bin/wine", "bin/wineserver", "dxmt_extescape"].map(|f| touch(&eng.join(f), b""));
    let rec = Release {
        version: exp[0].into(),
        kind: "Sikarugir".into(),
        install_dir: Some(eng.to_string_lossy().into()),
        is_installed: Some(true),
        ..Default::default()
    };
    let app = AppSettings {
        compat_tools_path: "/mnt/compat".into(),
        ..Default::default()
    };
    assert_eq!(install_base(&rec, &app), Path::new("/mnt/compat/wine"));
    let inst = rec.installation().unwrap();
    assert!(inst.kind == WineKind::Wine && is_valid(&inst) && sikarugir::has_dxmt_extescape(&inst));

    let m64 = [0xcf, 0xfa, 0xed, 0xfe, 0, 0, 0, 0];
    let fat = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];
    let java = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61];
    assert!(sikarugir::is_macho_magic(&m64) && sikarugir::is_macho_magic(&fat));
    assert!(!sikarugir::is_macho_magic(&java) && !sikarugir::is_macho_magic(b"MZ\x90\x00"));
    let scan = d.join("scan");
    let want: Vec<PathBuf> = [
        "Contents/MacOS/wine",
        "bin/wine",
        "lib/MoltenVK.framework/Versions/A/MoltenVK",
        "lib/libwine.dylib",
        "x86_64-unix/winemetal.so",
    ]
    .map(|r| scan.join(r))
    .into();
    want.iter().for_each(|p| touch(p, &fat));
    let _ = [
        ("bin/wineboot", &b"#!/bin/sh\n"[..]),
        ("bin/Main.class", &java),
        ("x86_64-windows/d3d11.dll", b"MZ\x90\x00"),
    ]
    .map(|(f, b)| touch(&scan.join(f), b));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&want[1], scan.join("bin/wine64")).unwrap();
    assert_eq!(sikarugir::collect_macho_candidates(&scan), want);
}

#[test]
fn dxmt_layout_conflicts_prefix_and_metalfx() {
    let rels = vec![
        gr(
            "v0.70-rc1",
            true,
            vec![ga("dxmt-v0.70-rc1-builtin.tar.gz", None)],
        ),
        gr(
            "v0.60",
            false,
            vec![
                ga("dxmt-v0.60.tar.gz", None),
                ga("dxmt-v0.60-builtin.tar.gz", None),
            ],
        ),
        gr("v0.50", false, vec![ga("dxmt-v0.50.tar.gz", None)]),
    ];
    let a = dxmt::select_builtin_asset(&rels[1].assets).unwrap();
    assert_eq!(a.name, "dxmt-v0.60-builtin.tar.gz");
    assert!(dxmt::select_builtin_asset(&rels[2].assets).is_none());
    assert_eq!(dxmt::installable_tags(&rels), vec!["v0.60"]);

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let nested = d.join("staging");
    populate_dxmt(&nested.join("dxmt-v0.60-builtin"), true);
    assert!(!dxmt::is_valid_dxmt_dir(&nested));
    dxmt::normalize_extracted_root(&nested).unwrap();
    assert!(dxmt::is_valid_dxmt_dir(&nested));
    let stems = dxmt::builtin_dll_stems(&nested);
    assert_eq!(stems, ["d3d10core", "d3d11", "dxgi", "winemetal"]);
    touch(&d.join("broken/x86_64-windows/d3d11.dll"), b"pe64");
    assert!(dxmt::normalize_extracted_root(&d.join("broken")).is_err());

    touch(&d.join("sik/dxmt_extescape"), b"");
    let sik = wine(d.join("sik/bin/wine").to_string_lossy(), WineKind::Wine);
    let ok = Compatibility::Supported { extescape: true };
    assert_eq!(dxmt::check_wine_compatibility(&sik), ok);
    touch(&d.join("d3dm/lib/external/d3d11.dll"), b"d3dm");
    let d3dm = wine(d.join("d3dm/bin/wine64").to_string_lossy(), WineKind::Wine);
    let gptk = wine("/gptk/bin/wine64", WineKind::Toolkit);
    let cx = wine("/cx/bin/wine", WineKind::Crossover);
    let bad = [&d3dm, &gptk, &cx];
    assert!(bad.iter().all(|w| matches!(
        dxmt::check_wine_compatibility(w),
        Compatibility::Unavailable(_)
    )));
    assert_eq!(
        dxmt::prepend_colon_path("/dxmt", "/a:/dxmt:/b"),
        "/dxmt:/a:/b"
    );
    let mut vars = EnvMap::new();
    vars.insert(
        "WINEDLLOVERRIDES".into(),
        "dinput8=n,b;d3d11=n;dxgi=n,b".into(),
    );
    let app_dx = dxmt::Applied {
        dll_dir: Some(PathBuf::from("/tools/dxmt/v60")),
        dlls: stems,
        unavailable: None,
    };
    app_dx.add_to(&mut vars, Some("/host/pre"), Some("/host/lib"));
    assert!(
        vars["WINEDLLPATH_PREPEND"] == "/tools/dxmt/v60:/host/pre"
            && vars["WINEDLLPATH"] == "/tools/dxmt/v60:/host/lib"
    );
    let ov = &vars["WINEDLLOVERRIDES"];
    let exp_ov = [
        "dinput8=n,b",
        "d3d10core=b",
        "d3d11=b",
        "dxgi=b",
        "winemetal=b",
    ];
    assert!(
        exp_ov.iter().all(|s| ov.contains(s))
            && !ov.contains("d3d11=n")
            && !ov.contains("dxgi=n,b")
    );

    let w = wine(d.join("wine/bin/wine").to_string_lossy(), WineKind::Wine);
    let root = d.join("tools/dxmt");
    let v60 = root.join("dxmt-v0.60-builtin");
    populate_dxmt(&v60, true);
    touch(&root.join("latest_dxmt"), b"dxmt-v0.60-builtin\n");
    let mut gs = GameSettings {
        use_dxmt: true,
        metal_fx_dlss: true,
        ..Default::default()
    };
    let plan = dxmt::planned_in(&root, &w, &gs);
    assert!(plan.dll_dir.as_deref() == Some(v60.as_path()) && plan.unavailable.is_none());
    assert!(metalfx::translation_with_dxmt(&w, None).is_none());
    assert!(
        metalfx::planned_with_dxmt(&w, None, true)
            .unavailable
            .is_some()
    );
    let tr = metalfx::translation_with_dxmt(&w, plan.dll_dir.as_deref());
    assert!(matches!(tr, Some(Translation::Dxmt { .. })));
    let fx = metalfx::planned_with_dxmt(&w, plan.dll_dir.as_deref(), true);
    assert!(fx.switch == Some("DXMT_ENABLE_NVEXT") && fx.unavailable.is_none());
    let v40 = root.join("dxmt-v0.40-builtin");
    populate_dxmt(&v40, false);
    assert!(metalfx::translation_with_dxmt(&w, Some(&v40)).is_none());
    gs.use_dxmt = false;
    assert_eq!(dxmt::planned_in(&root, &w, &gs), dxmt::Applied::default());
    let bad_dir = d.join("bad");
    touch(
        &bad_dir.join("latest_dxmt"),
        b"../tools/dxmt/dxmt-v0.60-builtin\n",
    );
    gs.use_dxmt = true;
    assert_eq!(
        dxmt::planned_in(&bad_dir, &w, &gs),
        dxmt::Applied::default()
    );

    let pfx = d.join("pfx");
    let (s32, s64) = (
        pfx.join("drive_c/windows/system32"),
        pfx.join("drive_c/windows/syswow64"),
    );
    let rd = |p: PathBuf| std::fs::read(p).unwrap();
    touch(&s32.join("d3d11.dll"), b"wine-stub");
    touch(&s64.join("winemetal.dll"), b"prior-32");
    let rec = dxmt::install_prefix_files(&pfx, &v60).unwrap();
    assert!(rec.len() == 2 && rd(s32.join("winemetal.dll")) == b"pe64");
    assert!(rd(s64.join("winemetal.dll")) == b"pe32" && rd(s32.join("d3d11.dll")) == b"wine-stub");
    assert_eq!(dxmt::install_prefix_files(&pfx, &v60).unwrap(), rec);
    assert!(dxmt::remove_prefix_files(&pfx).unwrap() && !s32.join("winemetal.dll").exists());
    assert!(
        rd(s64.join("winemetal.dll")) == b"prior-32" && !dxmt::remove_prefix_files(&pfx).unwrap()
    );

    let qp = format!("'{}'", d.join("q wine/bin/wine").display());
    let qw = wine(qp, WineKind::Wine);
    for f in ["winemetal.dll", "nvngx.dll", "nvapi64.dll"] {
        touch(&d.join("q wine/lib/wine/x86_64-windows").join(f), b"dxmt");
    }
    assert!(matches!(
        metalfx::translation(&qw),
        Some(Translation::Dxmt { .. })
    ));
}
