use std::io::Cursor;
use std::net::IpAddr;
use std::sync::Arc;

use irori_addon_options::{FileAccess, FileGrantTarget, FilePickKind, FilePickPermission};
use serde_json::json;

use super::*;
use crate::SecretsStore;
use crate::host_api::http::validate_mediated_url;
use crate::host_api::http_ext::{
    BLOCKED_LOCAL_PORTS, HttpBroker, is_allowed_local_ip, validate_local_url,
};
use crate::host_api::media_sys::{
    dispatch_auth_op, dispatch_image_op, generate_pkce_pair, system_hardware_summary,
};

fn make_store(root: &Path) -> (FileHandleStore, PathBuf, Arc<ExtensionStorageLayout>) {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let irori_root = root.join("irori");
    let layout = Arc::new(ExtensionStorageLayout::under(&irori_root));
    let policy = ConfinedFsPolicy {
        irori_roots: vec![
            layout.config_dir.clone(),
            layout.data_dir.clone(),
            layout.cache_dir.clone(),
            irori_root.join("state"),
        ],
        extra_blocked_roots: Vec::new(),
        home_dir: Some(home.clone()),
    };
    let fs = Arc::new(ConfinedFsCapability::new(policy.clone()));
    (
        FileHandleStore::new(Arc::clone(&layout), fs, policy),
        home,
        layout,
    )
}

fn folder_decl(access: FileAccess, grant: FileGrantTarget) -> FilePickPermission {
    FilePickPermission {
        id: "roms".into(),
        purpose: "roms".into(),
        kind: FilePickKind::Folder,
        access,
        grant,
    }
}

fn tiny_png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([0x20, 0x80, 0xe0, 0xff]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[test]
fn parent_grant_blocks_home_xdg_and_ancestors_and_allows_nested_game_dir() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, home, _) = make_store(tmp.path());
    let downloads = home.join("Downloads");
    let game_dir = home.join("Games").join("Retro").join("SNES");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::create_dir_all(&game_dir).unwrap();
    let file_in_home = home.join("file.txt");
    let file_in_dl = downloads.join("rom.sfc");
    let file_in_game = game_dir.join("mario.sfc");
    for f in [&file_in_home, &file_in_dl, &file_in_game] {
        std::fs::write(f, b"data").unwrap();
    }

    let decl = FilePickPermission {
        id: "p".into(),
        purpose: "p".into(),
        kind: FilePickKind::File,
        access: FileAccess::ReadWrite,
        grant: FileGrantTarget::Parent,
    };
    assert!(store.issue_grant("ext.a", &file_in_home, &decl).is_err());
    assert!(store.issue_grant("ext.a", &file_in_dl, &decl).is_err());
    let in_tmp = tmp.path().join("x.txt");
    std::fs::write(&in_tmp, b"x").unwrap();
    assert!(store.issue_grant("ext.a", &in_tmp, &decl).is_err());

    let g = store.issue_grant("ext.a", &file_in_game, &decl).unwrap();
    assert!(g.is_parent_grant);
    assert_eq!(g.kind, FilePickKind::Folder);
}

