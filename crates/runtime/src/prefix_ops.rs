//! Running commands/URIs inside a game's Wine prefix, prefix path resolution,
//! prefix lifecycle (`kill_*` / `wait_*`), and prefix management tools.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use irori_core::process::ExecResult;
use irori_core::{AppSettings, GameInfo, GameSettings, OpContext, WineInstallation, WineKind};

use crate::discovery;
use crate::env;
use crate::locations;
use crate::prefix::{self, WineCommand, WineContext};
use crate::tools::{self, DxTool, PrefixProfileReport};
use crate::windows_uri;
use crate::{ACTIVE, Target, fingerprint, wine_context, with_wine};

/// A Windows command or URI prepared to run inside a game's Wine prefix,
/// ready for the caller to spawn and track.
#[derive(Debug, Clone)]
pub struct PreparedPrefixCommand {
    pub command: irori_core::process::CommandSpec,
    pub wine: WineInstallation,
    pub prefix: PathBuf,
}

const SYSTEM_MOUNT_ROOTS: &[&str] = &[
    "/bin", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/proc", "/sbin", "/sys", "/usr",
];

fn host_path_from_arg(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 3
        && matches!(bytes.first(), Some(b'Z' | b'z'))
        && bytes.get(1) == Some(&b':')
        && matches!(bytes.get(2), Some(b'\\' | b'/'))
    {
        let rest = trimmed.get(2..)?.replace('\\', "/");
        return Some(PathBuf::from(rest));
    }
    if trimmed.starts_with('/')
        && !trimmed.contains('\\')
        && trimmed.get(1..).is_some_and(|rest| rest.contains('/'))
    {
        return Some(PathBuf::from(trimmed));
    }
    None
}

fn mount_dir_for_candidate(p: &Path) -> Option<PathBuf> {
    let text = p.to_string_lossy();
    if !text.starts_with('/') {
        return None;
    }
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let p = Path::new(trimmed);
    let dir = if p.is_dir() {
        p.to_path_buf()
    } else if p.is_file() {
        p.parent()?.to_path_buf()
    } else if let Some(parent) = p.parent().filter(|parent| parent.is_dir()) {
        parent.to_path_buf()
    } else if p.extension().is_some() {
        p.parent()?.to_path_buf()
    } else {
        p.to_path_buf()
    };
    let dir_str = dir.to_string_lossy();
    let dir_clean = dir_str.trim_end_matches('/');
    if dir_clean.is_empty()
        || SYSTEM_MOUNT_ROOTS
            .iter()
            .any(|root| dir_clean == *root || dir_clean.starts_with(&format!("{root}/")))
    {
        return None;
    }
    Some(PathBuf::from(dir_clean))
}

/// Collect host directories referenced by `argv` (both Unix paths and Wine
/// `Z:\...` arguments such as `/DIR=Z:\mnt\games\Foo` or
/// `/LOADINF=Z:\mnt\games\setup.inf`) plus `extra` paths, deduplicated and
/// colon-separated for `STEAM_COMPAT_MOUNTS`, omitting paths already inside
/// `home`.
pub(crate) fn compat_mounts_for_args(
    argv: &[String],
    extra: &[&Path],
    home: Option<&Path>,
) -> Option<String> {
    let mut mounts: Vec<String> = Vec::new();
    let mut push_path = |candidate: &Path| {
        let Some(dir) = mount_dir_for_candidate(candidate) else {
            return;
        };
        if home.is_some_and(|h| !h.as_os_str().is_empty() && dir.starts_with(h)) {
            return;
        }
        let s = dir.to_string_lossy().into_owned();
        if !mounts.contains(&s) {
            mounts.push(s);
        }
    };

    for path in extra {
        push_path(path);
    }
    for arg in argv {
        if let Some((_, value)) = arg.split_once('=') {
            if let Some(path) = host_path_from_arg(value) {
                push_path(&path);
            }
            continue;
        }
        if let Some(path) = host_path_from_arg(arg) {
            push_path(&path);
        }
    }

    (!mounts.is_empty()).then(|| mounts.join(":"))
}

fn build_prefix_command(
    target: Target<'_>,
    argv: Vec<String>,
    wait: bool,
    wc: &WineContext,
) -> WineCommand {
    build_prefix_command_with_home(target, argv, wait, wc, dirs::home_dir().as_deref())
}

