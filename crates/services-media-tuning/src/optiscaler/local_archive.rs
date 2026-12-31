//! Offline local OptiScaler archive installation and DX12 Agility SDK
//! target probing behind [`crate::Svc`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{CancellationToken, GameId};
use irori_reshade::optiscaler::{self, LocalOptiscalerArchiveRequest, ProxyDll};
use irori_reshade::{
    AgilitySdkInfo, GraphicsMod, Manifest, ReshadeError, Step, detect_agility_sdk, journal,
    recommended_safe_proxy,
};

use super::types::OptiscalerInstallParams;
use crate::Svc;
use crate::reshade::load;

/// Probe DX12 Agility SDK presence and recommend a safe proxy DLL for a game's
/// detected or installed target directory. Blocking.
pub(super) fn probe_agility_for_target(
    root: &Path,
    exe: Option<&Path>,
    dir: Option<&Path>,
) -> (AgilitySdkInfo, ProxyDll) {
    let target_dir = dir.unwrap_or(root);
    let agility = match exe {
        Some(exe_path) => detect_agility_sdk(root, exe_path, target_dir),
        None => AgilitySdkInfo::default(),
    };
    let safe_proxy = recommended_safe_proxy(target_dir);
    (agility, safe_proxy)
}

impl Svc {
    /// Install OptiScaler from a user-selected local `.7z` or `.zip` archive
    /// with zero outbound network traffic.
    pub(super) async fn install_optiscaler_local_archive(
        &self,
        id: &GameId,
        archive_path: PathBuf,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        let game = self.graphics_mod_game(id, GraphicsMod::Optiscaler)?;
        let _busy = self.graphics_mod_ready(id, GraphicsMod::Optiscaler)?;
        let root = game.install_path().context("The game has no folder")?;
        let configured = self.configured_exe(id, &game);
        let journal_path = GraphicsMod::Optiscaler.journal_path(id);
        let cache = GraphicsMod::Optiscaler.cache_dir();
        let previous = load(GraphicsMod::Optiscaler, id).await?;

        let chosen = params
            .chosen_exe
            .or_else(|| previous.as_ref().map(|m| m.exe.clone()));

        step(Step::Checking);
        let found = {
            let root = root.clone();
            let configured = configured.clone();
            let chosen = chosen.clone();
            irori_core::task::spawn_blocking(move || {
                optiscaler::detect_target(&root, configured.as_deref(), chosen.as_deref())
            })
            .await??
        };
        let proxy_name = params.config.proxy_dll.file_name();
        let replaces_own_proxy = previous
            .as_ref()
            .is_some_and(|prev| prev.dir == found.dir && prev.dll.eq_ignore_ascii_case(proxy_name));
        if !replaces_own_proxy && !params.overwrite_proxy {
            let proxy_path = found.dir.join(proxy_name);
            let proxy_disabled = found
                .dir
                .join(format!("{proxy_name}{}", journal::DISABLED_SUFFIX));
            if tokio::fs::symlink_metadata(&proxy_path).await.is_ok()
                || tokio::fs::symlink_metadata(&proxy_disabled).await.is_ok()
            {
                bail!(ReshadeError::DllTaken {
                    name: proxy_name.to_string(),
                });
            }
        }

        let prev_overrides = previous
            .as_ref()
            .map(|p| p.overrides.clone())
            .unwrap_or_default();
        let mut keep_previous_for_update = None;
        if let Some(prev) = previous {
            if prev.complete && prev.dir == found.dir {
                keep_previous_for_update = Some(prev);
            } else {
                self.remove_files(&journal_path, prev).await?;
            }
        }

        let request = LocalOptiscalerArchiveRequest {
            archive_path,
            game_root: root,
            configured_exe: configured,
            chosen_exe: chosen,
            config: params.config,
            journal: journal_path,
            cache,
            previous: keep_previous_for_update,
            overwrite_proxy: params.overwrite_proxy,
            default_shortcut_key: self.global_optiscaler_shortcut(),
        };
        let manifest = optiscaler::install_local_archive(request, step, cancel).await?;
        self.sync_steam_user_reg(id, &manifest.overrides, &prev_overrides)
            .await;
        tracing::info!(
            "installed local OptiScaler {} for {id} as {} in {}",
            manifest.version,
            manifest.dll,
            manifest.dir.display()
        );
        Ok(manifest)
    }
}
