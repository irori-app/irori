//! Mode 2 (`ExtensionLaunchSpec`) launch validation and command assembly.
//!
//! - `Executable`: confines both the executable path and `working_dir` inside
//!   the game's registered install directory (canonicalized, blocking traversal
//!   and symlink escape), rejects dangerous environment variables
//!   case-insensitively, and delegates Wine/native execution setup to
//!   `irori-runtime`.
//! - `Uri`: validates RFC 3986 scheme against `permissions.launch_uri_schemes`
//!   and the global scheme blocklist, fails closed if the game sandbox is
//!   active, and constructs a shell-free opener command passing `--` on Unix.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{
    InstallPlatform, LaunchOption, LaunchPlan, Runner, SandboxProblem, SandboxUnavailable,
    WineKind,
    cmd_spec::{CommandSpec, split_program_args},
    program_kind,
};
use irori_runtime::{windows_uri, without_wine};
use irori_settings_schema::LaunchRequest;

use crate::records::ExtensionLaunchSpec;

/// Globally blocked URI schemes that an extension may never invoke, even if
/// declared in `permissions.launch_uri_schemes`.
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

const DANGEROUS_ENV_EXACT: &[&str] = &[
    "ALL_PROXY",
    "BASH_ENV",
    "COMSPEC",
    "DOTNET_STARTUP_HOOKS",
    "ENV",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "IFS",
    "JAVA_TOOL_OPTIONS",
    "NODE_OPTIONS",
    "NO_PROXY",
    "PATH",
    "PERL5OPT",
    "PROMPT_COMMAND",
    "PYTHONPATH",
    "PYTHONSTARTUP",
    "RUBYOPT",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "VK_ADD_LAYER_PATH",
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LAYER_PATH",
    "WINEDLLOVERRIDES",
    "WINELOADER",
    "WINESERVER",
];

/// Returns `true` if `name` is a dangerous or malformed environment variable
/// key that extensions are prohibited from setting (case-insensitive).
pub fn is_dangerous_env_var(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('=') || trimmed.contains('\0') {
        return true;
    }
    let upper = trimmed.to_ascii_uppercase();
    if upper.starts_with("LD_") || upper.starts_with("DYLD_") {
        return true;
    }
    DANGEROUS_ENV_EXACT.contains(&upper.as_str())
}

