//! Script extender (Elder Scrolls / Fallout / Bethesda) and Unity mod loader
//! (`BepInEx` / `MelonLoader`) detection, toggling, and Wine proxy DLL
//! resolution for [`Svc`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, GameInfo, Runner};
use irori_mods::loaders::{
    self, UnityProxyDirectives, UnmanagedUnityLoaders, classify_unity_loader_mod,
    detect_bethesda_extender, detect_unmanaged_unity_loaders, find_extender_loader, is_unity_game,
    resolve_active_unity_loader, resolve_unity_proxy_directives, target_matches_extender,
};
use irori_mods::{ModLibrary, ModList, UnityModLoader};

use crate::Svc;

use super::{lock_for, supports_mods};

/// A Bethesda / Elder Scrolls / Fallout game's script extender (SKSE, F4SE, OBSE, OBSE64, NVSE, FOSE, MWSE, SFSE).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptExtender {
    pub name: &'static str,
    /// Its loader's relative path, as the game folder or an enabled mod spells it.
    pub loader: String,
    /// The loader is in the game folder or an enabled mod.
    pub available: bool,
    /// The game starts through the loader (its `targetExe`).
    pub in_use: bool,
    /// Steam starts the game's own program, whatever `targetExe` says.
    pub steam: bool,
}

/// Detected Unity mod loader state (`Off`, `BepInEx`, or `MelonLoader`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnityLoader {
    /// Effective active loader.
    pub active: UnityModLoader,
    /// Whether BepInEx was found in `game_dir` or installed mods.
    pub bepinex_installed: bool,
    /// Whether MelonLoader was found in `game_dir` or installed mods.
    pub melonloader_installed: bool,
    /// Whether BepInEx is installed directly in `game_dir` (unmanaged).
    pub bepinex_in_game_dir: bool,
    /// Whether MelonLoader is installed directly in `game_dir` (unmanaged).
    pub melonloader_in_game_dir: bool,
}

/// Detect the game's script extender status (only for detected Elder Scrolls / Fallout / Bethesda titles).
pub(crate) fn detect_script_extender(
    game_dir: &Path,
    enabled: &[(String, Vec<String>)],
    target_exe: &str,
    steam: bool,
) -> Option<ScriptExtender> {
    let spec = detect_bethesda_extender(game_dir)?;
    let found = find_extender_loader(game_dir, enabled, spec.loaders);
    let fallback = spec.loaders.first().copied().unwrap_or_default();
    Some(ScriptExtender {
        name: spec.name,
        available: found.is_some(),
        loader: found.unwrap_or_else(|| fallback.to_string()),
        in_use: target_matches_extender(target_exe, spec.loaders),
        steam,
    })
}

/// Detect Unity mod loader status (only for detected Unity games).
pub(crate) fn detect_unity_loader(
    game_dir: &Path,
    lib: &ModLibrary,
    list: &ModList,
    target_exe: &str,
) -> Option<UnityLoader> {
    let exe_path = resolve_target_exe(game_dir, target_exe);
    if !is_unity_game(game_dir, exe_path.as_deref()) {
        return None;
    }
    let unmanaged = detect_unmanaged_unity_loaders(game_dir);
    let mut managed_bepinex = false;
    let mut managed_bepinex_enabled = false;
    let mut managed_melon = false;
    let mut managed_melon_enabled = false;

    for m in &list.mods {
        let files = lib.index(&m.id).unwrap_or_default();
        match classify_unity_loader_mod(m, &files) {
            Some(UnityModLoader::BepInEx) => {
                managed_bepinex = true;
                managed_bepinex_enabled |= m.enabled;
            }
            Some(UnityModLoader::MelonLoader) => {
                managed_melon = true;
                managed_melon_enabled |= m.enabled;
            }
            Some(UnityModLoader::Off) | None => {}
        }
    }

    let active = resolve_active_unity_loader(
        list.unity_loader,
        managed_bepinex_enabled,
        managed_melon_enabled,
        unmanaged,
        cfg!(windows),
    );
    Some(UnityLoader {
        active,
        bepinex_installed: unmanaged.bepinex || managed_bepinex,
        melonloader_installed: unmanaged.melonloader || managed_melon,
        bepinex_in_game_dir: unmanaged.bepinex,
        melonloader_in_game_dir: unmanaged.melonloader,
    })
}

