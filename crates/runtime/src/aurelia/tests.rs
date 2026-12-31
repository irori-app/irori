use std::cmp::Ordering;

use tempfile::TempDir;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

async fn serve_once(body: String) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut req = [0u8; 2048];
        let _ = sock.read(&mut req).await;
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });
    (format!("http://{addr}/releases/latest"), handle)
}

#[test]
fn compares_versions_semantically() {
    assert_eq!(compare_versions("v0.10.0", "0.5.0"), Ordering::Greater);
    assert_eq!(compare_versions("0.5.0", "v0.5.0"), Ordering::Equal);
    assert_eq!(compare_versions("0.6.0", "0.6.0-rc.1"), Ordering::Greater);
    assert_eq!(compare_versions("0.5.0", "0.5.1"), Ordering::Less);
}

#[tokio::test]
async fn check_update_skips_when_disabled() {
    let app = AppSettings {
        steam_use_aurelia: false,
        ..Default::default()
    };
    assert_eq!(
        check_update(&app, CheckKind::Manual).await.unwrap(),
        None,
        "disabled opt-in Aurelia must perform zero network checks"
    );
}

#[tokio::test]
async fn check_update_from_api_reports_managed_external_and_up_to_date() {
    let dir = TempDir::new().unwrap();
    let release_json = serde_json::json!({
        "tag_name": "v0.6.0",
        "html_url": "https://github.com/Drackrath/Aurelia/releases/tag/v0.6.0",
        "assets": [
            {"name": "aurelia_linux_x86_64", "browser_download_url": "https://github.com/Drackrath/Aurelia/releases/download/v0.6.0/aurelia_linux_x86_64"},
            {"name": "SHA256SUMS", "browser_download_url": "https://github.com/Drackrath/Aurelia/releases/download/v0.6.0/SHA256SUMS"}
        ]
    })
    .to_string();

    // 1. Newer managed release -> in-place update reported with notes URL.
    let (url, server) = serve_once(release_json.clone()).await;
    let got = check_update_from_api(
        &url,
        "aurelia_linux_x86_64",
        "0.5.0",
        false,
        CheckKind::Manual,
        &dir.path().join("state-1.json"),
        false,
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(
        got,
        Some(AureliaUpdate {
            installed: "0.5.0".into(),
            latest: "0.6.0".into(),
            notes_url: Some("https://github.com/Drackrath/Aurelia/releases/tag/v0.6.0".into()),
            external: false,
        })
    );

    // 2. Already on 0.6.0 -> None.
    let (url, server) = serve_once(release_json.clone()).await;
    let got = check_update_from_api(
        &url,
        "aurelia_linux_x86_64",
        "0.6.0",
        false,
        CheckKind::Manual,
        &dir.path().join("state-2.json"),
        false,
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(got, None);

    // 3. External (PATH/custom) binary still notifies with external=true even without asset match.
    let no_sums_json = serde_json::json!({
        "tag_name": "v0.7.0",
        "html_url": "https://github.com/Drackrath/Aurelia/releases/tag/v0.7.0",
        "assets": []
    })
    .to_string();
    let (url, server) = serve_once(no_sums_json.clone()).await;
    let got = check_update_from_api(
        &url,
        "aurelia_linux_x86_64",
        "0.6.0",
        true,
        CheckKind::Manual,
        &dir.path().join("state-3.json"),
        false,
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(
        got,
        Some(AureliaUpdate {
            installed: "0.6.0".into(),
            latest: "0.7.0".into(),
            notes_url: Some("https://github.com/Drackrath/Aurelia/releases/tag/v0.7.0".into()),
            external: true,
        })
    );

    // 4. Managed binary fails closed when release lacks SHA256SUMS or platform asset.
    let (url, server) = serve_once(no_sums_json).await;
    let got = check_update_from_api(
        &url,
        "aurelia_linux_x86_64",
        "0.6.0",
        false,
        CheckKind::Manual,
        &dir.path().join("state-4.json"),
        false,
    )
    .await
    .unwrap();
    server.await.unwrap();
    assert_eq!(got, None);
}

async fn serve_aurelia_release(
    asset_name: &'static str,
    payload: Vec<u8>,
) -> (String, tokio::task::JoinHandle<()>) {
    use sha2::Digest as _;
    let hex_sha = hex::encode(sha2::Sha256::digest(&payload));
    let sums = format!("{hex_sha}  {asset_name}\n").into_bytes();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let release_json = serde_json::json!({
        "tag_name": "v0.6.1",
        "html_url": "https://github.com/Drackrath/Aurelia/releases/tag/v0.6.1",
        "assets": [
            {"name": asset_name, "browser_download_url": format!("http://{addr}/bin")},
            {"name": "SHA256SUMS", "browser_download_url": format!("http://{addr}/sums")}
        ]
    })
    .to_string()
    .into_bytes();

    let handle = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut req = [0u8; 4096];
            let n = sock.read(&mut req).await.unwrap();
            let head = String::from_utf8_lossy(&req[..n]);
            let first_line = head.lines().next().unwrap_or("");
            let (ctype, body): (&str, &[u8]) = if first_line.contains(" /releases/latest ") {
                ("application/json", &release_json)
            } else if first_line.contains(" /sums ") {
                ("text/plain", &sums)
            } else {
                ("application/octet-stream", &payload)
            };
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(header.as_bytes()).await.unwrap();
            sock.write_all(body).await.unwrap();
        }
    });
    (format!("http://{addr}/releases/latest"), handle)
}

