//! Several accounts of one store.
//!
//! [`MultiAccountStore`] runs one instance of a store per account (a *slot*),
//! each with its own config and cache directories, and presents them as one
//! [`Store`]. The first slot ([`MAIN_ACCOUNT`]) uses the store's usual
//! directories, so a single-account setup from earlier versions is that
//! slot, unchanged; further slots live in
//! [`Paths::account_config_dir`]/[`Paths::account_cache_dir`].
//!
//! The library is the union of the slots' games, keyed by app name as
//! before: a game installed with an account comes from that account, else
//! from the first account owning it. Every per-game call goes to that same
//! account, so an installed game keeps launching, updating and syncing
//! saves with the account it was installed with.
//!
//! `accounts.json` beside the main slot's files remembers each slot's
//! account. An account that logs out while games installed with it remain
//! stays listed, signed out, so logging in to it again brings them back.

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{
    Achievement, DynStore, Event, EventBus, ExtraFile, ExtraInfo, GameId, GameInfo, InstallInfo,
    InstallInfoQuery, InstallPlatform, InstallRequest, LaunchOption, LaunchPlan, LaunchRequest,
    LoginFlow, MAIN_ACCOUNT, OpContext, Outcome, Paths, RemoveArgs, Runner, SessionExpired,
    SettingsFn, Store, StoreAccount, SyncDirection, UpdateRequest, UserInfo, async_trait,
    json_store,
};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};

/// Where one account's store instance keeps its files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotDirs {
    pub config: PathBuf,
    pub cache: PathBuf,
}

/// Builds the store instance of an extra account.
pub type MakeSlot<S> = Arc<dyn Fn(&SlotDirs) -> Arc<S> + Send + Sync>;

type MakeDynSlot = Arc<dyn Fn(&SlotDirs) -> (DynStore, Arc<dyn Any + Send + Sync>) + Send + Sync>;

struct Slot {
    id: String,
    store: DynStore,
    typed: Arc<dyn Any + Send + Sync>,
}

/// What `accounts.json` remembers of a slot's account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Remembered {
    account_id: String,
    display_name: String,
    /// Games installed with the account when it logged out.
    installed: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    accounts: BTreeMap<String, Remembered>,
}

/// Non-generic core backing [`MultiAccountStore`] so the [`Store`] trait
/// implementation and its async state machines are compiled once rather than
/// once per concrete store type.
struct MultiAccountInner {
    runner: Runner,
    bus: EventBus,
    /// The main slot's config dir: `accounts.json` and `accounts/<slot>`.
    config_root: PathBuf,
    /// Directories of an extra slot.
    dirs_of: Arc<dyn Fn(&str) -> SlotDirs + Send + Sync>,
    make: MakeDynSlot,
    /// Main slot, always retained as the first entry of `slots`.
    main: Arc<Slot>,
    /// Main slot first, then the others by number. Replaced, never mutated.
    slots: RwLock<Arc<Vec<Arc<Slot>>>>,
    /// The instance a new account is signing in with, between
    /// [`Store::account_login_flow`] and [`Store::account_login`].
    pending: Mutex<Option<Arc<Slot>>>,
    index: Mutex<Index>,
    /// Slots whose saved login the store refused, with its reason.
    expired: RwLock<BTreeMap<String, String>>,
    /// Optional app settings reader for default and per-game account preferences.
    settings: RwLock<Option<SettingsFn>>,
    /// Serialises adding, removing and rediscovering slots.
    ops: tokio::sync::Mutex<()>,
}

/// A store with one instance per account. See the module docs.
pub struct MultiAccountStore<S: Store> {
    inner: MultiAccountInner,
    main: Arc<S>,
}

impl<S: Store> MultiAccountStore<S> {
    /// Wrap `main`, the store built on its usual directories; `make` builds
    /// the instances of further accounts.
    pub fn new(main: Arc<S>, bus: EventBus, make: MakeSlot<S>) -> Arc<Self> {
        let runner = main.runner();
        let paths = Paths::get();
        let dir_runner = runner.clone();
        Self::build(
            main,
            bus,
            make,
            paths.store_config_dir(&runner),
            Arc::new(move |id| SlotDirs {
                config: Paths::get().account_config_dir(&dir_runner, id),
                cache: Paths::get().account_cache_dir(&dir_runner, id),
            }),
        )
    }

