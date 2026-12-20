//! Shared diagnostic headlines, fix labels, action selection, execution, and
//! settings undo used by both the unified Diagnostics view ([`crate::log_viewer`])
//! and the crash notification toast.

use std::path::PathBuf;

use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{App, ClipboardItem, SharedString, Task, Window};
use irori_core::prefix_profiles::PROFILE_GAMING_ID;
use irori_core::process::CancellationToken;
use irori_core::{GameId, HostPlatform, InstallPlatform, Runner, WineInstallation, WineKind};
use irori_extras::anticheat::AntiCheatStatus;
use irori_services::troubleshoot::{
    Detail, Diagnosis, Finding, Fix, LaunchHint, MAP_COUNT_WANTED, map_count_commands,
    ptrace_scope_commands,
};
use serde_json::Value;

use crate::i18n::{t, t_args};
use crate::{Route, backend, navigate};

/// Saved per-game setting overrides from before a fix ran, so the user can
/// undo the change with one click.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Undo(Vec<(String, Option<Value>)>);

impl Undo {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The single primary action offered by a Diagnostics card or crash toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardAction {
    Fix(Fix),
    TryWine(WineInstallation),
    CopyCommand(String),
    BundledRedists(Vec<PathBuf>),
    None,
}

impl CardAction {
    pub fn is_none(&self) -> bool {
        matches!(self, CardAction::None)
    }
}

/// Whether Irori manages the Wine/Proton build for this game (never for Steam
/// Proton games, which Steam launches itself).
pub fn manages_wine(runner: Runner, platform: Option<InstallPlatform>, host: HostPlatform) -> bool {
    runner.manages_installs() && platform.is_some_and(|p| host.needs_wine(p))
}

/// Plain-language text for a [`LaunchHint`].
pub fn hint_text(hint: LaunchHint) -> SharedString {
    t(match hint {
        LaunchHint::MissingExecutable => "ui.diagnostics.hint.missing_executable",
        LaunchHint::WrongWineBuild => "ui.diagnostics.hint.wrong_wine",
        LaunchHint::WineserverMismatch => "ui.diagnostics.hint.wineserver_mismatch",
        LaunchHint::Direct3D12 => "ui.diagnostics.hint.direct3d12",
        LaunchHint::Wined3d => "ui.diagnostics.hint.wined3d",
        LaunchHint::EsyncLimit => "ui.diagnostics.hint.esync_limit",
        LaunchHint::AntiCheat => "ui.diagnostics.hint.anticheat",
        LaunchHint::MissingLibrary => "ui.diagnostics.hint.missing_library",
        LaunchHint::MissingNativeLibrary => "ui.diagnostics.hint.missing_native_library",
        LaunchHint::DotNet => "ui.diagnostics.hint.dotnet",
        LaunchHint::Vulkan => "ui.diagnostics.hint.vulkan",
        LaunchHint::BrokenPrefix => "ui.diagnostics.hint.broken_prefix",
        LaunchHint::PermissionDenied => "ui.diagnostics.hint.permission",
        LaunchHint::ProgramFailed => "ui.diagnostics.hint.program_failed",
        LaunchHint::MapCount => "ui.diagnostics.hint.map_count_low",
        LaunchHint::PtraceScope => "ui.diagnostics.hint.ptrace_scope_low",
        LaunchHint::Crash => "ui.diagnostics.hint.crash",
    })
}

/// Plain-language text for a [`Finding`], filling in any detected detail.
pub fn finding_text(f: &Finding) -> SharedString {
    match (&f.hint, &f.detail) {
        (LaunchHint::MissingLibrary, Some(Detail::Libraries { dlls, .. })) if !dlls.is_empty() => {
            t_args(
                "ui.diagnostics.hint.missing_dlls",
                &[("dlls", &dlls.join(", "))],
            )
        }
        (LaunchHint::MissingLibrary, Some(Detail::ProgramLibraries { dlls }))
            if !dlls.is_empty() =>
        {
            t_args(
                "ui.diagnostics.hint.program_libraries",
                &[("dlls", &dlls.join(", "))],
            )
        }
        (LaunchHint::DotNet, Some(Detail::DotNetProgram)) => {
            t("ui.diagnostics.hint.dotnet_program")
        }
        (LaunchHint::AntiCheat, Some(Detail::AntiCheat { names, status })) if !names.is_empty() => {
            let key = match status {
                AntiCheatStatus::Denied => "ui.diagnostics.hint.anticheat_denied",
                AntiCheatStatus::Broken => "ui.diagnostics.hint.anticheat_broken",
                _ => "ui.diagnostics.hint.anticheat_runtime",
            };
            t_args(key, &[("anticheat", &names.join(", "))])
        }
        (LaunchHint::Direct3D12, Some(Detail::ProgramGraphics { dll })) => {
            t_args("ui.diagnostics.hint.direct3d12_program", &[("dll", dll)])
        }
        (LaunchHint::Wined3d, Some(Detail::ProgramGraphics { dll })) => {
            t_args("ui.diagnostics.hint.wined3d_program", &[("dll", dll)])
        }
        (LaunchHint::EsyncLimit, Some(Detail::EsyncWithFsync)) => {
            t("ui.diagnostics.hint.esync_fsync")
        }
        (LaunchHint::MapCount, Some(Detail::MapCount { current })) => t_args(
            "ui.diagnostics.hint.map_count",
            &[
                ("current", &current.to_string()),
                ("wanted", &MAP_COUNT_WANTED.to_string()),
            ],
        ),
        (LaunchHint::PtraceScope, Some(Detail::PtraceScope { current })) => t_args(
            "ui.diagnostics.hint.ptrace_scope",
            &[("current", &current.to_string())],
        ),
        (LaunchHint::MissingNativeLibrary, Some(Detail::NativeLibraries { libs, .. }))
            if !libs.is_empty() =>
        {
            t_args(
                "ui.diagnostics.hint.missing_native_libs",
                &[("libs", &libs.join(", "))],
            )
        }
        _ => hint_text(f.hint),
    }
}

/// Concise headline for a [`Diagnosis`], falling back to a generic notice.
pub fn diagnosis_headline(diag: &Diagnosis) -> SharedString {
    match diag.findings.first() {
        Some(first) => finding_text(first),
        None => t("ui.diagnostics.found"),
    }
}

/// Single exhaustive label for every [`Fix`] variant.
pub fn fix_label(fix: &Fix) -> SharedString {
    match fix {
        Fix::Winetricks(verbs) => t_args(
            "ui.diagnostics.fix.winetricks",
            &[("verbs", &verbs.join(", "))],
        ),
        Fix::ApplyGamingProfile => t("ui.diagnostics.fix.apply_gaming_profile"),
        Fix::AntiCheatRuntimes => t("ui.diagnostics.fix.anticheat"),
        Fix::VerifyFiles => t("ui.diagnostics.fix.verify"),
        Fix::LaunchViaGogGalaxy => t("ui.diagnostics.fix.gog_galaxy"),
        Fix::ClearTargetExe => t("ui.diagnostics.fix.target_exe"),
        Fix::SteamRuntime => t("ui.diagnostics.fix.steam_runtime"),
        Fix::ProgramSettings => t("ui.diagnostics.fix.programs"),
        Fix::MapCount | Fix::PtraceScope(_) => t("ui.diagnostics.fix.copy_command"),
        Fix::EnableDxvk => t("ui.diagnostics.fix.dxvk"),
        Fix::EnableVkd3d => t("ui.diagnostics.fix.vkd3d"),
        Fix::UseFsync => t("ui.diagnostics.fix.fsync"),
        Fix::StopWineserver => t("ui.diagnostics.fix.wineserver"),
        Fix::VulkanDriver(_) | Fix::InstallProtontricks(_) | Fix::NativeLibraryCommand(_) => {
            t("ui.diagnostics.fix.copy_command")
        }
        Fix::OpenRedistUrl { label, .. } => {
            t_args("ui.diagnostics.fix.redist_url", &[("name", label)])
        }
    }
}

/// Terminal command associated with a manual-command [`Fix`], if any.
pub fn terminal_command(fix: &Fix) -> Option<String> {
    match fix {
        Fix::MapCount => Some(map_count_commands().join("\n")),
        Fix::PtraceScope(current) => Some(ptrace_scope_commands(*current).join("\n")),
        Fix::VulkanDriver(cmd) | Fix::InstallProtontricks(cmd) | Fix::NativeLibraryCommand(cmd) => {
            Some(cmd.clone())
        }
        _ => None,
    }
}

/// Label for a [`CardAction`]; `None` when no action button should be shown.
pub fn card_action_label(action: &CardAction) -> Option<SharedString> {
    match action {
        CardAction::Fix(fix) => Some(fix_label(fix)),
        CardAction::TryWine(wine) => Some(t_args(
            "ui.diagnostics.fix.try_wine",
            &[("name", &wine.name)],
        )),
        CardAction::CopyCommand(_) => Some(t("ui.diagnostics.fix.copy_command")),
        CardAction::BundledRedists(paths) => Some(if paths.len() == 1 {
            t("ui.diagnostics.fix.bundled_redists_one")
        } else {
            t_args(
                "ui.diagnostics.fix.bundled_redists",
                &[("count", &paths.len().to_string())],
            )
        }),
        CardAction::None => None,
    }
}

/// Pick the single best action for the Diagnostics card:
/// 1. First untried auto-applicable fix from [`Diagnosis::primary_auto_fix`]
/// 2. Any pending bundled redistributables when no auto fix applies
/// 3. First terminal command fix (e.g. `sudo` sysctl / Vulkan / protontricks)
/// 4. First remaining manual fix (e.g. `ProgramSettings`)
/// 5. Best alternative Wine/Proton build when available
/// 6. None (explanation only)
pub fn card_action(
    diag: &Diagnosis,
    alt_wine: Option<&WineInstallation>,
    pending_bundled: &[PathBuf],
) -> CardAction {
    if let Some(fix) = diag.primary_auto_fix() {
        return CardAction::Fix(fix.clone());
    }
    if !pending_bundled.is_empty() {
        return CardAction::BundledRedists(pending_bundled.to_vec());
    }
    if let Some(cmd) = diag.fixes.iter().find_map(|o| terminal_command(&o.fix)) {
        return CardAction::CopyCommand(cmd);
    }
    if let Some(offered) = diag.fixes.first() {
        return CardAction::Fix(offered.fix.clone());
    }
    if let Some(wine) = alt_wine {
        return CardAction::TryWine(wine.clone());
    }
    CardAction::None
}

/// Pick the best installed alternative Wine/Proton build different from
/// `current_bin`: newest GE-Proton first, then newest Proton, then any other.
pub fn best_alternative_wine(
    found: &[WineInstallation],
    current_bin: &str,
) -> Option<WineInstallation> {
    let mut candidates: Vec<&WineInstallation> = found
        .iter()
        .filter(|w| !w.bin.is_empty() && w.bin != current_bin)
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let rank = |w: &WineInstallation| -> u8 {
        let lower = w.name.to_ascii_lowercase();
        if lower.contains("ge-proton") || lower.contains("proton-ge") {
            0
        } else if w.kind == WineKind::Proton {
            1
        } else {
            2
        }
    };
    candidates.sort_by(|a, b| {
        rank(a)
            .cmp(&rank(b))
            .then_with(|| irori_runtime::discovery::version_cmp(&b.name, &a.name))
    });
    candidates.first().map(|w| (*w).clone())
}

fn capture_undo(id: &GameId, keys: &[&str], cx: &App) -> Undo {
    let overrides = backend(cx).settings.overrides(id);
    let saved = keys
        .iter()
        .map(|k| ((*k).to_string(), overrides.0.get(*k).cloned()))
        .collect();
    Undo(saved)
}

/// Restore per-game settings saved in `undo`.
pub fn undo(id: &GameId, undo: Undo, cx: &mut App) {
    let settings = &backend(cx).settings;
    for (key, prev) in undo.0 {
        settings.set_game_value(id, &key, prev);
    }
}

/// Show a transient Gmail-style "Fixed · Undo" notification after a fix runs.
pub fn push_undo_toast(id: GameId, saved: Undo, window: &mut Window, cx: &mut App) {
    if saved.is_empty() {
        return;
    }
    crate::toast::Toast::success(t("ui.diagnostics.fixed_toast"))
        .action(move |_, _, cx| {
            let id = id.clone();
            let saved = saved.clone();
            Button::new("diagnostics-toast-undo")
                .outline()
                .xsmall()
                .label(t("ui.diagnostics.undo"))
                .on_click(cx.listener(move |note, _, window, cx| {
                    cx.stop_propagation();
                    undo(&id, saved.clone(), cx);
                    note.dismiss(window, cx);
                    crate::toast::Toast::info(t("ui.diagnostics.undone_toast")).push(window, cx);
                }))
        })
        .push(window, cx);
}

/// Execute `action` for `id`, marking any [`Fix`] as tried, relaunching the
/// game when the action is meant to retry, and returning any [`Undo`] snapshot
/// for settings-based fixes.
pub fn run_fix(
    id: GameId,
    action: CardAction,
    window: &mut Window,
    cx: &mut App,
) -> Task<anyhow::Result<Option<Undo>>> {
    let b = backend(cx);
    match action {
        CardAction::None => Task::ready(Ok(None)),
        CardAction::CopyCommand(cmd) => {
            cx.write_to_clipboard(ClipboardItem::new_string(cmd));
            crate::toast::Toast::success(t("ui.logs.command_copied")).push(window, cx);
            Task::ready(Ok(None))
        }
        CardAction::TryWine(wine) => {
            let saved = capture_undo(&id, &["wineVersion"], cx);
            if let Ok(value) = serde_json::to_value(&wine) {
                b.settings.set_game_value(&id, "wineVersion", Some(value));
            }
            b.clear_crash_diagnosis(&id);
            crate::hooks::play_game(id.clone(), window, cx);
            push_undo_toast(id, saved.clone(), window, cx);
            Task::ready(Ok(Some(saved)))
        }
        CardAction::BundledRedists(paths) => {
            let gid = id.clone();
            let handle = window.window_handle();
            let task = crate::run(cx, async move {
                b.install_bundled_redists(&gid, paths).await?;
                Ok(())
            });
            cx.spawn(async move |cx| {
                task.await?;
                let _ = handle.update(cx, |_, window, cx| {
                    backend(cx).clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id, window, cx);
                });
                Ok(None)
            })
        }
        CardAction::Fix(fix) => {
            b.mark_fix_tried(&id, &fix);
            if let Some(cmd) = terminal_command(&fix) {
                cx.write_to_clipboard(ClipboardItem::new_string(cmd));
                crate::toast::Toast::success(t("ui.logs.command_copied")).push(window, cx);
                return Task::ready(Ok(None));
            }
            match fix {
                Fix::ClearTargetExe => {
                    let saved = capture_undo(&id, &["targetExe"], cx);
                    b.settings.set_game_value(&id, "targetExe", None);
                    b.clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id.clone(), window, cx);
                    push_undo_toast(id, saved.clone(), window, cx);
                    Task::ready(Ok(Some(saved)))
                }
                Fix::LaunchViaGogGalaxy => {
                    let saved = capture_undo(&id, &["iroriGogLaunchMode"], cx);
                    b.settings.set_game_value(
                        &id,
                        "iroriGogLaunchMode",
                        Some(Value::String("galaxy".into())),
                    );
                    b.clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id.clone(), window, cx);
                    push_undo_toast(id, saved.clone(), window, cx);
                    Task::ready(Ok(Some(saved)))
                }
                Fix::AntiCheatRuntimes => {
                    let keys = ["eacRuntime", "battlEyeRuntime"];
                    let saved = capture_undo(&id, &keys, cx);
                    for key in keys {
                        b.settings.set_game_value(&id, key, Some(Value::Bool(true)));
                    }
                    b.clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id.clone(), window, cx);
                    push_undo_toast(id, saved.clone(), window, cx);
                    Task::ready(Ok(Some(saved)))
                }
                Fix::SteamRuntime => {
                    let saved = capture_undo(&id, &["steamRuntime"], cx);
                    b.settings.set_game_value(
                        &id,
                        "steamRuntime",
                        Some(Value::String("umu-scout".into())),
                    );
                    b.clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id.clone(), window, cx);
                    push_undo_toast(id, saved.clone(), window, cx);
                    Task::ready(Ok(Some(saved)))
                }
                Fix::EnableDxvk | Fix::EnableVkd3d | Fix::UseFsync => {
                    let pairs: &[(&str, bool)] = match fix {
                        Fix::EnableDxvk => &[("autoInstallDxvk", true)],
                        Fix::EnableVkd3d => &[("autoInstallVkd3d", true)],
                        _ => &[("enableEsync", false), ("enableFsync", true)],
                    };
                    let keys: Vec<&str> = pairs.iter().map(|(k, _)| *k).collect();
                    let saved = capture_undo(&id, &keys, cx);
                    for (key, value) in pairs {
                        b.settings
                            .set_game_value(&id, key, Some(Value::Bool(*value)));
                    }
                    b.clear_crash_diagnosis(&id);
                    crate::hooks::play_game(id.clone(), window, cx);
                    push_undo_toast(id, saved.clone(), window, cx);
                    Task::ready(Ok(Some(saved)))
                }
                Fix::OpenRedistUrl { url, .. } => {
                    if let Some(valid) = crate::web_url(url) {
                        cx.open_url(&valid);
                    }
                    Task::ready(Ok(None))
                }
                Fix::ProgramSettings => {
                    navigate(Route::GameSettings(id, "launch".into()), cx);
                    Task::ready(Ok(None))
                }
                Fix::VerifyFiles => {
                    let gid = id.clone();
                    let task = crate::run(cx, async move {
                        if !b.is_online() {
                            anyhow::bail!("{}", t("ui.diagnostics.fix.verify_offline"));
                        }
                        b.repair(&gid).await
                    });
                    cx.spawn(async move |_| {
                        task.await?;
                        Ok(None)
                    })
                }
                Fix::StopWineserver => {
                    let gid = id.clone();
                    let handle = window.window_handle();
                    let task = crate::run(cx, async move { b.stop_prefix_wineserver(&gid).await });
                    cx.spawn(async move |cx| {
                        task.await?;
                        let _ = handle.update(cx, |_, window, cx| {
                            backend(cx).clear_crash_diagnosis(&id);
                            crate::hooks::play_game(id, window, cx);
                        });
                        Ok(None)
                    })
                }
                Fix::ApplyGamingProfile => {
                    let gid = id.clone();
                    let handle = window.window_handle();
                    let task = crate::run(cx, async move {
                        let report = Box::pin(b.apply_prefix_profile(
                            &gid,
                            PROFILE_GAMING_ID,
                            CancellationToken::new(),
                        ))
                        .await?;
                        if report.has_failures() && report.installed_count() == 0 {
                            anyhow::bail!(
                                "Failed to install Gaming profile components: {}",
                                report.failed_verbs().join(", ")
                            );
                        }
                        Ok(())
                    });
                    cx.spawn(async move |cx| {
                        task.await?;
                        let _ = handle.update(cx, |_, window, cx| {
                            backend(cx).clear_crash_diagnosis(&id);
                            crate::hooks::play_game(id, window, cx);
                        });
                        Ok(None)
                    })
                }
                Fix::Winetricks(verbs) => {
                    let verb_list: Vec<String> = verbs.iter().map(|v| (*v).to_string()).collect();
                    let gid = id.clone();
                    let handle = window.window_handle();
                    let task =
                        crate::run(
                            cx,
                            async move { b.install_prefix_verbs(&gid, verb_list).await },
                        );
                    cx.spawn(async move |cx| {
                        task.await?;
                        let _ = handle.update(cx, |_, window, cx| {
                            backend(cx).clear_crash_diagnosis(&id);
                            crate::hooks::play_game(id, window, cx);
                        });
                        Ok(None)
                    })
                }
                Fix::MapCount
                | Fix::PtraceScope(_)
                | Fix::VulkanDriver(_)
                | Fix::InstallProtontricks(_)
                | Fix::NativeLibraryCommand(_) => Task::ready(Ok(None)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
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
        crate::i18n::register(crate::i18n::CATALOGS);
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
            Runner::Steam,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
        assert!(manages_wine(
            Runner::Gog,
            Some(InstallPlatform::Windows),
            HostPlatform::Linux,
        ));
        assert!(!manages_wine(
            Runner::Gog,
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
}
