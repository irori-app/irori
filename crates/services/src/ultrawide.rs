//! Backend service for 1-click Ultrawide fixes (`irori_reshade::ultrawide`),
//! integrating connected display detection, PCGamingWiki facts, Anti-Cheat
//! safety checks, Steam `user.reg` proxy DLL sync, `follow_display` pre-launch
//! synchronization, and unified Steam Launch Options composition.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Runner};
use irori_extras::anticheat::{self, AntiCheatQuery};
use irori_extras::wiki::pcgamingwiki::Support as PcgwSupport;
use irori_reshade::ultrawide::{
    self, FixSourceKind, FixStrategy, HexPatchSpec, HexPreview, ProxyConflict, UltrawideConfig,
    UltrawideEndpoints, UltrawideFixCandidate, UltrawideRecord,
};

use crate::Backend;

/// Active monitor resolution and aspect summary for Ultrawide UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UltrawideDisplayInfo {
    pub width: u32,
    pub height: u32,
    pub aspect_label: String,
    pub is_ultrawide: bool,
}

impl UltrawideDisplayInfo {
    pub fn from_dimensions(width: u32, height: u32) -> Self {
        let ratio = if height == 0 {
            16.0 / 9.0
        } else {
            f64::from(width) / f64::from(height)
        };
        let aspect_label = if ratio >= 3.2 {
            "32:9".into()
        } else if ratio >= 2.0 {
            "21:9".into()
        } else if ratio >= 1.7 {
            "16:9".into()
        } else if ratio >= 1.55 {
            "16:10".into()
        } else {
            format!("{:.2}:1", ratio)
        };
        Self {
            width,
            height,
            aspect_label,
            is_ultrawide: ratio >= 2.0,
        }
    }
}

/// Lightweight local-only snapshot for the conditional Game Page Hero badge
/// (performs zero network requests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UltrawideBadgeInfo {
    pub display: UltrawideDisplayInfo,
    pub installed_name: Option<String>,
    pub enabled: bool,
}

/// Complete Ultrawide inspection state for one game.
#[derive(Debug, Clone)]
pub struct UltrawideStatus {
    pub display: Option<UltrawideDisplayInfo>,
    pub pcgw_support: Option<PcgwSupport>,
    pub detected_exe: Option<PathBuf>,
    pub has_anticheat: bool,
    pub candidates: Vec<UltrawideFixCandidate>,
    pub installed: Option<UltrawideRecord>,
    pub proxy_conflict: Option<ProxyConflict>,
    /// Unified Steam Launch Options snippet (populated ONLY for Steam games
    /// whose installed Ultrawide fix requires CLI launch flags).
    pub steam_launch_options: Option<String>,
    pub warnings: Vec<String>,
}

impl Backend {
    /// Detect the user's primary active display dimensions for Ultrawide UI.
    pub async fn primary_ultrawide_display(&self) -> Option<UltrawideDisplayInfo> {
        let report = self.displays(false).await;
        let primary = report
            .displays
            .iter()
            .find(|d| d.primary && d.enabled)
            .or_else(|| report.displays.iter().find(|d| d.enabled))
            .or_else(|| report.displays.first())?;
        let mode = primary.current.or_else(|| primary.modes.first().copied())?;
        if mode.width == 0 || mode.height == 0 {
            return None;
        }
        Some(UltrawideDisplayInfo::from_dimensions(
            mode.width,
            mode.height,
        ))
    }

    /// Lightweight local-only Ultrawide badge check for the Game Page hero.
    /// Returns `Some(...)` only when the active display is ultrawide (`>= 2.0:1`).
    /// Never makes network requests.
    pub async fn ultrawide_badge_info(&self, id: &GameId) -> Option<UltrawideBadgeInfo> {
        let display = self.primary_ultrawide_display().await?;
        if !display.is_ultrawide {
            return None;
        }
        let id_owned = id.clone();
        let rec = self
            .spawn_blocking(move || ultrawide::read_record(&id_owned).ok().flatten())
            .await
            .ok()
            .flatten();
        Some(UltrawideBadgeInfo {
            display,
            installed_name: rec.as_ref().map(|r| r.name.clone()),
            enabled: rec.as_ref().is_some_and(|r| r.enabled),
        })
    }