/// Compute effective Wine proxy DLL directives for a game's mods + Unity loader.
pub(crate) fn game_proxy_directives(
    lib: &ModLibrary,
    game_dir: &Path,
) -> Result<UnityProxyDirectives> {
    if !lib.root().exists() {
        return Ok(UnityProxyDirectives::default());
    }
    let list = lib.load()?;
    let base = if list.any_enabled() {
        irori_mods::proxy::enabled_proxy_dlls(lib, game_dir)?
    } else {
        Vec::new()
    };
    Ok(resolve_unity_proxy_directives(
        game_dir,
        list.unity_loader,
        &base,
    ))
}

/// Apply [`UnityProxyDirectives`] to `WINEDLLOVERRIDES` in `env`.
pub(crate) fn apply_proxy_directives(
    directives: &UnityProxyDirectives,
    env: &mut BTreeMap<String, String>,
) {
    let mut add: Vec<(&str, &str)> =
        Vec::with_capacity(directives.native_builtin.len() + directives.builtin_only.len());
    for dll in &directives.native_builtin {
        add.push((dll.as_str(), "n,b"));
    }
    for dll in &directives.builtin_only {
        add.push((dll.as_str(), "b"));
    }
    if add.is_empty() {
        return;
    }
    let key = env
        .keys()
        .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
        .cloned()
        .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
    let value = irori_runtime::env::add_dll_overrides(env.get(&key).map(String::as_str), &add);
    env.insert(key, value);
}

/// Pure plan for Steam `user.reg` proxy DLL sync on launch (`enable = true`)
/// and cleanup on exit (`enable = false`), working even when `list.mods` is empty.
pub(crate) fn steam_proxy_sync_plan(
    directives: &UnityProxyDirectives,
    enable: bool,
) -> (Vec<String>, Vec<String>) {
    if enable {
        (
            directives.native_builtin.clone(),
            directives.builtin_only.clone(),
        )
    } else {
        (Vec::new(), directives.native_builtin.clone())
    }
}

/// Keep `list.unity_loader` consistent when the user toggles an individual mod
/// or disables every mod from the list.
pub(crate) fn sync_unity_loader_after_toggle(
    lib: &ModLibrary,
    game_dir: Option<&Path>,
    list: &mut ModList,
    toggled_mod_id: Option<&str>,
    enabled: bool,
) {
    let unmanaged: UnmanagedUnityLoaders = game_dir
        .map(detect_unmanaged_unity_loaders)
        .unwrap_or_default();
    if let Some(mod_id) = toggled_mod_id {
        let Some(entry) = list.get(mod_id) else {
            return;
        };
        let files = lib.index(mod_id).unwrap_or_default();
        let Some(kind) = classify_unity_loader_mod(entry, &files) else {
            return;
        };
        if enabled {
            if list.unity_loader.is_some_and(|cur| cur != kind) {
                list.unity_loader = Some(kind);
            }
        } else if list.unity_loader == Some(kind) {
            let other_enabled = list.mods.iter().any(|m| {
                m.id != mod_id
                    && m.enabled
                    && classify_unity_loader_mod(m, &lib.index(&m.id).unwrap_or_default())
                        == Some(kind)
            });
            let kept_by_disk = match kind {
                UnityModLoader::BepInEx => unmanaged.bepinex,
                UnityModLoader::MelonLoader => unmanaged.melonloader,
                UnityModLoader::Off => false,
            };
            if !other_enabled && !kept_by_disk {
                list.unity_loader = None;
            }
        }
    } else if !enabled {
        let clear = match list.unity_loader {
            Some(UnityModLoader::BepInEx) => !unmanaged.bepinex,
            Some(UnityModLoader::MelonLoader) => !unmanaged.melonloader,
            _ => false,
        };
        if clear {
            list.unity_loader = None;
        }
    }
}

fn resolve_target_exe(game_dir: &Path, target_exe: &str) -> Option<PathBuf> {
    let trimmed = target_exe.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        Some(path)
    } else {
        Some(game_dir.join(path))
    }
}

fn join_rel_platform(root: &Path, rel: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for segment in rel.split('/').filter(|s| !s.is_empty()) {
        path.push(segment);
    }
    path
}

