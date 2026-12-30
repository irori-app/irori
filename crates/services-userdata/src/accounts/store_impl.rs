//! Store trait implementation for MultiAccountStore.

use irori_settings_schema::GameSettings;
use std::future::Future;
use std::pin::Pin;

use super::*;

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[async_trait]
impl Store<GameSettings> for MultiAccountInner {
    fn runner(&self) -> Runner {
        self.runner.clone()
    }

    fn descriptor(&self) -> irori_core::StoreDescriptor {
        let mut desc = self.main.store.descriptor();
        desc.capabilities.multi_account = true;
        desc
    }

    fn manages_installs(&self) -> bool {
        self.main.store.manages_installs()
    }

    async fn init(&self) -> Result<()> {
        let _ops = self.ops.lock().await;
        let file = self.index_file();
        let index: Index =
            irori_core::task::spawn_blocking(move || json_store::read_or_default(&file)).await?;
        *self.index.lock() = index;
        let dir = self.accounts_dir();
        let ids = irori_core::task::spawn_blocking(move || slot_ids_on_disk(&dir)).await?;
        let current = self.slots();
        let mut slots = vec![self.main.clone()];
        for id in ids {
            let slot = current.iter().find(|s| s.id == id).cloned();
            slots.push(slot.unwrap_or_else(|| self.make_slot(id)));
        }
        let results = futures::future::join_all(slots.iter().map(|s| s.store.init())).await;
        *self.slots.write() = Arc::new(slots.clone());
        self.remember_signed_in().await;
        let mut first_error = None;
        for (slot, result) in slots.iter().zip(results) {
            let Err(e) = result else { continue };
            if slot.id == MAIN_ACCOUNT {
                first_error.get_or_insert(e);
            } else {
                tracing::error!("loading {} account {}: {e:#}", self.runner, slot.id);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn user(&self) -> Option<UserInfo> {
        self.slots().iter().find_map(|s| s.store.user())
    }

    fn login_flow(&self) -> LoginFlow {
        self.account_login_flow(None)
    }

    async fn login(&self, input: &str) -> Result<UserInfo> {
        self.account_login(None, input).await
    }

    async fn logout(&self) -> Result<()> {
        for slot in self.slots().iter().filter(|s| s.store.user().is_some()) {
            self.account_logout(&slot.id).await?;
        }
        Ok(())
    }

    fn accounts(&self) -> Vec<StoreAccount> {
        let index = self.index.lock().clone();
        let expired = self.expired.read().clone();
        self.slots()
            .iter()
            .filter_map(|slot| {
                if let Some(user) = slot.store.user() {
                    let games = slot.store.games();
                    let owned = || games.iter().filter(|g| !g.is_dlc);
                    return Some(StoreAccount {
                        slot: slot.id.clone(),
                        account_id: user.account_id,
                        display_name: user.display_name,
                        signed_in: true,
                        games: owned().count(),
                        installed: owned().filter(|g| g.is_installed).count(),
                        expired: expired.get(&slot.id).cloned(),
                    });
                }
                let remembered = index.accounts.get(&slot.id)?;
                Some(StoreAccount {
                    slot: slot.id.clone(),
                    account_id: remembered.account_id.clone(),
                    display_name: remembered.display_name.clone(),
                    signed_in: false,
                    games: 0,
                    installed: remembered.installed,
                    expired: None,
                })
            })
            .collect()
    }

    fn can_add_account(&self) -> bool {
        true
    }

    fn auto_login_authorized(&self) -> bool {
        self.slots().iter().any(|s| s.store.auto_login_authorized())
    }

    async fn set_active(&self, active: bool) -> Result<()> {
        let slots = self.slots();
        let results =
            futures::future::join_all(slots.iter().map(|s| s.store.set_active(active))).await;
        results.into_iter().find(Result::is_err).unwrap_or(Ok(()))
    }

    fn account_login_flow(&self, slot: Option<&str>) -> LoginFlow {
        match slot {
            Some(id) => self.slot(id).unwrap_or_else(|_| self.main.clone()),
            None => self.new_account_slot(),
        }
        .store
        .login_flow()
    }

    async fn account_login(&self, slot: Option<&str>, input: &str) -> Result<UserInfo> {
        let _ops = self.ops.lock().await;
        let target = match slot {
            Some(id) => self.slot(id)?,
            None => self.new_account_slot(),
        };
        let added = !self.slots().iter().any(|s| Arc::ptr_eq(s, &target));
        let user = target.store.login(input).await?;
        if let Some(why) = self.duplicate_of(&target.id, &user) {
            if let Err(e) = target.store.logout().await {
                tracing::warn!("{e:#}");
            }
            if added {
                *self.pending.lock() = None;
                self.remove_slot_dirs(&target.id).await;
            }
            bail!(why);
        }
        if added {
            *self.pending.lock() = None;
            let mut slots = (*self.slots()).clone();
            slots.push(target.clone());
            *self.slots.write() = Arc::new(slots);
        }
        self.expired.write().remove(&target.id);
        self.remember_signed_in().await;
        self.changed();
        Ok(user)
    }

    /// Log out of one account. Its games installed here stay; the account
    /// stays listed, signed out, while there are any.
    async fn account_logout(&self, slot: &str) -> Result<()> {
        let _ops = self.ops.lock().await;
        let target = self.slot(slot)?;
        let installed = target
            .store
            .games()
            .iter()
            .filter(|g| g.is_installed && !g.is_dlc)
            .count();
        let user = target.store.user();
        target.store.logout().await?;
        self.expired.write().remove(slot);
        if installed > 0 {
            let mut index = self.index.lock();
            let entry = index.accounts.entry(slot.to_string()).or_default();
            if let Some(user) = user {
                entry.account_id = user.account_id;
                entry.display_name = user.display_name;
            }
            entry.installed = installed;
        } else {
            self.index.lock().accounts.remove(slot);
            if slot != MAIN_ACCOUNT {
                let slots = self
                    .slots()
                    .iter()
                    .filter(|s| s.id != slot)
                    .cloned()
                    .collect();
                *self.slots.write() = Arc::new(slots);
                self.remove_slot_dirs(slot).await;
            }
        }
        self.save_index().await;
        self.changed();
        Ok(())
    }

    async fn refresh_account(&self, slot: &str, full: bool) -> Result<()> {
        let target = self.slot(slot)?;
        let result = target.store.refresh(full).await;
        self.track(&target, result)
    }

    fn game_account(&self, app_name: &str) -> Option<UserInfo> {
        if !self.several() {
            return None;
        }
        let slots = self.slots();
        let slot = self.owner_for(&slots, app_name)?;
        slot.store.user().or_else(|| {
            self.index.lock().accounts.get(&slot.id).map(|r| UserInfo {
                account_id: r.account_id.clone(),
                display_name: r.display_name.clone(),
            })
        })
    }

    fn game_owners(&self) -> HashMap<String, Vec<String>> {
        let slots = self.signed_in();
        let mut owners: HashMap<String, Vec<String>> = HashMap::new();
        if slots.len() < 2 {
            return owners;
        }
        for slot in &slots {
            let Some(user) = slot.store.user() else {
                continue;
            };
            for game in slot.store.games() {
                owners
                    .entry(game.app_name.clone())
                    .or_default()
                    .push(user.account_id.clone());
            }
        }
        owners
    }

    /// Refresh every signed-in account, or the main slot of an optional-account
    /// store when no account is signed in (so public catalog and local installs
    /// still refresh). A refused login wins over other errors, so the user is
    /// asked to log in again.
    async fn refresh(&self, full: bool) -> Result<()> {
        let mut slots = self.signed_in();
        if slots.is_empty() && self.main.store.descriptor().capabilities.optional_account {
            slots.push(self.main.clone());
        }
        let results = futures::future::join_all(slots.iter().map(|s| s.store.refresh(full))).await;
        let mut first_error: Option<anyhow::Error> = None;
        for (slot, result) in slots.iter().zip(results) {
            let Err(e) = self.track(slot, result) else {
                continue;
            };
            let e = match self.name_of(slot).filter(|_| self.several()) {
                Some(name) if SessionExpired::of(&e).is_none() => {
                    e.context(format!("Could not refresh the games of “{name}”"))
                }
                _ => e,
            };
            let replaces = match &first_error {
                None => true,
                Some(old) => SessionExpired::of(old).is_none() && SessionExpired::of(&e).is_some(),
            };
            if replaces {
                first_error = Some(e);
            } else {
                tracing::warn!("refreshing {}: {e:#}", self.runner);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn rescan_local(&self) -> Result<bool> {
        let slots = self.slots();
        let results = futures::future::join_all(slots.iter().map(|s| s.store.rescan_local())).await;
        let mut changed = false;
        let mut first_error = None;
        for result in results {
            match result {
                Ok(c) => changed |= c,
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if !changed => Err(e),
            Some(e) => {
                tracing::warn!("rescanning {}: {e:#}", self.runner);
                Ok(true)
            }
            None => Ok(changed),
        }
    }

    fn games(&self) -> Vec<Arc<GameInfo>> {
        let slots = self.slots();
        if slots.len() == 1 {
            return self.main.store.games();
        }
        let app_settings = self.settings.read().clone().map(|f| f());
        let store_default = app_settings
            .as_ref()
            .and_then(|s| s.store_default_accounts.get(self.runner.id()).cloned());
        let mut by_app: HashMap<String, (u8, Arc<GameInfo>)> = HashMap::new();
        for slot in slots.iter() {
            for game in slot.store.games() {
                let game_override = app_settings.as_ref().and_then(|s| {
                    s.game_accounts
                        .get(&GameId::new(self.runner.clone(), game.app_name.as_str()).key())
                        .cloned()
                });
                let is_override = game_override
                    .as_deref()
                    .is_some_and(|id| self.slot_matches_account(slot, id));
                let is_default = store_default
                    .as_deref()
                    .is_some_and(|id| self.slot_matches_account(slot, id));
                let rank = match (game.is_installed, is_override, is_default) {
                    (true, true, _) => 4,
                    (true, false, _) => 3,
                    (false, true, _) => 2,
                    (false, false, true) => 1,
                    (false, false, false) => 0,
                };
                match by_app.get(&game.app_name) {
                    Some((kept_rank, _)) if *kept_rank >= rank => {}
                    _ => {
                        by_app.insert(game.app_name.clone(), (rank, game));
                    }
                }
            }
        }
        by_app.into_values().map(|(_, g)| g).collect()
    }

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>> {
        self.store_for(app_name).game(app_name)
    }

    fn remote_cover_url(&self, app_name: &str) -> Option<String> {
        self.store_for(app_name).remote_cover_url(app_name)
    }

    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo> {
        self.store_for(app_name).extra_info(app_name).await
    }

    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo> {
        self.store_for(app_name)
            .install_info(app_name, platform, query)
            .await
    }

    async fn updatable_games(&self) -> Result<Vec<String>> {
        let slots = self.signed_in();
        let results =
            futures::future::join_all(slots.iter().map(|s| s.store.updatable_games())).await;
        let mut apps = Vec::new();
        let mut first_error = None;
        for (slot, result) in slots.iter().zip(results) {
            match self.track(slot, result) {
                Ok(found) => apps.extend(found),
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if apps.is_empty() => Err(e),
            Some(e) => {
                tracing::warn!("update check for {}: {e:#}", self.runner);
                Ok(apps)
            }
            None => {
                apps.sort();
                apps.dedup();
                Ok(apps)
            }
        }
    }

    /// Installs with the account the request names when it owns the game
    /// and the game is not installed with another one.
    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let slots = self.slots();
        let owning = self.owner_for(&slots, app_name).unwrap_or(&self.main);
        let installed = owning.store.game(app_name).is_some_and(|g| g.is_installed);
        let chosen = request
            .account
            .as_deref()
            .filter(|_| !installed)
            .and_then(|id| {
                slots.iter().find(|s| {
                    s.store.user().is_some_and(|u| u.account_id == id)
                        && s.store.game(app_name).is_some()
                })
            });
        let slot = chosen.unwrap_or(owning);
        let result = slot.store.install(app_name, request, ctx).await;
        self.track(slot, result)
    }

    async fn update(
        &self,
        app_name: &str,
        request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome> {
        let slot = self.slot_for(app_name);
        let result = slot.store.update(app_name, request, ctx).await;
        self.track(&slot, result)
    }

    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome> {
        let slot = self.slot_for(app_name);
        let result = slot.store.repair(app_name, ctx).await;
        self.track(&slot, result)
    }

    fn supports_executable_picker(&self) -> bool {
        self.main.store.supports_executable_picker()
    }
    fn supports_cloud_saves(&self) -> bool {
        self.main.store.supports_cloud_saves()
    }
    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()> {
        self.store_for(app_name).uninstall(app_name, args).await
    }
    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()> {
        self.store_for(app_name)
            .import(app_name, path, platform)
            .await
    }
    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()> {
        self.store_for(app_name)
            .set_install_path(app_name, path)
            .await
    }
    async fn forget_install(&self, app_name: &str) -> Result<()> {
        self.store_for(app_name).forget_install(app_name).await
    }
    async fn set_version_pinned(&self, app_name: &str, pinned: bool) -> Result<()> {
        self.store_for(app_name)
            .set_version_pinned(app_name, pinned)
            .await
    }
    async fn executable_candidates(
        &self,
        app_name: &str,
    ) -> Result<Vec<irori_core::ExecutableCandidate>> {
        self.store_for(app_name)
            .executable_candidates(app_name)
            .await
    }
    async fn set_executable(&self, app_name: &str, executable: Option<String>) -> Result<()> {
        self.store_for(app_name)
            .set_executable(app_name, executable)
            .await
    }
    async fn is_available(&self, app_name: &str) -> bool {
        self.store_for(app_name).is_available(app_name).await
    }
    async fn default_save_path(&self, app_name: &str, prefix: Option<&Path>) -> Result<String> {
        self.store_for(app_name)
            .default_save_path(app_name, prefix)
            .await
    }
    async fn launch_options(&self, app_name: &str) -> Result<Vec<LaunchOption>> {
        self.store_for(app_name).launch_options(app_name).await
    }
    async fn delegates_launch(
        &self,
        app_name: &str,
        settings: &GameSettings,
        offline: bool,
    ) -> bool {
        self.store_for(app_name)
            .delegates_launch(app_name, settings, offline)
            .await
    }
    async fn can_delegate_launch(&self, app_name: &str) -> bool {
        self.store_for(app_name).can_delegate_launch(app_name).await
    }
    async fn after_exit(&self, app_name: &str, played_secs: u64) -> Result<()> {
        self.store_for(app_name)
            .after_exit(app_name, played_secs)
            .await
    }
    async fn achievements(&self, app_name: &str, language: &str) -> Result<Vec<Achievement>> {
        self.store_for(app_name)
            .achievements(app_name, language)
            .await
    }
    async fn forget_achievements(&self, app_name: &str) {
        self.store_for(app_name).forget_achievements(app_name).await
    }
    async fn achievement_signal(&self, app_name: &str) -> irori_core::AchievementSignal {
        self.store_for(app_name).achievement_signal(app_name).await
    }
    async fn extras(&self, app_name: &str) -> Result<Vec<ExtraFile>> {
        self.store_for(app_name).extras(app_name).await
    }
    async fn extra_url(&self, app_name: &str, file: &ExtraFile) -> Result<(String, String)> {
        self.store_for(app_name).extra_url(app_name, file).await
    }

    async fn sync_saves(
        &self,
        app_name: &str,
        direction: SyncDirection,
        save_path: &str,
        ctx: OpContext,
    ) -> Result<String> {
        let slot = self.slot_for(app_name);
        let result = slot
            .store
            .sync_saves(app_name, direction, save_path, ctx)
            .await;
        self.track(&slot, result)
    }

    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan> {
        let slot = self.slot_for(app_name);
        let result = slot.store.launch(app_name, request, ctx).await;
        self.track(&slot, result)
    }

    async fn achievement_summaries(
        &self,
        app_names: &[String],
    ) -> Result<HashMap<String, irori_core::AchievementSummary>> {
        let slots = self.slots();
        let mut by_slot: HashMap<String, (DynStore, Vec<String>)> = HashMap::new();
        for app in app_names {
            let slot = self.owner_for(&slots, app).unwrap_or(&self.main);
            by_slot
                .entry(slot.id.clone())
                .or_insert_with(|| (slot.store.clone(), Vec::new()))
                .1
                .push(app.clone());
        }
        let mut combined = HashMap::new();
        for (_, (store, apps)) in by_slot {
            if let Ok(found) = store.achievement_summaries(&apps).await {
                combined.extend(found);
            }
        }
        Ok(combined)
    }

    /// Each game's longest total across the accounts.
    async fn remote_playtime(&self) -> Result<HashMap<String, u64>> {
        let slots = self.signed_in();
        let results =
            futures::future::join_all(slots.iter().map(|s| s.store.remote_playtime())).await;
        let mut totals: HashMap<String, u64> = HashMap::new();
        let mut first_error = None;
        for result in results {
            match result {
                Ok(found) => {
                    for (app, minutes) in found {
                        let total = totals.entry(app).or_default();
                        *total = (*total).max(minutes);
                    }
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if totals.is_empty() => Err(e),
            _ => Ok(totals),
        }
    }

    /// Each game's latest time across the accounts.
    async fn remote_last_played(&self) -> Result<HashMap<String, String>> {
        let slots = self.signed_in();
        let results =
            futures::future::join_all(slots.iter().map(|s| s.store.remote_last_played())).await;
        let mut latest: HashMap<String, String> = HashMap::new();
        let mut first_error = None;
        for result in results {
            match result {
                Ok(found) => {
                    for (app, at) in found {
                        let later = latest.get(&app).is_none_or(|known| {
                            irori_core::util::parse_rfc3339(&at)
                                > irori_core::util::parse_rfc3339(known)
                        });
                        if later {
                            latest.insert(app, at);
                        }
                    }
                }
                Err(e) => {
                    first_error.get_or_insert(e);
                }
            }
        }
        match first_error {
            Some(e) if latest.is_empty() => Err(e),
            _ => Ok(latest),
        }
    }

    fn remote_play_count(&self, app_name: &str) -> Option<u32> {
        self.signed_in()
            .into_iter()
            .filter_map(|s| s.store.remote_play_count(app_name))
            .max()
    }
}

macro_rules! fwd_sync {
    ($(fn $name:ident(&self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        $(
            fn $name(&self $(, $arg: $ty)*) -> $ret {
                <MultiAccountInner as Store<GameSettings>>::$name(&self.inner $(, $arg)*)
            }
        )*
    };
}

macro_rules! fwd_async {
    ($(fn $name:ident<$($lt:lifetime),*>(&'a self $(, $arg:ident : $ty:ty)*) -> $ret:ty;)*) => {
        $(
            fn $name<'a, $($lt,)* 't>(&'a self $(, $arg: $ty)*) -> BoxFut<'t, $ret>
            where
                'a: 't,
                $($lt: 't,)*
                Self: 't,
            {
                <MultiAccountInner as Store<GameSettings>>::$name(&self.inner $(, $arg)*)
            }
        )*
    };
}

/// Forward every [`Store`] method directly to the non-generic
/// `MultiAccountInner` without `#[async_trait]`, avoiding per-store
/// monomorphized async state machines.
impl<S: Store<GameSettings>> Store<GameSettings> for MultiAccountStore<S> {
    fwd_sync! {
        fn runner(&self) -> Runner;
        fn descriptor(&self) -> irori_core::StoreDescriptor;
        fn manages_installs(&self) -> bool;
        fn user(&self) -> Option<UserInfo>;
        fn auto_login_authorized(&self) -> bool;
        fn login_flow(&self) -> LoginFlow;
        fn accounts(&self) -> Vec<StoreAccount>;
        fn can_add_account(&self) -> bool;
        fn account_login_flow(&self, slot: Option<&str>) -> LoginFlow;
        fn game_account(&self, app_name: &str) -> Option<UserInfo>;
        fn game_owners(&self) -> HashMap<String, Vec<String>>;
        fn games(&self) -> Vec<Arc<GameInfo>>;
        fn game(&self, app_name: &str) -> Option<Arc<GameInfo>>;
        fn remote_cover_url(&self, app_name: &str) -> Option<String>;
        fn supports_executable_picker(&self) -> bool;
        fn supports_cloud_saves(&self) -> bool;
        fn remote_play_count(&self, app_name: &str) -> Option<u32>;
    }

    fwd_async! {
        fn init<>(&'a self) -> Result<()>;
        fn login<'b>(&'a self, input: &'b str) -> Result<UserInfo>;
        fn logout<>(&'a self) -> Result<()>;
        fn set_active<>(&'a self, active: bool) -> Result<()>;
        fn account_login<'b, 'c>(&'a self, slot: Option<&'b str>, input: &'c str) -> Result<UserInfo>;
        fn account_logout<'b>(&'a self, slot: &'b str) -> Result<()>;
        fn refresh_account<'b>(&'a self, slot: &'b str, full: bool) -> Result<()>;
        fn refresh<>(&'a self, full: bool) -> Result<()>;
        fn rescan_local<>(&'a self) -> Result<bool>;
        fn extra_info<'b>(&'a self, app_name: &'b str) -> Result<ExtraInfo>;
        fn install_info<'b, 'c>(&'a self, app_name: &'b str, platform: InstallPlatform, query: &'c InstallInfoQuery) -> Result<InstallInfo>;
        fn updatable_games<>(&'a self) -> Result<Vec<String>>;
        fn install<'b, 'c>(&'a self, app_name: &'b str, request: &'c InstallRequest, ctx: OpContext) -> Result<Outcome>;
        fn update<'b, 'c>(&'a self, app_name: &'b str, request: &'c UpdateRequest, ctx: OpContext) -> Result<Outcome>;
        fn repair<'b>(&'a self, app_name: &'b str, ctx: OpContext) -> Result<Outcome>;
        fn uninstall<'b>(&'a self, app_name: &'b str, args: RemoveArgs) -> Result<()>;
        fn import<'b, 'c>(&'a self, app_name: &'b str, path: &'c Path, platform: InstallPlatform) -> Result<()>;
        fn set_install_path<'b, 'c>(&'a self, app_name: &'b str, path: &'c Path) -> Result<()>;
        fn forget_install<'b>(&'a self, app_name: &'b str) -> Result<()>;
        fn set_version_pinned<'b>(&'a self, app_name: &'b str, pinned: bool) -> Result<()>;
        fn executable_candidates<'b>(&'a self, app_name: &'b str) -> Result<Vec<irori_core::ExecutableCandidate>>;
        fn set_executable<'b>(&'a self, app_name: &'b str, executable: Option<String>) -> Result<()>;
        fn is_available<'b>(&'a self, app_name: &'b str) -> bool;
        fn default_save_path<'b, 'c>(&'a self, app_name: &'b str, prefix: Option<&'c Path>) -> Result<String>;
        fn sync_saves<'b, 'c>(&'a self, app_name: &'b str, direction: SyncDirection, save_path: &'c str, ctx: OpContext) -> Result<String>;
        fn launch_options<'b>(&'a self, app_name: &'b str) -> Result<Vec<LaunchOption>>;
        fn delegates_launch<'b, 'c>(&'a self, app_name: &'b str, settings: &'c GameSettings, offline: bool) -> bool;
        fn can_delegate_launch<'b>(&'a self, app_name: &'b str) -> bool;
        fn launch<'b, 'c>(&'a self, app_name: &'b str, request: &'c LaunchRequest, ctx: OpContext) -> Result<LaunchPlan>;
        fn after_exit<'b>(&'a self, app_name: &'b str, played_secs: u64) -> Result<()>;
        fn achievements<'b, 'c>(&'a self, app_name: &'b str, language: &'c str) -> Result<Vec<Achievement>>;
        fn achievement_summaries<'b>(&'a self, app_names: &'b [String]) -> Result<HashMap<String, irori_core::AchievementSummary>>;
        fn forget_achievements<'b>(&'a self, app_name: &'b str) -> ();
        fn achievement_signal<'b>(&'a self, app_name: &'b str) -> irori_core::AchievementSignal;
        fn remote_playtime<>(&'a self) -> Result<HashMap<String, u64>>;
        fn remote_last_played<>(&'a self) -> Result<HashMap<String, String>>;
        fn extras<'b>(&'a self, app_name: &'b str) -> Result<Vec<ExtraFile>>;
        fn extra_url<'b, 'c>(&'a self, app_name: &'b str, file: &'c ExtraFile) -> Result<(String, String)>;
    }
}
