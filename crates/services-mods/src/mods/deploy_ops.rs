//! Mod deployment orchestration (`apply_mods`, deploy method overrides,
//! per-mod `deploy_to_root`, and Linux opt-in `case_alias_symlinks`).

use std::path::Path;

use anyhow::{Result, bail};
use irori_core::{GameId, GameInfo};
use irori_mods::{Applied, DeployMethod, LinkKind, ModLibrary, deploy, overlay};

use crate::Svc;

use super::{VANILLA_LAUNCHES, lock_for, supports_mods};

impl Svc<'_> {
    pub async fn set_mod_method(&self, id: &GameId, method: DeployMethod) -> Result<()> {
        self.edit_mods(id, |list| {
            let changed = list.method != method;
            list.method = method;
            changed
        })
        .await
    }

    /// Toggle whether mod `mod_id` deploys directly into the game root instead
    /// of the game's data subfolder.
    pub async fn set_mod_deploy_to_root(
        &self,
        id: &GameId,
        mod_id: &str,
        to_root: bool,
    ) -> Result<bool> {
        let (_, game_dir) = self.mod_game_idle(id)?;
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        let lib = ModLibrary::for_game(id);
        let app = self.settings.app();
        let mod_id = mod_id.to_string();
        let changed = self
            .spawn_blocking(move || -> Result<bool> {
                let mut list = lib.load()?;
                lib.set_deploy_to_root(&mut list, &mod_id, &game_dir, to_root, &app)
            })
            .await??;
        if changed {
            self.mods_changed(id);
        }
        Ok(changed)
    }

    /// Toggle Linux opt-in case-alias symlinks beside deployed mod folders.
    pub async fn set_mod_case_alias_symlinks(&self, id: &GameId, enabled: bool) -> Result<()> {
        self.edit_mods(id, |list| {
            let changed = list.case_alias_symlinks != enabled;
            list.case_alias_symlinks = enabled;
            changed
        })
        .await
    }

    /// Before the game starts: apply its enabled mods. Returns whether
    /// anything was applied (then [`Backend::restore_mods`] must follow).
    pub(crate) async fn apply_mods(
        &self,
        id: &GameId,
        game: &GameInfo,
        log: &Path,
    ) -> Result<bool> {
        if !supports_mods(game) {
            return Ok(false);
        }
        if VANILLA_LAUNCHES.lock().remove(id) {
            irori_services::games::append_log(log, "Mods: skipped (Play Vanilla launch)\n");
            return Ok(false);
        }
        let lib = ModLibrary::for_game(id);
        if !lib.root().exists() {
            return Ok(false);
        }
        let lock = lock_for(id);
        let _guard = lock.lock().await;
        // A deployment a crash left behind comes out first.
        self.take_out(&lib).await?;
        let list = lib.load()?;
        let Some(game_dir) = game.install_path().filter(|d| d.is_dir()) else {
            return Ok(false);
        };
        if !list.any_enabled() {
            if list.unity_loader.is_some()
                && self
                    .sync_steam_mod_proxy_dlls(id, &lib, &game_dir, true)
                    .await
            {
                return Ok(true);
            }
            return Ok(false);
        }
        let layers = lib.layers(&list)?;
        let count = list.mods.iter().filter(|m| m.enabled).count();
        let has_exclusions = layers.iter().any(|l| !l.excluded.is_empty());
        let tool = match list.method {
            DeployMethod::Auto if !has_exclusions => {
                self.spawn_blocking(|| overlay::can_mount().then(overlay::tool).flatten())
                    .await?
            }
            DeployMethod::Vfs => {
                if has_exclusions {
                    bail!(
                        "VFS overlay mode does not support per-file exclusions; switch to Auto, Hardlinks, or Symlinks"
                    );
                }
                let found = self
                    .spawn_blocking(|| overlay::can_mount().then(overlay::tool).flatten())
                    .await?;
                if found.is_none() {
                    bail!(
                        "fuse-overlayfs is not available in this environment; switch deployment mode to Auto, Hardlinks, or Symlinks"
                    );
                }
                found
            }
            _ => None,
        };
        if let Some(tool) = tool {
            let lower = &layers[..layers.len() - 1];
            let mut manifest = irori_mods::Deployment {
                game_dir: game_dir.clone(),
                applied: Applied::Overlay {
                    upper: lib.written_dir(),
                },
                files: Vec::new(),
                dirs: Vec::new(),
                case_aliases: Vec::new(),
                created_at: irori_core::util::now_rfc3339(),
                blocked: None,
            };
            irori_core_io::json_store::write(&lib.manifest_file(), &manifest)?;
            match overlay::mount(&tool, &game_dir, lower, &lib.written_dir(), &lib.work_dir()).await
            {
                Ok(()) => {
                    if list.case_alias_symlinks {
                        let dir_for_aliases = game_dir.clone();
                        manifest.case_aliases = self
                            .spawn_blocking(move || {
                                irori_mods::case_alias::create_case_aliases(&dir_for_aliases, &[])
                            })
                            .await?;
                        irori_core_io::json_store::write(&lib.manifest_file(), &manifest)?;
                    }
                    irori_services::games::append_log(
                        log,
                        &format!("Mods: {count} applied with fuse-overlayfs\n"),
                    );
                    self.write_plugin_list(id, &lib, &game_dir, log).await;
                    self.sync_steam_mod_proxy_dlls(id, &lib, &game_dir, true)
                        .await;
                    self.mods_changed(id);
                    return Ok(true);
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    if overlay::is_environment_mount_error(&msg) {
                        overlay::mark_unavailable();
                    }
                    if let Err(rm) = std::fs::remove_file(lib.manifest_file())
                        && rm.kind() != std::io::ErrorKind::NotFound
                    {
                        tracing::warn!("cleaning overlay manifest: {rm}");
                    }
                    if list.method == DeployMethod::Vfs {
                        return Err(e.context("VFS overlay mount failed"));
                    }
                    tracing::warn!(
                        "mounting mods over {}: {msg}; linking instead",
                        game_dir.display()
                    );
                    irori_services::games::append_log(
                        log,
                        &format!("Mods: fuse-overlayfs failed ({msg}); linking instead\n"),
                    );
                }
            }
        }
        let manifest = lib.manifest_file();
        let kinds: &'static [LinkKind] = match list.method {
            DeployMethod::Symlinks => &[LinkKind::Symbolic, LinkKind::Copy],
            DeployMethod::Auto | DeployMethod::Hardlinks | DeployMethod::Vfs => {
                &[LinkKind::Hard, LinkKind::Symbolic, LinkKind::Copy]
            }
        };
        let case_aliases = list.case_alias_symlinks;
        let deployed = {
            let (game_dir, manifest, lib_root, game_id) = (
                game_dir.clone(),
                manifest.clone(),
                lib.root().to_path_buf(),
                id.clone(),
            );
            self.spawn_blocking(move || {
                // On Windows, symlinks need elevation/Developer Mode, so cross-drive
                // installs mirror enabled mods once on the game's volume for instant
                // NTFS hard links.
                let mirrored = if cfg!(windows) {
                    match irori_mods::mirror::prepare_same_volume_layers(
                        &lib_root, &game_dir, &game_id, &layers,
                    ) {
                        Ok(Some((_, m))) => Some(m),
                        Ok(None) => None,
                        Err(e) => {
                            tracing::warn!("same-volume mod mirror failed, copying instead: {e:#}");
                            None
                        }
                    }
                } else {
                    None
                };
                let effective = mirrored.as_deref().unwrap_or(&layers);
                deploy::deploy_links_with_kinds(
                    &game_dir,
                    effective,
                    &manifest,
                    kinds,
                    case_aliases,
                )
            })
            .await?
        };
        match deployed {
            Ok(d) => {
                irori_services::games::append_log(
                    log,
                    &format!("Mods: {count} applied, {} files linked\n", d.files.len()),
                );
                self.write_plugin_list(id, &lib, &game_dir, log).await;
                self.sync_steam_mod_proxy_dlls(id, &lib, &game_dir, true)
                    .await;
                self.mods_changed(id);
                Ok(true)
            }
            Err(e) => {
                // Take back whatever got in before the failure.
                if let Err(undo) = self.take_out(&lib).await {
                    tracing::error!("undoing a failed mod deployment: {undo:#}");
                }
                Err(e.context("the mods could not be applied"))
            }
        }
    }
}
