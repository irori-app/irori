use super::*;

#[test]
fn detects_bethesda_launchers_with_or_without_store_exe() {
    let cases: &[(&str, &str, &str)] = &[
        ("Morrowind Launcher.exe", "Morrowind.exe", "Morrowind"),
        ("OblivionLauncher.exe", "Oblivion.exe", "Oblivion"),
        ("FalloutLauncher.exe", "Fallout3.exe", "Fallout 3"),
        (
            "FalloutLauncherSteam.exe",
            "FalloutNV.exe",
            "Fallout New Vegas",
        ),
        ("SkyrimLauncher.exe", "TESV.exe", "Skyrim"),
        (
            "SkyrimSELauncher.exe",
            "SkyrimSE.exe",
            "Skyrim Special Edition",
        ),
        ("Fallout4Launcher.exe", "Fallout4.exe", "Fallout 4"),
    ];
    for &(launcher, direct, title) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let launcher_path = tmp.path().join(launcher);
        let direct_path = tmp.path().join(direct);
        std::fs::write(&launcher_path, b"MZ").unwrap();
        std::fs::write(&direct_path, b"MZ").unwrap();

        // With explicit store executable pointing at the launcher.
        let with_store = resolve_launcher_bypass(
            tmp.path(),
            Some(&launcher_path),
            InstallPlatform::Windows,
            title,
        );
        assert_eq!(
            with_store,
            Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: launcher.to_string(),
                direct_relative: direct.to_string(),
                direct_absolute: direct_path.clone(),
            }),
            "failed with store_exe for {title}"
        );

        // With empty/missing store_exe (Amazon/GOG before manifest read).
        let without_store =
            resolve_launcher_bypass(tmp.path(), None, InstallPlatform::Windows, title);
        assert_eq!(
            without_store,
            Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: launcher.to_string(),
                direct_relative: direct.to_string(),
                direct_absolute: direct_path.clone(),
            }),
            "failed without store_exe for {title}"
        );

        // Already pointing at the direct game executable -> no-op.
        let already_direct = resolve_launcher_bypass(
            tmp.path(),
            Some(&direct_path),
            InstallPlatform::Windows,
            title,
        );
        assert_eq!(
            already_direct, None,
            "must not bypass direct exe for {title}"
        );
    }
}

#[test]
fn preserves_on_disk_case_when_matching_case_insensitively() {
    let tmp = tempfile::tempdir().unwrap();
    let launcher = tmp.path().join("skyrimselauncher.exe");
    let direct = tmp.path().join("SkyrimSE.EXE");
    std::fs::write(&launcher, b"MZ").unwrap();
    std::fs::write(&direct, b"MZ").unwrap();

    let action = resolve_launcher_bypass(
        tmp.path(),
        Some(&launcher),
        InstallPlatform::Windows,
        "Skyrim",
    );
    assert_eq!(
        action,
        Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: "skyrimselauncher.exe".into(),
            direct_relative: "SkyrimSE.EXE".into(),
            direct_absolute: direct,
        })
    );
}

#[test]
fn resolves_cdpr_and_larian_direct_or_skip_flag_fallback() {
    // Cyberpunk 2077 with direct binary present.
    let cp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(cp.path().join("bin/x64")).unwrap();
    let red = cp.path().join("REDprelauncher.exe");
    let cp_exe = cp.path().join("bin/x64/Cyberpunk2077.exe");
    std::fs::write(&red, b"MZ").unwrap();
    std::fs::write(&cp_exe, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            cp.path(),
            Some(&red),
            InstallPlatform::Windows,
            "Cyberpunk 2077"
        ),
        Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: "REDprelauncher.exe".into(),
            direct_relative: "bin/x64/Cyberpunk2077.exe".into(),
            direct_absolute: cp_exe,
        })
    );

    // Cyberpunk 2077 when only REDprelauncher exists -> fallback `--launcher-skip`.
    let cp_flag = tempfile::tempdir().unwrap();
    let red_only = cp_flag.path().join("REDprelauncher.exe");
    std::fs::write(&red_only, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            cp_flag.path(),
            Some(&red_only),
            InstallPlatform::Windows,
            "Cyberpunk 2077"
        ),
        Some(LauncherBypassAction::SkipFlag {
            launcher_relative: "REDprelauncher.exe".into(),
            flag: "--launcher-skip",
        })
    );

    // Baldur's Gate 3 direct & fallback `--skip-launcher`.
    let bg3 = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(bg3.path().join("Launcher")).unwrap();
    std::fs::create_dir_all(bg3.path().join("bin")).unwrap();
    let lari = bg3.path().join("Launcher/LariLauncher.exe");
    let bg3_dx11 = bg3.path().join("bin/bg3_dx11.exe");
    std::fs::write(&lari, b"MZ").unwrap();
    std::fs::write(&bg3_dx11, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            bg3.path(),
            Some(&lari),
            InstallPlatform::Windows,
            "Baldur's Gate 3"
        ),
        Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: "Launcher/LariLauncher.exe".into(),
            direct_relative: "bin/bg3_dx11.exe".into(),
            direct_absolute: bg3_dx11,
        })
    );

    let bg3_only = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(bg3_only.path().join("Launcher")).unwrap();
    let lari_only = bg3_only.path().join("Launcher/LariLauncher.exe");
    std::fs::write(&lari_only, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            bg3_only.path(),
            Some(&lari_only),
            InstallPlatform::Windows,
            "Baldur's Gate 3"
        ),
        Some(LauncherBypassAction::SkipFlag {
            launcher_relative: "Launcher/LariLauncher.exe".into(),
            flag: "--skip-launcher",
        })
    );
}