    /// Inspect Ultrawide status, matched live/catalog/engine fixes, proxy
    /// conflicts, and current installed record for `id`.
    pub async fn ultrawide_status(&self, id: &GameId) -> Result<UltrawideStatus> {
        let game = self.game(id).context("unknown game")?;
        let display = self.primary_ultrawide_display().await;
        let wiki = self.wiki_info(&game).await.ok();
        let pcgw = wiki.as_ref().and_then(|w| w.pcgamingwiki.as_ref());
        let pcgw_support = pcgw.and_then(|p| p.pc.ultrawide);
        let engines = pcgw.map(|p| p.pc.engines.clone()).unwrap_or_default();

        let steam_app_id = (id.runner == Runner::Steam)
            .then(|| id.app_name.to_string())
            .or_else(|| pcgw.map(|p| p.steam_id.clone()).filter(|s| !s.is_empty()));
        let gog_id = (id.runner == Runner::Gog).then(|| id.app_name.to_string());

        let game_dir = game.install_path();
        let configured_exe = self.configured_exe(id, &game);
        let detected_exe = if let Some(exe) = configured_exe {
            Some(exe)
        } else if let Some(dir) = &game_dir {
            let dir_clone = dir.clone();
            self.spawn_blocking(move || {
                irori_reshade::detect::detect(
                    &dir_clone,
                    None,
                    None,
                    &irori_reshade::CompatList::default(),
                )
                .ok()
                .map(|d| d.exe)
            })
            .await
            .ok()
            .flatten()
        } else {
            None
        };

        let has_anticheat = anticheat::lookup(&AntiCheatQuery {
            title: &game.title,
            epic_namespace: game.namespace.as_deref().filter(|n| !n.is_empty()),
            steam_app_id: steam_app_id.as_deref(),
        })
        .await
        .is_some_and(|ac| !ac.anticheats.is_empty());

        let custom_url = self.settings.app().ultrawide_catalog_url.clone();
        let endpoints = UltrawideEndpoints::official(&custom_url);
        let (catalog, live, warnings) = ultrawide::fetch_live_catalog(&endpoints).await;

        let candidates = ultrawide::match_and_rank(
            &game.title,
            steam_app_id.as_deref(),
            gog_id.as_deref(),
            detected_exe.as_deref(),
            game_dir.as_deref(),
            &engines,
            &catalog,
            &live,
        );

        let installed = ultrawide::read_record(id)?;
        let proxy_conflict = candidates.first().and_then(|top| {
            let exe_dir = detected_exe
                .as_deref()
                .and_then(Path::parent)
                .or(game_dir.as_deref())?;
            if let FixStrategy::ArchiveMod {
                proxy_dll: Some(proxy),
                renamable_proxy,
                ..
            } = &top.strategy
            {
                let c = ultrawide::detect_proxy_conflict(id, exe_dir, proxy, *renamable_proxy);
                c.occupied_by.is_some().then_some(c)
            } else {
                None
            }
        });

        let steam_launch_options = if id.runner == Runner::Steam
            && installed
                .as_ref()
                .is_some_and(|r| r.enabled && !r.launch_args.is_empty())
        {
            self.compose_steam_launch_options(id, &[]).await
        } else {
            None
        };

        Ok(UltrawideStatus {
            display,
            pcgw_support,
            detected_exe,
            has_anticheat,
            candidates,
            installed,
            proxy_conflict,
            steam_launch_options,
            warnings,
        })
    }

