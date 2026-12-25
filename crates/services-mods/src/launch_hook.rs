//! Launch hook and startup mod recovery registration for [`irori_services::Backend`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use irori_core::{GameId, GameInfo, async_trait};
use irori_services::Backend;
use irori_services::extensions::LaunchHook;
use irori_services::steam_launch_compose::{SteamGameLaunchExtras, normalize_dll_name};

use crate::Svc;

struct ModsLaunchHook;

#[async_trait]
impl LaunchHook for ModsLaunchHook {
    async fn apply_wine_env(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        Svc(backend).mods_launch_env(id, game, env).await;
    }

    async fn steam_launch_extras(
        &self,
        backend: &Backend,
        id: &GameId,
        game: Option<&GameInfo>,
        extras: &mut SteamGameLaunchExtras,
    ) {
        let Some(game) = game else {
            return;
        };
        let mut mods_env = BTreeMap::new();
        Svc(backend).mods_launch_env(id, game, &mut mods_env).await;
        if let Some(raw) = mods_env.get("WINEDLLOVERRIDES") {
            for entry in raw.split(';') {
                let names = entry.split('=').next().unwrap_or("");
                for dll in names.split(',') {
                    if let Some(norm) = normalize_dll_name(dll) {
                        extras.active_dll_overrides.push(norm);
                        extras.has_mod_dlls = true;
                    }
                }
            }
        }
    }

    async fn deploy_before_launch(
        &self,
        backend: &Backend,
        id: &GameId,
        game: &GameInfo,
        log_file: &Path,
    ) -> Result<bool> {
        Svc(backend).apply_mods(id, game, log_file).await
    }

    async fn restore_after_launch(&self, backend: &Backend, id: &GameId, title: &str) {
        Svc(backend).restore_mods(id, title).await;
    }
}

/// Register mod launch hooks and startup mod-recovery task on `backend`.
pub fn register(backend: &Backend) {
    backend.register_launch_hook(Arc::new(ModsLaunchHook));
    if backend.is_interactive() {
        let b = backend.clone();
        backend.spawn(async move {
            b.wait_until_sessions_adopted().await;
            Svc(&b).recover_mods().await;
        });
    }
}
