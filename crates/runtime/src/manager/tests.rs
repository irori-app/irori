#[cfg(target_os = "macos")]
use irori_core::Paths;
use irori_settings_schema::AppSettings;
#[cfg(target_os = "macos")]
use irori_settings_schema::OpContext;

use crate::download;
use std::path::Path;

#[test]
fn downloads_go_to_the_chosen_folder() {
    let app = AppSettings {
        compat_tools_path: "/mnt/games/compat".into(),
        ..Default::default()
    };
    let release = |kind: &str| Release {
        kind: kind.into(),
        version: "build".into(),
        ..Default::default()
    };
    assert_eq!(
        install_base(&release("Wine-GE"), &app),
        Path::new("/mnt/games/compat/wine")
    );
    assert_eq!(
        install_base(&release("GE-Proton"), &app),
        Path::new("/mnt/games/compat/proton")
    );
}

#[test]
fn work_dir_stays_in_targets_parent_for_in_place_updates() {
    let base = Path::new("/home/u/.steam/steam/compatibilitytools.d");
    let target =
        Path::new("/home/u/.var/app/app.irori.Irori/data/irori/tools/proton/GE-Proton-latest");
    assert_eq!(
        work_dir_for(base, target),
        Path::new("/home/u/.var/app/app.irori.Irori/data/irori/tools/proton")
    );
    assert_eq!(work_dir_for(base, Path::new("GE-Proton-latest")), base);
}

#[tokio::test]
async fn the_previous_build_takes_the_place_of_the_current_one() {
    let dir = tempfile::tempdir().unwrap();
    let (target, previous) = (dir.path().join("GE"), dir.path().join(".rollback/GE"));
    std::fs::create_dir_all(&target).unwrap();
    std::fs::create_dir_all(&previous).unwrap();
    std::fs::write(target.join("new"), b"").unwrap();
    std::fs::write(previous.join("old"), b"").unwrap();
    swap_in_previous(&target, &previous).await.unwrap();
    assert!(target.join("old").is_file());
    assert!(!target.join("new").exists());
    assert!(!previous.exists());
    assert!(!previous.with_extension("replaced").exists());
}

#[test]
fn a_refreshed_list_keeps_the_previous_build() {
    let dir = tempfile::tempdir().unwrap();
    let old = Release {
        kind: "GE".into(),
        version: "GE-latest".into(),
        is_installed: Some(true),
        install_dir: Some(dir.path().to_string_lossy().into_owned()),
        previous_dir: Some("/kept".into()),
        ..Default::default()
    };
    let fresh = Release {
        kind: "GE".into(),
        version: "GE-latest".into(),
        ..Default::default()
    };
    let kind = ReleaseKind::from_type("GE");
    let merged = merge(
        vec![old],
        vec![fresh],
        &kind.into_iter().collect::<Vec<_>>(),
    );
    assert_eq!(merged[0].previous_dir.as_deref(), Some("/kept"));
}

#[test]
fn newer_builds_are_found_per_source() {
    let release = |kind: &str, version: &str, date: &str, installed: bool, update: bool| Release {
        kind: kind.into(),
        version: version.into(),
        date: date.into(),
        is_installed: installed.then_some(true),
        has_update: update.then_some(true),
        ..Default::default()
    };
    let list = [
        release("GE", "GE-11", "2026-10-02", false, false),
        release("GE", "GE-10", "2026-09-01", true, false),
        release("Kron", "K-2", "2026-10-01", false, false),
        release("Cachy", "C-latest", "2026-10-01", true, true),
        release("Cachy", "C-old", "2026-01-01", false, false),
        release("Wine", "W-9", "2026-05-01", true, false),
    ];
    let updates = pending_updates(&list);
    let versions: Vec<_> = updates
        .iter()
        .map(|u| (u.installed.version.as_str(), u.latest.version.as_str()))
        .collect();
    assert_eq!(versions, [("GE-10", "GE-11"), ("C-latest", "C-latest")]);
}

use super::*;

fn asset(name: &str) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "browser_download_url": format!("https://github.com/x/releases/download/t/{name}"),
        "size": 100
    })
}

fn gh(tag: &str, date: &str, assets: &[&str]) -> serde_json::Value {
    gh_with_prerelease(tag, date, assets, false)
}

fn gh_with_prerelease(
    tag: &str,
    date: &str,
    assets: &[&str],
    prerelease: bool,
) -> serde_json::Value {
    serde_json::json!({
        "tag_name": tag,
        "published_at": format!("{date}T10:00:00Z"),
        "html_url": format!("https://github.com/x/releases/tag/{tag}"),
        "prerelease": prerelease,
        "assets": assets.iter().map(|a| asset(a)).collect::<Vec<_>>()
    })
}

fn parse(v: serde_json::Value) -> Vec<GhRelease> {
    serde_json::from_value(v).unwrap()
}

