//! Tests for [`super`]: types, release catalog parsing, ETag/TTL caching,
//! mandatory SHA-256 verification, streaming `.7z` and `.zip` extraction with
//! `archive_guard`, surgical INI patching, and end-to-end journaled installs.

use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use irori_test_server::{Resp, TestServer};
use sha2::{Digest as _, Sha256};

use super::*;
use crate::Api;
use crate::pe::tests::build_pe;

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn x64_pe(imports: &[&str]) -> Vec<u8> {
    build_pe(0x8664, imports, &[])
}

fn x86_pe(imports: &[&str]) -> Vec<u8> {
    build_pe(0x014c, imports, &[])
}

fn no_progress() -> ProgressSink {
    Arc::new(|_| {})
}

fn no_steps() -> Arc<dyn Fn(Step) + Send + Sync> {
    Arc::new(|_| {})
}

/// Standard IEEE CRC-32 used by the 7-Zip header format.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn push_7z_u64(buf: &mut Vec<u8>, v: u64) {
    if v < 0x80 {
        buf.push(v as u8);
    } else {
        buf.push(0xFF);
        buf.extend_from_slice(&v.to_le_bytes());
    }
}

/// Build a valid uncompressed (Copy coder) `.7z` archive in pure Rust for tests.
/// Every entry must have non-empty data.
fn build_7z(files: &[(&str, &[u8])]) -> Vec<u8> {
    assert!(!files.is_empty());
    let mut packed = Vec::new();
    for (_, data) in files {
        assert!(
            !data.is_empty(),
            "build_7z test helper expects non-empty files"
        );
        packed.extend_from_slice(data);
    }
    let total_packed = packed.len() as u64;

    let mut header = Vec::new();
    header.push(0x01); // kHeader
    header.push(0x04); // kMainStreamsInfo

    // kPackInfo
    header.push(0x06);
    push_7z_u64(&mut header, 0); // pack_pos
    push_7z_u64(&mut header, 1); // num_pack_streams
    header.push(0x09); // kSize
    push_7z_u64(&mut header, total_packed);
    header.push(0x00); // kEnd

    // kUnpackInfo
    header.push(0x07);
    header.push(0x0B); // kFolder
    push_7z_u64(&mut header, 1); // num_folders
    header.push(0x00); // external = false
    push_7z_u64(&mut header, 1); // num_coders
    header.push(0x01); // coder flags: id size = 1, simple coder, no props
    header.push(0x00); // Copy codec id
    header.push(0x0C); // kCodersUnpackSize
    push_7z_u64(&mut header, total_packed);
    header.push(0x00); // kEnd

    // kSubStreamsInfo
    header.push(0x08);
    header.push(0x0D); // kNumUnpackStream
    push_7z_u64(&mut header, files.len() as u64);
    if files.len() > 1 {
        header.push(0x09); // kSize
        for (_, data) in &files[..files.len() - 1] {
            push_7z_u64(&mut header, data.len() as u64);
        }
    }
    header.push(0x0A); // kCRC
    header.push(0x01); // all_are_defined = true
    for (_, data) in files {
        header.extend_from_slice(&crc32(data).to_le_bytes());
    }
    header.push(0x00); // kEnd (SubStreamsInfo)
    header.push(0x00); // kEnd (MainStreamsInfo)

    // kFilesInfo
    header.push(0x05);
    push_7z_u64(&mut header, files.len() as u64);
    let mut names = Vec::new();
    names.push(0x00); // external = false
    for (name, _) in files {
        for unit in name.encode_utf16() {
            names.extend_from_slice(&unit.to_le_bytes());
        }
        names.extend_from_slice(&[0x00, 0x00]);
    }
    header.push(0x11); // kName
    push_7z_u64(&mut header, names.len() as u64);
    header.extend_from_slice(&names);
    header.push(0x00); // kEnd (FilesInfo)
    header.push(0x00); // kEnd (Header)

    let mut start_header = Vec::with_capacity(20);
    start_header.extend_from_slice(&total_packed.to_le_bytes());
    start_header.extend_from_slice(&(header.len() as u64).to_le_bytes());
    start_header.extend_from_slice(&crc32(&header).to_le_bytes());

    let mut out = Vec::with_capacity(32 + packed.len() + header.len());
    out.extend_from_slice(b"7z\xBC\xAF\x27\x1C");
    out.extend_from_slice(&[0x00, 0x04]); // version 0.4
    out.extend_from_slice(&crc32(&start_header).to_le_bytes());
    out.extend_from_slice(&start_header);
    out.extend_from_slice(&packed);
    out.extend_from_slice(&header);
    out
}

fn build_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn github_release_json(tag: &str, assets: Vec<serde_json::Value>) -> String {
    serde_json::json!({
        "tag_name": tag,
        "draft": false,
        "published_at": "2026-11-20T12:00:00Z",
        "assets": assets,
    })
    .to_string()
}

fn github_asset(name: &str, url: &str, digest: Option<&str>, size: u64) -> serde_json::Value {
    serde_json::json!({
        "name": name,
        "size": size,
        "digest": digest,
        "updated_at": "2026-11-21T08:30:00Z",
        "browser_download_url": url,
    })
}

#[test]
fn proxy_dll_names_overrides_and_serde_round_trip() {
    let expected = [
        (ProxyDll::Dxgi, "dxgi.dll", Some("dxgi")),
        (ProxyDll::Version, "version.dll", Some("version")),
        (ProxyDll::Dbghelp, "dbghelp.dll", Some("dbghelp")),
        (ProxyDll::D3d12, "d3d12.dll", Some("d3d12")),
        (ProxyDll::Wininet, "wininet.dll", Some("wininet")),
        (ProxyDll::Winhttp, "winhttp.dll", Some("winhttp")),
        (ProxyDll::Winmm, "winmm.dll", Some("winmm")),
        (ProxyDll::OptiScalerAsi, "OptiScaler.asi", None),
    ];
    assert_eq!(ProxyDll::ALL.len(), expected.len());
    for (variant, name, stem) in expected {
        assert_eq!(variant.file_name(), name);
        assert_eq!(variant.override_stem(), stem);
        assert_eq!(ProxyDll::from_file_name(name), Some(variant));
        assert_eq!(
            ProxyDll::from_file_name(&name.to_ascii_uppercase()),
            Some(variant)
        );
    }

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        gpu_driver: GpuDriverMode::Nvidia,
        proxy_dll: ProxyDll::OptiScalerAsi,
        enable_optipatcher: true,
        ..Default::default()
    };
    let json = serde_json::to_string(&cfg).unwrap();
    assert_eq!(
        serde_json::from_str::<OptiscalerConfig>(&json).unwrap(),
        cfg
    );
}

#[test]
fn compares_stable_and_nightly_release_versions() {
    assert!(is_newer_release(
        OptiscalerChannel::Stable,
        "v0.7.7",
        "v0.7.8"
    ));
    assert!(is_newer_release(
        OptiscalerChannel::Stable,
        "0.7.7-pre9",
        "0.7.7"
    ));
    assert!(!is_newer_release(
        OptiscalerChannel::Stable,
        "v0.7.7",
        "0.7.7"
    ));
    assert!(!is_newer_release(
        OptiscalerChannel::Stable,
        "v0.7.8",
        "v0.7.7"
    ));

    assert!(is_newer_release(
        OptiscalerChannel::Nightly,
        "nightly-2026-11-20",
        "nightly-2026-11-22"
    ));
    assert!(!is_newer_release(
        OptiscalerChannel::Nightly,
        "nightly-2026-11-22",
        "nightly-2026-11-22"
    ));
}

#[test]
fn parses_official_releases_and_requires_sha256_and_allowed_host() {
    let ep = OptiscalerEndpoints::official();
    let digest = format!("sha256:{}", "a".repeat(64));

    // Stable matches case-insensitive optiscaler_*.7z and skips other assets.
    let stable_body = github_release_json(
        "v0.7.7",
        vec![
            github_asset(
                "SourceCode.7z",
                "https://github.com/optiscaler/OptiScaler/releases/download/v0.7.7/SourceCode.7z",
                Some(&digest),
                100,
            ),
            github_asset(
                "OPTISCALER_0.7.7.7Z",
                "https://github.com/optiscaler/OptiScaler/releases/download/v0.7.7/OPTISCALER_0.7.7.7Z",
                Some(&digest),
                5000,
            ),
        ],
    );
    let stable = parse_channel_release(OptiscalerChannel::Stable, &stable_body, &ep).unwrap();
    assert_eq!(stable.version, "v0.7.7");
    assert_eq!(stable.asset_name, "OPTISCALER_0.7.7.7Z");
    assert_eq!(stable.sha256, "a".repeat(64));
    assert_eq!(stable.published_at, "2026-11-21");

    // Missing SHA-256 digest must be refused.
    let no_digest = github_release_json(
        "v0.7.7",
        vec![github_asset(
            "OptiScaler_0.7.7.7z",
            "https://github.com/optiscaler/OptiScaler/releases/download/v0.7.7/OptiScaler_0.7.7.7z",
            None,
            5000,
        )],
    );
    assert!(parse_channel_release(OptiscalerChannel::Stable, &no_digest, &ep).is_err());

    // Untrusted download host must be refused.
    let evil_host = github_release_json(
        "v0.7.7",
        vec![github_asset(
            "OptiScaler_0.7.7.7z",
            "https://evil.example.com/OptiScaler_0.7.7.7z",
            Some(&digest),
            5000,
        )],
    );
    assert!(parse_channel_release(OptiscalerChannel::Stable, &evil_host, &ep).is_err());

    // Nightly supports JSON array of releases (skipping drafts).
    let nightly_body = serde_json::json!([
        {
            "tag_name": "draft-1",
            "draft": true,
            "assets": [github_asset(
                "OptiScaler_draft.7z",
                "https://github.com/optiscaler/OptiScaler-nightly/releases/download/draft-1/OptiScaler_draft.7z",
                Some(&digest),
                100
            )]
        },
        {
            "tag_name": "nightly-20261122",
            "draft": false,
            "prerelease": true,
            "assets": [github_asset(
                "OptiScaler_0.7.8_pre.7z",
                "https://github.com/optiscaler/OptiScaler-nightly/releases/download/nightly-20261122/OptiScaler_0.7.8_pre.7z",
                Some(&digest),
                2048
            )]
        }
    ])
    .to_string();
    let nightly = parse_channel_release(OptiscalerChannel::Nightly, &nightly_body, &ep).unwrap();
    assert_eq!(nightly.version, "nightly-20261122");
    assert_eq!(nightly.asset_name, "OptiScaler_0.7.8_pre.7z");

    // FakeNVAPI accepts .zip or .7z.
    let fake_body = github_release_json(
        "v1.3.0",
        vec![github_asset(
            "fakenvapi-v1.3.0.zip",
            "https://github.com/optiscaler/fakenvapi/releases/download/v1.3.0/fakenvapi-v1.3.0.zip",
            Some(&digest),
            1024,
        )],
    );
    let fake = parse_fakenvapi_release(&fake_body, &ep).unwrap();
    assert_eq!(fake.asset_name, "fakenvapi-v1.3.0.zip");

    // OptiPatcher accepts standalone .asi.
    let patcher_body = github_release_json(
        "v0.2.0",
        vec![github_asset(
            "OptiPatcher.asi",
            "https://github.com/optiscaler/OptiPatcher/releases/download/v0.2.0/OptiPatcher.asi",
            Some(&digest),
            4096,
        )],
    );
    let patcher = parse_optipatcher_release(&patcher_body, &ep).unwrap();
    assert_eq!(patcher.asset_name, "OptiPatcher.asi");
}

