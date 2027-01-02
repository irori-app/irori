#![expect(clippy::disallowed_methods, reason = "offline unit test HTTP client")]

use super::*;

fn game(runner: Runner, app: &str) -> GameId {
    GameId::new(runner, app)
}

#[test]
fn a_failed_store_check_keeps_what_was_known() {
    let old: HashSet<GameId> = [game(Runner::Gog, "a"), game(Runner::Legendary, "b")].into();
    let new = merge_game_updates(
        &old,
        vec![
            (Runner::Gog, None),
            (Runner::Legendary, Some(vec![game(Runner::Legendary, "c")])),
        ],
    );
    assert_eq!(
        new,
        [game(Runner::Gog, "a"), game(Runner::Legendary, "c")].into()
    );
}

#[test]
fn a_store_no_longer_asked_drops_out() {
    let old: HashSet<GameId> = [game(Runner::Gog, "a")].into();
    assert!(merge_game_updates(&old, Vec::new()).is_empty());
}

#[test]
fn reads_flatpak_updates() {
    let found = parse_flatpak_updates("org.DolphinEmu.dolphin-emu\t2412\nnet.pcsx2.PCSX2\t\n\n");
    assert_eq!(found["org.DolphinEmu.dolphin-emu"], "2412");
    assert_eq!(found["net.pcsx2.PCSX2"], "");
    assert_eq!(found.len(), 2);
}

#[test]
fn update_windows_cover_their_hours() {
    assert!(in_update_window(3, None, None));
    assert!(in_update_window(3, Some(22), None));
    assert!(in_update_window(3, Some(4), Some(4)));
    assert!(in_update_window(4, Some(4), Some(8)));
    assert!(!in_update_window(8, Some(4), Some(8)));
    assert!(in_update_window(23, Some(22), Some(6)));
    assert!(in_update_window(2, Some(22), Some(6)));
    assert!(!in_update_window(6, Some(22), Some(6)));
    assert!(!in_update_window(12, Some(22), Some(6)));
    assert_eq!(update_hour(" 7 "), Some(7));
    assert_eq!(update_hour("24"), None);
    assert_eq!(update_hour(""), None);
}

#[test]
fn progress_spans_all_cores() {
    assert_eq!(combined_percent(0, 4, 0.0), 0.0);
    assert_eq!(combined_percent(1, 4, 50.0), 37.5);
    assert_eq!(combined_percent(3, 4, 100.0), 100.0);
    assert_eq!(combined_percent(0, 0, 50.0), 50.0);
}

#[test]
fn release_dates_lose_their_time() {
    assert_eq!(date_part("2026-10-30T12:00:00Z"), "2026-10-30");
    assert_eq!(date_part("2026-10-30"), "2026-10-30");
}

#[test]
fn skipping_holds_only_for_that_version() {
    let skipped = BTreeMap::from([("dxvk".to_string(), "dxvk-2.7".to_string())]);
    assert!(is_skipped(&skipped, "dxvk", "dxvk-2.7"));
    assert!(!is_skipped(&skipped, "dxvk", "dxvk-2.8"));
    assert!(!is_skipped(&skipped, "vkd3d", "dxvk-2.7"));
}

#[test]
fn pending_leaves_out_skipped_updates() {
    let update = |id: &str, skipped| ComponentUpdate {
        id: id.into(),
        kind: ComponentKind::Translation,
        name: id.into(),
        installed: "1".into(),
        latest: "2".into(),
        skip_key: "2".into(),
        skipped,
        external: false,
        in_place: false,
        notes_url: None,
        target: Target::Tool(DxTool::Dxvk),
    };
    let report = ComponentReport {
        updates: vec![
            update("a", false),
            update("b", true),
            ComponentUpdate {
                external: true,
                in_place: false,
                ..update("c", false)
            },
        ],
        ..Default::default()
    };
    let ids: Vec<_> = report.pending().map(|u| u.id.as_str()).collect();
    assert_eq!(ids, ["a"]);
}

#[test]
fn a_build_installed_by_hand_clears_its_update() {
    let update = |kind, latest: &str, in_place| ComponentUpdate {
        id: "wine:GE-Proton".into(),
        kind,
        name: "GE-Proton".into(),
        installed: "GE-Proton10-20".into(),
        latest: latest.into(),
        skip_key: latest.into(),
        skipped: false,
        external: false,
        in_place,
        notes_url: None,
        target: Target::Tool(DxTool::Dxvk),
    };
    let present: HashSet<String> = ["GE-Proton10-25".to_string()].into();
    assert!(already_present(
        &update(ComponentKind::Wine, "GE-Proton10-25", false),
        &present
    ));
    assert!(!already_present(
        &update(ComponentKind::Wine, "GE-Proton10-26", false),
        &present
    ));
    // An in-place build keeps its name whether or not it is updated.
    assert!(!already_present(
        &update(ComponentKind::Wine, "GE-Proton10-25", true),
        &present
    ));
    assert!(!already_present(
        &update(ComponentKind::Translation, "GE-Proton10-25", false),
        &present
    ));
}