pub(crate) fn build_prefix_command_with_home(
    target: Target<'_>,
    argv: Vec<String>,
    wait: bool,
    wc: &WineContext,
    home: Option<&Path>,
) -> WineCommand {
    let original_install = target.game.install_path();
    let mut cmd = WineCommand::new(argv);
    cmd.env = env::wrapper_env(target.id);
    prefix::apply_umu_game_id(&mut cmd.env, wc);
    cmd.install_path = original_install.clone();
    cmd.game_id = target.folder_id();
    if let Some(file) = cmd.argv.iter().find_map(|arg| {
        let p = Path::new(arg);
        (p.is_absolute() && p.is_file()).then_some(p)
    }) {
        cmd.cwd = file.parent().map(Path::to_path_buf);
    }
    if wait {
        cmd.wait = true;
        cmd.verb = "waitforexitandrun";
        cmd.run_step = Some("Running installer");
        // Point Proton's game drive (`S:`) at `<prefix>/drive_c` while an
        // installer runs so installers defaulting to `S:\Games\<Title>` (such as
        // FitGirl repacks) avoid root-owned `/home` on Btrfs `/home` subvolumes.
        let drive_c = wc.wine_prefix_dir().join("drive_c");
        let dc = drive_c.to_string_lossy().into_owned();
        cmd.install_path = Some(drive_c);
        cmd.env.insert("STEAM_COMPAT_LIBRARY_PATHS".into(), dc);
    } else {
        cmd.detach = true;
    }
    if wc.is_proton() || wc.uses_umu {
        let mut extra: Vec<&Path> = Vec::new();
        if let Some(dir) = cmd.cwd.as_deref() {
            extra.push(dir);
        }
        if let Some(dir) = original_install.as_deref() {
            extra.push(dir);
        }
        if let Some(mounts) = compat_mounts_for_args(&cmd.argv, &extra, home) {
            cmd.env.insert("STEAM_COMPAT_MOUNTS".into(), mounts);
        }
    }
    cmd
}

/// Prepare a Windows command (an `.exe`, `.msi`, `.bat`, `winecfg`, `regedit`…)
/// to run inside the game's prefix without spawning it yet, so the caller can
/// spawn, log, and track it like a running session.
pub async fn prepare_in_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    argv: Vec<String>,
    ctx: OpContext,
) -> Result<PreparedPrefixCommand> {
    if argv.is_empty() {
        bail!("nothing to run");
    }
    let wc = Box::pin(prefix::wine_context_for_target(
        app, settings, target, &ctx, false,
    ))
    .await?;
    let effective = with_wine(settings, &wc.wine);
    let cmd = build_prefix_command(target, argv, false, &wc);
    ACTIVE
        .lock()
        .insert(fingerprint(settings), (wc.wine.clone(), wc.prefix.clone()));
    let command = Box::pin(prefix::prepare_wine_spec(app, &effective, &wc, &cmd, &ctx)).await?;
    Box::pin(prefix::dpi::apply_wine_dpi_best_effort(
        app, &effective, &wc, &ctx,
    ))
    .await?;
    Ok(PreparedPrefixCommand {
        command,
        wine: wc.wine,
        prefix: wc.prefix,
    })
}

/// Prepare a forwarded URI (`ddnet:…`) to open inside the game's prefix without
/// spawning it yet, so the caller can spawn, log, and track it.
pub async fn prepare_uri_in_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    uri: &str,
    ctx: OpContext,
) -> Result<PreparedPrefixCommand> {
    if !windows_uri::is_forwarded_uri(uri) {
        bail!("Irori doesn't open this kind of link in a Wine prefix");
    }
    let wc = Box::pin(wine_context(app, settings, target.game, &ctx, false)).await?;
    let effective = with_wine(settings, &wc.wine);
    let mut cmd = windows_uri::wine_command(&wc, uri);
    let mut env = env::wrapper_env(target.id);
    env.append(&mut cmd.env);
    cmd.env = env;
    cmd.install_path = target.game.install_path();
    cmd.game_id = target.folder_id();
    cmd.detach = true;
    ACTIVE
        .lock()
        .insert(fingerprint(settings), (wc.wine.clone(), wc.prefix.clone()));
    let command = Box::pin(prefix::prepare_wine_spec(app, &effective, &wc, &cmd, &ctx)).await?;
    Box::pin(prefix::dpi::apply_wine_dpi_best_effort(
        app, &effective, &wc, &ctx,
    ))
    .await?;
    Ok(PreparedPrefixCommand {
        command,
        wine: wc.wine,
        prefix: wc.prefix,
    })
}

