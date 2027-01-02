//! [`Store`] trait implementation and [`GameInfo`] projection for
//! [`EmulationStore`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, ExtraInfo, GameInfo, HostPlatform, InstallInfo, InstallInfoQuery, InstallPlatform,
    InstallRequest, InstalledInfo, LaunchPlan, LoginFlow, Notice, NoticeLevel, Outcome, RemoveArgs,
    Runner, Store, UpdateRequest, UserInfo,
};
use irori_core_io::json_store;
use irori_engines::launch::LaunchInput;
use irori_engines::{
    BiosMissing, EngineKind, EngineMissing, EngineUnavailable, Host, Origin, bios, systems,
};
use irori_settings_schema::{LaunchRequest, OpContext};

use crate::cover::{CoverSlot, cached_cover_slot, thumbnail_url};
use crate::flatpak_hud::apply_hud_to_flatpak_launch;
use crate::{EmulationStore, LibraryFile, RomEntry, exo, retro, romm};

/// Availability checks give up on hung network mounts after this.
const AVAILABILITY_TIMEOUT: Duration = Duration::from_secs(3);
/// The `/dev/udmabuf` warning is shown once per run.
static UDMABUF_WARNED: AtomicBool = AtomicBool::new(false);

const NOT_INSTALLABLE: &str =
    "Games in your ROM folders are not installed by Irori; add the folder that holds them";