#[test]
fn surgical_ini_patcher_preserves_comments_formatting_and_unknown_keys() {
    let original = concat!(
        "\u{feff}; Top header comment\r\n",
        "# Another comment\r\n",
        "[Upscalers]\r\n",
        "Dx12Upscaler = auto\r\n",
        "\r\n",
        "[Plugins]\r\n",
        "; Enable ASI plugin loading\r\n",
        "; LoadAsiPlugins=false\r\n",
        "  LoadAsiPlugins = auto ; keep this inline comment\r\n",
        "Path = plugins\r\n",
        "\r\n",
        "[FakeNVAPI]\r\n",
        "; Comment about fakenvapi\r\n",
        "UseFakenvapi=auto\r\n",
        "CustomSetting = 42\r\n",
    );

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: true,
        ..Default::default()
    };
    let patched = patch_optiscaler_ini(original, &cfg);
    assert!(patched.starts_with("\u{feff}; Top header comment\r\n"));
    assert!(patched.contains("; LoadAsiPlugins=false\r\n"));
    assert!(patched.contains("  LoadAsiPlugins = true ; keep this inline comment\r\n"));
    assert!(patched.contains("Path = plugins\r\n"));
    assert!(patched.contains("UseFakenvapi=true\r\n"));
    assert!(patched.contains("CustomSetting = 42\r\n"));
    assert!(patched.contains("Dx12Upscaler = auto\r\n"));

    // Fresh Nvidia config with OptiPatcher disabled flips UseFakenvapi without
    // clobbering an existing LoadAsiPlugins=true value.
    let cfg_nv = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::Nvidia,
        proxy_dll: ProxyDll::Winmm,
        enable_optipatcher: false,
        ..Default::default()
    };
    let patched_nv = patch_optiscaler_ini(&patched, &cfg_nv);
    assert!(patched_nv.contains("  LoadAsiPlugins = true ; keep this inline comment\r\n"));
    assert!(patched_nv.contains("UseFakenvapi=false\r\n"));

    // Explicit OptiPatcher disable (true -> false) flips LoadAsiPlugins to false
    // only when no third-party ASI plugins remain, and preserves it otherwise.
    let disabled_clean = patch_optiscaler_ini_with_options(
        &patched,
        &cfg_nv,
        PatchOptions {
            previous: Some(&cfg),
            default_shortcut_key: None,
            keep_asi_plugins: false,
        },
    );
    assert!(disabled_clean.contains("  LoadAsiPlugins = false ; keep this inline comment\r\n"));
    assert!(disabled_clean.contains("UseFakenvapi=false\r\n"));

    let disabled_with_asi = patch_optiscaler_ini_with_options(
        &patched,
        &cfg_nv,
        PatchOptions {
            previous: Some(&cfg),
            default_shortcut_key: None,
            keep_asi_plugins: true,
        },
    );
    assert!(disabled_with_asi.contains("  LoadAsiPlugins = true ; keep this inline comment\r\n"));
    assert!(disabled_with_asi.contains("UseFakenvapi=false\r\n"));
}

#[test]
fn surgical_ini_patcher_inserts_missing_keys_and_appends_missing_sections() {
    let input = "[Plugins]\nPath=plugins\n\n[Other]\nKey=1\n";
    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: true,
        ..Default::default()
    };
    let out = patch_optiscaler_ini(input, &cfg);
    assert_eq!(
        out,
        "[Plugins]\nPath=plugins\nLoadAsiPlugins=true\n\n[Other]\nKey=1\n\n[fakenvapi]\nUseFakenvapi=true\n"
    );

    // Patching fakenvapi.ini with no overrides returns the file unchanged.
    let fake_in = "; fakenvapi\n[fakenvapi]\nenable_logs=0\n";
    assert_eq!(patch_fakenvapi_ini(fake_in, &[]), fake_in);
    assert_eq!(
        patch_fakenvapi_ini(fake_in, &[("fakenvapi", "enable_logs", "1")]),
        "; fakenvapi\n[fakenvapi]\nenable_logs=1\n"
    );
}

#[test]
fn extract_7z_and_zip_guard_against_path_traversal() {
    let dir = tempfile::tempdir().unwrap();
    let cancel = CancellationToken::new();

    // Valid 7z extraction.
    let good_7z = dir.path().join("good.7z");
    std::fs::write(
        &good_7z,
        build_7z(&[
            ("OptiScaler.dll", b"hello-dll"),
            ("D3D12_Optiscaler/D3D12Core.dll", b"core-dll"),
        ]),
    )
    .unwrap();
    let out_good = dir.path().join("out_good");
    extract_7z(&good_7z, &out_good, &cancel).unwrap();
    assert_eq!(
        std::fs::read(out_good.join("OptiScaler.dll")).unwrap(),
        b"hello-dll"
    );
    assert_eq!(
        std::fs::read(out_good.join("D3D12_Optiscaler/D3D12Core.dll")).unwrap(),
        b"core-dll"
    );

    // Path traversal inside 7z must fail and never touch parent directory.
    let evil_7z = dir.path().join("evil.7z");
    std::fs::write(&evil_7z, build_7z(&[("../escape.txt", b"pwned")])).unwrap();
    let out_evil = dir.path().join("out_evil");
    assert!(extract_7z(&evil_7z, &out_evil, &cancel).is_err());
    assert!(!dir.path().join("escape.txt").exists());

    // Windows backslash traversal inside 7z must fail.
    let evil_win_7z = dir.path().join("evil_win.7z");
    std::fs::write(&evil_win_7z, build_7z(&[("..\\escape2.txt", b"pwned")])).unwrap();
    let out_evil_win = dir.path().join("out_evil_win");
    assert!(extract_7z(&evil_win_7z, &out_evil_win, &cancel).is_err());
    assert!(!dir.path().join("escape2.txt").exists());

    // Absolute path and Windows drive prefix inside 7z must fail.
    let abs_7z = dir.path().join("abs.7z");
    std::fs::write(&abs_7z, build_7z(&[("/etc/passwd", b"pwned")])).unwrap();
    assert!(extract_7z(&abs_7z, &dir.path().join("out_abs"), &cancel).is_err());

    let drive_7z = dir.path().join("drive.7z");
    std::fs::write(&drive_7z, build_7z(&[("C:\\evil.dll", b"pwned")])).unwrap();
    assert!(extract_7z(&drive_7z, &dir.path().join("out_drive"), &cancel).is_err());

    // Path traversal inside zip must fail.
    let evil_zip = dir.path().join("evil.zip");
    std::fs::write(&evil_zip, build_zip(&[("../escape_zip.txt", b"pwned")])).unwrap();
    let out_zip = dir.path().join("out_zip");
    assert!(extract_zip(&evil_zip, &out_zip, &cancel).is_err());
    assert!(!dir.path().join("escape_zip.txt").exists());
}

#[tokio::test]
async fn fetch_catalog_loads_all_four_official_components() {
    let mock = MockOptiscalerServer::start(false);
    let cache = tempfile::tempdir().unwrap();
    let catalog = fetch_catalog(&mock.endpoints(), cache.path(), false)
        .await
        .unwrap();
    assert_eq!(
        catalog
            .release_for(OptiscalerChannel::Stable)
            .unwrap()
            .version,
        "v0.7.7"
    );
    assert_eq!(
        catalog
            .release_for(OptiscalerChannel::Nightly)
            .unwrap()
            .version,
        "nightly-2026-11-22"
    );
    assert_eq!(catalog.fakenvapi.as_ref().unwrap().version, "v1.3.0");
    assert_eq!(catalog.optipatcher.as_ref().unwrap().version, "v0.2.0");
}