impl Svc<'_> {
    /// Start an Elder Scrolls / Fallout / Bethesda game through its script
    /// extender's loader (`targetExe`), or again through its own program.
    /// Turning it off leaves a custom program the user chose alone.
    pub async fn set_script_extender(&self, id: &GameId, on: bool) -> Result<()> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let lib = ModLibrary::for_game(id);
        let dir = game_dir.clone();
        let (spec, found) = self
            .spawn_blocking(
                move || -> Result<Option<(loaders::ExtenderSpec, Option<String>)>> {
                    let Some(spec) = detect_bethesda_extender(&dir) else {
                        return Ok(None);
                    };
                    let list = lib.load()?;
                    let enabled: Vec<(String, Vec<String>)> = list
                        .mods
                        .iter()
                        .filter(|m| m.enabled)
                        .map(|m| Ok((m.id.clone(), lib.index(&m.id)?)))
                        .collect::<Result<_>>()?;
                    let found = find_extender_loader(&dir, &enabled, spec.loaders);
                    Ok(Some((spec, found)))
                },
            )
            .await??
            .context("Irori doesn't know a script extender for this game")?;
        if on {
            let loader = found.with_context(|| {
                let expected = spec.loaders.first().copied().unwrap_or_default();
                format!(
                    "{} ({expected}) was not found in the game folder or enabled mods",
                    spec.name
                )
            })?;
            let path = join_rel_platform(&game_dir, &loader)
                .to_string_lossy()
                .into_owned();
            self.settings
                .set_game_value(id, "targetExe", Some(serde_json::Value::String(path)));
        } else {
            let current = self.settings.game(id).target_exe;
            if target_matches_extender(&current, spec.loaders) {
                self.settings.set_game_value(id, "targetExe", None);
            }
        }
        self.mods_changed(id);
        Ok(())
    }

    /// Select the Unity mod loader (`Off`, `BepInEx`, or `MelonLoader`) for a
    /// Unity game: saves `unity_loader` in `mods.json` and mutually exclusively
    /// toggles any managed BepInEx / MelonLoader loader mods.
    pub async fn set_unity_mod_loader(&self, id: &GameId, loader: UnityModLoader) -> Result<()> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let target_exe = self.settings.game(id).target_exe;
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let changed = self
            .spawn_blocking(move || -> Result<bool> {
                let exe_path = resolve_target_exe(&game_dir, &target_exe);
                if !is_unity_game(&game_dir, exe_path.as_deref()) {
                    bail!("BepInEx and MelonLoader are only available for Unity games");
                }
                let mut list = lib.load()?;
                let mut changed = list.unity_loader != Some(loader);
                list.unity_loader = Some(loader);
                for m in &mut list.mods {
                    let files = lib.index(&m.id).unwrap_or_default();
                    if let Some(kind) = classify_unity_loader_mod(m, &files) {
                        let want = kind == loader;
                        if m.enabled != want {
                            m.enabled = want;
                            changed = true;
                        }
                    }
                }
                if changed {
                    irori_mods::profiles::sync_active_profile(&mut list);
                    lib.save(&list)?;
                }
                Ok(changed)
            })
            .await??;
        if changed {
            self.mods_changed(id);
        }
        Ok(())
    }

    /// Before a launch under Wine: prefer the game folder's copy of each
    /// active proxy DLL (`winhttp.dll` for BepInEx, `version.dll` for
    /// MelonLoader, etc.) and suppress inactive unmanaged Unity loaders (`=b`),
    /// merged into `WINEDLLOVERRIDES`.
    pub(crate) async fn mods_launch_env(
        &self,
        id: &GameId,
        game: &GameInfo,
        env: &mut BTreeMap<String, String>,
    ) {
        if !supports_mods(game) {
            return;
        }
        let Some(game_dir) = game.install_path() else {
            return;
        };
        let lib = ModLibrary::for_game(id);
        let directives = self
            .spawn_blocking(move || game_proxy_directives(&lib, &game_dir))
            .await;
        match directives {
            Ok(Ok(d)) => apply_proxy_directives(&d, env),
            Ok(Err(e)) => tracing::warn!("proxy DLLs of the mods of {id}: {e:#}"),
            Err(e) => tracing::warn!("proxy DLLs of the mods of {id}: {e:#}"),
        }
    }

    /// Sync mod & Unity loader proxy DLLs into a Steam Proton prefix's
    /// `user.reg`. Returns `true` when at least one DLL override was synced.
    pub(crate) async fn sync_steam_mod_proxy_dlls(
        &self,
        id: &GameId,
        lib: &ModLibrary,
        game_dir: &Path,
        enable: bool,
    ) -> bool {
        if id.runner != Runner::Steam || !cfg!(target_os = "linux") {
            return false;
        }
        let (lib_c, dir_c) = (lib.clone(), game_dir.to_path_buf());
        let directives = self
            .spawn_blocking(move || game_proxy_directives(&lib_c, &dir_c))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let (enable_dlls, disable_dlls) = steam_proxy_sync_plan(&directives, enable);
        if enable_dlls.is_empty() && disable_dlls.is_empty() {
            return false;
        }
        self.sync_steam_user_reg_hook(id, &enable_dlls, &disable_dlls)
            .await;
        true
    }
}
