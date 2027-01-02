use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use irori_core::{EventBus, Paths, cmd_spec::CancellationToken};
use irori_core_io::store_helpers::StoreLayout;
use irori_extensions::{
    ConfinedFsCapability, ConfinedFsPolicy, ExtHostManager, ExtensionManifest,
    ExtensionStorageLayout, FileAccess, FileGrantTarget, FileHandleStore, FilePickKind,
    FilePickPermission, HostCapabilities, SecretsStore, TlsPolicy, WorkerKey,
};
use irori_store_extension::records::{
    ExtensionCoverFetch, ExtensionDownloadAuth, ExtensionGameRecord, ExtensionLaunchSpec,
    ExtensionRomDownload, LibraryCache,
};
use irori_store_extension::rom_download::{
    DownloadedRom, EmulatorLaunchCheck, RomDownloadCtx, download_rom, fetch_authenticated_cover,
    uninstall_rom_file, validate_emulator_launch, validate_steam_launch,
};
use irori_store_extension::{ExtensionStoreAdapter, ExtensionStoreContext};
use irori_test_server::{Resp, TestServer};

fn setup_handles(
    root: &Path,
) -> Result<(FileHandleStore, SecretsStore, String, std::path::PathBuf)> {
    let home = root.join("home");
    let roms_dir = home.join("Games").join("ROMs");
    std::fs::create_dir_all(&roms_dir)?;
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
        home_dir: Some(home),
    };
    let fs = Arc::new(ConfinedFsCapability::new(policy.clone()));
    let files = FileHandleStore::new(Arc::clone(&layout), fs, policy);
    let secrets = SecretsStore::new(layout);
    let grant = files.issue_grant(
        "community.romm",
        &roms_dir,
        &FilePickPermission {
            id: "roms".into(),
            purpose: "roms".into(),
            kind: FilePickKind::Folder,
            access: FileAccess::ReadWrite,
            grant: FileGrantTarget::SelfOnly,
        },
    )?;
    Ok((files, secrets, grant.id, roms_dir))
}

