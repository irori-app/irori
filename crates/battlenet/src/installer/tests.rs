// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline tests for installer pack selection (`selected_pack_tags`) and multi-locale estimates.

use std::collections::HashMap;
use std::sync::Mutex;

use irori_tact::store::Store;
use irori_tact::tags::EXTRA;
use irori_tact::{blte, fixtures};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

struct TestServer {
    base_url: String,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn start_server(routes: HashMap<String, Vec<u8>>) -> TestServer {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("local_addr");
    let routes = Arc::new(Mutex::new(routes));
    let routes_bg = Arc::clone(&routes);
    let handle = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let routes = Arc::clone(&routes_bg);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                if n == 0 {
                    return;
                }
                let req = String::from_utf8_lossy(buf.get(..n).unwrap_or_default());
                let mut lines = req.lines();
                let first = lines.next().unwrap_or_default();
                let path = first.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let mut range_hdr = None;
                for line in lines {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("range")
                    {
                        range_hdr = Some(v.trim().to_owned());
                    }
                }

                let maybe_body = routes.lock().expect("routes").get(&path).cloned();
                let (status, body) = match maybe_body {
                    Some(full) => {
                        if let Some(range) = range_hdr
                            && let Some(spec) = range.strip_prefix("bytes=")
                            && let Some((s, e)) = spec.split_once('-')
                            && let (Ok(start), Ok(end)) = (s.parse::<usize>(), e.parse::<usize>())
                            && start <= end
                            && let Some(slice) = full.get(start..=end)
                        {
                            (206u16, slice.to_vec())
                        } else {
                            (200u16, full)
                        }
                    }
                    None => (404u16, b"not found".to_vec()),
                };
                let reason = match status {
                    200 => "OK",
                    206 => "Partial Content",
                    _ => "Not Found",
                };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });
    TestServer {
        base_url: format!("http://{addr}"),
        handle,
    }
}

fn sharded(prefix: &str, hash: &str) -> String {
    let p1 = hash.get(..2).unwrap_or("");
    let p2 = hash.get(2..4).unwrap_or("");
    format!("{prefix}/{p1}/{p2}/{hash}")
}

