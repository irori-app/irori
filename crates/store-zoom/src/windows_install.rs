//! Windows installer execution for ZOOM Platform releases: native Inno Setup
//! extraction via `innoextract` when available, with fallback to running the
//! installer inside a Wine/Proton prefix (or directly on Windows).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::process::{self, CommandSpec, ExecResult, RunOptions};
use irori_core::settings::GameSettingsOverrides;
use irori_core::{
    AppSettings, GameId, GameInfo, GameSettings, InstallPlatform, InstallProgress, OpContext,
    Paths, Runner, json_store,
};

use crate::ZoomStore;
use crate::detect::{self, InstallerKind};
use crate::extract::{self, ArchiveKind};
use crate::install::{Detected, Phase, detect_installed, log_line};

const INNO_INF: &str = "[Setup]\nLang=english\nDisableWelcomePage=yes\nDisableDirPage=yes\nDisableProgramGroupPage=yes\nDisableReadyPage=yes\n";

/// `Z:\path\in\wine` for a host path.
fn wine_path(p: &Path) -> String {
    if cfg!(windows) {
        return p.to_string_lossy().replace('/', "\\");
    }
    format!("Z:{}", p.to_string_lossy().replace('/', "\\"))
}

/// Silent-install command line for a Windows installer.
///
/// Only known installer technologies receive unattended switches: passing Inno
/// Setup flags to an [`InstallerKind::Unknown`] executable can make it reject
/// the arguments and exit with code 1. Passing `inf: None` for Inno Setup omits
/// `/LOADINF=...` (used when retrying after an initialization failure).
pub(crate) fn installer_argv(
    kind: InstallerKind,
    exe: &Path,
    install_path: &Path,
    inf: Option<&Path>,
    log: &Path,
) -> Vec<String> {
    let exe = exe.to_string_lossy().into_owned();
    match kind {
        InstallerKind::Nsis => vec![exe, "/S".into(), format!("/D={}", wine_path(install_path))],
        InstallerKind::InnoSetup => {
            let mut args = vec![
                exe,
                "/VERYSILENT".into(),
                "/SUPPRESSMSGBOXES".into(),
                "/NORESTART".into(),
                "/NOICONS".into(),
                "/SP-".into(),
                format!("/DIR={}", wine_path(install_path)),
            ];
            if let Some(inf) = inf {
                args.push(format!("/LOADINF={}", wine_path(inf)));
            }
            args.push(format!("/LOG={}", wine_path(log)));
            args
        }
        InstallerKind::Unknown => vec![exe],
    }
}

/// Priority score for choosing the primary installer executable among multiple
/// downloaded `.exe` files.
fn installer_exe_priority(path: &Path) -> u8 {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if irori_runtime::setup::is_ignored_name(&name) {
        return 0;
    }
    let is_setup_name = ["setup", "install", "gog", "zoom"]
        .iter()
        .any(|kw| name.contains(kw));
    if is_setup_name {
        if name.contains("patch") || name.contains("hotfix") {
            2
        } else {
            3
        }
    } else {
        1
    }
}

/// Pick the main setup executable when a ZOOM release ships multiple `.exe`
/// files, preferring setup/installer names over auxiliary tools or patches.
pub(crate) fn pick_installer_exe(candidates: &[PathBuf]) -> Option<&PathBuf> {
    let mut best: Option<(u8, &PathBuf)> = None;
    for candidate in candidates {
        let score = installer_exe_priority(candidate);
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, candidate));
        }
    }
    best.map(|(_, path)| path)
}

/// Whether a failed Inno Setup run should be retried once without `/LOADINF=`.
///
/// Inno Setup exits with code `1` when setup fails to initialize (commonly
/// triggered by `Lang=english` in the generated `.inf` on older or non-English
/// Inno Setup packages).
pub(crate) fn should_retry_without_loadinf(
    kind: InstallerKind,
    used_loadinf: bool,
    exit_code: Option<i32>,
    aborted: bool,
) -> bool {
    kind == InstallerKind::InnoSetup && used_loadinf && !aborted && exit_code == Some(1)
}

/// Decode an installer log that may be UTF-8, UTF-16LE, or UTF-16BE.
pub(crate) fn decode_installer_log(bytes: &[u8]) -> String {
    irori_runtime::setup::decode_setup_log(bytes)
}

