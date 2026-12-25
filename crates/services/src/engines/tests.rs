//! Unit tests for emulator status resolution and portable RetroArch core merging.

use std::path::PathBuf;

use irori_engines::{
    CatalogOrigin, Origin, ReleaseChannel, discovery::Installation, retroarch, state::CoreInstall,
};

use super::{EngineStatus, catalog_ops::with_own_cores};

#[test]
fn with_own_cores_prefers_portable_cores_and_marks_only_irori_cores_removable() {
    let Some(swan) = retroarch::core_file("swanstation") else {
        return;
    };
    let Some(mgba) = retroarch::core_file("mgba") else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let portable_cores = tmp.path().join("cores");
    std::fs::create_dir_all(&portable_cores).unwrap();
    let own_swan = portable_cores.join(&swan);
    std::fs::write(&own_swan, b"own").unwrap();

    let irori_swan = retroarch::cores_dir().join(&swan);
    let irori_mgba = retroarch::cores_dir().join(&mgba);
    let irori_cores = vec![
        (
            "swanstation".into(),
            CoreInstall {
                path: irori_swan,
                date: "2026-10-01".into(),
                size: 10,
            },
        ),
        (
            "mgba".into(),
            CoreInstall {
                path: irori_mgba.clone(),
                date: "2026-10-01".into(),
                size: 20,
            },
        ),
    ];
    let installs = vec![Installation {
        engine: "retroarch".into(),
        origin: Origin::Custom,
        version: None,
        program: tmp.path().join("retroarch.exe"),
        flatpak: None,
        dir: None,
        size: 0,
    }];
    let merged = with_own_cores(&irori_cores, &installs, Some("custom"));
    let status = EngineStatus {
        manifest: irori_engines::engine("retroarch").unwrap(),
        installations: installs,
        default: Some("custom".into()),
        cores: merged,
        managed_flatpak: None,
        origin: CatalogOrigin::Official,
        effective_channel: ReleaseChannel::Stable,
        channel_overridden: false,
        effective_track_only: false,
        external_portable: None,
        rollback_version: None,
        data_home: PathBuf::new(),
    };
    assert!(status.has_core("swanstation"));
    assert!(status.has_core("mgba"));
    assert!(!status.core_removable("swanstation"));
    assert!(status.core_removable("mgba"));
    let (_, swan_rec) = status
        .cores
        .iter()
        .find(|(id, _)| id == "swanstation")
        .unwrap();
    assert_eq!(swan_rec.path, own_swan);
    assert_eq!(swan_rec.size, 0);
}
