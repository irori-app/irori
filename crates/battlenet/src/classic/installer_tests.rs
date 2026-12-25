// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;
use crate::classic::stub::{StubMetadata, Value};

const COOKIE_VAL: &str = "demo=expires=1~access=/x/*~md5=00";
const SAMPLE_SERVER: &str = "http://demo.blizzard.com.edgesuite.net/x/deDE";
const PIECE_SIZE: usize = 100;

fn bstr(value: &str) -> String {
    format!("{}:{value}", value.len())
}

fn synthetic_stub(files: &[(&[&str], &[u8])], server: &str) -> Vec<u8> {
    let all: Vec<u8> = files.iter().flat_map(|f| f.1).copied().collect();
    let mut torrent = format!(
        "d{}{}{}d{}l",
        bstr("direct download"),
        bstr(server),
        bstr("info"),
        bstr("files")
    );
    for (path, content) in files {
        let encoded_path: String = path.iter().map(|part| bstr(part)).collect();
        torrent += &format!(
            "d{}i{}e{}l{encoded_path}ee",
            bstr("length"),
            content.len(),
            bstr("path")
        );
    }
    torrent += &format!("e{}i{PIECE_SIZE}e{}", bstr("piece length"), bstr("pieces"));
    let hashes: Vec<u8> = all
        .chunks(PIECE_SIZE)
        .flat_map(|piece| Sha1::digest(piece).to_vec())
        .collect();
    let mut torrent = torrent.into_bytes();
    torrent.extend(format!("{}:", hashes.len()).bytes());
    torrent.extend(hashes);
    torrent.extend(format!("e{}i1ee", bstr("use pieces")).bytes());

    let mut stub = b"MZ code".to_vec();
    for (tag, payload) in [
        (b"PSER", torrent.as_slice()),
        (b"IKOC", COOKIE_VAL.as_bytes()),
        (b"EDOM", b"1234"),
    ] {
        stub.extend(payload);
        stub.extend(tag);
        stub.extend((-(payload.len() as i32)).to_le_bytes());
    }
    stub
}

struct MockClassicServer {
    base_url: String,
    asked: Arc<Mutex<Vec<String>>>,
    seen_cookies: Arc<Mutex<Vec<String>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockClassicServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockClassicServer {
    async fn start<F>(build_routes: F) -> Self
    where
        F: FnOnce(&str) -> HashMap<String, Vec<u8>>,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let base_url = format!("http://{addr}");
        let routes = Arc::new(build_routes(&base_url));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen_cookies = Arc::new(Mutex::new(Vec::new()));
        let asked_bg = Arc::clone(&asked);
        let cookies_bg = Arc::clone(&seen_cookies);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let routes = Arc::clone(&routes);
                let asked = Arc::clone(&asked_bg);
                let cookies = Arc::clone(&cookies_bg);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let Ok(n) = stream.read(&mut buf).await else {
                        return;
                    };
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let mut lines = req.lines();
                    let path = lines
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("/")
                        .to_owned();
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':')
                            && k.trim().eq_ignore_ascii_case("cookie")
                        {
                            cookies
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .push(v.trim().to_owned());
                        }
                    }
                    asked
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(path.clone());
                    let (status, body) = match routes.get(&path) {
                        Some(bytes) => ("200 OK", bytes.as_slice()),
                        None => ("404 Not Found", b"missing".as_slice()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    if stream.write_all(head.as_bytes()).await.is_ok() {
                        let _ = stream.write_all(body).await;
                    }
                });
            }
        });
        Self {
            base_url,
            asked,
            seen_cookies,
            handle,
        }
    }
}

fn test_client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .expect("client")
}

#[test]
fn rejects_unsafe_paths_non_publisher_hosts_and_truncated_stubs() {
    let valid = |path: &[&str], server: &str| {
        StubMetadata::read(
            &synthetic_stub(&[(path, b"x"), (&[TOME], b"MZ")], server),
            false,
        )
        .is_some()
    };
    assert!(valid(&["a", "b"], SAMPLE_SERVER));
    for bad_path in [
        &["..", "b"][..],
        &["/etc"],
        &["a/b"],
        &["a\\b"],
        &["."],
        &[""],
        &[],
    ] {
        assert!(!valid(bad_path, SAMPLE_SERVER), "{bad_path:?}");
    }
    for bad_server in [
        "http://example.com/x",
        "http://127.0.0.1:8080/x",
        "http://a.blizzard.com.example.com/",
        "file:///x",
        "http://example.com?.blizzard.com/",
        "http://me@a.blizzard.com/x",
        "http://.blizzard.com/x",
    ] {
        assert!(!valid(&["a"], bad_server), "{bad_server}");
    }
    let whole = synthetic_stub(&[(&[TOME], b"MZ")], SAMPLE_SERVER);
    let without_last = whole.len() - (4 + 8);
    for end in (0..whole.len()).filter(|end| *end != without_last) {
        assert_eq!(StubMetadata::read(&whole[..end], false), None);
    }
    assert!(Value::read("l".repeat(100_000).as_bytes(), 0).is_none());
}

