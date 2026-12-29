use super::*;

fn touch(path: &Path, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn folder_preview_report_preserves_exo_local_cover_art() {
    let dir = tempfile::tempdir().unwrap();
    let exo = dir.path().join("eXoDOS");
    let xml = r#"<LaunchBox>
  <Game>
<Title>DOOM</Title>
<Platform>MS-DOS</Platform>
<ApplicationPath>eXo\eXoDOS\!dos\doom\DOOM (1993).bat</ApplicationPath>
  </Game>
</LaunchBox>"#;
    touch(&exo.join("Data/Platforms/MS-DOS.xml"), xml.as_bytes());
    touch(&exo.join("eXo/eXoDOS/!dos/doom/dosbox.conf"), b"[autoexec]");
    touch(&exo.join("eXo/eXoDOS/doom/DOOM.EXE"), b"MZ");
    touch(
        &exo.join("Images/MS-DOS/Box - Front/DOOM-01.png"),
        b"\x89PNG\r\n\x1a\n",
    );

    let store = EmulationStore::with_dirs(
        irori_core::EventBus::new(),
        Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default())),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    let port = new(store);
    let (entries, unrecognized) = port.scan_folder_preview_report(&exo);
    assert_eq!(unrecognized, 0);
    let (_, cover) = entries
        .iter()
        .find(|(e, _)| e.title == "DOOM")
        .expect("DOOM entry discovered in eXoDOS root");
    let url = cover
        .as_deref()
        .expect("eXoDOS local cover must be preserved across EmulationPort");
    assert!(
        url.starts_with("file://") && url.ends_with("DOOM-01.png"),
        "expected local file:// cover URL, got {url}"
    );
}

#[test]
fn map_romm_error_preserves_ui_typed_variants_and_passes_others_through() {
    let cases: Vec<(irori_emulation::RommError, RommError)> = vec![
        (
            irori_emulation::RommError::UntrustedCertificate {
                sha256: "AA:BB".into(),
            },
            RommError::UntrustedCertificate {
                sha256: "AA:BB".into(),
            },
        ),
        (
            irori_emulation::RommError::CertificateChanged {
                expected: "11:22".into(),
                actual: "33:44".into(),
            },
            RommError::CertificateChanged {
                expected: "11:22".into(),
                actual: "33:44".into(),
            },
        ),
        (
            irori_emulation::RommError::InsecureRemoteUrl,
            RommError::InsecureRemoteUrl,
        ),
        (
            irori_emulation::RommError::Unauthorized,
            RommError::Unauthorized,
        ),
        (irori_emulation::RommError::Forbidden, RommError::Forbidden),
    ];

    for (src, expected) in cases {
        let wrapped = anyhow::Error::new(src).context("connecting to RomM");
        let mapped = map_romm_error(wrapped);
        let found = mapped
            .chain()
            .find_map(|c| c.downcast_ref::<RommError>())
            .expect("mapped error must downcast to UI RommError");
        assert_eq!(found, &expected);
    }

    // Unmapped RommError variants preserve the full original error chain.
    let net_err = anyhow::Error::new(irori_emulation::RommError::Network("timed out".into()))
        .context("connecting");
    let passthrough = map_romm_error(net_err);
    assert!(passthrough.downcast_ref::<RommError>().is_none());
    let formatted = format!("{passthrough:#}");
    assert!(formatted.contains("connecting"));
    assert!(formatted.contains("timed out"));
}

