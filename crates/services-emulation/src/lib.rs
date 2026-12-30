//! Per-game emulation cheats, 60 FPS/widescreen patches, and HD texture pack
//! service extensions for [`irori_services::Backend`].

#![forbid(unsafe_code)]

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, Runner};
use irori_engines::cheats::is_supported_engine;
use irori_engines::textures::is_supported_engine as is_supported_texture_engine;
use irori_engines::{Installation, Origin};
use irori_services::Backend;

pub mod cheats;
pub mod textures;

pub use irori_engines::cheats::{
    CheatCategory, CheatEntry, CheatListResult, PatchUpdateReport, RaCompatibility,
};
pub use irori_engines::textures::{
    InstalledTexturePack, RemoteTexturePack, TextureInstallProgress, TexturePackStatus,
    TextureStage,
};

/// Resolved emulator engine and installation for an emulated game.
#[derive(Debug, Clone)]
pub(crate) struct ResolvedEmuGame {
    pub(crate) engine_id: String,
    pub(crate) install: Installation,
    pub(crate) rom_path: Option<PathBuf>,
    pub(crate) title: String,
    pub(crate) system: Option<String>,
}

/// Extension methods adding emulation cheats & patches (and later texture
/// packs) to [`Backend`].
pub trait EmulationServiceExt {
    /// Resolve the effective emulator id (`pcsx2`, `dolphin`, `retroarch`, ...)
    /// for an emulated game without performing I/O.
    fn resolved_emu_engine_id(&self, id: &GameId) -> Option<String>;

    /// True when `id` is an emulated game backed by an emulator supported by
    /// Irori's native cheats & patches manager.
    fn supports_emu_cheats(&self, id: &GameId) -> bool;

    /// List native cheats and patches for an emulated game.
    fn list_emu_cheats(&self, id: &GameId) -> impl Future<Output = Result<CheatListResult>> + Send;

    /// Toggle a single cheat or patch in the emulator's native config file.
    fn toggle_emu_cheat(
        &self,
        id: &GameId,
        cheat_id: String,
        enabled: bool,
    ) -> impl Future<Output = Result<CheatListResult>> + Send;

    /// Add and enable a custom Gecko code for a Dolphin game.
    fn add_custom_gecko(
        &self,
        id: &GameId,
        name: String,
        code: String,
    ) -> impl Future<Output = Result<CheatListResult>> + Send;