#[tokio::test]
async fn downloads_resumes_and_repairs_classic_tome_over_http() {
    let tome: Vec<u8> = (0..730).map(|n| (n * 7 % 251) as u8).collect();
    let tome_for_routes = tome.clone();
    let server = MockClassicServer::start(move |base| {
        let piece_base = format!("{base}/pieces/d2");
        let files: [(&[&str], &[u8]); 4] = [
            (&["DirectX", "a.cab"], b"a small file"),
            (&["empty"], b""),
            (&[TOME], &tome_for_routes),
            (&["Installer.exe"], b"MZ the installer"),
        ];
        let mut routes = HashMap::new();
        routes.insert(
            format!("{LEGACY_STUB_PATH}?os=win&locale=deDE&product=D2DV"),
            synthetic_stub(&files, &piece_base),
        );
        let all: Vec<u8> = files.iter().flat_map(|f| f.1).copied().collect();
        for (idx, piece) in all.chunks(PIECE_SIZE).enumerate() {
            routes.insert(format!("/pieces/d2/{idx}"), piece.to_vec());
        }
        routes
    })
    .await;

    let dir = tempfile::tempdir().expect("tempdir");
    let client = test_client();
    let d2 = classic::find("d2").expect("d2");
    let mut opts = ClassicInstallOptions::new(d2, false, "deDE", dir.path().join("Diablo II"));
    opts.legacy_base_url = Some(server.base_url.clone());

    let summary = download_classic(&client, &opts, None, |_| {})
        .await
        .expect("initial download");
    assert_eq!(summary.staged, vec![d2]);
    let staged_tome = d2.download_in(&opts.install_dir).join(TOME);
    assert_eq!(fs::read(&staged_tome).expect("read tome"), tome);
    assert!(
        server
            .seen_cookies
            .lock()
            .expect("cookies")
            .iter()
            .all(|c| c == COOKIE_VAL)
    );
    let initial_piece_hits = server
        .asked
        .lock()
        .expect("asked")
        .iter()
        .filter(|p| p.starts_with("/pieces/"))
        .count();
    assert_eq!(initial_piece_hits, 8);

    // Second run re-fetches only the 2 boundary pieces shared with neighboring files.
    server.asked.lock().expect("clear").clear();
    download_classic(&client, &opts, None, |_| {})
        .await
        .expect("resume download");
    let resume_piece_hits = server
        .asked
        .lock()
        .expect("asked")
        .iter()
        .filter(|p| p.starts_with("/pieces/"))
        .count();
    assert_eq!(resume_piece_hits, 2);

    // Corrupt a middle byte; resume repairs that piece too.
    let file = OpenOptions::new()
        .write(true)
        .open(&staged_tome)
        .expect("open tome");
    write_all_at(&file, b"?", 350).expect("corrupt");
    server.asked.lock().expect("clear").clear();
    download_classic(&client, &opts, None, |_| {})
        .await
        .expect("repair download");
    let repair_piece_hits = server
        .asked
        .lock()
        .expect("asked")
        .iter()
        .filter(|p| p.starts_with("/pieces/"))
        .count();
    assert_eq!(repair_piece_hits, 3);
    assert_eq!(fs::read(&staged_tome).expect("repaired tome"), tome);
}