    /// Install a matched Ultrawide fix candidate (or local archive) in 1 click.
    pub async fn install_ultrawide_fix(
        &self,
        id: &GameId,
        candidate: UltrawideFixCandidate,
        local_archive: Option<PathBuf>,
        config: UltrawideConfig,
    ) -> Result<UltrawideRecord> {
        if self.is_running(id) {
            bail!("Close the game first");
        }
        let game = self.game(id).context("unknown game")?;
        let game_dir = game.install_path().context("game is not installed")?;
        let exe = self.configured_exe(id, &game);
        let exe_dir = exe
            .as_deref()
            .and_then(Path::parent)
            .unwrap_or(&game_dir)
            .to_path_buf();
        let prefix = self.ultrawide_prefix(id, &game);

        let record = match &candidate.strategy {
            FixStrategy::ArchiveMod { .. } => {
                let res = ultrawide::apply_archive_fix(
                    id,
                    &candidate,
                    &game_dir,
                    &exe_dir,
                    local_archive.as_deref(),
                    config,
                )
                .await?;
                res.record
            }
            FixStrategy::ConfigIniPatch { .. } => {
                let id_c = id.clone();
                self.spawn_blocking(move || {
                    ultrawide::apply_ini_fix(
                        &id_c,
                        &candidate,
                        &game_dir,
                        exe.as_deref(),
                        prefix.as_deref(),
                        config,
                    )
                })
                .await??
            }
            FixStrategy::HexPatch(spec) => {
                let target = if spec.target_file.trim().is_empty() {
                    exe.context("could not locate target executable for hex patch")?
                } else {
                    game_dir.join(&spec.target_file)
                };
                let id_c = id.clone();
                let spec_c = spec.clone();
                let name = candidate.name.clone();
                let source = candidate.source;
                self.spawn_blocking(move || {
                    ultrawide::apply_assisted_hex_fix(
                        &id_c, name, source, &game_dir, &target, &spec_c, config,
                    )
                    .map(|(rec, _)| rec)
                })
                .await??
            }
            FixStrategy::LaunchArgs { .. } => {
                let id_c = id.clone();
                self.spawn_blocking(move || {
                    ultrawide::apply_launch_args_fix(&id_c, &candidate, &game_dir, config)
                })
                .await??
            }
        };

        if !record.overrides.is_empty() {
            self.sync_steam_user_reg(id, &record.overrides, &[]).await;
        }
        Ok(record)
    }

    /// Preview how many occurrences a manual HexPatch pattern matches in the
    /// game's detected executable (or user-picked file).
    pub async fn preview_assisted_hex_ultrawide(
        &self,
        id: &GameId,
        target_file: Option<PathBuf>,
        find_pattern: String,
        replace_pattern: String,
        width: u32,
        height: u32,
    ) -> Result<HexPreview> {
        let game = self.game(id).context("unknown game")?;
        let target = target_file
            .or_else(|| self.configured_exe(id, &game))
            .context("could not find the game executable")?;
        self.spawn_blocking(move || {
            let bytes =
                std::fs::read(&target).with_context(|| format!("reading {}", target.display()))?;
            ultrawide::preview_hex_patch(&bytes, &find_pattern, &replace_pattern, width, height)
        })
        .await?
    }

    /// Apply a manual assisted HexPatch, strictly refusing games with Anti-Cheat.
    pub async fn apply_assisted_hex_ultrawide(
        &self,
        id: &GameId,
        target_file: Option<PathBuf>,
        find_pattern: String,
        replace_pattern: String,
        expected_matches: Option<usize>,
        config: UltrawideConfig,
    ) -> Result<(UltrawideRecord, usize)> {
        if self.is_running(id) {
            bail!("Close the game first");
        }
        let game = self.game(id).context("unknown game")?;
        let steam_id = (id.runner == Runner::Steam).then(|| id.app_name.to_string());
        let has_ac = anticheat::lookup(&AntiCheatQuery {
            title: &game.title,
            epic_namespace: game.namespace.as_deref().filter(|n| !n.is_empty()),
            steam_app_id: steam_id.as_deref(),
        })
        .await
        .is_some_and(|ac| !ac.anticheats.is_empty());
        if has_ac {
            bail!("Hex patching is blocked for games with anti-cheat to protect your account");
        }
        let game_dir = game.install_path().context("game is not installed")?;
        let target = target_file
            .or_else(|| self.configured_exe(id, &game))
            .context("could not find the game executable")?;
        let spec = HexPatchSpec {
            target_file: target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            find_pattern,
            replace_pattern,
            expected_matches,
        };
        let id_c = id.clone();
        self.spawn_blocking(move || {
            ultrawide::apply_assisted_hex_fix(
                &id_c,
                "Assisted Hex Patch".into(),
                FixSourceKind::LocalManual,
                &game_dir,
                &target,
                &spec,
                config,
            )
        })
        .await?
    }