#[test]
fn confined_files_ops_assets_images_and_http_local_security() {
    let tmp = tempfile::tempdir().unwrap();
    let (store, home, layout) = make_store(tmp.path());
    let dir_a = home.join("Games").join("A");
    let dir_b = home.join("Games").join("B");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let decl = folder_decl(FileAccess::ReadWrite, FileGrantTarget::SelfOnly);
    let ga = store.issue_grant("ext.a", &dir_a, &decl).unwrap();
    let gb = store.issue_grant("ext.a", &dir_b, &decl).unwrap();

    let w1 = store
        .dispatch_op(
            "ext.a",
            &[],
            "host.files.write_text",
            &json!({"handle": ga.id, "rel": "note.txt", "text": "hello"}),
            false,
        )
        .unwrap();
    assert_eq!(w1["overwrote"], false);
    assert!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.write_text",
                &json!({"handle": ga.id, "rel": "note.txt", "text": "v2"}),
                false
            )
            .is_err()
    );
    let w2 = store
        .dispatch_op(
            "ext.a",
            &[],
            "host.files.write_text",
            &json!({"handle": ga.id, "rel": "note.txt", "text": "v2"}),
            true,
        )
        .unwrap();
    assert_eq!(w2["overwrote"], true);
    assert_eq!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.read_text",
                &json!({"handle": ga.id, "rel": "note.txt"}),
                false
            )
            .unwrap()["text"],
        "v2"
    );
    assert!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.read_text",
                &json!({"handle": ga.id, "rel": "../B/x"}),
                false
            )
            .is_err()
    );

    #[cfg(unix)]
    {
        let outside = tmp.path().join("secret.txt");
        std::fs::write(&outside, "topsecret").unwrap();
        std::os::unix::fs::symlink(&outside, dir_a.join("escape.txt")).unwrap();
        assert!(
            store
                .dispatch_op(
                    "ext.a",
                    &[],
                    "host.files.read_text",
                    &json!({"handle": ga.id, "rel": "escape.txt"}),
                    false
                )
                .is_err()
        );
    }

    store
        .dispatch_op(
            "ext.a",
            &[],
            "host.files.write_text",
            &json!({"handle": ga.id, "rel": "d.json", "text": "{\"k\":7}"}),
            false,
        )
        .unwrap();
    assert_eq!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.read_json",
                &json!({"handle": ga.id, "rel": "d.json"}),
                false
            )
            .unwrap()["value"]["k"],
        7
    );
    let rb = store
        .dispatch_op(
            "ext.a",
            &[],
            "host.files.read_bytes",
            &json!({"handle": ga.id, "rel": "note.txt", "offset": 1, "length": 1}),
            false,
        )
        .unwrap();
    assert_eq!(rb["bytes"], 1);
    assert_eq!(rb["eof"], true);

    assert_eq!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.mkdir",
                &json!({"handle": ga.id, "rel": "sub"}),
                false
            )
            .unwrap()["created"],
        true
    );
    std::fs::write(dir_a.join("sub").join("game.exe"), b"MZ").unwrap();
    std::fs::write(dir_a.join("sub").join("unins000.exe"), b"MZ").unwrap();
    let progs = store
        .dispatch_op(
            "ext.a",
            &[],
            "host.files.find_programs",
            &json!({"handle": ga.id}),
            false,
        )
        .unwrap();
    assert_eq!(progs["programs"].as_array().unwrap().len(), 1);
    assert!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.space",
                &json!({"handle": ga.id}),
                false
            )
            .unwrap()["total_bytes"]
            .as_u64()
            .unwrap()
            > 0
    );
    let mv = store.dispatch_op("ext.a", &[], "host.files.move_dir", &json!({"from_handle": ga.id, "from_rel": "sub", "to_handle": gb.id, "to_rel": "moved_sub"}), false).unwrap();
    assert_eq!(mv["moved"], true);
    assert!(dir_b.join("moved_sub").join("game.exe").is_file());

    // Assets + Images
    let bundle = tmp.path().join("bundle");
    std::fs::create_dir_all(bundle.join("assets")).unwrap();
    std::fs::write(bundle.join("assets").join("icon.txt"), "ok").unwrap();
    std::fs::write(bundle.join("assets").join("tile.png"), tiny_png()).unwrap();
    store.register_bundle_dir("ext.a", bundle);
    assert_eq!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.assets.read_text",
                &json!({"path": "icon.txt"}),
                false
            )
            .unwrap()["text"],
        "ok"
    );
    assert!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.assets.read_text",
                &json!({"path": "../manifest.json"}),
                false
            )
            .is_err()
    );

    let pal = dispatch_image_op(
        &store,
        "ext.a",
        "host.images.palette",
        &json!({"asset": "tile.png", "count": 3}),
    )
    .unwrap();
    assert_eq!(pal["colors"][0], "#2080e0");
    let ren = dispatch_image_op(
        &store,
        "ext.a",
        "host.images.render",
        &json!({"width": 8, "height": 8, "layers": [{"asset": "tile.png", "x": 0, "y": 0}]}),
    )
    .unwrap();
    assert!(ren["bytes"].as_u64().unwrap() > 16);

    // Save-as hook + PKCE + open_browser + hardware summary
    let out_file = dir_a.join("export.txt");
    let out_clone = out_file.clone();
    store.set_save_as_hook(Arc::new(move |_, _| Some(out_clone.clone())));
    assert_eq!(
        store
            .dispatch_op(
                "ext.a",
                &[],
                "host.files.save_as",
                &json!({"suggested_name": "report.txt", "text": "csv"}),
                true
            )
            .unwrap()["saved"],
        true
    );
    let (v, c) = generate_pkce_pair();
    assert_eq!(v.len(), 64);
    assert!(!c.is_empty());
    let opened = Arc::new(parking_lot::Mutex::new(String::new()));
    let opened_c = Arc::clone(&opened);
    let hook: crate::BrowserOpenHook = Arc::new(move |u| {
        *opened_c.lock() = u.to_owned();
        Ok(())
    });
    let rt = tokio::runtime::Runtime::new().unwrap();
    let secrets_tmp = SecretsStore::new(Arc::clone(&layout));
    let broker_tmp = HttpBroker::new(
        Arc::clone(&layout),
        Arc::new(SecretsStore::new(Arc::clone(&layout))),
    );
    let ctx_tmp = crate::ReverseRpcContext {
        key: crate::WorkerKey::default_slot("ext.a"),
        manifest: serde_json::from_value(json!({
            "manifest_version": 1, "id": "ext.a", "name": "A", "version": "1.0.0",
            "api_version": "1", "entry": "index.js",
            "permissions": { "hosts": ["*.example.org"] }
        }))
        .unwrap(),
    };
    rt.block_on(dispatch_auth_op(
        &ctx_tmp,
        false,
        &layout.cache_dir,
        (&secrets_tmp, &broker_tmp),
        (Some(&hook), None),
        (
            "host.auth.open_browser",
            &json!({ "url": "https://api.example.org/login" }),
        ),
    ))
    .unwrap();
    assert_eq!(*opened.lock(), "https://api.example.org/login");
    assert!(
        validate_mediated_url(&["*.example.org".into()], false, "https://example.org/").is_err()
    );
    assert!(system_hardware_summary()["os"].is_string());

    // http.local IP ranges, 35-port blocklist, TLS pin-first-use
    assert!(is_allowed_local_ip("127.0.0.1".parse::<IpAddr>().unwrap()));
    assert!(is_allowed_local_ip(
        "192.168.1.5".parse::<IpAddr>().unwrap()
    ));
    assert!(is_allowed_local_ip(
        "100.100.5.1".parse::<IpAddr>().unwrap()
    ));
    assert!(!is_allowed_local_ip("8.8.8.8".parse::<IpAddr>().unwrap()));
    assert!(!is_allowed_local_ip(
        "169.254.169.254".parse::<IpAddr>().unwrap()
    ));
    assert!(
        BLOCKED_LOCAL_PORTS.contains(&22)
            && BLOCKED_LOCAL_PORTS.contains(&6379)
            && BLOCKED_LOCAL_PORTS.contains(&27017)
    );
    assert!(validate_local_url(&["http://127.0.0.1:22".into()], "http://127.0.0.1:22/x").is_err());
    assert!(
        validate_local_url(
            &["http://127.0.0.1:8080".into()],
            "http://127.0.0.1:8080/api"
        )
        .is_ok()
    );
    assert!(
        validate_local_url(
            &["http://127.0.0.1:8080".into()],
            "http://127.0.0.1:9090/api"
        )
        .is_err()
    );
    let broker = HttpBroker::new(Arc::clone(&layout), Arc::new(SecretsStore::new(layout)));
    assert!(
        broker
            .verify_or_pin_tls("ext.a", "https://127.0.0.1:8443", "aa11")
            .unwrap()
    );
    assert!(
        !broker
            .verify_or_pin_tls("ext.a", "https://127.0.0.1:8443", "aa11")
            .unwrap()
    );
    assert!(
        broker
            .verify_or_pin_tls("ext.a", "https://127.0.0.1:8443", "bb22")
            .is_err()
    );
}

