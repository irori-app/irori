//! Offline tests for macOS Wine-Staging, Sikarugir `WS12`, DXMT, and MetalFX.
#![allow(
    clippy::field_reassign_with_default,
    reason = "test fixture sets selected fields after Default::default"
)]

use std::fs;
use std::path::{Path, PathBuf};

use irori_core::{HostPlatform, WineKind};
use irori_settings_schema::{AppSettings, EnvVar, GameSettings, WineInstallation};

use crate::discovery::{is_valid, wine_app_bin, wine_build};
use crate::dxmt;
use crate::env::{EnvMap, HostEnv};
use crate::manager::{
    GhAsset, GhRelease, Release, ReleaseKind, install_base, releases_from_github,
};
use crate::metalfx::{self, Translation};
use crate::sikarugir;

fn touch(p: &Path, b: &[u8]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, b).unwrap();
}

fn gr(tag: &str, pre: bool, specs: &str) -> GhRelease {
    let mk = |s: &str| {
        let (n, ts) = s.split_once('@').unwrap_or((s, ""));
        let url = format!("https://github.com/t/r/releases/download/v1.0/{n}");
        let updated_at = (!ts.is_empty()).then(|| ts.into());
        GhAsset {
            name: n.into(),
            browser_download_url: url,
            size: 100,
            updated_at,
        }
    };
    GhRelease {
        tag_name: tag.into(),
        published_at: Some("2026-10-25T10:00:00Z".into()),
        html_url: format!("https://github.com/t/r/releases/tag/{tag}"),
        draft: false,
        prerelease: pre,
        assets: specs.split_whitespace().map(mk).collect(),
    }
}

fn wine(bin: impl Into<String>, kind: WineKind) -> WineInstallation {
    let mut w = WineInstallation::default();
    (w.bin, w.kind) = (bin.into(), kind);
    w
}

fn pop_dxmt(root: &Path, nv: bool) {
    touch(&root.join("x86_64-unix/winemetal.so"), b"macho");
    for d in ["d3d10core.dll", "d3d11.dll", "dxgi.dll", "winemetal.dll"] {
        touch(&root.join("x86_64-windows").join(d), b"pe64");
        touch(&root.join("i386-windows").join(d), b"pe32");
    }
    if nv {
        touch(&root.join("x86_64-windows/nvngx.dll"), b"nv");
        touch(&root.join("x86_64-windows/nvapi64.dll"), b"nv");
    }
}

#[test]
fn mac_sources_layouts_and_wow64_discovery() {
    use ReleaseKind::*;
    let mac = [GamePortingToolkit, Sikarugir, WineCrossover, WineStagingMac];
    assert!(ReleaseKind::for_host(HostPlatform::Windows).is_empty());
    assert_eq!(ReleaseKind::for_host(HostPlatform::Mac), &mac);
    let chk = |k: ReleaseKind, tag, ns, want| {
        let f = vec![gr(tag, false, ns)];
        let a = releases_from_github(k, f.clone(), "aarch64");
        assert!(a.len() == 2 && a[1].download.ends_with(want));
        assert_eq!(a[0].kind, k.type_str());
        let x64 = releases_from_github(k, f, "x86_64").is_empty();
        assert_eq!(x64, k == GamePortingToolkit);
    };
    let s11 = "wine-devel-11.21-macos-x64.tar.xz wine-staging-11.21-macos-x64.tar.xz";
    let s10 = "wine-devel-10.18-osx64.tar.xz wine-staging-10.18-osx64.tar.xz";
    chk(
        WineCrossover,
        "23.7.1-1",
        "Wine-Crossover-23.7.1-1.tar.xz",
        "23.7.1-1.tar.xz",
    );
    chk(WineStagingMac, "11.21", s11, "11.21-macos-x64.tar.xz");
    chk(WineStagingMac, "10.18", s10, "10.18-osx64.tar.xz");
    chk(
        GamePortingToolkit,
        "GPTK-3.0-3",
        "game-porting-toolkit-3.0-3.tar.xz",
        "3.0-3.tar.xz",
    );

    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let put = |r: &str, b: &[u8]| touch(&d.join(r), b);
    let sw = "Wine Staging.app/Contents/Resources/wine/bin/wine";
    let sb = "Wine Stable.app/Contents/Resources/wine/bin";
    for f in [sw, &format!("{sb}/wine"), &format!("{sb}/wine64")] {
        put(f, b"");
    }
    assert_eq!(wine_app_bin(&d.join("Wine Staging.app")), Some(d.join(sw)));
    let sb64 = d.join(sb).join("wine64");
    assert_eq!(wine_app_bin(&d.join("Wine Stable.app")), Some(sb64));
    assert!(wine_app_bin(&d.join("Wine Devel.app")).is_none());
    let pl = b"<plist><dict><key>CFBundleShortVersionString</key>\
               <string>23.7.1</string></dict></plist>";
    let (cxl, skl) = ("Wine-Crossover-latest", "Sikarugir-latest");
    put(&format!("{cxl}/Contents/Resources/wine/bin/wine64"), b"");
    put(&format!("{cxl}/Contents/Info.plist"), pl);
    put(&format!("{skl}/bin/wine"), b"");
    put(&format!("{skl}/version"), b"WS12WineSikarugir11.0_1\n");
    let n = |sub, nm| wine_build(&d.join(sub), nm).name;
    assert_eq!(n(cxl, cxl), "Wine-Crossover-latest (23.7.1)");
    assert_eq!(n("cx", "Wine-Crossover-23.7.1"), "Wine-Crossover-23.7.1");
    assert_eq!(n(skl, skl), "Sikarugir-latest (WS12WineSikarugir11.0_1)");
    assert_eq!(n("GE-latest", "GE-latest"), "GE-latest");
}