    /// Toggle an installed Ultrawide fix on or off in 1 click.
    pub async fn set_ultrawide_enabled(
        &self,
        id: &GameId,
        enabled: bool,
    ) -> Result<Option<UltrawideRecord>> {
        if self.is_running(id) {
            bail!("Close the game first");
        }
        let id_c = id.clone();
        let rec = self
            .spawn_blocking(move || ultrawide::set_enabled(&id_c, enabled))
            .await??;
        if let Some(r) = &rec
            && !r.overrides.is_empty()
        {
            if enabled {
                self.sync_steam_user_reg(id, &r.overrides, &[]).await;
            } else {
                self.sync_steam_user_reg(id, &[], &r.overrides).await;
            }
        }
        Ok(rec)
    }

    /// Update `.ini` parameters (resolution, FOV, HUD centering, follow display).
    pub async fn reconfigure_ultrawide(
        &self,
        id: &GameId,
        config: UltrawideConfig,
    ) -> Result<Option<UltrawideRecord>> {
        if self.is_running(id) {
            bail!("Close the game first");
        }
        let id_c = id.clone();
        self.spawn_blocking(move || ultrawide::reconfigure_ini(&id_c, config))
            .await?
    }

    /// Revert and remove an installed Ultrawide fix completely in 1 click.
    pub async fn remove_ultrawide_fix(&self, id: &GameId) -> Result<Option<UltrawideRecord>> {
        if self.is_running(id) {
            bail!("Close the game first");
        }
        let id_c = id.clone();
        let removed = self
            .spawn_blocking(move || ultrawide::remove_fix(&id_c))
            .await??;
        if let Some(r) = &removed
            && !r.overrides.is_empty()
        {
            self.sync_steam_user_reg(id, &[], &r.overrides).await;
        }
        Ok(removed)
    }

    /// Before launching a game, sync `.ini` resolution when `follow_display` is on.
    pub(crate) async fn sync_ultrawide_for_launch(&self, id: &GameId) {
        let Some(disp) = self.primary_ultrawide_display().await else {
            return;
        };
        let id_c = id.clone();
        let res = self
            .spawn_blocking(move || ultrawide::sync_for_display(&id_c, disp.width, disp.height))
            .await;
        if let Ok(Err(e)) = res {
            tracing::warn!("syncing ultrawide display resolution for {id}: {e:#}");
        }
    }

    /// Merge enabled Ultrawide proxy DLL overrides into Wine `WINEDLLOVERRIDES`.
    pub(crate) async fn ultrawide_launch_env(
        &self,
        id: &GameId,
        env: &mut BTreeMap<String, String>,
    ) {
        let Ok(Some(rec)) = ultrawide::read_record(id) else {
            return;
        };
        if !rec.enabled || rec.overrides.is_empty() {
            return;
        }
        let key = env
            .keys()
            .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
            .cloned()
            .unwrap_or_else(|| "WINEDLLOVERRIDES".into());
        let existing = env.get(&key).map(String::as_str);
        let add: Vec<(&str, &str)> = rec
            .overrides
            .iter()
            .map(|dll| (dll.as_str(), "n,b"))
            .collect();
        let value = irori_runtime::env::add_dll_overrides(existing, &add);
        env.insert(key, value);
    }

    fn ultrawide_prefix(&self, id: &GameId, game: &irori_core::GameInfo) -> Option<PathBuf> {
        let app = self.settings.app();
        let settings = self.settings.game(id);
        match id.runner {
            Runner::Steam => game
                .install_path()
                .and_then(|p| irori_runtime::protontricks::prefix_of(&p, &id.app_name)),
            _ => Some(irori_runtime::prefix_path(&app, &settings, game)),
        }
    }
}