fn build_fenris_routes() -> (HashMap<String, Vec<u8>>, Key, Key) {
    let exe_bytes = b"MZ-fenris-base".to_vec();
    let hd_file_bytes = b"HD-TEXTURE-PACK-DATA-PAYLOAD".to_vec();
    let base_obj_bytes = b"CASC-base-object".to_vec();
    let hd_obj_bytes = b"CASC-high-res-object-payload".to_vec();

    let exe_ckey = Key::md5(&exe_bytes);
    let hd_ckey = Key::md5(&hd_file_bytes);
    let exe_blte = fixtures::blte_encode(&exe_bytes);
    let exe_ekey = blte::encoding_key(&exe_blte).expect("exe ekey");
    let hd_blte = fixtures::blte_encode(&hd_file_bytes);
    let hd_ekey = blte::encoding_key(&hd_blte).expect("hd ekey");
    let base_obj_blte = fixtures::blte_encode(&base_obj_bytes);
    let base_obj_ekey = blte::encoding_key(&base_obj_blte).expect("base obj ekey");
    let hd_obj_blte = fixtures::blte_encode(&hd_obj_bytes);
    let hd_obj_ekey = blte::encoding_key(&hd_obj_blte).expect("hd obj ekey");

    let mut archive = vec![0xAAu8; 16];
    let base_off = archive.len() as u32;
    archive.extend_from_slice(&base_obj_blte);
    let hd_off = archive.len() as u32;
    archive.extend_from_slice(&hd_obj_blte);
    let archive_index = fixtures::archive_index(&[
        (base_obj_ekey, base_obj_blte.len() as u32, base_off),
        (hd_obj_ekey, hd_obj_blte.len() as u32, hd_off),
    ]);
    let archive_key = archive_index.name();

    let install_raw = fixtures::install_manifest(
        &[
            ("Windows", 1, &[0, 1]),
            ("enUS", 4, &[0, 1]),
            ("deDE", 4, &[0, 1]),
            ("hd", EXTRA, &[1]),
        ],
        &[
            ("Diablo IV.exe", exe_ckey, exe_bytes.len() as u32),
            ("HighRes.dat", hd_ckey, hd_file_bytes.len() as u32),
        ],
    );
    let install_ckey = Key::md5(&install_raw);
    let install_blte = fixtures::blte_encode(&install_raw);
    let install_ekey = blte::encoding_key(&install_blte).expect("install ekey");

    let download_raw = fixtures::download_manifest(
        3,
        &[
            (base_obj_ekey, base_obj_blte.len() as u64, 0),
            (hd_obj_ekey, hd_obj_blte.len() as u64, 1),
        ],
        &[
            ("Windows", 1, &[0, 1]),
            ("enUS", 4, &[0, 1]),
            ("deDE", 4, &[0, 1]),
            ("hd", EXTRA, &[1]),
        ],
    );
    let download_ckey = Key::md5(&download_raw);
    let download_blte = fixtures::blte_encode(&download_raw);
    let download_ekey = blte::encoding_key(&download_blte).expect("download ekey");

    let encoding_raw = fixtures::encoding_table(&[
        (exe_ckey, exe_bytes.len() as u64, vec![exe_ekey]),
        (hd_ckey, hd_file_bytes.len() as u64, vec![hd_ekey]),
        (install_ckey, install_raw.len() as u64, vec![install_ekey]),
        (
            download_ckey,
            download_raw.len() as u64,
            vec![download_ekey],
        ),
    ]);
    let encoding_ckey = Key::md5(&encoding_raw);
    let encoding_blte = fixtures::blte_encode(&encoding_raw);
    let encoding_ekey = blte::encoding_key(&encoding_blte).expect("encoding ekey");

    let build_cfg = fixtures::build_config(&[
        ("root", &Key::md5(b"root").to_hex()),
        (
            "encoding",
            &format!("{} {}", encoding_ckey.to_hex(), encoding_ekey.to_hex()),
        ),
        (
            "encoding-size",
            &format!("{} {}", encoding_raw.len(), encoding_blte.len()),
        ),
        (
            "install",
            &format!("{} {}", install_ckey.to_hex(), install_ekey.to_hex()),
        ),
        (
            "install-size",
            &format!("{} {}", install_raw.len(), install_blte.len()),
        ),
        (
            "download",
            &format!("{} {}", download_ckey.to_hex(), download_ekey.to_hex()),
        ),
        (
            "download-size",
            &format!("{} {}", download_raw.len(), download_blte.len()),
        ),
    ]);
    let build_key = Key::md5(&build_cfg);
    let grouped_index =
        irori_tact::index::ArchiveIndex::group(std::slice::from_ref(&archive_index))
            .expect("archive group");
    let group_key = grouped_index.name();
    let cdn_cfg = fixtures::cdn_config(&[
        ("archives", &archive_key.to_hex()),
        ("archive-group", &group_key.to_hex()),
    ]);
    let cdn_key = Key::md5(&cdn_cfg);

    let product_cfg = serde_json::json!({
        "all": {
            "config": {
                "product": "fenris",
                "supported_locales": ["enUS", "deDE", "frFR"],
                "data_dir": "Data",
                "opaque_complex_data": {
                    "tags_config_uri": {
                        "install_packages": [
                            {
                                "tags": ["hd"],
                                "default_checked": true,
                                "title_string": {
                                    "enUS": "High-Resolution Assets",
                                    "deDE": "Hochaufloesende Assets"
                                }
                            },
                            {
                                "tags": [],
                                "default_checked": false,
                                "title_string": { "enUS": "Ignored Empty Pack" }
                            }
                        ]
                    }
                }
            }
        },
        "platform": {
            "win": {
                "config": {
                    "tags": ["Windows"],
                    "binaries": { "game": { "relative_path": "Diablo IV.exe" } }
                }
            }
        }
    })
    .to_string()
    .into_bytes();
    let product_cfg_key = Key::md5(&product_cfg);

    let versions = fixtures::bpsv_table(
        &[
            ("Region", "STRING:0"),
            ("BuildConfig", "HEX:16"),
            ("CDNConfig", "HEX:16"),
            ("KeyRing", "HEX:16"),
            ("BuildId", "DEC:4"),
            ("VersionsName", "STRING:0"),
            ("ProductConfig", "HEX:16"),
        ],
        &[&[
            "us",
            &build_key.to_hex(),
            &cdn_key.to_hex(),
            "",
            "100",
            "2.0.1.50000",
            &product_cfg_key.to_hex(),
        ]],
        Some(1),
    );
    let cdns = fixtures::bpsv_table(
        &[
            ("Name", "STRING:0"),
            ("Path", "STRING:0"),
            ("Hosts", "STRING:0"),
            ("Servers", "STRING:0"),
            ("ConfigPath", "STRING:0"),
        ],
        &[&["us", "tpr/fenris", "127.0.0.1", "", "tpr/configs/data"]],
        Some(2),
    );

    let mut routes = HashMap::new();
    routes.insert("/v2/products/fenris/versions".into(), versions.into_bytes());
    routes.insert("/v2/products/fenris/cdns".into(), cdns.into_bytes());
    routes.insert(
        sharded("/tpr/configs/data", &product_cfg_key.to_hex()),
        product_cfg,
    );
    routes.insert(
        sharded("/tpr/fenris/config", &build_key.to_hex()),
        build_cfg,
    );
    routes.insert(sharded("/tpr/fenris/config", &cdn_key.to_hex()), cdn_cfg);
    routes.insert(
        sharded("/tpr/fenris/data", &encoding_ekey.to_hex()),
        encoding_blte,
    );
    routes.insert(
        sharded("/tpr/fenris/data", &install_ekey.to_hex()),
        install_blte,
    );
    routes.insert(
        sharded("/tpr/fenris/data", &download_ekey.to_hex()),
        download_blte,
    );
    routes.insert(sharded("/tpr/fenris/data", &exe_ekey.to_hex()), exe_blte);
    routes.insert(sharded("/tpr/fenris/data", &hd_ekey.to_hex()), hd_blte);
    routes.insert(sharded("/tpr/fenris/data", &archive_key.to_hex()), archive);
    routes.insert(
        format!(
            "{}.index",
            sharded("/tpr/fenris/data", &archive_key.to_hex())
        ),
        archive_index.bytes().to_vec(),
    );
    (routes, base_obj_ekey, hd_obj_ekey)
}

