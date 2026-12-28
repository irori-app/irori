//! The contract every store backend implements.
//!
//! A store owns its catalogue, credentials and downloads. The services layer
//! owns everything cross-cutting: the download queue, game statuses, launching
//! and process tracking, playtime, shortcuts and settings. Stores never touch
//! the UI; they report through [`OpContext`] and the [`EventBus`](crate::EventBus).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Result, bail};
use async_trait::async_trait;

use crate::game::{
    Achievement, AchievementGameCandidate, AchievementSummary, ExtraInfo, GameInfo, LaunchOption,
    UserInfo,
};
use crate::install::{
    ExtraFile, InstallInfo, InstallRequest, Outcome, ProgressSink, RemoveArgs, SyncDirection,
    UpdateRequest,
};
use crate::launch::{LaunchPlan, LaunchRequest, PrepareReport, PrepareRequest};
use crate::process::CancellationToken;
use crate::runner::{InstallPlatform, Runner};

/// A store refused the saved login: the token was revoked or ran out, or the
/// account needs attention on the store's website. Logging in again fixes
/// it; retrying does not. Stores return it (anywhere in an `anyhow` chain)
/// so the launcher can ask the user to log in again instead of failing
/// quietly.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct SessionExpired {
    pub runner: Runner,
    /// The store's own explanation, in English.
    pub reason: String,
}

impl SessionExpired {
    pub fn new(runner: Runner, reason: impl Into<String>) -> Self {
        Self {
            runner,
            reason: reason.into(),
        }
    }

    /// The expired login behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&SessionExpired> {
        error.downcast_ref()
    }
}

/// Aurelia rejected an operation because it has no valid Steam session
/// (`"type": "auth_required"` or exit code 77). Separate from
/// [`SessionExpired`] so Irori's own Steam Web/API account state stays
/// independent from Aurelia's CLI session.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct AureliaAuthRequired {
    pub message: String,
    pub hint: Option<String>,
}

impl AureliaAuthRequired {
    pub fn new(message: impl Into<String>, hint: Option<String>) -> Self {
        Self {
            message: message.into(),
            hint,
        }
    }

    /// The Aurelia auth error behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&AureliaAuthRequired> {
        error.downcast_ref()
    }
}

/// Optional Aurelia support is disabled in settings or the `aurelia` CLI binary
/// could not be located on disk. Callers can render a clean "Enable Aurelia"
/// prompt routing to `Stores > Steam` instead of a generic error banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Enable Aurelia in Stores > Steam to use Steam Workshop")]
pub struct AureliaUnavailable;

impl AureliaUnavailable {
    /// Returns `true` when `error` carries [`AureliaUnavailable`] in its chain.
    pub fn is(error: &anyhow::Error) -> bool {
        error.downcast_ref::<Self>().is_some()
    }
}

/// A store wants the user to approve a sign-in on a page of its own before
/// handing out or accepting account tokens (e.g. Microsoft approval or a
/// Battle.net checkpoint). [`Store::login`], refresh, friends, or launch may
/// return it anywhere in an `anyhow` chain.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
#[error("Sign-in approval is required to continue")]
pub struct LoginApproval {
    /// The approval page. It may carry a sign-in token: never log it.
    pub url: String,
}

impl LoginApproval {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    /// The approval behind `error`, if that is what it is.
    pub fn of(error: &anyhow::Error) -> Option<&LoginApproval> {
        error.downcast_ref()
    }
}

impl std::fmt::Debug for LoginApproval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginApproval").finish_non_exhaustive()
    }
}

/// The login slot every store has: its own config and cache directories.
pub const MAIN_ACCOUNT: &str = "main";

/// One account of a store, as the accounts page lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreAccount {
    /// Which login this is: [`MAIN_ACCOUNT`] or a store-chosen id. Pass it
    /// back to [`Store::account_login`] and the other per-account calls.
    pub slot: String,
    pub account_id: String,
    pub display_name: String,
    /// False for an account that logged out while games installed with it
    /// stayed; logging in to it again brings them back.
    pub signed_in: bool,
    /// Games (not DLC) the account owns.
    pub games: usize,
    /// Games installed with this account.
    pub installed: usize,
    /// The store refused the saved login, with its reason.
    pub expired: Option<String>,
}

