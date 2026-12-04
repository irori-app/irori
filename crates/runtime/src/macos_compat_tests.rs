//! Offline tests for macOS Wine-Staging, Sikarugir `WS12`, DXMT, and MetalFX.

use std::fs;
use std::path::{Path, PathBuf};

use irori_core::{AppSettings, GameSettings, HostPlatform, WineInstallation, WineKind};

use crate::discovery::{is_valid, wine_app_bin, wine_build};
use crate::dxmt;
use crate::env::EnvMap;
use crate::manager::{
    GhAsset, GhRelease, Release, ReleaseKind, install_base, releases_from_github,
};
use crate::metalfx::{self, Translation};
use crate::sikarugir;

fn touch(p: &Path, b: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

fn gr(tag: &str, pre: bool, names: &[(&str, &str)]) -> GhRelease {
    let assets = names
        .iter()
        .map(|(n, ts)| GhAsset {
            name: (*n).into(),
            browser_download_url: format!("https://github.com/t/r/releases/download/v1.0/{n}"),
            size: 100,
            updated_at: (!ts.is_empty()).then(|| (*ts).into()),
        })
        .collect();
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
        for dll in ["nvngx.dll", "nvapi64.dll"] {
            touch(&root.join("x86_64-windows").join(dll), b"dxmt-nv");
        }
    }
}

#[test]
fn mac_sources_layouts_and_wow64_discovery() {
    use ReleaseKind::*;
    assert!(ReleaseKind::for_host(HostPlatform::Windows).is_empty());
    let mac = [GamePortingToolkit, Sikarugir, WineCrossover, WineStagingMac];
    assert_eq!(ReleaseKind::for_host(HostPlatform::Mac), &mac);
    let chk = |k: ReleaseKind, tag, names: &[(&str, &str)], want| {
        let f = vec![gr(tag, false, names)];
        let a = releases_from_github(k, f.clone(), "aarch64");
        assert!(a.len() == 2 && a[1].download.ends_with(want) && a[0].kind == k.type_str());
        assert!(releases_from_github(k, f, "x86_64").is_empty() == (k == GamePortingToolkit));
    };
    let cx = [("Wine-Crossover-23.7.1-1.tar.xz", "")];
    let s11 = [
        ("wine-devel-11.21-macos-x64.tar.xz", ""),
        ("wine-staging-11.21-macos-x64.tar.xz", ""),
    ];
    let s10 = [
        ("wine-devel-10.18-osx64.tar.xz", ""),
        ("wine-staging-10.18-osx64.tar.xz", ""),
    ];
    let gptk = [("game-porting-toolkit-3.0-3.tar.xz", "")];
    chk(WineCrossover, "23.7.1-1", &cx, "23.7.1-1.tar.xz");
    chk(WineStagingMac, "11.21", &s11, "11.21-macos-x64.tar.xz");
    chk(WineStagingMac, "10.18", &s10, "10.18-osx64.tar.xz");
    chk(GamePortingToolkit, "GPTK-3.0-3", &gptk, "3.0-3.tar.xz");

    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let app_bin = |n: &str| wine_app_bin(&d.join(n));
    let sw = d.join("Wine Staging.app/Contents/Resources/wine/bin/wine");
    touch(&sw, b"");
    assert_eq!(app_bin("Wine Staging.app"), Some(sw));
    let sb = d.join("Wine Stable.app/Contents/Resources/wine/bin");
    touch(&sb.join("wine"), b"");
    touch(&sb.join("wine64"), b"");
    assert_eq!(app_bin("Wine Stable.app"), Some(sb.join("wine64")));
    assert_eq!(app_bin("Wine Devel.app"), None);

    let lat = d.join("Wine-Crossover-latest");
    touch(&lat.join("Contents/Resources/wine/bin/wine64"), b"");
    let p =
        "<plist><dict><key>CFBundleShortVersionString</key><string>23.7.1</string></dict></plist>";
    touch(&lat.join("Contents/Info.plist"), p.as_bytes());
    let sik = d.join("Sikarugir-latest");
    touch(&sik.join("bin/wine"), b"");
    touch(&sik.join("version"), b"WS12WineSikarugir11.0_1\n");
    let nm = |p, l, w| assert_eq!(wine_build(&d.join(p), l).name, w);
    nm(
        "Wine-Crossover-latest",
        "Wine-Crossover-latest",
        "Wine-Crossover-latest (23.7.1)",
    );
    nm("cx", "Wine-Crossover-23.7.1", "Wine-Crossover-23.7.1");
    nm(
        "Sikarugir-latest",
        "Sikarugir-latest",
        "Sikarugir-latest (WS12WineSikarugir11.0_1)",
    );
    nm("GE-latest", "GE-latest", "GE-latest");
}

