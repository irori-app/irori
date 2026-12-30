// SPDX-License-Identifier: GPL-3.0-or-later
//! Offline tests for Battle.net multi-locale install info and SDL optional pack persistence.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use irori_core::{
    EventBus, HostPlatform, InstallInfoQuery, InstallPlatform, InstallRequest, Outcome, Store as _,
    UpdateRequest,
};
use irori_settings_schema::{AppSettings, OpContext, SettingsFn};
use irori_tact::tags::EXTRA;
use irori_tact::{Key, blte, fixtures};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;
use crate::{BattleNetStore, Endpoints, Layout};

struct MockCdnServer {
    base_url: String,
    routes: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    handle: tokio::task::JoinHandle<()>,
}

impl Drop for MockCdnServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

impl MockCdnServer {
    async fn start(routes: HashMap<String, Vec<u8>>) -> Self {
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
                    let maybe = routes.lock().expect("routes").get(&path).cloned();
                    let (status, body) = match maybe {
                        Some(full) => {
                            if let Some(range) = range_hdr
                                && let Some(spec) = range.strip_prefix("bytes=")
                                && let Some((s, e)) = spec.split_once('-')
                                && let (Ok(start), Ok(end)) =
                                    (s.parse::<usize>(), e.parse::<usize>())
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
        Self {
            base_url: format!("http://{addr}"),
            routes,
            handle,
        }
    }

    fn replace_routes(&self, new_routes: HashMap<String, Vec<u8>>) {
        let mut guard = self.routes.lock().expect("routes");
        for (k, v) in new_routes {
            guard.insert(k, v);
        }
    }
}

fn sharded(prefix: &str, hash: &str) -> String {
    let p1 = hash.get(..2).unwrap_or("");
    let p2 = hash.get(2..4).unwrap_or("");
    format!("{prefix}/{p1}/{p2}/{hash}")
}

fn fenris_routes(version: &str, build_id: &str) -> HashMap<String, Vec<u8>> {
    let exe = format!("MZ-fenris-{version}").into_bytes();
    let hd = format!("HD-assets-{version}").into_bytes();
    let en_txt = format!("en-strings-{version}").into_bytes();
    let de_txt = format!("de-strings-{version}").into_bytes();
    let fr_txt = format!("fr-strings-{version}").into_bytes();
    let base_obj = format!("CASC-base-{version}").into_bytes();
    let hd_obj = format!("CASC-hd-{version}").into_bytes();

    let exe_ckey = Key::md5(&exe);
    let hd_ckey = Key::md5(&hd);
    let en_ckey = Key::md5(&en_txt);
    let de_ckey = Key::md5(&de_txt);
    let fr_ckey = Key::md5(&fr_txt);

    let exe_blte = fixtures::blte_encode(&exe);
    let exe_ekey = blte::encoding_key(&exe_blte).expect("exe ekey");
    let hd_blte = fixtures::blte_encode(&hd);
    let hd_ekey = blte::encoding_key(&hd_blte).expect("hd ekey");
    let en_blte = fixtures::blte_encode(&en_txt);
    let en_ekey = blte::encoding_key(&en_blte).expect("en ekey");
    let de_blte = fixtures::blte_encode(&de_txt);
    let de_ekey = blte::encoding_key(&de_blte).expect("de ekey");
    let fr_blte = fixtures::blte_encode(&fr_txt);
    let fr_ekey = blte::encoding_key(&fr_blte).expect("fr ekey");
    let base_obj_blte = fixtures::blte_encode(&base_obj);
    let base_obj_ekey = blte::encoding_key(&base_obj_blte).expect("base obj ekey");
    let hd_obj_blte = fixtures::blte_encode(&hd_obj);
    let hd_obj_ekey = blte::encoding_key(&hd_obj_blte).expect("hd obj ekey");

    let mut archive = vec![0xBBu8; 16];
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
            ("Windows", 1, &[0, 1, 2, 3, 4]),
            ("enUS", 4, &[0, 1, 2]),
            ("deDE", 4, &[0, 1, 3]),
            ("frFR", 4, &[0, 1, 4]),
            ("hd", EXTRA, &[1]),
        ],
        &[
            ("Diablo IV.exe", exe_ckey, exe.len() as u32),
            ("HighRes.dat", hd_ckey, hd.len() as u32),
            ("lang-enUS.txt", en_ckey, en_txt.len() as u32),
            ("lang-deDE.txt", de_ckey, de_txt.len() as u32),
            ("lang-frFR.txt", fr_ckey, fr_txt.len() as u32),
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
            ("frFR", 4, &[0, 1]),
            ("hd", EXTRA, &[1]),
        ],
    );
    let download_ckey = Key::md5(&download_raw);
    let download_blte = fixtures::blte_encode(&download_raw);
    let download_ekey = blte::encoding_key(&download_blte).expect("download ekey");

