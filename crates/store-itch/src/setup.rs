//! Windows setup programs uploaded to itch.io: detection, execution, MFC42
//! recovery for skinned Inno Setup installers, and `innoextract` fallback.

use std::future::Future;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, GameInfo, InstallPlatform, InstallProgress, cmd_spec::CommandSpec};
use irori_core_io::process::{ExecResult, RunOptions, run};
use irori_settings_schema::{AppSettings, GameSettings, OpContext};

pub(crate) use irori_runtime::setup::{
    Setup, command, decode_setup_log, detect, inno_needs_mfc42, parse_inno_error,
};

use crate::detect as game_detect;
use crate::install::log_line;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InnoExtractOutcome {
    Extracted,
    Fallback,
    Aborted,
}

async fn read_and_log_setup_log(log: &Path, ctx: &OpContext) -> Option<String> {
    let bytes = tokio::fs::read(log).await.ok()?;
    let text = decode_setup_log(&bytes);
    log_line(ctx, &text);
    Some(text)
}

fn dir_has_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let Ok(ty) = entry.file_type() else {
            continue;
        };
        if ty.is_file() {
            return true;
        }
        if ty.is_dir() && dir_has_files(&entry.path()) {
            return true;
        }
    }
    false
}

/// Move all regular files and directories from `src` into `dst`, merging into
/// existing directories and skipping symlinks.
fn move_dir_contents(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst).with_context(|| format!("creating {}", dst.display()))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("reading {}", src.display()))? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_symlink() {
            continue;
        }
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            if !to.exists() && std::fs::rename(&from, &to).is_ok() {
                continue;
            }
            move_dir_contents(&from, &to)?;
        } else if ty.is_file() && std::fs::rename(&from, &to).is_err() {
            std::fs::copy(&from, &to)
                .with_context(|| format!("copying {} to {}", from.display(), to.display()))?;
            let _ = std::fs::remove_file(&from);
        }
    }
    Ok(())
}

async fn remove_dir_if_safe(dir: &Path, app: &AppSettings) {
    let (dir, app) = (dir.to_path_buf(), app.clone());
    let _ = irori_core::task::spawn_blocking(move || {
        if dir.exists() && irori_core_io::fs_guard::ensure_deletable(&dir, &app).is_ok() {
            let _ = irori_core_io::fs_guard::remove_dir_all(&dir);
        }
    })
    .await;
}