#[test]
fn resolves_classic_rpg_launchers() {
    let cases = [
        ("nwlauncher.exe", "nwmain.exe", "Neverwinter Nights"),
        (
            "DAOriginsLauncher.exe",
            "bin_ship/daorigins.exe",
            "Dragon Age: Origins",
        ),
        ("GothicStarter.exe", "System/Gothic2.exe", "Gothic II"),
    ];
    for (launcher, direct, title) in cases {
        let tmp = tempfile::tempdir().unwrap();
        let l = tmp.path().join(launcher);
        let d = tmp.path().join(direct);
        if let Some(p) = d.parent() {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(&l, b"MZ").unwrap();
        std::fs::write(&d, b"MZ").unwrap();
        assert_eq!(
            resolve_launcher_bypass(tmp.path(), Some(&l), InstallPlatform::Windows, title),
            Some(LauncherBypassAction::DirectExecutable {
                launcher_relative: launcher.into(),
                direct_relative: direct.into(),
                direct_absolute: d,
            })
        );
    }
}

#[test]
fn generic_launcher_heuristic_and_guards() {
    // Stripped stem match (`ChronicleLauncher.exe` -> `Chronicle.exe`), ignoring editor/mod loader.
    let tmp = tempfile::tempdir().unwrap();
    let launcher = tmp.path().join("ChronicleLauncher.exe");
    let direct = tmp.path().join("Chronicle.exe");
    std::fs::write(&launcher, b"MZ").unwrap();
    std::fs::write(&direct, b"MZ").unwrap();
    std::fs::write(tmp.path().join("MapEditor.exe"), b"MZ").unwrap();
    std::fs::write(tmp.path().join("skse64_loader.exe"), b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            tmp.path(),
            Some(&launcher),
            InstallPlatform::Windows,
            "Chronicle"
        ),
        Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: "ChronicleLauncher.exe".into(),
            direct_relative: "Chronicle.exe".into(),
            direct_absolute: direct,
        })
    );

    // Unreal shipping binary beside generic `GameLauncher.exe`.
    let ue = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(ue.path().join("Binaries/Win64")).unwrap();
    let ue_launcher = ue.path().join("GameLauncher.exe");
    let ue_ship = ue.path().join("Binaries/Win64/Game-Win64-Shipping.exe");
    std::fs::write(&ue_launcher, b"MZ").unwrap();
    std::fs::write(&ue_ship, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            ue.path(),
            Some(&ue_launcher),
            InstallPlatform::Windows,
            "Game"
        ),
        Some(LauncherBypassAction::DirectExecutable {
            launcher_relative: "GameLauncher.exe".into(),
            direct_relative: "Binaries/Win64/Game-Win64-Shipping.exe".into(),
            direct_absolute: ue_ship,
        })
    );

    // Single-exe game returns None.
    let single = tempfile::tempdir().unwrap();
    let only = single.path().join("OnlyGame.exe");
    std::fs::write(&only, b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            single.path(),
            Some(&only),
            InstallPlatform::Windows,
            "OnlyGame"
        ),
        None
    );

    // Game whose own title contains "Launcher" is not generically redirected.
    let titled = tempfile::tempdir().unwrap();
    let rocket = titled.path().join("RocketLauncher.exe");
    std::fs::write(&rocket, b"MZ").unwrap();
    std::fs::write(titled.path().join("Helper.exe"), b"MZ").unwrap();
    assert_eq!(
        resolve_launcher_bypass(
            titled.path(),
            Some(&rocket),
            InstallPlatform::Windows,
            "Rocket Launcher"
        ),
        None
    );

    // Candidate outside install_dir is ignored.
    let outside = tempfile::tempdir().unwrap();
    let bad = vec![(outside.path().join("Morrowind.exe"), "Morrowind.exe".into())];
    assert_eq!(
        resolve_launcher_bypass_from_candidates(tmp.path(), None, &bad, "Morrowind"),
        None
    );
}

#[test]
fn classifies_mod_loaders_editors_launchers_and_direct_games() {
    assert_eq!(
        classify_executable_role("Morrowind.exe", true),
        ExecutableRole::DirectGame
    );
    assert_eq!(
        classify_executable_role("skse64_loader.exe", false),
        ExecutableRole::ModLoader
    );
    assert_eq!(
        classify_executable_role("openmw.exe", false),
        ExecutableRole::ModLoader
    );
    assert_eq!(
        classify_executable_role("TES Construction Set.exe", false),
        ExecutableRole::Editor
    );
    assert_eq!(
        classify_executable_role("CreationKit.exe", false),
        ExecutableRole::Editor
    );
    assert_eq!(
        classify_executable_role("Tools/WorldEdit.exe", false),
        ExecutableRole::Editor
    );
    assert_eq!(
        classify_executable_role("Morrowind Launcher.exe", false),
        ExecutableRole::SecondaryLauncher
    );
    assert_eq!(
        classify_executable_role("Binaries/Win64/Game-Win64-Shipping.exe", false),
        ExecutableRole::Other
    );
}

#[test]
fn append_skip_flag_is_idempotent() {
    assert_eq!(append_skip_flag("", "--launcher-skip"), "--launcher-skip");
    assert_eq!(
        append_skip_flag("-novid", "--launcher-skip"),
        "-novid --launcher-skip"
    );
    assert_eq!(
        append_skip_flag("-novid --launcher-skip -dx11", "--launcher-skip"),
        "-novid --launcher-skip -dx11"
    );
    assert_eq!(
        append_skip_flag("--LAUNCHER-SKIP", "--launcher-skip"),
        "--LAUNCHER-SKIP"
    );
}