#[tokio::test]
async fn catalog_respects_ttl_and_uses_etag_conditional_requests() {
    let hits = Arc::new(AtomicUsize::new(0));
    let conditional_hits = Arc::new(AtomicUsize::new(0));
    let hits_in = hits.clone();
    let cond_in = conditional_hits.clone();
    let base = Arc::new(std::sync::Mutex::new(String::new()));
    let base_in = base.clone();

    let digest = format!("sha256:{}", "c".repeat(64));
    let server = TestServer::start(move |req| {
        hits_in.fetch_add(1, Ordering::SeqCst);
        if req.header("if-none-match") == Some("\"etag-v1\"") {
            cond_in.fetch_add(1, Ordering::SeqCst);
            return Resp {
                status: 304,
                headers: vec![("ETag".into(), "\"etag-v1\"".into())],
                ..Default::default()
            };
        }
        let dl = format!("{}/dl/OptiScaler_0.7.7.7z", base_in.lock().unwrap());
        let body = github_release_json(
            "v0.7.7",
            vec![github_asset(
                "OptiScaler_0.7.7.7z",
                &dl,
                Some(&digest),
                1234,
            )],
        );
        Resp {
            status: 200,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("ETag".into(), "\"etag-v1\"".into()),
            ],
            body: body.into_bytes(),
            ..Default::default()
        }
    });
    *base.lock().unwrap() = server.base();

    let ep = OptiscalerEndpoints {
        stable: server.url("/stable"),
        nightly: server.url("/nightly"),
        fakenvapi: server.url("/fakenvapi"),
        optipatcher: server.url("/optipatcher"),
        anr_fg: server.url("/anr_fg"),
        allowed_download_prefixes: vec![server.base()],
    };
    let cache = tempfile::tempdir().unwrap();

    // First fetch hits server and caches response + ETag.
    let r1 = fetch_channel_release(OptiscalerChannel::Stable, &ep, cache.path(), false)
        .await
        .unwrap();
    assert_eq!(r1.version, "v0.7.7");
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Second fetch within 15-minute TTL does zero network requests.
    let r2 = fetch_channel_release(OptiscalerChannel::Stable, &ep, cache.path(), false)
        .await
        .unwrap();
    assert_eq!(r2, r1);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // Forced revalidation sends If-None-Match and handles 304 Not Modified.
    let r3 = fetch_channel_release(OptiscalerChannel::Stable, &ep, cache.path(), true)
        .await
        .unwrap();
    assert_eq!(r3, r1);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(conditional_hits.load(Ordering::SeqCst), 1);

    // Offline fallback uses the cached response when the server is unreachable.
    let offline = OptiscalerEndpoints {
        stable: "http://127.0.0.1:9/stable".into(),
        nightly: "http://127.0.0.1:9/nightly".into(),
        fakenvapi: "http://127.0.0.1:9/fakenvapi".into(),
        optipatcher: "http://127.0.0.1:9/optipatcher".into(),
        anr_fg: "http://127.0.0.1:9/anr_fg".into(),
        allowed_download_prefixes: vec![server.base()],
    };
    let r4 = fetch_channel_release(OptiscalerChannel::Stable, &offline, cache.path(), true)
        .await
        .unwrap();
    assert_eq!(r4, r1);
}

struct MockOptiscalerServer {
    server: TestServer,
    opti_bytes: Vec<u8>,
    fake_bytes: Vec<u8>,
    patcher_bytes: Vec<u8>,
}

impl MockOptiscalerServer {
    fn start(tamper_optiscaler: bool) -> Self {
        let dll = x64_pe(&["kernel32.dll", "dxgi.dll"]);
        let ini = b"; OptiScaler config\r\n[Plugins]\r\nLoadAsiPlugins=auto\r\n\r\n[fakenvapi]\r\nUseFakenvapi=auto\r\n";
        let extra = x64_pe(&["kernel32.dll"]);
        let opti_archive = build_7z(&[
            ("OptiScaler_0.7.7/OptiScaler.dll", &dll),
            ("OptiScaler_0.7.7/OptiScaler.ini", ini),
            ("OptiScaler_0.7.7/D3D12_Optiscaler/D3D12Core.dll", &extra),
            ("OptiScaler_0.7.7/setup_linux.sh", b"#!/bin/sh\necho skip\n"),
            ("OptiScaler_0.7.7/OptiScaler Setup.bat", b"@echo off\r\n"),
        ]);

        let nvapi_dll = x64_pe(&["kernel32.dll"]);
        let fake_ini = b"[fakenvapi]\r\nenable_logs=0\r\n";
        let fake_archive = build_zip(&[("nvapi64.dll", &nvapi_dll), ("fakenvapi.ini", fake_ini)]);

        let patcher_asi = x64_pe(&["kernel32.dll"]);

        let anr_dll = x64_pe(&["kernel32.dll", "vulkan-1.dll"]);
        let anr_ini = b"; ANR FG\nbuild = user\npath = auto\nnits_per_unit = 80\nmax_generated = 5\nscene_cut = 1\n";
        let anr_pack = b"nrx-pack-bytes";
        let anr_archive = build_zip(&[
            ("Apex Neural Rendering FG/dlssg/nvngx_dlssg.dll", &anr_dll),
            ("Apex Neural Rendering FG/dlssg/nr_fg.ini", anr_ini),
            (
                "Apex Neural Rendering FG/dlssg/programs/fg-lite-any-dp4a-srgb8/pack.nrx",
                anr_pack,
            ),
            ("install.sh", b"#!/bin/sh\n"),
            ("README.txt", b"ANR FG"),
        ]);

        let opti_sha = sha(&opti_archive);
        let fake_sha = sha(&fake_archive);
        let patcher_sha = sha(&patcher_asi);
        let anr_sha = sha(&anr_archive);
        let opti_len = opti_archive.len() as u64;
        let fake_len = fake_archive.len() as u64;
        let patcher_len = patcher_asi.len() as u64;
        let anr_len = anr_archive.len() as u64;

        let served_opti = if tamper_optiscaler {
            b"corrupted-archive-bytes".to_vec()
        } else {
            opti_archive
        };
        let served_fake = fake_archive;
        let served_patcher = patcher_asi.clone();
        let served_anr = anr_archive;

        let base = Arc::new(std::sync::Mutex::new(String::new()));
        let base_in = base.clone();
        let server = TestServer::start(move |req| {
            let b = base_in.lock().unwrap().clone();
            match req.path.as_str() {
                "/stable" => Resp::json(serde_json::json!({
                    "tag_name": "v0.7.7",
                    "draft": false,
                    "assets": [github_asset(
                        "OptiScaler_0.7.7.7z",
                        &format!("{b}/dl/OptiScaler_0.7.7.7z"),
                        Some(&format!("sha256:{opti_sha}")),
                        opti_len,
                    )]
                })),
                "/nightly" => Resp::json(serde_json::json!([{
                    "tag_name": "nightly-2026-11-22",
                    "draft": false,
                    "prerelease": true,
                    "assets": [github_asset(
                        "OptiScaler_nightly.7z",
                        &format!("{b}/dl/OptiScaler_nightly.7z"),
                        Some(&format!("sha256:{opti_sha}")),
                        opti_len,
                    )]
                }])),
                "/fakenvapi" => Resp::json(serde_json::json!({
                    "tag_name": "v1.3.0",
                    "draft": false,
                    "assets": [github_asset(
                        "fakenvapi-v1.3.0.zip",
                        &format!("{b}/dl/fakenvapi-v1.3.0.zip"),
                        Some(&format!("sha256:{fake_sha}")),
                        fake_len,
                    )]
                })),
                "/optipatcher" => Resp::json(serde_json::json!({
                    "tag_name": "v0.2.0",
                    "draft": false,
                    "assets": [github_asset(
                        "OptiPatcher.asi",
                        &format!("{b}/dl/OptiPatcher.asi"),
                        Some(&format!("sha256:{patcher_sha}")),
                        patcher_len,
                    )]
                })),
                "/anr_fg" => Resp::json(serde_json::json!([{
                    "tag_name": "FG-V.B20",
                    "draft": false,
                    "assets": [
                        github_asset(
                            "anr-fg-V.B20-full.zip",
                            &format!("{b}/dl/anr-fg-V.B20-full.zip"),
                            Some(&format!("sha256:{anr_sha}")),
                            anr_len,
                        ),
                        github_asset(
                            "anr-fg-V.B20-addon.zip",
                            &format!("{b}/dl/anr-fg-V.B20-addon.zip"),
                            Some(&format!("sha256:{anr_sha}")),
                            anr_len,
                        ),
                    ]
                }])),
                "/dl/OptiScaler_0.7.7.7z" | "/dl/OptiScaler_nightly.7z" => Resp {
                    status: 200,
                    body: served_opti.clone(),
                    ..Default::default()
                },
                "/dl/fakenvapi-v1.3.0.zip" => Resp {
                    status: 200,
                    body: served_fake.clone(),
                    ..Default::default()
                },
                "/dl/OptiPatcher.asi" => Resp {
                    status: 200,
                    body: served_patcher.clone(),
                    ..Default::default()
                },
                "/dl/anr-fg-V.B20-addon.zip" => Resp {
                    status: 200,
                    body: served_anr.clone(),
                    ..Default::default()
                },
                _ => Resp::status(404),
            }
        });
        *base.lock().unwrap() = server.base();
        Self {
            server,
            opti_bytes: dll,
            fake_bytes: nvapi_dll,
            patcher_bytes: patcher_asi,
        }
    }

    fn endpoints(&self) -> OptiscalerEndpoints {
        OptiscalerEndpoints {
            stable: self.server.url("/stable"),
            nightly: self.server.url("/nightly"),
            fakenvapi: self.server.url("/fakenvapi"),
            optipatcher: self.server.url("/optipatcher"),
            anr_fg: self.server.url("/anr_fg"),
            allowed_download_prefixes: vec![self.server.base()],
        }
    }
}

