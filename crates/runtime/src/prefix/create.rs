use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use irori_core::GameInfo;
use irori_core_io::process::{self, RunOptions};
use irori_settings_schema::{AppSettings, GameSettings, OpContext, WineInstallation};

use crate::{Target, env, umu};

use super::{PrefixWaitOutcome, WineContext, server_command, server_for, verify_prefix};

/// Expand `~` and validate that `raw` is an absolute Wine prefix path with
/// no parent-directory (`..`) traversal segments.
pub fn validate_prefix_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("Choose a Wine prefix folder.");
    }
    let expanded = irori_core::paths::expand_home(trimmed);
    validate_resolved_prefix_path(&expanded)?;
    Ok(expanded)
}

/// Validate an already-resolved prefix path (absolute, no `..` segments).
pub fn validate_resolved_prefix_path(path: &Path) -> Result<()> {
    if !path.is_absolute() {
        bail!(
            "Wine prefix path must be an absolute path: {}",
            path.display()
        );
    }
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        bail!(
            "Wine prefix path cannot contain parent traversal (..): {}",
            path.display()
        );
    }
    Ok(())
}

/// Validate and sanitize `title` into a single safe folder segment for
/// `<drive_c>/Games/<sanitized_title>`. Rejects empty titles and path
/// traversal segments such as `..`.
pub fn sanitized_game_folder_name(title: &str) -> Result<String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        bail!("Enter a title first so Irori can name the Wine prefix.");
    }
    if trimmed == "."
        || trimmed
            .split(['/', '\\'])
            .any(|segment| segment.trim() == "..")
    {
        bail!("Title cannot contain path traversal segments.");
    }
    let clean = irori_core::paths::sanitize(trimmed);
    let mut comps = Path::new(&clean).components();
    let single_normal =
        matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none();
    if !single_normal {
        bail!("Title must form a valid folder name.");
    }
    Ok(clean)
}

/// Ensure `<wine_prefix_dir>/drive_c/Games/<sanitized_title>` exists and
/// return `(drive_c, games_dir)`.
pub async fn ensure_prefix_games_dir(
    wine_prefix_dir: &Path,
    title: &str,
) -> Result<(PathBuf, PathBuf)> {
    validate_resolved_prefix_path(wine_prefix_dir)?;
    let folder = sanitized_game_folder_name(title)?;
    let drive_c = wine_prefix_dir.join("drive_c");
    let games_dir = drive_c.join("Games").join(folder);
    tokio::fs::create_dir_all(&games_dir)
        .await
        .with_context(|| format!("creating {}", games_dir.display()))?;
    Ok((drive_c, games_dir))
}

/// Replace `wrapper_env`'s placeholder `GAMEID=umu-0` with `wc`'s resolved umu
/// id before user `environment_options` are layered on top.
pub fn apply_umu_game_id(env: &mut env::EnvMap, wc: &WineContext) {
    if wc.uses_umu
        && let Some(id) = wc.umu_game_id.as_deref()
    {
        env.insert("GAMEID".into(), id.into());
    }
}

/// Result of creating and initializing a Wine prefix ahead of launch for a
/// portable sideloaded game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedPrefix {
    /// Top-level prefix directory (the path stored in `winePrefix`).
    pub prefix: PathBuf,
    /// Real `drive_c` directory inside the prefix (`<prefix>/drive_c` or
    /// `<prefix>/pfx/drive_c`).
    pub drive_c: PathBuf,
    /// Ready-to-use game directory at `<drive_c>/Games/<sanitized_title>`.
    pub games_dir: PathBuf,
    /// Whether Wine/Proton initialized a fresh prefix (`false` if an existing
    /// complete prefix was reused).
    pub newly_initialized: bool,
}

/// Result of creating and initializing a managed game's Wine prefix ahead of
/// installation or first launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedPrefix {
    /// Top-level prefix directory (the path stored in `winePrefix`).
    pub prefix: PathBuf,
    /// Whether Wine/Proton initialized a fresh prefix (`false` if an existing
    /// complete prefix was reused).
    pub newly_initialized: bool,
}

