//! Mode 2 (`ExtensionLaunchSpec`) launch validation and command assembly.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use irori_core::{
    InstallPlatform, LaunchOption, LaunchPlan, Runner, SandboxProblem, SandboxUnavailable,
    WineKind,
    cmd_spec::{CommandSpec, split_program_args},
    program_kind,
};
use irori_runtime::{windows_uri, without_wine};
use irori_settings_schema::LaunchRequest;

use crate::records::ExtensionLaunchSpec;

pub const BLOCKED_URI_SCHEMES: &[&str] = &[
    "about",
    "blob",
    "cmd",
    "data",
    "file",
    "ftp",
    "heroic",
    "http",
    "https",
    "irori",
    "javascript",
    "lutris",
    "magnet",
    "mailto",
    "ms-cxh",
    "ms-msdt",
    "nxm",
    "powershell",
    "ror2mm",
    "search-ms",
    "smb",
    "tel",
    "vbscript",
];

const DANGEROUS_ENV_EXACT: &str = "ALL_PROXY BASH_ENV COMSPEC DOTNET_STARTUP_HOOKS ENV HTTP_PROXY HTTPS_PROXY IFS JAVA_TOOL_OPTIONS NODE_OPTIONS NO_PROXY PATH PERL5OPT PROMPT_COMMAND PYTHONPATH PYTHONSTARTUP RUBYOPT SSL_CERT_DIR SSL_CERT_FILE VK_ADD_LAYER_PATH VK_DRIVER_FILES VK_ICD_FILENAMES VK_LAYER_PATH WINEDLLOVERRIDES WINELOADER WINESERVER";

pub fn is_dangerous_env_var(name: &str) -> bool {
    let t = name.trim();
    if t.is_empty() || t.contains(['=', '\0']) {
        return true;
    }
    let up = t.to_ascii_uppercase();
    up.starts_with("LD_")
        || up.starts_with("DYLD_")
        || DANGEROUS_ENV_EXACT.split(' ').any(|e| e == up)
}

pub fn validate_external_install_dir(
    dir: &Path,
    paths: &irori_core::Paths,
    granted_roots: &[String],
) -> Result<()> {
    irori_core_io::fs_guard::check_outside_paths(dir, paths)?;
    let policy = irori_extensions::ConfinedFsPolicy::from_paths(paths);
    let protected = [
        paths.config.clone(),
        paths.data.clone(),
        paths.cache.clone(),
        paths.state_dir().to_path_buf(),
    ];
    irori_core_io::fs_guard::check_deletable(dir, policy.home_dir.as_deref(), &protected)
        .with_context(|| format!("install dir `{}` not permitted", dir.display()))?;
    ensure!(
        !granted_roots.is_empty(),
        "install dir requires permissions.fs_read_roots"
    );
    ensure!(
        !std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()),
        "install dir must not be a symlink"
    );
    let canon = std::fs::canonicalize(dir)
        .with_context(|| format!("install dir `{}` missing", dir.display()))?;
    ensure!(canon.is_dir(), "install dir is not a directory");
    let in_root = granted_roots.iter().any(|raw| {
        let rp = Path::new(raw);
        rp.is_absolute()
            && !rp.components().any(|c| c == Component::ParentDir)
            && irori_core_io::fs_guard::check_outside_paths(rp, paths).is_ok()
            && !std::fs::symlink_metadata(rp).map_or(true, |m| m.file_type().is_symlink())
            && std::fs::canonicalize(rp)
                .ok()
                .is_some_and(|cr| canon.starts_with(&cr))
    });
    ensure!(in_root, "install dir outside granted fs_read_roots");
    Ok(())
}

pub fn validate_extension_env(env: &BTreeMap<String, String>) -> Result<()> {
    for (k, v) in env {
        ensure!(!is_dangerous_env_var(k), "dangerous env var `{k}`");
        ensure!(!v.contains('\0'), "NUL byte in env var `{k}`");
    }
    Ok(())
}

pub fn confine_inside_install_dir(
    install_dir: &Path,
    raw_target: &str,
    expect_dir: bool,
) -> Result<PathBuf> {
    let trimmed = raw_target.trim();
    ensure!(!trimmed.is_empty(), "launch path empty");
    let root = std::fs::canonicalize(install_dir).context("install directory missing")?;
    ensure!(root.is_dir(), "install path is not a directory");
    let cand = Path::new(trimmed);
    ensure!(
        !cand.components().any(|c| c == Component::ParentDir),
        "launch path must not contain `..`"
    );
    let joined = if cand.is_absolute() {
        cand.to_path_buf()
    } else {
        root.join(cand)
    };
    let target = std::fs::canonicalize(&joined).context("launch target missing")?;
    ensure!(
        target.starts_with(&root),
        "launch target escapes install directory"
    );
    if expect_dir {
        ensure!(target.is_dir(), "working_dir is not a directory");
    } else {
        let mac_app = cfg!(target_os = "macos")
            && target.is_dir()
            && target
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        ensure!(
            target.is_file() || mac_app,
            "executable is not a regular file"
        );
    }
    Ok(target)
}