/// How a store tells that a running game unlocked achievements, so
/// services follow that rather than ask it every few minutes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AchievementSignal {
    /// It doesn't: services ask now and then while the game runs.
    #[default]
    None,
    /// The store emits [`crate::Event::AchievementSignal`] for the game when
    /// it unlocks one (GOG's Galaxy service, which the game reports to).
    Events,
    /// The store's own client writes these files when the game unlocks one
    /// (Steam's stats file); services watch them. A file may not exist yet.
    Files(Vec<PathBuf>),
}

/// How a user logs in to a store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginFlow {
    /// Open `url` in the browser. After signing in, the user copies what the
    /// page shows (an authorization code, a JSON blob or the final redirect URL)
    /// and Irori passes it to [`Store::login`]. The UI also watches the
    /// clipboard and submits a match of `capture` automatically.
    Browser {
        url: String,
        /// Regex with one capture group extracting the secret from pasted text.
        capture: String,
        /// What the user should copy, in plain words.
        instructions: String,
    },
    /// Irori draws the store's own sign-in (Steam: a QR code for the mobile
    /// app, or the password with Steam Guard) and passes its result to
    /// [`Store::login`].
    InApp,
    /// A Microsoft account, signed in the way Windows does it: Microsoft's
    /// page at `url` (`InlineLogin.srf`) in the sign-in window's
    /// CloudExperienceHost mode (`irori-sign-in --microsoft-account`), which
    /// hands the account's `DAProperty` JSON to [`Store::login`]. There is no
    /// browser fallback: the page needs the window's host bridge. `login`
    /// may return [`LoginApproval`] to ask for a second window.
    MicrosoftAccount { url: String },
    /// The store needs no account.
    None,
}

/// Reports from a running operation. Cheap to clone.
#[derive(Clone)]
pub struct OpContext {
    pub progress: ProgressSink,
    pub cancel: CancellationToken,
    /// Update the status detail line ("Installing redistributables").
    pub step: Arc<dyn Fn(&str) + Send + Sync>,
    /// Tool output for this operation is appended here.
    pub log_file: Option<PathBuf>,
    /// Effective settings of the game the operation is for (global defaults
    /// plus its overrides), when the caller knows the game.
    pub settings: Option<Arc<crate::settings::GameSettings>>,
}

impl OpContext {
    pub fn detached() -> Self {
        Self {
            progress: crate::install::ignore_progress(),
            cancel: CancellationToken::new(),
            step: Arc::new(|_| {}),
            log_file: None,
            settings: None,
        }
    }
}

/// Filters for [`Store::install_info`].
#[derive(Debug, Clone, Default)]
pub struct InstallInfoQuery {
    pub branch: Option<String>,
    pub build: Option<String>,
    pub language: Option<String>,
}

/// What a store's own client can be asked to do with one of its games.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAction {
    Install,
    Uninstall,
    Verify,
    /// Show the game in the client.
    Show,
}

/// Icon hint for a store backend in UI surfaces.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum StoreIconHint {
    /// Built-in logo resolved from [`Runner`] (native stores).
    #[default]
    Builtin,
    /// Path to an SVG/PNG icon file on disk (extension stores).
    File(PathBuf),
    /// Named Lucide or store icon identifier.
    Named(String),
}

/// Runtime capability flags describing what a [`Store`] supports.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StoreCapabilities {
    pub manages_installs: bool,
    pub read_only: bool,
    pub has_client: bool,
    pub has_account: bool,
    pub optional_account: bool,
    pub multi_account: bool,
    pub refreshes_offline: bool,
    pub auto_group_copies: bool,
    pub cloud_saves: bool,
    pub executable_picker: bool,
    pub store_prepare: bool,
}

/// Self-describing metadata for a registered [`Store`] backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreDescriptor {
    pub runner: Runner,
    pub display_name: String,
    pub short_name: String,
    pub icon: StoreIconHint,
    pub capabilities: StoreCapabilities,
}