/// Run a Windows command inside the game's prefix (winecfg, regedit, an exe).
/// When `wait` is false, returns as soon as the process started.
pub async fn run_in_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    argv: Vec<String>,
    wait: bool,
    ctx: OpContext,
) -> Result<ExecResult> {
    if argv.is_empty() {
        bail!("nothing to run");
    }
    let wc = Box::pin(prefix::wine_context_for_target(
        app, settings, target, &ctx, false,
    ))
    .await?;
    let effective = with_wine(settings, &wc.wine);
    if prefix::prefix_complete(&wc) {
        Box::pin(prefix::dpi::apply_wine_dpi_best_effort(
            app, &effective, &wc, &ctx,
        ))
        .await?;
    }
    let cmd = build_prefix_command(target, argv, wait, &wc);
    Box::pin(prefix::run_wine(app, &effective, &wc, cmd, &ctx)).await
}

/// Open a link of another program's scheme in the game's prefix with
/// Wine's `start` ([`windows_uri::wine_command`]), so the Windows program
/// that registered the scheme there takes it. Returns once it has started.
pub async fn open_uri_in_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    uri: &str,
    ctx: OpContext,
) -> Result<ExecResult> {
    if !windows_uri::is_forwarded_uri(uri) {
        bail!("Irori doesn't open this kind of link in a Wine prefix");
    }
    let wc = Box::pin(wine_context(app, settings, target.game, &ctx, false)).await?;
    let effective = with_wine(settings, &wc.wine);
    let mut cmd = windows_uri::wine_command(&wc, uri);
    let mut env = env::wrapper_env(target.id);
    env.append(&mut cmd.env);
    cmd.env = env;
    cmd.install_path = target.game.install_path();
    cmd.game_id = target.folder_id();
    cmd.detach = true;
    prefix::run_wine(app, &effective, &wc, cmd, &ctx).await
}

/// Settings-only lookup of the build and prefix of a game (explicit prefix
/// setting, else the prefix its last launch used).
pub(crate) fn resolve_for_settings(settings: &GameSettings) -> Option<(WineInstallation, PathBuf)> {
    let recorded = ACTIVE.lock().get(&fingerprint(settings)).cloned();
    let prefix =
        if settings.wine_prefix.is_empty() || settings.wine_version.kind == WineKind::Crossover {
            recorded.as_ref().map(|(_, p)| p.clone())?
        } else {
            irori_core::paths::expand_home(&settings.wine_prefix)
        };
    let wine = if discovery::is_usable(&settings.wine_version) {
        settings.wine_version.clone()
    } else {
        recorded.map(|(w, _)| w)?
    };
    Some((wine, prefix))
}

/// Kill every process in the prefix (`wineserver -k`).
pub async fn kill_prefix(settings: &GameSettings) -> Result<()> {
    match resolve_for_settings(settings) {
        Some((wine, prefix)) => prefix::kill(&wine, &prefix).await,
        None => {
            tracing::debug!("kill_prefix: prefix unknown for these settings");
            Ok(())
        }
    }
}

/// Kill every process in a specific Wine build and prefix (`wineserver -k`).
pub async fn kill_wine_prefix(wine: &WineInstallation, prefix: &Path) -> Result<()> {
    prefix::kill(wine, prefix).await
}

/// Kill every process in a game's prefix, resolving the default prefix from
/// the game (preferred over [`kill_prefix`]).
pub async fn kill_game_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    game: &GameInfo,
) -> Result<()> {
    let prefix = prefix_path(app, settings, game);
    let wine = if discovery::is_usable(&settings.wine_version) {
        settings.wine_version.clone()
    } else if discovery::is_usable(&app.game.wine_version) {
        app.game.wine_version.clone()
    } else if let Some((recorded, _)) = ACTIVE
        .lock()
        .get(&fingerprint(settings))
        .cloned()
        .filter(|(w, _)| discovery::is_usable(w))
    {
        recorded
    } else {
        app.game.wine_version.clone()
    };
    prefix::kill(&wine, &prefix).await
}

pub use crate::prefix_paths::{
    default_prefix, effective_default_prefix, prefixes_root, shared_default_prefix,
    suggested_shared_prefix,
};

/// The prefixes directly inside `root` (folders holding an initialised
/// prefix, flat or Proton's `pfx/`), sorted by name. Reads the folder; call
/// off the UI thread.
pub fn prefixes_in(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && is_prefix(p))
        .collect();
    irori_core::util::sort_by_key(&mut found, |p| {
        p.file_name().map(|n| n.to_string_lossy().to_lowercase())
    });
    found
}

