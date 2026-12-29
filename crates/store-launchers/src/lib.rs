//! Official third-party launchers ([`Runner::Launchers`]): Battle.net, the
//! EA app, Ubisoft Connect and the Rockstar Games Launcher, plus the games
//! of the Xbox app and the Microsoft Store on Windows.
//!
//! Irori never handles these launchers' accounts. It sets each launcher up
//! once (a prefix of its own with a Wine build the user picks, and the
//! vendor's official installer; on Windows the installer runs natively), and
//! lists the games the launcher installed by reading its local data
//! (`irori-launchers-data`). Games start through the launcher (its URI or
//! flags); the launcher installs, updates and removes them, so Irori doesn't.
//!
//! A launcher can also be adopted from a prefix the user already has, closed
//! (everything in its prefix stops), and removed from Irori, which forgets it
//! and leaves its prefix and games on disk.
//!
//! Xbox app games (PC Game Pass, Microsoft Store) need no setup: on Windows
//! the installed game packages are found by themselves
//! (`irori_launchers_data::xbox`), start through the shell, and are followed
//! by their processes. Elsewhere there are none.
//!
//! An optional Xbox (Microsoft) account (`xbox_account`) adds the
//! account's minutes played, last played times, achievements and store art
//! to those games, and lists the PC games it played that aren't installed.
//! It is the store's [`irori_core::Store::login`]; the store itself needs none.
//!
//! Everything is behind `iroriThirdPartyLaunchers`: while it is off the store
//! lists nothing.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use anyhow::{Context as _, Result};
use irori_core::process;
use irori_core::{
    Event, EventBus, GameInfo, Notice, NoticeLevel, Paths, Runner, SessionExpired, SettingsFn,
    WineInstallation, json_store,
};
use irori_launchers_data::xbox::{self, XboxGame};
use irori_launchers_data::{InstalledGame, Launcher, OwnedGame, SignIn};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use xbox_account::XboxAccount;

mod scan;
mod setup;
mod store_impl;
mod watch;
mod xbox_account;
mod xbox_friends;

/// Online states of [`XboxFriend`]s.
pub use irori_xbox_api::OnlineState as XboxOnlineState;
pub use xbox_account::{
    AccountTitle as XboxAccountTitle, CLIENT_ID_VAR as XBOX_CLIENT_ID_VAR, XBOX_CLIENT_ID,
    XboxAccountStatus,
};
pub use xbox_friends::{XboxFriend, XboxFriends};

pub use irori_launchers_data::Launcher as LauncherKind;
pub use irori_launchers_data::SignIn as LauncherSignIn;
pub use irori_launchers_data::xbox::DISPLAY_NAME as XBOX_APP;

/// Whether `app_name` is an Xbox app game's.
pub fn is_xbox_game(app_name: &str) -> bool {
    app_name
        .strip_prefix(xbox::ID)
        .is_some_and(|rest| rest.starts_with(':'))
}

/// Whether `app_name` belongs to Battle.net (`battlenet:<id>`).
pub fn is_battlenet_game(app_name: &str) -> bool {
    app_name
        .strip_prefix(Launcher::BattleNet.id())
        .is_some_and(|rest| rest.starts_with(':'))
}

pub(crate) const MANAGED_BY_LAUNCHER: &str =
    "This game belongs to its launcher; install, update and remove it there";

/// Steam's fixed art addresses, used for the Rockstar titles Irori knows.
pub(crate) const STEAM_CDN: &str = "https://cdn.cloudflare.steamstatic.com/steam/apps";
/// How often a running installer is checked for the launcher's program.
pub(crate) const INSTALL_POLL: Duration = Duration::from_secs(2);

/// A launcher Irori set up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// The launcher's own Wine prefix (empty on Windows).
    pub prefix: PathBuf,
    /// The Wine build it runs with (unset on Windows).
    #[serde(default)]
    pub wine: WineInstallation,
    /// RFC 3339.
    #[serde(default)]
    pub set_up_at: String,
    /// The launcher's own settings, laid over the game defaults as a
    /// game's sparse overrides are (environment variables so far).
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub settings: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct StateFile {
    setups: BTreeMap<Launcher, Setup>,
}