impl StoreDescriptor {
    /// Default descriptor derived from a native [`Runner`] and dynamic store flags.
    pub fn native(
        runner: Runner,
        manages_installs: bool,
        multi_account: bool,
        cloud_saves: bool,
        executable_picker: bool,
    ) -> Self {
        let display_name = runner.store_name().to_string();
        let short_name = runner.short_name().to_string();
        let capabilities = StoreCapabilities {
            manages_installs,
            read_only: runner.is_read_only(),
            has_client: runner.has_client(),
            has_account: runner.has_account(),
            optional_account: runner.has_optional_account(),
            multi_account,
            refreshes_offline: matches!(
                runner,
                Runner::Steam
                    | Runner::Launchers
                    | Runner::Emulation
                    | Runner::Sideload
                    | Runner::Recomp
            ),
            auto_group_copies: !matches!(runner, Runner::Sideload | Runner::Emulation),
            cloud_saves,
            executable_picker,
            store_prepare: runner.has_store_prepare(),
        };
        Self {
            runner,
            display_name,
            short_name,
            icon: StoreIconHint::Builtin,
            capabilities,
        }
    }
}

#[async_trait]
pub trait Store: Send + Sync + 'static {
    fn runner(&self) -> Runner;

    /// Supplied before init for stores with automatic maintenance work.
    /// Explicit refresh stays under the caller's control.
    fn set_activity(&self, _activity: crate::activity::Activity) {}

    /// A store may expose a read-only local activity source. Constructed
    /// off-thread only after an explicit opt-in.
    fn observe_activity(
        &self,
        _options: crate::activity::ObserverOptions,
    ) -> Option<Box<dyn crate::activity::Observer>> {
        None
    }

    /// Self-describing store metadata and capabilities. Native adapters inherit
    /// sensible defaults automatically; dynamic extension stores override this.
    fn descriptor(&self) -> StoreDescriptor {
        StoreDescriptor::native(
            self.runner(),
            self.manages_installs(),
            self.can_add_account(),
            self.supports_cloud_saves(),
            self.supports_executable_picker(),
        )
    }

    /// Whether this store installs, updates, repairs, and removes games itself
    /// right now. Defaults to `self.runner().manages_installs()`, and may
    /// vary dynamically (for example Steam when optional Aurelia support is
    /// enabled and available).
    fn manages_installs(&self) -> bool {
        self.runner().manages_installs()
    }

    /// Load cached catalogue and credentials from disk. No network; must be fast
    /// because it gates the first library render.
    async fn init(&self) -> Result<()>;

    // ---- account -------------------------------------------------------

    /// Logged-in user, if any.
    fn user(&self) -> Option<UserInfo>;

    fn is_logged_in(&self) -> bool {
        self.user().is_some()
    }

    /// Whether optional game auto-login services (e.g. Battle.net) currently
    /// hold an active auto-login token for at least one signed-in account.
    fn auto_login_authorized(&self) -> bool {
        false
    }

    fn login_flow(&self) -> LoginFlow;

    /// Complete login with what the user pasted (code, JSON or redirect URL).
    async fn login(&self, input: &str) -> Result<UserInfo>;

    async fn logout(&self) -> Result<()>;

    /// Disconnect the store completely: log out every account and stop local
    /// background integration without deleting installed game files on disk.
    async fn disconnect(&self) -> Result<()> {
        self.logout().await
    }

    /// Notify the store when its active state changes in settings. Local
    /// stores stop filesystem watchers while inactive and rescan when active.
    async fn set_active(&self, _active: bool) -> Result<()> {
        Ok(())
    }

    /// Product IDs on the signed-in account's store wishlist when supported
    /// (e.g. GOG product IDs). Defaults to empty.
    async fn wishlist_ids(&self) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Every account: the signed-in ones, and signed-out ones that games
    /// installed with them still belong to. Stores with one login list
    /// [`Store::user`].
    fn accounts(&self) -> Vec<StoreAccount> {
        let Some(user) = self.user() else {
            return Vec::new();
        };
        let games = self.games();
        let owned = || games.iter().filter(|g| !g.is_dlc);
        vec![StoreAccount {
            slot: MAIN_ACCOUNT.to_string(),
            account_id: user.account_id,
            display_name: user.display_name,
            signed_in: true,
            games: owned().count(),
            installed: owned().filter(|g| g.is_installed).count(),
            expired: None,
        }]
    }

    /// Whether another account can log in beside the current ones.
    fn can_add_account(&self) -> bool {
        false
    }

    /// How to log in to the account in `slot` again, or to a new account
    /// when `slot` is `None`.
    fn account_login_flow(&self, _slot: Option<&str>) -> LoginFlow {
        self.login_flow()
    }

    /// Complete [`Store::account_login_flow`] with what the user pasted.
    async fn account_login(&self, _slot: Option<&str>, input: &str) -> Result<UserInfo> {
        self.login(input).await
    }

    /// Log out of one account; the others stay.
    async fn account_logout(&self, _slot: &str) -> Result<()> {
        self.logout().await
    }

    /// Re-fetch one account's games.
    async fn refresh_account(&self, _slot: &str, full: bool) -> Result<()> {
        self.refresh(full).await
    }

    /// The account a game belongs to (the one it was installed with, else
    /// the one owning it), when the store has more than one account.
    fn game_account(&self, _app_name: &str) -> Option<UserInfo> {
        None
    }

    /// Account ids of the signed-in accounts owning each game, by app name,
    /// in account order. Empty unless more than one account is signed in.
    fn game_owners(&self) -> std::collections::HashMap<String, Vec<String>> {
        std::collections::HashMap::new()
    }

    // ---- catalogue -----------------------------------------------------

    /// Re-fetch the owned games. `full` also refreshes per-game metadata that
    /// is otherwise cached.
    async fn refresh(&self, full: bool) -> Result<()>;

    /// Re-read local installation state from disk without hitting the network
    /// (for example after returning from an external client such as Steam).
    /// Returns `Ok(true)` when the store's library changed.
    async fn rescan_local(&self) -> Result<bool> {
        Ok(false)
    }

    /// All library entries (DLCs included, flagged with `is_dlc`).
    fn games(&self) -> Vec<Arc<GameInfo>>;

    fn game(&self, app_name: &str) -> Option<Arc<GameInfo>>;

    /// Public `https://` artwork URL for `app_name`, for external services
    /// such as Discord Rich Presence that cannot read local `file://` files.
    /// Defaults to the first `https://` art field on the store's own entry so
    /// user local-file overrides still fall back to the store's remote art.
    fn remote_cover_url(&self, app_name: &str) -> Option<String> {
        let game = self.game(app_name)?;
        [
            game.art_square.as_deref(),
            game.art_cover.as_deref(),
            game.art_icon.as_deref(),
            game.art_wide.as_deref(),
        ]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|u| u.starts_with("https://"))
        .map(str::to_string)
    }

    /// Store page details (description, requirements, changelog).
    async fn extra_info(&self, app_name: &str) -> Result<ExtraInfo>;

    /// Forget cached on-demand extra metadata/media for `app_name` (such as
    /// Libretro probed media) when the user refreshes details or changes match.
    async fn forget_extra_cache(&self, _app_name: &str) {}

    /// Sizes and options for the install dialog.
    async fn install_info(
        &self,
        app_name: &str,
        platform: InstallPlatform,
        query: &InstallInfoQuery,
    ) -> Result<InstallInfo>;

    /// App names of installed games with an update available.
    async fn updatable_games(&self) -> Result<Vec<String>>;

    // ---- install lifecycle ---------------------------------------------

    async fn install(
        &self,
        app_name: &str,
        request: &InstallRequest,
        ctx: OpContext,
    ) -> Result<Outcome>;

    async fn update(
        &self,
        app_name: &str,
        request: &UpdateRequest,
        ctx: OpContext,
    ) -> Result<Outcome>;

    /// Verify files and redownload broken ones.
    async fn repair(&self, app_name: &str, ctx: OpContext) -> Result<Outcome>;

    async fn uninstall(&self, app_name: &str, args: RemoveArgs) -> Result<()>;

    /// Register an existing installation found at `path`.
    async fn import(&self, app_name: &str, path: &Path, platform: InstallPlatform) -> Result<()>;

    /// Record that the game's files now live at `path` (the services layer
    /// moves the files).
    async fn set_install_path(&self, app_name: &str, path: &Path) -> Result<()>;

    /// Forget an install without touching files (for installs whose files vanished).
    async fn forget_install(&self, app_name: &str) -> Result<()> {
        self.uninstall(
            app_name,
            RemoveArgs {
                delete_files: false,
                ..Default::default()
            },
        )
        .await
    }

    /// Keep an installed game at its current build: no update checks and no
    /// update prompt at launch (GOG rollback, Epic and ZOOM version pins).
    async fn set_version_pinned(&self, _app_name: &str, _pinned: bool) -> Result<()> {
        Ok(())
    }

    /// Whether this store supports choosing or re-detecting the game's
    /// executable through the shared executable picker (stores without a
    /// mandatory manifest: itch.io, ZOOM, Recomp, Sideload).
    fn supports_executable_picker(&self) -> bool {
        false
    }

    /// Ranked runnable executable candidates inside an installed game's folder.
    /// Blocking filesystem scans run off the async runtime.
    async fn executable_candidates(
        &self,
        _app_name: &str,
    ) -> Result<Vec<crate::ExecutableCandidate>> {
        Ok(Vec::new())
    }

    /// Set the executable to launch for an installed game (`Some(path)`), or
    /// reset to automatic detection (`None`).
    async fn set_executable(&self, _app_name: &str, _executable: Option<String>) -> Result<()> {
        bail!(
            "{} manages its own game executable",
            self.runner().store_name()
        )
    }

    /// For stores whose own client installs their games
    /// ([`Runner::manages_installs`] is false): ask that client to do
    /// `action` for `app_name`. The client shows its own window; the library
    /// follows once the client's files change.
    async fn client_action(&self, _app_name: &str, _action: ClientAction) -> Result<()> {
        bail!(
            "{} has no client to hand this to",
            self.runner().store_name()
        )
    }

    /// Ask a store's Windows bottle client (such as a configured macOS Windows
    /// Steam bottle) to install `app_name` regardless of native platform
    /// support.
    async fn install_in_bottle(&self, _app_name: &str) -> Result<()> {
        bail!("Not supported")
    }

    /// Whether the installed files are present (e.g. external drive mounted).
    async fn is_available(&self, app_name: &str) -> bool {
        self.game(app_name)
            .and_then(|g| g.install_path())
            .is_some_and(|p| p.exists())
    }

    // ---- cloud saves ---------------------------------------------------

    fn supports_cloud_saves(&self) -> bool {
        false
    }

    /// Resolve the default save location (expanding store variables inside the prefix).
    async fn default_save_path(&self, _app_name: &str, _prefix: Option<&Path>) -> Result<String> {
        bail!("cloud saves are not supported by this store")
    }

    async fn sync_saves(
        &self,
        _app_name: &str,
        _direction: SyncDirection,
        _save_path: &str,
        _ctx: OpContext,
    ) -> Result<String> {
        bail!("cloud saves are not supported by this store")
    }

    // ---- launching -----------------------------------------------------

    /// Whether the store still has un-run first-launch preparation for
    /// `app_name` in `prefix` (or on the host when `prefix` is `None`).
    /// Must stay local and fast (no network or subprocesses).
    async fn needs_prepare(&self, _app_name: &str, _prefix: Option<&Path>) -> bool {
        false
    }

    /// Download store-level runtime dependencies needed for offline first
    /// launch (such as GOG redistributables or the Amazon Games SDK) during
    /// an explicit `install` or `update`.
    async fn prefetch_dependencies(&self, _app_name: &str, _ctx: OpContext) -> Result<()> {
        Ok(())
    }

    /// Run store-specific first-launch preparation (redistributables, setup
    /// scripts, overlays) without starting the game.
    async fn prepare(
        &self,
        _app_name: &str,
        _request: &PrepareRequest,
        _ctx: OpContext,
    ) -> Result<PrepareReport> {
        Ok(PrepareReport::default())
    }

    async fn launch_options(&self, _app_name: &str) -> Result<Vec<LaunchOption>> {
        Ok(Vec::new())
    }

    /// Whether launching `app_name` with `settings` delegates execution to an
    /// external store client (such as GOG Galaxy on Windows) rather than
    /// running the game's executable directly. Callers skip Irori's own cloud
    /// save sync and direct-command previews for delegated launches.
    async fn delegates_launch(
        &self,
        _app_name: &str,
        _settings: &crate::GameSettings,
        _offline: bool,
    ) -> bool {
        false
    }

    /// Whether an external store client capable of launching `app_name` is
    /// currently available on this host (used by crash diagnostics to offer
    /// switching from direct launch to client handoff).
    async fn can_delegate_launch(&self, _app_name: &str) -> bool {
        false
    }

    /// Build the command that starts the game. May perform store-specific
    /// preparation (redistributables, overlays, version checks) first.
    async fn launch(
        &self,
        app_name: &str,
        request: &LaunchRequest,
        ctx: OpContext,
    ) -> Result<LaunchPlan>;

    /// Called after the game process exits (playtime upload, presence…).
    async fn after_exit(&self, _app_name: &str, _played_secs: u64) -> Result<()> {
        Ok(())
    }

    /// The game's achievements in `language`, with the player's unlocks.
    /// Stores may answer from a short-lived cache; empty for games without
    /// achievements or stores without them.
    async fn achievements(&self, _app_name: &str, _language: &str) -> Result<Vec<Achievement>> {
        Ok(Vec::new())
    }

    /// Optional batch achievement summaries for `app_names` in one (or
    /// paginated) request, avoiding N per-game [`Store::achievements`] calls
    /// during library scans. Returning an entry for an app marks it handled by
    /// the batch scan; omitted apps fall back to [`Store::achievements`].
    async fn achievement_summaries(
        &self,
        _app_names: &[String],
    ) -> Result<std::collections::HashMap<String, AchievementSummary>> {
        Ok(std::collections::HashMap::new())
    }

    /// Search cached achievement game catalogs (e.g., RetroAchievements console
    /// game lists) by `system` and `query` for 1-click manual linking.
    async fn search_achievement_games(
        &self,
        _system: &str,
        _query: &str,
    ) -> Vec<AchievementGameCandidate> {
        Vec::new()
    }

    /// Forget cached achievement answers of a game, so the next
    /// [`Store::achievements`] asks the store (after a session, when
    /// unlocks are likely).
    async fn forget_achievements(&self, _app_name: &str) {}

    /// How the store tells that `app_name`, running now, unlocked
    /// achievements. Asked once when a session starts.
    async fn achievement_signal(&self, _app_name: &str) -> AchievementSignal {
        AchievementSignal::None
    }

    /// Whole minutes played per app name as the store itself recorded them
    /// (its own launcher's sessions included). Empty for stores that keep no
    /// playtime or when syncing it is off.
    async fn remote_playtime(&self) -> Result<std::collections::HashMap<String, u64>> {
        Ok(std::collections::HashMap::new())
    }

    /// When the store last saw each game played (RFC 3339), by app name,
    /// for stores whose account keeps it (sessions outside Irori included).
    /// Services keep the later of this and Irori's own last session.
    async fn remote_last_played(&self) -> Result<std::collections::HashMap<String, String>> {
        Ok(std::collections::HashMap::new())
    }

    /// Number of times `app_name` was played according to the store (e.g.
    /// PlayStation Network's `playCount`), or `None` when not tracked.
    fn remote_play_count(&self, _app_name: &str) -> Option<u32> {
        None
    }

    /// Files offered beside the game: offline installers, patches and
    /// goodies. Empty for stores without any.
    async fn extras(&self, _app_name: &str) -> Result<Vec<ExtraFile>> {
        Ok(Vec::new())
    }

    /// Where to download an extra file from right now (addresses expire),
    /// and the file name to save it under.
    async fn extra_url(&self, _app_name: &str, _file: &ExtraFile) -> Result<(String, String)> {
        anyhow::bail!("this store offers no extra files")
    }
}

pub type DynStore = Arc<dyn Store>;

/// Read access to current application settings, handed to stores at
/// construction (worker counts, speed limits, install paths).
pub type SettingsFn = Arc<dyn Fn() -> Arc<crate::settings::AppSettings> + Send + Sync>;

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
