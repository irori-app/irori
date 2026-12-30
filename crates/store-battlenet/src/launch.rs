// SPDX-License-Identifier: GPL-3.0-or-later
//! Cross-platform launch planning for Battle.net games (Windows, macOS, Linux).
//!
//! - Windows (`InstallPlatform::Windows`): direct native executable from
//!   `product_config` + user arguments, or `irori-bnet-gamelogin.exe` when
//!   opt-in Battle.net login services is enabled with an `ST` token.
//! - macOS (`InstallPlatform::Mac`): direct native `.app` bundle / Mach-O
//!   executable; (`InstallPlatform::Windows`): runs via `irori-runtime`
//!   Wine/bottle (supporting `irori-bnet-gamelogin.exe` when services is on).
//! - Linux (`InstallPlatform::Windows`): runs via `irori-runtime`
//!   (Proton/GE-Proton/umu/Wine); blocks Ricochet Anti-Cheat titles with a clear
//!   error message; runs `irori-bnet-gamelogin.exe` inside the game prefix when
//!   opt-in Battle.net login services is enabled with an `ST` token.
//! - Delegated fallback: for mandatory auto-login titles (e.g. Diablo IV,
//!   Diablo II: Resurrected, Hearthstone) when login services is off or no `ST`
//!   token is available, hands off to an existing official Battle.net client on
//!   the host or Wine prefix via `--exec="launch <CODE>"`, or returns a clear
//!   actionable error instead of silently opening a black screen.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_battlenet_api::compat;
use irori_battlenet_api::product_config::mac_bundle_executable;
use irori_core::{
    ExecutableChoiceRequired, GameFilesMissing, HostPlatform, InstallPlatform, LaunchOption,
    LaunchPlan, WineKind,
    cmd_spec::{CommandSpec, split_program_args},
};
use irori_settings_schema::{AppSettings, GameSettings, LaunchRequest};

use crate::records::InstalledRecord;
use crate::{BattleNetStore, autologin};

/// Resolved direct-launch details shared between direct execution and
/// `irori-bnet-gamelogin.exe` auto-login launches.
pub(crate) struct ResolvedDirectLaunch {
    pub(crate) exe: PathBuf,
    pub(crate) cwd: PathBuf,
    pub(crate) uses_wine: bool,
    pub(crate) game_args: Vec<String>,
    pub(crate) user_args: Vec<String>,
    pub(crate) game_account: Option<String>,
    pub(crate) game_account_region: Option<String>,
}

/// Typed launch error raised when a Battle.net game requires auto-login
/// (`LoginMode::MandatoryAutoLogin`), auto-login is either off or lacks an `ST`
/// token, and no official Battle.net client is available for delegation.
///
/// The desktop and Big Picture launch error handlers intercept this error to
/// offer a 1-click "Enable and authorize auto-login" flow that automatically
/// resumes launching the game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoLoginRequired {
    pub title: String,
    pub services_enabled: bool,
}

impl AutoLoginRequired {
    /// Extract an [`AutoLoginRequired`] from an `anyhow::Error` chain, if present.
    pub fn from_error(err: &anyhow::Error) -> Option<&Self> {
        err.chain().find_map(|cause| cause.downcast_ref::<Self>())
    }
}

impl std::fmt::Display for AutoLoginRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.services_enabled {
            write!(
                f,
                "{} has no in-game sign-in screen and requires Battle.net auto-login. \
                 Open Stores -> Battle.net and click \"Authorize auto-login\", \
                 or install the official Battle.net launcher.",
                self.title
            )
        } else {
            write!(
                f,
                "{} has no in-game sign-in screen and cannot launch directly without auto-login. \
                 Open Stores -> Battle.net, enable Auto-login and click \"Authorize auto-login\", \
                 or install the official Battle.net launcher.",
                self.title
            )
        }
    }
}

impl std::error::Error for AutoLoginRequired {}

/// Discovered official Battle.net client executable and, when inside a Wine or
/// Proton prefix, the top-level prefix directory containing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OfficialClient {
    pub(crate) exe: PathBuf,
    pub(crate) prefix: Option<PathBuf>,
}