#[derive(Default)]
pub(crate) struct State {
    setups: BTreeMap<Launcher, Setup>,
    found: Vec<InstalledGame>,
    /// Owned games read from local launcher caches (e.g. Ubisoft Connect).
    owned: Vec<OwnedGame>,
    games: Vec<Arc<GameInfo>>,
    sign_in: BTreeMap<Launcher, SignIn>,
    warnings: Vec<String>,
    xbox: Vec<XboxGame>,
    xbox_app: bool,
    /// Xbox games' sizes in bytes, by package folder and version.
    sizes: HashMap<(PathBuf, Option<String>), u64>,
    /// PC games the Xbox account played.
    account: Vec<xbox_account::AccountTitle>,
}

/// What the launchers page shows for the Xbox app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XboxStatus {
    /// Xbox games can be listed here: Windows only.
    pub supported: bool,
    /// The Xbox app is installed.
    pub app_installed: bool,
    /// Games found.
    pub games: usize,
}

/// What the launchers page shows for one launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LauncherStatus {
    pub launcher: Launcher,
    pub setup: Option<Setup>,
    /// The launcher's program exists.
    pub installed: bool,
    /// Games found for it.
    pub games: usize,
    /// Whether someone is signed in to it, as of the last scan.
    pub sign_in: SignIn,
}

pub struct LaunchersStore {
    bus: EventBus,
    settings: SettingsFn,
    state_file: PathBuf,
    downloads: PathBuf,
    /// Installers' output.
    logs: PathBuf,
    state: RwLock<State>,
    /// One setup or scan at a time.
    busy: tokio::sync::Mutex<()>,
    xbox_account: XboxAccount,
    /// The account's expiry was announced.
    expiry_told: std::sync::atomic::AtomicBool,
    /// Watches local launcher state files/folders for installs, removals and logins.
    watcher: Mutex<Option<(watch::WatchMap, irori_core::fs_watch::WatchGuard)>>,
    runtime: Mutex<Option<tokio::runtime::Handle>>,
    me: Weak<Self>,
}

impl LaunchersStore {
    pub fn new(bus: EventBus, settings: SettingsFn) -> Arc<Self> {
        let paths = Paths::get();
        let (config, cache) = (
            paths.store_config_dir(&Runner::Launchers),
            paths.store_cache_dir(&Runner::Launchers),
        );
        let xbox = XboxAccount::new(&config, &cache, Default::default());
        Self::build(bus, settings, config, cache, paths.logs_dir(), xbox)
    }

    /// A store keeping its files in the given folders (tests).
    pub fn with_dirs(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
    ) -> Arc<Self> {
        let logs = cache_dir.join("logs");
        let xbox = XboxAccount::new(&config_dir, &cache_dir, Default::default());
        Self::build(bus, settings, config_dir, cache_dir, logs, xbox)
    }

    /// A store keeping its files in the given folders whose Xbox account
    /// talks to `endpoints` (tests).
    pub fn with_xbox_endpoints(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
        endpoints: irori_xbox_api::Endpoints,
    ) -> Arc<Self> {
        let logs = cache_dir.join("logs");
        let client = irori_xbox_api::Client::with_endpoints("test-client", endpoints).ok();
        let xbox = XboxAccount::with_client(&config_dir, &cache_dir, client);
        Self::build(bus, settings, config_dir, cache_dir, logs, xbox)
    }