#[tokio::test]
async fn estimate_and_install_honor_selected_pack_tags_and_locales() {
    let (routes, base_obj_ekey, hd_obj_ekey) = build_fenris_routes();
    let server = start_server(routes).await;
    let client = reqwest::Client::builder().build().expect("http client");

    // 1. estimate_size exposes supported_locales and localized PackInfo (skipping empty-tag packs).
    let mut est_opts = InstallOptions::new(
        "fenris",
        Region::Us,
        TargetPlatform::Windows,
        "deDE",
        PathBuf::new(),
    );
    est_opts.ribbit_base_url = Some(format!("{}/v2", server.base_url));
    est_opts.cdn_base_override = Some(server.base_url.clone());

    let est_default = estimate_size(&client, &est_opts).await.expect("estimate");
    assert_eq!(est_default.locale, "deDE");
    assert_eq!(est_default.supported_locales, ["enUS", "deDE", "frFR"]);
    assert_eq!(
        est_default.packs,
        vec![PackInfo {
            id: "hd".into(),
            title: "Hochaufloesende Assets".into(),
            tags: vec!["hd".into()],
            default_selected: true,
            mandatory: false,
        }]
    );
    assert_eq!(est_default.file_count, 2);
    // 3 build tables (encoding, install, download) + 2 download manifest entries.
    assert_eq!(est_default.object_count, 5);

    // 2. Installing with selected_pack_tags = Some(vec![]) excludes HighRes.dat and hd CASC object.
    let dir_no_hd = tempfile::tempdir().expect("tempdir no hd");
    let mut opts_no_hd = est_opts.clone();
    opts_no_hd.install_dir = dir_no_hd.path().to_path_buf();
    opts_no_hd.selected_pack_tags = Some(Vec::new());
    let cancel = AtomicBool::new(false);
    let res_no_hd = install_or_update(&client, &opts_no_hd, &cancel, |_| {})
        .await
        .expect("install without hd");
    assert!(!res_no_hd.tags.contains("hd?"));
    assert!(dir_no_hd.path().join("Diablo IV.exe").is_file());
    assert!(!dir_no_hd.path().join("HighRes.dat").exists());
    let store_no_hd = Store::open(&dir_no_hd.path().join("Data/data")).expect("open casc");
    assert!(store_no_hd.contains(&base_obj_ekey));
    assert!(!store_no_hd.contains(&hd_obj_ekey));
    // Build tables + archive-group index are persisted for game CASC bootability.
    let indices_entries: Vec<_> = std::fs::read_dir(dir_no_hd.path().join("Data/indices"))
        .expect("indices dir")
        .flatten()
        .collect();
    assert_eq!(indices_entries.len(), 2, "archive + archive-group index");

    // 3. Installing with selected_pack_tags = Some(vec!["hd"]) includes HighRes.dat and hd CASC object.
    let dir_with_hd = tempfile::tempdir().expect("tempdir with hd");
    let mut opts_with_hd = est_opts.clone();
    opts_with_hd.install_dir = dir_with_hd.path().to_path_buf();
    opts_with_hd.selected_pack_tags = Some(vec!["hd".into()]);
    let res_with_hd = install_or_update(&client, &opts_with_hd, &cancel, |_| {})
        .await
        .expect("install with hd");
    assert!(res_with_hd.tags.contains("hd?"));
    assert!(dir_with_hd.path().join("Diablo IV.exe").is_file());
    assert!(dir_with_hd.path().join("HighRes.dat").is_file());
    let store_with_hd = Store::open(&dir_with_hd.path().join("Data/data")).expect("open casc");
    assert!(store_with_hd.contains(&base_obj_ekey));
    assert!(store_with_hd.contains(&hd_obj_ekey));
}

