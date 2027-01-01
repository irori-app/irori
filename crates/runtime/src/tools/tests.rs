use super::*;

#[test]
fn reg_documents() {
    let doc = dll_override_reg(
        &[
            ("d3d11".into(), Some("native,builtin".into())),
            ("dxgi".into(), None),
        ],
        &[(
            "HKEY_LOCAL_MACHINE\\SOFTWARE\\NVIDIA Corporation\\Global\\NGXCore".into(),
            "FullPath".into(),
            "C:\\windows\\system32".into(),
        )],
    );
    assert_eq!(
        doc,
        "REGEDIT4\n\n[HKEY_CURRENT_USER\\Software\\Wine\\DllOverrides]\n\"d3d11\"=\"native,builtin\"\n\"dxgi\"=-\n\n[HKEY_LOCAL_MACHINE\\SOFTWARE\\NVIDIA Corporation\\Global\\NGXCore]\n\"FullPath\"=\"C:\\\\windows\\\\system32\"\n"
    );
}

#[test]
fn names() {
    assert_eq!(dll_stem("d3d11.dll"), "d3d11");
    assert_eq!(dll_stem("NVAPI64.DLL"), "NVAPI64");
    assert_eq!(strip_archive_ext("dxvk-2.5.tar.gz"), "dxvk-2.5");
    assert_eq!(DxTool::Vkd3d.dir32(), "x86");
    assert_eq!(DxTool::DxvkNvapi.strip(), 0);
    assert!(DxTool::Dxvk.url(Some((1, 2))).ends_with("v1.10.3"));
    assert!(DxTool::Dxvk.url(Some((1, 4))).ends_with("latest"));
    assert!(DxTool::Vkd3d.url(None).ends_with("latest"));
    assert!(DxTool::Dxvk.needs_vulkan_version());
    assert!(DxTool::Vkd3d.needs_vulkan_version());
    assert!(!DxTool::DxvkNvapi.needs_vulkan_version());
}

#[test]
fn lists_installable_releases() {
    let releases: Vec<GhRelease> = serde_json::from_str(
        r#"[
            {"tag_name": "v3.0", "prerelease": true,
             "assets": [{"name": "dxvk-3.0.tar.gz", "browser_download_url": "x"}]},
            {"tag_name": "v2.7",
             "assets": [{"name": "dxvk-2.7.tar.gz", "browser_download_url": "x"}]},
            {"tag_name": "v2.6", "assets": [{"name": "notes.txt", "browser_download_url": "x"}]}
        ]"#,
    )
    .unwrap();
    assert_eq!(installable_tags(&releases), ["v2.7"]);
}

#[test]
fn chosen_versions() {
    let settings = GameSettings {
        dxvk_version: " v2.7 ".into(),
        ..Default::default()
    };
    assert_eq!(chosen_tag(&settings, DxTool::Dxvk), Some("v2.7"));
    assert_eq!(chosen_tag(&settings, DxTool::Vkd3d), None);
    assert_eq!(chosen_tag(&settings, DxTool::DxvkNvapi), None);
    assert!(valid_tag("v2.7.1-rc_1"));
    for bad in ["", "..", "../x", "a/b", "v1?x=y", ".hidden"] {
        assert!(!valid_tag(bad), "{bad}");
    }
}

#[tokio::test]
async fn only_dlls_are_listed() {
    let dir = tempfile::tempdir().unwrap();
    for f in ["nvapi64.dll", "nvapi64-tests.exe", "nvofapi64.dll"] {
        std::fs::write(dir.path().join(f), b"").unwrap();
    }
    assert_eq!(
        dll_names(dir.path()).await,
        vec!["nvapi64.dll", "nvofapi64.dll"]
    );
    assert!(dll_names(&dir.path().join("missing")).await.is_empty());
}

#[test]
fn winetricks_path_adds_tool_folders_once() {
    let tools = [
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/opt/local/bin"),
    ];
    assert_eq!(
        winetricks_search_path(
            "/w/bin",
            Some(Path::new("/shim")),
            "/usr/bin:/bin:/opt/homebrew/bin",
            &tools
        ),
        "/w/bin:/shim:/usr/bin:/bin:/opt/homebrew/bin:/opt/local/bin"
    );
    assert_eq!(winetricks_search_path("", None, "", &[]), "");
}

