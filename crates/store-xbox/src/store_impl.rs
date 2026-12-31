//! [`irori_core::Store<irori_settings_schema::GameSettings>`] trait implementation for [`super::XboxStore`].

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use async_trait::async_trait;
use irori_core::{
    Event, ExtraInfo, GameInfo, InstallInfo, InstallInfoQuery, InstallPlatform, InstallRequest,
    LaunchPlan, LoginFlow, MAIN_ACCOUNT, Outcome, RemoveArgs, Runner, SessionExpired, Store,
    StoreAccount, UpdateRequest, UserInfo,
};
use irori_msstore_api::tokens::AccountRole;
use irori_settings_schema::{LaunchRequest, OpContext};

use crate::launch::{achievement, newer, title_id_in};
#[cfg(unix)]
use crate::launch_view;
use crate::library::{self, Access, Entry};
use crate::records::{self, InstalledRecord};
use crate::{
    LibraryCache, PLAYER_ACCOUNT, TURNED_OFF, XboxStore, config, install, login_url_for_locale,
    packages, session_error,
};

impl XboxStore {
    /// Install a `Durable` DLC package into `dir` and attach it to `parent_app`
    /// so `XODUS_CONTENT_ROOTS` mounts it at launch.
    async fn install_dlc_into(
        &self,
        dlc_app: &str,
        parent_app: &str,
        content_id: &str,
        dir: PathBuf,
        ctx: &OpContext,
    ) -> Result<Outcome> {
        (ctx.step)("Preparing");
        irori_msixvc::bandwidth::set_limit_kib((self.settings)().max_download_speed);
        irori_msixvc::bandwidth::set_external_hook(ctx.rate_limiter.clone());
        let (url, _) = self.package_url(content_id).await?;
        let download = irori_msixvc::http_client()?;
        let remote = match install::Remote::open(&download, &url, &dir).await {
            Ok(remote) => remote,
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        };
        let (key, _) = self
            .content_key(&remote.content_id().to_string(), false)
            .await?;
        (ctx.step)("Downloading");
        match Box::pin(remote.install(key, 0, &ctx.progress, &ctx.cancel)).await {
            Ok(()) => {}
            Err(install::InstallError::Cancelled) => return Ok(Outcome::Abort),
            Err(e) => return Ok(Outcome::Error(e.to_string())),
        }
        let dlc_path = dir.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(parent) = m.get_mut(parent_app) {
                parent.content.insert(dlc_app.to_string(), dlc_path);
            }
        })
        .await?;
        Ok(Outcome::Done)
    }
}

#[async_trait]
impl Store<irori_settings_schema::GameSettings> for XboxStore {
    fn runner(&self) -> Runner {
        Runner::Xbox
    }

    async fn init(&self) -> Result<()> {
        let layout = self.layout.clone();
        let (library, installed) = Self::blocking(move || {
            #[cfg(unix)]
            for record in records::load_installed(&layout).values() {
                if let Some(parent) = record.root().parent() {
                    launch_view::sweep(parent);
                }
            }
            (
                records::load_library(&layout),
                records::load_installed(&layout),
            )
        })
        .await?;
        {
            let mut state = self.state.write();
            state.installed = installed;
            state.recompose_from(&library);
        }
        // Reading the credentials may wait for the keyring: off the start.
        let tokens = self.tokens.clone();
        let users = Self::blocking(move || {
            (
                tokens.get_license_user().ok(),
                tokens.get_player_user().ok().flatten(),
            )
        })
        .await?;
        let mut state = self.state.write();
        state.store_user = users.0;
        state.player_user = users.1;
        Ok(())
    }

    fn user(&self) -> Option<UserInfo> {
        if !self.enabled() {
            return None;
        }
        self.state.read().store_user.as_ref().map(|u| UserInfo {
            account_id: u.puid.clone(),
            display_name: u.username.clone(),
        })
    }

    fn login_flow(&self) -> LoginFlow {
        let app = (self.settings)();
        LoginFlow::MicrosoftAccount {
            url: login_url_for_locale(&app.ui_language),
        }
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        self.sign_in(AccountRole::License, input).await
    }

