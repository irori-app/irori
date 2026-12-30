//! First-launch prefix setup and prerequisite installers for [`EpicStore`].

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::{
    GameInfo, InstallPlatform, PrepareMode, PrepareReport, PrepareStepOutcome, WineLaunch,
    classify_installer_exit,
    cmd_spec::{CommandSpec, split_windows_args},
};
use irori_core_io::process::{self, ExecResult, RunOptions};
use irori_settings_schema::OpContext;

use crate::launch;
use crate::state::{InstalledGame, real_prefix};
use crate::ubisoft;

use super::{EA_INSTALLER, EpicStore, SETUP_MARKER, UBISOFT_INSTALLER};

/// Inputs to [`EpicStore::first_launch_setup`].
pub(crate) struct FirstLaunchInputs<'a> {
    pub(crate) game: &'a GameInfo,
    pub(crate) installed: &'a InstalledGame,
    pub(crate) env: &'a BTreeMap<String, String>,
    pub(crate) log: &'a Path,
    pub(crate) wine: Option<&'a WineLaunch>,
    pub(crate) mode: PrepareMode,
    pub(crate) step_timeout: Duration,
    pub(crate) ctx: &'a OpContext,
}

impl EpicStore {
    async fn run_windows(
        &self,
        setup: &FirstLaunchInputs<'_>,
        argv: Vec<String>,
        cwd: Option<&Path>,
    ) -> Result<(ExecResult, bool)> {
        anyhow::ensure!(
            setup.wine.is_some() || cfg!(windows),
            "Windows programs require Wine on this host"
        );
        let mut parts = setup
            .wine
            .map(launch::setup_exec_prefix)
            .unwrap_or_default();
        parts.extend(argv);
        let program = parts.remove(0);
        let mut spec = CommandSpec::new(program)
            .args(parts)
            .envs(setup.env.clone());
        if let Some(dir) = cwd {
            spec = spec.cwd(dir);
        }
        let opts = RunOptions::default()
            .cancel(setup.ctx.cancel.clone())
            .log_file(setup.log);
        process::run_with_timeout(&spec, opts, setup.step_timeout).await
    }

    /// Whether `app_name` still has first-launch Epic setup pending in `prefix`.
    pub(crate) async fn game_needs_prepare(&self, app_name: &str, prefix: Option<&Path>) -> bool {
        let Ok((game, installed)) = self.require_installed(app_name) else {
            return false;
        };
        if installed.install_platform() != InstallPlatform::Windows {
            return false;
        }
        let marker = prefix
            .map(|p| p.join(SETUP_MARKER))
            .unwrap_or_else(|| Path::new(&installed.install_path).join(SETUP_MARKER));
        let done: Vec<String> = tokio::fs::read(&marker)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if done.iter().any(|a| a == &game.app_name) {
            return false;
        }
        let has_prereq = installed
            .prereq
            .as_ref()
            .is_some_and(|p| !p.path.is_empty());
        let third_party = game.is_ea_managed || game.is_ubisoft_managed;
        has_prereq || third_party || prefix.is_some()
    }

    /// Epic's one-time prefix setup for a game: the launcher URL handler,
    /// the game's prerequisites, EA app / Ubisoft Connect, and the EOS
    /// overlay. Irori records done games in its own marker file inside the
    /// prefix only when every step succeeded and no interactive step was
    /// skipped.
    pub(crate) async fn first_launch_setup(
        &self,
        input: &FirstLaunchInputs<'_>,
    ) -> Result<PrepareReport> {
        let game = input.game;
        let installed = input.installed;
        let wine = input.wine;
        let ctx = input.ctx;
        let mut report = PrepareReport {
            steps: Vec::new(),
            log_file: Some(input.log.to_path_buf()),
        };
        let marker = wine
            .map(|w| w.prefix.join(SETUP_MARKER))
            .unwrap_or_else(|| Path::new(&installed.install_path).join(SETUP_MARKER));
        let mut done: Vec<String> = tokio::fs::read(&marker)
            .await
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        if done.iter().any(|a| a == &game.app_name) {
            return Ok(report);
        }
        (ctx.step)("Installing Epic dependencies");
        let reg = vec![
            "reg".to_string(),
            "add".to_string(),
            r"HKEY_CLASSES_ROOT\com.epicgames.launcher".to_string(),
            "/f".to_string(),
        ];
        if wine.is_some() {
            match self.run_windows(input, reg, None).await {
                Ok((r, false)) if r.aborted => bail!("aborted"),
                Ok((_, true)) => {
                    tracing::warn!("registering the Epic URL handler timed out");
                }
                Ok((r, false)) if classify_installer_exit(r.code).is_none() => {
                    tracing::warn!("registering the Epic URL handler: {}", r.error_summary());
                }
                Err(e) => tracing::warn!("registering the Epic URL handler: {e:#}"),
                Ok(_) => {}
            }
        }

        let skip_native_uac =
            cfg!(windows) && wine.is_none() && input.mode == PrepareMode::Background;
        let third_party = game.is_ea_managed || game.is_ubisoft_managed;
        if !third_party
            && !installed.install_path.is_empty()
            && let Some(p) = installed.prereq.as_ref().filter(|p| !p.path.is_empty())
        {
            let label = if p.name.is_empty() {
                "Epic prerequisites".to_string()
            } else {
                p.name.clone()
            };
            if skip_native_uac {
                report.push_interactive_skipped(
                    label,
                    "Windows prerequisite installer requires elevation and is skipped in background mode",
                );
            } else {
                (ctx.step)(&format!("Installing {label}"));
                let install_dir = Path::new(&installed.install_path);
                let exe = install_dir.join(p.path.replace('\\', "/"));
                let mut argv = vec![exe.to_string_lossy().into_owned()];
                argv.extend(split_windows_args(&p.args));
                match self.run_windows(input, argv, Some(install_dir)).await {
                    Ok((r, false)) if r.aborted => bail!("aborted"),
                    Ok((_, true)) => {
                        let reason =
                            format!("timed out after {} seconds", input.step_timeout.as_secs());
                        tracing::warn!("running prerequisites of {}: {reason}", game.app_name);
                        report.push(label, PrepareStepOutcome::Failed { reason });
                        return Ok(report);
                    }
                    Ok((r, false)) => {
                        if let Some(outcome) = classify_installer_exit(r.code) {
                            report.push(label, outcome);
                        } else {
                            let reason = r.error_summary();
                            tracing::warn!("running prerequisites of {}: {reason}", game.app_name);
                            report.push(label, PrepareStepOutcome::Failed { reason });
                            return Ok(report);
                        }
                    }
                    Err(e) => {
                        let reason = format!("{e:#}");
                        tracing::warn!("running prerequisites of {}: {reason}", game.app_name);
                        report.push(label, PrepareStepOutcome::Failed { reason });
                        return Ok(report);
                    }
                }
            }
        }

        if third_party && !self.setup_third_party_launcher(input, &mut report).await? {
            return Ok(report);
        }

        if let Some(pfx) = wine.and_then(|w| real_prefix(&w.prefix)) {
            if self.eos_overlay_status().await.installed {
                if !self.eos_overlay_is_enabled(&pfx).await.unwrap_or(false) {
                    tracing::info!("EOS Overlay: Enabling");
                    match self.eos_overlay_enable(&pfx).await {
                        Ok(()) => {
                            report.push("EOS Overlay", PrepareStepOutcome::Installed);
                        }
                        Err(e) => {
                            let reason = format!("{e:#}");
                            tracing::warn!("{reason}");
                            report.push("EOS Overlay", PrepareStepOutcome::Failed { reason });
                        }
                    }
                }
            } else {
                tracing::info!("EOS Overlay: Not Installed");
            }
        }

        if !report.has_failures() && !report.skipped_interactive() {
            done.push(game.app_name.clone());
            if let Ok(bytes) = serde_json::to_vec(&done) {
                let _ = tokio::fs::write(&marker, bytes).await;
            }
        }
        Ok(report)
    }

