//! OptiScaler per game ([`irori_reshade::optiscaler`]) behind [`irori_services::Backend`]:
//! status checks (using the 15-minute TTL/ETag cache on demand with zero
//! background polling), installing or updating OptiScaler with optional
//! FakeNVAPI and OptiPatcher, toggling and removing through the shared
//! graphics mod journal, and assembling Wine/Proton launch environment
//! variables.

mod anr_updates;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::install::ProgressSink;
use irori_core::process::CancellationToken;
use irori_core::{GameId, Runner};
use irori_reshade::optiscaler::{
    self, GpuDriverMode, OptiscalerChannel, OptiscalerConfig, OptiscalerEndpoints,
    OptiscalerInstallRequest, OptiscalerReconfigureOptions, OptiscalerRelease,
};
use irori_reshade::{
    Detection, ExistingDllKind, GraphicsMod, Manifest, RemoveReport, ReshadeError, Step, journal,
};

use crate::Svc;
use crate::reshade::{anticheat_of, load};

/// What the OptiScaler panel shows for one game.
#[derive(Debug, Clone, Default)]
pub struct OptiscalerStatus {
    /// The installed OptiScaler manifest, when installed.
    pub manifest: Option<Manifest>,
    /// The release channel checked for [`Self::latest`].
    pub channel: OptiscalerChannel,
    /// Latest release in [`Self::channel`], when GitHub or cache could be read.
    pub latest: Option<OptiscalerRelease>,
    /// Latest Apex Neural Rendering FG release, when ANR FG is installed and
    /// GitHub or cache could be read.
    pub latest_anr_fg: Option<OptiscalerRelease>,
    /// Why the release check failed, if it did.
    pub catalog_error: Option<String>,
    /// Unix time at which a GitHub rate limit on the release check expires.
    pub catalog_limited_until: Option<u64>,
    /// Auto-detected 64-bit game executable and target folder, when found.
    pub detected: Option<Detection>,
    /// Anticheat systems AreWeAntiCheatYet lists for the game (ask before
    /// installing).
    pub anticheat: Vec<String>,
}

impl OptiscalerStatus {
    /// Whether the OptiScaler binary itself has a newer release in
    /// [`Self::channel`], or the selected channel differs from the installed
    /// channel.
    pub fn optiscaler_update_available(&self) -> bool {
        let (Some(manifest), Some(latest)) = (&self.manifest, &self.latest) else {
            return false;
        };
        if !manifest.complete {
            return false;
        }
        if manifest
            .optiscaler
            .as_ref()
            .is_some_and(|cfg| cfg.channel != self.channel)
        {
            return true;
        }
        optiscaler::is_newer_release(self.channel, &manifest.version, &latest.version)
    }

    /// Whether an installed ANR FG companion has a newer release available.
    pub fn anr_fg_update_available(&self) -> bool {
        let (Some(manifest), Some(latest_anr)) = (&self.manifest, &self.latest_anr_fg) else {
            return false;
        };
        if !manifest.complete {
            return false;
        }
        manifest.optiscaler.as_ref().is_some_and(|cfg| {
            cfg.enable_anr_fg
                && optiscaler::is_newer_anr_fg_release(
                    cfg.anr_fg_version.as_deref(),
                    &latest_anr.version,
                )
        })
    }

    /// Whether a newer release of OptiScaler or its enabled ANR FG companion is
    /// available, or the selected channel differs from the installed channel.
    pub fn update_available(&self) -> bool {
        self.optiscaler_update_available() || self.anr_fg_update_available()
    }

    /// Persisted OptiScaler options of the installed manifest, if present.
    pub fn installed_config(&self) -> Option<&OptiscalerConfig> {
        self.manifest.as_ref()?.optiscaler.as_ref()
    }

    /// Game executable OptiScaler is installed beside, or the auto-detected one.
    pub fn target_exe(&self) -> Option<&Path> {
        self.manifest
            .as_ref()
            .map(|m| m.exe.as_path())
            .or_else(|| self.detected.as_ref().map(|d| d.exe.as_path()))
    }

