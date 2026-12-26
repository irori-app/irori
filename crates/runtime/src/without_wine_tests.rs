use super::*;
use irori_core::{InstallPlatform, InstalledInfo};

fn game(install: &str, exe: &str) -> GameInfo {
    GameInfo {
        title: "Jedi Academy".into(),
        install: Some(InstalledInfo {
            install_path: install.into(),
            executable: exe.into(),
            platform: InstallPlatform::Windows,
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn the_program_is_the_setting_else_the_store_record() {
    let g = game("/games/JA", "GameData\\jasp.exe");
    let mut s = GameSettings::default();
    assert_eq!(
        launch_program(&s, &g),
        Some(PathBuf::from("/games/JA/GameData/jasp.exe"))
    );
    s.target_exe = "GameData/openjk_sp.x86_64".into();
    assert_eq!(
        launch_program(&s, &g),
        Some(PathBuf::from("/games/JA/GameData/openjk_sp.x86_64"))
    );
    s.target_exe = "/opt/openjk/openjk".into();
    assert_eq!(
        launch_program(&s, &g),
        Some(PathBuf::from("/opt/openjk/openjk"))
    );
    assert_eq!(
        launch_program(&GameSettings::default(), &game("", "")),
        None
    );
}

#[test]
fn only_native_or_forced_programs_skip_wine() {
    assert!(decide(false, ProgramKind::Native, None).unwrap());
    assert!(!decide(false, ProgramKind::Unknown, None).unwrap());
    assert!(!decide(false, ProgramKind::Windows, None).unwrap());
    assert!(decide(true, ProgramKind::Unknown, None).unwrap());
    let e = decide(true, ProgramKind::Windows, Some(Path::new("/g/jasp.exe"))).unwrap_err();
    assert!(e.to_string().contains("jasp.exe"));
}

#[test]
fn appimages_unpack_only_without_fuse() {
    let app = Path::new("/g/OpenJK-x86_64.AppImage");
    assert_eq!(
        appimage_env(Some(app), false),
        Some(("APPIMAGE_EXTRACT_AND_RUN".into(), "1".into()))
    );
    assert_eq!(appimage_env(Some(app), true), None);
    assert_eq!(appimage_env(Some(Path::new("/g/openjk")), false), None);
    assert_eq!(appimage_env(None, false), None);
}

#[cfg(unix)]
#[tokio::test]
async fn a_native_program_in_a_windows_build_starts_directly() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let native = dir.path().join("openjk");
    std::fs::write(&native, b"#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o644)).unwrap();
    std::fs::write(dir.path().join("jasp.exe"), b"MZ\x90\x00").unwrap();
    let g = game(&dir.path().display().to_string(), "jasp.exe");
    let mut s = GameSettings::default();
    assert!(!runs_without_wine(&s, &g).await.unwrap());
    s.target_exe = "openjk".into();
    assert!(runs_without_wine(&s, &g).await.unwrap());
    let mode = std::fs::metadata(&native).unwrap().permissions().mode();
    assert_ne!(mode & 0o111, 0, "made executable");
    // Forcing the Windows program out of Wine is refused.
    s.target_exe = String::new();
    s.no_wine = true;
    assert!(runs_without_wine(&s, &g).await.is_err());
}