#[tokio::test]
async fn installs_mesa_auto_with_fakenvapi_and_optipatcher_and_removes_cleanly() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/legendary/Game.json");

    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    let req = OptiscalerInstallRequest {
        game_root: game.path().to_path_buf(),
        configured_exe: Some(exe.clone()),
        chosen_exe: None,
        config: OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::MesaAuto,
            proxy_dll: ProxyDll::Dxgi,
            enable_optipatcher: true,
            ..Default::default()
        },
        journal: journal_path.clone(),
        cache: cache.path().to_path_buf(),
        endpoints: mock.endpoints(),
        previous: None,
        overwrite_proxy: false,
        default_shortcut_key: None,
    };

    let result = install(req, no_steps(), no_progress(), CancellationToken::new())
        .await
        .unwrap();
    let mut manifest = result.manifest;
    assert_eq!(manifest.kind, GraphicsMod::Optiscaler);
    assert_eq!(manifest.version, "v0.7.7");
    assert_eq!(manifest.dll, "dxgi.dll");
    assert_eq!(manifest.overrides, vec!["dxgi", "nvapi64"]);
    assert!(result.fakenvapi.is_some());
    assert!(result.optipatcher.is_some());

    // Verify deployed binaries and patched INI.
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        mock.opti_bytes
    );
    assert_eq!(
        std::fs::read(game.path().join("nvapi64.dll")).unwrap(),
        mock.fake_bytes
    );
    assert_eq!(
        std::fs::read(game.path().join(OPTIPATCHER_REL_PATH)).unwrap(),
        mock.patcher_bytes
    );
    assert!(game.path().join("D3D12_Optiscaler/D3D12Core.dll").is_file());
    // Setup scripts from the archive must not be copied into the game folder.
    assert!(!game.path().join("setup_linux.sh").exists());
    assert!(!game.path().join("OptiScaler Setup.bat").exists());

    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("LoadAsiPlugins=true"));
    assert!(ini.contains("UseFakenvapi=true"));

    // Toggle off and on via journal.
    journal::set_enabled(&journal_path, &mut manifest, false).unwrap();
    assert!(!game.path().join("dxgi.dll").exists());
    assert!(game.path().join("dxgi.dll.irori-disabled").exists());
    journal::set_enabled(&journal_path, &mut manifest, true).unwrap();
    assert!(game.path().join("dxgi.dll").exists());

    // User modifies OptiScaler.ini: removal must preserve it and delete untouched files.
    std::fs::write(
        game.path().join("OptiScaler.ini"),
        format!("{ini}; user tweak\r\n"),
    )
    .unwrap();
    let report = journal::remove(&journal_path, &manifest, &|_| Ok(())).unwrap();
    assert_eq!(report.kept, vec![PathBuf::from("OptiScaler.ini")]);
    assert!(game.path().join("OptiScaler.ini").exists());
    assert!(!game.path().join("dxgi.dll").exists());
    assert!(!game.path().join("nvapi64.dll").exists());
    assert!(!game.path().join("fakenvapi.ini").exists());
    assert!(!game.path().join(OPTIPATCHER_REL_PATH).exists());
    assert!(!game.path().join("OptiScaler").exists());
    assert!(!game.path().join("D3D12_Optiscaler").exists());
    assert!(!journal_path.exists());
}

#[tokio::test]
async fn installs_nvidia_mode_without_fakenvapi_and_supports_asi_proxy() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["vulkan-1.dll"])).unwrap();

    // Case 1: NVIDIA + winmm.dll + no OptiPatcher.
    let journal_nv = state.path().join("optiscaler/nv.json");
    let res = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Nightly,
                gpu_driver: GpuDriverMode::Nvidia,
                proxy_dll: ProxyDll::Winmm,
                enable_optipatcher: false,
                ..Default::default()
            },
            journal: journal_nv.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(res.manifest.version, "nightly-2026-11-22");
    assert_eq!(res.manifest.api, Api::Vulkan);
    assert_eq!(res.manifest.dll, "winmm.dll");
    assert_eq!(res.manifest.overrides, vec!["winmm"]);
    assert!(res.fakenvapi.is_none());
    assert!(res.optipatcher.is_none());
    assert!(!game.path().join("nvapi64.dll").exists());
    assert!(!game.path().join("fakenvapi.ini").exists());
    assert!(!game.path().join(OPTIPATCHER_REL_PATH).exists());
    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("LoadAsiPlugins=auto"));
    assert!(ini.contains("UseFakenvapi=false"));
    journal::remove(&journal_nv, &res.manifest, &|_| Ok(())).unwrap();

    // Case 2: OptiScaler.asi + MesaAuto records only nvapi64 override, never OptiScaler.asi.
    let journal_asi = state.path().join("optiscaler/asi.json");
    let res_asi = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Stable,
                gpu_driver: GpuDriverMode::MesaAuto,
                proxy_dll: ProxyDll::OptiScalerAsi,
                enable_optipatcher: false,
                ..Default::default()
            },
            journal: journal_asi,
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(res_asi.manifest.dll, "OptiScaler.asi");
    assert_eq!(res_asi.manifest.overrides, vec!["nvapi64"]);
    assert!(game.path().join("OptiScaler.asi").is_file());
    assert!(game.path().join("nvapi64.dll").is_file());
}

#[tokio::test]
async fn refuses_untracked_proxy_dll_tampered_downloads_and_32_bit_games() {
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let exe64 = game.path().join("Game64.exe");
    std::fs::write(&exe64, x64_pe(&["d3d11.dll"])).unwrap();

    // Untracked dxgi.dll (e.g. ReShade) must be refused with DllTaken before writing anything.
    std::fs::write(game.path().join("dxgi.dll"), b"reshade-dll").unwrap();
    let mock = MockOptiscalerServer::start(false);
    let err = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe64.clone()),
            chosen_exe: None,
            config: OptiscalerConfig::default(),
            journal: state.path().join("taken.json"),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::DllTaken { name }) if name == "dxgi.dll"
    ));
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        b"reshade-dll"
    );
    assert!(!game.path().join("OptiScaler.ini").exists());
    std::fs::remove_file(game.path().join("dxgi.dll")).unwrap();

    // Tampered archive fails SHA-256 verification and writes nothing.
    let tampered = MockOptiscalerServer::start(true);
    let err = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe64),
            chosen_exe: None,
            config: OptiscalerConfig::default(),
            journal: state.path().join("tampered.json"),
            cache: cache.path().to_path_buf(),
            endpoints: tampered.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(format!("{err:#}").contains("SHA-256 mismatch"), "{err:#}");
    assert!(!game.path().join("dxgi.dll").exists());

    // 32-bit game is rejected with UnsupportedArch.
    let game32 = tempfile::tempdir().unwrap();
    let exe32 = game32.path().join("OldGame.exe");
    std::fs::write(&exe32, x86_pe(&["d3d9.dll"])).unwrap();
    let err = detect_target(game32.path(), Some(&exe32), None).unwrap_err();
    assert!(matches!(
        ReshadeError::of(&err),
        Some(ReshadeError::UnsupportedArch)
    ));
}

#[tokio::test]
async fn reconfigure_renames_proxy_without_network_and_preserves_custom_ini() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/sideload/reconf.json");

    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    let res = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: OptiscalerConfig {
                channel: OptiscalerChannel::Stable,
                gpu_driver: GpuDriverMode::Nvidia,
                proxy_dll: ProxyDll::Dxgi,
                enable_optipatcher: false,
                ..Default::default()
            },
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert!(!game.path().join("fakenvapi.ini").exists());
    // Simulate a user ShortcutKey edit and an older installed version marker.
    let ini_path = game.path().join("OptiScaler.ini");
    let custom_ini = format!(
        "{}\r\n[Menu]\r\nShortcutKey=0x2E\r\n",
        std::fs::read_to_string(&ini_path).unwrap()
    );
    std::fs::write(&ini_path, custom_ini).unwrap();

    let mut installed = res.manifest;
    installed.version = "v0.7.5".into();
    journal::save_manifest(&journal_path, &installed).unwrap();

    // Use unreachable/invalid endpoints when renaming only the proxy DLL:
    // reconfigure must make zero network requests and preserve version v0.7.5.
    let offline_endpoints = OptiscalerEndpoints {
        stable: "http://127.0.0.1:1/stable".into(),
        nightly: "http://127.0.0.1:1/nightly".into(),
        fakenvapi: "http://127.0.0.1:1/fakenvapi".into(),
        optipatcher: "http://127.0.0.1:1/optipatcher".into(),
        anr_fg: "http://127.0.0.1:1/anr_fg".into(),
        allowed_download_prefixes: vec!["http://127.0.0.1:".into()],
    };
    let renamed = reconfigure(
        journal_path.clone(),
        installed,
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::Nvidia,
            proxy_dll: ProxyDll::Version,
            enable_optipatcher: false,
            ..Default::default()
        },
        cache.path().to_path_buf(),
        offline_endpoints,
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(renamed.version, "v0.7.5");
    assert_eq!(renamed.dll, "version.dll");
    assert_eq!(renamed.overrides, vec!["version"]);
    assert!(!game.path().join("dxgi.dll").exists());
    assert!(game.path().join("version.dll").is_file());

    // Now toggle MesaAuto + OptiPatcher: fetches companions only, preserves
    // version v0.7.5 and ShortcutKey=0x2E in OptiScaler.ini.
    let updated_cfg = reconfigure(
        journal_path.clone(),
        renamed,
        OptiscalerConfig {
            channel: OptiscalerChannel::Stable,
            gpu_driver: GpuDriverMode::MesaAuto,
            proxy_dll: ProxyDll::Version,
            enable_optipatcher: true,
            ..Default::default()
        },
        cache.path().to_path_buf(),
        mock.endpoints(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert_eq!(updated_cfg.version, "v0.7.5");
    assert!(game.path().join("fakenvapi.ini").is_file());
    assert!(game.path().join("nvapi64.dll").is_file());
    assert!(game.path().join(OPTIPATCHER_REL_PATH).is_file());
    let patched = std::fs::read_to_string(&ini_path).unwrap();
    assert!(patched.contains("ShortcutKey=0x2E"));
    assert!(patched.contains("UseFakenvapi=true"));
    assert!(patched.contains("LoadAsiPlugins=true"));
    assert!(patched.contains("Path=plugins"));
}

#[tokio::test]
async fn update_skips_identical_files_preserves_custom_ini_and_prunes_old_cache() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/sideload/update.json");

    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: false,
        ..Default::default()
    };
    let first = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: cfg.clone(),
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    // Plant a stale archive from an unused older release in cache/assets.
    let stale_cached = cache
        .path()
        .join("assets/deadbeef00112233-Optiscaler_0.7.4.7z");
    std::fs::write(&stale_cached, b"old archive").unwrap();
    assert!(stale_cached.is_file());

    // Edit OptiScaler.ini on disk and record mtime of an unchanged file.
    let ini_path = game.path().join("OptiScaler.ini");
    let custom_ini = format!(
        "{}\r\n[Menu]\r\nShortcutKey=0x2E\r\n",
        std::fs::read_to_string(&ini_path).unwrap()
    );
    std::fs::write(&ini_path, custom_ini).unwrap();
    let unchanged_file = game.path().join("D3D12_Optiscaler/D3D12Core.dll");
    let mtime_before = std::fs::metadata(&unchanged_file)
        .unwrap()
        .modified()
        .unwrap();

    std::thread::sleep(std::time::Duration::from_millis(20));

    let second = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: cfg.clone(),
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: Some(first.manifest),
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    let mtime_after = std::fs::metadata(&unchanged_file)
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(mtime_before, mtime_after);
    assert!(
        std::fs::read_to_string(&ini_path)
            .unwrap()
            .contains("ShortcutKey=0x2E")
    );
    assert!(second.manifest.complete);
    assert!(!stale_cached.exists());

    // A second update switching to Nightly (and enabling OptiPatcher) must
    // still preserve the user's ShortcutKey=0x2E and surgically patch [Plugins].
    let nightly_cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: true,
        ..Default::default()
    };
    let third = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: nightly_cfg,
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: Some(second.manifest),
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    let nightly_ini = std::fs::read_to_string(&ini_path).unwrap();
    assert!(nightly_ini.contains("ShortcutKey=0x2E"));
    assert!(nightly_ini.contains("LoadAsiPlugins=true"));

    // Removing after multiple updates must still recognize OptiScaler.ini as
    // user-modified and keep it on disk.
    let report = journal::remove(&journal_path, &third.manifest, &|_| Ok(())).unwrap();
    assert!(report.kept.contains(&PathBuf::from("OptiScaler.ini")));
    assert!(
        std::fs::read_to_string(&ini_path)
            .unwrap()
            .contains("ShortcutKey=0x2E")
    );

    // A fresh install in the same folder where OptiScaler.ini was kept must
    // preserve ShortcutKey=0x2E while patching Irori-managed keys.
    let fourth = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: cfg,
            journal: journal_path,
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(fourth.manifest.complete);
    let kept_ini = std::fs::read_to_string(&ini_path).unwrap();
    assert!(kept_ini.contains("ShortcutKey=0x2E"));
    assert!(kept_ini.contains("LoadAsiPlugins=true"));
}