#[test]
fn sikarugir_engines_and_macho_candidates() {
    use sikarugir::*;
    let raw = "#\nWS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS11WineCX23.7.1_1\n\n\
               WS12WineCX24.0.7_7\nWS12WineCX23.7.1_4\nWS12WineSikarugir11.0_1\n../WS12B\nWS12/S\n";
    let exp =
        "WS12WineSikarugir11.0_1 WS12WineSikarugir10.0_8 WS12WineCX24.0.7_7 WS12WineCX23.7.1_4"
            .split(' ')
            .collect::<Vec<_>>();
    assert_eq!(parse_engine_list(raw), exp);
    assert!(parse_engine_list("WS11WineCX22.1.1\n").is_empty());
    let sk = ReleaseKind::Sikarugir;
    assert!(sk.list_url(50) == RELEASE_URL && !sk.is_proton());
    assert_eq!(ReleaseKind::from_type("Sikarugir"), Some(sk));
    let gh = gr(
        "v1.0",
        false,
        &[
            ("WS12WineCX23.7.1_4.tar.xz", "2026-04-03T12:00:00Z"),
            ("WS12WineCX24.0.7_7.tar.xz", "2025-11-20T12:00:00Z"),
            ("WS12WineSikarugir10.0_8.tar.xz", "2026-10-02T23:13:00Z"),
            ("WS12WineSikarugir11.0_1.tar.xz", "2026-10-01T01:30:00Z"),
            ("WS12WineSikarugir11.0_1.sha256sum", "2026-10-01T01:30:00Z"),
            ("WS11WineCX22.1.1.tar.xz", "2026-10-15T12:00:00Z"),
            ("WS12WineUnlisted9.0.tar.xz", "2026-10-20T12:00:00Z"),
        ],
    );
    let list = "WS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS12WineCX24.0.7_7\n\
                WS12WineCX23.7.1_4\nWS12Missing\nWS11WineCX22.1.1\n";
    let rels = releases_from_release(gh.clone(), Some(list));
    let vers: Vec<&str> = rels.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(vers, [&["Sikarugir-latest"][..], &exp].concat());
    assert!(rels[0].download == rels[1].download && rels[1].date == "2026-10-01");
    assert!(rels[1].checksum.ends_with(".sha256sum"));
    let html = releases_from_release(gh.clone(), Some("<html>"));
    assert_eq!(html[1].version, exp[0]);
    let fb = releases_from_release(gh, None);
    assert!(fb.iter().all(|r| !r.version.starts_with("WS11")) && fb[1].version == exp[0]);

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let eng = d.join(exp[0]);
    for f in ["bin/wine", "bin/wineserver", "dxmt_extescape"] {
        touch(&eng.join(f), b"");
    }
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
    assert!(inst.kind == WineKind::Wine && is_valid(&inst) && has_dxmt_extescape(&inst));

    let m64 = [0xcf, 0xfa, 0xed, 0xfe, 0, 0, 0, 0];
    let fat = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];
    let java = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61];
    assert!(is_macho_magic(&m64) && is_macho_magic(&fat));
    assert!(!is_macho_magic(&java) && !is_macho_magic(b"MZ\x90\x00"));
    let scan = d.join("scan");
    let paths = "Contents/MacOS/wine bin/wine lib/MoltenVK.framework/Versions/A/MoltenVK \
                 lib/libwine.dylib x86_64-unix/winemetal.so";
    let want: Vec<PathBuf> = paths.split(' ').map(|r| scan.join(r)).collect();
    want.iter().for_each(|p| touch(p, &fat));
    touch(&scan.join("bin/wineboot"), b"#!/bin/sh\n");
    touch(&scan.join("bin/Main.class"), &java);
    touch(&scan.join("x86_64-windows/d3d11.dll"), b"MZ\x90\x00");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&want[1], scan.join("bin/wine64")).unwrap();
    assert_eq!(collect_macho_candidates(&scan), want);
}