fn strip_inno_timestamp(line: &str) -> &str {
    let trimmed = line.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() > 23
        && bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && bytes.get(10) == Some(&b' ')
        && bytes.get(13) == Some(&b':')
        && bytes.get(16) == Some(&b':')
        && let Some(rest) = trimmed.get(23..)
    {
        return rest.trim_start();
    }
    trimmed
}

fn is_inno_boilerplate(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.starts_with("log opened")
        || lower.starts_with("log closed")
        || lower.starts_with("deinitializing setup")
        || lower.starts_with("setup version:")
        || lower.starts_with("original setup exe:")
        || lower.starts_with("setup command line:")
        || lower.starts_with("compatibility mode:")
        || lower.starts_with("windows version:")
        || lower.starts_with("user privileges:")
        || lower.starts_with("admin install mode:")
        || lower.starts_with("defaulting to ")
}

fn truncate_summary(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

/// Pull a concise human-readable error line from a decoded Inno Setup log.
pub(crate) fn installer_log_error(log_text: &str) -> Option<String> {
    let mut msgbox_lines: Vec<String> = Vec::new();
    let mut in_msgbox = false;
    let mut keyword_line: Option<String> = None;
    let mut last_meaningful: Option<String> = None;

    for raw in log_text.lines() {
        let msg = strip_inno_timestamp(raw).trim();
        if msg.is_empty() {
            continue;
        }
        let lower = msg.to_ascii_lowercase();
        if lower.starts_with("message box (") || lower.starts_with("exception message:") {
            in_msgbox = true;
            continue;
        }
        if is_inno_boilerplate(msg) {
            in_msgbox = false;
            continue;
        }
        if in_msgbox {
            msgbox_lines.push(msg.to_string());
            continue;
        }
        if [
            "error",
            "failed",
            "unable",
            "corrupt",
            "denied",
            "cannot",
            "exception",
            "invalid",
            "not enough",
            "insufficient",
        ]
        .iter()
        .any(|kw| lower.contains(kw))
        {
            keyword_line = Some(msg.to_string());
        }
        last_meaningful = Some(msg.to_string());
    }

    let picked = if !msgbox_lines.is_empty() {
        Some(msgbox_lines.join(" "))
    } else {
        keyword_line.or(last_meaningful)
    }?;
    Some(truncate_summary(&picked, 240))
}

/// Effective settings of a game: the caller's resolved settings, or the
/// global defaults plus saved overrides when the caller had none.
fn game_settings(id: &GameId, app: &AppSettings, ctx: &OpContext) -> GameSettings {
    if let Some(settings) = &ctx.settings {
        return (**settings).clone();
    }
    let overrides: GameSettingsOverrides =
        json_store::read_or_default(&Paths::get().game_settings_file(id));
    overrides.apply(&app.game)
}

enum InnoExtractOutcome {
    Extracted,
    Fallback,
    Aborted,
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

impl ZoomStore {
    async fn try_innoextract(
        &self,
        exe: &Path,
        title: &str,
        staging: &Path,
        install_path: &Path,
        ctx: &OpContext,
    ) -> InnoExtractOutcome {
        let Some(innoextract) = irori_core::host::find_program("innoextract").await else {
            return InnoExtractOutcome::Fallback;
        };
        let unpack_dir = staging.join(".innoextract");
        self.remove_dir_if_safe(&unpack_dir).await;
        if let Err(e) = tokio::fs::create_dir_all(&unpack_dir).await {
            log_line(ctx, &format!("innoextract staging failed: {e}"));
            return InnoExtractOutcome::Fallback;
        }

        let name = exe
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (ctx.step)(&format!("Extracting {name}"));
        (ctx.progress)(InstallProgress::default());
        log_line(
            ctx,
            &format!("trying native innoextract ({})", innoextract.display()),
        );

        let spec = irori_core::host::tied_command(
            CommandSpec::new(&innoextract)
                .arg("--silent")
                .arg("--exclude-temp")
                .arg("--output-dir")
                .arg(&unpack_dir)
                .arg(exe),
        );
        let mut opts = RunOptions::default().cancel(ctx.cancel.clone());
        if let Some(log) = &ctx.log_file {
            opts = opts.log_file(log);
        }
        let res = match process::run(&spec, opts).await {
            Ok(res) => res,
            Err(e) => {
                log_line(
                    ctx,
                    &format!("innoextract failed to start ({e:#}); falling back to Wine"),
                );
                self.remove_dir_if_safe(&unpack_dir).await;
                return InnoExtractOutcome::Fallback;
            }
        };
        if res.aborted || ctx.cancel.is_cancelled() {
            self.remove_dir_if_safe(&unpack_dir).await;
            return InnoExtractOutcome::Aborted;
        }
        if !res.success() {
            log_line(
                ctx,
                &format!(
                    "innoextract exited with {:?} ({}); falling back to Wine",
                    res.code,
                    res.error_summary()
                ),
            );
            self.remove_dir_if_safe(&unpack_dir).await;
            return InnoExtractOutcome::Fallback;
        }

        let src = unpack_dir.clone();
        let dst = install_path.to_path_buf();
        let game_title = title.to_string();
        let moved = tokio::task::spawn_blocking(move || -> Result<bool> {
            let app = src.join("app");
            let content = if app.is_dir() { app } else { src };
            let has_game_files = detect::windows_executable(&content, &game_title).is_some()
                || !detect::conf_files(&content).is_empty();
            if !has_game_files {
                return Ok(false);
            }
            move_dir_contents(&content, &dst)?;
            Ok(true)
        })
        .await;
        self.remove_dir_if_safe(&unpack_dir).await;

        match moved {
            Ok(Ok(true)) => {
                log_line(
                    ctx,
                    "extracted Inno Setup installer natively with innoextract",
                );
                InnoExtractOutcome::Extracted
            }
            Ok(Ok(false)) => {
                log_line(
                    ctx,
                    "innoextract produced no runnable game files; falling back to Wine",
                );
                InnoExtractOutcome::Fallback
            }
            Ok(Err(e)) => {
                log_line(
                    ctx,
                    &format!("moving innoextract output failed ({e:#}); falling back to Wine"),
                );
                InnoExtractOutcome::Fallback
            }
            Err(e) => {
                log_line(
                    ctx,
                    &format!("innoextract move task failed ({e}); falling back to Wine"),
                );
                InnoExtractOutcome::Fallback
            }
        }
    }

    async fn run_windows_installer(
        &self,
        game: &GameInfo,
        argv: Vec<String>,
        staging: &Path,
        installer_log: &Path,
        ctx: &OpContext,
    ) -> Result<ExecResult> {
        let res = if cfg!(windows) {
            let (program, args) = argv.split_first().context("installer command was empty")?;
            let spec = CommandSpec::new(program).args(args).cwd(staging);
            process::run(
                &spec,
                RunOptions::default()
                    .cancel(ctx.cancel.clone())
                    .log_file(installer_log),
            )
            .await
        } else {
            let app_settings = (self.settings)();
            let id = GameId::new(Runner::Zoom, game.app_name.as_str());
            let settings = game_settings(&id, &app_settings, ctx);
            let target = irori_runtime::Target {
                id: &id,
                game,
                platform: InstallPlatform::Windows,
            };
            irori_runtime::run_in_prefix(&app_settings, &settings, target, argv, true, ctx.clone())
                .await
        }
        .context("Could not run the game installer")?;
        Ok(res)
    }

    pub(crate) async fn install_windows(
        &self,
        game: &GameInfo,
        local: &[PathBuf],
        staging: &Path,
        install_path: &Path,
        ctx: &OpContext,
    ) -> Result<Phase<Detected>> {
        tokio::fs::create_dir_all(install_path)
            .await
            .with_context(|| format!("creating {}", install_path.display()))?;
        let root = install_path.to_path_buf();
        let confs_before = tokio::task::spawn_blocking(move || detect::conf_files(&root))
            .await
            .context("scanning the install folder")?;

        let mut installers = Vec::new();
        let mut extracted_any = false;
        for file in local {
            let f = file.clone();
            let kind = tokio::task::spawn_blocking(move || extract::classify(&f))
                .await
                .context("inspecting download")?;
            match kind {
                ArchiveKind::WindowsExe => installers.push(file.clone()),
                ArchiveKind::Zip
                | ArchiveKind::Tar
                | ArchiveKind::TarGz
                | ArchiveKind::TarXz
                | ArchiveKind::TarZst => {
                    if let Phase::Aborted =
                        self.extract_native(file, kind, install_path, ctx).await?
                    {
                        return Ok(Phase::Aborted);
                    }
                    extracted_any = true;
                }
                // Installer data parts (`setup-1.bin`) stay next to the exe.
                _ => {}
            }
        }

        if let Some(exe) = pick_installer_exe(&installers) {
            let e = exe.clone();
            let kind = tokio::task::spawn_blocking(move || detect::installer_kind(&e))
                .await
                .unwrap_or(InstallerKind::Unknown);

            let extracted_natively = if kind == InstallerKind::InnoSetup {
                match self
                    .try_innoextract(exe, &game.title, staging, install_path, ctx)
                    .await
                {
                    InnoExtractOutcome::Aborted => return Ok(Phase::Aborted),
                    InnoExtractOutcome::Extracted => true,
                    InnoExtractOutcome::Fallback => false,
                }
            } else {
                false
            };

            if !extracted_natively {
                let inf_path = staging.join("zoom_installer.inf");
                let installer_log = staging.join("installer.log");
                let use_inf = if kind == InstallerKind::InnoSetup {
                    tokio::fs::write(&inf_path, INNO_INF)
                        .await
                        .with_context(|| format!("writing {}", inf_path.display()))?;
                    true
                } else {
                    false
                };
                let _ = tokio::fs::remove_file(&installer_log).await;

                let argv = installer_argv(
                    kind,
                    exe,
                    install_path,
                    use_inf.then_some(inf_path.as_path()),
                    &installer_log,
                );
                (ctx.step)("Running installer");
                (ctx.progress)(InstallProgress::default());
                log_line(
                    ctx,
                    &format!("running {kind:?} installer: {}", argv.join(" ")),
                );

                let mut res = self
                    .run_windows_installer(game, argv, staging, &installer_log, ctx)
                    .await?;
                let mut decoded_log = tokio::fs::read(&installer_log)
                    .await
                    .ok()
                    .map(|bytes| decode_installer_log(&bytes));
                if let Some(text) = decoded_log.as_deref() {
                    log_line(ctx, text);
                }

                if should_retry_without_loadinf(
                    kind,
                    use_inf,
                    res.code,
                    res.aborted || ctx.cancel.is_cancelled(),
                ) {
                    log_line(
                        ctx,
                        "Inno Setup exited with code 1 with /LOADINF; retrying once without /LOADINF",
                    );
                    let _ = tokio::fs::remove_file(&installer_log).await;
                    let retry_argv = installer_argv(kind, exe, install_path, None, &installer_log);
                    log_line(
                        ctx,
                        &format!("retrying {kind:?} installer: {}", retry_argv.join(" ")),
                    );
                    res = self
                        .run_windows_installer(game, retry_argv, staging, &installer_log, ctx)
                        .await?;
                    decoded_log = tokio::fs::read(&installer_log)
                        .await
                        .ok()
                        .map(|bytes| decode_installer_log(&bytes));
                    if let Some(text) = decoded_log.as_deref() {
                        log_line(ctx, text);
                    }
                }

                if res.aborted || ctx.cancel.is_cancelled() {
                    return Ok(Phase::Aborted);
                }
                if !res.success() {
                    let detail = decoded_log
                        .as_deref()
                        .and_then(installer_log_error)
                        .unwrap_or_else(|| res.error_summary());
                    bail!(
                        "The installer failed (exit code {}): {detail}",
                        res.code
                            .map(|c| c.to_string())
                            .unwrap_or_else(|| "none".into()),
                    );
                }
            }
        } else if !extracted_any {
            bail!("No Windows installer was found among the downloaded files");
        }

        (ctx.step)("Finishing");
        let root = install_path.to_path_buf();
        let title = game.title.clone();
        let detected = tokio::task::spawn_blocking(move || {
            detect_installed(&root, &title, InstallPlatform::Windows, &confs_before)
        })
        .await
        .context("scanning the installed game")?;
        Ok(Phase::Done(detected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_setup_exe_among_multiple_executables() {
        let candidates = vec![
            PathBuf::from("/staging/vcredist_x86.exe"),
            PathBuf::from("/staging/ubersoldier_config.exe"),
            PathBuf::from("/staging/ubersoldier_patch_setup.exe"),
            PathBuf::from("/staging/setup_ubersoldier_1.0.exe"),
        ];
        assert_eq!(
            pick_installer_exe(&candidates),
            Some(&PathBuf::from("/staging/setup_ubersoldier_1.0.exe"))
        );

        let zoom_and_helper = vec![
            PathBuf::from("/staging/manual_viewer.exe"),
            PathBuf::from("/staging/zoom_ubersoldier2.exe"),
        ];
        assert_eq!(
            pick_installer_exe(&zoom_and_helper),
            Some(&PathBuf::from("/staging/zoom_ubersoldier2.exe"))
        );

        assert_eq!(pick_installer_exe(&[]), None);
    }

    #[test]
    fn installer_argv_handles_inno_nsis_and_unknown() {
        let exe = Path::new("/g/.zoom-download/1/setup.exe");
        let dir = Path::new("/g/My Game");
        let inf = Path::new("/g/.zoom-download/1/zoom_installer.inf");
        let log = Path::new("/g/.zoom-download/1/installer.log");

        let inno = installer_argv(InstallerKind::InnoSetup, exe, dir, Some(inf), log);
        assert_eq!(inno[0], "/g/.zoom-download/1/setup.exe");
        assert!(inno.contains(&"/VERYSILENT".to_string()));
        assert!(inno.contains(&"/SP-".to_string()));
        assert!(
            inno.contains(
                &(if cfg!(windows) {
                    r"/DIR=\g\My Game"
                } else {
                    r"/DIR=Z:\g\My Game"
                })
                .to_string()
            )
        );
        assert!(
            inno.contains(
                &(if cfg!(windows) {
                    r"/LOADINF=\g\.zoom-download\1\zoom_installer.inf"
                } else {
                    r"/LOADINF=Z:\g\.zoom-download\1\zoom_installer.inf"
                })
                .to_string()
            )
        );

        let inno_retry = installer_argv(InstallerKind::InnoSetup, exe, dir, None, log);
        assert!(inno_retry.contains(&"/VERYSILENT".to_string()));
        assert!(!inno_retry.iter().any(|a| a.starts_with("/LOADINF=")));
        assert!(inno_retry.iter().any(|a| a.starts_with("/LOG=")));

        let nsis = installer_argv(
            InstallerKind::Nsis,
            Path::new("/s.exe"),
            Path::new("/g/x"),
            Some(inf),
            log,
        );
        assert_eq!(
            nsis,
            vec![
                "/s.exe",
                "/S",
                if cfg!(windows) {
                    r"/D=\g\x"
                } else {
                    r"/D=Z:\g\x"
                }
            ]
        );

        // Unknown installers must not receive Inno Setup flags.
        let unknown = installer_argv(InstallerKind::Unknown, exe, dir, Some(inf), log);
        assert_eq!(unknown, vec!["/g/.zoom-download/1/setup.exe"]);
    }

    #[test]
    fn retries_inno_setup_only_on_exit_code_1_with_loadinf() {
        assert!(should_retry_without_loadinf(
            InstallerKind::InnoSetup,
            true,
            Some(1),
            false
        ));
        assert!(!should_retry_without_loadinf(
            InstallerKind::InnoSetup,
            false,
            Some(1),
            false
        ));
        assert!(!should_retry_without_loadinf(
            InstallerKind::InnoSetup,
            true,
            Some(2),
            false
        ));
        assert!(!should_retry_without_loadinf(
            InstallerKind::InnoSetup,
            true,
            Some(1),
            true
        ));
        assert!(!should_retry_without_loadinf(
            InstallerKind::Nsis,
            true,
            Some(1),
            false
        ));
        assert!(!should_retry_without_loadinf(
            InstallerKind::Unknown,
            true,
            Some(1),
            false
        ));
    }

    #[test]
    fn decodes_utf16le_installer_log_and_extracts_error_summary() {
        let log_text = "\
2026-12-06 12:00:00.100   Log opened. (Time zone: UTC-03:00)\r\n\
2026-12-06 12:00:00.120   Setup version: Inno Setup version 5.5.9 (u)\r\n\
2026-12-06 12:00:00.130   Original Setup EXE: Z:\\mnt\\games\\setup.exe\r\n\
2026-12-06 12:00:00.200   Message box (OK):\r\n\
                          Setup was unable to create the directory \"Z:\\mnt\\games\\UberSoldier\".\r\n\
                          Error 5: Access is denied.\r\n\
2026-12-06 12:00:00.201   Defaulting to OK for suppressed message box (OK).\r\n\
2026-12-06 12:00:00.210   Deinitializing Setup.\r\n\
2026-12-06 12:00:00.220   Log closed.\r\n";

        let mut utf16le = vec![0xFF, 0xFE];
        for unit in log_text.encode_utf16() {
            utf16le.extend_from_slice(&unit.to_le_bytes());
        }

        let decoded = decode_installer_log(&utf16le);
        assert!(decoded.contains("Error 5: Access is denied."));
        assert_eq!(
            installer_log_error(&decoded).as_deref(),
            Some(
                "Setup was unable to create the directory \"Z:\\mnt\\games\\UberSoldier\". Error 5: Access is denied."
            )
        );
    }
}