    /// Signs both accounts out and forgets the offline licences while keeping
    /// the device registration (matching Nexus Backend 0.2.22 to avoid
    /// consuming Microsoft's 10-device limit); installed games stay.
    async fn logout(&self) -> Result<()> {
        let tokens = self.tokens.clone();
        let licenses = self.layout.licenses_dir();
        Self::blocking(move || -> Result<()> {
            tokens
                .remove_persistent()
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            irori_msstore_api::ops::subscription::clear();
            match irori_core_io::fs_guard::remove_dir_all(&licenses) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(e).context("Could not remove the offline licences"),
            }
        })
        .await??;
        {
            let mut state = self.state.write();
            state.store_user = None;
            state.player_user = None;
            state.recompose_from(&LibraryCache::default());
        }
        let layout = self.layout.clone();
        let _ = Self::blocking(move || std::fs::remove_file(layout.library_file())).await;
        self.bus.emit(Event::AccountChanged(Runner::Xbox));
        self.bus.emit(Event::LibraryChanged(Runner::Xbox));
        Ok(())
    }

    fn accounts(&self) -> Vec<StoreAccount> {
        if !self.enabled() {
            return Vec::new();
        }
        let state = self.state.read();
        let games = state.games.iter().filter(|g| !g.is_dlc);
        let installed = games.clone().filter(|g| g.is_installed).count();
        let total = games.count();
        let expired = state
            .expired
            .then(|| "Microsoft no longer accepts the sign-in".to_string());
        let mut out = Vec::new();
        if let Some(user) = &state.store_user {
            out.push(StoreAccount {
                slot: MAIN_ACCOUNT.to_string(),
                account_id: user.puid.clone(),
                display_name: user.username.clone(),
                signed_in: true,
                games: total,
                installed,
                expired: expired.clone(),
            });
        }
        if let Some(user) = &state.player_user {
            out.push(StoreAccount {
                slot: PLAYER_ACCOUNT.to_string(),
                account_id: user.puid.clone(),
                display_name: user.username.clone(),
                signed_in: true,
                games: 0,
                installed: 0,
                expired,
            });
        }
        out
    }

    /// A separate Xbox player account can join the Store account.
    fn can_add_account(&self) -> bool {
        let state = self.state.read();
        self.enabled() && state.store_user.is_some() && state.player_user.is_none()
    }

    async fn account_login(&self, slot: Option<&str>, input: &str) -> Result<UserInfo> {
        let player = match slot {
            Some(PLAYER_ACCOUNT) => true,
            Some(_) => false,
            None => self.state.read().store_user.is_some(),
        };
        let role = if player {
            AccountRole::Xbox
        } else {
            AccountRole::License
        };
        self.sign_in(role, input).await
    }

    async fn account_logout(&self, slot: &str) -> Result<()> {
        if slot != PLAYER_ACCOUNT {
            return self.logout().await;
        }
        let tokens = self.tokens.clone();
        Self::blocking(move || tokens.remove_player().map_err(|e| anyhow::anyhow!("{e}")))
            .await??;
        self.state.write().player_user = None;
        self.bus.emit(Event::AccountChanged(Runner::Xbox));
        Ok(())
    }

    async fn refresh(&self, _full: bool) -> Result<()> {
        if !self.enabled() || self.state.read().store_user.is_none() {
            return Ok(());
        }
        let market = self.market();
        let entries = match self.fetch_library(&market).await {
            Ok(entries) => entries,
            Err(e) => {
                if SessionExpired::of(&e).is_some() {
                    self.state.write().expired = true;
                }
                return Err(e);
            }
        };
        let cache = LibraryCache { market, entries };
        let layout = self.layout.clone();
        let cache = Self::blocking(move || -> Result<LibraryCache> {
            records::save_library(&layout, &cache)?;
            Ok(cache)
        })
        .await??;
        let changed = {
            let mut state = self.state.write();
            state.expired = false;
            state.recompose_from(&cache)
        };
        if changed {
            self.bus.emit(Event::LibraryChanged(Runner::Xbox));
        }
        Ok(())
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        if !self.enabled() {
            return Vec::new();
        }
        self.state.read().games.clone()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        if !self.enabled() {
            return None;
        }
        self.state.read().by_app.get(app_name).cloned()
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        let product = match self.api().product(app_name, &self.market()).await {
            Ok(Some(product)) => product,
            _ => {
                let (layout, app) = (self.layout.clone(), app_name.to_owned());
                Self::blocking(move || records::load_library(&layout).entries.remove(&app))
                    .await
                    .ok()
                    .flatten()
                    .map(|e| e.product)
                    .with_context(|| format!("{app_name} is not in your Xbox library"))?
            }
        };
        let game = library::game_info(&Entry {
            product,
            access: Access::Owned,
        });
        Ok(ExtraInfo {
            short_description: game.description.clone(),
            store_url: game.store_url.clone(),
            release_date: game.release_date.clone(),
            genres: game.genres.clone(),
            age_ratings: game.age_ratings.clone(),
            ..Default::default()
        })
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        let plan = self.package_plan(app_name).await?;
        let is_dlc = self.game(app_name).is_some_and(|g| g.is_dlc);
        let choice = if is_dlc {
            packages::choose_dlc(&plan, query.build.as_deref())
                .or_else(|| packages::choose(&plan, query.build.as_deref()))
        } else {
            packages::choose(&plan, query.build.as_deref())
        };
        anyhow::ensure!(
            choice.is_some(),
            "The Microsoft Store offers no package of this game that plays on PC"
        );
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .or_else(|| choice.map(|c| c.title.clone()))
            .unwrap_or_default();
        Ok(InstallInfo {
            app_name: app_name.to_string(),
            title,
            platform,
            download_size: choice.and_then(|c| c.download_bytes).unwrap_or(0),
            disk_size: choice
                .and_then(|c| c.install_bytes.or(c.download_bytes))
                .unwrap_or(0),
            builds: packages::builds(&plan),
            is_native: false,
            ..Default::default()
        })
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        use futures_util::StreamExt as _;
        if !self.enabled() || self.state.read().store_user.is_none() {
            return Ok(Vec::new());
        }
        let installed: Vec<(String, InstalledRecord)> = self
            .state
            .read()
            .installed
            .iter()
            .filter(|(_, r)| !r.pinned_version && !r.content_id.is_empty())
            .map(|(a, r)| (a.clone(), r.clone()))
            .collect();
        let out: Vec<String> = futures_util::stream::iter(installed)
            .map(|(app, record)| async move {
                let incomplete = install::state::incomplete(record.root()).unwrap_or(false);
                match self.package_url(&record.content_id).await {
                    Ok((_, version)) if incomplete || newer(&version, &record.version) => Some(app),
                    Ok(_) => None,
                    Err(e) => {
                        tracing::warn!("checking {} for updates: {e:#}", record.title);
                        None
                    }
                }
            })
            .buffer_unordered(4)
            .filter_map(|item| async move { item })
            .collect()
            .await;
        Ok(out)
    }

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        if !self.enabled() {
            bail!(TURNED_OFF);
        }
        let game = self
            .game(app_name)
            .with_context(|| format!("{app_name} is not in your Xbox library"))?;
        let plan = self.package_plan(app_name).await?;
        if game.is_dlc
            && let Some(dlc_choice) = packages::choose_dlc(&plan, request.build.as_deref())
        {
            let parent_id = match dlc_choice.parent_product_id.clone() {
                Some(id) => Some(id),
                None => {
                    let (layout, app) = (self.layout.clone(), app_name.to_owned());
                    Self::blocking(move || {
                        records::load_library(&layout)
                            .entries
                            .remove(&app)
                            .and_then(|e| library::parent_of(&e.product).map(str::to_string))
                    })
                    .await
                    .ok()
                    .flatten()
                }
            };
            if let Some(parent_id) = parent_id {
                let parent_record = self.require_record(&parent_id).with_context(
                    || "Install the base game before installing this downloadable add-on",
                )?;
                let dir = if request.path.as_os_str().is_empty() {
                    parent_record
                        .root()
                        .join("dlc")
                        .join(irori_core::paths::sanitize(app_name))
                } else {
                    irori_core::paths::expand_home(&request.path.to_string_lossy())
                };
                return Box::pin(self.install_dlc_into(
                    app_name,
                    &parent_id,
                    &dlc_choice.content_id,
                    dir,
                    &ctx,
                ))
                .await;
            }
        }
        // A package the user chose in the install dialog comes as a build.
        let content = packages::choose(&plan, request.build.as_deref())
            .map(|c| c.content_id.clone())
            .context("The chosen package is not one this game offers for PC")?;
        let dir = self.install_dir(request, &game.title);
        Box::pin(self.install_into(app_name, &game.title, &content, dir, &ctx)).await
    }

    async fn update(
        &self,
        app_name: &str,
        _request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let record = self.require_record(app_name)?;
        Box::pin(self.install_into(
            app_name,
            &record.title,
            &record.content_id,
            PathBuf::from(&record.install_path),
            &ctx,
        ))
        .await
    }

    /// Checks every file against the package and writes what differs.
    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        self.update(app_name, &UpdateRequest::default(), ctx).await
    }

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        let record = self.require_record(app_name)?;
        if args.delete_files {
            irori_core_io::store_helpers::remove_dir_protected_async(
                PathBuf::from(&record.install_path),
                (self.settings)(),
            )
            .await?;
        }
        self.update_installed(|m| {
            m.remove(app_name);
        })
        .await
    }

    /// Adopts a folder installed by Irori or by Nexus Launcher (Xodus): its
    /// package metadata names the content.
    async fn import(&self, app_name: &str, path: &Path, _platform: InstallPlatform) -> Result<()> {
        let dir = path.to_path_buf();
        let (package, config) = Self::blocking({
            let dir = dir.clone();
            move || -> Result<(PathBuf, config::GameConfig)> {
                let ours = dir.join(install::PACKAGE_FILE);
                let xodus = dir.join(install::XODUS_PACKAGE_FILE);
                if !ours.is_file() && xodus.is_file() {
                    std::fs::copy(&xodus, &ours)
                        .context("Could not adopt the package metadata of Nexus Launcher")?;
                }
                anyhow::ensure!(
                    ours.is_file(),
                    "{} holds no Microsoft Store package installed by Irori or Nexus Launcher",
                    dir.display()
                );
                Ok((ours, config::GameConfig::read(&dir).unwrap_or_default()))
            }
        })
        .await??;
        let mut file = tokio::fs::File::open(&package).await?;
        let xvd = irori_msixvc::xvd::XvdFile::parse(&mut file)
            .await
            .map_err(|e| anyhow::anyhow!("The package metadata is unreadable: {e}"))?;
        let title = self
            .game(app_name)
            .map(|g| g.title.clone())
            .or(config.display_name.clone())
            .unwrap_or_else(|| app_name.to_string());
        let size = Self::blocking({
            let dir = dir.clone();
            move || irori_runtime::download::dir_size(&dir)
        })
        .await?;
        let content = if let Ok(plan) = self.package_plan(app_name).await {
            Self::blocking({
                let dir = dir.clone();
                let plan = plan.clone();
                move || packages::discover_dlc_dirs(&dir, &packages::add_ons(&plan))
            })
            .await
            .unwrap_or_default()
        } else {
            BTreeMap::new()
        };
        let record = InstalledRecord {
            title,
            install_path: dir.to_string_lossy().into_owned(),
            content_id: xvd.content_id().to_string(),
            version: config.version.clone().unwrap_or_default(),
            executable: config.executable().unwrap_or_default().to_string(),
            title_id: config.title_id_number(),
            size,
            content,
            ..Default::default()
        };
        self.update_installed(|m| {
            m.insert(app_name.to_string(), record);
        })
        .await
    }

    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        self.require_record(app_name)?;
        let p = path.to_string_lossy().into_owned();
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.install_path = p;
            }
        })
        .await
    }

    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.require_record(app_name)?;
        self.update_installed(|m| {
            if let Some(r) = m.get_mut(app_name) {
                r.pinned_version = pinned;
            }
        })
        .await
    }

    async fn is_available(&self, app_name: &str) -> bool {
        self.state
            .read()
            .installed
            .get(app_name)
            .is_some_and(|r| r.root().join(install::PACKAGE_FILE).is_file())
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        #[cfg(unix)]
        {
            self.launch_unix(app_name, request, ctx).await
        }
        #[cfg(not(unix))]
        {
            let _ = (app_name, request, ctx);
            bail!("Microsoft Store games run through the Xbox app on this system")
        }
    }

    async fn after_exit(&self, app_name: &str, _played_secs: u64) -> Result<()> {
        #[cfg(unix)]
        self.sessions.lock().remove(app_name);
        let _ = app_name;
        Ok(())
    }

    /// Minutes the player account (else the Store account) played the
    /// installed games, as Xbox counts them; one request per game.
    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        if !self.enabled() || self.state.read().store_user.is_none() {
            return Ok(HashMap::new());
        }
        let titles: Vec<(String, u32)> = {
            // One guard: a second read while a writer waits would deadlock.
            let state = self.state.read();
            state
                .installed
                .keys()
                .filter_map(|app| Some((app.clone(), title_id_in(&state, app)?)))
                .collect()
        };
        let mut out = HashMap::new();
        for (app, title_id) in titles {
            match irori_msstore_api::ops::game_activity::activity(&self.tokens, title_id).await {
                Ok(value) => {
                    if let Some(minutes) = value["minutesPlayed"].as_f64() {
                        out.insert(app, minutes.round() as u64);
                    }
                }
                Err(stage) => tracing::debug!("Xbox activity of {app} unavailable: {stage}"),
            }
        }
        Ok(out)
    }

    async fn achievements(
        &self,
        app_name: &str,
        language: &str,
    ) -> Result<Vec<irori_core::Achievement>> {
        let Some(title_id) = self.title_id(app_name) else {
            return Ok(Vec::new());
        };
        let value =
            irori_msstore_api::ops::achievements::achievements(&self.tokens, title_id, language)
                .await
                .map_err(|stage| session_error(stage, "Could not read the Xbox achievements"))?;
        Ok(value["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(achievement)
            .collect())
    }
}
