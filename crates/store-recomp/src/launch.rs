//! Launch command builder for installed PC recompilations across Linux,
//! macOS, and Windows (native or via Wine/Proton/CrossOver/GPTK).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    ExecutableChoiceRequired, InstallPlatform, LaunchEnvironment, LaunchOption, LaunchPlan,
    WineKind,
    cmd_spec::{CommandSpec, split_program_args},
};
use irori_recomp_api::FileMode;
use irori_settings_schema::LaunchRequest;

use crate::byod::RecompFilesMissing;
use crate::extract::ensure_executable;
use crate::records::{ByodState, InstalledRecord};

/// Returned by the launch builder when no executable could be
/// auto-detected (or the saved executable disappeared), so the UI can present
/// a one-time executable picker.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("No program to start was found in {title}")]
pub struct RecompExecutableMissing {
    pub app_name: String,
    pub title: String,
}

impl RecompExecutableMissing {
    pub fn of(err: &anyhow::Error) -> Option<&Self> {
        err.chain().find_map(|e| e.downcast_ref::<Self>())
    }
}

/// Build a [`LaunchPlan`] for an installed recompilation.
pub fn build_plan(
    app_name: &str,
    record: &InstalledRecord,
    app_data_dir: &Path,
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    let title = &record.title;
    let install = Path::new(&record.install_path);
    if !install.is_dir() {
        bail!(
            "The files of {title} appear to be deleted (expected at {})",
            install.display()
        );
    }

    // Refuse launching before the player links their original ROM/ISO when required,
    // or if a previously linked source moved or lives on an unmounted drive.
    let byod_missing = match &record.byod {
        ByodState::Pending => true,
        ByodState::Linked { source, .. } => !Path::new(source).exists(),
        ByodState::NotNeeded => false,
    };
    if byod_missing {
        return Err(anyhow::Error::new(RecompFilesMissing {
            app_name: app_name.to_string(),
            title: title.clone(),
            requirement: record
                .requirement_text()
                .unwrap_or("Your own legally obtained copy of the original game")
                .to_string(),
        }));
    }

    let mut arg_lines = vec![request.settings.launcher_args.as_str()];
    let mut exe_override = None;
    match &request.option {
        Some(LaunchOption::Basic { parameters, .. }) => arg_lines.push(parameters),
        Some(LaunchOption::AltExe { executable }) if !executable.is_empty() => {
            exe_override = Some(executable.clone());
        }
        _ => {}
    }
    let target = request.settings.target_exe.trim();
    if exe_override.is_none() && !target.is_empty() {
        exe_override = Some(target.to_string());
    }

    if exe_override.is_none() && record.executable_ambiguous && !record.executable_user_chosen {
        return Err(ExecutableChoiceRequired::ambiguous(title).into());
    }

    let mut exe = match &exe_override {
        Some(e) => record.resolve(e),
        None => match record.executable_path() {
            Some(path) => path,
            None => {
                return Err(anyhow::Error::new(RecompExecutableMissing {
                    app_name: app_name.to_string(),
                    title: title.clone(),
                }));
            }
        },
    };
    if !exe.exists() {
        if exe_override.is_none() {
            return Err(anyhow::Error::new(RecompExecutableMissing {
                app_name: app_name.to_string(),
                title: title.clone(),
            }));
        }
        bail!("The program of {title} was not found at {}", exe.display());
    }

    // On macOS, launch the inner CFBundleExecutable of `.app` bundles so Irori
    // tracks process exit, logs, and playtime cleanly.
    if exe.is_dir()
        && exe
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("app"))
    {
        exe = irori_core::platform::bundle_executable(&exe)?;
    }

    let cwd = exe.parent().unwrap_or(install).to_path_buf();
    let windows_exe = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
    let uses_wine = !request.environment.without_wine
        && (record.platform.needs_wine()
            || (windows_exe && !cfg!(windows))
            || ((record.platform == InstallPlatform::Windows || windows_exe)
                && request.environment.wine.is_some()));

    let _ = std::fs::create_dir_all(app_data_dir);

    let mut args: Vec<String> = Vec::new();
    let mut extra_env: Vec<(String, String)> = Vec::new();

    // Pass BYOD file path for `flag` and `env` modes.
    if let ByodState::Linked { source, .. } = &record.byod
        && let Some(files) = record.boot.as_ref().and_then(|b| b.files.as_ref())
    {
        let formatted_source = format_path_for_target(Path::new(source), uses_wine);
        match files.how {
            FileMode::Flag => {
                if let Some(flag) = files.flag.as_deref().filter(|s| !s.trim().is_empty()) {
                    args.push(flag.to_string());
                }
                args.push(formatted_source);
            }
            FileMode::Env => {
                if let Some(var) = files.env.as_deref().filter(|s| !s.trim().is_empty()) {
                    extra_env.push((var.to_string(), formatted_source));
                }
            }
            _ => {}
        }
    }

    args.extend(
        arg_lines
            .iter()
            .flat_map(|line| split_program_args(uses_wine, line)),
    );
    args.extend(request.extra_args.iter().cloned());

    let data_value = format_path_for_target(app_data_dir, uses_wine);
    let command = build_command_spec(title, &exe, cwd, args, uses_wine, &request.environment)?
        .envs(extra_env)
        .env("RECOMPLAUNCHER", "1")
        .env("RECOMPLAUNCHER_DATA", data_value)
        .env("HEROIC_APP_SOURCE", "recomp")
        .wrapped(&request.environment.wrappers);

    Ok(LaunchPlan {
        command,
        track_wineserver: uses_wine || record.needs_handoff(),
        watch: None,
    })
}

