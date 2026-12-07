//! Plain-language labels for troubleshooting findings and 1-click fixes.

use gpui_kit::SharedString;
use irori_extras::anticheat::AntiCheatStatus;
use irori_services::troubleshoot::{Detail, Finding, Fix, LaunchHint, MAP_COUNT_WANTED};
use irori_ui::i18n::{t, t_args};

pub(super) fn hint_text(hint: LaunchHint) -> SharedString {
    t(match hint {
        LaunchHint::MissingExecutable => "game.launch_problem.hint.missing_executable",
        LaunchHint::WrongWineBuild => "game.launch_problem.hint.wrong_wine",
        LaunchHint::WineserverMismatch => "game.launch_problem.hint.wineserver_mismatch",
        LaunchHint::Direct3D12 => "game.launch_problem.hint.direct3d12",
        LaunchHint::Wined3d => "game.launch_problem.hint.wined3d",
        LaunchHint::EsyncLimit => "game.launch_problem.hint.esync_limit",
        LaunchHint::AntiCheat => "game.launch_problem.hint.anticheat",
        LaunchHint::MissingLibrary => "game.launch_problem.hint.missing_library",
        LaunchHint::MissingNativeLibrary => "game.launch_problem.hint.missing_native_library",
        LaunchHint::DotNet => "game.launch_problem.hint.dotnet",
        LaunchHint::Vulkan => "game.launch_problem.hint.vulkan",
        LaunchHint::BrokenPrefix => "game.launch_problem.hint.broken_prefix",
        LaunchHint::PermissionDenied => "game.launch_problem.hint.permission",
        LaunchHint::ProgramFailed => "game.launch_problem.hint.program_failed",
        LaunchHint::MapCount => "game.launch_problem.hint.map_count_low",
        LaunchHint::PtraceScope => "game.launch_problem.hint.ptrace_scope_low",
        LaunchHint::Crash => "game.launch_problem.hint.crash",
    })
}

/// What a finding says, with what the checks found filled in.
pub(super) fn finding_text(f: &Finding) -> SharedString {
    match (&f.hint, &f.detail) {
        (LaunchHint::MissingLibrary, Some(Detail::Libraries { dlls, .. })) if !dlls.is_empty() => {
            t_args(
                "game.launch_problem.hint.missing_dlls",
                &[("dlls", &dlls.join(", "))],
            )
        }
        (LaunchHint::MissingLibrary, Some(Detail::ProgramLibraries { dlls })) => t_args(
            "game.launch_problem.hint.program_libraries",
            &[("dlls", &dlls.join(", "))],
        ),
        (LaunchHint::DotNet, Some(Detail::DotNetProgram)) => {
            t("game.launch_problem.hint.dotnet_program")
        }
        (LaunchHint::AntiCheat, Some(Detail::AntiCheat { names, status })) if !names.is_empty() => {
            let key = match status {
                AntiCheatStatus::Denied => "game.launch_problem.hint.anticheat_denied",
                AntiCheatStatus::Broken => "game.launch_problem.hint.anticheat_broken",
                _ => "game.launch_problem.hint.anticheat_runtime",
            };
            t_args(key, &[("anticheat", &names.join(", "))])
        }
        (LaunchHint::Direct3D12, Some(Detail::ProgramGraphics { dll })) => t_args(
            "game.launch_problem.hint.direct3d12_program",
            &[("dll", dll)],
        ),
        (LaunchHint::Wined3d, Some(Detail::ProgramGraphics { dll })) => {
            t_args("game.launch_problem.hint.wined3d_program", &[("dll", dll)])
        }
        (LaunchHint::EsyncLimit, Some(Detail::EsyncWithFsync)) => {
            t("game.launch_problem.hint.esync_fsync")
        }
        (LaunchHint::MapCount, Some(Detail::MapCount { current })) => t_args(
            "game.launch_problem.hint.map_count",
            &[
                ("current", &current.to_string()),
                ("wanted", &MAP_COUNT_WANTED.to_string()),
            ],
        ),
        (LaunchHint::PtraceScope, Some(Detail::PtraceScope { current })) => t_args(
            "game.launch_problem.hint.ptrace_scope",
            &[("current", &current.to_string())],
        ),
        (LaunchHint::MissingNativeLibrary, Some(Detail::NativeLibraries { libs, .. }))
            if !libs.is_empty() =>
        {
            t_args(
                "game.launch_problem.hint.missing_native_libs",
                &[("libs", &libs.join(", "))],
            )
        }
        _ => hint_text(f.hint),
    }
}

pub(super) fn fix_label(fix: &Fix) -> SharedString {
    match fix {
        Fix::Winetricks(verbs) => t_args(
            "game.launch_problem.fix.winetricks",
            &[("verbs", &verbs.join(", "))],
        ),
        Fix::ApplyGamingProfile => t("game.launch_problem.fix.apply_gaming_profile"),
        Fix::AntiCheatRuntimes => t("game.launch_problem.fix.anticheat"),
        Fix::VerifyFiles => t("game.launch_problem.fix.verify"),
        Fix::ClearTargetExe => t("game.launch_problem.fix.target_exe"),
        Fix::SteamRuntime => t("game.launch_problem.fix.steam_runtime"),
        Fix::ProgramSettings => t("game.launch_problem.fix.programs"),
        Fix::MapCount => t("game.launch_problem.fix.map_count"),
        Fix::PtraceScope(_) => t("game.launch_problem.fix.ptrace_scope"),
        Fix::EnableDxvk => t("game.launch_problem.fix.dxvk"),
        Fix::EnableVkd3d => t("game.launch_problem.fix.vkd3d"),
        Fix::UseFsync => t("game.launch_problem.fix.fsync"),
        Fix::StopWineserver => t("game.launch_problem.fix.wineserver"),
        Fix::VulkanDriver(_) => t("game.launch_problem.fix.vulkan_driver"),
        Fix::InstallProtontricks(_) => t("game.launch_problem.fix.protontricks"),
        Fix::NativeLibraryCommand(_) => t("game.launch_problem.fix.native_lib"),
        Fix::OpenRedistUrl { label, .. } => {
            t_args("game.launch_problem.fix.redist_url", &[("name", label)])
        }
    }
}