    /// Game directory OptiScaler is installed in, or the auto-detected one.
    pub fn target_dir(&self) -> Option<&Path> {
        self.manifest
            .as_ref()
            .map(|m| m.dir.as_path())
            .or_else(|| self.detected.as_ref().map(|d| d.dir.as_path()))
    }
}

/// Parameters for installing or updating OptiScaler for one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OptiscalerInstallParams {
    /// OptiScaler options (channel, GPU driver mode, proxy DLL, OptiPatcher).
    pub config: OptiscalerConfig,
    /// Explicit executable chosen by the user, overriding auto-detection.
    pub chosen_exe: Option<PathBuf>,
    /// Explicitly confirmed by the user to overwrite an unmanaged file already
    /// occupying the target proxy slot.
    pub overwrite_proxy: bool,
}

impl OptiscalerInstallParams {
    /// Build install parameters honoring the game's configured OptiScaler
    /// defaults (including `Stable` vs `Nightly` channel, proxy DLL, GPU mode,
    /// and upscaler preferences).
    pub fn from_defaults(defaults: &irori_core::OptiscalerDefaults, overwrite_proxy: bool) -> Self {
        Self {
            config: OptiscalerConfig::from_defaults(defaults),
            chosen_exe: None,
            overwrite_proxy,
        }
    }
}

/// If `err` failed because an unmanaged DLL already occupies the proxy slot,
/// return the conflicting file name (e.g. `"dxgi.dll"`).
pub fn optiscaler_dll_taken_name(err: &anyhow::Error) -> Option<String> {
    match ReshadeError::of(err) {
        Some(ReshadeError::DllTaken { name }) => Some(name.clone()),
        _ => None,
    }
}

impl Svc {
    fn global_optiscaler_shortcut(&self) -> Option<String> {
        optiscaler::default_shortcut_from(&self.settings.app().game.optiscaler)
    }

    /// Inspect an unmanaged file already occupying `proxy_name` in `id`'s
    /// target OptiScaler folder so the UI can explain whether it belongs to
    /// ReShade, an older OptiScaler installation, or another mod.
    pub async fn inspect_optiscaler_conflict(
        &self,
        id: &GameId,
        proxy_name: &str,
        chosen_exe: Option<PathBuf>,
    ) -> ExistingDllKind {
        let Ok(game) = self.graphics_mod_game(id, GraphicsMod::Optiscaler) else {
            return ExistingDllKind::Unknown;
        };
        let Some(root) = game.install_path() else {
            return ExistingDllKind::Unknown;
        };
        let configured = self.configured_exe(id, &game);
        let previous = load(GraphicsMod::Optiscaler, id).await.ok().flatten();
        let chosen = chosen_exe.or_else(|| previous.as_ref().map(|m| m.exe.clone()));
        let proxy = proxy_name.to_string();
        irori_core::task::spawn_blocking(move || {
            let dir = optiscaler::detect_target(&root, configured.as_deref(), chosen.as_deref())
                .map(|found| found.dir)
                .or_else(|_| {
                    previous
                        .map(|m| m.dir)
                        .ok_or_else(|| anyhow::anyhow!("no target dir"))
                })
                .unwrap_or(root);
            journal::inspect_existing_dll(&dir, &proxy)
        })
        .await
        .unwrap_or(ExistingDllKind::Unknown)
    }