#[test]
fn romm_platform_config_and_status_round_trip() {
    let cfg = RommPlatformConfig {
        platform_id: 42,
        slug: "snes".into(),
        name: "Super Nintendo".into(),
        rom_count: 120,
        enabled: true,
        system_id: Some("snes".into()),
        download_folder: Some("/roms/snes".into()),
        auto_extract: true,
    };
    let rt = from_platform_cfg(to_platform_cfg(cfg.clone()));
    assert_eq!(rt, cfg);

    let snap = irori_emulation::RommStatusSnapshot {
        connected: true,
        server_url: "https://romm.local".into(),
        username: "player".into(),
        pinned_cert_sha256: Some("AB:CD".into()),
        allow_insecure_remote: false,
        platforms: vec![to_platform_cfg(cfg.clone())],
        synced_games: 10,
        installed_games: 3,
        excluded_count: 1,
        last_synced_at: Some("2026-01-01T00:00:00Z".into()),
        last_error: Some("minor".into()),
        syncing: true,
        device_id: Some("dev-1".into()),
        device_name: "Deck".into(),
        pending_save_uploads: 2,
        save_sync_scope_error: false,
    };
    let mapped = from_romm_status(snap);
    assert!(mapped.connected);
    assert_eq!(mapped.server_url, "https://romm.local");
    assert_eq!(mapped.username, "player");
    assert_eq!(mapped.pinned_cert_sha256.as_deref(), Some("AB:CD"));
    assert!(!mapped.allow_insecure_remote);
    assert_eq!(mapped.platforms, vec![cfg]);
    assert_eq!(mapped.synced_games, 10);
    assert_eq!(mapped.installed_games, 3);
    assert_eq!(mapped.excluded_count, 1);
    assert_eq!(
        mapped.last_synced_at.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
    assert_eq!(mapped.last_error.as_deref(), Some("minor"));
    assert!(mapped.syncing);
}

#[tokio::test]
async fn emulation_port_scummvm_upsert_and_helpers_work_offline() {
    let dir = tempfile::tempdir().unwrap();
    let store = EmulationStore::with_dirs(
        irori_core::EventBus::new(),
        Arc::new(|| Arc::new(irori_settings_schema::AppSettings::default())),
        dir.path().join("config"),
        dir.path().join("cache"),
    );
    let port = new(store);

    assert!(!port.has_games());
    assert_eq!(
        irori_ui::store_ports::emulation::RETRO_SLOT,
        irori_emulation::retro::SLOT
    );
    assert!(port.scan_report().is_empty());
    assert_eq!(port.launchbox_status(), LaunchBoxStatus::Missing);
    assert!(!port.romm_status().connected);
    assert_eq!(port.parse_rom_title("Super Metroid (USA)"), "Super Metroid");
    assert!(!port.has_dos_program(dir.path()));

    let rom_dir = dir.path().join("snes");
    let rom_file = rom_dir.join("Super Metroid (USA).sfc");
    touch(&rom_file, b"ROMDATA");
    let preview = port.scan_folder_preview(&rom_dir);
    assert_eq!(preview.len(), 1);
    assert_eq!(preview[0].title, "Super Metroid");
    assert_eq!(preview[0].system, "snes");
    assert_eq!(preview[0].path, rom_file);
    let added = port
        .add_game(&rom_file, Some("snes"), Some("Super Metroid".into()))
        .await
        .unwrap();
    assert_eq!(added.runner, irori_core::Runner::Emulation);
    assert!(port.has_games());

    let login_json = port.retro_login_input("alice", "0123456789abcdef0123456789abcdef");
    assert!(login_json.contains("\"alice\""));

    let game_dir = dir.path().join("monkey");
    std::fs::create_dir_all(&game_dir).unwrap();
    touch(&game_dir.join("MONKEY.000"), b"data");
    let report = port
        .upsert_scummvm_entries(vec![ScummvmUpsertItem {
            title: "The Secret of Monkey Island".into(),
            tags: vec!["DOS".into()],
            stem: "monkey".into(),
            path: game_dir.clone(),
            meta: irori_ui::store_ports::emulation::ScummvmMeta {
                target: "monkey-vga".into(),
                from_config: true,
                game_id: Some("monkey".into()),
                engine_id: Some("scumm".into()),
                config_path: Some(dir.path().join("scummvm.ini")),
            },
        }])
        .await
        .unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.ids.len(), 1);
    assert!(port.has_games());
    assert_eq!(port.scummvm_targets().get("monkey-vga"), Some(&game_dir));
}