#[cfg(unix)]
#[test]
fn seven_zip_shim_links_7zz_as_7z() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let real = bin.join("7zz");
    std::fs::write(&real, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o755)).unwrap();
    let shim_dir = dir.path().join("shim");
    let search = bin.to_string_lossy().into_owned();

    let shim = seven_zip_shim(&search, &shim_dir).unwrap();
    assert_eq!(std::fs::read_link(shim.join("7z")).unwrap(), real);
    // Made once: asking again keeps it.
    assert_eq!(seven_zip_shim(&search, &shim_dir), Some(shim_dir.clone()));

    // A real `7z` needs no shim, and without 7-Zip there is none to make.
    std::fs::copy(&real, bin.join("7z")).unwrap();
    assert_eq!(seven_zip_shim(&search, &shim_dir), None);
    let empty = dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    assert_eq!(
        seven_zip_shim(&empty.to_string_lossy(), &dir.path().join("other")),
        None
    );
}

#[test]
fn winetricks_lists() {
    let out = "Using winetricks 20250102 - sha256sum: abc\n===== dlls =====\nd3dx9                    MS d3dx9_??.dll\nvcrun2019  Visual C++ 2015-2019\n\n";
    assert_eq!(parse_winetricks_list(out), vec!["d3dx9", "vcrun2019"]);
}

#[tokio::test]
async fn fetch_tool_release_reuses_24h_cache_on_automatic_and_etag_on_manual() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    use tokio::net::TcpListener;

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
                let out = if req.contains("if-none-match: \"dxvk-v2.7\"") {
                    cond_304_c.fetch_add(1, Ordering::SeqCst);
                    "HTTP/1.1 304 Not Modified\r\nETag: \"dxvk-v2.7\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else {
                    let body = r#"{"tag_name":"v2.7","assets":[{"name":"dxvk-2.7.tar.gz","browser_download_url":"https://example.invalid/dxvk.tar.gz"}]}"#;
                    format!(
                        "HTTP/1.1 200 OK\r\nETag: \"dxvk-v2.7\"\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                };
                let _ = stream.write_all(out.as_bytes()).await;
            });
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let cache_path = dir.path().join("dxvk.json");
    let state_path = dir.path().join("state.json");
    let url = format!("http://{addr}/repos/doitsujin/dxvk/releases/latest");

    let first = fetch_tool_release_at(
        "DXVK",
        github_releases::CachedReleaseRequest {
            api_url: &url,
            cache_key: "tool:dxvk",
            cache_path: &cache_path,
            state_path: &state_path,
            check: CheckKind::Automatic,
            treat_as_github: false,
            fresh_secs: github_releases::RELEASE_CACHE_FRESH_SECS,
        },
    )
    .await
    .unwrap();
    assert_eq!(first.tag_name, "v2.7");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Within 24h TTL, automatic check makes zero HTTP requests.
    let second = fetch_tool_release_at(
        "DXVK",
        github_releases::CachedReleaseRequest {
            api_url: &url,
            cache_key: "tool:dxvk",
            cache_path: &cache_path,
            state_path: &state_path,
            check: CheckKind::Automatic,
            treat_as_github: false,
            fresh_secs: github_releases::RELEASE_CACHE_FRESH_SECS,
        },
    )
    .await
    .unwrap();
    assert_eq!(second.tag_name, "v2.7");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Manual check revalidates with If-None-Match and reuses cached payload on 304.
    let third = fetch_tool_release_at(
        "DXVK",
        github_releases::CachedReleaseRequest {
            api_url: &url,
            cache_key: "tool:dxvk",
            cache_path: &cache_path,
            state_path: &state_path,
            check: CheckKind::Manual,
            treat_as_github: false,
            fresh_secs: github_releases::RELEASE_CACHE_FRESH_SECS,
        },
    )
    .await
    .unwrap();
    assert_eq!(third.tag_name, "v2.7");
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(cond_304.load(Ordering::SeqCst), 1);
    server.abort();
}