#[test]
fn patch_ini_applies_shortcut_key_and_preserves_comments() {
    let opti_in = concat!(
        "[Menu]\r\n",
        "; default is Insert\r\n",
        "ShortcutKey=auto\r\n",
        "\r\n",
        "[Plugins]\r\n",
        "LoadAsiPlugins=false\r\n",
        "\r\n",
        "[fakenvapi]\r\n",
        "UseFakenvapi=true\r\n",
    );
    let cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: false,
        shortcut_key: Some("0x2e".into()),
        ..Default::default()
    };
    let out = patch_optiscaler_ini(opti_in, &cfg);
    assert!(out.contains("ShortcutKey=0x2E\r\n"));
    assert!(out.contains("; default is Insert\r\n"));

    // Leaving shortcut_key as None keeps existing ShortcutKey untouched.
    let untouched = patch_optiscaler_ini(
        &out,
        &OptiscalerConfig {
            shortcut_key: None,
            ..cfg
        },
    );
    assert!(untouched.contains("ShortcutKey=0x2E\r\n"));
}

#[test]
fn patch_ini_applies_upscaler_spoofing_and_framegen_options() {
    let opti_in = concat!(
        "[Upscalers]\r\n",
        "Dx12Upscaler=auto\r\n",
        "Dx11Upscaler=auto\r\n",
        "VulkanUpscaler=auto\r\n",
        "\r\n",
        "[Spoofing]\r\n",
        "Dxgi=auto\r\n",
        "StreamlineSpoofing=auto\r\n",
        "\r\n",
        "[FrameGen]\r\n",
        "FGInput=auto\r\n",
        "FGOutput=auto\r\n",
        "\r\n",
        "[Plugins]\r\n",
        "LoadAsiPlugins=false\r\n",
        "\r\n",
        "[fakenvapi]\r\n",
        "UseFakenvapi=true\r\n",
    );
    let cfg = OptiscalerConfig {
        dx12_upscaler: UpscalerChoice::Fsr31,
        dx11_upscaler: UpscalerChoice::Xess,
        spoof_dxgi: Some(true),
        streamline_spoofing: Some(false),
        fg_input: FgInput::Dlssg,
        fg_output: FgOutput::OptiFg,
        ..Default::default()
    };
    let patched = patch_optiscaler_ini(opti_in, &cfg);
    assert!(patched.contains("Dx12Upscaler=fsr31\r\n"), "{patched}");
    assert!(patched.contains("Dx11Upscaler=xess\r\n"), "{patched}");
    assert!(patched.contains("VulkanUpscaler=xess\r\n"), "{patched}");
    assert!(patched.contains("Dxgi=true\r\n"), "{patched}");
    assert!(
        patched.contains("StreamlineSpoofing=false\r\n"),
        "{patched}"
    );
    assert!(patched.contains("FGInput=dlssg\r\n"), "{patched}");
    assert!(patched.contains("FGOutput=optifg\r\n"), "{patched}");

    // Backwards-compatible deserialization from legacy JSON without new fields.
    let legacy: OptiscalerConfig = serde_json::from_str(
        r#"{"channel":"stable","gpuDriver":"mesaAuto","proxyDll":"dxgi","enableOptipatcher":false}"#,
    )
    .unwrap();
    assert_eq!(legacy.dx12_upscaler, UpscalerChoice::Auto);
    assert_eq!(legacy.dx11_upscaler, UpscalerChoice::Auto);
    assert_eq!(legacy.spoof_dxgi, None);
    assert_eq!(legacy.streamline_spoofing, None);
    assert!(!legacy.fsr4_upgrade);
    assert_eq!(legacy.fg_input, FgInput::Auto);
    assert_eq!(legacy.fg_output, FgOutput::Auto);
}

#[test]
fn sync_wine_user_reg_overrides_adds_updates_and_removes_entries_surgically() {
    let dir = tempfile::tempdir().unwrap();
    let reg = dir.path().join("user.reg");
    let initial = concat!(
        "WINE REGISTRY Version 2\n\n",
        "[Software\\\\Wine\\\\DllOverrides] 1784681205\n",
        "#time=1dd197391f92142\n",
        "\"atiadlxx\"=\"disabled\"\n",
        "\"atl100\"=\"native,builtin\"\n\n",
        "[Software\\\\Wine\\\\Fonts] 1784681205\n",
        "\"LogPixels\"=dword:00000060\n",
    );
    std::fs::write(&reg, initial).unwrap();

    // Add winmm.dll and dxgi.dll (normalizes .dll suffix and ignores .asi).
    assert!(sync_wine_user_reg_overrides(&reg, &["winmm.dll", "OptiScaler.asi"], &[]).unwrap());
    let after_add = std::fs::read_to_string(&reg).unwrap();
    assert!(after_add.contains("\"winmm\"=\"native,builtin\"\n"));
    assert!(!after_add.contains("OptiScaler.asi"));
    assert!(after_add.contains("\"atiadlxx\"=\"disabled\"\n"));
    assert!(after_add.contains("[Software\\\\Wine\\\\Fonts]"));

    // Idempotent second call performs zero disk writes.
    assert!(!sync_wine_user_reg_overrides(&reg, &["winmm"], &[]).unwrap());

    // Switch winmm -> version and remove winmm cleanly.
    assert!(sync_wine_user_reg_overrides(&reg, &["version"], &["winmm"]).unwrap());
    let after_swap = std::fs::read_to_string(&reg).unwrap();
    assert!(!after_swap.contains("\"winmm\""));
    assert!(after_swap.contains("\"version\"=\"native,builtin\"\n"));

    // Removing version leaves untouched Wine overrides intact.
    assert!(sync_wine_user_reg_overrides(&reg, &[], &["version"]).unwrap());
    let after_remove = std::fs::read_to_string(&reg).unwrap();
    assert!(!after_remove.contains("\"version\""));
    assert!(after_remove.contains("\"atl100\"=\"native,builtin\"\n"));
}

