use super::*;

#[test]
fn findings_say_what_the_checks_found() {
    crate::i18n::register();
    let finding = |hint, detail| Finding {
        hint,
        evidence: Vec::new(),
        evidence_line: None,
        detail,
        confirmed: true,
        fixes: Vec::new(),
    };
    let dlls = finding(
        LaunchHint::MissingLibrary,
        Some(Detail::Libraries {
            dlls: vec!["msvcp140.dll".into()],
            installed: vec![],
        }),
    );
    assert!(finding_text(&dlls).contains("msvcp140.dll"));
    let maps = finding(
        LaunchHint::MapCount,
        Some(Detail::MapCount { current: 65_530 }),
    );
    assert!(finding_text(&maps).contains("65530"));
    let ptrace = finding(
        LaunchHint::PtraceScope,
        Some(Detail::PtraceScope { current: 2 }),
    );
    assert!(finding_text(&ptrace).contains('2'));
    assert!(!hint_text(LaunchHint::PtraceScope).is_empty());
    let denied = finding(
        LaunchHint::AntiCheat,
        Some(Detail::AntiCheat {
            names: vec!["BattlEye".into()],
            status: AntiCheatStatus::Denied,
        }),
    );
    assert!(finding_text(&denied).contains("BattlEye"));
    let d3d12 = finding(
        LaunchHint::Direct3D12,
        Some(Detail::ProgramGraphics {
            dll: "d3d12.dll".into(),
        }),
    );
    assert!(finding_text(&d3d12).contains("d3d12.dll"));
    for hint in [
        LaunchHint::WineserverMismatch,
        LaunchHint::Direct3D12,
        LaunchHint::Wined3d,
        LaunchHint::EsyncLimit,
    ] {
        assert!(!hint_text(hint).is_empty());
    }
    // Without details, the cause's own text.
    let plain = finding(LaunchHint::MissingLibrary, None);
    assert_eq!(finding_text(&plain), hint_text(LaunchHint::MissingLibrary));
    // Every fix the diagnosis can offer has a label.
    for fix in [
        Fix::Winetricks(vec!["vcrun2022"]),
        Fix::ApplyGamingProfile,
        Fix::AntiCheatRuntimes,
        Fix::VerifyFiles,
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
        assert!(!LaunchProblem::fix_label(&fix).is_empty());
    }
}

#[test]
fn steam_proton_games_do_not_offer_irori_wine_picker() {
    use irori_core::{InstallPlatform, Runner};
    assert!(!crate::manages_wine(
        Runner::Steam,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(crate::manages_wine(
        Runner::Gog,
        Some(InstallPlatform::Windows),
        HostPlatform::Linux,
    ));
    assert!(!crate::manages_wine(
        Runner::Gog,
        Some(InstallPlatform::Linux),
        HostPlatform::Linux,
    ));
}