/// Validate an extension-supplied external `install_path` (for non-managed
/// local launcher adapters) before confining executables inside it.
///
/// Enforces:
/// 1. Bidirectional disjointness from Irori's config/data/cache/state dirs.
/// 2. `fs_guard::check_deletable` (blocks `/`, depth < 2, system roots,
///    `$HOME`, and direct children of `$HOME`).
/// 3. Containment inside a granted `permissions.fs_read_roots` entry after
///    rejecting symlinks and canonicalizing both paths.
pub fn validate_external_install_dir(
    dir: &Path,
    paths: &irori_core::Paths,
    granted_roots: &[String],
) -> Result<()> {
    irori_core_io::fs_guard::check_outside_paths(dir, paths)?;
    let policy = irori_extensions::ConfinedFsPolicy::from_paths(paths);
    let protected = vec![
        paths.config.clone(),
        paths.data.clone(),
        paths.cache.clone(),
        paths.state_dir().to_path_buf(),
    ];
    irori_core_io::fs_guard::check_deletable(dir, policy.home_dir.as_deref(), &protected)
        .with_context(|| {
            format!(
                "extension-supplied install directory `{}` is not permitted",
                dir.display()
            )
        })?;
    if granted_roots.is_empty() {
        bail!(
            "extension-supplied install directory `{}` requires a matching permissions.fs_read_roots grant",
            dir.display()
        );
    }
    if std::fs::symlink_metadata(dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        bail!(
            "extension-supplied install directory `{}` must not be a symlink",
            dir.display()
        );
    }
    let canonical_dir = std::fs::canonicalize(dir).with_context(|| {
        format!(
            "extension-supplied install directory `{}` does not exist",
            dir.display()
        )
    })?;
    if !canonical_dir.is_dir() {
        bail!(
            "extension-supplied install directory `{}` is not a directory",
            dir.display()
        );
    }
    let in_granted_root = granted_roots.iter().any(|raw_root| {
        let root_path = Path::new(raw_root);
        if !root_path.is_absolute()
            || root_path.components().any(|c| c == Component::ParentDir)
            || irori_core_io::fs_guard::check_outside_paths(root_path, paths).is_err()
        {
            return false;
        }
        if std::fs::symlink_metadata(root_path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(true)
        {
            return false;
        }
        std::fs::canonicalize(root_path)
            .ok()
            .is_some_and(|canonical_root| canonical_dir.starts_with(&canonical_root))
    });
    if !in_granted_root {
        bail!(
            "extension-supplied install directory `{}` is outside granted permissions.fs_read_roots",
            dir.display()
        );
    }
    Ok(())
}

/// Reject any dangerous environment variable in `env` before launch.
pub fn validate_extension_env(env: &BTreeMap<String, String>) -> Result<()> {
    for (key, value) in env {
        if is_dangerous_env_var(key) {
            bail!("extension launch rejected dangerous environment variable `{key}`");
        }
        if value.contains('\0') {
            bail!("extension launch rejected NUL byte in environment variable `{key}`");
        }
    }
    Ok(())
}

/// Resolve and confine `raw_target` strictly inside `install_dir` after
/// canonicalizing symlinks. Rejects empty paths, `..` traversal, missing
/// targets, wrong file types, and symlink escapes outside `install_dir`.
pub fn confine_inside_install_dir(
    install_dir: &Path,
    raw_target: &str,
    expect_dir: bool,
) -> Result<PathBuf> {
    let trimmed = raw_target.trim();
    if trimmed.is_empty() {
        bail!("extension launch path must not be empty");
    }
    let canonical_root = std::fs::canonicalize(install_dir)
        .with_context(|| format!("game install directory missing: {}", install_dir.display()))?;
    if !canonical_root.is_dir() {
        bail!(
            "game install path is not a directory: {}",
            install_dir.display()
        );
    }

    let candidate = Path::new(trimmed);
    if candidate.components().any(|c| c == Component::ParentDir) {
        bail!("extension launch path `{trimmed}` must not contain parent traversal (`..`)");
    }
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        canonical_root.join(candidate)
    };
    let canonical_target = std::fs::canonicalize(&joined).with_context(|| {
        format!(
            "extension launch target `{}` does not exist",
            joined.display()
        )
    })?;
    if !canonical_target.starts_with(&canonical_root) {
        bail!(
            "extension launch target `{}` escapes registered install directory `{}`",
            canonical_target.display(),
            canonical_root.display()
        );
    }
    if expect_dir {
        if !canonical_target.is_dir() {
            bail!(
                "extension launch working_dir `{}` is not a directory",
                canonical_target.display()
            );
        }
    } else {
        let is_mac_app_bundle = cfg!(target_os = "macos")
            && canonical_target.is_dir()
            && canonical_target
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if !canonical_target.is_file() && !is_mac_app_bundle {
            bail!(
                "extension launch executable `{}` is not a regular file",
                canonical_target.display()
            );
        }
    }
    Ok(canonical_target)
}