    let encoding_raw = fixtures::encoding_table(&[
        (exe_ckey, exe.len() as u64, vec![exe_ekey]),
        (hd_ckey, hd.len() as u64, vec![hd_ekey]),
        (en_ckey, en_txt.len() as u64, vec![en_ekey]),
        (de_ckey, de_txt.len() as u64, vec![de_ekey]),
        (fr_ckey, fr_txt.len() as u64, vec![fr_ekey]),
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
    let cdn_cfg = fixtures::cdn_config(&[("archives", &archive_key.to_hex())]);
    let cdn_key = Key::md5(&cdn_cfg);

    let product_cfg = serde_json::json!({
        "all": {
            "config": {
                "product": "fenris",
                "supported_locales": ["enUS", "deDE", "frFR", "deDE"],
                "data_dir": "Data",
                "opaque_complex_data": {
                    "tags_config_uri": {
                        "install_packages": [
                            {
                                "tags": ["hd"],
                                "default_checked": true,
                                "title_string": {
                                    "enUS": "High-Resolution Assets",
                                    "deDE": "Hochaufloesende Assets",
                                    "frFR": "Ressources haute resolution"
                                }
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
            build_id,
            version,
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
    routes.insert(sharded("/tpr/fenris/data", &en_ekey.to_hex()), en_blte);
    routes.insert(sharded("/tpr/fenris/data", &de_ekey.to_hex()), de_blte);
    routes.insert(sharded("/tpr/fenris/data", &fr_ekey.to_hex()), fr_blte);
    routes.insert(sharded("/tpr/fenris/data", &archive_key.to_hex()), archive);
    routes.insert(
        format!(
            "{}.index",
            sharded("/tpr/fenris/data", &archive_key.to_hex())
        ),
        archive_index.bytes().to_vec(),
    );
    routes
}

fn make_store(dir: &tempfile::TempDir, base_url: &str, ui_language: &str) -> Arc<BattleNetStore> {
    let app = Arc::new(AppSettings {
        battlenet: true,
        battlenet_region: "us".into(),
        ui_language: ui_language.into(),
        ..AppSettings::default()
    });
    let settings: SettingsFn = Arc::new(move || Arc::clone(&app));
    BattleNetStore::with_endpoints(
        EventBus::new(),
        settings,
        Layout::new(dir.path().join("config"), dir.path().join("cache")),
        Endpoints {
            ribbit_base: Some(format!("{base_url}/v2")),
            cdn_base: Some(base_url.to_owned()),
            skip_host_scan: true,
            host_override: Some(HostPlatform::Windows),
            ..Default::default()
        },
    )
}

#[test]
fn ordered_languages_places_resolved_first_and_deduplicates() {
    let supported = vec![
        "enUS".into(),
        "deDE".into(),
        "frFR".into(),
        "deDE".into(),
        "  ".into(),
    ];
    assert_eq!(
        ordered_languages("deDE", &supported),
        vec!["deDE", "enUS", "frFR"]
    );
    assert_eq!(ordered_languages("enUS", &[]), vec!["enUS"]);
}

#[test]
fn normalize_pack_tags_cleans_and_deduplicates() {
    let raw = vec![
        " ".into(),
        "hd?".into(),
        "hd".into(),
        "bad tag".into(),
        "movies".into(),
    ];
    assert_eq!(normalize_pack_tags(&raw), vec!["hd", "movies"]);
}

#[tokio::test]
async fn install_info_exposes_multi_locale_and_localized_sdl_packs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = MockCdnServer::start(fenris_routes("1.0.0", "100")).await;
    let store = make_store(&dir, &server.base_url, "en");

    let info = store
        .install_info(
            "fenris",
            InstallPlatform::Windows,
            &InstallInfoQuery {
                language: Some("deDE".into()),
                ..Default::default()
            },
        )
        .await
        .expect("install_info");

    assert_eq!(info.languages, vec!["deDE", "enUS", "frFR"]);
    assert_eq!(info.sdl.len(), 1);
    let pack = info.sdl.first().expect("hd pack");
    assert_eq!(pack.id, "hd");
    assert_eq!(pack.name, "Hochaufloesende Assets");
    assert_eq!(pack.tags, vec!["hd"]);
    assert!(pack.default_selected);
    assert!(!pack.mandatory);
}

#[tokio::test]
async fn install_update_and_repair_preserve_selected_packs_and_locale() {
    let server = MockCdnServer::start(fenris_routes("1.0.0", "100")).await;

    // Store A: installs with HD pack selected and German locale.
    let dir_a = tempfile::tempdir().expect("dir_a");
    let store_a = make_store(&dir_a, &server.base_url, "en");
    let out_a = store_a
        .install(
            "fenris",
            &InstallRequest {
                path: dir_a.path().join("games"),
                platform: InstallPlatform::Windows,
                sdl: vec!["hd".into()],
                language: Some("deDE".into()),
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect("install with hd");
    assert_eq!(out_a, Outcome::Done);
    let rec_a = store_a.record("fenris").expect("record a");
    assert_eq!(rec_a.locale, "deDE");
    assert_eq!(rec_a.selected_packs, vec!["hd"]);
    assert!(rec_a.custom_packs);
    let path_a = PathBuf::from(&rec_a.install_path);
    assert_eq!(
        std::fs::read(path_a.join("HighRes.dat")).expect("hd v1"),
        b"HD-assets-1.0.0"
    );
    assert!(path_a.join("lang-deDE.txt").is_file());
    assert!(!path_a.join("lang-frFR.txt").exists());

    // Store B: installs with HD pack deselected (empty sdl) and French locale.
    let dir_b = tempfile::tempdir().expect("dir_b");
    let store_b = make_store(&dir_b, &server.base_url, "en");
    let out_b = store_b
        .install(
            "fenris",
            &InstallRequest {
                path: dir_b.path().join("games"),
                platform: InstallPlatform::Windows,
                sdl: Vec::new(),
                language: Some("frFR".into()),
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect("install without hd");
    assert_eq!(out_b, Outcome::Done);
    let rec_b = store_b.record("fenris").expect("record b");
    assert_eq!(rec_b.locale, "frFR");
    assert!(rec_b.selected_packs.is_empty());
    assert!(rec_b.custom_packs);
    let path_b = PathBuf::from(&rec_b.install_path);
    assert!(path_b.join("Diablo IV.exe").is_file());
    assert!(!path_b.join("HighRes.dat").exists());
    assert!(path_b.join("lang-frFR.txt").is_file());

    // Publish v2 and update both stores with default UpdateRequest.
    server.replace_routes(fenris_routes("2.0.0", "200"));

    let upd_a = store_a
        .update("fenris", &UpdateRequest::default(), OpContext::detached())
        .await
        .expect("update a");
    assert_eq!(upd_a, Outcome::Done);
    let rec_a2 = store_a.record("fenris").expect("record a2");
    assert_eq!(rec_a2.locale, "deDE");
    assert_eq!(rec_a2.selected_packs, vec!["hd"]);
    assert!(rec_a2.custom_packs);
    assert_eq!(
        std::fs::read(path_a.join("HighRes.dat")).expect("hd v2"),
        b"HD-assets-2.0.0"
    );
    assert_eq!(
        std::fs::read(path_a.join("lang-deDE.txt")).expect("de v2"),
        b"de-strings-2.0.0"
    );

    let upd_b = store_b
        .update("fenris", &UpdateRequest::default(), OpContext::detached())
        .await
        .expect("update b");
    assert_eq!(upd_b, Outcome::Done);
    let rec_b2 = store_b.record("fenris").expect("record b2");
    assert_eq!(rec_b2.locale, "frFR");
    assert!(rec_b2.selected_packs.is_empty());
    assert!(rec_b2.custom_packs);
    assert_eq!(
        std::fs::read(path_b.join("Diablo IV.exe")).expect("exe v2"),
        b"MZ-fenris-2.0.0"
    );
    assert!(!path_b.join("HighRes.dat").exists());
    assert_eq!(
        std::fs::read(path_b.join("lang-frFR.txt")).expect("fr v2"),
        b"fr-strings-2.0.0"
    );

    // Corrupt files and repair both stores: packs and locales remain preserved.
    std::fs::write(path_a.join("HighRes.dat"), b"CORRUPT").expect("corrupt a");
    assert_eq!(
        store_a
            .repair("fenris", OpContext::detached())
            .await
            .expect("repair a"),
        Outcome::Done
    );
    assert_eq!(
        std::fs::read(path_a.join("HighRes.dat")).expect("repaired a"),
        b"HD-assets-2.0.0"
    );

    std::fs::write(path_b.join("Diablo IV.exe"), b"CORRUPT").expect("corrupt b");
    assert_eq!(
        store_b
            .repair("fenris", OpContext::detached())
            .await
            .expect("repair b"),
        Outcome::Done
    );
    assert_eq!(
        std::fs::read(path_b.join("Diablo IV.exe")).expect("repaired b"),
        b"MZ-fenris-2.0.0"
    );
    assert!(!path_b.join("HighRes.dat").exists());

    // Update Store B with an explicit language override: switches to enUS, keeps HD opted out.
    let lang_upd = store_b
        .update(
            "fenris",
            &UpdateRequest {
                language: Some("enUS".into()),
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await
        .expect("language override update");
    assert_eq!(lang_upd, Outcome::Done);
    let rec_b3 = store_b.record("fenris").expect("record b3");
    assert_eq!(rec_b3.locale, "enUS");
    assert!(rec_b3.selected_packs.is_empty());
    assert!(rec_b3.custom_packs);
    assert_eq!(
        std::fs::read(path_b.join("lang-enUS.txt")).expect("en v2"),
        b"en-strings-2.0.0"
    );
    assert!(!path_b.join("HighRes.dat").exists());

    // Legacy/adopted record (custom_packs=false, selected_packs=[]) falls back to default packs.
    let dir_legacy = tempfile::tempdir().expect("dir_legacy");
    let legacy_install_dir = dir_legacy.path().join("legacy-d4");
    std::fs::create_dir_all(&legacy_install_dir).expect("mkdir legacy");
    let store_legacy = make_store(&dir_legacy, &server.base_url, "en");
    store_legacy
        .update_installed(|m| {
            m.insert(
                "fenris".into(),
                InstalledRecord {
                    product_code: "fenris".into(),
                    uid: "fenris".into(),
                    title: "Diablo IV".into(),
                    install_path: legacy_install_dir.to_string_lossy().into_owned(),
                    platform: InstallPlatform::Windows,
                    version: "1.0.0".into(),
                    region: "us".into(),
                    locale: "deDE".into(),
                    executable: "Diablo IV.exe".into(),
                    selected_packs: Vec::new(),
                    custom_packs: false,
                    ..Default::default()
                },
            );
        })
        .await
        .expect("seed legacy");
    assert_eq!(
        store_legacy
            .update("fenris", &UpdateRequest::default(), OpContext::detached())
            .await
            .expect("update legacy"),
        Outcome::Done
    );
    let rec_legacy = store_legacy.record("fenris").expect("legacy record");
    assert_eq!(rec_legacy.locale, "deDE");
    assert!(!rec_legacy.custom_packs);
    assert!(rec_legacy.selected_packs.is_empty());
    assert!(legacy_install_dir.join("HighRes.dat").is_file());
}