#[tokio::test]
async fn verify_detects_corrupt_casc_data_and_repair_recovers_damaged_idx_and_build_info() {
    let (routes, base_obj_ekey, _) = build_fenris_routes();
    let server = start_server(routes).await;
    let client = reqwest::Client::builder().build().expect("http client");

    let dir = tempfile::tempdir().expect("tempdir");
    let mut opts = InstallOptions::new(
        "fenris",
        Region::Us,
        TargetPlatform::Windows,
        "enUS",
        dir.path(),
    );
    opts.ribbit_base_url = Some(format!("{}/v2", server.base_url));
    opts.cdn_base_override = Some(server.base_url.clone());
    opts.selected_pack_tags = Some(Vec::new());
    let cancel = AtomicBool::new(false);

    install_or_update(&client, &opts, &cancel, |_| {})
        .await
        .expect("initial install");

    // Preserve an official Battle.net `.product.db` (extra field 7) across updates.
    let db_path = dir.path().join(crate::detect::LOCAL_PRODUCT_DB_FILE);
    let mut official_db = std::fs::read(&db_path).expect("read product.db");
    official_db.extend_from_slice(&[7 << 3, 1]);
    std::fs::write(&db_path, &official_db).expect("write official product.db");

    // Corrupt a byte inside `Data/data/data.000` (CASC archive payload) without touching `.idx`.
    let data0 = dir.path().join("Data/data/data.000");
    let mut data_bytes = std::fs::read(&data0).expect("read data.000");
    let last = data_bytes.len() - 1;
    data_bytes[last] ^= 0xFF;
    std::fs::write(&data0, &data_bytes).expect("corrupt data.000");

    // Corrupt `.build.info` too so finalize recovery is exercised.
    std::fs::write(dir.path().join(".build.info"), "corrupted-no-header").expect("corrupt info");

    // `verify_install` must detect the CASC corruption without modifying disk.
    let report = verify_install(&client, &opts, &cancel, |_| {})
        .await
        .expect("verify corrupt casc");
    assert!(!report.is_ok());
    assert!(report.missing_objects >= 1);

    // Following `install_or_update` drops the damaged object, re-fetches it, rebuilds `.build.info`,
    // and leaves the official `.product.db` untouched.
    let repaired = install_or_update(&client, &opts, &cancel, |_| {})
        .await
        .expect("repair casc");
    assert!(repaired.objects_written >= 1);
    assert_eq!(std::fs::read(&db_path).expect("read db"), official_db);
    assert!(
        verify_install(&client, &opts, &cancel, |_| {})
            .await
            .expect("verify post-repair")
            .is_ok()
    );

    // Corrupt a CASC `.idx` file and confirm `install_or_update` recovers cleanly.
    let idx_path = std::fs::read_dir(dir.path().join("Data/data"))
        .expect("read data dir")
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("idx"))
        .expect("idx file");
    let mut idx_bytes = std::fs::read(&idx_path).expect("read idx");
    idx_bytes[10] ^= 0xFF;
    std::fs::write(&idx_path, &idx_bytes).expect("corrupt idx");

    let damaged_report = verify_install(&client, &opts, &cancel, |_| {})
        .await
        .expect("verify damaged idx");
    assert!(!damaged_report.is_ok());

    install_or_update(&client, &opts, &cancel, |_| {})
        .await
        .expect("recover damaged idx");
    let store = Store::open(&dir.path().join("Data/data")).expect("reopen");
    assert!(store.contains(&base_obj_ekey));
}

