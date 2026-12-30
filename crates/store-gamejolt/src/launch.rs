//! Building the launch command of an installed Game Jolt game and managing the
//! ephemeral `.gj-credentials` file (`0.2.1\n<username>\n<token>\n`).

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    ExecutableChoiceRequired, LaunchOption, LaunchPlan, WineKind,
    cmd_spec::{CommandSpec, split_program_args},
};
use irori_gamejolt_api::GameToken;
use irori_settings_schema::LaunchRequest;

use crate::records::InstalledRecord;

const GJ_CREDENTIALS_FILE: &str = ".gj-credentials";
const GJ_CREDENTIALS_VERSION: &str = "0.2.1";

/// Directories where `.gj-credentials` should be written/cleaned for `record`
/// (install root and executable parent directory, deduplicated).
pub(crate) fn credentials_paths(record: &InstalledRecord) -> Vec<PathBuf> {
    let install = PathBuf::from(&record.install_path);
    let mut dirs = vec![install.clone()];
    if let Some(exe) = record.executable_path() {
        let exe_dir = if exe.is_dir() {
            exe
        } else {
            exe.parent().unwrap_or(&install).to_path_buf()
        };
        if !dirs.iter().any(|d| d == &exe_dir) {
            dirs.push(exe_dir);
        }
    }
    dirs.into_iter()
        .map(|d| d.join(GJ_CREDENTIALS_FILE))
        .collect()
}

/// Write `0.2.1\n<username>\n<token>\n` to the game's install root and
/// executable directory with owner-only (`0600`) permissions on Unix.
pub(crate) fn write_credentials(record: &InstalledRecord, token: &GameToken) -> Result<()> {
    let content = format!(
        "{GJ_CREDENTIALS_VERSION}\n{}\n{}\n",
        token.username.trim(),
        token.token.trim()
    );
    for path in credentials_paths(record) {
        if let Some(parent) = path.parent()
            && !parent.is_dir()
        {
            continue;
        }
        std::fs::write(&path, content.as_bytes())
            .with_context(|| format!("writing {}", path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

/// Best-effort removal of ephemeral `.gj-credentials` files after exit,
/// logout, or uninstall so user tokens do not stay at rest in the game folder.
pub(crate) fn remove_credentials(record: &InstalledRecord) {
    for path in credentials_paths(record) {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::debug!("removing {}: {e}", path.display()),
        }
    }
}

pub(crate) fn build_plan(record: &InstalledRecord, request: &LaunchRequest) -> Result<LaunchPlan> {
    let title = &record.title;
    let install = Path::new(&record.install_path);
    if !install.is_dir() {
        bail!(
            "The files of {title} appear to be deleted (expected at {})",
            install.display()
        );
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

    let exe = match &exe_override {
        Some(e) => record.resolve(e),
        None => match record.executable_path() {
            Some(path) => path,
            None => return Err(ExecutableChoiceRequired::missing(title).into()),
        },
    };
    if !exe.exists() {
        if exe_override.is_none() {
            return Err(ExecutableChoiceRequired::missing(title).into());
        }
        bail!("The program of {title} was not found at {}", exe.display());
    }
    let cwd = if exe.is_dir() {
        exe.clone()
    } else {
        exe.parent().unwrap_or(install).to_path_buf()
    };
    let windows_exe = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
    let uses_wine = !request.environment.without_wine
        && (record.platform.needs_wine() || (windows_exe && !cfg!(windows)));
    let mut args: Vec<String> = arg_lines
        .iter()
        .flat_map(|line| split_program_args(uses_wine, line))
        .collect();
    args.extend(request.extra_args.iter().cloned());
    let env = &request.environment;
    let mut command = if uses_wine {
        let wine = env.wine.as_ref().with_context(|| {
            format!("{title} is a Windows game, but no Wine or Proton version is configured")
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
    command = command
        .envs(env.env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .env("STORE", "gamejolt")
        .wrapped(&env.wrappers);
    Ok(LaunchPlan {
        command,
        track_wineserver: uses_wine,
        watch: None,
    })
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) {}

#[cfg(unix)]
fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    if let Ok(meta) = std::fs::metadata(path)
        && meta.is_file()
    {
        let mode = meta.permissions().mode();
        if mode & 0o111 == 0 {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_removes_gj_credentials_with_private_permissions() {
        let dir = tempfile::tempdir().expect("tempdir");
        let sub = dir.path().join("bin");
        std::fs::create_dir_all(&sub).expect("mkdir");
        std::fs::write(sub.join("game.x86_64"), b"\x7fELF").expect("write exe");

        let rec = InstalledRecord {
            title: "Test".into(),
            install_path: dir.path().to_string_lossy().into_owned(),
            executable: "bin/game.x86_64".into(),
            ..Default::default()
        };
        let token = GameToken {
            username: "ada".into(),
            token: "secretTok99".into(),
        };
        write_credentials(&rec, &token).expect("write");

        let root_cred = dir.path().join(GJ_CREDENTIALS_FILE);
        let sub_cred = sub.join(GJ_CREDENTIALS_FILE);
        assert_eq!(
            std::fs::read_to_string(&root_cred).expect("read root"),
            "0.2.1\nada\nsecretTok99\n"
        );
        assert_eq!(
            std::fs::read_to_string(&sub_cred).expect("read sub"),
            "0.2.1\nada\nsecretTok99\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&root_cred)
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }

        remove_credentials(&rec);
        assert!(!root_cred.exists());
        assert!(!sub_cred.exists());
    }
}