    /// Like [`MultiAccountStore::new`], keeping extra accounts in
    /// `<config_root>/accounts/<slot>` and `<cache_root>/<slot>` (tests).
    #[cfg(test)]
    pub(crate) fn with_roots(
        main: Arc<S>,
        bus: EventBus,
        make: MakeSlot<S>,
        config_root: PathBuf,
        cache_root: PathBuf,
    ) -> Arc<Self> {
        let accounts = config_root.join("accounts");
        Self::build(
            main,
            bus,
            make,
            config_root,
            Arc::new(move |id| SlotDirs {
                config: accounts.join(id),
                cache: cache_root.join(id),
            }),
        )
    }

    fn build(
        main: Arc<S>,
        bus: EventBus,
        make: MakeSlot<S>,
        config_root: PathBuf,
        dirs_of: Arc<dyn Fn(&str) -> SlotDirs + Send + Sync>,
    ) -> Arc<Self> {
        let runner = main.runner();
        let main_slot = Arc::new(Slot {
            id: MAIN_ACCOUNT.to_string(),
            store: main.clone(),
            typed: main.clone(),
        });
        let make_dyn: MakeDynSlot = Arc::new(move |dirs| {
            let store = make(dirs);
            let dyn_store: DynStore = store.clone();
            let typed: Arc<dyn Any + Send + Sync> = store;
            (dyn_store, typed)
        });
        Arc::new(Self {
            inner: MultiAccountInner::new(runner, bus, config_root, dirs_of, make_dyn, main_slot),
            main,
        })
    }

    /// Attach an app settings reader so default and per-game account
    /// choices influence account resolution.
    pub fn with_settings(self: Arc<Self>, settings: SettingsFn) -> Arc<Self> {
        *self.inner.settings.write() = Some(settings);
        self
    }

    /// The instance on the store's usual directories (EOS overlay, EGL
    /// sync and other store-wide tools).
    pub fn main(&self) -> Arc<S> {
        self.main.clone()
    }

    /// The instance a game belongs to: the account it was installed with,
    /// else any per-game override or store default owning it, else the first
    /// account owning it, else the main one.
    pub fn store_for(&self, app_name: &str) -> Arc<S> {
        self.inner
            .slot_for(app_name)
            .typed
            .clone()
            .downcast::<S>()
            .unwrap_or_else(|_| self.main.clone())
    }

    #[cfg(test)]
    fn slot(&self, id: &str) -> Result<TestSlot<S>> {
        let slot = self.inner.slot(id)?;
        let store = slot
            .typed
            .clone()
            .downcast::<S>()
            .map_err(|_| anyhow::anyhow!("slot type mismatch"))?;
        Ok(TestSlot { store })
    }
}

#[cfg(test)]
struct TestSlot<S> {
    store: Arc<S>,
}

impl MultiAccountInner {
    fn new(
        runner: Runner,
        bus: EventBus,
        config_root: PathBuf,
        dirs_of: Arc<dyn Fn(&str) -> SlotDirs + Send + Sync>,
        make: MakeDynSlot,
        main: Arc<Slot>,
    ) -> Self {
        let slots = Arc::new(vec![main.clone()]);
        Self {
            runner,
            bus,
            config_root,
            dirs_of,
            make,
            main,
            slots: RwLock::new(slots),
            pending: Mutex::new(None),
            index: Mutex::new(Index::default()),
            expired: RwLock::new(BTreeMap::new()),
            settings: RwLock::new(None),
            ops: tokio::sync::Mutex::new(()),
        }
    }

    fn make_slot(&self, id: String) -> Arc<Slot> {
        let (store, typed) = (self.make)(&self.dirs(&id));
        Arc::new(Slot { id, store, typed })
    }

    fn slot_for(&self, app_name: &str) -> Arc<Slot> {
        let slots = self.slots();
        self.owner_for(&slots, app_name)
            .cloned()
            .unwrap_or_else(|| self.main.clone())
    }

    fn store_for(&self, app_name: &str) -> DynStore {
        self.slot_for(app_name).store.clone()
    }