#[test]
fn dxmt_layout_conflicts_prefix_and_metalfx() {
    use dxmt::*;
    use metalfx::{planned_with_dxmt, translation, translation_with_dxmt};
    let a60 = [("dxmt-v0.60.tar.gz", ""), ("dxmt-v0.60-builtin.tar.gz", "")];
    let rels = vec![
        gr("v0.70-rc1", true, &[("dxmt-v0.70-rc1-builtin.tar.gz", "")]),
        gr("v0.60", false, &a60),
        gr("v0.50", false, &[("dxmt-v0.50.tar.gz", "")]),
    ];
    let p = select_builtin_asset(&rels[1].assets).unwrap();
    assert!(p.name == "dxmt-v0.60-builtin.tar.gz");
    assert!(select_builtin_asset(&rels[2].assets).is_none());
    assert_eq!(installable_tags(&rels), vec!["v0.60"]);

    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let nested = d.join("staging");
    populate_dxmt(&nested.join("dxmt-v0.60-builtin"), true);
    assert!(!is_valid_dxmt_dir(&nested));
    normalize_extracted_root(&nested).unwrap();
    let stems = builtin_dll_stems(&nested);
    assert!(is_valid_dxmt_dir(&nested) && stems == ["d3d10core", "d3d11", "dxgi", "winemetal"]);
    touch(&d.join("broken/x86_64-windows/d3d11.dll"), b"pe64");
    assert!(normalize_extracted_root(&d.join("broken")).is_err());

    let mk = |sub: &str, ntdll: Option<&[u8]>, ext: bool| {
        if ext {
            touch(&d.join(sub).join("dxmt_extescape"), b"");
        }
        if let Some(b) = ntdll {
            touch(&d.join(sub).join("lib/wine/x86_64-unix/ntdll.so"), b);
        }
        let b = d.join(sub).join("bin/wine");
        wine(b.to_string_lossy(), WineKind::Wine)
    };
    let sik = mk("sik", Some(b"elf\0WINEDLLPATH_DXMT\0"), true);
    let custom = mk("custom", Some(b"WINEDLLPATH_DXMT"), false);
    let staging = mk("staging", Some(b"WINEDLLPATH\0"), false);
    let bare = mk("bare", None, false);
    let d3dm = mk("d3dm", Some(b"WINEDLLPATH_DXMT"), false);
    touch(&d.join("d3dm/lib/external/d3d11.dll"), b"d3dm");
    let chk = check_wine_compatibility;
    assert_eq!(chk(&sik), Compatibility::Supported { extescape: true });
    assert_eq!(chk(&custom), Compatibility::Supported { extescape: false });
    let gptk = wine("/gptk/bin/wine64", WineKind::Toolkit);
    let cx = wine("/cx/bin/wine", WineKind::Crossover);
    for w in [&staging, &bare, &d3dm, &gptk, &cx] {
        assert!(matches!(chk(w), Compatibility::Unavailable(_)));
    }

    assert_eq!(prepend_colon_path("/dxmt", "/a:/dxmt:/b"), "/dxmt:/a:/b");
    let mut vars = EnvMap::new();
    let ov0 = "dinput8=n,b;d3d11=n;dxgi=n,b";
    vars.insert("WINEDLLOVERRIDES".into(), ov0.into());
    let app = Applied {
        dll_dir: Some("/tools/dxmt/v60".into()),
        dlls: stems,
        unavailable: None,
    };
    app.add_to(&mut vars, Some("/host/dxmt"));
    assert_eq!(vars["WINEDLLPATH_DXMT"], "/tools/dxmt/v60:/host/dxmt");
    assert!(!vars.contains_key("WINEDLLPATH_PREPEND") && !vars.contains_key("WINEDLLPATH"));
    let ov = &vars["WINEDLLOVERRIDES"];
    for s in "dinput8=n,b d3d10core=b d3d11=b dxgi=b winemetal=b".split(' ') {
        assert!(ov.contains(s), "{ov}");
    }
    assert!(!ov.contains("d3d11=n") && !ov.contains("dxgi=n,b"));

    let root = d.join("tools/dxmt");
    let v60 = root.join("dxmt-v0.60-builtin");
    let v40 = root.join("dxmt-v0.40-builtin");
    populate_dxmt(&v60, true);
    populate_dxmt(&v40, false);
    touch(&root.join("latest_dxmt"), b"dxmt-v0.60-builtin\n");
    let mut gs = GameSettings {
        use_dxmt: true,
        metal_fx_dlss: true,
        ..Default::default()
    };
    let plan = planned_in(&root, &sik, &gs);
    assert!(plan.dll_dir.as_deref() == Some(v60.as_path()) && plan.unavailable.is_none());
    let sp = planned_in(&root, &staging, &gs);
    assert!(sp.dll_dir.is_none() && sp.unavailable.is_some());
    assert!(translation_with_dxmt(&sik, None).is_none());
    assert!(planned_with_dxmt(&sik, None, true).unavailable.is_some());
    let tr = translation_with_dxmt(&sik, plan.dll_dir.as_deref());
    assert!(matches!(tr, Some(Translation::Dxmt { .. })));
    let fx = planned_with_dxmt(&sik, plan.dll_dir.as_deref(), true);
    assert!(fx.switch == Some("DXMT_ENABLE_NVEXT") && fx.unavailable.is_none());
    assert!(translation_with_dxmt(&sik, Some(&v40)).is_none());
    gs.use_dxmt = false;
    assert_eq!(planned_in(&root, &sik, &gs), Applied::default());
    let bad = d.join("bad");
    let trav = b"../tools/dxmt/dxmt-v0.60-builtin\n";
    touch(&bad.join("latest_dxmt"), trav);
    gs.use_dxmt = true;
    assert_eq!(planned_in(&bad, &sik, &gs), Applied::default());

    let pfx = d.join("pfx");
    let s32 = pfx.join("drive_c/windows/system32");
    let s64 = pfx.join("drive_c/windows/syswow64");
    touch(&s32.join("d3d11.dll"), b"wine-stub");
    touch(&s64.join("winemetal.dll"), b"prior-32");
    let rec = install_prefix_files(&pfx, &v60).unwrap();
    let rd = |p: PathBuf| fs::read(p).unwrap();
    assert!(rec.len() == 2 && rd(s32.join("winemetal.dll")) == b"pe64");
    assert!(rd(s64.join("winemetal.dll")) == b"pe32" && rd(s32.join("d3d11.dll")) == b"wine-stub");
    assert_eq!(install_prefix_files(&pfx, &v60).unwrap(), rec);
    assert!(remove_prefix_files(&pfx).unwrap() && !s32.join("winemetal.dll").exists());
    assert!(rd(s64.join("winemetal.dll")) == b"prior-32" && !remove_prefix_files(&pfx).unwrap());
    let qb = format!("'{}'", d.join("q wine/bin/wine").display());
    let qw = wine(qb, WineKind::Wine);
    for f in ["winemetal.dll", "nvngx.dll", "nvapi64.dll"] {
        touch(&d.join("q wine/lib/wine/x86_64-windows").join(f), b"dxmt");
    }
    assert!(matches!(translation(&qw), Some(Translation::Dxmt { .. })));
}
