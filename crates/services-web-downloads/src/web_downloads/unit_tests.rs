//! Unit tests for web download title cleanup, HTTP probing, `fs_guard` safe
//! deletion, password-error detection, and persisted state recovery.

use std::sync::Arc;
use std::time::Duration;

use irori_test_server::{Resp, TestServer};
use parking_lot::Mutex;

use super::http_probe::{
    DirectProbe, fetch_remote_torrent_bytes, parse_content_disposition_filename, probe_direct_url,
    unique_file_name,
};
use super::model::{PostAction, WebDownload, WebDownloadId, WebDownloadState};
use super::post_process::{self, clean_game_title, delete_download_files};

#[test]
fn clean_game_title_strips_versions_and_platform_tags() {
    assert_eq!(clean_game_title("Hades_v1.38_win64_portable.zip"), "Hades");
    assert_eq!(
        clean_game_title("Hollow.Knight.v1.5.78.Linux.x64.tar.gz"),
        "Hollow Knight"
    );
    assert_eq!(clean_game_title("Celeste [win64] (v1.4.0).7z"), "Celeste");
    assert_eq!(
        clean_game_title("setup_Stardew_Valley_1.6.exe"),
        "Stardew Valley"
    );
    assert_eq!(
        clean_game_title("Cyberpunk.2077.v2.12.zip"),
        "Cyberpunk 2077"
    );
}

#[test]
fn content_disposition_and_collision_dedup_work() {
    assert_eq!(
        parse_content_disposition_filename(
            "attachment; filename=\"fallback.zip\"; filename*=UTF-8''My%20Game%20v1.zip"
        )
        .as_deref(),
        Some("My Game v1.zip")
    );
    assert_eq!(
        parse_content_disposition_filename("attachment; filename=\"demo.7z\"").as_deref(),
        Some("demo.7z")
    );
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(unique_file_name(tmp.path(), "game.zip"), "game.zip");
    std::fs::write(tmp.path().join("game.zip"), b"existing").unwrap();
    assert_eq!(unique_file_name(tmp.path(), "game.zip"), "game (2).zip");
}

#[test]
fn fs_guard_refuses_deleting_download_root_and_cleans_partials() {
    let tmp = tempfile::tempdir().unwrap();
    let dl_root = tmp.path().join("Downloads");
    std::fs::create_dir_all(&dl_root).unwrap();
    let app = irori_settings_schema::AppSettings {
        default_install_path: tmp.path().join("Games").display().to_string(),
        web_downloads: irori_settings_schema::WebDownloadPrefs {
            default_folder: dl_root.display().to_string(),
            ..Default::default()
        },
        ..Default::default()
    };

    let bad_item = WebDownload {
        id: WebDownloadId::new(),
        destination: dl_root.clone(),
        output_path: Some(dl_root.clone()),
        ..Default::default()
    };
    assert!(delete_download_files(&bad_item, &app).is_err());

    let file = dl_root.join("sample.bin");
    let part = irori_depot::path::part_path(&file);
    let seg = irori_depot::path::seg_path(&file);
    let aria2 = dl_root.join("sample.bin.aria2");
    std::fs::write(&part, b"p").unwrap();
    std::fs::write(&seg, b"s").unwrap();
    std::fs::write(&aria2, b"a").unwrap();

    let item = WebDownload {
        id: WebDownloadId::new(),
        destination: dl_root,
        output_path: Some(file),
        ..Default::default()
    };
    delete_download_files(&item, &app).unwrap();
    assert!(!part.exists());
    assert!(!seg.exists());
    assert!(!aria2.exists());
}

#[test]
fn post_process_detects_password_required_errors() {
    let rar_pw = anyhow::Error::new(irori_mods::archive::PasswordRequired);
    assert!(post_process::is_password_error(&rar_pw));
    let zip_pw = anyhow::anyhow!("Password required to decrypt file");
    assert!(post_process::is_password_error(&zip_pw));
    let other = anyhow::anyhow!("corrupt CRC mismatch");
    assert!(!post_process::is_password_error(&other));
}