#[tokio::test]
async fn downloads_base_and_expansion_together() {
    let server = MockClassicServer::start(|base| {
        let mut routes = HashMap::new();
        for (code, path, fill) in [("D2DV", "d2", 3u8), ("D2XP", "d2lod", 5u8)] {
            let tome: Vec<u8> = (0..250).map(|n| (n as u8).wrapping_mul(fill)).collect();
            let files: [(&[&str], &[u8]); 1] = [(&[TOME], &tome)];
            let piece_base = format!("{base}/pieces/{path}");
            routes.insert(
                format!("{LEGACY_STUB_PATH}?os=win&locale=enUS&product={code}"),
                synthetic_stub(&files, &piece_base),
            );
            for (idx, piece) in tome.chunks(PIECE_SIZE).enumerate() {
                routes.insert(format!("/pieces/{path}/{idx}"), piece.to_vec());
            }
        }
        routes
    })
    .await;

    let dir = tempfile::tempdir().expect("tempdir");
    let client = test_client();
    let d2 = classic::find("d2").expect("d2");
    let d2lod = classic::find("d2lod").expect("d2lod");
    let mut opts = ClassicInstallOptions::new(d2, true, "enUS", dir.path().join("Diablo II"));
    opts.legacy_base_url = Some(server.base_url.clone());

    let summary = download_classic(&client, &opts, None, |_| {})
        .await
        .expect("download both");
    assert_eq!(summary.staged, vec![d2, d2lod]);
    assert_eq!(summary.total_bytes, 500);
    assert_eq!(summary.downloaded_bytes, 500);
    assert_eq!(
        fs::metadata(d2.download_in(&opts.install_dir).join(TOME))
            .expect("d2 tome")
            .len(),
        250
    );
    assert_eq!(
        fs::metadata(d2lod.download_in(&opts.install_dir).join(TOME))
            .expect("d2lod tome")
            .len(),
        250
    );
}

#[test]
fn unpacks_base_and_expansion_with_encrypted_keys() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let d2 = classic::find("d2").expect("d2");
    let d2lod = classic::find("d2lod").expect("d2lod");
    let key_d2 = classic::cd_key("2468BCDFGHJKMNPRTVWXZ24678").expect("key d2");
    let key_lod = classic::cd_key("8642BCDFGHJKMNPRTVWXZ24678").expect("key lod");

    let make_inner = |name: &str, files: &[(&str, &[u8])]| {
        let path = root.join(name);
        mpq::create_test_archive(&path, files).expect("inner mpq");
        let content = fs::read(&path).expect("read inner");
        fs::remove_file(&path).expect("rm inner");
        content
    };
    let data = make_inner("tmp_data.mpq", &[("x", b"data")]);
    let char_mpq = make_inner("tmp_char.mpq", &[("y", b"char")]);

    let download = d2.download_in(root);
    fs::create_dir_all(&download).expect("mkdir download");
    mpq::create_test_archive(
        &download.join(TOME),
        &[
            ("Common\\d2data.mpq", &data),
            ("Common\\d2char.mpq", &char_mpq),
            ("PC\\Diablo II.exe", b"base program"),
            ("PC-100\\Game.exe", b"base part"),
            ("MAC\\Diablo II.app\\x", b"ignored"),
        ],
    )
    .expect("base tome");

    assert!(set_up(d2, root, &key_d2, "").is_err());
    assert_eq!(d2.version_in(root), None);

    set_up(d2, root, &key_d2, "Pat").expect("set_up d2");
    assert!(d2.version_in(root).is_some());
    assert!(!download.exists());
    assert_eq!(
        file_in_archive(&root.join("d2data.mpq"), "x").expect("x"),
        b"data"
    );
    assert_eq!(
        file_in_archive(&root.join("d2data.mpq"), "Game.exe").expect("Game.exe"),
        b"base part"
    );
    assert_eq!(
        file_in_archive(&root.join("d2data.mpq"), d2.key_file).expect("d2 key"),
        key::encrypted(key_d2.reveal()).expect("enc d2")
    );
    assert_eq!(
        file_in_archive(&root.join("d2data.mpq"), OWNER_FILE).expect("owner"),
        key::encrypted("Pat").expect("enc owner")
    );

    let exp_download = d2lod.download_in(root);
    fs::create_dir_all(&exp_download).expect("mkdir exp");
    mpq::create_test_archive(
        &exp_download.join(TOME),
        &[
            ("Common\\d2exp.mpq", b"expansion"),
            ("PC\\Diablo II.exe", b"lod program"),
            ("PC-100x\\Game.exe", b"lod part"),
        ],
    )
    .expect("lod tome");

    set_up(d2lod, root, &key_lod, "Pat").expect("set_up d2lod");
    assert!(d2lod.version_in(root).is_some());
    assert!(!exp_download.exists());
    assert_eq!(fs::read(root.join(PROGRAM)).expect("exe"), b"lod program");
    assert_eq!(
        file_in_archive(&root.join("d2char.mpq"), "y").expect("y"),
        b"char"
    );
    assert_eq!(
        file_in_archive(&root.join("d2char.mpq"), d2lod.key_file).expect("lod key"),
        key::encrypted(key_lod.reveal()).expect("enc lod")
    );
    assert_eq!(
        file_in_archive(&root.join("d2data.mpq"), d2.key_file).expect("d2 key preserved"),
        key::encrypted(key_d2.reveal()).expect("enc d2")
    );
}

