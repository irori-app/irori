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