/// Validate a Mode 2 `Uri` against syntax limits, `BLOCKED_URI_SCHEMES`, and
/// `allowed_uri_schemes`. Returns the validated lowercase scheme.
pub fn validate_launch_uri(uri: &str, allowed_uri_schemes: &[String]) -> Result<String> {
    if uri.is_empty() {
        bail!("extension launch URI must not be empty");
    }
    if uri.len() > windows_uri::MAX_LEN {
        bail!(
            "extension launch URI exceeds maximum length of {} bytes",
            windows_uri::MAX_LEN
        );
    }
    if uri.starts_with('-') {
        bail!("extension launch URI must not start with `-`");
    }
    if uri
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`'))
    {
        bail!("extension launch URI contains disallowed whitespace, control, or quote characters");
    }
    let Some(scheme) = windows_uri::scheme(uri) else {
        bail!("extension launch URI has an invalid RFC 3986 scheme");
    };
    let body = uri.get(scheme.len() + 1..).unwrap_or("");
    if body.is_empty() {
        bail!("extension launch URI `{scheme}:` has an empty target");
    }
    if BLOCKED_URI_SCHEMES.contains(&scheme.as_str()) {
        bail!("extension launch URI scheme `{scheme}` is globally blocked");
    }
    if !allowed_uri_schemes
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(&scheme))
    {
        bail!(
            "extension launch URI scheme `{scheme}` is not granted in permissions.launch_uri_schemes"
        );
    }
    Ok(scheme)
}

/// Build a shell-free OS command to invoke a validated external URI, passing
/// `--` before the URI argument on Unix platforms.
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

/// Validate `spec` and assemble the final [`LaunchPlan`] for `request`.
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
        } => build_executable_plan(
            ExecutableInputs {
                runner,
                title,
                install_dir,
                platform,
                raw_exe: path,
                raw_working_dir: working_dir.as_deref(),
                ext_args: args,
                ext_env: env,
            },
            request,
        ),
        ExtensionLaunchSpec::Uri { uri } => build_uri_plan(uri, allowed_uri_schemes, request),
    }
}

struct ExecutableInputs<'a> {
    runner: &'a Runner,
    title: &'a str,
    install_dir: Option<&'a Path>,
    platform: InstallPlatform,
    raw_exe: &'a str,
    raw_working_dir: Option<&'a str>,
    ext_args: &'a [String],
    ext_env: &'a BTreeMap<String, String>,
}

fn build_executable_plan(
    inputs: ExecutableInputs<'_>,
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    let ExecutableInputs {
        runner,
        title,
        install_dir,
        platform,
        raw_exe,
        raw_working_dir,
        ext_args,
        ext_env,
    } = inputs;
    validate_extension_env(ext_env)?;

    let install_dir = install_dir
        .filter(|p| !p.as_os_str().is_empty())
        .with_context(|| format!("{title} has no registered install directory"))?;

    let exe_target = select_executable_target(raw_exe, request);
    let exe = confine_inside_install_dir(install_dir, &exe_target, false)?;
    let cwd = match raw_working_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(dir) => confine_inside_install_dir(install_dir, dir, true)?,
        None => {
            let parent = exe.parent().unwrap_or(install_dir);
            confine_inside_install_dir(install_dir, &parent.to_string_lossy(), true)?
        }
    };

    let detected_kind = program_kind::of_file(&exe);
    let skip_wine = without_wine::decide(request.settings.no_wine, detected_kind, Some(&exe))?;
    let windows_exe = exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
    let uses_wine = !request.environment.without_wine
        && !skip_wine
        && (platform.needs_wine() || (windows_exe && !cfg!(windows)));

    let mut combined_args: Vec<String> = ext_args.to_vec();
    let mut arg_lines = vec![request.settings.launcher_args.as_str()];
    if let Some(LaunchOption::Basic { parameters, .. }) = &request.option {
        arg_lines.push(parameters.as_str());
    }
    for line in arg_lines {
        combined_args.extend(split_program_args(uses_wine, line));
    }
    combined_args.extend(request.extra_args.iter().cloned());

    let runtime_env = &request.environment;
    let mut command = if uses_wine {
        let wine = runtime_env.wine.as_ref().with_context(|| {
            format!("{title} is a Windows game, but no Wine or Proton version is configured")
        })?;
        let prefix = wine.exec_prefix();
        let Some(program) = prefix.first().cloned() else {
            bail!("Wine launch prefix is empty for {title}");
        };
        let rest_prefix = prefix.get(1..).unwrap_or(&[]);
        let prefix_dir = wine.prefix.to_string_lossy().into_owned();
        let base = CommandSpec::new(program)
            .args(rest_prefix)
            .arg(exe.as_os_str())
            .args(combined_args)
            .cwd(cwd);
        if wine.kind == WineKind::Proton {
            base.env("STEAM_COMPAT_DATA_PATH", prefix_dir)
        } else {
            base.env("WINEPREFIX", prefix_dir)
        }
    } else {
        ensure_executable(&exe);
        let mut base = CommandSpec::new(&exe).args(combined_args).cwd(cwd);
        if let Some((k, v)) = without_wine::appimage_env(Some(&exe), without_wine::fuse_usable()) {
            base = base.env(k, v);
        }
        base
    };

    // Apply validated extension env first so Irori's runtime environment always wins.
    command = command
        .envs(ext_env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .envs(runtime_env.env.iter().map(|(k, v)| (k.clone(), v.clone())))
        .env("STORE", runner.id());
    for removed in &runtime_env.env_remove {
        command.env.remove(removed);
        command.env_remove.push(removed.clone());
    }
    command = command.wrapped(&runtime_env.wrappers);

    Ok(LaunchPlan {
        command,
        track_wineserver: uses_wine,
        watch: None,
    })
}

fn build_uri_plan(
    uri: &str,
    allowed_uri_schemes: &[String],
    request: &LaunchRequest,
) -> Result<LaunchPlan> {
    let scheme = validate_launch_uri(uri, allowed_uri_schemes)?;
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

fn select_executable_target(raw_exe: &str, request: &LaunchRequest) -> String {
    if let Some(LaunchOption::AltExe { executable }) = &request.option
        && !executable.trim().is_empty()
    {
        return executable.clone();
    }
    let user_override = request.settings.target_exe.trim();
    if !user_override.is_empty() {
        return user_override.to_string();
    }
    raw_exe.to_string()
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
        if mode & 0o111 == 0
            && let Err(e) =
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | 0o755))
        {
            tracing::warn!("making {} executable failed: {e}", path.display());
        }
    }
}