#[test]
fn sikarugir_engines_template_env_and_macho_candidates() {
    use sikarugir::*;
    let e0 = "WS12WineSikarugir11.0_1";
    let e1 = "WS12WineSikarugir10.0_8";
    let e2 = "WS12WineCX24.0.7_7";
    let raw = "#\nWS12WineSikarugir11.0_1\nWS12WineSikarugir10.0_8\nWS11WineCX23.7.1_1\n\
               WS12WineCX24.0.7_7\nWS12WineSikarugir11.0_1\n../WS12B\n";
    let sk = ReleaseKind::Sikarugir;
    assert_eq!(parse_engine_list(raw), [e0, e1, e2]);
    assert!(parse_engine_list("WS11WineCX22.1.1\n").is_empty());
    assert!(sk.list_url(50) == RELEASE_URL && !sk.is_proton());
    assert_eq!(ReleaseKind::from_type("Sikarugir"), Some(sk));

    let specs = "WS12WineCX24.0.7_7.tar.xz@2025-11-20T12:00:00Z \
                 WS12WineSikarugir10.0_8.tar.xz@2026-10-02T23:13:00Z \
                 WS12WineSikarugir11.0_1.tar.xz@2026-10-01T01:30:00Z \
                 WS12WineSikarugir11.0_1.sha256sum@2026-10-01T01:30:00Z \
                 WS11WineCX22.1.1.tar.xz@2026-10-15T12:00:00Z \
                 WS12WineUnlisted9.0.tar.xz@2026-10-20T12:00:00Z";
    let gh = gr("v1.0", false, specs);
    let list = format!("{e0}\n{e1}\n{e2}\nWS12Missing\n");
    let rels = releases_from_release(gh.clone(), Some(&list));
    let vers: Vec<&str> = rels.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(vers, ["Sikarugir-latest", e0, e1, e2]);
    assert!(rels[0].download == rels[1].download && rels[1].date == "2026-10-01");
    assert!(rels[1].checksum.ends_with(".sha256sum"));
    assert_eq!(
        releases_from_release(gh.clone(), Some("<html>"))[1].version,
        e0
    );
    let fb = releases_from_release(gh, None);
    assert!(fb.iter().all(|r| !r.version.starts_with("WS11")) && fb[1].version == e0);

    let (tv, tu) = parse_template_version("Template-1.0.27\n").unwrap();
    assert!(tv == "Template-1.0.27" && tu.ends_with("/Template-1.0.27.tar.xz"));
    assert!(parse_template_version("../bad").is_none());

    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let put = |r: &str, b: &[u8]| touch(&d.join(r), b);
    let tpl = d.join("tpl/Template-1.0.27.app/Contents/Frameworks");
    touch(&tpl.join("libinotify.0.dylib"), b"ino");
    let gst = "GStreamer.framework/Libraries/gstreamer-1.0/libgst.dylib";
    touch(&tpl.join(gst), b"gst");
    assert_eq!(find_template_frameworks(&d.join("tpl")), Some(tpl.clone()));
    assert!(find_template_frameworks(&d.join("x")).is_none());
    put("tc/Template-1.0.27/Frameworks/libinotify.0.dylib", b"ino");
    put("tc/latest_template", b"Template-1.0.27\n");
    let cfw = d.join("tc/Template-1.0.27/Frameworks");
    assert_eq!(cached_template_frameworks(&d.join("tc")), Some(cfw));

    let eng = d.join(e0);
    for f in ["bin/wine", "bin/wineserver", "dxmt_extescape"] {
        touch(&eng.join(f), b"");
    }
    let m = b"\0WINEDLLPATH_DXMT\0SikarugirAppWine11\0";
    touch(&eng.join("lib/wine/x86_64-unix/ntdll.so"), m);
    let mut rec = Release::default();
    (rec.version, rec.kind) = (e0.into(), "Sikarugir".into());
    (rec.install_dir, rec.is_installed) = (Some(eng.to_string_lossy().into()), Some(true));
    let mut app = AppSettings::default();
    app.compat_tools_path = "/mnt/compat".into();
    let inst = rec.installation().unwrap();
    assert!(install_base(&rec, &app) == Path::new("/mnt/compat/wine") && is_valid(&inst));
    assert!(inst.kind == WineKind::Wine && has_dxmt_extescape(&inst));

    let (mut env, mut eov, mut pe) = (EnvMap::new(), EnvMap::new(), EnvMap::new());
    let (h0, g0) = (HostEnv::default(), GameSettings::default());
    let host = HostEnv::from_pairs([("DYLD_FALLBACK_LIBRARY_PATH", "/custom/lib")]);
    apply_wine_env(&mut env, &inst, Some(&tpl), &host, &g0);
    let dyld = &env["DYLD_FALLBACK_LIBRARY_PATH"];
    assert_eq!(env.get("SikarugirAppWine11").map(String::as_str), Some("1"));
    assert!(dyld.contains(tpl.to_string_lossy().as_ref()) && dyld.contains("/custom/lib"));
    assert!(dyld.contains("/usr/lib") && dyld.contains("GStreamer.framework/Libraries"));
    assert!(env["GST_PLUGIN_PATH"].ends_with("gstreamer-1.0"));
    let mut gs_ov = GameSettings::default();
    let ev = |k: &str, v: &str| EnvVar {
        key: k.into(),
        value: v.into(),
    };
    let (k1, k2) = ("SikarugirAppWine11", "DYLD_FALLBACK_LIBRARY_PATH");
    gs_ov.environment_options = vec![ev(k1, "0"), ev(k2, "/m")];
    apply_wine_env(&mut eov, &inst, Some(&tpl), &h0, &gs_ov);
    assert!(!eov.contains_key(k1) && !eov.contains_key(k2));
    let plain = wine(d.join("plain/bin/wine").to_string_lossy(), WineKind::Wine);
    apply_wine_env(&mut pe, &plain, Some(&tpl), &h0, &g0);
    assert!(pe.is_empty());

    let m64 = [0xcf, 0xfa, 0xed, 0xfe, 0, 0, 0, 0];
    let fat = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 2];
    let java = [0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 61];
    assert!(is_macho_magic(&m64) && is_macho_magic(&fat));
    assert!(!is_macho_magic(&java) && !is_macho_magic(b"MZ"));
    let scan = d.join("scan");
    let keep = "Contents/MacOS/wine bin/wine lib/MoltenVK.framework/Versions/A/MoltenVK \
                lib/libwine.dylib x86_64-unix/winemetal.so";
    let want: Vec<PathBuf> = keep.split(' ').map(|r| scan.join(r)).collect();
    want.iter().for_each(|p| touch(p, &fat));
    put("scan/bin/wineboot", b"#!/bin/sh\n");
    put("scan/bin/Main.class", &java);
    put("scan/x86_64-windows/d3d11.dll", b"MZ\x90\x00");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&want[1], scan.join("bin/wine64")).unwrap();
    assert_eq!(collect_macho_candidates(&scan), want);
}