/// Attach `target`'s resolved umu `GAMEID` and `STORE` onto `wc` when umu is
/// enabled, so `verify_prefix` and prefix commands apply game-specific
/// protonfixes instead of falling back to `GAMEID=umu-0`.
pub async fn attach_umu_identity(
    wc: WineContext,
    target: Target<'_>,
    effective: &GameSettings,
) -> WineContext {
    if !wc.uses_umu {
        return wc;
    }
    let game_id = umu::resolve(target.id, &target.game.title, effective)
        .await
        .map(|found| found.id);
    let store = env::umu_store(&target.id.runner).map(str::to_string);
    wc.with_umu_identity(game_id, store)
}

/// Resolve `target`'s Wine/Proton build, prefix, and umu identity (`GAMEID` +
/// `STORE`).
pub async fn wine_context_for_target(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
    allow_download: bool,
) -> Result<WineContext> {
    let wc = crate::wine_context(app, settings, target.game, ctx, allow_download).await?;
    let effective = crate::with_wine(settings, &wc.wine);
    Ok(attach_umu_identity(wc, target, &effective).await)
}

/// Wait up to `timeout` for every process of `prefix` to exit (`wineserver -w`),
/// terminating the waiting `wineserver -w` child cleanly if `timeout` elapses.
pub async fn wait_with_timeout(
    wine: &WineInstallation,
    prefix: &Path,
    timeout: Duration,
) -> Result<PrefixWaitOutcome> {
    let (server, real_prefix) = server_for(wine, prefix);
    let Some(server) = server else {
        return Ok(PrefixWaitOutcome::NoServer);
    };
    if !real_prefix.is_dir() {
        return Ok(PrefixWaitOutcome::Idle);
    }
    let spec = server_command(server, wine, &real_prefix).arg("-w");
    let (res, timed_out) = process::run_with_timeout(&spec, RunOptions::default(), timeout).await?;
    if timed_out {
        return Ok(PrefixWaitOutcome::TimedOut);
    }
    if !res.success() {
        let detail = res.stderr.trim();
        if detail.is_empty() {
            bail!("wineserver -w exited with status {:?}", res.code);
        }
        bail!("wineserver -w failed: {detail}");
    }
    Ok(PrefixWaitOutcome::Idle)
}

/// Create and initialize a Wine prefix ahead of launch (without requiring a
/// saved game or executable yet), ensuring `drive_c` and
/// `<drive_c>/Games/<sanitized_title>` exist.
pub async fn create_wine_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    title: &str,
    ctx: &OpContext,
) -> Result<CreatedPrefix> {
    anyhow::ensure!(
        !cfg!(windows),
        "Wine prefixes are only used on Linux and macOS"
    );
    let _folder = sanitized_game_folder_name(title)?;
    let game = GameInfo {
        title: title.trim().to_string(),
        ..Default::default()
    };
    let mut validated_settings = Box::new(settings.clone());
    if !validated_settings.wine_prefix.trim().is_empty() {
        let validated = validate_prefix_path(&validated_settings.wine_prefix)?;
        validated_settings.wine_prefix = validated.to_string_lossy().into_owned();
    } else {
        validate_resolved_prefix_path(&crate::default_prefix(app, &game))?;
    }
    let wc = crate::wine_context(app, &validated_settings, &game, ctx, false).await?;
    validate_resolved_prefix_path(&wc.prefix)?;
    let effective = Box::new(crate::with_wine(&validated_settings, &wc.wine));
    let newly_initialized = Box::pin(verify_prefix(app, &effective, &wc, ctx)).await?;
    let (drive_c, games_dir) = ensure_prefix_games_dir(&wc.wine_prefix_dir(), title).await?;
    Ok(CreatedPrefix {
        prefix: wc.prefix,
        drive_c,
        games_dir,
        newly_initialized,
    })
}

