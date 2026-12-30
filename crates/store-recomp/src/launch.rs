//! Launch command builder for installed PC recompilations across Linux,
//! macOS, and Windows (native or via Wine/Proton/CrossOver/GPTK).

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    ExecutableChoiceRequired, LaunchOption, LaunchPlan, WineKind,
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
        && (record.platform.needs_wine() || (windows_exe && !cfg!(windows)));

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

    let env = &request.environment;
    let mut command = if uses_wine {
        let wine = env.wine.as_ref().with_context(|| {
            format!("{title} is a Windows build, but no Wine or Proton version is configured")
        })?;
        let mut prefix = wine.exec_prefix();
        let program = prefix.remove(0);
        let prefix_dir = wine.prefix.to_string_lossy().into_owned();
        let command = CommandSpec::new(program)
            .args(prefix)
            .arg(exe.as_os_str())
            .args(args)
            .cwd(cwd);
        if wine.kind == WineKind::Proton {
            command.env("STEAM_COMPAT_DATA_PATH", prefix_dir)
        } else {
            command.env("WINEPREFIX", prefix_dir)
        }
    } else {
        ensure_executable(&exe);
        CommandSpec::new(&exe).args(args).cwd(cwd)
    };

    let data_value = format_path_for_target(app_data_dir, uses_wine);
    command = command
        .envs(env.env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .envs(extra_env)
        .env("RECOMPLAUNCHER", "1")
        .env("RECOMPLAUNCHER_DATA", data_value)
        .env("HEROIC_APP_SOURCE", "recomp")
        .wrapped(&env.wrappers);

    Ok(LaunchPlan {
        command,
        track_wineserver: uses_wine || record.needs_handoff(),
        watch: None,
    })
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