/// The macOS `wine_env_for` branch must wire Sikarugir's launch env
/// (`DYLD_FALLBACK_LIBRARY_PATH` and `SikarugirAppWine11=1`) while the Linux
/// branch leaves Sikarugir macOS env untouched.
#[test]
fn mac_wine_env_wires_sikarugir_template_frameworks() {
    use crate::env::{WineEnvInput, wine_env_for};

    let tmp = tempfile::tempdir().unwrap();
    let eng = tmp.path().join("WS12WineSikarugir11.0_1");
    touch(&eng.join("bin/wine"), b"");
    touch(
        &eng.join("lib/wine/x86_64-unix/ntdll.so"),
        b"\0WINEDLLPATH_DXMT\0SikarugirAppWine11\0",
    );
    let inst = wine_build(&eng, "WS12WineSikarugir11.0_1");
    let gs = GameSettings::default();
    let host = HostEnv::default();
    let prefix = tmp.path().join("pfx");
    let empty = PathBuf::new();
    let input = WineEnvInput {
        settings: &gs,
        wine: &inst,
        prefix: &prefix,
        game_id: "0",
        steam_client_path: &empty,
        proton_log_dir: &empty,
        eac_runtime: &empty,
        battleye_runtime: &empty,
        host: &host,
    };

    let mac_env = wine_env_for(HostPlatform::Mac, &input);
    let fw = sikarugir::cached_frameworks();
    let expected = sikarugir::dyld_fallback_library_path(&inst, fw.as_deref(), None)
        .expect("sikarugir engine must yield a DYLD path");
    assert_eq!(
        mac_env
            .get("DYLD_FALLBACK_LIBRARY_PATH")
            .map(String::as_str),
        Some(expected.as_str())
    );
    assert_eq!(
        mac_env.get("SikarugirAppWine11").map(String::as_str),
        Some("1")
    );

    let linux_env = wine_env_for(HostPlatform::Linux, &input);
    assert!(!linux_env.contains_key("DYLD_FALLBACK_LIBRARY_PATH"));
    assert!(!linux_env.contains_key("SikarugirAppWine11"));

    // Non-Sikarugir macOS builds must not receive Sikarugir env vars.
    let plain = wine(
        tmp.path().join("plain/bin/wine").to_string_lossy(),
        WineKind::Wine,
    );
    let plain_input = WineEnvInput {
        wine: &plain,
        ..input
    };
    let plain_mac_env = wine_env_for(HostPlatform::Mac, &plain_input);
    assert!(!plain_mac_env.contains_key("DYLD_FALLBACK_LIBRARY_PATH"));
    assert!(!plain_mac_env.contains_key("SikarugirAppWine11"));
}

