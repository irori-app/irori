//! Run a Windows command or forwarded URI in an explicit Wine prefix directory
//! without requiring an installed game record (for third-party launcher
//! prefixes, prefixes of uninstalled or missing-executable games, the default
//! prefix, and standalone prefix folders).

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use irori_core::WineKind;
use irori_core_io::process::ExecResult;
use irori_settings_schema::{AppSettings, GameSettings, OpContext};

use crate::prefix::{self, PrefixLayout, WineCommand, WineContext};
use crate::{
    compat_mounts_for_args, note, resolve_wine, rosetta, runtimes, windows_uri, with_wine,
};

/// Resolve the Wine/Proton build and umu use for an explicit prefix directory.
/// When the prefix on disk already uses a direct-Proton (`pfx/`) layout, umu is
/// disabled so Proton runs directly instead of tripping layout protection.
pub async fn wine_context_for_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    ctx: &OpContext,
    allow_download: bool,
) -> Result<WineContext> {
    let wine = resolve_wine(app, settings, ctx, allow_download).await?;
    rosetta::ensure(&wine.name).await?;
    let effective = with_wine(settings, &wine);
    let mut uses_umu = runtimes::is_umu_supported(&effective, false);
    if wine.kind == WineKind::Proton
        && uses_umu
        && prefix::prefix_layout(&prefix) == PrefixLayout::Proton
    {
        uses_umu = false;
    }
    let mut umu = PathBuf::new();
    if uses_umu {
        match runtimes::ensure_umu(ctx).await {
            Ok(p) => umu = p,
            Err(e) => {
                note(ctx, &format!("{e:#}; running Proton directly"));
                uses_umu = false;
            }
        }
    }
    Ok(WineContext::new(wine, prefix, uses_umu, umu))
}

fn build_dir_command(argv: Vec<String>, wc: &WineContext, home: Option<&Path>) -> WineCommand {
    let mut cmd = WineCommand::new(argv);
    if let Some(file) = cmd.argv.iter().find_map(|arg| {
        let p = Path::new(arg);
        (p.is_absolute() && p.is_file()).then_some(p)
    }) {
        cmd.cwd = file.parent().map(Path::to_path_buf);
    }
    cmd.detach = true;
    if wc.is_proton() || wc.uses_umu {
        let mut extra: Vec<&Path> = Vec::new();
        if let Some(dir) = cmd.cwd.as_deref() {
            extra.push(dir);
        }
        if let Some(mounts) = compat_mounts_for_args(&cmd.argv, &extra, home) {
            cmd.env.insert("STEAM_COMPAT_MOUNTS".into(), mounts);
        }
    }
    cmd
}

/// Run a Windows command detached inside an explicit Wine prefix directory.
pub async fn run_in_prefix_dir(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    argv: Vec<String>,
    ctx: OpContext,
) -> Result<ExecResult> {
    if argv.is_empty() {
        bail!("nothing to run");
    }
    let wc = wine_context_for_prefix(app, settings, prefix, &ctx, false).await?;
    let effective = with_wine(settings, &wc.wine);
    let cmd = build_dir_command(argv, &wc, dirs::home_dir().as_deref());
    prefix::run_wine(app, &effective, &wc, cmd, &ctx).await
}

/// Open a forwarded URI (`ddnet:…`) detached inside an explicit Wine prefix
/// directory.
pub async fn open_uri_in_prefix_dir(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    uri: &str,
    ctx: OpContext,
) -> Result<ExecResult> {
    if !windows_uri::is_forwarded_uri(uri) {
        bail!("Irori doesn't open this kind of link in a Wine prefix");
    }
    let wc = wine_context_for_prefix(app, settings, prefix, &ctx, false).await?;
    let effective = with_wine(settings, &wc.wine);
    let mut cmd = windows_uri::wine_command(&wc, uri);
    cmd.detach = true;
    prefix::run_wine(app, &effective, &wc, cmd, &ctx).await
}

/// Run Winetricks (GUI when `verbs` is empty, unattended `-q` otherwise) in an
/// explicit Wine prefix directory without requiring a game record.
pub async fn run_winetricks_in_prefix_dir(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    verbs: Vec<String>,
    ctx: OpContext,
) -> Result<ExecResult> {
    let wc = wine_context_for_prefix(app, settings, prefix, &ctx, false).await?;
    let effective = with_wine(settings, &wc.wine);
    Box::pin(crate::tools::run_winetricks(
        app, &effective, &wc, "0", &verbs, &ctx,
    ))
    .await
}

/// Apply a Winetricks prefix profile to an explicit Wine prefix directory
/// without requiring a game record.
pub async fn apply_profile_in_prefix_dir(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    profile_id: &str,
    ctx: OpContext,
) -> Result<crate::PrefixProfileReport> {
    let wc = wine_context_for_prefix(app, settings, prefix, &ctx, false).await?;
    let effective = with_wine(settings, &wc.wine);
    Box::pin(crate::tools::apply_prefix_profile_to_prefix(
        app, &effective, &wc, "0", profile_id, &ctx,
    ))
    .await
}

/// Run a Windows installer (`.exe` / `.msi`) and wait for it to finish inside
/// an explicit Wine prefix directory without requiring a game record.
pub async fn run_installer_in_prefix_dir(
    app: &AppSettings,
    settings: &GameSettings,
    prefix: PathBuf,
    installer: &Path,
    ctx: OpContext,
) -> Result<ExecResult> {
    let wc = wine_context_for_prefix(app, settings, prefix, &ctx, false).await?;
    let effective = with_wine(settings, &wc.wine);
    let argv = crate::windows_file::installer_command(installer);
    let mut cmd = build_dir_command(argv, &wc, dirs::home_dir().as_deref());
    cmd.detach = false;
    cmd.wait = true;
    prefix::run_wine(app, &effective, &wc, cmd, &ctx).await
}

#[cfg(test)]
#[path = "prefix_run_tests.rs"]
mod tests;