/// Unpack a failed Inno Setup installer using `innoextract` into a staging
/// directory and move its `app/` payload (or extracted game files) into `dir`.
pub(crate) async fn try_innoextract_with_program(
    innoextract: &Path,
    file: &Path,
    dir: &Path,
    staging: &Path,
    app_settings: &AppSettings,
    ctx: &OpContext,
) -> InnoExtractOutcome {
    let unpack_dir = staging.join(".innoextract");
    remove_dir_if_safe(&unpack_dir, app_settings).await;
    if let Err(e) = tokio::fs::create_dir_all(&unpack_dir).await {
        log_line(ctx, &format!("innoextract staging failed: {e}"));
        return InnoExtractOutcome::Fallback;
    }

    (ctx.step)("Unpacking");
    (ctx.progress)(InstallProgress::default());
    log_line(
        ctx,
        &format!("falling back to innoextract ({})", innoextract.display()),
    );

    let spec = irori_core_io::host::tied_command(
        CommandSpec::new(innoextract)
            .arg("--silent")
            .arg("--exclude-temp")
            .arg("--output-dir")
            .arg(&unpack_dir)
            .arg(file),
    );
    let mut opts = RunOptions::default().cancel(ctx.cancel.clone());
    if let Some(log) = &ctx.log_file {
        opts = opts.log_file(log);
    }
    let res = match run(&spec, opts).await {
        Ok(res) => res,
        Err(e) => {
            log_line(ctx, &format!("innoextract failed to start ({e:#})"));
            remove_dir_if_safe(&unpack_dir, app_settings).await;
            return InnoExtractOutcome::Fallback;
        }
    };
    if res.aborted || ctx.cancel.is_cancelled() {
        remove_dir_if_safe(&unpack_dir, app_settings).await;
        return InnoExtractOutcome::Aborted;
    }
    if !res.success() {
        log_line(
            ctx,
            &format!(
                "innoextract exited with {:?} ({})",
                res.code,
                res.error_summary()
            ),
        );
        remove_dir_if_safe(&unpack_dir, app_settings).await;
        return InnoExtractOutcome::Fallback;
    }

    let src = unpack_dir.clone();
    let dst = dir.to_path_buf();
    let app_cfg = app_settings.clone();
    let moved = irori_core::task::spawn_blocking(move || -> Result<bool> {
        let app_dir = src.join("app");
        let content = if app_dir.is_dir() && dir_has_files(&app_dir) {
            app_dir
        } else if game_detect::find_executable(&src, InstallPlatform::Windows).is_some() {
            src
        } else {
            return Ok(false);
        };
        if dst.exists() && irori_core_io::fs_guard::ensure_deletable(&dst, &app_cfg).is_ok() {
            let _ = irori_core_io::fs_guard::remove_dir_all(&dst);
        }
        move_dir_contents(&content, &dst)?;
        Ok(true)
    })
    .await;
    remove_dir_if_safe(&unpack_dir, app_settings).await;

    match moved {
        Ok(Ok(true)) => {
            log_line(
                ctx,
                "unpacked Inno Setup installer with innoextract after setup failed; installer [Run] steps and registry entries were skipped",
            );
            InnoExtractOutcome::Extracted
        }
        Ok(Ok(false)) => {
            log_line(ctx, "innoextract produced no game files");
            InnoExtractOutcome::Fallback
        }
        Ok(Err(e)) => {
            log_line(ctx, &format!("moving innoextract output failed ({e:#})"));
            InnoExtractOutcome::Fallback
        }
        Err(e) => {
            log_line(ctx, &format!("innoextract move task failed ({e})"));
            InnoExtractOutcome::Fallback
        }
    }
}

/// Run a Windows setup program silently into `dir`: through Wine in the
/// game's prefix, or directly on Windows.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)] // setup invocation context
pub(crate) async fn run_setup(
    app_settings: &AppSettings,
    settings: &GameSettings,
    id: &GameId,
    game: &GameInfo,
    kind: Setup,
    file: &Path,
    dir: &Path,
    staging: &Path,
    ctx: &OpContext,
) -> Result<()> {
    let native = cfg!(windows);
    let target = irori_runtime::Target {
        id,
        game,
        platform: InstallPlatform::Windows,
    };
    Box::pin(run_setup_with(
        kind,
        file,
        dir,
        staging,
        native,
        ctx,
        |argv| async move {
            if native {
                let (program, args) = argv.split_first().context("setup command was empty")?;
                let spec = CommandSpec::new(program).args(args).cwd(staging);
                run(&spec, RunOptions::default().cancel(ctx.cancel.clone())).await
            } else {
                irori_runtime::run_in_prefix(
                    app_settings,
                    settings,
                    target,
                    argv,
                    true,
                    ctx.clone(),
                )
                .await
            }
        },
        || async move {
            irori_runtime::winetricks(
                app_settings,
                settings,
                target,
                vec!["mfc42".into()],
                ctx.clone(),
            )
            .await
        },
        || async move {
            let Some(innoextract) = irori_core_io::host::find_program("innoextract").await else {
                log_line(
                    ctx,
                    "innoextract is not installed; skipping Inno Setup extraction fallback",
                );
                return InnoExtractOutcome::Fallback;
            };
            try_innoextract_with_program(&innoextract, file, dir, staging, app_settings, ctx).await
        },
    ))
    .await
}