/// Every Wine/Proton build usable on this system (system Wine, downloaded
/// builds, Steam Proton, Lutris/Bottles builds, custom paths).
pub async fn wine_installations(app: &AppSettings) -> Vec<WineInstallation> {
    discovery::discover(app)
        .await
        .into_iter()
        .map(|d| d.installation)
        .collect()
}

/// Every usable build, as [`wine_installations`], each with its source when
/// another build has the same name, for pickers to tell them apart.
pub async fn wine_installations_with_sources(
    app: &AppSettings,
) -> Vec<(WineInstallation, Option<discovery::WineSource>)> {
    discovery::sources_where_shared(discovery::discover(app).await)
}

/// Run winetricks for the game's prefix: GUI when `verbs` is empty.
pub async fn winetricks(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    verbs: Vec<String>,
    ctx: OpContext,
) -> Result<ExecResult> {
    let wc = Box::pin(prefix::wine_context_for_target(
        app, settings, target, &ctx, false,
    ))
    .await?;
    let effective = with_wine(settings, &wc.wine);
    prefix::verify_prefix(app, &effective, &wc, &ctx).await?;
    tools::run_winetricks(app, &effective, &wc, &target.id.app_name, &verbs, &ctx).await
}

/// Apply `profile_id` (`"gaming"`, or a custom profile from
/// `app.prefix_profiles`) to the game's prefix, installing only the verbs
/// missing from `winetricks.log` and updating `.irori-prefix-profile.json`.
pub async fn apply_prefix_profile(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    profile_id: &str,
    ctx: OpContext,
) -> Result<PrefixProfileReport> {
    let wc = Box::pin(prefix::wine_context_for_target(
        app, settings, target, &ctx, false,
    ))
    .await?;
    let effective = with_wine(settings, &wc.wine);
    prefix::verify_prefix(app, &effective, &wc, &ctx).await?;
    Box::pin(tools::apply_prefix_profile_to_prefix(
        app,
        &effective,
        &wc,
        &target.id.app_name,
        profile_id,
        &ctx,
    ))
    .await
}

/// Whether a path holds a valid initialised prefix.
pub fn is_prefix(path: &Path) -> bool {
    path.join("system.reg").is_file() || path.join("pfx/system.reg").is_file()
}

/// Find the Wine or Proton prefix that encloses `path` (typically a Windows
/// executable inside `drive_c`), if any. Recognises flat Wine/umu prefixes,
/// Proton compatdata directories (`pfx/drive_c` with Proton metadata files),
/// and umu's `pfx -> .` symlink.
pub fn enclosing_wine_prefix(path: &Path) -> Option<PathBuf> {
    for drive_c in path.ancestors() {
        if !drive_c
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.eq_ignore_ascii_case("drive_c"))
        {
            continue;
        }
        let Some(parent) = drive_c.parent() else {
            continue;
        };
        if parent.file_name().and_then(|n| n.to_str()) == Some("pfx")
            && let Some(grandparent) = parent.parent()
        {
            if prefix::prefix_layout(grandparent) == (prefix::PrefixLayout::Flat { pfx_link: true })
            {
                return Some(grandparent.to_path_buf());
            }
            let has_proton_meta = ["version", "pfx.lock", "config_info"]
                .iter()
                .any(|f| grandparent.join(f).is_file());
            if parent.join("system.reg").is_file() && has_proton_meta {
                return Some(grandparent.to_path_buf());
            }
        }
        if parent.join("system.reg").is_file() {
            return Some(parent.to_path_buf());
        }
    }
    None
}

/// Outcome of waiting for a Wine prefix to drain within a timeout.
pub use prefix::PrefixWaitOutcome;

/// Wait until every process in a specific Wine build and prefix has exited
/// (`wineserver -w`).
pub async fn wait_wine_prefix(wine: &WineInstallation, prefix: &Path) -> Result<()> {
    prefix::wait(wine, prefix).await
}

/// Wait up to `timeout` for every process in a specific Wine build and prefix
/// to exit (`wineserver -w`), terminating the waiter cleanly on timeout.
pub async fn wait_wine_prefix_timeout(
    wine: &WineInstallation,
    prefix: &Path,
    timeout: std::time::Duration,
) -> Result<PrefixWaitOutcome> {
    prefix::wait_with_timeout(wine, prefix, timeout).await
}

/// Wait until every process in the game's prefix has exited (`wineserver -w`).
/// Used to keep tracking games whose launcher process exits early.
pub async fn wait_prefix(settings: &GameSettings) -> Result<()> {
    match resolve_for_settings(settings) {
        Some((wine, prefix)) => prefix::wait(&wine, &prefix).await,
        None => Ok(()),
    }
}

