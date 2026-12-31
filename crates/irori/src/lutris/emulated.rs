//! Emulated-game addition helper for Lutris imports, preserving ScummVM
//! `game_id` metadata when present.

use std::path::Path;

use irori_core::GameId;
use irori_services::Backend;
use serde_json::Value;

use super::{LutrisSkip, LutrisSummary};

pub(super) struct EmulatedImport<'a> {
    pub rom: &'a Path,
    pub system: &'a str,
    pub engine: &'a str,
    pub name: &'a str,
    pub game_id: Option<&'a str>,
}

pub(super) async fn apply_emulated_import(
    backend: &Backend,
    emulation: Option<&irori_emulation::EmulationStore>,
    req: EmulatedImport<'_>,
    summary: &mut LutrisSummary,
) -> Option<GameId> {
    let EmulatedImport {
        rom,
        system,
        engine,
        name,
        game_id,
    } = req;
    let skip = |summary: &mut LutrisSummary, reason: &str, detail: Option<String>| {
        summary.skipped.push(LutrisSkip {
            title: name.to_string(),
            reason: reason.to_string(),
            detail,
        });
    };
    let Some(store) = emulation else {
        skip(summary, "unavailable", None);
        return None;
    };
    if irori_ui::engines::systems::get(system).is_none() {
        skip(summary, "systemNotSupported", Some(system.to_string()));
        return None;
    }
    match add_emulated_game(store, rom, system, name, game_id).await {
        Ok(id) => {
            if irori_ui::engines::EngineRef::parse(engine)
                .is_some_and(|r| irori_ui::engines::engine(&r.engine).is_some())
            {
                backend.settings.set_game_value(
                    &id,
                    "iroriEngine",
                    Some(Value::String(engine.to_string())),
                );
            }
            Some(id)
        }
        Err(e) => {
            skip(summary, "failed", Some(format!("{e:#}")));
            None
        }
    }
}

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
