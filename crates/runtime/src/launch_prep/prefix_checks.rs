//! Prefix-level setup helpers (`cnc-ddraw`) and local Wine preview/readiness checks.

use anyhow::Result;
use irori_core::{GameInfo, PrepareStep, PrepareStepOutcome, WineKind};
use irori_settings_schema::{AppSettings, GameSettings, OpContext};

use crate::prefix::{self, WineContext};
use crate::runtimes;
use crate::{
    Target, cnc_ddraw, is_cancelled, locations, note, prefix_path, resolve_wine, with_wine,
    without_wine,
};

/// Install or remove managed `cnc-ddraw` for Linux Wine and Proton prefixes.
pub(super) async fn set_up_cnc_ddraw(
    settings: &GameSettings,
    wc: &WineContext,
    ctx: &OpContext,
    steps: &mut Vec<PrepareStep>,
) -> Result<()> {
    if !cfg!(target_os = "linux") || !matches!(wc.wine.kind, WineKind::Wine | WineKind::Proton) {
        return Ok(());
    }
    if settings.enable_cnc_ddraw {
        match Box::pin(cnc_ddraw::ensure_installed(wc, ctx)).await {
            Ok(()) => {
                steps.push(PrepareStep {
                    label: "cnc-ddraw".into(),
                    outcome: PrepareStepOutcome::Installed,
                    interactive: false,
                });
            }
            Err(e) if is_cancelled(&e) => return Err(e),
            Err(e) => {
                let reason = format!("{e:#}");
                note(ctx, &format!("Could not install cnc-ddraw: {reason}"));
                steps.push(PrepareStep {
                    label: "cnc-ddraw".into(),
                    outcome: PrepareStepOutcome::Failed { reason },
                    interactive: false,
                });
            }
        }
    } else if let Err(e) = cnc_ddraw::remove_if_managed(wc).await {
        tracing::warn!("Could not remove cnc-ddraw from prefix: {e:#}");
    }
    Ok(())
}

/// The Wine layer a launch would use, found without downloading a build or
/// umu and without asking for Rosetta.
pub(super) async fn preview_wine_context(
    app: &AppSettings,
    settings: &GameSettings,
    game: &GameInfo,
) -> Result<WineContext> {
    let wine = resolve_wine(app, settings, &OpContext::detached(), false).await?;
    let prefix = if wine.kind == WineKind::Crossover {
        locations::crossover_bottles_dir(app).join(settings.wine_crossover_bottle.trim())
    } else {
        prefix_path(app, settings, game)
    };
    let effective = with_wine(settings, &wine);
    let umu = runtimes::umu_path();
    let uses_umu = runtimes::is_umu_supported(&effective, false) && umu.is_file();
    Ok(WineContext::new(wine, prefix, uses_umu, umu))
}

/// Whether `target` still needs Wine prefix creation or first-time game
/// registration in its resolved prefix. Purely local (no network or spawning).
pub async fn needs_prefix_setup(
    app: &AppSettings,
    settings: &GameSettings,
    target: Target<'_>,
) -> bool {
    if !target.platform.needs_wine() {
        return false;
    }
    if without_wine::decides(settings, target.game)
        .await
        .unwrap_or(false)
    {
        return false;
    }
    let Ok(wc) = preview_wine_context(app, settings, target.game).await else {
        return true;
    };
    if wc.wine.kind == WineKind::Crossover {
        return false;
    }
    !prefix::prefix_complete(&wc)
        || !prefix::is_game_registered(&wc.prefix, &target.id.app_name).await
}