    fn preferred_account_id(&self, app_name: &str) -> (Option<String>, Option<String>) {
        let Some(settings_fn) = self.settings.read().clone() else {
            return (None, None);
        };
        let app = settings_fn();
        let key = GameId::new(self.runner.clone(), app_name).key();
        let game_override = app.game_accounts.get(&key).cloned();
        let store_default = app.store_default_accounts.get(self.runner.id()).cloned();
        (game_override, store_default)
    }

    fn slot_matches_account(&self, slot: &Slot, account_id: &str) -> bool {
        if let Some(u) = slot.store.user() {
            return u.account_id == account_id;
        }
        self.index
            .lock()
            .accounts
            .get(&slot.id)
            .is_some_and(|r| r.account_id == account_id)
    }

    fn owner_for<'a>(&self, slots: &'a [Arc<Slot>], app_name: &str) -> Option<&'a Arc<Slot>> {
        if slots.len() == 1 {
            return slots.first();
        }
        let (game_override, store_default) = self.preferred_account_id(app_name);
        let mut installed_first = None;
        let mut override_uninstalled = None;
        let mut default_uninstalled = None;
        let mut first = None;
        for slot in slots {
            let Some(game) = slot.store.game(app_name) else {
                continue;
            };
            let is_override = game_override
                .as_deref()
                .is_some_and(|id| self.slot_matches_account(slot, id));
            if game.is_installed {
                if is_override {
                    return Some(slot);
                }
                installed_first.get_or_insert(slot);
                continue;
            }
            if is_override {
                override_uninstalled.get_or_insert(slot);
            }
            if store_default
                .as_deref()
                .is_some_and(|id| self.slot_matches_account(slot, id))
            {
                default_uninstalled.get_or_insert(slot);
            }
            first.get_or_insert(slot);
        }
        installed_first
            .or(override_uninstalled)
            .or(default_uninstalled)
            .or(first)
    }

    fn slots(&self) -> Arc<Vec<Arc<Slot>>> {
        self.slots.read().clone()
    }

    fn slot(&self, id: &str) -> Result<Arc<Slot>> {
        self.slots()
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .with_context(|| format!("This {} account is no longer here", self.runner))
    }

    fn index_file(&self) -> PathBuf {
        self.config_root.join("accounts.json")
    }

    fn accounts_dir(&self) -> PathBuf {
        self.config_root.join("accounts")
    }

    fn dirs(&self, id: &str) -> SlotDirs {
        (self.dirs_of)(id)
    }

    fn signed_in(&self) -> Vec<Arc<Slot>> {
        self.slots()
            .iter()
            .filter(|s| s.store.user().is_some())
            .cloned()
            .collect()
    }

    /// More than one account is listed, so games and errors name theirs.
    /// Cheap enough for render: no game lists are built.
    fn several(&self) -> bool {
        let index = self.index.lock();
        self.slots()
            .iter()
            .filter(|s| s.store.user().is_some() || index.accounts.contains_key(&s.id))
            .count()
            > 1
    }

    fn name_of(&self, slot: &Slot) -> Option<String> {
        slot.store
            .user()
            .map(|u| u.display_name)
            .or_else(|| {
                self.index
                    .lock()
                    .accounts
                    .get(&slot.id)
                    .map(|r| r.display_name.clone())
            })
            .filter(|n| !n.trim().is_empty())
    }

    async fn save_index(&self) {
        let index = self.index.lock().clone();
        let file = self.index_file();
        let written =
            irori_core::task::spawn_blocking(move || json_store::write(&file, &index)).await;
        match written {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("saving the {} accounts: {e:#}", self.runner),
            Err(e) => tracing::warn!("saving the {} accounts: {e}", self.runner),
        }
    }

    /// Remember the accounts signed in now under their slots.
    async fn remember_signed_in(&self) {
        let changed = {
            let mut index = self.index.lock();
            let mut changed = false;
            for slot in self.slots().iter() {
                let Some(user) = slot.store.user() else {
                    continue;
                };
                let entry = Remembered {
                    account_id: user.account_id,
                    display_name: user.display_name,
                    installed: 0,
                };
                if index.accounts.get(&slot.id) != Some(&entry) {
                    index.accounts.insert(slot.id.clone(), entry);
                    changed = true;
                }
            }
            changed
        };
        if changed {
            self.save_index().await;
        }
    }

    /// Next free slot number: extra accounts are numbered from 2, after the
    /// main one.
    fn next_slot_id(&self) -> String {
        let existing = std::fs::read_dir(self.accounts_dir())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()));
        let known = self
            .slots()
            .iter()
            .map(|s| s.id.clone())
            .chain(self.index.lock().accounts.keys().cloned())
            .chain(self.pending.lock().as_ref().map(|p| p.id.clone()))
            .filter_map(|id| id.parse::<u32>().ok())
            .collect::<Vec<_>>();
        let last = existing.chain(known).max().unwrap_or(1);
        (last.max(1) + 1).to_string()
    }

    /// Delete an extra slot's directories (an account that logged out with
    /// nothing installed, or a new login that was refused).
    async fn remove_slot_dirs(&self, id: &str) {
        if id == MAIN_ACCOUNT || id.parse::<u32>().is_err() {
            return;
        }
        let dirs = self.dirs(id);
        for dir in [dirs.config, dirs.cache] {
            let removed =
                irori_core::task::spawn_blocking(
                    move || match irori_core::fs_guard::remove_dir_all(&dir) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e).with_context(|| format!("removing {}", dir.display())),
                    },
                )
                .await;
            if let Ok(Err(e)) = removed {
                tracing::warn!("{e:#}");
            }
        }
    }

    /// Record how a call to the account in `slot` ended: a refused login is
    /// remembered for its row and named after the account, success clears it.
    fn track<T>(&self, slot: &Slot, result: Result<T>) -> Result<T> {
        match &result {
            Ok(_) => {
                self.expired.write().remove(&slot.id);
                result
            }
            Err(e) => {
                let Some(expired) = SessionExpired::of(e) else {
                    return result;
                };
                self.expired
                    .write()
                    .insert(slot.id.clone(), expired.reason.clone());
                match self.name_of(slot).filter(|_| self.several()) {
                    Some(name) => Err(SessionExpired::new(
                        self.runner.clone(),
                        format!("{name}: {}", expired.reason),
                    )
                    .into()),
                    None => result,
                }
            }
        }
    }

    fn changed(&self) {
        self.bus.emit(Event::AccountChanged(self.runner.clone()));
        self.bus.emit(Event::LibraryChanged(self.runner.clone()));
    }

    /// The instance a new account signs in with: the main one while it
    /// holds no account, else a new slot.
    fn new_account_slot(&self) -> Arc<Slot> {
        if let Some(pending) = self.pending.lock().clone() {
            return pending;
        }
        let main = self.main.clone();
        if main.store.user().is_none() && !self.index.lock().accounts.contains_key(MAIN_ACCOUNT) {
            return main;
        }
        let slot = self.make_slot(self.next_slot_id());
        *self.pending.lock() = Some(slot.clone());
        slot
    }

    /// Why `user`, just logged in to `slot`, cannot stay there: it is
    /// already listed in another slot.
    fn duplicate_of(&self, slot: &str, user: &UserInfo) -> Option<String> {
        if user.account_id.is_empty() {
            return None;
        }
        let store = self.runner.store_name();
        let name = if user.display_name.trim().is_empty() {
            user.account_id.as_str()
        } else {
            user.display_name.as_str()
        };
        for other in self.slots().iter().filter(|s| s.id != slot) {
            if let Some(u) = other.store.user() {
                if u.account_id == user.account_id {
                    return Some(format!("“{name}” is already logged in to {store}."));
                }
            } else if self
                .index
                .lock()
                .accounts
                .get(&other.id)
                .is_some_and(|r| r.account_id == user.account_id)
            {
                return Some(format!(
                    "“{name}” is listed with {store} as logged out. Use Log in on that account \
                     instead, so the games installed with it come back."
                ));
            }
        }
        None
    }
}

/// Extra slot ids found on disk, in order.
fn slot_ids_on_disk(dir: &Path) -> Vec<String> {
    let mut ids: Vec<u32> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse().ok()))
        .collect();
    ids.sort_unstable();
    ids.into_iter().map(|n| n.to_string()).collect()
}

mod store_impl;

#[cfg(test)]
#[path = "accounts_tests.rs"]
mod tests;