#[tokio::test]
async fn cdn_retries_429_and_fails_over_corrupt_or_non206_mirror() {
    let payload = b"healthy-blte-object-payload".to_vec();
    let good_blte = fixtures::blte_encode(&payload);
    let ekey = blte::encoding_key(&good_blte).expect("ekey");
    let mut bad_blte = good_blte.clone();
    let last = bad_blte.len() - 1;
    bad_blte[last] ^= 0xFF;

    let archive_off = 16u64;
    let mut archive = vec![0xCCu8; archive_off as usize];
    archive.extend_from_slice(&good_blte);
    let archive_key = Key::md5(&archive);

    // Mirror 1: returns 200 OK instead of 206 for archive range, and corrupt BLTE for loose object.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind1");
    let addr1 = listener1.local_addr().expect("addr1");
    let bad_for_m1 = bad_blte.clone();
    let archive_for_m1 = archive.clone();
    let h1 = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener1.accept().await else {
                break;
            };
            let bad = bad_for_m1.clone();
            let arch = archive_for_m1.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let is_range = req.to_ascii_lowercase().contains("range:");
                let body = if is_range { &arch } else { &bad };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(body).await;
            });
        }
    });

    // Mirror 2: returns HTTP 429 with `Retry-After: 0` on first request, then valid 206 / 200.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind2");
    let addr2 = listener2.local_addr().expect("addr2");
    let hits2 = Arc::new(AtomicUsize::new(0));
    let hits2_bg = Arc::clone(&hits2);
    let good_for_m2 = good_blte.clone();
    let archive_for_m2 = archive.clone();
    let h2 = tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener2.accept().await else {
                break;
            };
            let hits = Arc::clone(&hits2_bg);
            let good = good_for_m2.clone();
            let arch = archive_for_m2.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let Ok(n) = stream.read(&mut buf).await else {
                    return;
                };
                let req = String::from_utf8_lossy(&buf[..n]);
                let attempt = hits.fetch_add(1, Ordering::Relaxed);
                if attempt == 0 {
                    let head = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = stream.write_all(head.as_bytes()).await;
                    return;
                }
                let range_hdr = req.lines().find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("range")
                        .then(|| v.trim().to_owned())
                });
                let (status, body) = if let Some(range) = range_hdr
                    && let Some(spec) = range.strip_prefix("bytes=")
                    && let Some((s, e)) = spec.split_once('-')
                    && let (Ok(start), Ok(end)) = (s.parse::<usize>(), e.parse::<usize>())
                {
                    ("206 Partial Content", arch[start..=end].to_vec())
                } else {
                    ("200 OK", good)
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });

    let record = CdnRecord {
        name: "us".into(),
        path: "tpr/demo".into(),
        hosts: Vec::new(),
        servers: vec![format!("http://{addr1}"), format!("http://{addr2}")],
        config_path: "tpr/configs/data".into(),
    };
    let client = reqwest::Client::builder().no_proxy().build().expect("http");
    let cdn = CdnClient::new(client, &record, None).expect("cdn client");

    // 1. Archive range: mirror 1 returns 200 (rejected), mirror 2 returns 429 then 206.
    let place = cdn::ObjectPlace {
        archive: Some(0),
        offset: archive_off,
        size: good_blte.len() as u64,
    };
    let fetched_range = cdn
        .fetch_blte_object(&ekey, Some(place), &[archive_key], None)
        .await
        .expect("archive failover + 429 retry");
    assert_eq!(fetched_range, good_blte);
    assert!(hits2.load(Ordering::Relaxed) >= 2);

    // 2. Loose object: mirror 1 returns corrupt BLTE, mirror 2 returns valid BLTE.
    let fetched_loose = cdn
        .fetch_blte_object(&ekey, None, &[], None)
        .await
        .expect("loose corrupt failover");
    assert_eq!(fetched_loose, good_blte);

    // 3. Chunked streaming into CASC store works end-to-end.
    let dir = tempfile::tempdir().expect("stream tempdir");
    let store = Arc::new(Store::open(&dir.path().join("data")).expect("open store"));
    let streamed = stream::stream_casc_object(&cdn, &store, &ekey, place, &[archive_key], None)
        .await
        .expect("stream casc");
    assert_eq!(streamed, Some(good_blte.len() as u64));
    assert_eq!(store.read(&ekey).expect("read streamed"), good_blte);

    h1.abort();
    h2.abort();
}