    /// Update the official patch database for PCSX2 (`patches.zip`) or RPCS3
    /// (`patch.yml`) on demand.
    fn update_official_emu_patches(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<PatchUpdateReport>> + Send;

    /// True when `id` is an emulated game backed by an emulator supported by
    /// Irori's HD texture pack manager.
    fn supports_emu_textures(&self, id: &GameId) -> bool;

    /// List installed texture pack and optionally query `archive.org` matches.
    fn list_emu_texture_packs(
        &self,
        id: &GameId,
        fetch_remote: bool,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send;

    /// Download, SHA-1 verify, extract, and activate a remote texture pack.
    fn install_remote_texture_pack(
        &self,
        id: &GameId,
        pack: RemoteTexturePack,
        cancel: CancellationToken,
        on_progress: Arc<dyn Fn(TextureInstallProgress) + Send + Sync>,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send;

    /// Install a local `.zip`, `.7z`, or folder texture pack in 1 click.
    fn install_local_texture_pack(
        &self,
        id: &GameId,
        source: PathBuf,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send;

    /// Remove an Irori-installed texture pack in 1 click.
    fn remove_emu_texture_pack(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send;
}

pub(crate) fn resolved_emu_engine_id(backend: &Backend, id: &GameId) -> Option<String> {
    if id.runner != Runner::Emulation {
        return None;
    }
    let game = backend.game(id)?;
    let gs = backend.settings.game(id);
    if !gs.engine.trim().is_empty() {
        return gs
            .engine
            .trim()
            .split(':')
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
    }
    let sys = game.system.as_deref()?;
    let app = backend.settings.app();
    if let Some(configured) = app.system_engines.get(sys)
        && !configured.trim().is_empty()
    {
        return configured
            .trim()
            .split(':')
            .next()
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
    }
    irori_engines::systems::get(sys)
        .and_then(|s| s.engines.first())
        .and_then(|r| r.split(':').next())
        .map(|s| s.to_ascii_lowercase())
}

pub(crate) async fn resolve_emu_game(backend: &Backend, id: &GameId) -> Result<ResolvedEmuGame> {
    if id.runner != Runner::Emulation {
        bail!("enhancements are only available for emulated games");
    }
    let game = backend.game(id).context("game not found in library")?;
    let gs = backend.settings.game(id);
    let statuses = backend.engine_statuses().await;
    let engine_id = resolved_emu_engine_id(backend, id)
        .or_else(|| {
            game.system
                .as_deref()
                .and_then(|s| backend.system_engine(s, &statuses))
                .map(|r| r.engine.to_ascii_lowercase())
        })
        .context("could not determine which emulator plays this game")?;

    let status = statuses
        .iter()
        .find(|s| s.manifest.id.eq_ignore_ascii_case(&engine_id));
    let install = status
        .and_then(|s| {
            if !gs.engine_version.trim().is_empty() {
                s.installations
                    .iter()
                    .find(|i| i.id() == gs.engine_version.trim())
                    .cloned()
            } else {
                None
            }
            .or_else(|| s.default_installation().cloned())
        })
        .unwrap_or_else(|| Installation {
            engine: engine_id.clone(),
            origin: Origin::System,
            program: PathBuf::from(&engine_id),
            dir: None,
            version: None,
            flatpak: None,
            size: 0,
        });

    let rom_path = game
        .install
        .as_ref()
        .map(|i| PathBuf::from(&i.executable))
        .filter(|p| !p.as_os_str().is_empty())
        .or_else(|| game.install_path());

    Ok(ResolvedEmuGame {
        engine_id,
        install,
        rom_path,
        title: game.title.clone(),
        system: game.system.clone(),
    })
}

pub(crate) fn ensure_emu_not_running(backend: &Backend, id: &GameId) -> Result<()> {
    if backend.playing_for(id).is_some() {
        bail!("close the running game before changing cheats, patches, or texture packs");
    }
    Ok(())
}

impl EmulationServiceExt for Backend {
    fn resolved_emu_engine_id(&self, id: &GameId) -> Option<String> {
        resolved_emu_engine_id(self, id)
    }

    fn supports_emu_cheats(&self, id: &GameId) -> bool {
        resolved_emu_engine_id(self, id).is_some_and(|e| is_supported_engine(&e))
    }

    fn list_emu_cheats(&self, id: &GameId) -> impl Future<Output = Result<CheatListResult>> + Send {
        let id = id.clone();
        async move { cheats::list_emu_cheats(self, &id).await }
    }

    fn toggle_emu_cheat(
        &self,
        id: &GameId,
        cheat_id: String,
        enabled: bool,
    ) -> impl Future<Output = Result<CheatListResult>> + Send {
        let id = id.clone();
        async move { cheats::toggle_emu_cheat(self, &id, cheat_id, enabled).await }
    }

    fn add_custom_gecko(
        &self,
        id: &GameId,
        name: String,
        code: String,
    ) -> impl Future<Output = Result<CheatListResult>> + Send {
        let id = id.clone();
        async move { cheats::add_custom_gecko(self, &id, name, code).await }
    }

    fn update_official_emu_patches(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<PatchUpdateReport>> + Send {
        let id = id.clone();
        async move { cheats::update_official_emu_patches(self, &id).await }
    }

    fn supports_emu_textures(&self, id: &GameId) -> bool {
        resolved_emu_engine_id(self, id).is_some_and(|e| is_supported_texture_engine(&e))
    }

    fn list_emu_texture_packs(
        &self,
        id: &GameId,
        fetch_remote: bool,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send {
        let id = id.clone();
        async move { textures::list_emu_texture_packs(self, &id, fetch_remote).await }
    }

    fn install_remote_texture_pack(
        &self,
        id: &GameId,
        pack: RemoteTexturePack,
        cancel: CancellationToken,
        on_progress: Arc<dyn Fn(TextureInstallProgress) + Send + Sync>,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send {
        let id = id.clone();
        async move { textures::install_remote_texture_pack(self, &id, pack, cancel, on_progress).await }
    }

    fn install_local_texture_pack(
        &self,
        id: &GameId,
        source: PathBuf,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send {
        let id = id.clone();
        async move { textures::install_local_texture_pack(self, &id, source, cancel).await }
    }

    fn remove_emu_texture_pack(
        &self,
        id: &GameId,
    ) -> impl Future<Output = Result<TexturePackStatus>> + Send {
        let id = id.clone();
        async move { textures::remove_emu_texture_pack(self, &id).await }
    }
}