pub fn validate_launch_uri(uri: &str, allowed_uri_schemes: &[String]) -> Result<String> {
    ensure!(
        !uri.is_empty()
            && uri.len() <= windows_uri::MAX_LEN
            && !uri.starts_with('-')
            && !uri
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`')),
        "invalid launch URI"
    );
    let scheme = windows_uri::scheme(uri).context("invalid RFC 3986 scheme")?;
    ensure!(
        !uri.get(scheme.len() + 1..).unwrap_or("").is_empty(),
        "empty URI target"
    );
    ensure!(
        !BLOCKED_URI_SCHEMES.contains(&scheme.as_str()),
        "URI scheme `{scheme}` is globally blocked"
    );
    ensure!(
        allowed_uri_schemes
            .iter()
            .any(|a| a.trim().eq_ignore_ascii_case(&scheme)),
        "URI scheme `{scheme}` not in launch_uri_schemes"
    );
    Ok(scheme)
}

pub fn build_uri_command(uri: &str) -> CommandSpec {
    if cfg!(target_os = "macos") {
        CommandSpec::new("/usr/bin/open").arg("--").arg(uri)
    } else if cfg!(windows) {
        CommandSpec::new("rundll32.exe")
            .arg("url.dll,FileProtocolHandler")
            .arg(uri)
    } else {
        CommandSpec::new("xdg-open").arg("--").arg(uri)
    }
}

pub fn build_launch_plan(
    runner: &Runner,
    title: &str,
    install_dir: Option<&Path>,
    platform: InstallPlatform,
    spec: &ExtensionLaunchSpec,
    allowed_uri_schemes: &[String],
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    match spec {
        ExtensionLaunchSpec::Executable {
            path,
            working_dir,
            args,
            env,
        } => {
            validate_extension_env(env)?;
            let dir = install_dir
                .filter(|p| !p.as_os_str().is_empty())
                .with_context(|| format!("{title} has no install directory"))?;
            let exe_target = match &request.option {
                Some(LaunchOption::AltExe { executable }) if !executable.trim().is_empty() => {
                    executable.as_str()
                }
                _ if !request.settings.target_exe.trim().is_empty() => {
                    request.settings.target_exe.trim()
                }
                _ => path.as_str(),
            };
            let exe = confine_inside_install_dir(dir, exe_target, false)?;
            let cwd = match working_dir
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(d) => confine_inside_install_dir(dir, d, true)?,
                None => confine_inside_install_dir(
                    dir,
                    &exe.parent().unwrap_or(dir).to_string_lossy(),
                    true,
                )?,
            };
            let skip_wine = without_wine::decide(
                request.settings.no_wine,
                program_kind::of_file(&exe),
                Some(&exe),
            )?;
            let win_exe = exe
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
            let uses_wine = !request.environment.without_wine
                && !skip_wine
                && (platform.needs_wine() || (win_exe && !cfg!(windows)));

            let mut combined = args.clone();
            combined.extend(split_program_args(
                uses_wine,
                &request.settings.launcher_args,
            ));
            if let Some(LaunchOption::Basic { parameters, .. }) = &request.option {
                combined.extend(split_program_args(uses_wine, parameters));
            }
            combined.extend(request.extra_args.iter().cloned());

            let rt = &request.environment;
            let mut cmd = if uses_wine {
                let wine = rt
                    .wine
                    .as_ref()
                    .with_context(|| format!("{title} requires Wine or Proton"))?;
                let prefix = wine.exec_prefix();
                let program = prefix
                    .first()
                    .cloned()
                    .with_context(|| format!("empty Wine prefix for {title}"))?;
                CommandSpec::new(program)
                    .args(prefix.get(1..).unwrap_or(&[]))
                    .arg(exe.as_os_str())
                    .args(combined)
                    .cwd(cwd)
                    .env(
                        if wine.kind == WineKind::Proton {
                            "STEAM_COMPAT_DATA_PATH"
                        } else {
                            "WINEPREFIX"
                        },
                        wine.prefix.to_string_lossy().into_owned(),
                    )
            } else {
                ensure_executable(&exe);
                let mut base = CommandSpec::new(&exe).args(combined).cwd(cwd);
                if let Some((k, v)) =
                    without_wine::appimage_env(Some(&exe), without_wine::fuse_usable())
                {
                    base = base.env(k, v);
                }
                base
            };
            cmd = cmd
                .envs(env.iter().map(|(k, v)| (k.clone(), v.clone())))
                .envs(rt.env.iter().map(|(k, v)| (k.clone(), v.clone())))
                .env("STORE", runner.id());
            for rm in &rt.env_remove {
                cmd.env.remove(rm);
                cmd.env_remove.push(rm.clone());
            }
            Ok(LaunchPlan {
                command: cmd.wrapped(&rt.wrappers),
                track_wineserver: uses_wine,
                watch: None,
            })
        }
        ExtensionLaunchSpec::Uri { uri } => build_uri_plan(uri, allowed_uri_schemes, request),
        ExtensionLaunchSpec::Steam { app_id } => build_uri_plan(
            &crate::rom_download::validate_steam_launch(app_id)?,
            &["steam".to_owned()],
            request,
        ),
        ExtensionLaunchSpec::Emulator {
            emulator_id,
            rom_path,
            ..
        } => {
            bail!("emulator launch ({emulator_id} -> {rom_path}) requires validate_emulator_launch")
        }
    }
}

fn build_uri_plan(uri: &str, allowed: &[String], request: &LaunchRequest) -> Result<LaunchPlan> {
    let scheme = validate_launch_uri(uri, allowed)?;
    if request.settings.sandbox.is_enabled() {
        return Err(SandboxUnavailable {
            problem: SandboxProblem::ExternalLauncher {
                detail: format!("{scheme}:"),
            },
        }
        .into());
    }
    Ok(LaunchPlan {
        command: build_uri_command(uri),
        track_wineserver: false,
        watch: None,
    })
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) {}

#[cfg(unix)]
fn ensure_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    if let Ok(m) = std::fs::metadata(path)
        && m.is_file()
        && m.permissions().mode() & 0o111 == 0
        && let Err(e) = std::fs::set_permissions(
            path,
            std::fs::Permissions::from_mode(m.permissions().mode() | 0o755),
        )
    {
        tracing::warn!("chmod +x {} failed: {e}", path.display());
    }
}