#[tokio::test]
async fn interrupted_casc_download_flushes_progress_for_resume() {
    let (mut routes, base_obj_ekey, hd_obj_ekey) = build_fenris_routes();
    let archive_route = routes
        .keys()
        .find(|k| k.ends_with(".index"))
        .cloned()
        .expect("index route");
    let archive_data_route = archive_route.trim_end_matches(".index").to_owned();
    let archive_bytes = routes.get(&archive_data_route).cloned().expect("archive");
    let index_bytes = routes.get(&archive_route).cloned().expect("index");
    let idx_key = Key::from_hex(archive_data_route.rsplit('/').next().expect("hex")).expect("key");
    let parsed_idx =
        irori_tact::index::ArchiveIndex::parse(index_bytes, &idx_key).expect("parse idx");
    // Corrupt only `hd_obj_ekey`'s bytes in the archive so `base_obj_ekey` succeeds
    // and `hd_obj_ekey` fails integrity midway through `download_missing_objects`.
    let hd_entry = parsed_idx.find(&hd_obj_ekey).expect("hd entry");
    let mut damaged_archive = archive_bytes;
    damaged_archive[hd_entry.offset as usize + hd_entry.size as usize - 1] ^= 0xFF;
    routes.insert(archive_data_route, damaged_archive);

    let server = start_server(routes).await;
    let client = reqwest::Client::builder().no_proxy().build().expect("http");
    let dir = tempfile::tempdir().expect("tempdir");
    let mut opts = InstallOptions::new(
        "fenris",
        Region::Us,
        TargetPlatform::Windows,
        "enUS",
        dir.path(),
    );
    opts.ribbit_base_url = Some(format!("{}/v2", server.base_url));
    opts.cdn_base_override = Some(server.base_url.clone());
    opts.max_concurrency = 1;
    let cancel = AtomicBool::new(false);

    // Download fails when reaching the corrupted `hd_obj_ekey`, AFTER writing `base_obj_ekey`.
    assert!(
        install_or_update(&client, &opts, &cancel, |_| {})
            .await
            .is_err()
    );

    // `base_obj_ekey` must have been flushed to `.idx` on error so resume skips it!
    let reopened = Store::open(&dir.path().join("Data/data")).expect("reopen casc");
    assert!(reopened.contains(&base_obj_ekey));
}

#[test]
fn write_atomic_cleans_up_part_file_on_failure() {
    let dir = tempfile::tempdir().expect("tempdir");
    // Pre-create a directory at the target path so rename fails.
    let target = dir.path().join("blocked");
    std::fs::create_dir(&target).expect("mkdir");
    assert!(cdn::write_atomic(&target, b"payload").is_err());
    assert!(!cdn::temp_sibling(&target).exists());
}