#[test]
fn web_login_capture_seals_cookies_and_never_returns_raw_secret() {
    use super::super::media_sys::seal_web_login_capture;
    use crate::ext_host::WorkerKey;
    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let secrets = Arc::new(SecretsStore::new(Arc::clone(&layout)));
    let broker = HttpBroker::new(Arc::clone(&layout), Arc::clone(&secrets));
    let wk = WorkerKey::default_slot("ext.auth");
    let hosts = vec!["https://api.example.org".into()];

    // Must refuse to return raw captured credentials when neither session_for nor secret_key is set.
    assert!(
        seal_web_login_capture(&wk, &hosts, &secrets, &broker, None, None, "sid=abc123").is_err()
    );
    // Must refuse session_for outside permissions.hosts.
    assert!(
        seal_web_login_capture(
            &wk,
            &hosts,
            &secrets,
            &broker,
            Some("evil.example.net"),
            None,
            "sid=abc123"
        )
        .is_err()
    );
    // Sealing into session_for stores cookies in HttpBroker and never echoes raw value to JS.
    let res = seal_web_login_capture(
        &wk,
        &hosts,
        &secrets,
        &broker,
        Some("api.example.org"),
        Some("login_blob"),
        "sid=super-secret-cookie; theme=dark",
    )
    .unwrap();
    assert_eq!(res["ok"], true);
    assert_eq!(res["sealed"], true);
    assert_eq!(res["cookies_sealed"], 2);
    assert!(res.get("captured").is_none());
    let serialized = res.to_string();
    assert!(!serialized.contains("super-secret-cookie"));
    let hdr = broker.cookie_header(&wk, "api.example.org").unwrap();
    assert!(hdr.contains("sid=super-secret-cookie"));
    assert_eq!(
        secrets.get(&wk, "login_blob").unwrap().as_deref(),
        Some("sid=super-secret-cookie; theme=dark")
    );
}