#[test]
fn component_updated_notice_carries_rollback_only_when_saved() {
    let with_rollback =
        component_updated_notice("GE-Proton", "2026-11-24", Some("GE-Proton-latest"));
    assert_eq!(
        with_rollback.title_key,
        Some("shell.notice.component_updated")
    );
    assert!(
        with_rollback
            .args
            .iter()
            .any(|(k, v)| *k == COMPONENT_ROLLBACK_ARG && v == "GE-Proton-latest")
    );

    let without_rollback = component_updated_notice("DXVK", "2.6.2", None);
    assert!(
        !without_rollback
            .args
            .iter()
            .any(|(k, _)| *k == COMPONENT_ROLLBACK_ARG)
    );
}

#[tokio::test]
async fn formats_http_status_timeout_and_connect_errors_concisely() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

    // 1. Real HTTP 503 status error wrapped in a component context.
    let status_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let status_addr = status_listener.local_addr().unwrap();
    let status_task = tokio::spawn(async move {
        if let Ok((mut stream, _)) = status_listener.accept().await {
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf).await;
            let _ = stream
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let client = reqwest::Client::new();
    let req_err = client
        .get(format!("http://{status_addr}/api/runtimes"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    status_task.await.unwrap();
    let wrapped = anyhow::Error::new(req_err)
        .context("request to lutris.net failed")
        .context("could not fetch the runtime list from lutris.net");
    let msg = format_check_error(&wrapped);
    assert_eq!(
        msg,
        "Could not fetch the runtime list from lutris.net (HTTP 503 Service Unavailable)."
    );
    assert!(!msg.contains("http://"), "must not leak raw URL: {msg}");

    // 2. Real request timeout error.
    let slow_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow_addr = slow_listener.local_addr().unwrap();
    let slow_task = tokio::spawn(async move {
        if let Ok((_stream, _)) = slow_listener.accept().await {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
    let timeout_err = client
        .get(format!("http://{slow_addr}/releases"))
        .timeout(Duration::from_millis(30))
        .send()
        .await
        .unwrap_err();
    let wrapped = anyhow::Error::new(timeout_err)
        .context("could not reach api.github.com")
        .context("could not check for DXVK updates");
    let msg = format_check_error(&wrapped);
    assert_eq!(msg, "Could not check for DXVK updates (request timed out).");
    assert!(
        !msg.contains("error sending request"),
        "must not dump raw reqwest text: {msg}"
    );
    slow_task.abort();

    // 3. Real connection refused error (closed ephemeral port).
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_addr = closed.local_addr().unwrap();
    drop(closed);
    let connect_err = client
        .get(format!("http://{closed_addr}/api/runtimes"))
        .send()
        .await
        .unwrap_err();
    let raw_only = anyhow::Error::new(connect_err);
    let raw_msg = format_check_error(&raw_only);
    assert_eq!(raw_msg, "Could not reach 127.0.0.1 (could not connect).");
    assert!(!raw_msg.contains("error sending request"));
}

#[test]
fn formats_dns_and_stringified_check_errors_concisely() {
    let dns = anyhow::anyhow!(
        "error sending request for url (https://lutris.net/api/runtimes): dns error: failed to lookup address information: Name or service not known"
    )
    .context("could not reach lutris.net")
    .context("could not fetch the runtime list from lutris.net");
    assert_eq!(
        format_check_error(&dns),
        "Could not fetch the runtime list from lutris.net (DNS lookup failed)."
    );

    let avoid_stutter = anyhow::anyhow!(std::io::Error::new(
        std::io::ErrorKind::ConnectionRefused,
        "connection refused",
    ))
    .context("could not reach api.github.com");
    assert_eq!(
        format_check_error(&avoid_stutter),
        "Could not reach api.github.com."
    );

    let decode = anyhow::Error::new(serde_json::from_str::<serde_json::Value>("{").unwrap_err())
        .context("unexpected response from lutris.net");
    assert_eq!(
        format_check_error(&decode),
        "Unexpected response from lutris.net."
    );
}

#[test]
fn managed_flatpak_is_one_click_and_track_only_stays_external() {
    let managed =
        flatpak_update_entry("org.DolphinEmu.dolphin-emu", "Dolphin", "2509", true, false);
    assert!(!managed.external);
    assert!(managed.in_place);
    assert_eq!(
        managed.target,
        Target::ManagedFlatpak("org.DolphinEmu.dolphin-emu".into())
    );

    let unmanaged = flatpak_update_entry(
        "org.DolphinEmu.dolphin-emu",
        "Dolphin",
        "2509",
        false,
        false,
    );
    assert!(unmanaged.external);
    assert_eq!(unmanaged.target, Target::External);

    let tracked_fp =
        flatpak_update_entry("org.DolphinEmu.dolphin-emu", "Dolphin", "2509", true, true);
    assert!(tracked_fp.external);
    assert_eq!(tracked_fp.target, Target::External);

    let rel = releases::Release {
        version: "2.0".into(),
        date: None,
        url: "https://example.org/emu.zip".into(),
        file_name: "emu.zip".into(),
        size: None,
        sha256: None,
        checksum_url: None,
        extras: Vec::new(),
    };
    let tracked_engine = engine_update_entry("emu", "Emu", "1.0".into(), rel.clone(), true, false);
    assert!(tracked_engine.external);
    assert_eq!(tracked_engine.target, Target::External);

    let managed_engine = engine_update_entry("emu", "Emu", "1.0".into(), rel.clone(), false, false);
    assert!(!managed_engine.external);
    assert!(!managed_engine.in_place);
    assert!(matches!(managed_engine.target, Target::Engine(ref id, _) if id == "emu"));

    let external_portable = engine_update_entry("emu", "Emu", "1.0".into(), rel, false, true);
    assert!(!external_portable.external);
    assert!(external_portable.in_place);
    assert!(matches!(
        external_portable.target,
        Target::ExternalPortableEngine(ref id, _) if id == "emu"
    ));
}

#[tokio::test]
async fn resolve_engine_releases_uses_prebuilt_index_for_official_default_channel() {
    crate::tests::isolate_paths();
    let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
    let host = irori_engines::Host::current();
    let manifest = irori_engines::engines()
        .iter()
        .find(|m| {
            m.downloadable_on(host)
                && m.sources
                    .iter()
                    .any(|s| matches!(s, irori_engines::manifest::Source::Github { .. }))
        })
        .expect("at least one official downloadable GitHub engine")
        .clone();
    let id = manifest.id.clone();

    let indexed_release = releases::Release {
        version: "9.9.9".into(),
        date: Some("2026-12-01".into()),
        url: "https://example.invalid/emu-9.9.9.zip".into(),
        file_name: "emu-9.9.9.zip".into(),
        size: Some(123),
        sha256: None,
        checksum_url: None,
        extras: Vec::new(),
    };
    let mut index = irori_engines::catalog::ReleasesIndex::default();
    index.engines.insert(
        id.clone(),
        std::collections::BTreeMap::from([(host.key(), vec![indexed_release.clone()])]),
    );

    let status = crate::engines::EngineStatus {
        manifest,
        installations: Vec::new(),
        default: None,
        cores: Vec::new(),
        managed_flatpak: None,
        origin: irori_engines::CatalogOrigin::Official,
        effective_channel: irori_engines::ReleaseChannel::Stable,
        channel_overridden: false,
        effective_track_only: false,
        external_portable: None,
        rollback_version: None,
        data_home: std::path::PathBuf::new(),
    };

    // Automatic checks use the pre-built index with zero GitHub API calls.
    let reset = util::unix_now() + 1800;
    irori_core_io::github_releases::write_state(&irori_core_io::github_releases::CheckState {
        github: Some(irori_core_io::github_releases::Budget {
            limit: 60,
            remaining: 0,
            reset,
        }),
        ..Default::default()
    });
    let resolved = backend
        .resolve_engine_releases_for_check(
            &status,
            Some(&index),
            irori_core_io::github_releases::CheckKind::Automatic,
        )
        .await
        .unwrap();
    assert_eq!(resolved, vec![indexed_release]);

    // Manual checks bypass the index and attempt a live forge revalidation.
    let manual_err = backend
        .resolve_engine_releases_for_check(
            &status,
            Some(&index),
            irori_core_io::github_releases::CheckKind::Manual,
        )
        .await
        .unwrap_err();
    irori_core_io::github_releases::write_state(&Default::default());
    assert!(
        irori_core_io::github_releases::rate_limited(&manual_err).is_some(),
        "manual check must bypass the pre-built index and hit the forge guard: {manual_err:#}"
    );
}
