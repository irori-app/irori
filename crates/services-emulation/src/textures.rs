//! Service facade for per-game emulation HD texture packs (PCSX2, PPSSPP,
//! Dolphin, DuckStation, Azahar). Coordinates `archive.org` discovery,
//! cancellable streamed downloads with 2x disk-space checks, local `.zip`/`.7z`/folder
//! installation, running-game guards, and 1-click removal off the UI thread.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::cmd_spec::CancellationToken;
use irori_core::{GameId, Paths};
use irori_engines::cheevos::Roots;
use irori_engines::textures::{self, GameTextureContext};
use irori_services::Backend;

pub use irori_engines::textures::{
    InstalledTexturePack, RemoteTexturePack, TextureInstallProgress, TexturePackStatus,
    TextureStage, is_supported_engine,
};

use crate::{ResolvedEmuGame, ensure_emu_not_running, resolve_emu_game};

fn texture_ctx(resolved: &ResolvedEmuGame) -> GameTextureContext {
    GameTextureContext {
        engine_id: resolved.engine_id.clone(),
        rom_path: resolved.rom_path.clone(),
        serial: None,
        system: resolved.system.clone(),
    }
}

/// List installed texture pack and optionally query `archive.org` matches.
pub async fn list_emu_texture_packs(
    backend: &Backend,
    id: &GameId,
    fetch_remote: bool,
) -> Result<TexturePackStatus> {
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = texture_ctx(&resolved);
    let roots = Roots::current();
    let cache_dir = Paths::get().cache.clone();
    let client = irori_core_io::http::client();
    textures::status(
        &ctx,
        &resolved.install,
        &roots,
        &cache_dir,
        &client,
        fetch_remote,
    )
    .await
}

/// Download, SHA-1 verify, extract, and activate a remote texture pack.
pub async fn install_remote_texture_pack(
    backend: &Backend,
    id: &GameId,
    pack: RemoteTexturePack,
    cancel: CancellationToken,
    on_progress: Arc<dyn Fn(TextureInstallProgress) + Send + Sync>,
) -> Result<TexturePackStatus> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = texture_ctx(&resolved);
    let roots = Roots::current();
    let scratch = Paths::get().cache.join("textures").join("downloads");
    let client = irori_core_io::http::client();
    textures::install::install_remote_pack(
        &ctx,
        &resolved.install,
        &roots,
        &pack,
        &scratch,
        (&client, &cancel),
        on_progress.as_ref(),
    )
    .await?;
    list_emu_texture_packs(backend, id, true).await
}

/// Install a local `.zip`, `.7z`, or folder texture pack in 1 click.
pub async fn install_local_texture_pack(
    backend: &Backend,
    id: &GameId,
    source: PathBuf,
    cancel: CancellationToken,
) -> Result<TexturePackStatus> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = texture_ctx(&resolved);
    let install = resolved.install;
    tokio::task::spawn_blocking(move || {
        let roots = Roots::current();
        textures::install::install_local_pack(&ctx, &install, &roots, &source, &cancel)
    })
    .await
    .context("texture pack install worker stopped")??;
    list_emu_texture_packs(backend, id, false).await
}

/// Remove an Irori-installed texture pack in 1 click.
pub async fn remove_emu_texture_pack(backend: &Backend, id: &GameId) -> Result<TexturePackStatus> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = texture_ctx(&resolved);
    let install = resolved.install;
    tokio::task::spawn_blocking(move || {
        let roots = Roots::current();
        textures::install::remove_installed_pack(&ctx, &install, &roots)
    })
    .await
    .context("texture pack removal worker stopped")??;
    list_emu_texture_packs(backend, id, false).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_texture_engines_match_plan() {
        for ok in ["pcsx2", "ppsspp", "dolphin", "duckstation", "azahar"] {
            assert!(is_supported_engine(ok), "{ok}");
        }
        assert!(!is_supported_engine("retroarch"));
    }
}
