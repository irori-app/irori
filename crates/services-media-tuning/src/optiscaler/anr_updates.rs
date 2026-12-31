//! Discovery and in-place updating of per-game OptiScaler Apex Neural Rendering
//! (ANR FG) companions for the unified Downloads / Component Updates panel.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Runner};
use irori_core::{cmd_spec::CancellationToken, install::ProgressSink};
use irori_core_io::github_releases::CheckKind;
use irori_reshade::optiscaler::{self, OptiscalerEndpoints};
use irori_reshade::{GraphicsMod, journal};

use super::OptiscalerInstallParams;
use crate::Svc;
use crate::reshade::load;

impl Svc {
    /// Discover installed games with OptiScaler's Apex Neural Rendering FG
    /// companion enabled and check whether a newer ANR FG release is available.
    /// Does zero network I/O when no game has ANR FG installed.
    pub(crate) async fn check_anr_fg_updates(
        &self,
        check: CheckKind,
    ) -> Result<Vec<(GameId, String, String, String)>> {
        if self.0.is_isolated() {
            return Ok(Vec::new());
        }
        let root = GraphicsMod::Optiscaler.journals_root();
        let installed: Vec<(GameId, Option<String>)> =
            irori_core::task::spawn_blocking(move || {
                let Ok(runners) = std::fs::read_dir(&root) else {
                    return Vec::new();
                };
                let mut found = Vec::new();
                for runner_entry in runners.flatten() {
                    if !runner_entry.file_type().is_ok_and(|t| t.is_dir()) {
                        continue;
                    }
                    let runner_name = runner_entry.file_name();
                    let Some(runner) = Runner::from_id(&runner_name.to_string_lossy()) else {
                        continue;
                    };
                    let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
                        continue;
                    };
                    for file_entry in files.flatten() {
                        let path = file_entry.path();
                        if path.extension().and_then(|e| e.to_str()) != Some("json") {
                            continue;
                        }
                        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if let Ok(Some(manifest)) = journal::load(&path)
                            && manifest.kind == GraphicsMod::Optiscaler
                            && manifest.complete
                            && let Some(cfg) = manifest.optiscaler.as_ref()
                            && cfg.enable_anr_fg
                        {
                            found.push((
                                GameId::new(runner.clone(), stem),
                                cfg.anr_fg_version.clone(),
                            ));
                        }
                    }
                }
                found
            })
            .await
            .unwrap_or_default();

        if installed.is_empty() {
            return Ok(Vec::new());
        }

        let cache = GraphicsMod::Optiscaler.cache_dir();
        let force = check == CheckKind::Manual;
        let latest =
            optiscaler::fetch_anr_fg_release(&OptiscalerEndpoints::official(), &cache, force)
                .await?;

        let mut updates = Vec::new();
        for (id, cur_ver) in installed {
            if optiscaler::is_newer_anr_fg_release(cur_ver.as_deref(), &latest.version) {
                let title = self
                    .0
                    .game(&id)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| id.app_name.to_string());
                updates.push((
                    id,
                    title,
                    cur_ver.unwrap_or_else(|| "?".to_string()),
                    latest.version.clone(),
                ));
            }
        }
        Ok(updates)
    }

    /// Update the installed OptiScaler + ANR FG companion for `id` in-place,
    /// preserving the game's chosen executable and existing configuration.
    pub(crate) async fn update_anr_fg_for_game(
        &self,
        id: &GameId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<()> {
        let manifest = load(GraphicsMod::Optiscaler, id)
            .await?
            .context("OptiScaler is not installed for this game")?;
        if !manifest.complete {
            bail!("OptiScaler installation is incomplete for this game");
        }
        let config = manifest
            .optiscaler
            .clone()
            .filter(|c| c.enable_anr_fg)
            .context("ANR FG is not enabled for this game")?;
        let params = OptiscalerInstallParams {
            config,
            chosen_exe: Some(manifest.exe),
            overwrite_proxy: false,
            local_archive: None,
        };
        self.install_optiscaler(id, params, Arc::new(|_| {}), progress, cancel)
            .await
            .map(|_| ())
    }
}
