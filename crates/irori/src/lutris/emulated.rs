//! Emulated-game addition helper for Lutris imports, preserving ScummVM
//! `game_id` metadata when present.

use std::path::Path;

use irori_core::GameId;

pub(super) async fn add_emulated_game(
    store: &irori_emulation::EmulationStore,
    rom: &Path,
    system: &str,
    name: &str,
    game_id: Option<&str>,
) -> anyhow::Result<GameId> {
    if system == "scummvm"
        && let Some(target) = game_id.map(str::trim).filter(|id| !id.is_empty())
    {
        let meta = irori_emulation::ScummvmMeta {
            target: target.to_string(),
            from_config: false,
            game_id: Some(target.to_string()),
            engine_id: None,
            config_path: None,
        };
        return store
            .add_scummvm_game(rom, Some(name.to_string()), meta)
            .await;
    }
    store
        .add_game(rom, Some(system), Some(name.to_string()))
        .await
}
