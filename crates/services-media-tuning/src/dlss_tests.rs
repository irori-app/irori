use std::path::{Path, PathBuf};
use std::sync::Arc;

use irori_core::{CancellationToken, GameId, GameInfo, InstallPlatform, InstalledInfo, Runner};
use irori_reshade::optiscaler::{GpuDriverMode, OptiscalerChannel, OptiscalerConfig, ProxyDll};
use irori_reshade::{DlssSlotSelection, GraphicsMod, NgxDllKind};
use irori_services::Backend;
use irori_settings_schema::{DynStore, GameSettings};

use crate::{MediaTuningServiceExt as _, OptiscalerInstallParams};

fn build_pe_dll(version: Option<(u16, u16, u16, u16)>, tag: &[u8]) -> Vec<u8> {
    let optional_size: usize = 240;
    let pe_at = 0x80usize;
    let headers_end = pe_at + 24 + optional_size + 40;
    let raw_offset = headers_end.next_multiple_of(0x200);
    let section_rva = 0x1000u32;

    let mut section = Vec::new();
    let mut rsrc_dir: Option<(u32, u32)> = None;
    if let Some((maj, min, bld, rev)) = version {
        let mut rsrc = vec![0u8; 24 + 24 + 24 + 16 + 68];
        rsrc[14..16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[16..20].copy_from_slice(&16u32.to_le_bytes());
        rsrc[20..24].copy_from_slice(&(0x8000_0000u32 | 24).to_le_bytes());
        rsrc[24 + 14..24 + 16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[24 + 16..24 + 20].copy_from_slice(&1u32.to_le_bytes());
        rsrc[24 + 20..24 + 24].copy_from_slice(&(0x8000_0000u32 | 48).to_le_bytes());
        rsrc[48 + 14..48 + 16].copy_from_slice(&1u16.to_le_bytes());
        rsrc[48 + 16..48 + 20].copy_from_slice(&0x0409u32.to_le_bytes());
        rsrc[48 + 20..48 + 24].copy_from_slice(&72u32.to_le_bytes());
        let payload_rva = section_rva + 88;
        rsrc[72..76].copy_from_slice(&payload_rva.to_le_bytes());
        rsrc[76..80].copy_from_slice(&68u32.to_le_bytes());
        let ffi = 88 + 16;
        rsrc[ffi..ffi + 4].copy_from_slice(&0xfeef_04bdu32.to_le_bytes());
        let ms = (u32::from(maj) << 16) | u32::from(min);
        let ls = (u32::from(bld) << 16) | u32::from(rev);
        rsrc[ffi + 8..ffi + 12].copy_from_slice(&ms.to_le_bytes());
        rsrc[ffi + 12..ffi + 16].copy_from_slice(&ls.to_le_bytes());
        rsrc_dir = Some((section_rva, rsrc.len() as u32));
        section.extend_from_slice(&rsrc);
    }
    section.extend_from_slice(tag);
    let raw_size = section.len().max(0x200).next_multiple_of(0x200);
    section.resize(raw_size, 0);

    let mut out = vec![0u8; raw_offset];
    out[..2].copy_from_slice(b"MZ");
    out[0x3c..0x40].copy_from_slice(&(pe_at as u32).to_le_bytes());
    out[pe_at..pe_at + 4].copy_from_slice(b"PE\0\0");
    out[pe_at + 4..pe_at + 6].copy_from_slice(&0x8664u16.to_le_bytes());
    out[pe_at + 6..pe_at + 8].copy_from_slice(&1u16.to_le_bytes());
    out[pe_at + 20..pe_at + 22].copy_from_slice(&(optional_size as u16).to_le_bytes());
    out[pe_at + 22..pe_at + 24].copy_from_slice(&0x2022u16.to_le_bytes());
    let opt = pe_at + 24;
    out[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    out[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
    if let Some((rva, size)) = rsrc_dir {
        let at = opt + 112 + 2 * 8;
        out[at..at + 4].copy_from_slice(&rva.to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
    }
    let sec = opt + optional_size;
    out[sec..sec + 6].copy_from_slice(b".rsrc\0");
    out[sec + 8..sec + 12].copy_from_slice(&(raw_size as u32).to_le_bytes());
    out[sec + 12..sec + 16].copy_from_slice(&section_rva.to_le_bytes());
    out[sec + 16..sec + 20].copy_from_slice(&(raw_size as u32).to_le_bytes());
    out[sec + 20..sec + 24].copy_from_slice(&(raw_offset as u32).to_le_bytes());
    out.extend_from_slice(&section);
    out
}

fn build_dx12_exe() -> Vec<u8> {
    let optional_size: usize = 240;
    let pe_at = 0x80usize;
    let headers_end = pe_at + 24 + optional_size + 40;
    let raw_offset = headers_end.next_multiple_of(0x200);
    let section_rva = 0x1000u32;
    let desc_size = 40usize;
    let mut section = vec![0u8; desc_size];
    let name_rva = section_rva + desc_size as u32;
    section[12..16].copy_from_slice(&name_rva.to_le_bytes());
    section.extend_from_slice(b"d3d12.dll\0");
    let raw_size = section.len().next_multiple_of(0x200);
    section.resize(raw_size, 0);

    let mut out = vec![0u8; raw_offset];
    out[..2].copy_from_slice(b"MZ");
    out[0x3c..0x40].copy_from_slice(&(pe_at as u32).to_le_bytes());
    out[pe_at..pe_at + 4].copy_from_slice(b"PE\0\0");
    out[pe_at + 4..pe_at + 6].copy_from_slice(&0x8664u16.to_le_bytes());
    out[pe_at + 6..pe_at + 8].copy_from_slice(&1u16.to_le_bytes());
    out[pe_at + 20..pe_at + 22].copy_from_slice(&(optional_size as u16).to_le_bytes());
    out[pe_at + 22..pe_at + 24].copy_from_slice(&0x0022u16.to_le_bytes());
    let opt = pe_at + 24;
    out[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
    out[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
    let at = opt + 112 + 8;
    out[at..at + 4].copy_from_slice(&section_rva.to_le_bytes());
    out[at + 4..at + 8].copy_from_slice(&(desc_size as u32).to_le_bytes());
    let sec = opt + optional_size;
    out[sec..sec + 6].copy_from_slice(b".idata");
    out[sec + 8..sec + 12].copy_from_slice(&(raw_size as u32).to_le_bytes());
    out[sec + 12..sec + 16].copy_from_slice(&section_rva.to_le_bytes());
    out[sec + 16..sec + 20].copy_from_slice(&(raw_size as u32).to_le_bytes());
    out[sec + 20..sec + 24].copy_from_slice(&(raw_offset as u32).to_le_bytes());
    out.extend_from_slice(&section);
    out
}

struct StubStore {
    games: Vec<Arc<GameInfo>>,
}

#[irori_core::async_trait]
impl irori_core::Store<GameSettings> for StubStore {
    fn runner(&self) -> Runner {
        Runner::Legendary
    }
    async fn init(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn is_logged_in(&self) -> bool {
        true
    }
    fn user(&self) -> Option<irori_core::UserInfo> {
        None
    }
    fn login_flow(&self) -> irori_core::LoginFlow {
        irori_core::LoginFlow::None
    }
    async fn login(&self, _: &str) -> anyhow::Result<irori_core::UserInfo> {
        anyhow::bail!("unused")
    }
    async fn logout(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn refresh(&self, _: bool) -> anyhow::Result<()> {
        Ok(())
    }
    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.games.clone()
    }
    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.games.iter().find(|g| g.app_name == app_name).cloned()
    }
    async fn extra_info(&self, _: &str) -> anyhow::Result<irori_core::ExtraInfo> {
        anyhow::bail!("unused")
    }
    async fn install_info(
        &self,
        _: &str,
        _: InstallPlatform,
        _: &irori_core::InstallInfoQuery,
    ) -> anyhow::Result<irori_core::InstallInfo> {
        anyhow::bail!("unused")
    }
    async fn updatable_games(&self) -> anyhow::Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn install(
        &self,
        _: &str,
        _: &irori_core::InstallRequest,
        _: irori_core::OpContext<GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn update(
        &self,
        _: &str,
        _: &irori_core::UpdateRequest,
        _: irori_core::OpContext<GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn repair(
        &self,
        _: &str,
        _: irori_core::OpContext<GameSettings>,
    ) -> anyhow::Result<irori_core::Outcome> {
        anyhow::bail!("unused")
    }
    async fn uninstall(&self, _: &str, _: irori_core::RemoveArgs) -> anyhow::Result<()> {
        Ok(())
    }
    async fn import(&self, _: &str, _: &Path, _: InstallPlatform) -> anyhow::Result<()> {
        Ok(())
    }
    async fn set_install_path(&self, _: &str, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
    async fn launch(
        &self,
        _: &str,
        _: &irori_core::LaunchRequest<GameSettings>,
        _: irori_core::OpContext<GameSettings>,
    ) -> anyhow::Result<irori_core::LaunchPlan> {
        anyhow::bail!("unused")
    }
}

fn win_game(app_name: &str, title: &str, install_path: &Path, is_dlc: bool) -> Arc<GameInfo> {
    Arc::new(
        GameInfo {
            app_name: app_name.into(),
            title: title.into(),
            runner: Some(Runner::Legendary),
            is_installed: true,
            is_dlc,
            install: Some(InstalledInfo {
                install_path: install_path.display().to_string(),
                executable: "Game.exe".into(),
                platform: InstallPlatform::Windows,
                ..Default::default()
            }),
            ..Default::default()
        }
        .finalize(),
    )
}

fn write_file(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn write_stored_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, data) in entries {
        let local_off = out.len() as u32;
        let name_b = name.as_bytes();
        let crc = crc32(data);
        let len = data.len() as u32;
        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_b);
        out.extend_from_slice(data);
        // Central directory entry
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(name_b.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_off.to_le_bytes());
        central.extend_from_slice(name_b);
    }
    let cd_off = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    std::fs::write(path, out).unwrap();
}

#[cfg(unix)]
#[test]
fn end_to_end_dlss_library_scan_concurrent_backup_and_offline_local_optiscaler() {
    crate::tests::isolate_paths();
    let work = tempfile::tempdir().unwrap();
    let game_a_dir = work.path().join("GameA");
    let game_b_dir = work.path().join("GameB");
    let dlc_dir = work.path().join("GameADlc");

    let shared_orig = build_pe_dll(Some((3, 5, 10, 0)), b"shared-orig-dlss");
    let custom_dlss5 = build_pe_dll(Some((5, 0, 1, 0)), b"custom-dlss5-nr");
    let agility_core = build_pe_dll(Some((1, 614, 1, 0)), b"agility-core");

    for g in [&game_a_dir, &game_b_dir] {
        write_file(&g.join("Game.exe"), &build_dx12_exe());
        write_file(&g.join("nvngx_dlss.dll"), &shared_orig);
    }
    write_file(&game_a_dir.join("D3D12/D3D12Core.dll"), &agility_core);
    // DLC folder must be filtered out of installed-game DLSS scan.
    write_file(
        &dlc_dir.join("nvngx_dlss.dll"),
        &build_pe_dll(Some((2, 0, 0, 0)), b"dlc"),
    );

    let id_a = GameId::new(Runner::Legendary, "game-a");
    let id_b = GameId::new(Runner::Legendary, "game-b");
    let store: DynStore = Arc::new(StubStore {
        games: vec![
            win_game("game-a", "Game A", &game_a_dir, false),
            win_game("game-b", "Game B", &game_b_dir, false),
            win_game("game-a-dlc", "Game A DLC", &dlc_dir, true),
        ],
    });
    let backend = Backend::start_for_tests(move |_, _| vec![store]).unwrap();
    let rt = backend.runtime();

    rt.block_on(async {
        assert!(
            backend
                .wait_until_stores_ready(std::time::Duration::from_secs(5))
                .await
        );
        backend.refresh_all(false).await;

        // 1. Scan installed games: finds Game A & Game B, skips DLC.
        let scanned = backend
            .scan_installed_games_for_dlss(CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(scanned.len(), 2);
        assert!(
            scanned
                .iter()
                .all(|s| s.game_id != GameId::new(Runner::Legendary, "game-a-dlc"))
        );

        // 2. Import custom DLSS 5 DLL into local library.
        let custom_src = work.path().join("downloads/nvngx_dlss.dll");
        write_file(&custom_src, &custom_dlss5);
        let entry = backend
            .import_dlss_dll(custom_src, "Local file".into())
            .await
            .unwrap();
        assert_eq!(entry.kind, NgxDllKind::Dlss);
        assert_eq!(entry.version.as_deref(), Some("5.0.1.0"));

        // 3. Swap Game A first, then run concurrent Game A remove + Game B swap
        //    under DLSS_STORE_LOCK so shared backup blob is never pruned mid-swap.
        let manifest_a = backend
            .apply_dlss_swap(
                &id_a,
                vec![DlssSlotSelection {
                    rel_path: PathBuf::from("nvngx_dlss.dll"),
                    library_id: entry.id.clone(),
                }],
                CancellationToken::new(),
            )
            .await
            .unwrap()
            .unwrap();
        let backups_a: &[irori_reshade::BackupRecord] = &manifest_a.backups;
        assert_eq!(backups_a.len(), 1);
        assert_eq!(backups_a[0].orig_version.as_deref(), Some("3.5.10.0"));

        let (rem_a, swap_b) = tokio::join!(
            backend.remove_dlss(&id_a),
            backend.apply_dlss_swap(
                &id_b,
                vec![DlssSlotSelection {
                    rel_path: PathBuf::from("nvngx_dlss.dll"),
                    library_id: entry.id.clone(),
                }],
                CancellationToken::new(),
            )
        );
        rem_a.unwrap();
        swap_b.unwrap();
        assert_eq!(
            std::fs::read(game_a_dir.join("nvngx_dlss.dll")).unwrap(),
            shared_orig
        );
        assert_eq!(
            std::fs::read(game_b_dir.join("nvngx_dlss.dll")).unwrap(),
            custom_dlss5
        );

        // Toggle Game B off -> restores original; remove Game B -> clean.
        backend.set_dlss_enabled(&id_b, false).await.unwrap();
        assert_eq!(
            std::fs::read(game_b_dir.join("nvngx_dlss.dll")).unwrap(),
            shared_orig
        );
        backend.set_dlss_enabled(&id_b, true).await.unwrap();
        assert_eq!(
            std::fs::read(game_b_dir.join("nvngx_dlss.dll")).unwrap(),
            custom_dlss5
        );
        backend.remove_dlss(&id_b).await.unwrap();
        assert_eq!(
            std::fs::read(game_b_dir.join("nvngx_dlss.dll")).unwrap(),
            shared_orig
        );

        // 4. Agility SDK probe works offline via optiscaler_local_status.
        let status = backend
            .optiscaler_local_status(&id_a, OptiscalerChannel::Stable, None)
            .await
            .unwrap();
        assert!(status.agility_sdk.detected);
        assert_eq!(status.agility_sdk.sdk_version.as_deref(), Some("1.614.1.0"));
        assert!(status.agility_conflict(ProxyDll::D3d12));
        assert!(!status.agility_conflict(ProxyDll::Dxgi));

        // 5. Local OptiScaler archive installs 100% offline in isolated mode even
        //    with MesaAuto + OptiPatcher + ANR FG enabled in config.
        let zip_path = work.path().join("OptiScaler_local.zip");
        let opti_dll = build_pe_dll(Some((0, 7, 9, 0)), b"opti");
        let fake_dll = build_pe_dll(None, b"fakenvapi");
        write_stored_zip(
            &zip_path,
            &[
                ("OptiScaler.dll", &opti_dll),
                ("OptiScaler.ini", b"[Menu]\r\nShortcutKey=auto\r\n"),
                ("nvapi64.dll", &fake_dll),
            ],
        );
        let manifest = backend
            .install_optiscaler(
                &id_a,
                OptiscalerInstallParams {
                    config: OptiscalerConfig {
                        gpu_driver: GpuDriverMode::MesaAuto,
                        proxy_dll: ProxyDll::Version,
                        enable_optipatcher: true,
                        enable_anr_fg: true,
                        ..Default::default()
                    },
                    chosen_exe: None,
                    overwrite_proxy: false,
                    local_archive: Some(zip_path),
                },
                Arc::new(|_| {}),
                Arc::new(|_| {}),
                CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(manifest.kind, GraphicsMod::Optiscaler);
        assert_eq!(manifest.source.as_ref().unwrap().id, "local");
        assert!(game_a_dir.join("version.dll").is_file());
        assert!(game_a_dir.join("nvapi64.dll").is_file());

        let post = backend
            .optiscaler_local_status(&id_a, OptiscalerChannel::Stable, None)
            .await
            .unwrap();
        assert!(post.is_local_archive());
        assert!(!post.optiscaler_update_available());

        // Clean up the OptiScaler manifest so sibling tests sharing `Paths::get()`
        // see a clean optiscaler journal root.
        backend.remove_optiscaler(&id_a).await.unwrap();
    });
}