#[tokio::test]
async fn probe_sends_identity_encoding_and_remote_torrent_fetch_is_cancellable() {
    let seen = Arc::new(Mutex::new(Vec::<(String, String, Option<String>)>::new()));
    let seen_srv = seen.clone();
    let server = TestServer::start(move |req| {
        let ae = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("accept-encoding"))
            .map(|(_, v)| v.clone());
        seen_srv
            .lock()
            .push((req.method.clone(), req.path.clone(), ae));
        match (req.method.as_str(), req.path.as_str()) {
            ("HEAD", "/head") => Resp {
                status: 200,
                headers: vec![("Content-Length".into(), "42".into())],
                ..Default::default()
            },
            ("HEAD", "/range") => Resp::status(405),
            ("GET", "/range") => Resp {
                status: 206,
                headers: vec![("Content-Range".into(), "bytes 0-0/1234".into())],
                body: vec![b'x'],
                ..Default::default()
            },
            ("GET", "/slow.torrent") => Resp {
                status: 200,
                hang_after: Some(10),
                body: b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:12345678901234567890ee".to_vec(),
                ..Default::default()
            },
            _ => Resp::status(404),
        }
    });

    let cancel = irori_core::CancellationToken::new();
    match probe_direct_url(&server.url("/head"), &cancel)
        .await
        .unwrap()
    {
        DirectProbe::File { size, .. } => assert_eq!(size, 42),
        other => panic!("expected DirectProbe::File, got {other:?}"),
    }
    match probe_direct_url(&server.url("/range"), &cancel)
        .await
        .unwrap()
    {
        DirectProbe::File { size, .. } => assert_eq!(size, 1234),
        other => panic!("expected DirectProbe::File, got {other:?}"),
    }

    let recorded = seen.lock().clone();
    assert_eq!(recorded.len(), 3);
    for (method, path, ae) in &recorded {
        assert_eq!(
            ae.as_deref(),
            Some("identity"),
            "missing Accept-Encoding: identity on {method} {path}"
        );
    }

    let fetch_cancel = irori_core::CancellationToken::new();
    let trigger = fetch_cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(50)).await;
        trigger.cancel();
    });
    let started = std::time::Instant::now();
    let err = fetch_remote_torrent_bytes(&server.url("/slow.torrent"), &fetch_cancel)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("cancelled"), "{err:#}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "remote torrent fetch did not cancel promptly"
    );
}

#[test]
fn load_recovers_interrupted_setup_installer_back_to_finished_without_redownload() {
    let dir = tempfile::tempdir().unwrap();
    let state_path = dir.path().join("web-downloads.json");
    let installer = dir.path().join("setup.exe");
    let persisted = super::WebDownloadsState {
        active: vec![
            WebDownload {
                id: "inst-1".into(),
                title: "Repack Setup".into(),
                state: WebDownloadState::Installing,
                post_action: PostAction::InstallSetup {
                    installer: installer.clone(),
                    kind: "inno".into(),
                },
                ..Default::default()
            },
            WebDownload {
                id: "dl-2".into(),
                title: "Running Archive".into(),
                state: WebDownloadState::Running,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    irori_core_io::json_store::write(&state_path, &persisted).unwrap();

    let loaded = super::WebDownloadsState::load_from(&state_path, true);
    assert_eq!(loaded.active.len(), 1);
    assert_eq!(loaded.active[0].id.as_str(), "dl-2");
    assert_eq!(loaded.active[0].state, WebDownloadState::Queued);

    assert_eq!(loaded.finished.len(), 1);
    assert_eq!(loaded.finished[0].id.as_str(), "inst-1");
    assert_eq!(loaded.finished[0].state, WebDownloadState::Done);
    assert_eq!(
        loaded.finished[0].post_action,
        PostAction::InstallSetup {
            installer,
            kind: "inno".into(),
        }
    );
}

#[test]
fn paused_direct_transfer_keeps_last_sample_on_cancel() {
    let mut state = super::WebDownloadsState::default();
    let id = WebDownloadId::new();
    state.active.push(WebDownload {
        id: id.clone(),
        bytes_done: 4096,
        bytes_total: 8192,
        ..Default::default()
    });
    let mut task = super::RunningWebTask::new(irori_core::CancellationToken::new());
    task.stop = Some(super::StopReason::Pause {
        user_initiated: true,
    });
    state.running.insert(id.clone(), task);
    super::worker::record_direct_progress(&mut state, &id, irori_depot::Progress::default(), false);
    assert_eq!(state.active.first().map(|e| e.bytes_done), Some(4096));
}

#[test]
fn direct_resume_skips_only_the_initial_empty_tick() {
    let mut state = super::WebDownloadsState::default();
    let id = WebDownloadId::new();
    state.active.push(WebDownload {
        id: id.clone(),
        bytes_done: 4096,
        bytes_total: 8192,
        ..Default::default()
    });
    for (first, bytes, expected) in [
        (true, 0, 4096),
        (false, 0, 0),
        (false, 1024, 1024),
        (true, 512, 512),
    ] {
        let sample = irori_depot::Progress {
            bytes_done: bytes,
            bytes_total: 8192,
            ..Default::default()
        };
        super::worker::record_direct_progress(&mut state, &id, sample, first);
        assert_eq!(state.active.first().map(|e| e.bytes_done), Some(expected));
    }
}