#[cfg(unix)]
#[tokio::test]
async fn install_stops_existing_daemon_before_replacing_binary() {
    use std::os::unix::fs::PermissionsExt as _;

    let dir = TempDir::new().unwrap();
    let dest = dir.path().join("aurelia-tools");
    std::fs::create_dir_all(&dest).unwrap();
    let existing = dest.join("aurelia");
    let marker = dir.path().join("daemon-stop-args.txt");

    // Seed an existing executable that records any CLI arguments invoked before replacement.
    let script = format!("#!/bin/sh\necho \"$*\" > \"{}\"\n", marker.display());
    std::fs::write(&existing, script).unwrap();
    std::fs::set_permissions(&existing, std::fs::Permissions::from_mode(0o755)).unwrap();

    let new_binary = b"#!/bin/sh\necho new-aurelia-0.6.1\n".to_vec();
    let (api_url, server) = serve_aurelia_release("aurelia_linux_x86_64", new_binary.clone()).await;

    let installed = install_from_api(
        InstallTarget {
            api_url: &api_url,
            asset: "aurelia_linux_x86_64",
            bin_name: "aurelia",
            dest: &dest,
            state_path: &dir.path().join("gh-state.json"),
            verify_host: false,
        },
        &irori_core::install::ignore_progress(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    server.await.unwrap();

    assert_eq!(installed, existing);
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap().trim(),
        "daemon stop",
        "updating an existing Aurelia binary must stop the running daemon first"
    );
    assert_eq!(std::fs::read(&existing).unwrap(), new_binary);
    assert!(!dest.join("aurelia.part").exists());
    assert!(!dest.join(".download").exists());
}

#[tokio::test]
async fn install_succeeds_on_fresh_install_without_existing_binary() {
    let dir = TempDir::new().unwrap();
    let dest = dir.path().join("aurelia-fresh");
    let payload = b"aurelia-fresh-payload".to_vec();
    let (api_url, server) = serve_aurelia_release("aurelia_linux_x86_64", payload.clone()).await;

    let installed = install_from_api(
        InstallTarget {
            api_url: &api_url,
            asset: "aurelia_linux_x86_64",
            bin_name: "aurelia",
            dest: &dest,
            state_path: &dir.path().join("gh-state.json"),
            verify_host: false,
        },
        &irori_core::install::ignore_progress(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    server.await.unwrap();

    assert_eq!(std::fs::read(&installed).unwrap(), payload);
    assert!(!dest.join(".download").exists());
}

#[test]
fn locked_binary_error_classification_and_clear_message() {
    let denied = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Access is denied");
    assert!(is_binary_locked_error(&denied));
    let msg = format!("{:#}", format_finalize_error(denied, true));
    assert!(
        msg.contains("Aurelia daemon is still running"),
        "expected actionable daemon lock message, got: {msg}"
    );

    let denied_fresh =
        std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Access is denied");
    let fresh_msg = format!("{:#}", format_finalize_error(denied_fresh, false));
    assert!(
        fresh_msg.contains("Couldn't save Aurelia binary"),
        "fresh install should not blame a running daemon: {fresh_msg}"
    );

    let not_found = std::io::Error::new(std::io::ErrorKind::NotFound, "missing");
    assert!(!is_binary_locked_error(&not_found));
}

#[tokio::test]
async fn check_update_from_api_reuses_24h_cache_on_automatic_and_etag_on_manual() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let hits = Arc::new(AtomicUsize::new(0));
    let hits_c = hits.clone();
    let cond_304 = Arc::new(AtomicUsize::new(0));
    let cond_304_c = cond_304.clone();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let hits_c = hits_c.clone();
            let cond_304_c = cond_304_c.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                hits_c.fetch_add(1, Ordering::SeqCst);
                let out = if req.contains("if-none-match: \"aur-v0.6\"") {
                    cond_304_c.fetch_add(1, Ordering::SeqCst);
                    "HTTP/1.1 304 Not Modified\r\nETag: \"aur-v0.6\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    let body = serde_json::json!({
                        "tag_name": "v0.6.0",
                        "html_url": "https://github.com/Drackrath/Aurelia/releases/tag/v0.6.0",
                        "assets": [
                            {"name": "aurelia_linux_x86_64", "browser_download_url": "https://github.com/Drackrath/Aurelia/releases/download/v0.6.0/aurelia_linux_x86_64"},
                            {"name": "SHA256SUMS", "browser_download_url": "https://github.com/Drackrath/Aurelia/releases/download/v0.6.0/SHA256SUMS"}
                        ]
                    })
                    .to_string();
                    format!(
                        "HTTP/1.1 200 OK\r\nETag: \"aur-v0.6\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = stream.write_all(out.as_bytes()).await;
            });
        }
    });

    let dir = TempDir::new().unwrap();
    let state = dir.path().join("aurelia-state.json");
    let api_url = format!("http://{addr}/releases/latest");

    let first = check_update_from_api(
        &api_url,
        "aurelia_linux_x86_64",
        "0.5.0",
        false,
        CheckKind::Automatic,
        &state,
        false,
    )
    .await
    .unwrap();
    assert_eq!(first.as_ref().map(|u| u.latest.as_str()), Some("0.6.0"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Within 24h TTL, automatic check makes zero network requests.
    let second = check_update_from_api(
        &api_url,
        "aurelia_linux_x86_64",
        "0.5.0",
        false,
        CheckKind::Automatic,
        &state,
        false,
    )
    .await
    .unwrap();
    assert_eq!(second, first);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Manual check sends If-None-Match and reuses cached release on 304.
    let third = check_update_from_api(
        &api_url,
        "aurelia_linux_x86_64",
        "0.5.0",
        false,
        CheckKind::Manual,
        &state,
        false,
    )
    .await
    .unwrap();
    assert_eq!(third, first);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(cond_304.load(Ordering::SeqCst), 1);
    server.abort();
}

#[test]
fn should_run_on_host_routes_shared_flatpak_paths_only_with_host_spawn() {
    let managed = Path::new("/home/user/.var/app/app.irori.Irori/data/irori/tools/aurelia/aurelia");
    let bazzite_managed =
        Path::new("/var/home/user/.var/app/app.irori.Irori/data/irori/tools/aurelia/aurelia");
    let custom = Path::new("/home/user/.local/bin/aurelia");

    assert!(should_run_on_host(managed, true, true, true));
    assert!(should_run_on_host(bazzite_managed, true, true, true));
    assert!(should_run_on_host(custom, true, true, true));

    // Sandboxed Flatpak without host-spawn must keep on_host = false.
    assert!(!should_run_on_host(managed, true, true, false));
    // Native Linux and non-Linux never wrap with flatpak-spawn.
    assert!(!should_run_on_host(managed, true, false, true));
    assert!(!should_run_on_host(managed, false, true, true));
    // Shared mounted media path on host is allowed; sandbox-private, system, relative, and `..` paths stay sandboxed.
    assert!(should_run_on_host(
        Path::new("/run/media/deck/sd/aurelia"),
        true,
        true,
        true
    ));
    for blocked in [
        "/app/bin/aurelia",
        "/usr/bin/aurelia",
        "/bin/aurelia",
        "/tmp/test-aurelia/aurelia",
        "/run/user/1000/aurelia",
        "/run/flatpak/aurelia",
        "aurelia",
        "./aurelia",
        "/home/user/../../tmp/aurelia",
    ] {
        assert!(
            !should_run_on_host(Path::new(blocked), true, true, true),
            "{blocked} must not run via flatpak-spawn --host"
        );
    }
}