/// What the library shows for an entry; `lb` is LaunchBox's matched Layer 1
/// art, and `probed` is disk-cached Libretro media (when previously probed).
pub(crate) fn game_info(
    e: &RomEntry,
    lb: crate::launchbox::LaunchBoxArt,
    probed: Option<&irori_extras::libretro_thumbs::probe::ProbedMedia>,
) -> GameInfo {
    let native = HostPlatform::current().native();
    let exo = e.exo.as_ref();
    let romm = e.romm.as_ref();
    // ScummVM games are their folder; eXo games live in `exo.game_dir`;
    // RomM multi-file games live in `romm.owned_dir`; everything else is a file.
    let install_dir = if let Some(exo) = exo {
        exo.game_dir.clone()
    } else if let Some(r) = romm {
        if !r.installed {
            PathBuf::new()
        } else if let Some(dir) = &r.owned_dir {
            dir.clone()
        } else {
            e.path.parent().map(Path::to_path_buf).unwrap_or_default()
        }
    } else if e.system == "scummvm" {
        e.path.clone()
    } else {
        e.discs
            .first()
            .unwrap_or(&e.path)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default()
    };
    let system = systems::get(&e.system);
    let local_cover = exo
        .and_then(|x| x.local_cover.as_deref())
        .map(exo::media::path_to_file_url)
        .or_else(|| romm.and_then(romm::local_cover_url));
    let is_installed = match romm {
        Some(r) => r.installed,
        None => exo.is_none_or(|x| x.installed),
    };
    let installable = romm.is_some() || exo.is_some_and(|x| x.archive_path.is_some());
    let probed_box = probed.and_then(|p| p.boxart_url.clone());
    let from_probed = local_cover.is_none() && lb.cover.is_none() && probed_box.is_some();
    let box_art = local_cover.or(lb.cover).or(probed_box).or_else(|| {
        system
            .filter(|s| !s.libretro.is_empty())
            .and_then(|s| thumbnail_url(&s.libretro, e.stem.trim()))
    });
    let probed_slot = from_probed
        .then(|| {
            probed
                .and_then(|p| p.boxart_size)
                .map(|(w, h)| crate::cover::cover_slot_for_dimensions(w, h))
        })
        .flatten();
    let slot = box_art
        .as_deref()
        .and_then(cached_cover_slot)
        .or(probed_slot)
        .unwrap_or(CoverSlot::Cover);
    let (art_cover, art_square, art_wide) = match slot {
        CoverSlot::Cover => (box_art, None, None),
        CoverSlot::Square => (None, box_art, None),
        CoverSlot::Wide => (None, None, box_art),
    };
    let art_logo = exo
        .and_then(|x| x.local_logo.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.logo)
        .or_else(|| probed.and_then(|p| p.logo_url.clone()));
    let art_background = exo
        .and_then(|x| x.local_background.as_deref())
        .map(exo::media::path_to_file_url)
        .or(lb.fanart);
    GameInfo {
        runner: Some(Runner::Emulation),
        app_name: e.app_name.clone(),
        title: e.title.clone(),
        developer: exo
            .and_then(|x| x.developer.clone())
            .or_else(|| romm.and_then(|r| r.developer.clone())),
        publisher: exo.and_then(|x| x.publisher.clone()),
        description: exo
            .and_then(|x| x.notes.clone())
            .or_else(|| romm.and_then(|r| r.summary.clone())),
        genres: exo
            .map(|x| x.genres.clone())
            .or_else(|| romm.map(|r| r.genres.clone()))
            .unwrap_or_default(),
        release_date: exo
            .and_then(|x| x.release_date.clone())
            .or_else(|| romm.and_then(|r| r.release_date.clone())),
        art_cover,
        art_square,
        art_wide,
        art_logo,
        art_media: lb.media,
        art_background,
        is_installed,
        install: is_installed.then(|| InstalledInfo {
            install_path: install_dir.display().to_string(),
            executable: e.path.display().to_string(),
            install_size: String::new(),
            install_size_bytes: e.size,
            platform: native,
            scummvm_target: e.scummvm.as_ref().map(|m| m.target.clone()),
            ..Default::default()
        }),
        installable,
        can_run_offline: true,
        is_linux_native: native == InstallPlatform::Linux,
        is_mac_native: native == InstallPlatform::Mac,
        platforms: vec![native],
        system: Some(e.system.clone()),
        exo_collection: exo.map(|x| x.collection.id().to_string()),
        tags: e.tags.clone(),
        ..Default::default()
    }
    .finalize()
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for EmulationStore {
    fn runner(&self) -> Runner {
        Runner::Emulation
    }

    async fn init(&self) -> Result<()> {
        *self.runtime.lock() = tokio::runtime::Handle::try_current().ok();
        let path = self.library_file.clone();
        let file: LibraryFile =
            irori_core::task::spawn_blocking(move || json_store::read_or_default(&path))
                .await
                .context("loading the ROM library stopped")?;
        self.romm.load_from_disk().await;
        self.publish_file(file, true);
        self.notify_pc_listener();
        self.retro.load().await;
        self.watch();
        // Reading LaunchBox's index is disk only, but needn't hold up the
        // first render: the covers follow when it is read.
        if let Some(runtime) = self.runtime.lock().clone() {
            let me = self.me.clone();
            runtime.spawn(async move {
                if let Some(store) = me.upgrade() {
                    store.update_covers().await;
                }
            });
        }
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        Some(UserInfo {
            account_id: "local".into(),
            display_name: "Local".into(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        LoginFlow::None
    }

    /// Sign in to RetroAchievements ([`retro::login_input`]).
    async fn login(&self, input: &str) -> Result<UserInfo> {
        let user = self.retro.login(input).await?;
        self.bus.emit(Event::AccountChanged(Runner::Emulation));
        Ok(user)
    }

    /// Sign out of RetroAchievements.
    async fn logout(&self) -> Result<()> {
        self.retro.logout().await?;
        self.bus.emit(Event::AccountChanged(Runner::Emulation));
        Ok(())
    }

    async fn set_active(&self, _active: bool) -> Result<()> {
        self.republish();
        Ok(())
    }

    /// The RetroAchievements account, when signed in.
    fn accounts(&self) -> Vec<irori_core::StoreAccount> {
        self.retro
            .user()
            .map(|u| irori_core::StoreAccount {
                slot: retro::SLOT.into(),
                account_id: u.account_id,
                display_name: u.display_name,
                signed_in: true,
                ..Default::default()
            })
            .into_iter()
            .collect()
    }

    async fn achievements(
        &self,
        app_name: &str,
        _language: &str,
    ) -> Result<Vec<irori_core::Achievement>> {
        retro::batch::achievements_for_app(self, app_name).await
    }

    async fn achievement_summaries(
        &self,
        app_names: &[String],
    ) -> Result<HashMap<String, irori_core::AchievementSummary>> {
        retro::batch::summaries_for_apps(self, app_names).await
    }

    async fn search_achievement_games(
        &self,
        system: &str,
        query: &str,
    ) -> Vec<irori_core::AchievementGameCandidate> {
        self.retro.search_games(system, query).await
    }

    async fn achievement_signal(&self, app_name: &str) -> irori_core::AchievementSignal {
        match self.entry(app_name) {
            Some(entry) => retro::achievement_signal_for(&entry).await,
            None => irori_core::AchievementSignal::None,
        }
    }

    async fn forget_achievements(&self, app_name: &str) {
        self.retro.forget(app_name).await
    }

    /// Rescan the ROM folders.
    async fn refresh(&self, _full: bool) -> Result<()> {
        self.rescan().await
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.state
            .read()
            .games
            .iter()
            .find(|g| g.app_name == app_name)
            .cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if let Some(exo) = entry.exo {
            return Ok(ExtraInfo {
                description: exo.notes,
                release_date: exo.release_date,
                genres: exo.genres,
                developers: exo.developer.into_iter().collect(),
                screenshots: exo
                    .local_screenshots
                    .iter()
                    .map(|p| exo::media::path_to_file_url(p))
                    .collect(),
                details_from: Some(exo.collection.id().to_string()),
                manual_path: exo
                    .manual_path
                    .filter(|p| p.is_file())
                    .map(|p| p.to_string_lossy().into_owned()),
                ..Default::default()
            });
        }
        if let Some(romm) = entry.romm {
            return Ok(romm::extra_info(&romm));
        }
        Ok(self.rom_extra_info(&entry).await)
    }

    async fn forget_extra_cache(&self, app_name: &str) {
        self.forget_rom_media(app_name).await;
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        _query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if entry.romm.is_some() {
            return romm::install::install_info(self, &entry, platform);
        }
        let Some(exo) = entry.exo else {
            bail!(NOT_INSTALLABLE);
        };
        let Some(zip_path) = exo.archive_path else {
            bail!(NOT_INSTALLABLE);
        };
        let disk_size = irori_core::task::spawn_blocking(move || {
            exo::extract::archive_uncompressed_size(&zip_path)
        })
        .await
        .context("inspecting eXo archive stopped")??;
        Ok(InstallInfo {
            app_name: entry.app_name,
            title: entry.title,
            platform,
            download_size: 0,
            disk_size,
            is_native: true,
            ..Default::default()
        })
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let Some(entry) = self.entry(app_name) else {
            return Ok(Outcome::Error("This game is not in the library".into()));
        };
        if entry.romm.is_some() {
            return romm::install::install(self, &entry, request, ctx).await;
        }
        let Some(exo) = entry.exo else {
            return Ok(Outcome::Error(NOT_INSTALLABLE.into()));
        };
        if exo.archive_path.is_none() {
            return Ok(Outcome::Error(NOT_INSTALLABLE.into()));
        }
        let exo_for_extract = exo.clone();
        let outcome = irori_core::task::spawn_blocking(move || {
            exo::extract::extract_local_archive(&exo_for_extract, &ctx)
        })
        .await
        .context("extracting eXo archive stopped")??;
        if outcome != Outcome::Done {
            return Ok(outcome);
        }
        self.mutate_state(|s| {
            for list in [&mut s.entries, &mut s.added] {
                for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                    exo::launch::sync_installed_state(e, true);
                }
            }
        });
        self.save().await?;
        Ok(Outcome::Done)
    }

    async fn update(
        &self,
        _app_name: &str,
        _request: &UpdateRequest,
        _ctx: OpContext,
    ) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    async fn repair(&self, _app_name: &str, _ctx: OpContext) -> Result<Outcome> {
        Ok(Outcome::Error(NOT_INSTALLABLE.into()))
    }

    /// Remove a game from the library (without touching user ROM files), or for
    /// an extracted eXo game backed by a local `.zip` archive, remove only its
    /// extracted folder when `args.delete_files` is set while preserving the
    /// archive so it can be re-extracted later.
    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if entry.romm.is_some() {
            return romm::install::uninstall(self, &entry, args).await;
        }
        if args.delete_files
            && let Some(exo) = entry.exo.as_ref()
            && exo.installed
            && exo.archive_path.is_some()
        {
            let exo_clone = exo.clone();
            let app = (self.settings)();
            irori_core::task::spawn_blocking(move || {
                exo::extract::remove_extracted_game(&exo_clone, &app)
            })
            .await
            .context("removing extracted eXo game stopped")??;
            self.mutate_state(|s| {
                for list in [&mut s.entries, &mut s.added] {
                    for e in list.iter_mut().filter(|e| e.app_name == app_name) {
                        exo::launch::sync_installed_state(e, false);
                    }
                }
            });
            return self.save().await;
        }
        self.mutate_state(|s| {
            // A game added by hand is simply forgotten; a scanned one is
            // remembered as removed so the next scan doesn't bring it back.
            if s.added.iter().any(|e| e.app_name == app_name) {
                s.added.retain(|e| e.app_name != app_name);
            } else {
                s.removed.insert(entry.path);
            }
        });
        self.save().await
    }

    async fn import(
        &self,
        _app_name: &str,
        _path: &Path,
        _platform: InstallPlatform,
    ) -> Result<()> {
        bail!(NOT_INSTALLABLE)
    }

    async fn set_install_path(&self, _app_name: &str, _path: &Path) -> Result<()> {
        bail!(NOT_INSTALLABLE)
    }

    async fn is_available(&self, app_name: &str) -> bool {
        let Some(entry) = self.entry(app_name) else {
            return false;
        };
        if entry.romm.as_ref().is_some_and(|r| !r.installed) {
            return false;
        }
        let target = match &entry.exo {
            Some(exo) if !exo.installed => return false,
            Some(exo) if exo.collection == exo::ExoCollectionKind::ExoIf => &entry.path,
            Some(exo) => &exo.game_dir,
            None => &entry.path,
        };
        matches!(
            tokio::time::timeout(AVAILABILITY_TIMEOUT, tokio::fs::try_exists(target)).await,
            Ok(Ok(true))
        )
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let entry = self
            .entry(app_name)
            .context("This game is not in the library")?;
        if entry.romm.as_ref().is_some_and(|r| !r.installed) {
            bail!("This RomM game has not been downloaded yet. Choose Install to download it.");
        }
        let settings = request.settings.clone();
        if let Some(exo) = entry.exo.as_ref() {
            if !exo.installed {
                bail!(
                    "This eXo game archive has not been extracted yet. Choose Install to unpack the local archive."
                );
            }
            if settings.exo_use_native_script {
                let exo_clone = exo.clone();
                let command = irori_core::task::spawn_blocking(move || {
                    exo::conf::native_script_command(&exo_clone)
                })
                .await
                .context("preparing eXo launch script stopped")??;
                let env = &request.environment;
                let command = command
                    .envs(env.env.clone())
                    .env_removes(env.env_remove.clone())
                    .args(request.extra_args.clone());
                return Ok(LaunchPlan {
                    command: command.wrapped(&env.wrappers),
                    track_wineserver: false,
                    watch: None,
                });
            }
        }
        let system = systems::get(&entry.system)
            .with_context(|| format!("Irori does not know the system {}", entry.system))?;

        let me = self.me.upgrade().context("the store is shutting down")?;
        let (sys, chosen) = (
            entry.system.clone(),
            if !settings.engine.trim().is_empty() {
                settings.engine.clone()
            } else {
                entry
                    .exo
                    .as_ref()
                    .and_then(|x| x.preferred_engine.clone())
                    .unwrap_or_default()
            },
        );
        let choice = irori_core::task::spawn_blocking(move || me.choice_for(&sys, &chosen))
            .await
            .context("choosing the emulator stopped")?
            .with_context(|| format!("No emulator plays {} games", system.name))?;
        let manifest = irori_engines::engine(&choice.engine)
            .with_context(|| format!("Irori does not know the emulator {}", choice.engine))?;

        let (m, game_path, sys_id, values_set) = (
            manifest.clone(),
            entry.path.clone(),
            entry.system.clone(),
            settings
                .engine_options
                .get(&manifest.id)
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
                .unwrap_or_default(),
        );
        let (pin, own_settings, core) = (
            settings.engine_version.clone(),
            settings.engine_own_settings,
            choice.core.clone(),
        );
        let game = crate::scummvm::game_file(game_path, sys_id, &entry);
        let app = (self.settings)();
        let (bios_roots, preferred_root) = crate::configured_bios_roots(&app, &entry.system);

        let m2 = m.clone();
        let pre_bios_roots = bios_roots.clone();
        let pre_pref_root = preferred_root.clone();
        let pre_sys_id = entry.system.clone();
        let installation = irori_core::task::spawn_blocking(move || -> Result<_> {
            let state = irori_engines::state::load();
            let installs = irori_engines::discovery::find(&m2, &state);
            let found = irori_engines::launch::resolve(
                &m2,
                &installs,
                Some(pin.as_str()),
                state.preferred.get(&m2.id).map(String::as_str),
            );
            match found {
                Ok(installation) => Ok(installation.clone()),
                // Offering to install an engine Irori can't download here
                // would only fail: say why instead (preserving 1-click Flathub
                // installs on Linux when flatpak is available).
                Err(missing) if missing.pinned.is_none() => {
                    let host = Host::current();
                    let can_install = m2
                        .installable_via_flatpak(host, irori_engines::flatpak::is_available())
                        || EngineUnavailable::no_build(&m2, host).is_none();
                    if !can_install {
                        return Err(match EngineUnavailable::no_build(&m2, host) {
                            Some(unavailable) => unavailable.into(),
                            None => missing.into(),
                        });
                    }
                    // Surface `BiosMissing` first when both emulator and BIOS
                    // are missing so the UI resolves BIOS once then installs.
                    crate::precheck_missing_bios(
                        &m2,
                        &pre_sys_id,
                        &pre_bios_roots,
                        pre_pref_root.as_deref(),
                        own_settings,
                        host,
                    )?;
                    Err(missing.into())
                }
                Err(missing) => Err(missing.into()),
            }
        })
        .await
        .context("finding the emulator stopped")??;

        // Only gate on BIOS when Irori manages the emulator's BIOS folder;
        // external/custom emulators and `own_settings` handle their own BIOS.
        let check_bios = irori_engines::launch::should_check_bios(
            &manifest,
            &installation,
            own_settings,
            irori_engines::Os::current(),
        );
        let (sys_id, manifest_for_bios) = (entry.system.clone(), manifest.clone());
        let index = irori_core::task::spawn_blocking(move || -> Result<bios::BiosIndex> {
            let mut index = bios::cached_index();
            let current_roots: Vec<PathBuf> = index
                .all_roots()
                .into_iter()
                .map(Path::to_path_buf)
                .collect();
            let mut rescanned = false;
            if !bios_roots.is_empty() && (current_roots != bios_roots || index.is_stale()) {
                index = bios::scan_roots(&bios_roots, &index)?;
                rescanned = true;
            }
            // Prefer files inside the system's own BIOS folder when both a
            // per-system folder and the shared folder contain matching files.
            if let Some(pref) = &preferred_root {
                irori_core::util::sort_by_key(&mut index.files, |f| !f.path.starts_with(pref));
            }
            if check_bios {
                let system = systems::get(&sys_id).context("unknown system")?;
                if let Err(err) = BiosMissing::check_for_engine(system, &manifest_for_bios, &index)
                {
                    if !rescanned && !bios_roots.is_empty() {
                        index = bios::scan_roots(&bios_roots, &index)?;
                        if let Some(pref) = &preferred_root {
                            irori_core::util::sort_by_key(&mut index.files, |f| {
                                !f.path.starts_with(pref)
                            });
                        }
                        BiosMissing::check_for_engine(system, &manifest_for_bios, &index)?;
                    } else {
                        return Err(err.into());
                    }
                }
            }
            Ok(index)
        })
        .await
        .context("checking BIOS files stopped")??;

        // RetroArch cores are small: fetch a missing one on the way, unless
        // the RetroArch in use already has it in its own cores folder.
        if let Some(core) = &choice.core {
            let core_name = core.clone();
            let inst_check = installation.clone();
            let core_missing = irori_core::task::spawn_blocking(move || {
                irori_engines::retroarch::core_for(&core_name, &inst_check).is_none()
            })
            .await
            .context("checking emulator core stopped")?;
            if core_missing {
                (ctx.step)("Installing the emulator core");
                let installed = irori_engines::retroarch::install_core(core, &ctx).await;
                if !matches!(installed, Ok(Some(_))) {
                    let missing = EngineMissing {
                        engine: manifest.id.clone(),
                        name: manifest.name.clone(),
                        core: Some(core.clone()),
                        pinned: None,
                    };
                    return Err(match installed {
                        Err(e) => anyhow::Error::new(missing).context(format!("{e:#}")),
                        _ => missing.into(),
                    });
                }
                self.bus.emit(Event::EnginesChanged);
            }
        }

        if manifest.kind == EngineKind::Relinker {
            if irori_engines::relink::udmabuf_denied()
                && !UDMABUF_WARNED.swap(true, Ordering::Relaxed)
            {
                self.bus.notice(
                    Notice::new(
                        NoticeLevel::Warning,
                        format!(
                            "{}: this account can't use /dev/udmabuf, so games may run slowly. Add yourself to the group that owns it (often kvm) and sign in again.",
                            manifest.name
                        ),
                    )
                    .keys(
                        "shell.notice.udmabuf",
                        None,
                        &[("engine", &manifest.name)],
                    ),
                );
            }
            if irori_engines::relink::prepare(&manifest, &installation, &game, &ctx)
                .await?
                .is_none()
            {
                bail!("The game's conversion was stopped");
            }
        }

        let is_flatpak = installation.origin == Origin::Flatpak;
        let exo_meta = entry.exo.clone();
        let exo_launch_dir = self.exo_launch.clone();
        let app_key = entry.app_name.clone();
        let first_time_hotkey = irori_core::task::spawn_blocking(move || -> Result<_> {
            let values = m.option_values(&values_set);
            let mut effective_game = game;
            let prepared_exo = exo_meta
                .as_ref()
                .map(|exo| {
                    exo::launch::prepare(
                        exo,
                        &m,
                        &exo_launch_dir,
                        &app_key,
                        &values,
                        &mut effective_game,
                    )
                })
                .transpose()?;

            let mut command = irori_engines::launch::command(&LaunchInput {
                manifest: &m,
                installation: &installation,
                game: &effective_game,
                core: core.as_deref(),
                values: &values,
                bios: &index,
                own_settings,
            })?;
            if let Some(prepared) = prepared_exo.as_ref() {
                prepared.apply(&mut command, is_flatpak);
            }
            let first = irori_engines::state::update(|s| s.hotkey_shown.insert(m.id.clone()))
                .unwrap_or(false);
            Ok((command, first))
        })
        .await
        .context("preparing the emulator stopped")??;
        let (command, first_time) = first_time_hotkey;
        if first_time && !manifest.exit_hotkey.is_empty() {
            self.bus.notice(
                Notice::new(
                    NoticeLevel::Info,
                    format!(
                        "{}: to leave a game, {}",
                        manifest.name, manifest.exit_hotkey
                    ),
                )
                .keys(
                    "shell.notice.exit_hotkey",
                    None,
                    &[("engine", &manifest.name), ("keys", &manifest.exit_hotkey)],
                ),
            );
        }
        let env = &request.environment;
        let mut command = command
            .envs(env.env.clone())
            .env_removes(env.env_remove.clone())
            .args(request.extra_args.clone());
        let wrappers = if is_flatpak {
            apply_hud_to_flatpak_launch(&mut command, env)
        } else {
            env.wrappers.clone()
        };
        Ok(LaunchPlan {
            command: command.wrapped(&wrappers),
            track_wineserver: false,
            watch: None,
        })
    }
}