/// Standard relative locations of `Battle.net.exe` under a Windows drive root
/// or Wine `drive_c`.
const WINDOWS_CLIENT_PATHS: &[&str] = &[
    "Program Files (x86)/Battle.net/Battle.net.exe",
    "Program Files/Battle.net/Battle.net.exe",
];

/// Standard macOS path for the official Battle.net desktop app bundle.
const MACOS_CLIENT_BUNDLE: &str = "/Applications/Battle.net.app";

/// Locate an existing official Battle.net client executable on `host` (or inside
/// a Wine prefix on Linux / macOS Windows bottles). Never downloads or spawns an
/// installer, and never connects to Blizzard's private `bgs` server.
pub(crate) fn find_official_client(
    host: HostPlatform,
    override_path: Option<&Path>,
    record: Option<&InstalledRecord>,
    game_settings: Option<&GameSettings>,
    app_settings: &AppSettings,
    extra_prefixes: &[PathBuf],
) -> Option<OfficialClient> {
    if let Some(custom) = override_path {
        return resolve_client_path(host, custom).map(|exe| OfficialClient {
            prefix: crate::prefixes::infer_wine_prefix_from_path(&exe),
            exe,
        });
    }
    match host {
        HostPlatform::Windows => {
            find_windows_host_client().map(|exe| OfficialClient { exe, prefix: None })
        }
        HostPlatform::Mac => {
            if record.is_some_and(|r| r.platform == InstallPlatform::Windows) {
                find_prefix_client(record, game_settings, app_settings, extra_prefixes)
            } else {
                resolve_client_path(HostPlatform::Mac, Path::new(MACOS_CLIENT_BUNDLE))
                    .map(|exe| OfficialClient { exe, prefix: None })
            }
        }
        HostPlatform::Linux => {
            find_prefix_client(record, game_settings, app_settings, extra_prefixes)
        }
    }
}

fn resolve_client_path(host: HostPlatform, path: &Path) -> Option<PathBuf> {
    if host == HostPlatform::Mac
        && path.is_dir()
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return irori_core::platform::bundle_executable(path)
            .ok()
            .or_else(|| mac_bundle_executable(path));
    }
    path.is_file().then(|| path.to_path_buf())
}