    /// Synchronize `[Menu] ShortcutKey` in `OptiScaler.ini` for every installed
    /// game (including Steam games) that inherits the global shortcut key and is
    /// not currently running.
    pub async fn sync_global_optiscaler_shortcut(
        &self,
        global_shortcut: Option<String>,
    ) -> Result<usize> {
        let root = GraphicsMod::Optiscaler.journals_root();
        let running: std::collections::HashSet<String> =
            self.running_games().iter().map(GameId::key).collect();
        irori_core::task::spawn_blocking(move || -> Result<usize> {
            let Ok(runners) = std::fs::read_dir(&root) else {
                return Ok(0);
            };
            let mut updated = 0usize;
            for runner_entry in runners.flatten() {
                if !runner_entry.file_type().is_ok_and(|t| t.is_dir()) {
                    continue;
                }
                let runner_name = runner_entry.file_name();
                let runner_id = runner_name.to_string_lossy();
                let runner = Runner::from_id(&runner_id);
                let Ok(files) = std::fs::read_dir(runner_entry.path()) else {
                    continue;
                };
                for file_entry in files.flatten() {
                    let path = file_entry.path();
                    if path.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    if let (Some(runner), Some(stem)) =
                        (runner.as_ref(), path.file_stem().and_then(|s| s.to_str()))
                        && running.contains(&GameId::new(runner.clone(), stem).key())
                    {
                        continue;
                    }
                    match journal::load(&path) {
                        Ok(Some(mut manifest)) if manifest.kind == GraphicsMod::Optiscaler => {
                            match optiscaler::sync_global_shortcut_in_manifest(
                                &path,
                                &mut manifest,
                                global_shortcut.as_deref(),
                            ) {
                                Ok(true) => updated += 1,
                                Ok(false) => {}
                                Err(e) => tracing::warn!(
                                    "syncing global OptiScaler shortcut for {}: {e:#}",
                                    path.display()
                                ),
                            }
                        }
                        Ok(_) => {}
                        Err(e) => {
                            tracing::warn!("reading OptiScaler manifest {}: {e:#}", path.display())
                        }
                    }
                }
            }
            Ok(updated)
        })
        .await
        .context("Global OptiScaler shortcut sync stopped")?
    }

