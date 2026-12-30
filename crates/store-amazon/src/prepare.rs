//! First-launch SDK download and fuel.json post-install execution for [`AmazonStore`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use irori_core::{
    GameInfo, LaunchEnvironment, PrepareMode, PrepareReport, PrepareStepOutcome, WineLaunch,
    classify_installer_exit,
};
use irori_core_io::process::{self, RunOptions};
use irori_settings_schema::OpContext;

use crate::install::log_line;
use crate::launch::{self, launch_env, post_install_command};

use super::AmazonStore;

/// Inputs to [`AmazonStore::post_install_once`].
pub(super) struct PostInstallInputs<'a> {
    pub(super) game: &'a GameInfo,
    pub(super) install_dir: &'a Path,
    pub(super) fuel: &'a irori_amazon_api::fuel::Fuel,
    pub(super) wine: Option<&'a WineLaunch>,
    pub(super) environment: &'a LaunchEnvironment,
    pub(super) log_file: &'a Path,
    pub(super) mode: PrepareMode,
    pub(super) step_timeout: Duration,
    pub(super) ctx: &'a OpContext,
}

impl AmazonStore {
    /// Download the Amazon Games SDK the first time a game starts. Games that
    /// use it fail without it; the others do not care, so a failure is only
    /// logged.
    pub(super) async fn ensure_sdk(&self, ctx: &OpContext) -> Option<PathBuf> {
        let _guard = self.sdk_lock.lock().await;
        let marker = self.sdk_dir.join(".version");
        if marker.is_file() {
            return Some(self.sdk_dir.clone());
        }
        (ctx.step)("Downloading the Amazon Games SDK");
        let result = async {
            let (download, files) = irori_amazon_api::sdk::sdk_files(self.client()?).await?;
            let finished = irori_depot::download(
                &AmazonStore::download_client()?,
                irori_depot::Job {
                    root: &self.sdk_dir,
                    files: &files,
                    remove: &[],
                },
                &irori_depot::Options::default(),
                irori_depot::ignore_progress(),
                &ctx.cancel,
            )
            .await?;
            if finished == irori_depot::Finished::Done {
                tokio::fs::write(&marker, download.version_id).await?;
            }
            anyhow::Ok(())
        }
        .await;
        match result {
            Ok(()) if marker.is_file() => Some(self.sdk_dir.clone()),
            Ok(()) => None,
            Err(e) => {
                tracing::warn!("Amazon Games SDK unavailable: {e:#}");
                log_line(ctx, &format!("Amazon Games SDK unavailable: {e:#}"));
                None
            }
        }
    }

    /// Run fuel.json's post-install steps the first time the game starts in
    /// a prefix, recording it in the prefix's `installed_games` list.
    pub(super) async fn post_install_once(
        &self,
        input: &PostInstallInputs<'_>,
    ) -> Result<PrepareReport> {
        let game = input.game;
        let install_dir = input.install_dir;
        let fuel = input.fuel;
        let wine = input.wine;
        let ctx = input.ctx;
        let mut report = PrepareReport {
            steps: Vec::new(),
            log_file: Some(input.log_file.to_path_buf()),
        };
        let list_file = wine
            .map(|w| launch::prefix_games_file(&w.prefix))
            .unwrap_or_else(|| install_dir.join(".irori-installed-games.json"));
        let mut done: Vec<String> = match tokio::fs::read(&list_file).await {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        if done.iter().any(|a| a == &game.app_name) {
            return Ok(report);
        }
        let skip_native_uac =
            cfg!(windows) && wine.is_none() && input.mode == PrepareMode::Background;
        if !fuel.post_install.is_empty() {
            if skip_native_uac {
                for action in &fuel.post_install {
                    let label = Path::new(&action.command)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| action.command.clone());
                    report.push_interactive_skipped(
                        label,
                        "Windows post-install step requires elevation and is skipped in background mode",
                    );
                }
                return Ok(report);
            }
            tracing::info!(
                "running {} post-install steps of {}",
                fuel.post_install.len(),
                game.title
            );
            (ctx.step)("Installing dependencies (Amazon)");
            let env = launch_env(input.environment, &game.app_name);
            let mut succeeded = true;
            for action in &fuel.post_install {
                let label = Path::new(&action.command)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| action.command.clone());
                let spec = post_install_command(wine, &env, action, install_dir);
                let opts = RunOptions::default()
                    .cancel(ctx.cancel.clone())
                    .log_file(input.log_file.to_path_buf());
                match process::run_with_timeout(&spec, opts, input.step_timeout).await {
                    Ok((r, false)) if r.aborted => bail!("Launch canceled"),
                    Ok((_, true)) => {
                        succeeded = false;
                        let reason =
                            format!("timed out after {} seconds", input.step_timeout.as_secs());
                        tracing::warn!(
                            "post-install step {} of {}: {reason}",
                            action.command,
                            game.title
                        );
                        report.push(label, PrepareStepOutcome::Failed { reason });
                    }
                    Ok((r, false)) => {
                        if let Some(outcome) = classify_installer_exit(r.code) {
                            report.push(label, outcome);
                        } else {
                            succeeded = false;
                            let reason = r.error_summary();
                            tracing::warn!(
                                "post-install step {} of {} exited with {:?}: {reason}",
                                action.command,
                                game.title,
                                r.code
                            );
                            report.push(label, PrepareStepOutcome::Failed { reason });
                        }
                    }
                    Err(e) => {
                        succeeded = false;
                        let reason = format!("{e:#}");
                        tracing::warn!("post-install step of {}: {reason}", game.title);
                        report.push(label, PrepareStepOutcome::Failed { reason });
                    }
                }
            }
            if !succeeded {
                return Ok(report);
            }
        }

        done.push(game.app_name.clone());
        if let Err(e) = async {
            if let Some(parent) = list_file.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&list_file, serde_json::to_vec(&done)?).await?;
            anyhow::Ok(())
        }
        .await
        {
            tracing::warn!("could not record setup in {}: {e:#}", list_file.display());
        }
        Ok(report)
    }
}