fn minimal_png_bytes() -> Vec<u8> {
    b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x02\x00\x00\x00\x90wS\xde\x00\x00\x00\x00IEND\xaeB`\x82".to_vec()
}

#[tokio::test]
async fn rom_download_auth_cover_uninstall_emulator_steam_and_remove_owned() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (files, secrets, handle_id, roms_dir) = setup_handles(tmp.path())?;
    let wk = WorkerKey::default_slot("community.romm");
    secrets.set(&wk, "api_token", "secret-tok-123")?;

    let payload = b"SUPER-MARIO-WORLD-ROM-DATA".to_vec();
    let expected_sha = irori_extensions::sha256_hex(&payload);
    let png = minimal_png_bytes();

    let srv = TestServer::start({
        let payload = payload.clone();
        let png = png.clone();
        move |req| {
            let auth_ok = req.header("authorization") == Some("Bearer secret-tok-123");
            if req.path == "/rom/smw.sfc" {
                return if auth_ok {
                    Resp {
                        status: 200,
                        body: payload.clone(),
                        ..Default::default()
                    }
                } else {
                    Resp::status(401)
                };
            }
            if req.path == "/rom/stall.sfc" {
                return Resp {
                    status: 200,
                    body: vec![0xab; 1024],
                    hang_after: Some(64),
                    ..Default::default()
                };
            }
            if req.path == "/cover/1.png" {
                return if auth_ok {
                    Resp {
                        status: 200,
                        body: png.clone(),
                        ..Default::default()
                    }
                } else {
                    Resp::status(401)
                };
            }
            if req.path == "/cover/bad" {
                return Resp {
                    status: 200,
                    body: b"not an image".to_vec(),
                    ..Default::default()
                };
            }
            Resp::status(404)
        }
    });

    let origin = srv.base();
    let local_origins = vec![origin.clone()];
    let ctx = RomDownloadCtx {
        wk: &wk,
        allowed_hosts: &[],
        local_origins: &local_origins,
        tls_policy: TlsPolicy::System,
        tls_pins_path: None,
        files: &files,
        secrets: &secrets,
    };

    let auth = ExtensionDownloadAuth {
        secret: "api_token".into(),
        header: "Authorization".into(),
        scheme: Some("Bearer".into()),
        origin: origin.clone(),
    };
    let rom_spec = ExtensionRomDownload {
        url: format!("{origin}/rom/smw.sfc"),
        filename: "smw.sfc".into(),
        sha256: Some(expected_sha.clone()),
        size_bytes: Some(payload.len() as u64),
        handle_id: handle_id.clone(),
        rel_dir: None,
        auth: Some(auth.clone()),
    };
    let dl: DownloadedRom = download_rom(
        &rom_spec,
        &ctx,
        CancellationToken::new(),
        Some(Duration::from_secs(5)),
    )
    .await?;
    assert_eq!(dl.sha256, expected_sha);
    assert_eq!(std::fs::read(&dl.path)?, payload);

    // Wrong auth origin refused
    let mut bad_auth = rom_spec.clone();
    bad_auth.filename = "smw2.sfc".into();
    bad_auth.auth = Some(ExtensionDownloadAuth {
        origin: "http://127.0.0.1:9999".into(),
        ..auth.clone()
    });
    assert!(
        download_rom(
            &bad_auth,
            &ctx,
            CancellationToken::new(),
            Some(Duration::from_secs(5))
        )
        .await
        .is_err()
    );

    // SHA-256 mismatch cleans up .part
    let mut bad_sha = rom_spec.clone();
    bad_sha.filename = "corrupt.sfc".into();
    bad_sha.sha256 = Some("0".repeat(64));
    assert!(
        download_rom(
            &bad_sha,
            &ctx,
            CancellationToken::new(),
            Some(Duration::from_secs(5))
        )
        .await
        .is_err()
    );
    assert!(!roms_dir.join("corrupt.sfc").exists());
    assert!(
        std::fs::read_dir(&roms_dir)?
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().ends_with(".part"))
    );

    // Stall timeout cleans up .part
    let stall_spec = ExtensionRomDownload {
        url: format!("{origin}/rom/stall.sfc"),
        filename: "stalled.sfc".into(),
        sha256: None,
        size_bytes: None,
        handle_id: handle_id.clone(),
        rel_dir: None,
        auth: None,
    };
    assert!(
        download_rom(
            &stall_spec,
            &ctx,
            CancellationToken::new(),
            Some(Duration::from_millis(200))
        )
        .await
        .is_err()
    );
    assert!(!roms_dir.join("stalled.sfc").exists());
    assert!(
        std::fs::read_dir(&roms_dir)?
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().ends_with(".part"))
    );

    // Authenticated cover fetch validates magic bytes
    let (cov_bytes, cov_ext) = fetch_authenticated_cover(
        &ExtensionCoverFetch {
            url: format!("{origin}/cover/1.png"),
            auth: Some(auth),
        },
        &ctx,
    )
    .await?;
    assert_eq!(cov_ext, "png");
    assert_eq!(cov_bytes, png);
    assert!(
        fetch_authenticated_cover(
            &ExtensionCoverFetch {
                url: format!("{origin}/cover/bad"),
                auth: None,
            },
            &ctx,
        )
        .await
        .is_err()
    );

    // Emulator & Steam launch validation
    assert_eq!(
        validate_emulator_launch(&files, "community.romm", "snes9x", &handle_id, "smw.sfc"),
        EmulatorLaunchCheck::Ready(std::fs::canonicalize(roms_dir.join("smw.sfc"))?)
    );
    assert!(matches!(
        validate_emulator_launch(
            &files,
            "community.romm",
            "snes9x",
            &handle_id,
            "missing.sfc"
        ),
        EmulatorLaunchCheck::MissingRom(_)
    ));
    assert!(matches!(
        validate_emulator_launch(&files, "community.romm", "snes9x", "revoked", "smw.sfc"),
        EmulatorLaunchCheck::NotPlayable(_)
    ));
    assert_eq!(validate_steam_launch("620")?, "steam://rungameid/620");
    assert!(validate_steam_launch("620;rm -rf /").is_err());
    let _emu = ExtensionLaunchSpec::Emulator {
        emulator_id: "snes9x".into(),
        profile_id: None,
        handle_id: handle_id.clone(),
        rom_path: "smw.sfc".into(),
    };
    let _steam = ExtensionLaunchSpec::Steam {
        app_id: "620".into(),
    };

    // Uninstall removes ONLY single ROM file, keeps sibling
    std::fs::write(roms_dir.join("sibling.sfc"), b"keep")?;
    assert!(uninstall_rom_file(
        &files,
        "community.romm",
        &handle_id,
        "smw.sfc"
    )?);
    assert!(!roms_dir.join("smw.sfc").exists());
    assert!(roms_dir.join("sibling.sfc").is_file());

    // ExtensionStoreAdapter::owned_app_name + remove_owned
    let paths = Arc::new(Paths::under(&tmp.path().join("store-paths")));
    let ext_host = Arc::new(ExtHostManager::for_paths(&paths));
    let host_caps = ext_host
        .host_capabilities()
        .unwrap_or_else(|| Arc::new(HostCapabilities::from_paths(&paths)));
    let manifest: ExtensionManifest = serde_json::from_value(serde_json::json!({
        "manifest_version": 1, "id": "community.romm", "name": "RomM", "version": "1.0.0",
        "api_version": "1", "entry": "index.js", "permissions": { "store_adapter": true }
    }))?;
    let sctx = ExtensionStoreContext::new(
        manifest,
        String::new(),
        tmp.path().to_path_buf(),
        ext_host,
        host_caps,
        Arc::clone(&paths),
        None,
    )?;
    let layout = StoreLayout::new(
        paths.store_config_dir(&sctx.runner),
        paths.store_cache_dir(&sctx.runner),
    );
    let adapter = ExtensionStoreAdapter::with_layout(
        sctx,
        EventBus::new(),
        Arc::new(Default::default),
        "main",
        layout.clone(),
    );
    std::fs::create_dir_all(&layout.cache)?;
    std::fs::write(
        layout.library_file(),
        serde_json::to_string(&LibraryCache {
            games: vec![ExtensionGameRecord {
                app_name: "smw".into(),
                title: "SMW".into(),
                ..Default::default()
            }],
        })?,
    )?;
    irori_core::Store::init(adapter.as_ref()).await?;
    assert_eq!(
        adapter.owned_app_name("ext.community.romm:smw").as_deref(),
        Some("smw")
    );
    assert!(adapter.remove_owned("smw").await?);
    assert_eq!(adapter.owned_app_name("smw"), None);
    Ok(())
}

#[tokio::test]
async fn store_trait_wires_rom_install_emulator_launch_and_single_file_uninstall() -> Result<()> {
    use irori_core::{
        InstallPlatform, InstallRequest, LaunchPlan, Outcome, RemoveArgs, Store as _,
    };
    use irori_settings_schema::{LaunchRequest, OpContext};
    use serde_json::{Value, json};

    let bin = irori_helper_ipc::bin_locate::find_workspace_binary(
        "irori-ext-host",
        option_env!("CARGO_BIN_EXE_irori-ext-host"),
    )
    .expect("build `-p irori-ext-host` before running store-extension integration tests");

    let tmp = tempfile::tempdir()?;
    let paths = Arc::new(Paths::under(&tmp.path().join("irori")));
    let roms_dir = tmp.path().join("user_roms");
    std::fs::create_dir_all(&roms_dir)?;
    std::fs::write(roms_dir.join("keep_me.sfc"), b"sibling-rom")?;

    let payload = b"CHRONO-TRIGGER-ROM-BYTES".to_vec();
    let expected_sha = irori_extensions::sha256_hex(&payload);
    let srv = TestServer::start({
        let payload = payload.clone();
        move |req| {
            if req.path == "/ct.sfc" {
                Resp {
                    status: 200,
                    body: payload.clone(),
                    ..Default::default()
                }
            } else {
                Resp::status(404)
            }
        }
    });
    let origin = srv.base();

    let host_caps = Arc::new(HostCapabilities::from_paths(&paths));
    let grant = host_caps.files().issue_grant(
        "community.romstore",
        &roms_dir,
        &FilePickPermission {
            id: "roms".into(),
            purpose: "roms".into(),
            kind: FilePickKind::Folder,
            access: FileAccess::ReadWrite,
            grant: FileGrantTarget::SelfOnly,
        },
    )?;
    host_caps.set_settings_resolver(Arc::new({
        let origin = origin.clone();
        move |_| {
            std::collections::BTreeMap::from([("server".into(), Value::String(origin.clone()))])
        }
    }));

    let dl_plan = json!({
        "version": "1.0",
        "files": [],
        "remove": [],
        "rom": {
            "url": format!("{origin}/ct.sfc"),
            "filename": "ct.sfc",
            "sha256": expected_sha,
            "size_bytes": payload.len(),
            "handle_id": grant.id,
        }
    });
    let launch_plan = json!({
        "kind": "emulator",
        "emulator_id": "snes9x",
        "profile_id": "default",
        "handle_id": grant.id,
        "rom_path": "ct.sfc",
    });
    let bundle_js = format!(
        r#"
        irori.on("store.download_plan", () => ({dl_plan}));
        irori.on("store.launch_plan", () => ({launch_plan}));
        "#
    );

    let ext_host = Arc::new(ExtHostManager::with_binary_path(bin));
    ext_host.set_host_capabilities(Arc::clone(&host_caps));
    let manifest: ExtensionManifest = serde_json::from_value(json!({
        "manifest_version": 1, "id": "community.romstore", "name": "RomStore", "version": "1.0.0",
        "api_version": "1", "entry": "index.js",
        "permissions": { "store_adapter": true, "network": { "local_origins_from": ["server"] } }
    }))?;
    let sctx = ExtensionStoreContext::new(
        manifest,
        bundle_js,
        tmp.path().to_path_buf(),
        Arc::clone(&ext_host),
        Arc::clone(&host_caps),
        Arc::clone(&paths),
        None,
    )?
    .with_emulator_resolver(|emu, _prof, rom| {
        Ok(LaunchPlan {
            command: irori_core::cmd_spec::CommandSpec::new(emu)
                .arg(rom.to_string_lossy().as_ref()),
            track_wineserver: false,
            watch: None,
        })
    });
    let layout = StoreLayout::new(
        paths.store_config_dir(&sctx.runner),
        paths.store_cache_dir(&sctx.runner),
    );
    let adapter = ExtensionStoreAdapter::with_layout(
        sctx,
        EventBus::new(),
        Arc::new(Default::default),
        "main",
        layout.clone(),
    );
    std::fs::create_dir_all(&layout.cache)?;
    std::fs::write(
        layout.library_file(),
        serde_json::to_string(&LibraryCache {
            games: vec![ExtensionGameRecord {
                app_name: "ct".into(),
                title: "Chrono Trigger".into(),
                ..Default::default()
            }],
        })?,
    )?;
    adapter.init().await?;

    // 1. Store::install downloads the ROM into the granted handle.
    let outcome = adapter
        .install(
            "ct",
            &InstallRequest {
                path: tmp.path().join("games"),
                platform: InstallPlatform::Linux,
                ..Default::default()
            },
            OpContext::detached(),
        )
        .await?;
    assert!(matches!(outcome, Outcome::Done));
    assert_eq!(std::fs::read(roms_dir.join("ct.sfc"))?, payload);

    // 2. Store::launch dispatches ExtensionLaunchSpec::Emulator through EmulatorLaunchResolver.
    let launch_req = LaunchRequest {
        settings: irori_settings_schema::GameSettings::default(),
        environment: irori_core::LaunchEnvironment {
            without_wine: true,
            ..Default::default()
        },
        option: None,
        extra_args: Vec::new(),
        offline: true,
        skip_version_check: true,
        log_file: tmp.path().join("launch.log"),
    };
    let plan = adapter
        .launch("ct", &launch_req, OpContext::detached())
        .await?;
    assert_eq!(plan.command.program, std::path::Path::new("snes9x"));
    assert!(
        plan.command
            .args
            .iter()
            .any(|a| a.to_string_lossy().ends_with("ct.sfc"))
    );

    // 3. Store::uninstall deletes ONLY ct.sfc and preserves keep_me.sfc!
    adapter
        .uninstall(
            "ct",
            RemoveArgs {
                delete_files: true,
                ..Default::default()
            },
        )
        .await?;
    assert!(!roms_dir.join("ct.sfc").exists());
    assert!(roms_dir.join("keep_me.sfc").is_file());

    // 4. Launching after ROM removal reports missing_rom.
    let err = adapter
        .launch("ct", &launch_req, OpContext::detached())
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("missing_rom"),
        "unexpected: {err:#}"
    );

    ext_host.shutdown().await;
    Ok(())
}