#[tokio::test]
#[ignore = "requires the local Postman runtime-releases simulation"]
async fn simulated_macos_releases() {
    let base = std::env::var("IRORI_RELEASE_TEST_URL").expect("Set the simulator's local URL");
    let url = url::Url::parse(&base).unwrap();
    assert!(
        matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1")),
        "This test only talks to a local simulator"
    );
    for kind in ReleaseKind::for_host(irori_core::HostPlatform::Mac) {
        let path = kind.url().strip_prefix("https://api.github.com").unwrap();
        let releases =
            fetch_releases_at(*kind, &format!("{base}/github{path}?per_page=1"), "aarch64")
                .await
                .unwrap();
        assert_eq!(releases.len(), 2);
        assert_eq!(releases[0].kind, kind.type_str());
        assert!(releases[1].downsize > 100_000_000);
        let error = fetch_releases_at(
            *kind,
            &format!("{base}/limited{path}?per_page=1"),
            "aarch64",
        )
        .await
        .unwrap_err();
        assert!(format!("{error:#}").contains("429"));
    }
}

#[test]
fn ge_proton_assets() {
    let list = parse(serde_json::json!([
        gh(
            "GE-Proton10-20",
            "2026-10-19",
            &[
                "GE-Proton10-20-aarch64.tar.gz",
                "GE-Proton10-20.sha512sum",
                "GE-Proton10-20.tar.gz",
            ]
        ),
        gh(
            "GE-Proton10-19-LoL",
            "2026-10-01",
            &["GE-Proton10-19-LoL.tar.gz"]
        ),
        gh("nothing", "2026-09-01", &["source.zip"]),
    ]));
    let rel = releases_from_github(ReleaseKind::GeProton, list, "x86_64");
    assert_eq!(rel.len(), 3);
    assert_eq!(rel[0].version, "GE-Proton-latest");
    assert_eq!(rel[0].download, rel[1].download);
    assert_eq!(rel[1].version, "GE-Proton10-20");
    assert!(rel[1].download.ends_with("/GE-Proton10-20.tar.gz"));
    assert!(rel[1].checksum.ends_with("/GE-Proton10-20.sha512sum"));
    assert_eq!(rel[1].date, "2026-10-19");
    assert_eq!(rel[1].downsize, 100);
    assert_eq!(rel[2].checksum, "");

    let list = parse(serde_json::json!([gh(
        "GE-Proton10-20",
        "2026-10-19",
        &["GE-Proton10-20.tar.gz", "GE-Proton10-20-aarch64.tar.gz",]
    )]));
    let rel = releases_from_github(ReleaseKind::GeProton, list, "aarch64");
    assert!(rel[1].download.ends_with("-aarch64.tar.gz"));
}