#[tokio::test]
async fn pin_first_use_verifier_blocks_unpinned_allows_pinned_and_rejects_rotated_cert() {
    use base64::Engine as _;
    use irori_addon_options::{NetworkPermissions, TlsPolicy};
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    const CERT1_SHA256: &str = "9eb625c661e00c23230c2a568ea78d5a0f0512600413267cc5e9e9af7e60ead3";
    const CERT1_B64: &str = "MIIBOzCB46ADAgECAhRLxopBFTm5zIUtZfPEDUuzvUlxljAKBggqhkjOPQQDAjAUMRIwEAYDVQQDDAkxMjcuMC4wLjEwHhcNMjcwMTAyMDQxMjU4WhcNMzYxMjMwMDQxMjU4WjAUMRIwEAYDVQQDDAkxMjcuMC4wLjEwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAAR5tAQBe8lPFfIZYyiLVBmc3McuVXvUT0l5NOeoZPZdq+T0SUQQPFVmvVMYLDHutspVBdRhkbNrhxd7A1+4llJXoxMwETAPBgNVHREECDAGhwR/AAABMAoGCCqGSM49BAMCA0cAMEQCIADRz5uZ7iv1Ogwrsjyc+AYFcpjKVtcfkJVcXqwQTpIGAiBUnuHG4uT5dsBlKq3BH/D8tnnxYX2pywDS3Ln3NNgy/w==";
    const KEY1_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgsiDl7ijYayjkroWWKSuuvyBVvKPE0T9vsjAiSJMGrjShRANCAAR5tAQBe8lPFfIZYyiLVBmc3McuVXvUT0l5NOeoZPZdq+T0SUQQPFVmvVMYLDHutspVBdRhkbNrhxd7A1+4llJX";
    const CERT2_B64: &str = "MIIBPTCB46ADAgECAhRTupNUnfF1zuN3h+LoK9zwLSaNXjAKBggqhkjOPQQDAjAUMRIwEAYDVQQDDAkxMjcuMC4wLjEwHhcNMjcwMTAyMDQxMjU4WhcNMzYxMjMwMDQxMjU4WjAUMRIwEAYDVQQDDAkxMjcuMC4wLjEwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASHH+Fa8HpWjoXQwP1UR207SbgWU/NL1tPl6ZnaedTpzUBr4aAstfdhZDwK1Nv2mCWp8IH5WUE67nWKL8cFRBzioxMwETAPBgNVHREECDAGhwR/AAABMAoGCCqGSM49BAMCA0kAMEYCIQDA+SaNsx9feylaFPi9zASVhiE2TWZdCIPyoypQ3ZExaAIhAK7+0pvSR2wpqgxusLAoWDb/mgU3DZFHZfJbqI9fySxR";
    const KEY2_B64: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQg4asyNK3kYZhSbqJ5IXZzD0/BbZLd/kY4+bi8M4Kp4nqhRANCAASHH+Fa8HpWjoXQwP1UR207SbgWU/NL1tPl6ZnaedTpzUBr4aAstfdhZDwK1Nv2mCWp8IH5WUE67nWKL8cFRBzi";

    async fn spawn_tls(cert_b64: &str, key_b64: &str) -> (u16, tokio::task::JoinHandle<()>) {
        let cert = CertificateDer::from(
            base64::engine::general_purpose::STANDARD
                .decode(cert_b64)
                .unwrap(),
        );
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
            base64::engine::general_purpose::STANDARD
                .decode(key_b64)
                .unwrap(),
        ));
        let provider = irori_core_io::http::default_tls_crypto_provider();
        let srv_cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(srv_cfg));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok((tcp, _)) = listener.accept().await else {
                    break;
                };
                let acc = acceptor.clone();
                tokio::spawn(async move {
                    if let Ok(mut tls) = acc.accept(tcp).await {
                        let mut buf = [0u8; 512];
                        let _ = tls.read(&mut buf).await;
                        let _ = tls
                            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong")
                            .await;
                        let _ = tls.shutdown().await;
                    }
                });
            }
        });
        (port, handle)
    }

    let tmp = tempfile::tempdir().unwrap();
    let layout = Arc::new(ExtensionStorageLayout::under(tmp.path()));
    let broker = HttpBroker::new(Arc::clone(&layout), Arc::new(SecretsStore::new(layout)));
    let (port1, h1) = spawn_tls(CERT1_B64, KEY1_B64).await;
    let origin1 = format!("https://127.0.0.1:{port1}");

    let mut manifest: crate::ExtensionManifest = serde_json::from_value(json!({
        "manifest_version": 1, "id": "ext.pin", "name": "Pin", "version": "1.0.0",
        "api_version": "1", "entry": "index.js", "permissions": {}
    }))
    .unwrap();
    manifest.permissions.network = NetworkPermissions {
        local_origins_from: vec!["server".into()],
        tls_policy: TlsPolicy::PinFirstUse,
        ..Default::default()
    };
    let ctx = crate::ext_host::ReverseRpcContext {
        key: crate::ext_host::WorkerKey::default_slot("ext.pin"),
        manifest: manifest.clone(),
    };
    let settings = Some(std::collections::BTreeMap::from([(
        "server".into(),
        Value::String(origin1.clone()),
    )]));

    // 1. Unpinned self-signed cert fails with TLS_PIN_REQUIRED:<origin>:<sha256>
    let err1 = broker
        .dispatch_fetch(
            &ctx,
            settings.clone(),
            false,
            true,
            json!({"url": format!("{origin1}/ping")}),
        )
        .await
        .unwrap_err();
    assert!(
        err1.to_string()
            .contains(&format!("TLS_PIN_REQUIRED:{origin1}:{CERT1_SHA256}")),
        "unexpected error: {err1:#}"
    );

    // 2. Pin cert1 -> subsequent HTTPS GET succeeds
    assert!(
        broker
            .verify_or_pin_tls("ext.pin", &origin1, CERT1_SHA256)
            .unwrap()
    );
    let ok = broker
        .dispatch_fetch(
            &ctx,
            settings,
            false,
            true,
            json!({"url": format!("{origin1}/ping")}),
        )
        .await
        .unwrap();
    assert_eq!(ok["status"], 200);
    assert_eq!(ok["body"], "pong");
    h1.abort();

    // 3. Different cert on pinned origin fails closed
    let (port2, h2) = spawn_tls(CERT2_B64, KEY2_B64).await;
    let origin2 = format!("https://127.0.0.1:{port2}");
    assert!(
        broker
            .verify_or_pin_tls("ext.pin", &origin2, CERT1_SHA256)
            .unwrap()
    );
    let settings2 = Some(std::collections::BTreeMap::from([(
        "server".into(),
        Value::String(origin2.clone()),
    )]));
    let err2 = broker
        .dispatch_fetch(
            &ctx,
            settings2,
            false,
            true,
            json!({"url": format!("{origin2}/ping")}),
        )
        .await
        .unwrap_err();
    assert!(
        err2.to_string().contains("TLS_PIN_REQUIRED:"),
        "unexpected: {err2:#}"
    );
    h2.abort();
}
