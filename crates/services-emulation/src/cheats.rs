//! Per-game emulation cheats, 60 FPS patches, and widescreen patches across
//! PCSX2, RPCS3, Dolphin, DuckStation, PPSSPP, and RetroArch. Runs filesystem
//! and network work off the UI thread and blocks mutations while the game is
//! actively running.

use anyhow::{Context as _, Result};
use irori_core::GameId;
use irori_engines::cheats::{self, GameCheatContext};
use irori_engines::cheevos::Roots;
use irori_services::Backend;

pub use irori_engines::cheats::{
    CheatCategory, CheatEntry, CheatListResult, PatchUpdateReport, RaCompatibility,
};

use crate::{ResolvedEmuGame, ensure_emu_not_running, resolve_emu_game};

fn cheat_ctx(resolved: &ResolvedEmuGame) -> GameCheatContext {
    let serial = cheats::detect_serial(resolved.rom_path.as_deref(), resolved.system.as_deref());
    GameCheatContext {
        engine_id: resolved.engine_id.clone(),
        rom_path: resolved.rom_path.clone(),
        serial,
        title: resolved.title.clone(),
        system: resolved.system.clone(),
        ra_hardcore: true,
    }
}

pub(crate) async fn list_emu_cheats(backend: &Backend, id: &GameId) -> Result<CheatListResult> {
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = cheat_ctx(&resolved);
    let install = resolved.install;
    tokio::task::spawn_blocking(move || {
        let roots = Roots::current();
        cheats::list_cheats(&ctx, &install, &roots)
    })
    .await
    .context("cheat lookup worker stopped")?
}

pub(crate) async fn toggle_emu_cheat(
    backend: &Backend,
    id: &GameId,
    cheat_id: String,
    enabled: bool,
) -> Result<CheatListResult> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = cheat_ctx(&resolved);
    let install = resolved.install;
    tokio::task::spawn_blocking(move || {
        let roots = Roots::current();
        cheats::toggle_cheat(&ctx, &install, &roots, &cheat_id, enabled)
    })
    .await
    .context("cheat toggle worker stopped")?
}

pub(crate) async fn add_custom_gecko(
    backend: &Backend,
    id: &GameId,
    name: String,
    code: String,
) -> Result<CheatListResult> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let ctx = cheat_ctx(&resolved);
    let install = resolved.install;
    tokio::task::spawn_blocking(move || {
        let roots = Roots::current();
        cheats::add_custom_gecko(&ctx, &install, &roots, &name, &code)
    })
    .await
    .context("gecko add worker stopped")?
}

pub(crate) async fn update_official_emu_patches(
    backend: &Backend,
    id: &GameId,
) -> Result<PatchUpdateReport> {
    ensure_emu_not_running(backend, id)?;
    let resolved = resolve_emu_game(backend, id).await?;
    let roots = Roots::current();
    let client = irori_core_io::http::client();
    cheats::update_official_patches(&resolved.engine_id, &resolved.install, &roots, &client).await
}

#[cfg(test)]
mod tests {
    use irori_engines::cheats::is_supported_engine;

    #[test]
    fn supported_engine_check_matches_expected_emulators() {
        for ok in [
            "pcsx2",
            "rpcs3",
            "dolphin",
            "duckstation",
            "ppsspp",
            "retroarch",
        ] {
            assert!(is_supported_engine(ok), "{ok}");
        }
        assert!(!is_supported_engine("scummvm"));
    }
}