fn find_windows_host_client() -> Option<PathBuf> {
    let roots = [
        std::env::var_os("PROGRAMFILES(X86)").map(PathBuf::from),
        std::env::var_os("PROGRAMFILES").map(PathBuf::from),
    ];
    for root in roots.into_iter().flatten() {
        let candidate = root.join("Battle.net").join("Battle.net.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let drive = Path::new(r"C:\");
    for rel in WINDOWS_CLIENT_PATHS {
        let candidate = drive.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    let program_data = std::env::var_os("PROGRAMDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    irori_battlenet_api::detect::find_agent_client_exe(&program_data, |p| PathBuf::from(p))
}

fn find_prefix_client(
    record: Option<&InstalledRecord>,
    game_settings: Option<&GameSettings>,
    app_settings: &AppSettings,
    extra_prefixes: &[PathBuf],
) -> Option<OfficialClient> {
    let mut prefixes: Vec<PathBuf> = Vec::new();
    let mut push_unique = |path: PathBuf| {
        if !path.as_os_str().is_empty() && !prefixes.contains(&path) {
            prefixes.push(path);
        }
    };
    if let Some(gs) = game_settings {
        let raw = gs.wine_prefix.trim();
        if !raw.is_empty() {
            push_unique(irori_core::paths::expand_home(raw));
        }
    }
    if let Some(prefix) = record.and_then(|r| r.store_prefix.as_deref())
        && !prefix.trim().is_empty()
    {
        push_unique(PathBuf::from(prefix));
    }
    for prefix in extra_prefixes {
        push_unique(prefix.clone());
    }
    let root = app_settings.wine_prefixes_root();
    push_unique(root.join("Battle.net"));

    for prefix in prefixes {
        if let Some(exe) = find_client_in_prefix(&prefix) {
            return Some(OfficialClient {
                exe,
                prefix: Some(prefix),
            });
        }
    }
    None
}

/// Locate `Battle.net.exe` inside a Wine (`drive_c`) or Proton (`pfx/drive_c`) prefix.
pub(crate) fn find_client_in_prefix(prefix: &Path) -> Option<PathBuf> {
    for drive in [prefix.join("drive_c"), prefix.join("pfx").join("drive_c")] {
        for rel in WINDOWS_CLIENT_PATHS {
            let candidate = drive.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    irori_battlenet_api::detect::find_agent_client_in_wine_prefix(prefix)
}

/// Whether `app_name` should delegate launch to an official Battle.net client.
///
/// Delegation triggers for mandatory auto-login titles when online, no custom
/// `target_exe` override is set, the title is not Ricochet-blocked on Linux,
/// and an official Battle.net client is present on host/prefix.
pub(crate) fn should_delegate_launch(
    host: HostPlatform,
    product_code: &str,
    settings: &GameSettings,
    offline: bool,
    client_available: bool,
) -> bool {
    if offline || !client_available || !settings.target_exe.trim().is_empty() {
        return false;
    }
    if host == HostPlatform::Linux && compat::is_linux_blocked(product_code) {
        return false;
    }
    compat::requires_auto_login(product_code)
}

/// Build the [`LaunchPlan`] for `record` on `host` without BGS auto-login.
pub(crate) fn build_plan_for_host(
    host: HostPlatform,
    record: &InstalledRecord,
    request: &LaunchRequest,
    official_client: Option<&OfficialClient>,
    services_enabled: bool,
) -> Result<LaunchPlan> {
    check_host_and_install(host, record)?;

    if let Some(client) = official_client
        && should_delegate_launch(
            host,
            &record.product_code,
            &request.settings,
            request.offline,
            true,
        )
    {
        return build_delegated_plan(host, record, request, client);
    }

    if !request.offline
        && request.settings.target_exe.trim().is_empty()
        && compat::requires_auto_login(&record.product_code)
    {
        return Err(missing_autologin_error(host, record, services_enabled));
    }

    let install = Path::new(&record.install_path);
    build_direct_plan(host, record, request, install)
}

/// Validate host anti-cheat compatibility and confirm the install folder exists.
pub(crate) fn check_host_and_install(host: HostPlatform, record: &InstalledRecord) -> Result<()> {
    if host == HostPlatform::Linux && compat::is_linux_blocked(&record.product_code) {
        bail!(
            "{} uses Ricochet Anti-Cheat and cannot run on Linux/Proton.",
            record.title
        );
    }

    let install = Path::new(&record.install_path);
    if !install.is_dir() {
        return Err(GameFilesMissing {
            title: record.title.clone(),
            path: Some(install.to_path_buf()),
        }
        .into());
    }
    Ok(())
}

fn missing_autologin_error(
    host: HostPlatform,
    record: &InstalledRecord,
    services_enabled: bool,
) -> anyhow::Error {
    if host == HostPlatform::Mac && record.platform == InstallPlatform::Mac {
        return anyhow::anyhow!(
            "{} requires Battle.net auto-login. Native macOS builds require the official \
             Battle.net app at {MACOS_CLIENT_BUNDLE}.",
            record.title
        );
    }
    anyhow::Error::new(AutoLoginRequired {
        title: record.title.clone(),
        services_enabled,
    })
}

/// Build a [`LaunchPlan`] that runs `irori-bnet-gamelogin.exe <login_json>`
/// (inside Wine/Proton on Linux/macOS-Wine or natively on Windows).
pub(crate) fn build_autologin_plan(
    record: &InstalledRecord,
    request: &LaunchRequest,
    helper_exe: &Path,
    login_json: &Path,
    cwd: PathBuf,
    uses_wine: bool,
) -> Result<LaunchPlan> {
    let login_arg = autologin::format_windows_path(login_json, uses_wine);
    let env = &request.environment;
    let command = if uses_wine {
        build_wine_command(&record.title, helper_exe, vec![login_arg], cwd, env)?
    } else {
        ensure_executable(helper_exe);
        CommandSpec::new(helper_exe).arg(login_arg).cwd(cwd)
    };
    Ok(LaunchPlan {
        command: finalize_command(command, env),
        track_wineserver: uses_wine,
        watch: None,
    })
}

fn build_delegated_plan(
    host: HostPlatform,
    record: &InstalledRecord,
    request: &LaunchRequest,
    client: &OfficialClient,
) -> Result<LaunchPlan> {
    let launch_code = compat::launch_code(&record.product_code).unwrap_or(&record.product_code);
    let exec_arg = format!("--exec=launch {launch_code}");
    let env = &request.environment;
    let client_is_windows = client
        .exe
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"));
    let uses_wine = !env.without_wine && host != HostPlatform::Windows && client_is_windows;

    let mut args = vec![exec_arg];
    args.extend(split_program_args(
        uses_wine,
        &request.settings.launcher_args,
    ));
    args.extend(request.extra_args.iter().cloned());

    let cwd = client
        .exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from(&record.install_path));

    let command = if uses_wine {
        build_wine_command_with_prefix(
            &record.title,
            &client.exe,
            args,
            cwd,
            env,
            client.prefix.as_deref(),
        )?
    } else {
        ensure_executable(&client.exe);
        CommandSpec::new(&client.exe).args(args).cwd(cwd)
    };

    Ok(LaunchPlan {
        command: finalize_command(command, env),
        track_wineserver: uses_wine,
        watch: None,
    })
}

/// Resolve the game executable, working directory, Wine usage, and arguments
/// for direct or `irori-bnet-gamelogin.exe` launches.
pub(crate) fn resolve_direct_launch(
    host: HostPlatform,
    record: &InstalledRecord,
    request: &LaunchRequest,
    install: &Path,
) -> Result<ResolvedDirectLaunch> {
    let title = &record.title;
    let mut arg_lines = vec![request.settings.launcher_args.as_str()];
    let mut exe_override = None;
    let (game_account, game_account_region) =
        match autologin::extract_game_account_selection(request.option.as_ref()) {
            Some((name, region)) => (Some(name), region),
            None => (None, None),
        };
    match &request.option {
        Some(LaunchOption::Basic { parameters, .. })
            if !autologin::is_game_account_option(parameters) =>
        {
            arg_lines.push(parameters);
        }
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

    let raw_exe = match &exe_override {
        Some(chosen) => record.resolve(chosen),
        None => match record.executable_path() {
            Some(path) => path,
            None => return Err(ExecutableChoiceRequired::missing(title).into()),
        },
    };
    if !raw_exe.exists() {
        if exe_override.is_none() {
            return Err(ExecutableChoiceRequired::missing(title).into());
        }
        bail!(
            "The program of {title} was not found at {}",
            raw_exe.display()
        );
    }

    let exe = resolve_mac_bundle_if_needed(host, record.platform, raw_exe)?;
    let cwd = exe
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| install.to_path_buf());

    let uses_wine = needs_wine_for_host(
        host,
        record.platform,
        &exe,
        request.environment.without_wine,
    );

    let game_args = record.launch_arguments.clone();
    let mut user_args: Vec<String> = arg_lines
        .iter()
        .flat_map(|line| split_program_args(uses_wine, line))
        .collect();
    user_args.extend(request.extra_args.iter().cloned());

    Ok(ResolvedDirectLaunch {
        exe,
        cwd,
        uses_wine,
        game_args,
        user_args,
        game_account,
        game_account_region,
    })
}

fn build_direct_plan(
    host: HostPlatform,
    record: &InstalledRecord,
    request: &LaunchRequest,
    install: &Path,
) -> Result<LaunchPlan> {
    let resolved = resolve_direct_launch(host, record, request, install)?;
    let mut args = resolved.game_args;
    args.extend(resolved.user_args);

    let env = &request.environment;
    let command = if resolved.uses_wine {
        build_wine_command(&record.title, &resolved.exe, args, resolved.cwd, env)?
    } else {
        ensure_executable(&resolved.exe);
        CommandSpec::new(&resolved.exe).args(args).cwd(resolved.cwd)
    };

    Ok(LaunchPlan {
        command: finalize_command(command, env),
        track_wineserver: resolved.uses_wine,
        watch: None,
    })
}

fn resolve_mac_bundle_if_needed(
    host: HostPlatform,
    platform: InstallPlatform,
    exe: PathBuf,
) -> Result<PathBuf> {
    let is_app_bundle = exe.is_dir()
        && exe
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"));
    if (host == HostPlatform::Mac || platform == InstallPlatform::Mac) && is_app_bundle {
        if let Ok(inner) = irori_core::platform::bundle_executable(&exe) {
            return Ok(inner);
        }
        if let Some(inner) = mac_bundle_executable(&exe) {
            return Ok(inner);
        }
        bail!(
            "Could not resolve a runnable Mach-O executable inside {}",
            exe.display()
        );
    }
    Ok(exe)
}

pub(crate) fn needs_wine_for_host(
    host: HostPlatform,
    platform: InstallPlatform,
    exe: &Path,
    without_wine: bool,
) -> bool {
    if without_wine {
        return false;
    }
    match host {
        HostPlatform::Windows => false,
        HostPlatform::Mac => {
            platform == InstallPlatform::Windows
                || exe
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("bat"))
        }
        HostPlatform::Linux => platform != InstallPlatform::Linux,
    }
}

pub(crate) fn build_wine_command(
    title: &str,
    exe: &Path,
    args: Vec<String>,
    cwd: PathBuf,
    env: &irori_core::LaunchEnvironment,
) -> Result<CommandSpec> {
    build_wine_command_with_prefix(title, exe, args, cwd, env, None)
}

fn build_wine_command_with_prefix(
    title: &str,
    exe: &Path,
    args: Vec<String>,
    cwd: PathBuf,
    env: &irori_core::LaunchEnvironment,
    prefix_override: Option<&Path>,
) -> Result<CommandSpec> {
    let wine = env.wine.as_ref().with_context(|| {
        format!("{title} is a Windows game, but no Wine or Proton version is configured")
    })?;
    let prefix_cmd = wine.exec_prefix();
    let Some((program, rest)) = prefix_cmd.split_first() else {
        bail!("Configured Wine/Proton runtime has an empty command for {title}");
    };
    let effective_prefix = prefix_override.unwrap_or(wine.prefix.as_path());
    let prefix_dir = effective_prefix.to_string_lossy().into_owned();
    let command = CommandSpec::new(program)
        .args(rest)
        .arg(exe.as_os_str())
        .args(args)
        .cwd(cwd);
    if wine.kind == WineKind::Proton {
        Ok(command.env("STEAM_COMPAT_DATA_PATH", prefix_dir))
    } else {
        Ok(command.env("WINEPREFIX", prefix_dir))
    }
}

pub(crate) fn finalize_command(
    mut command: CommandSpec,
    env: &irori_core::LaunchEnvironment,
) -> CommandSpec {
    // Preserve any explicit prefix override written by `build_wine_command_with_prefix`
    // over the game's default prefix from `env.env`.
    for (k, v) in &env.env {
        if (k == "WINEPREFIX" || k == "STEAM_COMPAT_DATA_PATH") && command.env.contains_key(k) {
            continue;
        }
        command.env.insert(k.clone(), v.clone());
    }
    command.env.insert("STORE".into(), "battlenet".into());
    for key in &env.env_remove {
        command.env_remove.push(key.clone());
    }
    command.wrapped(&env.wrappers)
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
            tracing::warn!("marking {} executable failed: {e}", path.display());
        }
    }
}

impl BattleNetStore {
    pub(crate) async fn find_client_for(
        &self,
        code: &str,
        game_settings: Option<GameSettings>,
    ) -> Result<Option<OfficialClient>> {
        let host = self.host();
        let rec = self.record(code);
        let app_settings = (self.settings)();
        let override_path = self.endpoints.official_client_override.clone();
        let extra_prefixes = self.wine_prefixes_to_scan();
        irori_core_io::store_helpers::blocking(move || {
            find_official_client(
                host,
                override_path.as_deref(),
                rec.as_ref(),
                game_settings.as_ref(),
                &app_settings,
                &extra_prefixes,
            )
        })
        .await
    }
}
