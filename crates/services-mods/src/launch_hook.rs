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
        apply_mods_env_to_steam_extras(&mods_env, extras);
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

/// Split mod `WINEDLLOVERRIDES` entries into active (`n` / `n,b`) and inactive
/// (`b` / `d`) Steam Launch Options DLL lists.
pub(crate) fn apply_mods_env_to_steam_extras(
    mods_env: &BTreeMap<String, String>,
    extras: &mut SteamGameLaunchExtras,
) {
    let Some(raw) = mods_env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .map(|(_, v)| v.as_str())
    else {
        return;
    };
    for entry in raw.split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (names, mode) = match entry.split_once('=') {
            Some((n, m)) => (n, m.trim().to_ascii_lowercase()),
            None => (entry, String::new()),
        };
        let is_suppressed = matches!(mode.as_str(), "b" | "d" | "builtin" | "disabled");
        for dll in names.split(',') {
            let Some(norm) = normalize_dll_name(dll) else {
                continue;
            };
            if is_suppressed {
                extras.inactive_dll_overrides.push(norm);
            } else {
                extras.active_dll_overrides.push(norm);
                extras.has_mod_dlls = true;
            }
        }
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