#[test]
fn dxmt_layout_conflicts_prefix_and_metalfx() {
    use dxmt::*;
    use metalfx::{planned_with_dxmt, translation, translation_with_dxmt};
    let rels = vec![
        gr("v0.70-rc1", true, "dxmt-v0.70-rc1-builtin.tar.gz"),
        gr(
            "v0.60",
            false,
            "dxmt-v0.60.tar.gz dxmt-v0.60-builtin.tar.gz",
        ),
        gr("v0.50", false, "dxmt-v0.50.tar.gz"),
    ];
    let picked = select_builtin_asset(&rels[1].assets).unwrap();
    assert_eq!(picked.name, "dxmt-v0.60-builtin.tar.gz");
    assert!(select_builtin_asset(&rels[2].assets).is_none());
    assert_eq!(installable_tags(&rels), ["v0.60"]);

    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    let put = |r: &str, b: &[u8]| touch(&d.join(r), b);
    let sub = d.join("staging/dxmt-v0.60-builtin");
    pop_dxmt(&sub, true);
    assert!(!is_valid_dxmt_dir(&d.join("staging")));
    assert_eq!(locate_dxmt_root(&d.join("staging")).unwrap(), sub);
    assert_eq!(locate_dxmt_root(&sub).unwrap(), sub);
    put("broken/x86_64-windows/d3d11.dll", b"pe64");
    assert!(locate_dxmt_root(&d.join("broken")).is_err());

    let mk = |sub: &str, ntdll: Option<&[u8]>, ext: bool| {
        if ext {
            put(&format!("{sub}/dxmt_extescape"), b"");
        }
        if let Some(b) = ntdll {
            put(&format!("{sub}/lib/wine/x86_64-unix/ntdll.so"), b);
        }
        let b = d.join(sub).join("bin/wine");
        wine(b.to_string_lossy(), WineKind::Wine)
    };
    let sik = mk("sik", Some(b"elf\0WINEDLLPATH_DXMT\0"), true);
    let custom = mk("custom", Some(b"WINEDLLPATH_DXMT"), false);
    let staging = mk("staging", Some(b"WINEDLLPATH\0"), false);
    let bare = mk("bare", None, false);
    let d3dm = mk("d3dm", Some(b"WINEDLLPATH_DXMT"), false);
    put("d3dm/lib/external/d3d11.dll", b"d3dm");
    let sup = |extescape| Compatibility::Supported { extescape };
    assert_eq!(check_wine_compatibility(&sik), sup(true));
    assert_eq!(check_wine_compatibility(&custom), sup(false));
    let tk = wine("/g/bin/wine64", WineKind::Toolkit);
    let cx = wine("/c/bin/wine", WineKind::Crossover);
    for w in [&staging, &bare, &d3dm, &tk, &cx] {
        assert!(matches!(
            check_wine_compatibility(w),
            Compatibility::Unavailable(_)
        ));
    }
    assert!(!ntdll_caps(&sik).sikarugir_wine11 && ntdll_caps(&sik).winedllpath_dxmt);

    assert_eq!(prepend_colon_path("/dxmt", "/a:/dxmt:/b"), "/dxmt:/a:/b");
    let mut vars = EnvMap::new();
    vars.insert(
        "WINEDLLOVERRIDES".into(),
        "dinput8=n,b;d3d11=n;dxgi=n,b".into(),
    );
    let mut app = Applied::default();
    app.dll_dir = Some("/tools/dxmt/v60".into());
    app.add_to(&mut vars, Some("/host/dxmt"));
    assert_eq!(vars["WINEDLLPATH_DXMT"], "/tools/dxmt/v60:/host/dxmt");
    assert!(!vars.contains_key("WINEDLLPATH_PREPEND") && !vars.contains_key("WINEDLLPATH"));
    let ov = &vars["WINEDLLOVERRIDES"];
    let req = "dinput8=n,b d3d10core=b d3d11=b dxgi=b winemetal=b";
    assert!(req.split(' ').all(|s| ov.contains(s)));
    assert!(!ov.contains("d3d11=n") && !ov.contains("dxgi=n,b"));

    let root = d.join("tools/dxmt");
    let v60 = root.join("dxmt-v0.60-builtin");
    let v40 = root.join("dxmt-v0.40-builtin");
    pop_dxmt(&v60, true);
    pop_dxmt(&v40, false);
    put("tools/dxmt/latest_dxmt", b"dxmt-v0.60-builtin\n");
    let mut gs = GameSettings::default();
    (gs.use_dxmt, gs.metal_fx_dlss) = (true, true);
    let plan = planned_in(&root, &sik, &gs);
    let dd = plan.dll_dir.as_deref();
    assert!(dd == Some(v60.as_path()) && plan.unavailable.is_none());
    assert!(planned_in(&root, &staging, &gs).unavailable.is_some());
    assert!(translation_with_dxmt(&sik, None).is_none());
    assert!(translation_with_dxmt(&sik, Some(&v40)).is_none());
    assert!(planned_with_dxmt(&sik, None, true).unavailable.is_some());
    assert!(matches!(
        translation_with_dxmt(&sik, dd),
        Some(Translation::Dxmt { .. })
    ));
    let fx = planned_with_dxmt(&sik, dd, true);
    assert!(fx.switch == Some("DXMT_ENABLE_NVEXT") && fx.unavailable.is_none());
    gs.use_dxmt = false;
    assert_eq!(planned_in(&root, &sik, &gs), Applied::default());
    put("bad/latest_dxmt", b"../tools/dxmt/dxmt-v0.60-builtin\n");
    gs.use_dxmt = true;
    assert_eq!(planned_in(&d.join("bad"), &sik, &gs), Applied::default());

    let qb = format!("'{}'", d.join("q wine/bin/wine").display());
    let qw = wine(qb, WineKind::Wine);
    for f in ["winemetal.dll", "nvngx.dll", "nvapi64.dll"] {
        put(&format!("q wine/lib/wine/x86_64-windows/{f}"), b"dxmt");
    }
    assert!(matches!(translation(&qw), Some(Translation::Dxmt { .. })));
}