#[tokio::test]
async fn overwrite_proxy_replaces_existing_dll_and_syncs_global_shortcut() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/sideload/overwrite.json");

    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    // Plant an unmanaged old OptiScaler DLL, stale disabled file, and existing INI.
    let mut old_opti_pe = x64_pe(&["d3d12.dll"]);
    old_opti_pe.extend_from_slice(b"OptiScaler old manual build");
    std::fs::write(game.path().join("dxgi.dll"), &old_opti_pe).unwrap();
    std::fs::write(game.path().join("dxgi.dll.irori-disabled"), b"stale").unwrap();
    std::fs::write(
        game.path().join("OptiScaler.ini"),
        "[Menu]\r\nShortcutKey=auto\r\n[Custom]\r\nKeepMe=1\r\n",
    )
    .unwrap();
    assert_eq!(
        journal::inspect_existing_dll(game.path(), "dxgi.dll"),
        journal::ExistingDllKind::Optiscaler
    );

    // Overwrite with a global default shortcut key (Home = 0x24) while leaving
    // per-game shortcut_key as None (inheriting).
    let res = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: OptiscalerConfig::default(),
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: true,
            default_shortcut_key: Some("0x24".into()),
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let mut manifest = res.manifest;
    assert_eq!(
        std::fs::read(game.path().join("dxgi.dll")).unwrap(),
        mock.opti_bytes
    );
    assert!(!game.path().join("dxgi.dll.irori-disabled").exists());
    assert_eq!(
        manifest
            .optiscaler
            .as_ref()
            .and_then(|c| c.shortcut_key.as_deref()),
        None
    );
    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("ShortcutKey=0x24"), "{ini}");
    assert!(ini.contains("KeepMe=1"), "{ini}");

    // Syncing global shortcut to Delete (0x2E) updates inheriting manifest.
    assert!(sync_global_shortcut_in_manifest(&journal_path, &mut manifest, Some("0x2E")).unwrap());
    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("ShortcutKey=0x2E"), "{ini}");

    // Manifest with explicit per-game override is skipped by global sync.
    manifest.optiscaler.as_mut().unwrap().shortcut_key = Some("0x2D".into());
    assert!(!sync_global_shortcut_in_manifest(&journal_path, &mut manifest, Some("0x7B")).unwrap());
    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("ShortcutKey=0x2E"), "{ini}");

    // Inspecting a ReShade PE classifies it as Reshade, and an unknown binary as Unknown.
    let reshade_dir = tempfile::tempdir().unwrap();
    let mut reshade_pe = x64_pe(&["d3d12.dll"]);
    reshade_pe.extend("ReShade".encode_utf16().flat_map(u16::to_le_bytes));
    std::fs::write(reshade_dir.path().join("dxgi.dll"), &reshade_pe).unwrap();
    assert_eq!(
        journal::inspect_existing_dll(reshade_dir.path(), "dxgi.dll"),
        journal::ExistingDllKind::Reshade
    );
    std::fs::write(reshade_dir.path().join("version.dll"), b"unknown-mod").unwrap();
    assert_eq!(
        journal::inspect_existing_dll(reshade_dir.path(), "version.dll"),
        journal::ExistingDllKind::Unknown
    );

    // Removing the overwritten OptiScaler cleans up dxgi.dll cleanly while keeping INI.
    let report = journal::remove(&journal_path, &manifest, &|_| Ok(())).unwrap();
    assert!(!game.path().join("dxgi.dll").exists());
    assert!(game.path().join("OptiScaler.ini").exists());
    assert!(report.removed >= 1);
}

#[test]
fn patch_optiscaler_ini_writes_fakenvapi_latency_and_fsr4_support() {
    let cfg = OptiscalerConfig {
        force_reflex: 2,
        low_latency_output: LowLatencyOutput::LatencyFlex,
        force_latency_flex: true,
        latency_flex_mode: 1,
        fsr4_gpu_mode: Fsr4GpuMode::Int8,
        ..Default::default()
    };
    let out = patch_optiscaler_ini("[Menu]\r\nShortcutKey=auto\r\n", &cfg);
    assert!(out.contains("[fakenvapi]"), "{out}");
    assert!(!out.contains("[Reflex]"), "dead [Reflex] section: {out}");
    assert!(out.contains("ForceReflex=2"), "{out}");
    assert!(out.contains("LowLatencyOutput=2"), "{out}");
    assert!(out.contains("ForceLatencyFlex=true"), "{out}");
    assert!(out.contains("LatencyFlexMode=1"), "{out}");
    assert!(out.contains("[FSR]"), "{out}");
    assert!(out.contains("Fsr4GpuSupport=2"), "{out}");
    assert!(!out.contains("Fsr4Update"), "dead Fsr4Update key: {out}");
    assert!(!out.contains("ForceMLFG"), "dead ForceMLFG key: {out}");

    // Anti-Lag Vulkan (VK_AMD_anti_lag = 5) and Anti-Lag 2 (3) map cleanly.
    let al_vk = OptiscalerConfig {
        low_latency_output: LowLatencyOutput::AntiLagVk,
        ..Default::default()
    };
    let al_vk_out = patch_optiscaler_ini("", &al_vk);
    assert!(al_vk_out.contains("LowLatencyOutput=5"), "{al_vk_out}");

    let al2 = OptiscalerConfig {
        low_latency_output: LowLatencyOutput::AntiLag2,
        ..Default::default()
    };
    let al2_out = patch_optiscaler_ini("", &al2);
    assert!(al2_out.contains("LowLatencyOutput=3"), "{al2_out}");

    // Standalone fakenvapi.ini receives snake_case overrides.
    let fake_in = "[fakenvapi]\r\nforce_latencyflex=0\r\nlatencyflex_mode=0\r\nforce_reflex=0\r\n";
    let fake_out = patch_fakenvapi_ini_for_config(fake_in, None, &cfg);
    assert!(fake_out.contains("force_latencyflex=1"), "{fake_out}");
    assert!(fake_out.contains("latencyflex_mode=1"), "{fake_out}");
    assert!(fake_out.contains("force_reflex=2"), "{fake_out}");
}

#[test]
fn optiscaler_from_defaults_maps_dx12_and_dx11_upscalers() {
    let defaults = irori_settings_schema::OptiscalerDefaults {
        dx12_upscaler: "xess".into(),
        dx11_upscaler: "dlss".into(),
        force_fsr4_i8: true,
        ..Default::default()
    };
    let cfg = OptiscalerConfig::from_defaults(&defaults);
    assert_eq!(cfg.dx12_upscaler, UpscalerChoice::Xess);
    assert_eq!(cfg.dx11_upscaler, UpscalerChoice::Dlss);
    assert!(cfg.force_fsr4_i8);
}