    async fn setup_third_party_launcher(
        &self,
        input: &FirstLaunchInputs<'_>,
        report: &mut PrepareReport,
    ) -> Result<bool> {
        let (installer, args, label): (_, &[&str], &str) = if input.game.is_ea_managed {
            (
                EA_INSTALLER,
                &["EAX_LAUNCH_CLIENT=0", "IGNORE_INSTALLED=1"],
                "EA app",
            )
        } else {
            (UBISOFT_INSTALLER, &["/S"], "Ubisoft Connect")
        };
        if input.game.is_ubisoft_managed {
            self.apply_ubisoft_wine_config(input.wine).await;
        }
        let already_installed = if input.game.is_ubisoft_managed {
            let wine_prefix = input.wine.map(|w| w.prefix.clone());
            Self::blocking(move || ubisoft::is_ubisoft_connect_installed(wine_prefix.as_deref()))
                .await
                .unwrap_or(false)
        } else {
            false
        };
        if already_installed {
            report.push(label, PrepareStepOutcome::AlreadyDone);
            return Ok(true);
        }
        if input.mode == PrepareMode::Background {
            report.push_interactive_skipped(
                label,
                "Third-party launcher setup is interactive and skipped in background mode",
            );
            return Ok(true);
        }
        let path = match self.ensure_redist(installer, input.ctx).await {
            Ok(path) => path,
            Err(e) => {
                let reason = format!("{e:#}");
                tracing::warn!("downloading {}: {reason}", installer.0);
                report.push(label, PrepareStepOutcome::Failed { reason });
                return Ok(false);
            }
        };
        (input.ctx.step)(&format!("Running {}", installer.0));
        let mut argv = vec![path.to_string_lossy().into_owned()];
        argv.extend(args.iter().map(|s| s.to_string()));
        match self.run_windows(input, argv, None).await {
            Ok((r, false)) if r.aborted => bail!("aborted"),
            Ok((_, true)) => {
                let reason = format!("timed out after {} seconds", input.step_timeout.as_secs());
                tracing::warn!("running {}: {reason}", installer.0);
                report.push(label, PrepareStepOutcome::Failed { reason });
                return Ok(false);
            }
            Ok((r, false)) => {
                if let Some(outcome) = classify_installer_exit(r.code) {
                    report.push(label, outcome);
                } else {
                    let reason = r.error_summary();
                    tracing::warn!("running {}: {reason}", installer.0);
                    report.push(label, PrepareStepOutcome::Failed { reason });
                    return Ok(false);
                }
            }
            Err(e) => {
                let reason = format!("{e:#}");
                tracing::warn!("running {}: {reason}", installer.0);
                report.push(label, PrepareStepOutcome::Failed { reason });
                return Ok(false);
            }
        }
        if input.game.is_ubisoft_managed {
            self.apply_ubisoft_wine_config(input.wine).await;
        }
        Ok(true)
    }

    async fn apply_ubisoft_wine_config(&self, wine: Option<&WineLaunch>) {
        let Some(wine) = wine else { return };
        let prefix = wine.prefix.clone();
        if let Err(e) = Self::blocking(move || ubisoft::prepare_ubisoft_wine_config(&prefix)).await
        {
            tracing::warn!("preparing Ubisoft Connect Wine config: {e:#}");
        }
    }
}