    /// Read the OptiScaler install state, detected target executable,
    /// anticheat list, and latest release for `channel`.
    ///
    /// Performs no background polling: release metadata is checked only when
    /// asked, backed by the 15-minute TTL and ETag cache in `irori-reshade`.
    pub async fn optiscaler_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
    ) -> Result<OptiscalerStatus> {
        let endpoints = (!self.is_isolated()).then(OptiscalerEndpoints::official);
        self.optiscaler_status_with(id, channel, endpoints.as_ref())
            .await
    }

    async fn optiscaler_status_with(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
        endpoints: Option<&OptiscalerEndpoints>,
    ) -> Result<OptiscalerStatus> {
        let game = self.graphics_mod_game(id, GraphicsMod::Optiscaler)?;
        let manifest = load(GraphicsMod::Optiscaler, id).await?;
        let cache = GraphicsMod::Optiscaler.cache_dir();

        let release_fut = async {
            let Some(endpoints) = endpoints else {
                return (None, None, None);
            };
            match optiscaler::fetch_channel_release(channel, endpoints, &cache, false).await {
                Ok(rel) => (Some(rel), None, None),
                Err(e) => {
                    tracing::info!("OptiScaler {} version check: {e:#}", channel.id());
                    if let Some(limit) = irori_core::github_releases::rate_limited(&e) {
                        (None, None, Some(limit.reset))
                    } else {
                        (None, Some(format!("{e:#}")), None)
                    }
                }
            }
        };

        let anr_fg_installed = manifest
            .as_ref()
            .and_then(|m| m.optiscaler.as_ref())
            .is_some_and(|cfg| cfg.enable_anr_fg);
        let anr_fg_fut = async {
            if !anr_fg_installed {
                return None;
            }
            let endpoints = endpoints?;
            match optiscaler::fetch_anr_fg_release(endpoints, &cache, false).await {
                Ok(rel) => Some(rel),
                Err(e) => {
                    tracing::info!("ANR FG version check: {e:#}");
                    None
                }
            }
        };

        let already_complete = manifest.as_ref().is_some_and(|m| m.complete);
        let detect_fut = async {
            if already_complete {
                return None;
            }
            let root = game.install_path()?;
            let configured = self.configured_exe(id, &game);
            irori_core::task::spawn_blocking(move || {
                optiscaler::detect_target(&root, configured.as_deref(), None).ok()
            })
            .await
            .unwrap_or(None)
        };

        let ((latest, catalog_error, catalog_limited_until), latest_anr_fg, detected, anticheat) =
            tokio::join!(release_fut, anr_fg_fut, detect_fut, anticheat_of(&game));

        Ok(OptiscalerStatus {
            manifest,
            channel,
            latest,
            latest_anr_fg,
            catalog_error,
            catalog_limited_until,
            detected,
            anticheat,
        })
    }

    /// Read only the local OptiScaler manifest without querying GitHub or
    /// rescanning the game directory.
    pub async fn optiscaler_manifest(&self, id: &GameId) -> Option<Manifest> {
        load(GraphicsMod::Optiscaler, id).await.ok().flatten()
    }

    /// Fast local-only check returning whether OptiScaler is completely
    /// installed for `id` (reads the local manifest only; zero directory scans
    /// or network requests).
    pub async fn is_optiscaler_installed(&self, id: &GameId) -> bool {
        self.optiscaler_manifest(id)
            .await
            .is_some_and(|m| m.complete)
    }

    /// Read only the local OptiScaler manifest without querying GitHub or
    /// rescanning the game folder, reusing previously loaded release/anticheat
    /// metadata when the channel has not changed.
    pub async fn optiscaler_local_status(
        &self,
        id: &GameId,
        channel: OptiscalerChannel,
        previous: Option<OptiscalerStatus>,
    ) -> Result<OptiscalerStatus> {
        let game = self.graphics_mod_game(id, GraphicsMod::Optiscaler)?;
        let manifest = load(GraphicsMod::Optiscaler, id).await?;
        let already_complete = manifest.as_ref().is_some_and(|m| m.complete);

        let same_channel = previous.as_ref().is_some_and(|p| p.channel == channel);
        let latest = same_channel
            .then(|| previous.as_ref().and_then(|p| p.latest.clone()))
            .flatten();
        let latest_anr_fg = previous.as_ref().and_then(|p| p.latest_anr_fg.clone());
        let catalog_error = same_channel
            .then(|| previous.as_ref().and_then(|p| p.catalog_error.clone()))
            .flatten();
        let catalog_limited_until = previous
            .as_ref()
            .filter(|p| p.channel == channel)
            .and_then(|p| p.catalog_limited_until);
        let anticheat = match &previous {
            Some(prev) => prev.anticheat.clone(),
            None => anticheat_of(&game).await,
        };
        let detected = if already_complete {
            None
        } else if let Some(prev_det) = previous.and_then(|p| p.detected) {
            Some(prev_det)
        } else if let Some(root) = game.install_path() {
            let configured = self.configured_exe(id, &game);
            irori_core::task::spawn_blocking(move || {
                optiscaler::detect_target(&root, configured.as_deref(), None).ok()
            })
            .await
            .unwrap_or(None)
        } else {
            None
        };

        Ok(OptiscalerStatus {
            manifest,
            channel,
            latest,
            latest_anr_fg,
            catalog_error,
            catalog_limited_until,
            detected,
            anticheat,
        })
    }

    /// Patch an already-installed game's OptiScaler config and INI files
    /// in-place from `defaults` (proxy DLL, OptiPatcher, upscaler backends,
    /// spoofing, OptiFG input/output, Reflex, LatencyFlex, LowLatencyOutput,
    /// FSR 4 GPU mode, RDNA 3 MLFG) without changing channel. Returns
    /// `Ok(true)` when a live install was updated, `Ok(false)` when OptiScaler
    /// is not installed for `id`.
    pub async fn sync_installed_optiscaler_defaults(
        &self,
        id: &GameId,
        defaults: &irori_core::OptiscalerDefaults,
        fsr4_upgrade: bool,
    ) -> Result<bool> {
        let Some(prev) = load(GraphicsMod::Optiscaler, id).await? else {
            return Ok(false);
        };
        if !prev.complete {
            return Ok(false);
        }
        let mut cfg = prev
            .optiscaler
            .clone()
            .unwrap_or_else(|| OptiscalerConfig::from_defaults(defaults));
        let from_def = OptiscalerConfig::from_defaults(defaults);
        cfg.proxy_dll = from_def.proxy_dll;
        cfg.enable_optipatcher = from_def.enable_optipatcher;
        cfg.dx12_upscaler = from_def.dx12_upscaler;
        cfg.dx11_upscaler = from_def.dx11_upscaler;
        cfg.spoof_dxgi = from_def.spoof_dxgi;
        cfg.streamline_spoofing = from_def.streamline_spoofing;
        // Preserve ANR FG's `FGInput=nvngxfg` / `FGOutput=auto` pipeline when
        // ANR FG is enabled on this game so Big Picture default syncs do not
        // clobber it.
        if !cfg.enable_anr_fg {
            cfg.fg_input = from_def.fg_input;
            cfg.fg_output = from_def.fg_output;
        }
        cfg.force_reflex = from_def.force_reflex;
        cfg.force_latency_flex = from_def.force_latency_flex;
        cfg.latency_flex_mode = from_def.latency_flex_mode;
        cfg.low_latency_output = from_def.low_latency_output;
        cfg.force_fsr4_i8 = from_def.force_fsr4_i8;
        cfg.fsr4_gpu_mode = from_def.fsr4_gpu_mode;
        cfg.force_mlfg_rdna3 = from_def.force_mlfg_rdna3;
        cfg.fsr4_upgrade = fsr4_upgrade;
        let params = OptiscalerInstallParams {
            config: cfg,
            chosen_exe: Some(prev.exe.clone()),
            overwrite_proxy: false,
        };
        self.configure_optiscaler(
            id,
            params,
            Arc::new(|_| {}),
            Arc::new(|_| {}),
            CancellationToken::new(),
        )
        .await?;
        Ok(true)
    }

    /// Reconfigure options of an existing installation in-place (`Apply`)
    /// without downloading or updating the OptiScaler binary version.
    /// Falls back to [`Self::install_optiscaler`] when changing channels or
    /// moving to a different executable folder.
    pub async fn configure_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        self.configure_optiscaler_with(
            id,
            params,
            OptiscalerEndpoints::official(),
            step,
            progress,
            cancel,
        )
        .await
    }

    async fn configure_optiscaler_with(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        endpoints: OptiscalerEndpoints,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        let _game = self.graphics_mod_game(id, GraphicsMod::Optiscaler)?;
        let busy = self.graphics_mod_ready(id, GraphicsMod::Optiscaler)?;
        let journal = GraphicsMod::Optiscaler.journal_path(id);
        let cache = GraphicsMod::Optiscaler.cache_dir();
        let previous = load(GraphicsMod::Optiscaler, id).await?;

        let same_channel_and_dir = previous.as_ref().is_some_and(|prev| {
            prev.complete
                && prev
                    .optiscaler
                    .as_ref()
                    .is_some_and(|c| c.channel == params.config.channel)
                && params
                    .chosen_exe
                    .as_deref()
                    .and_then(Path::parent)
                    .is_none_or(|dir| dir == prev.dir)
        });

        if same_channel_and_dir {
            #[expect(clippy::expect_used, reason = "checked is_some_and")]
            let prev = previous.expect("checked is_some_and");
            let prev_overrides = prev.overrides.clone();
            let options = OptiscalerReconfigureOptions {
                overwrite_proxy: params.overwrite_proxy,
                default_shortcut_key: self.global_optiscaler_shortcut(),
            };
            let manifest = optiscaler::reconfigure_with(
                journal,
                prev,
                params.config,
                options,
                cache,
                endpoints,
                step,
                progress,
                cancel,
            )
            .await?;
            if manifest.enabled {
                self.sync_steam_user_reg(id, &manifest.overrides, &prev_overrides)
                    .await;
            }
            return Ok(manifest);
        }

        drop(busy);
        self.install_optiscaler_with(id, params, endpoints, step, progress, cancel)
            .await
    }

    /// Install OptiScaler, or replace/update an existing install (keeping any
    /// files the user modified).
    pub async fn install_optiscaler(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        self.install_optiscaler_with(
            id,
            params,
            OptiscalerEndpoints::official(),
            step,
            progress,
            cancel,
        )
        .await
    }

    async fn install_optiscaler_with(
        &self,
        id: &GameId,
        params: OptiscalerInstallParams,
        endpoints: OptiscalerEndpoints,
        step: Arc<dyn Fn(Step) + Send + Sync>,
        progress: ProgressSink,
        cancel: CancellationToken,
    ) -> Result<Manifest> {
        let game = self.graphics_mod_game(id, GraphicsMod::Optiscaler)?;
        let _busy = self.graphics_mod_ready(id, GraphicsMod::Optiscaler)?;
        let root = game.install_path().context("The game has no folder")?;
        let configured = self.configured_exe(id, &game);
        let journal = GraphicsMod::Optiscaler.journal_path(id);
        let cache = GraphicsMod::Optiscaler.cache_dir();
        let previous = load(GraphicsMod::Optiscaler, id).await?;

        // An update or reinstall keeps the previously chosen executable unless
        // the caller explicitly picked a new one.
        let chosen = params
            .chosen_exe
            .or_else(|| previous.as_ref().map(|m| m.exe.clone()));

        // Validate target detection and check for proxy collisions against
        // non-owned files before removing a working previous installation.
        step(Step::Checking);
        let found = {
            let root = root.clone();
            let configured = configured.clone();
            let chosen = chosen.clone();
            irori_core::task::spawn_blocking(move || {
                optiscaler::detect_target(&root, configured.as_deref(), chosen.as_deref())
            })
            .await??
        };
        let proxy_name = params.config.proxy_dll.file_name();
        let replaces_own_proxy = previous
            .as_ref()
            .is_some_and(|prev| prev.dir == found.dir && prev.dll.eq_ignore_ascii_case(proxy_name));
        if !replaces_own_proxy && !params.overwrite_proxy {
            let proxy_path = found.dir.join(proxy_name);
            let proxy_disabled = found
                .dir
                .join(format!("{proxy_name}{}", journal::DISABLED_SUFFIX));
            if tokio::fs::symlink_metadata(&proxy_path).await.is_ok()
                || tokio::fs::symlink_metadata(&proxy_disabled).await.is_ok()
            {
                bail!(ReshadeError::DllTaken {
                    name: proxy_name.to_string(),
                });
            }
        }

        let prev_overrides = previous
            .as_ref()
            .map(|p| p.overrides.clone())
            .unwrap_or_default();
        let mut keep_previous_for_update = None;
        if let Some(prev) = previous {
            if prev.complete && prev.dir == found.dir {
                keep_previous_for_update = Some(prev);
            } else {
                self.remove_files(&journal, prev).await?;
            }
        }

        let request = OptiscalerInstallRequest {
            game_root: root,
            configured_exe: configured,
            chosen_exe: chosen,
            config: params.config,
            journal,
            cache,
            endpoints,
            previous: keep_previous_for_update,
            overwrite_proxy: params.overwrite_proxy,
            default_shortcut_key: self.global_optiscaler_shortcut(),
        };
        let result = optiscaler::install(request, step, progress, cancel).await?;
        let manifest = result.manifest;
        self.sync_steam_user_reg(id, &manifest.overrides, &prev_overrides)
            .await;
        tracing::info!(
            "installed OptiScaler {} for {id} as {} in {}",
            manifest.version,
            manifest.dll,
            manifest.dir.display()
        );
        Ok(manifest)
    }

    /// Turn OptiScaler on or off by renaming its switch file.
    pub async fn set_optiscaler_enabled(&self, id: &GameId, enabled: bool) -> Result<()> {
        self.set_graphics_mod_enabled(id, GraphicsMod::Optiscaler, enabled)
            .await
    }

    /// Remove OptiScaler: the files Irori wrote and nobody changed since.
    pub async fn remove_optiscaler(&self, id: &GameId) -> Result<RemoveReport> {
        self.remove_graphics_mod(id, GraphicsMod::Optiscaler).await
    }

    /// Add the overrides and NVAPI environment variables an installed, enabled
    /// OptiScaler needs to a Wine/Proton launch. A missing or broken record
    /// adds nothing.
    pub(crate) async fn optiscaler_launch_env(
        &self,
        id: &GameId,
        env: &mut BTreeMap<String, String>,
    ) {
        let mut manifest = match load(GraphicsMod::Optiscaler, id).await {
            Ok(Some(m)) => m,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!("OptiScaler record of {id}: {e:#}");
                return;
            }
        };
        let present = tokio::fs::try_exists(manifest.dll_path())
            .await
            .unwrap_or(false);
        if manifest.enabled
            && manifest.complete
            && present
            && manifest
                .optiscaler
                .as_ref()
                .and_then(|c| c.shortcut_key.as_deref())
                .is_none()
        {
            let global_shortcut = self.global_optiscaler_shortcut();
            let journal_path = GraphicsMod::Optiscaler.journal_path(id);
            let mut m_clone = manifest.clone();
            if let Ok(Ok(true)) = irori_core::task::spawn_blocking(move || {
                optiscaler::sync_global_shortcut_in_manifest(
                    &journal_path,
                    &mut m_clone,
                    global_shortcut.as_deref(),
                )
            })
            .await
            {
                manifest = load(GraphicsMod::Optiscaler, id)
                    .await
                    .ok()
                    .flatten()
                    .unwrap_or(manifest);
            }
        }
        apply_launch_env(&manifest, present, cfg!(target_os = "linux"), env);
    }
}

