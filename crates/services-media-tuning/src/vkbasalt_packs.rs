//! Curated ReShade shader-pack management for `vkBasalt` and ReShade, plus
//! per-game local proxy DLL discovery excluding Irori-managed graphics mods.

use std::path::PathBuf;

use anyhow::{Result, bail};
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use irori_core::{GameId, Paths};
use irori_reshade::GraphicsMod;
use irori_reshade::shader_packs;
pub use irori_reshade::shader_packs::{SHADER_PACKS, ShaderPackId, ShaderPackSpec};
pub use irori_services::vkbasalt::VkBasaltAvailability;
use irori_services::vkbasalt::detect_vkbasalt;

use crate::Svc;

/// Snapshot shown by the Linux `vkBasalt` post-processing panel.
#[derive(Debug, Clone, Default)]
pub struct VkBasaltStatus {
    pub availability: VkBasaltAvailability,
    pub shaders_dir: PathBuf,
    pub installed_packs: Vec<ShaderPackId>,
    pub fx_effects: Vec<String>,
}

impl Svc {
    /// Inspect Linux `vkBasalt` layer availability and installed shared shaders.
    pub async fn vkbasalt_status(&self) -> VkBasaltStatus {
        let shaders_dir = Paths::get().vkbasalt_shaders_dir();
        irori_core::task::spawn_blocking(move || {
            let availability = detect_vkbasalt();
            let installed_packs = shader_packs::installed_packs(&shaders_dir);
            let fx_effects = shader_packs::list_fx_effects(&shaders_dir)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            VkBasaltStatus {
                availability,
                shaders_dir,
                installed_packs,
                fx_effects,
            }
        })
        .await
        .unwrap_or_default()
    }

    /// Download and install a curated ReShade shader pack into Irori's shared
    /// `vkBasalt` shader library.
    pub async fn install_vkbasalt_shader_pack(
        &self,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<usize> {
        let dest = Paths::get().vkbasalt_shaders_dir();
        shader_packs::install_pack(pack, &dest, &progress, &cancel).await
    }

    /// Remove a curated ReShade shader pack from Irori's shared `vkBasalt`
    /// shader library, preserving shared files used by other installed packs.
    pub async fn uninstall_vkbasalt_shader_pack(&self, pack: ShaderPackId) -> Result<usize> {
        let dest = Paths::get().vkbasalt_shaders_dir();
        irori_core::task::spawn_blocking(move || shader_packs::uninstall_pack(pack, &dest)).await?
    }

    /// List installed ReShade shader packs inside a game's ReShade install directory.
    pub async fn reshade_shader_packs(&self, id: &GameId) -> Result<(PathBuf, Vec<ShaderPackId>)> {
        let manifest = crate::reshade::load(GraphicsMod::Reshade, id).await?;
        let Some(m) = manifest else {
            bail!("ReShade is not installed for this game");
        };
        let shaders_dir = m.dir.join("reshade-shaders");
        let dir_clone = shaders_dir.clone();
        let installed =
            irori_core::task::spawn_blocking(move || shader_packs::installed_packs(&dir_clone))
                .await
                .unwrap_or_default();
        Ok((shaders_dir, installed))
    }

    /// Install or reinstall a curated shader pack directly into a game's ReShade
    /// `reshade-shaders/` folder.
    pub async fn install_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<usize> {
        let manifest = crate::reshade::load(GraphicsMod::Reshade, id).await?;
        let Some(m) = manifest else {
            bail!("ReShade is not installed for this game");
        };
        let dest = m.dir.join("reshade-shaders");
        shader_packs::install_pack(pack, &dest, &progress, &cancel).await
    }

    /// Remove a curated shader pack from a game's ReShade `reshade-shaders/`
    /// folder, preserving shared files still used by other installed packs.
    pub async fn uninstall_reshade_shader_pack(
        &self,
        id: &GameId,
        pack: ShaderPackId,
    ) -> Result<usize> {
        let manifest = crate::reshade::load(GraphicsMod::Reshade, id).await?;
        let Some(m) = manifest else {
            bail!("ReShade is not installed for this game");
        };
        let dest = m.dir.join("reshade-shaders");
        irori_core::task::spawn_blocking(move || shader_packs::uninstall_pack(pack, &dest)).await?
    }

    /// Detect local proxy/hook DLLs in a game's install/executable folder,
    /// excluding DLLs already managed by ReShade or OptiScaler.
    pub async fn detect_game_proxy_dlls(&self, id: &GameId) -> Result<Vec<String>> {
        let game = self.installed_game(id)?;
        let Some(root) = game.install_path() else {
            return Ok(Vec::new());
        };
        let exe = self.configured_exe(id, &game);
        let mut managed = Vec::new();
        for kind in [GraphicsMod::Reshade, GraphicsMod::Optiscaler] {
            if let Ok(Some(m)) = crate::reshade::load(kind, id).await {
                managed.push(m.dll);
                managed.extend(m.overrides);
            }
        }
        irori_core::task::spawn_blocking(move || {
            irori_runtime::proxy_dlls::detect_local_proxy_dlls(&root, exe.as_deref(), &managed)
        })
        .await
        .map_err(Into::into)
    }
}