/// Result of creating and initializing a standalone named Wine/Proton prefix
/// ahead of adding any game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandalonePrefixResult {
    /// Top-level prefix directory (the path stored in `prefixes.json`).
    pub prefix: PathBuf,
    /// Real Wine prefix directory (`<prefix>` or `<prefix>/pfx`).
    pub wine_prefix_dir: PathBuf,
    /// Whether Wine/Proton initialized a fresh prefix (`false` if an existing
    /// complete prefix was reused).
    pub newly_initialized: bool,
    /// Result of applying an optional Winetricks profile during creation.
    pub profile_report: Option<crate::PrefixProfileReport>,
}

/// Create and initialize a standalone Wine/Proton prefix at `prefix_dir`
/// without requiring a game record or creating `drive_c/Games/<title>`.
/// Optionally sets `WINEARCH` (`"win32"` / `"win64"`) and applies a Winetricks
/// profile (`profile_id`).
pub async fn create_standalone_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    prefix_dir: PathBuf,
    arch: Option<&str>,
    profile_id: Option<&str>,
    ctx: &OpContext,
) -> Result<StandalonePrefixResult> {
    anyhow::ensure!(
        !cfg!(windows),
        "Wine prefixes are only used on Linux and macOS"
    );
    validate_resolved_prefix_path(&prefix_dir)?;
    let mut effective_settings = settings.clone();
    effective_settings.wine_prefix = prefix_dir.to_string_lossy().into_owned();
    if let Some(arch) = arch
        .map(str::trim)
        .filter(|a| *a == "win32" || *a == "win64")
    {
        effective_settings
            .environment_options
            .retain(|v| !v.key.eq_ignore_ascii_case("WINEARCH"));
        effective_settings
            .environment_options
            .push(irori_settings_schema::settings::EnvVar {
                key: "WINEARCH".into(),
                value: arch.to_string(),
            });
    }
    let wc = crate::prefix_run::wine_context_for_prefix(
        app,
        &effective_settings,
        prefix_dir,
        ctx,
        false,
    )
    .await?;
    validate_resolved_prefix_path(&wc.prefix)?;
    let effective = crate::with_wine(&effective_settings, &wc.wine);
    let newly_initialized = Box::pin(verify_prefix(app, &effective, &wc, ctx)).await?;
    let profile_report = match profile_id
        .map(str::trim)
        .filter(|id| !id.is_empty() && !id.eq_ignore_ascii_case("none"))
    {
        Some(pid) => Some(
            Box::pin(crate::tools::apply_prefix_profile_to_prefix(
                app, &effective, &wc, "0", pid, ctx,
            ))
            .await?,
        ),
        None => None,
    };
    let wine_prefix_dir = wc.wine_prefix_dir();
    Ok(StandalonePrefixResult {
        prefix: wc.prefix,
        wine_prefix_dir,
        newly_initialized,
        profile_report,
    })
}

/// Create and initialize a managed game's Wine prefix ahead of installation or
/// first launch (with resolved umu `GAMEID` and `STORE` when umu is enabled),
/// without registering the game for post-install `prefix_initialized` hooks yet.
pub async fn create_game_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
    ctx: &OpContext,
) -> Result<PreparedPrefix> {
    anyhow::ensure!(
        !cfg!(windows),
        "Wine prefixes are only used on Linux and macOS"
    );
    let mut validated_settings = settings.clone();
    if !validated_settings.wine_prefix.trim().is_empty() {
        let validated = validate_prefix_path(&validated_settings.wine_prefix)?;
        validated_settings.wine_prefix = validated.to_string_lossy().into_owned();
    } else {
        validate_resolved_prefix_path(&crate::default_prefix(app, target.game))?;
    }
    let wc = wine_context_for_target(app, &validated_settings, target, ctx, false).await?;
    validate_resolved_prefix_path(&wc.prefix)?;
    let effective = crate::with_wine(&validated_settings, &wc.wine);
    let newly_initialized = Box::pin(verify_prefix(app, &effective, &wc, ctx)).await?;
    Ok(PreparedPrefix {
        prefix: wc.prefix,
        newly_initialized,
    })
}