/// Returns true for `.asi` plugins (such as `OptiScaler.asi`) which are loaded
/// by an ASI loader rather than Wine's DLL override loader.
fn is_asi_override(name: &str) -> bool {
    name.eq_ignore_ascii_case("OptiScaler.asi")
        || name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("asi"))
}

fn is_nvidia_mode(manifest: &Manifest) -> bool {
    manifest
        .optiscaler
        .as_ref()
        .is_some_and(|cfg| cfg.gpu_driver == GpuDriverMode::Nvidia)
}

/// Apply OptiScaler launch environment variables once the manifest and switch
/// file presence are known:
/// - Merges `<dll>=n,b` overrides via [`irori_runtime::env::add_dll_overrides`],
///   skipping any `.asi` entry (such as `OptiScaler.asi`).
/// - On Linux/Proton in [`GpuDriverMode::Nvidia`], sets `PROTON_ENABLE_NVAPI=1`
///   unless `PROTON_ENABLE_NVAPI` is already set in `env`.
fn apply_launch_env(
    manifest: &Manifest,
    present: bool,
    is_linux: bool,
    env: &mut BTreeMap<String, String>,
) {
    if !manifest.enabled || !manifest.complete || !present {
        return;
    }

    let add: Vec<(&str, &str)> = manifest
        .overrides
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !is_asi_override(s))
        .map(|dll| (dll, "n,b"))
        .collect();

    if !add.is_empty() {
        let key = env
            .keys()
            .find(|k| k.eq_ignore_ascii_case("WINEDLLOVERRIDES"))
            .cloned()
            .unwrap_or_else(|| "WINEDLLOVERRIDES".to_string());
        let value = irori_runtime::env::add_dll_overrides(env.get(&key).map(String::as_str), &add);
        env.insert(key, value);
    }

    if is_linux && is_nvidia_mode(manifest) && !env.contains_key("PROTON_ENABLE_NVAPI") {
        env.insert("PROTON_ENABLE_NVAPI".into(), "1".into());
    }

    if is_linux && let Some(cfg) = manifest.optiscaler.as_ref() {
        if cfg.fsr4_upgrade && !env.contains_key("PROTON_FSR4_UPGRADE") {
            env.insert("PROTON_FSR4_UPGRADE".into(), "1".into());
        }
        if cfg.effective_fsr4_mode().uses_int8() && !env.contains_key("PROTON_FSR4_RDNA3_UPGRADE") {
            env.insert("PROTON_FSR4_RDNA3_UPGRADE".into(), "1".into());
        }
        if cfg.force_mlfg_rdna3 && !env.contains_key("PROTON_MLFG_UPGRADE") {
            env.insert("PROTON_MLFG_UPGRADE".into(), "1".into());
        }
    }
}

#[cfg(test)]
mod tests;