/// Resolve the prefix path a game uses (settings value, or the default).
pub fn prefix_path(app: &AppSettings, settings: &GameSettings, game: &GameInfo) -> PathBuf {
    let wine = if settings.wine_version.is_set() {
        &settings.wine_version
    } else {
        &app.game.wine_version
    };
    if cfg!(target_os = "macos") && wine.kind == WineKind::Crossover {
        let bottle = settings.wine_crossover_bottle.trim();
        if !bottle.is_empty() && !bottle.contains(['/', '\\']) && bottle != "." && bottle != ".." {
            return locations::crossover_bottles_dir(app).join(bottle);
        }
    }
    if settings.wine_prefix.is_empty() {
        default_prefix(app, game)
    } else {
        irori_core::paths::expand_home(&settings.wine_prefix)
    }
}

/// The prefix to suggest when installing: the game's saved prefix while it
/// still exists, else the one the defaults give it. A prefix deleted since
/// (by hand, or a cleanup) would otherwise be offered again.
pub fn install_prefix(app: &AppSettings, settings: &GameSettings, game: &GameInfo) -> PathBuf {
    let saved = prefix_path(app, settings, game);
    if settings.wine_prefix.is_empty() || saved.exists() {
        return saved;
    }
    let defaults = GameSettings {
        wine_version: settings.wine_version.clone(),
        wine_crossover_bottle: settings.wine_crossover_bottle.clone(),
        wine_prefix: app.game.wine_prefix.clone(),
        ..GameSettings::default()
    };
    prefix_path(app, &defaults, game)
}

/// Whether `prefix` is shared by several games: the root that holds every
/// game's own prefix, the prefix set for all games in the defaults, or the
/// prefix of another launcher (the linked Epic Games Launcher's, the one
/// `game` was installed in). Deleting it with one game would take the others'
/// saves, or the launcher, with it.
pub fn prefix_is_shared(app: &AppSettings, game: &GameInfo, prefix: &Path) -> bool {
    let same = |setting: &str| {
        !setting.trim().is_empty() && irori_core::paths::expand_home(setting.trim()) == prefix
    };
    let store_prefix = game
        .install
        .as_ref()
        .and_then(|i| i.store_prefix.as_deref())
        .unwrap_or_default();
    same(&app.default_wine_prefix_dir)
        || same(&app.game.wine_prefix)
        || same(&app.egs_linked_path)
        || same(store_prefix)
}

/// Install (`enabled`) or remove a DLL tool in the game's prefix (the DXVK /
/// VKD3D / NVAPI toggles). Only Wine prefixes are affected; Proton ships its
/// own.
pub async fn set_dx_tool(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    tool: DxTool,
    enabled: bool,
    ctx: OpContext,
) -> Result<()> {
    anyhow::ensure!(
        cfg!(target_os = "linux"),
        "DXVK management is available on Linux. macOS runtimes manage their own graphics libraries."
    );
    let wc = Box::pin(prefix::wine_context_for_target(
        app, settings, target, &ctx, false,
    ))
    .await?;
    let effective = with_wine(settings, &wc.wine);
    prefix::verify_prefix(app, &effective, &wc, &ctx).await?;
    if enabled {
        Box::pin(tools::install_tools(app, &effective, &wc, &[tool], &ctx)).await
    } else {
        tools::remove_tool(app, &effective, &wc, tool, &ctx).await
    }
}

/// Open `winecfg` for the game's prefix.
pub async fn winecfg(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: OpContext,
) -> Result<ExecResult> {
    run_in_prefix(app, settings, target, vec!["winecfg".into()], false, ctx).await
}

/// Open the registry editor for the game's prefix.
pub async fn regedit(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: OpContext,
) -> Result<ExecResult> {
    run_in_prefix(app, settings, target, vec!["regedit".into()], false, ctx).await
}

/// Start a Windows executable in the game's prefix (from its own folder).
pub async fn run_exe(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    exe: &Path,
    ctx: OpContext,
) -> Result<ExecResult> {
    run_in_prefix(
        app,
        settings,
        target,
        vec![exe.to_string_lossy().into_owned()],
        false,
        ctx,
    )
    .await
}

/// Open the game's prefix folder in the file manager.
pub fn open_prefix_folder(
    app: &AppSettings,
    settings: &GameSettings,
    game: &GameInfo,
) -> Result<()> {
    let prefix = prefix_path(app, settings, game);
    let wc = WineContext::new(settings.wine_version.clone(), prefix, false, PathBuf::new());
    tools::open_prefix_folder(&wc)
}