    fn build(
        bus: EventBus,
        settings: SettingsFn,
        config_dir: PathBuf,
        cache_dir: PathBuf,
        logs: PathBuf,
        xbox_account: XboxAccount,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            bus,
            settings,
            state_file: config_dir.join("launchers.json"),
            downloads: cache_dir.join("installers"),
            logs,
            state: RwLock::new(State::default()),
            busy: tokio::sync::Mutex::new(()),
            xbox_account,
            expiry_told: Default::default(),
            watcher: Mutex::new(None),
            runtime: Mutex::new(None),
            me: me.clone(),
        })
    }

    fn enabled(&self) -> bool {
        (self.settings)().third_party_launchers
    }

    /// Where a launcher's prefix goes: beside the other prefixes.
    pub fn default_prefix(&self, launcher: Launcher) -> PathBuf {
        (self.settings)()
            .wine_prefixes_root()
            .join(launcher.display_name())
    }

    /// Every launcher with its setup and game count.
    pub fn statuses(&self) -> Vec<LauncherStatus> {
        let s = self.state.read();
        Launcher::ALL
            .into_iter()
            .map(|launcher| {
                let setup = s.setups.get(&launcher).cloned();
                let mut ids: HashSet<&str> = s
                    .found
                    .iter()
                    .filter(|g| g.launcher == launcher)
                    .map(|g| g.id.as_str())
                    .collect();
                ids.extend(
                    s.owned
                        .iter()
                        .filter(|g| g.launcher == launcher)
                        .map(|g| g.id.as_str()),
                );
                LauncherStatus {
                    launcher,
                    installed: launcher_program(launcher, setup.as_ref())
                        .is_some_and(|p| p.exists()),
                    games: ids.len(),
                    sign_in: s.sign_in.get(&launcher).copied().unwrap_or_default(),
                    setup,
                }
            })
            .collect()
    }

    /// Whether Xbox games can be listed, and what the last scan found.
    pub fn xbox_status(&self) -> XboxStatus {
        let s = self.state.read();
        XboxStatus {
            supported: cfg!(windows),
            app_installed: s.xbox_app,
            games: s.xbox.len(),
        }
    }

    /// The Xbox account: whether Irori can sign in, who is signed in, and
    /// what it found.
    pub fn xbox_account_status(&self) -> XboxAccountStatus {
        self.xbox_account.status()
    }

    /// Whether an Xbox account is signed in, so its friends can be read.
    pub fn has_xbox_account(&self) -> bool {
        self.xbox_account.user().is_some()
    }

    /// The Xbox user ID and the current sign-in generation, if usable.
    pub fn xbox_friends_identity(&self) -> Option<(String, u64)> {
        self.xbox_account.friends_identity()
    }

    /// The Xbox account's friends, with what they play; `None` while
    /// signed out. A list read in the last minute is reused unless `force`.
    pub async fn xbox_friends(&self, force: bool) -> Result<Option<XboxFriends>> {
        let language = (self.settings)().ui_language.clone();
        self.xbox_account.friends(force, &language).await
    }

    /// Fetch the Xbox account's titles again and show them. A refused
    /// sign-in is announced once and fails with [`SessionExpired`].
    pub(crate) async fn refresh_xbox(&self, full: bool) -> Result<()> {
        let language = (self.settings)().ui_language.clone();
        match self.xbox_account.refresh(full, &language).await {
            Ok(changed) => {
                if changed {
                    self.show_account_titles();
                }
                Ok(())
            }
            Err(e) => {
                if let Some(expired) = SessionExpired::of(&e)
                    && !self
                        .expiry_told
                        .swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    self.bus.emit(Event::AccountChanged(Runner::Launchers));
                    self.bus.notice(
                        Notice::new(NoticeLevel::Warning, "Sign in to Xbox again")
                            .message(expired.reason.clone())
                            .keys(
                                "shell.notice.login_expired",
                                Some("shell.notice.xbox_login_expired_message"),
                                &[("store", "Xbox")],
                            ),
                    );
                }
                Err(e)
            }
        }
    }

    /// Rebuild the library with the account's titles as last fetched.
    pub(crate) fn show_account_titles(&self) {
        {
            let mut s = self.state.write();
            s.account = self.xbox_account.titles();
            s.games = library(&s);
        }
        self.bus.emit(Event::LibraryChanged(Runner::Launchers));
    }

    /// Start the Xbox app (Windows), to sign in or install games there.
    pub async fn open_xbox_app(&self) -> Result<()> {
        anyhow::ensure!(cfg!(windows), "The Xbox app runs only on Windows");
        process::spawn(
            &shell_open(&format!("shell:AppsFolder\\{}", xbox::XBOX_APP_AUMID)),
            None,
        )?;
        Ok(())
    }

    /// Files Irori couldn't read during the last scan.
    pub fn warnings(&self) -> Vec<String> {
        self.state.read().warnings.clone()
    }

    pub(crate) async fn save(&self) -> Result<()> {
        let file = StateFile {
            setups: self.state.read().setups.clone(),
        };
        let path = self.state_file.clone();
        irori_core::task::spawn_blocking(move || json_store::write(&path, &file))
            .await
            .context("saving stopped")?
            .context("Could not save the launchers")
    }

    pub(crate) fn xbox_game(&self, app_name: &str) -> Option<XboxGame> {
        if !is_xbox_game(app_name) {
            return None;
        }
        self.state
            .read()
            .xbox
            .iter()
            .find(|g| g.app_name() == app_name)
            .cloned()
    }
}

#[cfg(not(test))]
use scan::library;
#[cfg(test)]
use scan::{game_info, library, xbox_game_info};
#[cfg(test)]
use setup::{VARIABLES, game_settings, installer_argv, windows_root, wine_context};
pub(crate) use setup::{launcher_program, wine_root};
use store_impl::shell_open;

#[cfg(test)]
mod tests;