/// Execute `kind` silently into `dir`, retrying skinned Inno Setup installers
/// once after installing `mfc42` via winetricks, falling back to `innoextract`
/// when an Inno Setup installer still fails, and surfacing the real `setup.log`
/// error if all recovery paths fail.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)] // setup runner with injectable hooks for offline tests
pub(crate) async fn run_setup_with<R, RFut, W, WFut, E, EFut>(
    kind: Setup,
    file: &Path,
    dir: &Path,
    staging: &Path,
    native: bool,
    ctx: &OpContext,
    mut run_once: R,
    mut install_mfc42: W,
    mut try_innoextract: E,
) -> Result<()>
where
    R: FnMut(Vec<String>) -> RFut,
    RFut: Future<Output = Result<ExecResult>>,
    W: FnMut() -> WFut,
    WFut: Future<Output = Result<ExecResult>>,
    E: FnMut() -> EFut,
    EFut: Future<Output = InnoExtractOutcome>,
{
    tokio::fs::create_dir_all(dir)
        .await
        .with_context(|| format!("creating {}", dir.display()))?;
    let log = staging.join("setup.log");
    let _ = tokio::fs::remove_file(&log).await;
    let argv = command(kind, file, dir, &log, native, true);
    (ctx.step)("Running the installer");
    (ctx.progress)(InstallProgress::default());
    log_line(ctx, &format!("running {kind:?} setup: {}", argv.join(" ")));

    let mut result = run_once(argv.clone())
        .await
        .context("Could not run the game's setup program")?;
    let mut decoded_log = read_and_log_setup_log(&log, ctx).await;

    if result.aborted || ctx.cancel.is_cancelled() {
        bail!("cancelled");
    }
    if result.success() {
        return Ok(());
    }

    if kind == Setup::Inno {
        if !native && decoded_log.as_deref().is_some_and(inno_needs_mfc42) {
            log_line(
                ctx,
                "Inno Setup failed to load a skinned DLL (missing MFC42); installing mfc42 via winetricks and retrying",
            );
            (ctx.step)("Installing mfc42");
            match install_mfc42().await {
                Ok(wt) if wt.aborted || ctx.cancel.is_cancelled() => bail!("cancelled"),
                Ok(wt) if wt.success() => {
                    let _ = tokio::fs::remove_file(&log).await;
                    (ctx.step)("Running the installer");
                    (ctx.progress)(InstallProgress::default());
                    log_line(
                        ctx,
                        &format!(
                            "retrying {kind:?} setup after installing mfc42: {}",
                            argv.join(" ")
                        ),
                    );
                    result = run_once(argv)
                        .await
                        .context("Could not run the game's setup program")?;
                    decoded_log = read_and_log_setup_log(&log, ctx).await;
                    if result.aborted || ctx.cancel.is_cancelled() {
                        bail!("cancelled");
                    }
                    if result.success() {
                        return Ok(());
                    }
                }
                Ok(wt) => {
                    log_line(
                        ctx,
                        &format!(
                            "winetricks mfc42 failed (exit code {}): {}",
                            wt.code
                                .map(|c| c.to_string())
                                .unwrap_or_else(|| "none".into()),
                            wt.error_summary()
                        ),
                    );
                }
                Err(e) => {
                    if ctx.cancel.is_cancelled() {
                        bail!("cancelled");
                    }
                    log_line(ctx, &format!("could not run winetricks mfc42: {e:#}"));
                }
            }
        }

        match try_innoextract().await {
            InnoExtractOutcome::Extracted => return Ok(()),
            InnoExtractOutcome::Aborted => bail!("cancelled"),
            InnoExtractOutcome::Fallback => {}
        }
    }

    let detail = if kind == Setup::Inno {
        decoded_log
            .as_deref()
            .and_then(parse_inno_error)
            .unwrap_or_else(|| result.error_summary())
    } else {
        result.error_summary()
    };
    bail!(
        "The game's setup program failed (exit code {}): {detail}",
        result
            .code
            .map(|c| c.to_string())
            .unwrap_or_else(|| "none".into()),
    );
}

#[cfg(test)]
mod tests;