#[test]
fn cachyos_assets_and_latest_fallback() {
    let list = parse(serde_json::json!([gh(
        "cachyos-11.0-20261015-slr",
        "2026-10-20",
        &[
            "proton-cachyos-11.0-20261015-slr-x86_64_v3.tar.xz",
            "proton-cachyos-11.0-20261015-slr-x86_64.tar.xz",
            "proton-cachyos-11.0-20261015-slr-x86_64.sha512sum",
            "proton-cachyos-11.0-20261015-slr-arm64.tar.xz",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::ProtonCachyOs, list, "x86_64");
    assert_eq!(rel[0].version, "Proton-CachyOS-latest");
    assert_eq!(rel[1].version, "cachyos-11.0-20261015-slr");
    assert!(rel[1].download.ends_with("-slr-x86_64.tar.xz"));
    assert!(rel[1].checksum.ends_with("-slr-x86_64.sha512sum"));
    // Heroic #5854: the x86-64-v3 build is kept beside it, also for
    // the -latest entry, and chosen only when asked for.
    for r in &rel[..2] {
        assert!(
            r.download_v3
                .as_deref()
                .is_some_and(|d| d.ends_with("-slr-x86_64_v3.tar.xz"))
        );
    }
    // That build publishes no checksum file of its own.
    assert_eq!(rel[1].checksum_v3.as_deref(), Some(""));
    assert!(rel[1].asset(true).0.ends_with("_v3.tar.xz"));
    assert!(rel[1].asset(false).0.ends_with("-slr-x86_64.tar.xz"));
    assert_eq!(rel[1].asset(false).1, rel[1].checksum);
    // ARM builds have no such variant.
    let arm = releases_from_github(
        ReleaseKind::ProtonCachyOs,
        parse(serde_json::json!([gh(
            "cachyos-11.0-20261015-slr",
            "2026-10-20",
            &["proton-cachyos-11.0-20261015-slr-arm64.tar.xz"]
        )])),
        "aarch64",
    );
    assert!(arm[1].download_v3.is_none());
    assert_eq!(arm[1].asset(true).0, arm[1].download);
}

#[test]
fn the_cpu_level_setting_picks_the_build() {
    use irori_settings_schema::ProtonCpuLevel;
    assert!(!wants_x86_64_v3(ProtonCpuLevel::Baseline));
    assert!(wants_x86_64_v3(ProtonCpuLevel::V3));
    assert_eq!(
        wants_x86_64_v3(ProtonCpuLevel::Auto),
        cpu_supports_x86_64_v3()
    );
    let level: ProtonCpuLevel = serde_json::from_str("\"newer\"").unwrap();
    assert_eq!(level, ProtonCpuLevel::Auto);
}

#[test]
fn wineland_takes_the_baseline_x86_64_build() {
    let list = parse(serde_json::json!([gh(
        "wineland-11.0-20261117",
        "2026-11-17",
        &[
            "proton-wineland-11.0-20261117-x86_64.sha512sum",
            "proton-wineland-11.0-20261117-x86_64_v3.tar.xz",
            "proton-wineland-11.0-20261117-x86_64_v3.sha512sum",
            "proton-wineland-11.0-20261117-x86_64_wow64.tar.xz",
            "proton-wineland-11.0-20261117-x86_64.tar.xz",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::ProtonWineland, list.clone(), "x86_64");
    assert_eq!(rel[0].version, "Proton-Wineland-latest");
    assert_eq!(rel[1].version, "Proton-Wineland-11.0-20261117");
    assert!(rel[1].download.ends_with("-20261117-x86_64.tar.xz"));
    assert!(rel[1].checksum.ends_with("-20261117-x86_64.sha512sum"));
    assert!(ReleaseKind::ProtonWineland.is_proton());
    // No ARM build is published, so ARM gets nothing rather than x86-64.
    assert!(releases_from_github(ReleaseKind::ProtonWineland, list, "aarch64").is_empty());
    assert_eq!(
        ReleaseKind::from_type("Proton-Wineland"),
        Some(ReleaseKind::ProtonWineland)
    );
}

#[test]
fn nexus_runtime_takes_the_host_build_never_the_source() {
    let list = parse(serde_json::json!([
        gh(
            "runtime-11.0-20261102-g76c6dd13",
            "2026-11-02",
            &[
                "candidate.json",
                "nexus-runtime-11.0-experimental-g76c6dd13-source.tar.xz",
                "nexus-runtime-11.0-experimental-g76c6dd13-source.sha512sum",
                "nexus-runtime-11.0-experimental-g76c6dd13-x86_64.tar.xz",
                "nexus-runtime-11.0-experimental-g76c6dd13-x86_64.sha512sum",
            ]
        ),
        gh(
            "runtime-11.0-20261102-arm64-gfb9b0ec8",
            "2026-11-02",
            &["nexus-runtime-11.0-experimental-arm64-gfb9b0ec8-aarch64.tar.xz"]
        )
    ]));
    let rel = releases_from_github(ReleaseKind::NexusRuntime, list.clone(), "x86_64");
    assert_eq!(rel.len(), 2);
    assert_eq!(rel[0].version, "Nexus-Runtime-latest");
    assert_eq!(rel[1].version, "Nexus-Runtime-11.0-20261102-g76c6dd13");
    assert!(rel[1].download.ends_with("-g76c6dd13-x86_64.tar.xz"));
    assert!(rel[1].checksum.ends_with("-g76c6dd13-x86_64.sha512sum"));
    let arm = releases_from_github(ReleaseKind::NexusRuntime, list, "aarch64");
    assert_eq!(
        arm[1].version,
        "Nexus-Runtime-11.0-20261102-arm64-gfb9b0ec8"
    );
    assert!(ReleaseKind::NexusRuntime.is_proton());
    assert!(!is_compatible_download(
        "Nexus-Runtime",
        "x/nexus-runtime-11.0-g1-source.tar.xz",
        "x86_64"
    ));
}

#[test]
fn wine_sources() {
    let list = parse(serde_json::json!([gh(
        "GE-Proton8-26",
        "2024-01-01",
        &[
            "wine-lutris-GE-Proton8-26-LoL-x86_64.tar.xz",
            "wine-lutris-GE-Proton8-26-x86_64.tar.xz",
            "wine-lutris-GE-Proton8-26-x86_64.sha512sum",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::WineGe, list, "x86_64");
    assert_eq!(rel[1].version, "Wine-GE-Proton8-26");
    assert!(rel[1].download.ends_with("GE-Proton8-26-x86_64.tar.xz"));
    assert!(rel[1].checksum.ends_with("GE-Proton8-26-x86_64.sha512sum"));

    let list = parse(serde_json::json!([gh(
        "10.17",
        "2026-10-10",
        &[
            "wine-10.17-amd64-wow64.tar.xz",
            "wine-10.17-amd64.tar.xz",
            "wine-10.17-staging-amd64.tar.xz",
            "wine-10.17-staging-tkg-amd64.tar.xz",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::WineKron4ek, list.clone(), "x86_64");
    assert_eq!(rel[1].version, "Wine-Kron4ek-10.17-staging");
    assert!(rel[1].download.ends_with("wine-10.17-staging-amd64.tar.xz"));
    assert!(releases_from_github(ReleaseKind::WineKron4ek, list, "aarch64").is_empty());
}

#[test]
fn the_newest_numbered_build_is_picked() {
    let release = |version: &str, date: &str, url: &str| Release {
        kind: "GE-Proton".into(),
        version: version.into(),
        date: date.into(),
        download: url.into(),
        ..Default::default()
    };
    let list = [
        release("GE-Proton-latest", "2026-11-10", "x/GE-Proton10-25.tar.gz"),
        release("GE-Proton10-24", "2026-10-01", "x/GE-Proton10-24.tar.gz"),
        release("GE-Proton10-25", "2026-11-10", "x/GE-Proton10-25.tar.gz"),
        release(
            "GE-Proton10-26-rc",
            "2026-11-12",
            "x/GE-Proton10-26-rc.tar.gz",
        ),
        release(
            "GE-Proton10-27",
            "2026-11-15",
            "x/GE-Proton10-27-arm64.tar.xz",
        ),
    ];
    let pick = newest_numbered(&list, ReleaseKind::GeProton, "x86_64").unwrap();
    assert_eq!(pick.version, "GE-Proton10-25");
    assert_eq!(
        newest_numbered(&list, ReleaseKind::ProtonCachyOs, "x86_64"),
        None
    );
}

#[test]
fn newer_proton_sources() {
    // Asset names as each project publishes them.
    let dw = parse(serde_json::json!([gh(
        "dwproton-11.0-17",
        "2026-11-13",
        &[
            "dwproton-11.0-17-x86_64.sha512sum",
            "dwproton-11.0-17-x86_64.tar.xz",
            "dwproton-11.0-17-x86_64.tar.xz.torrent",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::DwProton, dw.clone(), "x86_64");
    assert_eq!(rel[0].version, "DW-Proton-latest");
    assert_eq!(rel[1].version, "DW-Proton-11.0-17");
    assert!(rel[1].download.ends_with("dwproton-11.0-17-x86_64.tar.xz"));
    assert!(
        rel[1]
            .checksum
            .ends_with("dwproton-11.0-17-x86_64.sha512sum")
    );
    assert!(releases_from_github(ReleaseKind::DwProton, dw, "aarch64").is_empty());

    let umu = parse(serde_json::json!([gh(
        "UMU-Proton-10.0-4",
        "2026-03-30",
        &["UMU-Proton-10.0-4.sha512sum", "UMU-Proton-10.0-4.tar.gz"]
    )]));
    let rel = releases_from_github(ReleaseKind::UmuProton, umu.clone(), "x86_64");
    assert_eq!(rel[1].version, "UMU-Proton-10.0-4");
    assert!(rel[1].download.ends_with("UMU-Proton-10.0-4.tar.gz"));
    assert!(rel[1].checksum.ends_with("UMU-Proton-10.0-4.sha512sum"));
    assert!(releases_from_github(ReleaseKind::UmuProton, umu, "aarch64").is_empty());

    let em = parse(serde_json::json!([
        gh(
            "EM-10.0-38-HDRTEST",
            "2026-04-20",
            &[
                "proton-EM-10.0-38-HDRTEST.sha256sum",
                "proton-EM-10.0-38-HDRTEST.tar.xz"
            ]
        ),
        gh(
            "EM-10.0-37-HDR",
            "2026-04-11",
            &[
                "proton-EM-10.0-37-HDR.sha256sum",
                "proton-EM-10.0-37-HDR.tar.xz"
            ]
        ),
        gh(
            "EM-10.0-34",
            "2026-03-01",
            &["proton-EM-10.0-34.sha256sum", "proton-EM-10.0-34.tar.xz"]
        ),
    ]));
    let rel = releases_from_github(ReleaseKind::ProtonEm, em, "x86_64");
    assert_eq!(rel[1].version, "Proton-EM-10.0-38-HDRTEST");
    assert_eq!(rel[2].version, "Proton-EM-10.0-37-HDR");
    assert!(rel[2].checksum.ends_with("proton-EM-10.0-37-HDR.sha256sum"));
    // TEST builds aren't what `-latest` follows, while regular `-HDR` releases are.
    assert_eq!(rel[0].version, "Proton-EM-latest");
    assert!(rel[0].download.ends_with("proton-EM-10.0-37-HDR.tar.xz"));

    let sarek = parse(serde_json::json!([gh(
        "Proton-Sarek10-29",
        "2026-02-02",
        &["Proton-Sarek10-29-async.tar.gz", "Proton-Sarek10-29.tar.gz"]
    )]));
    let rel = releases_from_github(ReleaseKind::ProtonSarek, sarek, "x86_64");
    assert_eq!(rel[1].version, "Proton-Sarek10-29");
    assert!(rel[1].download.ends_with("/Proton-Sarek10-29.tar.gz"));
    assert!(rel[1].checksum.is_empty());

    for kind in [
        ReleaseKind::DwProton,
        ReleaseKind::UmuProton,
        ReleaseKind::ProtonEm,
        ReleaseKind::ProtonSarek,
    ] {
        assert!(kind.is_proton());
        assert_eq!(ReleaseKind::from_type(kind.type_str()), Some(kind));
        assert!(ReleaseKind::for_host(irori_core::HostPlatform::Linux).contains(&kind));
    }
    assert_eq!(
        ReleaseKind::DwProton.list_url(50),
        "https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases?limit=50"
    );
    assert!(
        ReleaseKind::GeProton
            .list_url(5)
            .ends_with("/releases?per_page=5")
    );
}

#[test]
fn compatibility() {
    assert!(is_compatible_download(
        "GE-Proton",
        "x/GE-Proton9-1.tar.gz",
        "x86_64"
    ));
    assert!(!is_compatible_download(
        "GE-Proton",
        "x/GE-Proton9-1-arm64.tar.xz",
        "x86_64"
    ));
    assert!(!is_compatible_download(
        "GE-Proton",
        "x/GE-Proton9-1.zip",
        "x86_64"
    ));
    assert!(is_compatible_download(
        "Proton-CachyOS",
        "x/p-arm64.tar.xz",
        "aarch64"
    ));
    assert!(!is_compatible_download(
        "Proton-CachyOS",
        "x/p-x86_64_v3.tar.xz",
        "x86_64"
    ));
    assert!(is_compatible_download("Wine-Lutris", "anything", "x86_64"));
}

#[test]
fn merging_keeps_install_state() {
    let dir = tempfile::tempdir().unwrap();
    let installed_dir = dir.path().join("GE-Proton-latest");
    std::fs::create_dir_all(&installed_dir).unwrap();
    let old_latest = Release {
        version: "GE-Proton-latest".into(),
        kind: "GE-Proton".into(),
        date: "2026-01-01".into(),
        download: "https://x/GE-Proton9-1.tar.gz".into(),
        install_dir: Some(installed_dir.to_string_lossy().into_owned()),
        is_installed: Some(true),
        disksize: 7,
        ..Default::default()
    };
    let gone = Release {
        version: "GE-Proton8-1".into(),
        kind: "GE-Proton".into(),
        date: "2025-01-01".into(),
        download: "https://x/GE-Proton8-1.tar.gz".into(),
        ..Default::default()
    };
    let other = Release {
        version: "Wine-GE-Proton8-26".into(),
        kind: "Wine-GE".into(),
        date: "2024-01-01".into(),
        download: "https://x/w.tar.xz".into(),
        ..Default::default()
    };
    let fresh = vec![
        Release {
            version: "GE-Proton-latest".into(),
            kind: "GE-Proton".into(),
            date: "2026-10-19".into(),
            download: "https://x/GE-Proton10-20.tar.gz".into(),
            ..Default::default()
        },
        Release {
            version: "GE-Proton10-20".into(),
            kind: "GE-Proton".into(),
            date: "2026-10-19".into(),
            download: "https://x/GE-Proton10-20.tar.gz".into(),
            ..Default::default()
        },
    ];
    let merged = merge(
        vec![old_latest, gone, other],
        fresh,
        &[ReleaseKind::GeProton],
    );
    let versions: Vec<&str> = merged.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(
        versions,
        vec!["GE-Proton-latest", "GE-Proton10-20", "Wine-GE-Proton8-26"]
    );
    let latest = &merged[0];
    assert_eq!(latest.is_installed, Some(true));
    assert_eq!(latest.has_update, Some(true));
    assert_eq!(latest.disksize, 7);
    assert!(merged[1].install_dir.is_none());
}

/// Opt-in real archive verification; never downloads during ordinary CI.
/// Run alone with a dedicated empty IRORI_HOME and IRORI_RUNTIME_SMOKE set
/// to one of the three macOS source names.
#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "downloads and runs a real macOS Wine runtime; requires Rosetta on Apple silicon"]
async fn macos_runtime_archive_smoke() {
    let root = std::env::var_os("IRORI_HOME").expect("set a dedicated IRORI_HOME");
    assert!(Path::new(&root).is_absolute());
    let source = std::env::var("IRORI_RUNTIME_SMOKE").expect("set IRORI_RUNTIME_SMOKE");
    let kind = ReleaseKind::from_type(&source).expect("unknown source");
    assert!(ReleaseKind::available().contains(&kind));
    let releases = update_releases(true, &[kind]).await.unwrap();
    let release = releases
        .iter()
        .find(|r| {
            r.kind == source
                && !r.version.ends_with("latest")
                && is_compatible_download(&r.kind, &r.download, host_arch())
        })
        .unwrap();
    let installed = install(release, &AppSettings::default(), &OpContext::detached())
        .await
        .unwrap();
    let wine = installed.installation().unwrap();
    assert!(discovery::is_usable(&wine));
    let spec =
        irori_core::cmd_spec::CommandSpec::new(discovery::unquote(&wine.bin)).arg("--version");
    let result = discovery::run_with_timeout(&spec, std::time::Duration::from_secs(30))
        .await
        .expect("Wine timed out or could not start");
    assert!(result.success(), "{}", result.error_summary());
    assert!(
        result.stdout.to_lowercase().contains("wine"),
        "{}",
        result.stdout
    );
    eprintln!("Verified {}: {}", installed.version, result.stdout.trim());
    let prefix_owner = tempfile::Builder::new()
        .prefix("runtime-prefix-")
        .tempdir_in(&Paths::get().data)
        .unwrap();
    let prefix = prefix_owner.path().to_path_buf();
    let settings = irori_settings_schema::GameSettings {
        wine_version: wine.clone(),
        wine_prefix: prefix.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let game = irori_core::GameInfo {
        app_name: "runtime-smoke".into(),
        title: "Runtime smoke".into(),
        ..Default::default()
    };
    let id = irori_core::GameId::new(irori_core::Runner::Sideload, "runtime-smoke");
    let context = OpContext::detached();
    let environment = tokio::time::timeout(
        std::time::Duration::from_secs(120),
        crate::prepare_launch(
            &AppSettings::default(),
            &settings,
            crate::Target {
                id: &id,
                game: &game,
                platform: irori_core::InstallPlatform::Windows,
            },
            &context,
        ),
    )
    .await
    .expect("prefix initialization timed out")
    .unwrap();
    assert!(prefix.join("user.reg").is_file());
    assert!(!environment.env.contains_key("STEAM_COMPAT_DATA_PATH"));
    let spec = irori_core::cmd_spec::CommandSpec::new(discovery::unquote(&wine.bin))
        .args(["cmd", "/c", "echo", "IRORI_RUNTIME_OK"])
        .envs(environment.env);
    let result = discovery::run_with_timeout(&spec, std::time::Duration::from_secs(30))
        .await
        .expect("Windows command did not finish");
    let _ = crate::prefix::kill(&wine, &prefix).await;
    assert!(result.success(), "{}", result.error_summary());
    assert!(
        result.stdout.contains("IRORI_RUNTIME_OK"),
        "{}",
        result.stdout
    );
    eprintln!(
        "Verified prefix initialization and Windows command execution for {}",
        installed.version
    );
}

#[test]
fn reads_heroic_cache_shape() {
    let json = r#"{"wine-releases":[{"version":"GE-Proton-latest","type":"GE-Proton","date":"2026-10-19","download":"https://x/a.tar.gz","downsize":5,"disksize":0,"checksum":"https://x/a.sha512sum","release_notes_link":"https://x","installDir":"/nonexistent","isInstalled":true,"hasUpdate":false}]}"#;
    let store: ReleaseStore = serde_json::from_str(json).unwrap();
    let r = &store.releases[0];
    assert_eq!(r.release_kind(), Some(ReleaseKind::GeProton));
    assert!(!r.installed(), "missing directory is not installed");
    assert_eq!(file_name_of(&r.download), "a.tar.gz");
    assert_eq!(checksum_names("a-x86_64.tar.xz")[0], "a-x86_64.sha512sum");
    assert_eq!(checksum_names("a-x86_64.tar.xz")[1], "a-x86_64.sha256sum");
    let back = serde_json::to_value(&store).unwrap();
    assert_eq!(back["wine-releases"][0]["installDir"], "/nonexistent");
}

#[test]
fn a_sha256_checksum_is_used_when_no_sha512_is_published() {
    let only_256 = parse(serde_json::json!([gh(
        "GE-Proton10-30",
        "2026-11-01",
        &["GE-Proton10-30.tar.gz", "GE-Proton10-30.sha256sum"],
    )]));
    let rel = releases_from_github(ReleaseKind::GeProton, only_256, "x86_64");
    assert!(rel[1].checksum.ends_with("/GE-Proton10-30.sha256sum"));
    assert_eq!(
        download::DigestKind::of_checksum_file(&rel[1].checksum),
        Some(download::DigestKind::Sha256)
    );
    // SHA-512 wins when both are there.
    let both = parse(serde_json::json!([gh(
        "GE-Proton10-30",
        "2026-11-01",
        &[
            "GE-Proton10-30.tar.gz",
            "GE-Proton10-30.sha256sum",
            "GE-Proton10-30.sha512sum",
        ],
    )]));
    let rel = releases_from_github(ReleaseKind::GeProton, both, "x86_64");
    assert!(rel[1].checksum.ends_with("/GE-Proton10-30.sha512sum"));
}

#[test]
fn compat_tool_vdf_rewrite_applies_only_to_latest_proton_builds() {
    for kind in [
        ReleaseKind::GeProton,
        ReleaseKind::ProtonCachyOs,
        ReleaseKind::ProtonWineland,
        ReleaseKind::NexusRuntime,
    ] {
        assert!(should_rewrite_compat_tool_vdf(
            kind,
            &format!("{}-latest", kind.type_str())
        ));
        assert!(!should_rewrite_compat_tool_vdf(kind, "GE-Proton10-20"));
    }
    for kind in [
        ReleaseKind::WineGe,
        ReleaseKind::WineKron4ek,
        ReleaseKind::WineCrossover,
        ReleaseKind::WineStagingMac,
        ReleaseKind::GamePortingToolkit,
        ReleaseKind::Sikarugir,
    ] {
        assert!(!should_rewrite_compat_tool_vdf(
            kind,
            &format!("{}-latest", kind.type_str())
        ));
    }
}

#[test]
fn proton_ge_rtsp_source() {
    let list = parse(serde_json::json!([gh(
        "proton-rtsp-11.0-20260609-4",
        "2026-06-09",
        &[
            "proton-rtsp-11.0-20260609-4.tar.gz",
            "proton-rtsp-11.0-20260609-4.tar.gz.sha512sum",
        ]
    )]));
    let rel = releases_from_github(ReleaseKind::ProtonGeRtsp, list.clone(), "x86_64");
    assert_eq!(rel[0].version, "Proton-GE-RTSP-latest");
    assert_eq!(rel[1].version, "Proton-GE-RTSP-11.0-20260609-4");
    assert!(
        rel[1]
            .download
            .ends_with("proton-rtsp-11.0-20260609-4.tar.gz")
    );
    assert!(
        rel[1]
            .checksum
            .ends_with("proton-rtsp-11.0-20260609-4.tar.gz.sha512sum")
    );
    assert!(releases_from_github(ReleaseKind::ProtonGeRtsp, list, "aarch64").is_empty());
    assert!(ReleaseKind::ProtonGeRtsp.is_proton());
    assert_eq!(
        ReleaseKind::from_type("Proton-GE-RTSP"),
        Some(ReleaseKind::ProtonGeRtsp)
    );
    assert!(
        ReleaseKind::for_host(irori_core::HostPlatform::Linux).contains(&ReleaseKind::ProtonGeRtsp)
    );
}

#[test]
fn umu_proton_latest_tracks_experimental_suffix_and_matches_arch() {
    let umu = parse(serde_json::json!([
        gh(
            "UMU-Proton-11.0-2e",
            "2026-11-18",
            &[
                "UMU-Proton-11.0-2e-aarch64.sha512sum",
                "UMU-Proton-11.0-2e-aarch64.tar.gz",
                "UMU-Proton-11.0-2e-x86_64.sha512sum",
                "UMU-Proton-11.0-2e-x86_64.tar.gz",
            ]
        ),
        gh(
            "UMU-Proton-10.0-4",
            "2026-03-30",
            &["UMU-Proton-10.0-4.sha512sum", "UMU-Proton-10.0-4.tar.gz"]
        ),
        gh(
            "UMU-Proton-9.0-beta16-2",
            "2024-04-17",
            &["UMU-Proton-9.0-beta16-2.tar.gz"]
        ),
    ]));
    let x64 = releases_from_github(ReleaseKind::UmuProton, umu.clone(), "x86_64");
    assert_eq!(x64[0].version, "UMU-Proton-latest");
    assert_eq!(x64[0].date, "2026-11-18");
    assert!(
        x64[0]
            .download
            .ends_with("UMU-Proton-11.0-2e-x86_64.tar.gz")
    );
    assert!(
        x64[0]
            .checksum
            .ends_with("UMU-Proton-11.0-2e-x86_64.sha512sum")
    );
    assert_eq!(x64[1].version, "UMU-Proton-11.0-2e");
    assert!(
        x64[1]
            .download
            .ends_with("UMU-Proton-11.0-2e-x86_64.tar.gz")
    );
    assert_eq!(x64[2].version, "UMU-Proton-10.0-4");
    assert!(x64[2].download.ends_with("UMU-Proton-10.0-4.tar.gz"));

    let arm = releases_from_github(ReleaseKind::UmuProton, umu, "aarch64");
    assert_eq!(arm.len(), 2);
    assert_eq!(arm[0].version, "UMU-Proton-latest");
    assert!(
        arm[0]
            .download
            .ends_with("UMU-Proton-11.0-2e-aarch64.tar.gz")
    );
    assert_eq!(arm[1].version, "UMU-Proton-11.0-2e");
}

#[test]
fn latest_skips_prereleases_stays_first_after_merge_and_does_not_nag_updates() {
    let cachy = parse(serde_json::json!([
        gh_with_prerelease(
            "cachyos-11.0-20261125-nightly",
            "2026-11-27",
            &["proton-cachyos-11.0-20261125-x86_64.tar.xz"],
            true
        ),
        gh(
            "cachyos-11.0-20261015-slr",
            "2026-10-20",
            &["proton-cachyos-11.0-20261015-slr-x86_64.tar.xz"]
        ),
    ]));
    let fresh = releases_from_github(ReleaseKind::ProtonCachyOs, cachy, "x86_64");
    assert_eq!(fresh[0].version, "Proton-CachyOS-latest");
    assert_eq!(fresh[0].date, "2026-10-20");
    assert!(
        fresh[0]
            .download
            .ends_with("proton-cachyos-11.0-20261015-slr-x86_64.tar.xz")
    );
    assert!(fresh[1].prerelease);

    let dir = tempfile::tempdir().unwrap();
    let installed = Release {
        install_dir: Some(dir.path().to_string_lossy().into_owned()),
        is_installed: Some(true),
        has_update: Some(false),
        ..fresh[0].clone()
    };
    let merged = merge(vec![installed], fresh, &[ReleaseKind::ProtonCachyOs]);
    let versions: Vec<&str> = merged.iter().map(|r| r.version.as_str()).collect();
    assert_eq!(
        versions,
        vec![
            "Proton-CachyOS-latest",
            "cachyos-11.0-20261125-nightly",
            "cachyos-11.0-20261015-slr",
        ]
    );
    // Up-to-date `-latest` must not offer the newer nightly prerelease as an update.
    assert!(pending_updates(&merged).is_empty());

    // `newest_numbered` also skips the nightly prerelease and picks the stable `-slr` build.
    let picked = newest_numbered(&merged, ReleaseKind::ProtonCachyOs, "x86_64").unwrap();
    assert_eq!(picked.version, "cachyos-11.0-20261015-slr");
}

#[test]
fn latest_skips_specialty_builds_and_falls_back_when_only_prereleases_exist() {
    let wine_ge = parse(serde_json::json!([
        gh(
            "GE-Proton8-27-LoL",
            "2023-12-14",
            &["wine-lutris-GE-Proton8-27-LoL-x86_64.tar.xz"]
        ),
        gh(
            "GE-Proton8-25",
            "2023-12-01",
            &["wine-lutris-GE-Proton8-25-x86_64.tar.xz"]
        ),
    ]));
    let rel = releases_from_github(ReleaseKind::WineGe, wine_ge, "x86_64");
    assert_eq!(rel[0].version, "Wine-GE-latest");
    assert!(rel[0].download.ends_with("GE-Proton8-25-x86_64.tar.xz"));

    // When every release is a prerelease, `-latest` falls back to the newest one.
    let only_pre = parse(serde_json::json!([gh_with_prerelease(
        "EM-11.0-1-beta1",
        "2026-08-05",
        &["proton-EM-11.0-1-beta1.tar.xz"],
        true
    )]));
    let rel = releases_from_github(ReleaseKind::ProtonEm, only_pre, "x86_64");
    assert_eq!(rel[0].version, "Proton-EM-latest");
    assert!(!rel[0].prerelease);
    assert!(rel[0].download.ends_with("proton-EM-11.0-1-beta1.tar.xz"));

    // Legacy caches without `iroriSourceSchema` require a one-time refresh.
    let legacy: ReleaseStore = serde_json::from_str(r#"{"wine-releases":[]}"#).unwrap();
    assert!(!legacy.source_schema_current(ReleaseKind::UmuProton));
}

#[cfg(target_os = "linux")]
mod install_regression_tests {
    use std::sync::OnceLock;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use irori_core::Paths;
    use irori_settings_schema::{AppSettings, OpContext};
    use sha2::{Digest as _, Sha512};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    fn isolate_paths() -> &'static Path {
        static ROOT: OnceLock<tempfile::TempDir> = OnceLock::new();
        ROOT.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            Paths::init(Paths::under(dir.path()));
            dir
        })
        .path()
    }

    fn make_proton_targz(proton_body: &[u8]) -> (Vec<u8>, String) {
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(proton_body.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        tar.append_data(&mut header, "GE-Proton11-19/proton", proton_body)
            .unwrap();
        let raw = tar.into_inner().unwrap();
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        std::io::Write::write_all(&mut gz, &raw).unwrap();
        let bytes = gz.finish().unwrap();
        let digest = hex::encode(Sha512::digest(&bytes));
        (bytes, digest)
    }

    async fn spawn_asset_server(
        tarball_name: &'static str,
        tarball: Vec<u8>,
        sha512: String,
    ) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let checksum_body = format!("{sha512}  {tarball_name}\n").into_bytes();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let tarball = tarball.clone();
                let checksum_body = checksum_body.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("");
                    let body = if path.ends_with(".sha512sum") {
                        checksum_body
                    } else {
                        tarball
                    };
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn in_place_update_stages_and_keeps_rollback_in_target_parent() {
        let _ = isolate_paths();
        let tmp = tempfile::tempdir().unwrap();
        let old_root = tmp.path().join("flatpak-tools/proton");
        let old_target = old_root.join("GE-Proton-latest");
        std::fs::create_dir_all(&old_target).unwrap();
        std::fs::write(old_target.join("proton"), b"old-proton").unwrap();

        let steam_dir = tmp.path().join("steam");
        std::fs::create_dir_all(steam_dir.join("steamapps")).unwrap();
        std::fs::write(steam_dir.join("steam.sh"), b"#!/bin/sh\n").unwrap();
        let steam_compat = steam_dir.join("compatibilitytools.d");

        let (tarball, sha512) = make_proton_targz(b"new-proton");
        let asset = if host_arch() == "aarch64" {
            "GE-Proton11-19-aarch64.tar.gz"
        } else {
            "GE-Proton11-19-x86_64.tar.gz"
        };
        let base_url = spawn_asset_server(asset, tarball, sha512).await;

        let app = AppSettings {
            download_proton_to_steam: true,
            default_steam_path: steam_dir.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let release = Release {
            version: "GE-Proton-latest".into(),
            kind: "GE-Proton".into(),
            date: "2026-12-18".into(),
            download: format!("{base_url}/{asset}"),
            checksum: format!("{base_url}/GE-Proton11-19.sha512sum"),
            install_dir: Some(old_target.to_string_lossy().into_owned()),
            is_installed: Some(true),
            has_update: Some(true),
            ..Default::default()
        };

        let installed = install(&release, &app, &OpContext::detached())
            .await
            .unwrap();
        assert_eq!(
            std::fs::read(old_target.join("proton")).unwrap(),
            b"new-proton"
        );
        assert!(
            !steam_compat.exists(),
            "in-place update must not stage or create files inside the new base dir"
        );
        let expected_prev = old_root.join(".rollback/GE-Proton-latest");
        assert_eq!(
            installed.previous_dir.as_deref(),
            Some(expected_prev.to_string_lossy().as_ref())
        );
        assert_eq!(
            std::fs::read(expected_prev.join("proton")).unwrap(),
            b"old-proton"
        );

        let rolled = rollback(&installed).await.unwrap();
        assert_eq!(
            std::fs::read(old_target.join("proton")).unwrap(),
            b"old-proton"
        );
        assert!(rolled.previous_dir.is_none());
    }
}
