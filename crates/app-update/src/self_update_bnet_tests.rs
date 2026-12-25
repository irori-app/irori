//! Regression tests for bundling and updating `irori-bnet-gamelogin.exe`.

use super::tests::{tarball, write};
use super::*;

#[test]
fn tarball_and_windows_zip_upgrades_install_bnet_gamelogin_helper_and_roll_back() {
    let dir = tempfile::tempdir().unwrap();
    let linux_install = dir.path().join("linux-install");
    let linux_stage = dir.path().join("linux-stage");
    write(&linux_install.join("irori"), "old irori");
    let tar_archive = dir.path().join("update.tar.gz");
    std::fs::write(
        &tar_archive,
        tarball(&[
            ("Irori/irori", b"new irori"),
            ("Irori/irori-sign-in", b"new sign-in"),
            ("Irori/irori-bnet-gamelogin.exe", b"MZhelper"),
        ]),
    )
    .unwrap();

    let (swaps, installer) = unpack(
        &Layout::Tarball {
            dir: linux_install.clone(),
        },
        &tar_archive,
        &linux_stage,
    )
    .unwrap();
    assert!(installer.is_none());
    let targets: Vec<String> = swaps
        .iter()
        .map(|s| s.target.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(targets, vec!["irori", BNET_GAMELOGIN_HELPER]);

    apply(&swaps).unwrap();
    assert_eq!(
        std::fs::read(linux_install.join(BNET_GAMELOGIN_HELPER)).unwrap(),
        b"MZhelper"
    );
    roll_back(&swaps);
    assert_eq!(
        std::fs::read_to_string(linux_install.join("irori")).unwrap(),
        "old irori"
    );
    assert!(!linux_install.join(BNET_GAMELOGIN_HELPER).exists());

    // Windows portable / zip upgrades also install irori-bnet-gamelogin.exe when absent.
    let win_install = dir.path().join("win-install");
    let win_stage = dir.path().join("win-stage");
    write(&win_install.join("irori.exe"), "old exe");
    let zip_archive = dir.path().join("update.zip");
    {
        let file = std::fs::File::create(&zip_archive).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, data) in [
            ("Irori-portable/irori.exe", "new exe"),
            ("Irori-portable/irori-sign-in.exe", "new sign-in"),
            ("Irori-portable/irori-bnet-gamelogin.exe", "MZwinhelper"),
        ] {
            zip.start_file(name, options).unwrap();
            std::io::Write::write_all(&mut zip, data.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }
    let (win_swaps, _) = unpack(
        &Layout::WindowsPortable {
            dir: win_install.clone(),
        },
        &zip_archive,
        &win_stage,
    )
    .unwrap();
    let mut win_targets: Vec<String> = win_swaps
        .iter()
        .map(|s| s.target.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    win_targets.sort();
    assert_eq!(win_targets, vec![BNET_GAMELOGIN_HELPER, "irori.exe"]);
}