#[tokio::test]
async fn reconfigure_preserves_manual_load_asi_plugins_for_third_party_asi() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/steam/728.json");
    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    // Install Nightly with OptiPatcher disabled, matching issue #728.
    let initial_cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: false,
        ..Default::default()
    };
    let installed = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe.clone()),
            chosen_exe: None,
            config: initial_cfg.clone(),
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    // User manually installs a third-party ASI plugin and sets LoadAsiPlugins = true.
    std::fs::create_dir_all(game.path().join("plugins")).unwrap();
    std::fs::write(game.path().join("plugins/MFGUnlocker.asi"), b"asi-plugin").unwrap();
    let ini_path = game.path().join("OptiScaler.ini");
    let manual_ini = std::fs::read_to_string(&ini_path)
        .unwrap()
        .replace("LoadAsiPlugins=auto", "LoadAsiPlugins = true");
    std::fs::write(&ini_path, &manual_ini).unwrap();

    // Changing unrelated settings in Irori must preserve LoadAsiPlugins = true.
    let next_cfg = OptiscalerConfig {
        dx12_upscaler: UpscalerChoice::Fsr31,
        fg_output: FgOutput::OptiFg,
        ..initial_cfg.clone()
    };
    let reconfigured = reconfigure_with(
        journal_path.clone(),
        installed.manifest,
        next_cfg.clone(),
        OptiscalerReconfigureOptions {
            overwrite_proxy: false,
            default_shortcut_key: Some("0x24".into()),
        },
        cache.path().to_path_buf(),
        mock.endpoints(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    let after_reconf = std::fs::read_to_string(&ini_path).unwrap();
    assert!(
        after_reconf.contains("LoadAsiPlugins = true"),
        "{after_reconf}"
    );
    assert!(
        after_reconf.contains("Dx12Upscaler=fsr31"),
        "{after_reconf}"
    );
    assert!(after_reconf.contains("FGOutput=optifg"), "{after_reconf}");

    // Updating OptiScaler in place must also keep LoadAsiPlugins = true.
    let updated = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: next_cfg,
            journal: journal_path,
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: Some(reconfigured),
            overwrite_proxy: false,
            default_shortcut_key: Some("0x24".into()),
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(updated.manifest.complete);
    let after_update = std::fs::read_to_string(&ini_path).unwrap();
    assert!(
        after_update.contains("LoadAsiPlugins = true"),
        "{after_update}"
    );
}

#[tokio::test]
async fn disabling_optipatcher_preserves_load_asi_when_other_asi_exists() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/steam/asi-toggle.json");
    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    let with_patcher = OptiscalerConfig {
        channel: OptiscalerChannel::Stable,
        gpu_driver: GpuDriverMode::MesaAuto,
        proxy_dll: ProxyDll::Dxgi,
        enable_optipatcher: true,
        ..Default::default()
    };
    let installed = install(
        OptiscalerInstallRequest {
            game_root: game.path().to_path_buf(),
            configured_exe: Some(exe),
            chosen_exe: None,
            config: with_patcher.clone(),
            journal: journal_path.clone(),
            cache: cache.path().to_path_buf(),
            endpoints: mock.endpoints(),
            previous: None,
            overwrite_proxy: false,
            default_shortcut_key: None,
        },
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    // Add a third-party ASI plugin alongside OptiPatcher.asi, then disable OptiPatcher.
    let third_party = game.path().join("plugins/MFGUnlocker.asi");
    std::fs::write(&third_party, b"third-party-asi").unwrap();

    let without_patcher = OptiscalerConfig {
        enable_optipatcher: false,
        ..with_patcher.clone()
    };
    let kept_asi = reconfigure(
        journal_path.clone(),
        installed.manifest,
        without_patcher.clone(),
        cache.path().to_path_buf(),
        mock.endpoints(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    let ini_path = game.path().join("OptiScaler.ini");
    assert!(!game.path().join(OPTIPATCHER_REL_PATH).exists());
    assert!(third_party.is_file());
    let ini = std::fs::read_to_string(&ini_path).unwrap();
    assert!(ini.contains("LoadAsiPlugins=true"), "{ini}");

    // Re-enable OptiPatcher, remove the third-party ASI, then disable OptiPatcher:
    // with no ASI files left, LoadAsiPlugins flips back to false.
    let reenabled = reconfigure(
        journal_path.clone(),
        kept_asi,
        with_patcher,
        cache.path().to_path_buf(),
        mock.endpoints(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    std::fs::remove_file(&third_party).unwrap();

    reconfigure(
        journal_path,
        reenabled,
        without_patcher,
        cache.path().to_path_buf(),
        mock.endpoints(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();

    assert!(!game.path().join(OPTIPATCHER_REL_PATH).exists());
    let ini_after = std::fs::read_to_string(&ini_path).unwrap();
    assert!(ini_after.contains("LoadAsiPlugins=false"), "{ini_after}");
}

#[test]
fn incremental_patch_only_writes_changed_keys_and_preserves_manual_edits() {
    let prev = OptiscalerConfig {
        gpu_driver: GpuDriverMode::MesaAuto,
        enable_optipatcher: false,
        shortcut_key: None,
        dx12_upscaler: UpscalerChoice::Fsr31,
        force_reflex: 2,
        fg_input: FgInput::Auto,
        ..Default::default()
    };
    let next = OptiscalerConfig {
        fg_input: FgInput::Dlssg,
        ..prev.clone()
    };

    // User manually tweaked UseFakenvapi, ShortcutKey, Dx12Upscaler, ForceReflex,
    // and LoadAsiPlugins on disk (for example via OptiScaler's in-game overlay).
    let manual_disk = concat!(
        "[Plugins]\r\n",
        "LoadAsiPlugins=true\r\n",
        "[fakenvapi]\r\n",
        "UseFakenvapi=false\r\n",
        "ForceReflex=1\r\n",
        "[Menu]\r\n",
        "ShortcutKey=0x2E\r\n",
        "[Upscalers]\r\n",
        "Dx12Upscaler=xess\r\n",
        "[FrameGen]\r\n",
        "FGInput=auto\r\n",
    );

    let out = patch_optiscaler_ini_with_options(
        manual_disk,
        &next,
        PatchOptions {
            previous: Some(&prev),
            default_shortcut_key: Some("0x24"),
            keep_asi_plugins: false,
        },
    );
    assert!(out.contains("LoadAsiPlugins=true\r\n"), "{out}");
    assert!(out.contains("UseFakenvapi=false\r\n"), "{out}");
    assert!(out.contains("ForceReflex=1\r\n"), "{out}");
    assert!(out.contains("ShortcutKey=0x2E\r\n"), "{out}");
    assert!(out.contains("Dx12Upscaler=xess\r\n"), "{out}");
    assert!(out.contains("FGInput=dlssg\r\n"), "{out}");

    // Explicitly resetting a per-game shortcut back to None applies the global default.
    let with_shortcut = OptiscalerConfig {
        shortcut_key: Some("0x2E".into()),
        ..prev.clone()
    };
    let reset_out = patch_optiscaler_ini_with_options(
        manual_disk,
        &prev,
        PatchOptions {
            previous: Some(&with_shortcut),
            default_shortcut_key: Some("0x24"),
            keep_asi_plugins: true,
        },
    );
    assert!(reset_out.contains("ShortcutKey=0x24\r\n"), "{reset_out}");

    // Standalone fakenvapi.ini also preserves manual edits on unchanged keys.
    let fake_disk =
        "[fakenvapi]\r\nforce_latencyflex=1\r\nlatencyflex_mode=2\r\nforce_reflex=1\r\n";
    let fake_prev = OptiscalerConfig {
        force_latency_flex: true,
        latency_flex_mode: 1,
        force_reflex: 2,
        ..Default::default()
    };
    let fake_next = OptiscalerConfig {
        force_reflex: 0,
        ..fake_prev.clone()
    };
    let fake_out = patch_fakenvapi_ini_for_config(fake_disk, Some(&fake_prev), &fake_next);
    assert!(fake_out.contains("force_latencyflex=1\r\n"), "{fake_out}");
    assert!(fake_out.contains("latencyflex_mode=2\r\n"), "{fake_out}");
    assert!(fake_out.contains("force_reflex=0\r\n"), "{fake_out}");
}

#[test]
fn has_asi_plugins_reads_custom_plugins_path_and_rejects_traversal() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("custom_asi")).unwrap();
    std::fs::write(dir.path().join("custom_asi/Mod.ASI"), b"asi").unwrap();

    let custom_ini = "[Plugins]\r\nPath = \"custom_asi\" ; inline comment\r\n";
    assert!(has_asi_plugins(dir.path(), custom_ini));

    // Path traversal falls back to default plugins/ folder safely.
    let traversal_ini = "[Plugins]\r\nPath = ../outside\r\n";
    assert!(!has_asi_plugins(dir.path(), traversal_ini));
}

#[test]
fn parse_anr_fg_release_picks_addon_zip_and_ignores_non_addon() {
    let ep = OptiscalerEndpoints::official();
    let digest = format!("sha256:{}", "a".repeat(64));
    let body = serde_json::json!([
        {
            "tag_name": "nr-record-1.3",
            "draft": false,
            "assets": [
                github_asset(
                    "nr-record-1.3-linux.tar.gz",
                    "https://github.com/apex-compute/ANR/releases/download/nr-record-1.3/nr-record-1.3-linux.tar.gz",
                    Some(&digest),
                    1000,
                )
            ]
        },
        {
            "tag_name": "FG-V.B20",
            "draft": false,
            "assets": [
                github_asset(
                    "anr-fg-V.B20-full.zip",
                    "https://github.com/apex-compute/ANR/releases/download/FG-V.B20/anr-fg-V.B20-full.zip",
                    Some(&digest),
                    11_000_000,
                ),
                github_asset(
                    "anr-fg-V.B20-addon.zip",
                    "https://github.com/apex-compute/ANR/releases/download/FG-V.B20/anr-fg-V.B20-addon.zip",
                    Some(&digest),
                    4_100_000,
                ),
            ]
        }
    ])
    .to_string();

    let rel = parse_anr_fg_release(&body, &ep).unwrap();
    assert_eq!(rel.version, "FG-V.B20");
    assert_eq!(rel.asset_name, "anr-fg-V.B20-addon.zip");

    assert!(is_newer_anr_fg_release(Some("FG-V.B19"), "FG-V.B20"));
    assert!(!is_newer_anr_fg_release(Some("FG-V.B20"), "FG-V.B20"));
    assert!(is_newer_anr_fg_release(None, "FG-V.B20"));
}

#[test]
fn patch_optiscaler_ini_configures_and_clears_anr_fg_including_legacy_nvngxfg() {
    let base_ini = "[FrameGen]\r\nFGInput=auto\r\nFGNvngxReplacement=auto\r\nDisableHudless=true\r\n\r\n[NvngxFG]\r\nDisableHudless=true\r\n";
    let anr_cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        enable_anr_fg: true,
        fg_input: FgInput::NvngxFg,
        ..Default::default()
    };
    let enabled = patch_optiscaler_ini(base_ini, &anr_cfg);
    assert!(enabled.contains("FGInput=nvngxfg\r\n"), "{enabled}");
    assert!(
        enabled.contains("FGNvngxReplacement=Apex Neural Rendering FG\r\n"),
        "{enabled}"
    );
    assert!(
        enabled.contains("[FrameGen]\r\nFGInput=nvngxfg\r\nFGNvngxReplacement=Apex Neural Rendering FG\r\nDisableHudless=false\r\n"),
        "{enabled}"
    );
    assert!(
        enabled.contains("[NvngxFG]\r\nDisableHudless=false\r\n"),
        "{enabled}"
    );

    let off_cfg = OptiscalerConfig {
        channel: OptiscalerChannel::Nightly,
        enable_anr_fg: false,
        fg_input: FgInput::Auto,
        ..Default::default()
    };
    let disabled = patch_optiscaler_ini_with_options(
        &enabled,
        &off_cfg,
        PatchOptions {
            previous: Some(&anr_cfg),
            default_shortcut_key: None,
            keep_asi_plugins: true,
        },
    );
    assert!(disabled.contains("FGInput=auto\r\n"), "{disabled}");
    assert!(
        disabled.contains("FGNvngxReplacement=auto\r\n"),
        "{disabled}"
    );
}

#[test]
fn patch_anr_fg_ini_edits_flat_keys_preserving_unmanaged_values() {
    let raw = "; ANR FG\nbuild = user\npath = coopmat\nnits_per_unit = 200\nmax_generated = 5\nscene_cut = 1\n";
    let default_cfg = OptiscalerConfig {
        enable_anr_fg: true,
        ..Default::default()
    };
    assert_eq!(patch_anr_fg_ini(raw, None, &default_cfg), raw);

    let tuned_cfg = OptiscalerConfig {
        enable_anr_fg: true,
        anr_fg_max_generated: 2,
        anr_fg_scene_cut: Some(false),
        ..Default::default()
    };
    let patched = patch_anr_fg_ini(raw, Some(&default_cfg), &tuned_cfg);
    assert!(patched.contains("path = coopmat\n"), "{patched}");
    assert!(patched.contains("nits_per_unit = 200\n"), "{patched}");
    assert!(patched.contains("max_generated = 2\n"), "{patched}");
    assert!(patched.contains("scene_cut = 0\n"), "{patched}");
}

#[test]
fn resolve_custom_providers_rel_respects_opti_dll_path_and_blocks_traversal() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        resolve_custom_providers_rel(dir.path(), "[Libraries]\nOptiDllPath=auto\n", false),
        PathBuf::from("custom")
    );
    assert_eq!(
        resolve_custom_providers_rel(dir.path(), "[Libraries]\nOptiDllPath=auto\n", true),
        PathBuf::from("OptiScaler/custom")
    );
    assert_eq!(
        resolve_custom_providers_rel(dir.path(), "[Libraries]\nOptiDllPath=sub\\opti\n", false),
        PathBuf::from("sub/opti/custom")
    );
    assert_eq!(
        resolve_custom_providers_rel(dir.path(), "[Libraries]\nOptiDllPath=..\\escape\n", false),
        PathBuf::from("custom")
    );

    std::fs::create_dir_all(dir.path().join("OptiScaler")).unwrap();
    assert_eq!(
        resolve_custom_providers_rel(dir.path(), "[Libraries]\nOptiDllPath=auto\n", false),
        PathBuf::from("OptiScaler/custom")
    );
}

#[tokio::test]
async fn installs_and_reconfigures_anr_fg_with_manual_takeover_and_clean_removal() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let journal_path = state.path().join("optiscaler/legendary/AnrGame.json");

    let exe = game.path().join("Game.exe");
    std::fs::write(&exe, x64_pe(&["d3d12.dll"])).unwrap();

    // Seed a pre-existing manual ANR FG install with a user-edited nr_fg.ini
    // and an outdated nvngx_dlssg.dll to verify Existing::Overwrite + nr_fg.ini preservation.
    let manual_dlssg = game.path().join("custom/Apex Neural Rendering FG/dlssg");
    std::fs::create_dir_all(&manual_dlssg).unwrap();
    std::fs::write(manual_dlssg.join("nvngx_dlssg.dll"), b"old-manual-dll").unwrap();
    std::fs::write(
        manual_dlssg.join("nr_fg.ini"),
        "path = dp4a\nmax_generated = 5\nscene_cut = 1\n",
    )
    .unwrap();

    let req = OptiscalerInstallRequest {
        game_root: game.path().to_path_buf(),
        configured_exe: Some(exe.clone()),
        chosen_exe: None,
        config: OptiscalerConfig {
            channel: OptiscalerChannel::Nightly,
            gpu_driver: GpuDriverMode::Nvidia,
            proxy_dll: ProxyDll::Dxgi,
            enable_anr_fg: true,
            fg_input: FgInput::NvngxFg,
            anr_fg_max_generated: 3,
            ..Default::default()
        },
        journal: journal_path.clone(),
        cache: cache.path().to_path_buf(),
        endpoints: mock.endpoints(),
        previous: None,
        overwrite_proxy: false,
        default_shortcut_key: None,
    };

    let result = install(req, no_steps(), no_progress(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        result.anr_fg.as_ref().map(|r| r.version.as_str()),
        Some("FG-V.B20")
    );
    assert_eq!(
        result
            .manifest
            .optiscaler
            .as_ref()
            .and_then(|c| c.anr_fg_version.as_deref()),
        Some("FG-V.B20")
    );

    // Pre-existing manual DLL was overwritten with the verified x64 DLL.
    assert_ne!(
        std::fs::read(manual_dlssg.join("nvngx_dlssg.dll")).unwrap(),
        b"old-manual-dll"
    );
    // Pre-existing nr_fg.ini kept user's `path = dp4a` while patching `max_generated = 3`.
    let ini_after = std::fs::read_to_string(manual_dlssg.join("nr_fg.ini")).unwrap();
    assert!(ini_after.contains("path = dp4a\n"), "{ini_after}");
    assert!(ini_after.contains("max_generated = 3\n"), "{ini_after}");
    assert!(anr_fg_ini_rel_path(&result.manifest).is_some());

    // OptiScaler.ini has ANR FG configured.
    let opti_ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(opti_ini.contains("FGInput=nvngxfg"), "{opti_ini}");
    assert!(
        opti_ini.contains("FGNvngxReplacement=Apex Neural Rendering FG"),
        "{opti_ini}"
    );
    assert!(opti_ini.contains("DisableHudless=false"), "{opti_ini}");

    // In-place nr_fg.ini edit via reconfigure makes zero network calls.
    let offline = OptiscalerEndpoints {
        stable: "http://127.0.0.1:1/stable".into(),
        nightly: "http://127.0.0.1:1/nightly".into(),
        fakenvapi: "http://127.0.0.1:1/fakenvapi".into(),
        optipatcher: "http://127.0.0.1:1/optipatcher".into(),
        anr_fg: "http://127.0.0.1:1/anr_fg".into(),
        allowed_download_prefixes: vec!["http://127.0.0.1:".into()],
    };
    let mut tuned = result.manifest.optiscaler.clone().unwrap();
    tuned.anr_fg_max_generated = 1;
    tuned.anr_fg_scene_cut = Some(false);
    let reconf = reconfigure(
        journal_path.clone(),
        result.manifest,
        tuned,
        cache.path().to_path_buf(),
        offline.clone(),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        reconf
            .optiscaler
            .as_ref()
            .and_then(|c| c.anr_fg_version.as_deref()),
        Some("FG-V.B20")
    );
    let ini_reconf = std::fs::read_to_string(manual_dlssg.join("nr_fg.ini")).unwrap();
    assert!(ini_reconf.contains("max_generated = 1\n"), "{ini_reconf}");
    assert!(ini_reconf.contains("scene_cut = 0\n"), "{ini_reconf}");

    // Drop a runtime log file in dlssg/ and disable ANR FG: tracked DLL + pack
    // are removed cleanly, runtime log and user-owned nr_fg.ini are preserved,
    // and OptiScaler.ini resets FGNvngxReplacement to auto.
    std::fs::write(manual_dlssg.join("nr_fg-2026.log"), b"log").unwrap();
    let mut disabled_cfg = reconf.optiscaler.clone().unwrap();
    disabled_cfg.enable_anr_fg = false;
    disabled_cfg.fg_input = FgInput::Auto;
    let disabled = reconfigure(
        journal_path.clone(),
        reconf,
        disabled_cfg,
        cache.path().to_path_buf(),
        offline,
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert!(!manual_dlssg.join("nvngx_dlssg.dll").exists());
    assert!(
        !manual_dlssg
            .join("programs/fg-lite-any-dp4a-srgb8/pack.nrx")
            .exists()
    );
    assert!(manual_dlssg.join("nr_fg-2026.log").exists());
    assert!(manual_dlssg.join("nr_fg.ini").exists());
    assert_eq!(
        disabled
            .optiscaler
            .as_ref()
            .and_then(|c| c.anr_fg_version.as_deref()),
        None
    );
    let opti_ini_after = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(
        opti_ini_after.contains("FGNvngxReplacement=auto"),
        "{opti_ini_after}"
    );
    assert!(opti_ini_after.contains("FGInput=auto"), "{opti_ini_after}");
}

#[tokio::test]
async fn scenario_execution_external_program_cancelled_conflict_and_local_install_inherit_f8() {
    let mock = MockOptiscalerServer::start(false);
    let game = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let journal = state.path().join("optiscaler/sideload/new-install.json");
    let exe = game.path().join("Chosen.exe");
    let external = other.path().join("Outside.exe");
    for path in [&exe, &external] {
        std::fs::write(path, x64_pe(&["d3d12.dll"])).unwrap();
    }
    assert!(detect_target(game.path(), Some(&exe), Some(&external)).is_err());
    let proxy = game.path().join("version.dll");
    std::fs::write(&proxy, b"existing local file").unwrap();
    let request = |overwrite_proxy| OptiscalerInstallRequest {
        game_root: game.path().to_path_buf(),
        configured_exe: None,
        chosen_exe: Some(exe.clone()),
        config: OptiscalerConfig {
            gpu_driver: GpuDriverMode::Nvidia,
            proxy_dll: ProxyDll::Version,
            ..Default::default()
        },
        journal: journal.clone(),
        cache: cache.path().to_path_buf(),
        endpoints: mock.endpoints(),
        previous: None,
        overwrite_proxy,
        default_shortcut_key: Some("0x77".into()),
    };
    let err = install(
        request(false),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(ReshadeError::of(&err),Some(ReshadeError::DllTaken{name}) if name=="version.dll")
    );
    let stop = CancellationToken::new();
    stop.cancel();
    assert!(
        install(request(true), no_steps(), no_progress(), stop)
            .await
            .is_err()
    );
    assert_eq!(std::fs::read(&proxy).unwrap(), b"existing local file");
    assert!(!journal.exists() && !game.path().join("OptiScaler.ini").exists());
    let installed = install(
        request(true),
        no_steps(),
        no_progress(),
        CancellationToken::new(),
    )
    .await
    .unwrap()
    .manifest;
    assert_eq!(installed.dll, "version.dll");
    assert_eq!(installed.exe, std::fs::canonicalize(&exe).unwrap());
    assert!(
        installed
            .optiscaler
            .as_ref()
            .unwrap()
            .shortcut_key
            .is_none()
    );
    assert_eq!(std::fs::read(&proxy).unwrap(), mock.opti_bytes);
    assert!(!game.path().join("fakenvapi.ini").exists());
    let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
    assert!(ini.contains("ShortcutKey=0x77"), "{ini}");
    // A local F9 override can be cleared explicitly to inherit F8 again.
    let mut state = installed;
    for (shortcut, expected) in [(Some("0x78"), "0x78"), (None, "0x77")] {
        let mut config = state.optiscaler.clone().unwrap();
        config.shortcut_key = shortcut.map(str::to_owned);
        state = reconfigure_with(
            journal.clone(),
            state,
            config,
            OptiscalerReconfigureOptions {
                default_shortcut_key: Some("0x77".into()),
                ..Default::default()
            },
            cache.path().to_path_buf(),
            mock.endpoints(),
            no_steps(),
            no_progress(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(
            state.optiscaler.as_ref().unwrap().shortcut_key.as_deref(),
            shortcut
        );
        let ini = std::fs::read_to_string(game.path().join("OptiScaler.ini")).unwrap();
        assert!(ini.contains(&format!("ShortcutKey={expected}")), "{ini}");
    }
}