#[test]
fn sanitizes_owner_names() {
    assert_eq!(sanitize_owner("Player#1234"), "Player#1234");
    assert_eq!(sanitize_owner("Zoë"), "Zo");
    assert_eq!(sanitize_owner("   "), "Player");
    assert_eq!(sanitize_owner("日本語"), "Player");
    assert_eq!(sanitize_owner(&"a".repeat(100)).len(), key::LONGEST);
}

#[tokio::test]
async fn cancels_classic_download_and_rejects_bad_locale() {
    let dir = tempfile::tempdir().expect("tempdir");
    let client = test_client();
    let d2 = classic::find("d2").expect("d2");

    let bad_locale = ClassicInstallOptions::new(d2, false, "jaJP", dir.path().join("bad"));
    let err = download_classic(&client, &bad_locale, None, |_| {})
        .await
        .expect_err("bad locale rejected");
    assert!(matches!(
        err,
        Error::Format {
            what: "classic locale",
            ..
        }
    ));

    let cancel = AtomicBool::new(true);
    let opts = ClassicInstallOptions::new(d2, false, "enUS", dir.path().join("cancelled"));
    let err = download_classic(&client, &opts, Some(&cancel), |_| {})
        .await
        .expect_err("cancelled");
    assert!(matches!(err, Error::Cancelled));
}

#[test]
fn set_up_handles_uppercase_container_name_on_case_sensitive_fs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let d2 = classic::find("d2").expect("d2");
    let key_d2 = classic::cd_key("2468BCDFGHJKMNPRTVWXZ24678").expect("key d2");

    let inner_path = root.join("tmp_upper.mpq");
    mpq::create_test_archive(&inner_path, &[("x", b"data")]).expect("inner");
    let data = fs::read(&inner_path).expect("read inner");
    fs::remove_file(&inner_path).expect("rm inner");

    let download = d2.download_in(root);
    fs::create_dir_all(&download).expect("mkdir");
    mpq::create_test_archive(
        &download.join(TOME),
        &[
            ("Common\\D2DATA.MPQ", &data),
            ("PC\\Diablo II.exe", b"exe"),
            ("PC-100\\Game.exe", b"game"),
        ],
    )
    .expect("tome");

    set_up(d2, root, &key_d2, "Pat").expect("set_up uppercase container");
    assert!(d2.version_in(root).is_some());
    let installed_mpq = classic::file_in(root, d2.container).expect("installed mpq");
    assert_eq!(
        file_in_archive(&installed_mpq, d2.key_file).expect("key injected"),
        key::encrypted(key_d2.reveal()).expect("enc")
    );
}

#[tokio::test]
async fn classic_piece_fetch_fails_fast_on_404_without_retrying() {
    let server = MockClassicServer::start(|base| {
        let tome = b"0123456789".repeat(12);
        let files: [(&[&str], &[u8]); 1] = [(&[TOME], &tome)];
        let piece_base = format!("{base}/pieces/missing");
        let mut routes = HashMap::new();
        routes.insert(
            format!("{LEGACY_STUB_PATH}?os=win&locale=enUS&product=D2DV"),
            synthetic_stub(&files, &piece_base),
        );
        routes
    })
    .await;

    let dir = tempfile::tempdir().expect("tempdir");
    let client = test_client();
    let d2 = classic::find("d2").expect("d2");
    let mut opts = ClassicInstallOptions::new(d2, false, "enUS", dir.path().join("Diablo II"));
    opts.legacy_base_url = Some(server.base_url.clone());
    opts.max_concurrency = 1;

    let err = download_classic(&client, &opts, None, |_| {})
        .await
        .expect_err("404 must fail");
    assert!(matches!(
        err,
        Error::Http {
            status: Some(404),
            ..
        }
    ));
    let piece_hits = server
        .asked
        .lock()
        .expect("asked")
        .iter()
        .filter(|p| p.starts_with("/pieces/"))
        .count();
    assert_eq!(piece_hits, 1, "404 must not retry 4 times");
}