fn build_command_spec(
    title: &str,
    exe: &Path,
    cwd: PathBuf,
    args: Vec<String>,
    uses_wine: bool,
    env: &LaunchEnvironment,
) -> Result<CommandSpec> {
    let wine_kind = if uses_wine {
        Some(
            env.wine
                .as_ref()
                .with_context(|| {
                    format!(
                        "{title} is a Windows build, but no Wine or Proton version is configured"
                    )
                })?
                .kind,
        )
    } else {
        None
    };
    let mut command = if let Some(kind) = wine_kind {
        let Some(wine) = env.wine.as_ref() else {
            bail!("{title} is a Windows build, but no Wine or Proton version is configured");
        };
        let prefix = wine.exec_prefix();
        let Some((program, rest)) = prefix.split_first() else {
            bail!("Configured Wine or Proton runtime has an empty command for {title}");
        };
        let command = CommandSpec::new(program)
            .args(rest)
            .arg(exe.as_os_str())
            .args(args)
            .cwd(cwd);
        if kind == WineKind::Proton {
            command.env(
                "STEAM_COMPAT_DATA_PATH",
                proton_compat_data_dir(&wine.prefix)
                    .to_string_lossy()
                    .into_owned(),
            )
        } else {
            command.env(
                "WINEPREFIX",
                wine_prefix_dir(&wine.prefix).to_string_lossy().into_owned(),
            )
        }
    } else {
        ensure_executable(exe);
        CommandSpec::new(exe).args(args).cwd(cwd)
    };

    for (k, v) in &env.env {
        if k == "STEAM_COMPAT_DATA_PATH" && wine_kind == Some(WineKind::Proton) {
            command = command.env(
                k.clone(),
                proton_compat_data_dir(Path::new(v))
                    .to_string_lossy()
                    .into_owned(),
            );
        } else if k == "WINEPREFIX" && wine_kind.is_some_and(|kind| kind != WineKind::Proton) {
            command = command.env(
                k.clone(),
                wine_prefix_dir(Path::new(v)).to_string_lossy().into_owned(),
            );
        } else {
            command = command.env(k.clone(), v.clone());
        }
    }
    Ok(command)
}

/// Convert a host path to a Windows `Z:\...` path when running inside Wine/Proton
/// on Unix; keep native paths unchanged otherwise.
pub fn format_path_for_target(path: &Path, uses_wine: bool) -> String {
    let raw = path.to_string_lossy();
    if uses_wine && !cfg!(windows) {
        format!("Z:{}", raw.replace('/', "\\"))
    } else {
        raw.into_owned()
    }
}

fn is_real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir())
}

/// Resolve Proton's `STEAM_COMPAT_DATA_PATH` from `prefix`.
///
/// Proton appends `/pfx` inside `STEAM_COMPAT_DATA_PATH`, whereas `store_prefix`
/// (and `WINEPREFIX`) may point directly at `<compatdata>/<appid>/pfx`. Strip a
/// trailing `pfx` component unless `prefix` itself holds a real `pfx/` directory
/// so Proton never creates a nested `<compatdata>/<appid>/pfx/pfx`.
pub(crate) fn proton_compat_data_dir(prefix: &Path) -> PathBuf {
    let ends_with_pfx = prefix
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case("pfx"));
    if ends_with_pfx
        && !is_real_dir(&prefix.join("pfx"))
        && let Some(parent) = prefix.parent().filter(|p| !p.as_os_str().is_empty())
    {
        return parent.to_path_buf();
    }
    prefix.to_path_buf()
}

/// Resolve Wine's `WINEPREFIX` directory from `prefix`.
///
/// When `prefix` points at a Proton `compatdata/<appid>` root that keeps its
/// Windows hierarchy inside a real `pfx/` subfolder (without top-level
/// `drive_c` or `system.reg`), point `WINEPREFIX` at `<prefix>/pfx`.
pub(crate) fn wine_prefix_dir(prefix: &Path) -> PathBuf {
    let inner_pfx = prefix.join("pfx");
    if is_real_dir(&inner_pfx)
        && !prefix.join("drive_c").is_dir()
        && !prefix.join("system.reg").is_file()
    {
        return inner_pfx;
    }
    prefix.to_path_buf()
}
