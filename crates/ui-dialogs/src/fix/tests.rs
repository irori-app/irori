use irori_services::troubleshoot::OfferedFix;

use super::*;

fn wine(name: &str, bin: &str, kind: WineKind) -> WineInstallation {
    WineInstallation {
        name: name.into(),
        bin: bin.into(),
        kind,
        ..Default::default()
    }
}

#[test]
fn findings_and_fixes_have_non_empty_labels() {
    irori_ui::i18n::register(irori_ui::i18n::CATALOGS);
    let mk = |hint, detail| Finding {
        hint,
        evidence: Vec::new(),
        evidence_line: None,
        detail,
        confirmed: true,
        fixes: Vec::new(),
    };
    let dlls = mk(
        LaunchHint::MissingLibrary,
        Some(Detail::Libraries {
            dlls: vec!["msvcp140.dll".into()],
            installed: vec![],
        }),
    );
    assert!(finding_text(&dlls).contains("msvcp140.dll"));

    let maps = mk(
        LaunchHint::MapCount,
        Some(Detail::MapCount { current: 65_530 }),
    );
    assert!(finding_text(&maps).contains("65530"));

    let ptrace = mk(
        LaunchHint::PtraceScope,
        Some(Detail::PtraceScope { current: 2 }),
    );
    assert!(finding_text(&ptrace).contains('2'));

    let denied = mk(
        LaunchHint::AntiCheat,
        Some(Detail::AntiCheat {
            names: vec!["BattlEye".into()],
            status: AntiCheatStatus::Denied,
        }),
    );
    assert!(finding_text(&denied).contains("BattlEye"));

    let d3d12 = mk(
        LaunchHint::Direct3D12,
        Some(Detail::ProgramGraphics {
            dll: "d3d12.dll".into(),
        }),
    );
    assert!(finding_text(&d3d12).contains("d3d12.dll"));

    let plain = mk(LaunchHint::MissingLibrary, None);
    assert_eq!(finding_text(&plain), hint_text(LaunchHint::MissingLibrary));

    for fix in [
        Fix::Winetricks(vec!["vcrun2022"]),
        Fix::ApplyGamingProfile,
        Fix::AntiCheatRuntimes,
        Fix::VerifyFiles,
        Fix::LaunchViaGogGalaxy,
        Fix::ClearTargetExe,
        Fix::SteamRuntime,
        Fix::ProgramSettings,
        Fix::MapCount,
        Fix::PtraceScope(3),
        Fix::EnableDxvk,
        Fix::EnableVkd3d,
        Fix::UseFsync,
        Fix::StopWineserver,
        Fix::VulkanDriver("sudo pacman -S vulkan-radeon".into()),
        Fix::InstallProtontricks("sudo pacman -S protontricks".into()),
        Fix::NativeLibraryCommand("sudo pacman -S openal".into()),
        Fix::OpenRedistUrl {
            label: "Visual C++ Redistributable",
            url: "https://aka.ms/vs/17/release/vc_redist.x64.exe",
        },
    ] {
        assert!(!fix_label(&fix).is_empty(), "{fix:?}");
    }
}

#[test]
fn card_action_prioritizes_auto_then_bundled_then_command_then_wine() {
    let ge = wine("GE-Proton10-4", "/opt/ge10/proton", WineKind::Proton);

    let auto_diag = Diagnosis {
        fixes: vec![OfferedFix {
            fix: Fix::EnableDxvk,
            tried: false,
        }],
        ..Default::default()
    };
    assert_eq!(
        card_action(&auto_diag, Some(&ge), &[PathBuf::from("dxsetup.exe")]),
        CardAction::Fix(Fix::EnableDxvk)
    );

    let empty_diag = Diagnosis::default();
    assert_eq!(
        card_action(&empty_diag, Some(&ge), &[PathBuf::from("dxsetup.exe")]),
        CardAction::BundledRedists(vec![PathBuf::from("dxsetup.exe")])
    );

    let cmd_diag = Diagnosis {
        fixes: vec![OfferedFix {
            fix: Fix::VulkanDriver("sudo pacman -S vulkan-radeon".into()),
            tried: false,
        }],
        ..Default::default()
    };
    assert_eq!(
        card_action(&cmd_diag, Some(&ge), &[]),
        CardAction::CopyCommand("sudo pacman -S vulkan-radeon".into())
    );

    assert_eq!(
        card_action(&empty_diag, Some(&ge), &[]),
        CardAction::TryWine(ge)
    );
    assert_eq!(card_action(&empty_diag, None, &[]), CardAction::None);
}

#[test]
fn best_alternative_wine_prefers_newest_ge_proton_then_proton_then_other() {
    let list = vec![
        wine("Wine 9.0", "/usr/bin/wine", WineKind::Wine),
        wine("Proton 9.0", "/steam/proton9/proton", WineKind::Proton),
        wine("GE-Proton9-20", "/opt/ge9/proton", WineKind::Proton),
        wine("GE-Proton10-4", "/opt/ge10/proton", WineKind::Proton),
    ];
    assert_eq!(
        best_alternative_wine(&list, "/usr/bin/wine").map(|w| w.name),
        Some("GE-Proton10-4".into())
    );
    assert_eq!(
        best_alternative_wine(&list, "/opt/ge10/proton").map(|w| w.name),
        Some("GE-Proton9-20".into())
    );
    let no_ge = vec![
        wine("Wine 9.0", "/usr/bin/wine", WineKind::Wine),
        wine("Proton 9.0", "/steam/proton9/proton", WineKind::Proton),
    ];
    assert_eq!(
        best_alternative_wine(&no_ge, "/usr/bin/wine").map(|w| w.name),
        Some("Proton 9.0".into())
    );
    assert!(best_alternative_wine(&[no_ge[0].clone()], "/usr/bin/wine").is_none());
}

#[test]
fn steam_proton_games_do_not_offer_irori_wine_picker() {
    assert!(!manages_wine(
        &Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(manages_wine(
        &Runner::Gog,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(!manages_wine(
        &Runner::Gog,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux,
    ));
}

#[test]
fn undo_records_previous_present_and_absent_overrides() {
    let u = Undo(vec![
        ("autoInstallDxvk".into(), Some(Value::Bool(false))),
        ("targetExe".into(), None),
    ]);
    assert!(!u.is_empty());
    assert!(Undo::default().is_empty());
}
