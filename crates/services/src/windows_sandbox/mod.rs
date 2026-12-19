//! Windows game sandbox using a restricted local user account (`irori-sandbox`).
//!
//! Modelled after itch.io's Windows sandbox:
//!
//! * 100% opt-in (off by default, zero UAC prompts until the user enables or
//!   runs a sandboxed game or explicitly clicks "Set up Windows sandbox").
//! * One-time setup runs an elevated helper (`irori --sandbox-helper provision`)
//!   that creates the non-administrator local user `irori-sandbox`, hides it
//!   from the Windows sign-in screen via
//!   `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon\SpecialAccounts\UserList`,
//!   and sets a cryptographically random 32-byte password handed over a
//!   single-instance local named pipe (never via CLI arguments or logs) and
//!   stored strictly in `irori-secrets`.
//! * Before each sandboxed launch, Irori pre-checks existing DACLs and grants
//!   scoped Modify ACLs to `irori-sandbox` only on the validated game folder
//!   and isolated `sandbox_home` (guarded by `irori_core::fs_guard`). When
//!   `noNetwork = true`, Irori installs SID-scoped WFP filters across all 4 ALE
//!   IPv4/IPv6 layers (`AUTH_CONNECT` and `AUTH_RECV_ACCEPT`), tracking state
//!   unprivileged in `state/sandbox-firewall.json` so `FirewallMode::Persistent`
//!   requires zero UAC prompts on repeat launches and exits.
//! * Games spawn via `CreateProcessWithLogonW` (`LOGON_WITH_PROFILE`) inside a
//!   Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) bound to an I/O
//!   completion port (`JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`) with sensitive
//!   environment variables stripped, so child processes terminate cleanly on
//!   exit or Stop.

mod config;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;
mod windows_acl;
mod windows_firewall;
#[cfg(windows)]
mod windows_spawn;

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{
    Event, FirewallMode, GameId, Paths, SandboxProblem, SandboxSettings, SandboxUnavailable,
    json_store,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub use config::{
    FIREWALL_RULE_PREFIX, HELPER_FLAG, HelperAction, PIPE_PREFIX, SANDBOX_USERNAME,
    SandboxCredentials, credentials_path, encode_environment_block, firewall_rule_name,
    generate_password, load_credentials_at, parse_helper_args, remove_credentials_at, sandbox_env,
    save_credentials_at, valid_firewall_rule, valid_pipe_name, validate_firewall_exe,
    validate_grant_path, windows_command_line,
};
#[cfg(windows)]
pub use windows::helper_main;
#[cfg(windows)]
pub use windows_spawn::SandboxedChild;

/// Persisted Windows sandbox firewall state in `<data>/state/sandbox-firewall.json`.
///
/// Allows `Persistent` mode to skip UAC prompts on repeat `noNetwork = true`
/// launches and exits, tracks which games requested blocking, and keeps any
/// legacy `IroriSandbox-*` `netsh` rule names until cleaned up.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FirewallJournal {
    #[serde(alias = "sid_blocked")]
    pub sid_blocked: bool,
    #[serde(alias = "blocked_games")]
    pub blocked_games: BTreeSet<String>,
    pub mode: FirewallMode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<FirewallEntry>,
}

/// Legacy `netsh` firewall journal entry kept for migration cleanup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FirewallEntry {
    pub rule: String,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub since: u64,
}

static JOURNAL: Mutex<()> = Mutex::new(());

pub(super) fn read_firewall_journal(path: &Path) -> FirewallJournal {
    let _lock = JOURNAL.lock();
    json_store::read_or_default(path)
}

pub(super) fn update_firewall_journal(
    path: &Path,
    f: impl FnOnce(&mut FirewallJournal),
) -> Result<()> {
    let _lock = JOURNAL.lock();
    let mut journal: FirewallJournal = json_store::read_or_default(path);
    f(&mut journal);
    json_store::write(path, &journal).context("Could not save sandbox firewall journal")
}

pub(super) fn valid_legacy_rules(journal: &FirewallJournal) -> Vec<String> {
    let mut out: Vec<String> = journal
        .rules
        .iter()
        .map(|e| e.rule.clone())
        .filter(|r| valid_firewall_rule(r))
        .collect();
    out.sort();
    out.dedup();
    out.truncate(config::MAX_TEARDOWN_RULES);
    out
}

/// Current provisioning status of the Windows sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxStatus {
    /// Local user `irori-sandbox` exists and stored credentials are present.
    Ready,
    /// Local user `irori-sandbox` has not been created yet.
    NotProvisioned,
    /// Local user `irori-sandbox` exists, but credentials in `irori-secrets`
    /// are missing or unreadable.
    CredentialsMissing,
    /// Host is not Windows.
    Unsupported,
}

/// Settings-change trigger dispatched asynchronously to reconcile WFP state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FirewallCleanupAction {
    GameDisabled { game_key: String },
    ModeOrGlobalChanged { new_mode: FirewallMode },
}

pub(crate) fn firewall_journal_path() -> PathBuf {
    Paths::get().state_dir().join("sandbox-firewall.json")
}

/// OS operations behind the Windows sandbox, abstracted for offline testing.
pub trait SandboxSystem: Send + Sync {
    /// Whether the `irori-sandbox` local account exists (read-only, never UAC).
    fn account_exists(&self) -> Result<bool>;
    /// Provision or update `irori-sandbox` with `password` via elevated helper.
    fn provision(&self, password: &str) -> Result<()>;
    /// Grant scoped Modify ACLs to `irori-sandbox` on `paths`.
    fn grant(&self, paths: &[PathBuf]) -> Result<()>;
    /// Install SID-scoped WFP block filters for `irori-sandbox` and clear any
    /// legacy `IroriSandbox-*` netsh rules.
    fn firewall_block(&self, persistent: bool, legacy_rules: &[String]) -> Result<()>;
    /// Remove Irori's SID-scoped WFP filters and any legacy `IroriSandbox-*`
    /// netsh rules.
    fn firewall_clear(&self, legacy_rules: &[String]) -> Result<()>;
    /// Remove `irori-sandbox`, sign-in hiding registry value, WFP filters, and
    /// any legacy `rules`.
    fn teardown(&self, rules: &[String]) -> Result<()>;
}

/// Active OS implementation on Windows, `None` elsewhere.
pub fn system() -> Option<Arc<dyn SandboxSystem>> {
    #[cfg(windows)]
    {
        Some(Arc::new(windows::SystemSandbox))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Handle to the Win32 Job Object owning a sandboxed game process tree.
#[derive(Clone, Default)]
pub struct SandboxJob {
    #[cfg(windows)]
    pub(in crate::windows_sandbox) inner: Option<Arc<windows::OwnedHandle>>,
}

impl fmt::Debug for SandboxJob {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SandboxJob")
    }
}

impl SandboxJob {
    /// Terminate the job object and all descendant processes cleanly.
    pub fn terminate(&self) {
        #[cfg(windows)]
        if let Some(job) = &self.inner {
            windows_spawn::terminate_job(job);
        }
    }
}

/// Active Windows sandbox firewall guard. In `Temporary` mode, removes the
/// SID-scoped WFP filters in [`SandboxFirewallGuard::end`] and automatically
/// on [`Drop`] when no other `noNetwork = true` game remains. In `Persistent`
/// mode, leaves the filters intact with zero UAC on exit.
pub struct SandboxFirewallGuard {
    system: Option<Arc<dyn SandboxSystem>>,
    game_key: String,
    journal: PathBuf,
}

impl SandboxFirewallGuard {
    /// Release the firewall guard according to the active [`FirewallMode`].
    pub fn end(mut self) -> Result<()> {
        self.release()
    }

    fn release(&mut self) -> Result<()> {
        let Some(sys) = self.system.take() else {
            return Ok(());
        };
        windows_firewall::release_firewall_on_exit(&*sys, &self.journal, &self.game_key)
    }
}

impl Drop for SandboxFirewallGuard {
    fn drop(&mut self) {
        if self.system.is_none() {
            return;
        }
        let mut this = SandboxFirewallGuard {
            system: self.system.take(),
            game_key: std::mem::take(&mut self.game_key),
            journal: std::mem::take(&mut self.journal),
        };
        std::thread::spawn(move || {
            if let Err(e) = this.release() {
                tracing::warn!("sandbox firewall cleanup: {e:#}");
            }
        });
    }
}

/// Prepared state ready to spawn a game inside the Windows sandbox.
pub struct PreparedWindowsSandbox {
    pub firewall: Option<SandboxFirewallGuard>,
    pub sandbox_home: PathBuf,
    pub settings: SandboxSettings,
    pub credentials: SandboxCredentials,
    pub note: String,
}

/// Inspect sandbox status without elevating.
pub fn query_status(sys: &dyn SandboxSystem, creds_path: &Path) -> SandboxStatus {
    match sys.account_exists() {
        Ok(true) => match load_credentials_at(creds_path) {
            Ok(Some(c)) if !c.password.is_empty() => SandboxStatus::Ready,
            _ => SandboxStatus::CredentialsMissing,
        },
        Ok(false) => SandboxStatus::NotProvisioned,
        Err(e) => {
            tracing::warn!("checking Windows sandbox status: {e:#}");
            SandboxStatus::NotProvisioned
        }
    }
}

/// Provision `irori-sandbox` and store its random password in `irori-secrets`.
pub fn provision_account(sys: &dyn SandboxSystem, creds_path: &Path) -> Result<()> {
    let mut password = generate_password();
    let result = (|| {
        sys.provision(&password)?;
        save_credentials_at(creds_path, &password)?;
        Ok(())
    })();
    config::zeroize_string(&mut password);
    result
}

/// Remove `irori-sandbox`, sign-in hiding registry value, WFP firewall filters,
/// legacy netsh rules, and stored credentials.
pub fn teardown_account(
    sys: &dyn SandboxSystem,
    creds_path: &Path,
    journal_path: &Path,
) -> Result<()> {
    let rules = valid_legacy_rules(&read_firewall_journal(journal_path));
    sys.teardown(&rules)?;
    remove_credentials_at(creds_path)?;
    if journal_path.exists() {
        update_firewall_journal(journal_path, |j| {
            j.sid_blocked = false;
            j.blocked_games.clear();
            j.rules.clear();
        })?;
    }
    Ok(())
}

/// Recover temporary WFP filters or legacy `netsh` rules left behind by a crash.
pub fn recover_firewall_rules(sys: &dyn SandboxSystem, journal_path: &Path) -> Result<()> {
    windows_firewall::recover_firewall_state(sys, journal_path)
}

/// Validate status, create isolated sandbox home folders, grant scoped ACLs,
/// and configure SID-scoped WFP firewall isolation according to `firewall_mode`.
#[allow(
    clippy::too_many_arguments,
    reason = "internal helper takes explicit parameters matching its call site"
)]
pub fn prepare_launch(
    sys: &Arc<dyn SandboxSystem>,
    creds_path: &Path,
    journal_path: &Path,
    id: &GameId,
    install_dir: Option<&Path>,
    sandbox_home: PathBuf,
    settings: SandboxSettings,
    firewall_mode: FirewallMode,
    active_no_network_game: Option<&str>,
    home: Option<&Path>,
    protected: &[PathBuf],
) -> Result<PreparedWindowsSandbox> {
    let unavailable = |problem| anyhow::Error::from(SandboxUnavailable { problem });
    match query_status(&**sys, creds_path) {
        SandboxStatus::Ready => {}
        SandboxStatus::NotProvisioned => return Err(unavailable(SandboxProblem::NotProvisioned)),
        SandboxStatus::CredentialsMissing => {
            return Err(unavailable(SandboxProblem::CredentialsMissing));
        }
        SandboxStatus::Unsupported => return Err(unavailable(SandboxProblem::Unsupported)),
    }
    let Some(credentials) = load_credentials_at(creds_path)? else {
        return Err(unavailable(SandboxProblem::CredentialsMissing));
    };

    for sub in [
        sandbox_home.clone(),
        sandbox_home.join("AppData").join("Roaming"),
        sandbox_home.join("AppData").join("Local"),
        sandbox_home.join("AppData").join("LocalLow"),
        sandbox_home.join("Documents"),
        sandbox_home.join("Saved Games"),
        sandbox_home.join("Temp"),
    ] {
        std::fs::create_dir_all(&sub)
            .with_context(|| format!("Could not create {}", sub.display()))?;
    }

    let mut grant_targets = Vec::new();
    if let Some(dir) = install_dir
        && dir.is_dir()
    {
        grant_targets.push(validate_grant_path(dir, home, protected)?);
    }
    grant_targets.push(validate_grant_path(&sandbox_home, home, protected)?);
    grant_targets.sort();
    grant_targets.dedup();
    if let Err(e) = sys.grant(&grant_targets) {
        return Err(unavailable(SandboxProblem::ProvisionFailed {
            detail: format!("{e:#}"),
        }));
    }

    let guard_needed = windows_firewall::prepare_firewall_for_launch(
        &**sys,
        journal_path,
        id,
        settings.no_network,
        firewall_mode,
        active_no_network_game,
    )?;
    let firewall = guard_needed.then(|| SandboxFirewallGuard {
        system: Some(Arc::clone(sys)),
        game_key: id.key(),
        journal: journal_path.to_path_buf(),
    });

    let fw_note = if settings.no_network {
        match firewall_mode {
            FirewallMode::Persistent => ", WFP network block active (persistent)",
            FirewallMode::Temporary => ", WFP network block active (temporary)",
        }
    } else {
        ""
    };
    let note = format!(
        "Windows sandbox prepared for {SANDBOX_USERNAME} (scoped ACLs on {} folder(s){fw_note}).\n",
        grant_targets.len(),
    );
    Ok(PreparedWindowsSandbox {
        firewall,
        sandbox_home,
        settings,
        credentials,
        note,
    })
}

#[cfg(windows)]
pub(crate) fn spawn_sandboxed(
    spec: &irori_core::process::CommandSpec,
    prepared: &PreparedWindowsSandbox,
    log_file: Option<&Path>,
) -> Result<(u32, SandboxedChild, SandboxJob)> {
    windows_spawn::spawn_sandboxed(spec, prepared, log_file)
}

fn parse_game_key(key: &str) -> Option<GameId> {
    let (runner_id, app_name) = key.split_once(':')?;
    let runner = irori_core::Runner::ALL
        .iter()
        .copied()
        .find(|r| r.id() == runner_id)?;
    Some(GameId::new(runner, app_name))
}

impl crate::Backend {
    /// Query Windows sandbox status without triggering UAC.
    pub async fn windows_sandbox_status(&self) -> SandboxStatus {
        let Some(sys) = system() else {
            return SandboxStatus::Unsupported;
        };
        let creds = credentials_path();
        self.spawn_blocking(move || query_status(&*sys, &creds))
            .await
            .unwrap_or(SandboxStatus::NotProvisioned)
    }

    /// Provision the `irori-sandbox` restricted local account (1x UAC).
    pub async fn setup_windows_sandbox(&self) -> Result<()> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        self.spawn_blocking(move || provision_account(&*sys, &creds))
            .await??;
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Remove the `irori-sandbox` local account, registry hiding entry,
    /// WFP firewall filters, and stored secret (1x UAC).
    pub async fn remove_windows_sandbox(&self) -> Result<()> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        let journal = firewall_journal_path();
        self.spawn_blocking(move || teardown_account(&*sys, &creds, &journal))
            .await??;
        self.bus.emit(Event::SettingsChanged);
        Ok(())
    }

    /// Return the title (or key) of an actively running `irori-sandbox` game
    /// whose `noNetwork` setting is enabled.
    pub(crate) fn active_no_network_sandbox_game(
        &self,
        exclude: Option<&GameId>,
    ) -> Option<String> {
        let active_id = self
            .running
            .lock()
            .iter()
            .find(|(other_id, running)| {
                exclude != Some(*other_id) && running.sandbox.is_some_and(|s| s.no_network)
            })
            .map(|(other_id, _)| other_id.clone())?;
        Some(
            self.game(&active_id)
                .map_or_else(|| active_id.key(), |g| g.title.clone()),
        )
    }

    /// Remove `id` from `state/sandbox-firewall.json` on uninstall and clear
    /// idle WFP filters if no other blocked games remain.
    pub(crate) async fn cleanup_sandbox_firewall_on_uninstall(&self, id: &GameId) -> Result<()> {
        let Some(sys) = system() else {
            return Ok(());
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return Ok(());
        }
        let game_key = id.key();
        let active_no_network = self.active_no_network_sandbox_game(Some(id)).is_some();
        self.spawn_blocking(move || {
            windows_firewall::cleanup_for_removed_games(
                &*sys,
                &journal,
                &[game_key],
                active_no_network,
            )
        })
        .await?
    }

    /// Reconcile WFP firewall state asynchronously when `noNetwork` is turned
    /// off or `FirewallMode` switches to `Temporary`.
    pub(crate) fn reconcile_sandbox_firewall_async(&self, action: FirewallCleanupAction) {
        let Some(sys) = system() else {
            return;
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return;
        }
        let b = self.clone();
        self.spawn(async move {
            let active_no_network = b.active_no_network_sandbox_game(None).is_some();
            let res = match action {
                FirewallCleanupAction::GameDisabled { game_key } => {
                    b.spawn_blocking(move || {
                        windows_firewall::cleanup_for_removed_games(
                            &*sys,
                            &journal,
                            &[game_key],
                            active_no_network,
                        )
                    })
                    .await
                }
                FirewallCleanupAction::ModeOrGlobalChanged { new_mode } => {
                    let existing: FirewallJournal = json_store::read_or_default(&journal);
                    let mut still_blocked = std::collections::HashSet::new();
                    if new_mode == FirewallMode::Persistent {
                        for key in &existing.blocked_games {
                            if let Some(gid) = parse_game_key(key)
                                && b.sandbox_of(&gid).no_network
                            {
                                still_blocked.insert(key.clone());
                            }
                        }
                    }
                    b.spawn_blocking(move || {
                        windows_firewall::cleanup_on_mode_or_global_change(
                            &*sys,
                            &journal,
                            new_mode,
                            |k| still_blocked.contains(k),
                            active_no_network,
                        )
                    })
                    .await
                }
            };
            match res {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!("reconciling Windows sandbox firewall: {e:#}"),
                Err(e) => tracing::warn!("reconciling Windows sandbox firewall task: {e:#}"),
            }
        });
    }

    /// Prepare Windows sandbox ACLs and WFP firewall isolation for a launch.
    #[cfg(windows)]
    pub(crate) async fn prepare_windows_sandbox_for_launch(
        &self,
        id: &GameId,
        game: &irori_core::GameInfo,
        sandbox: SandboxSettings,
    ) -> Result<PreparedWindowsSandbox> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        let journal = firewall_journal_path();
        let active_no_network_game = self.active_no_network_sandbox_game(Some(id));
        let id = id.clone();
        let install_dir = game.install_path();
        let sandbox_home = irori_runtime::sandbox::sandbox_home(&id);
        let app = self.settings.app();
        let firewall_mode = app.firewall_mode;
        let home = dirs::home_dir();
        let protected = irori_core::fs_guard::protected_dirs(&app);
        self.spawn_blocking(move || {
            prepare_launch(
                &sys,
                &creds,
                &journal,
                &id,
                install_dir.as_deref(),
                sandbox_home,
                sandbox,
                firewall_mode,
                active_no_network_game.as_deref(),
                home.as_deref(),
                &protected,
            )
        })
        .await?
    }

    /// At startup on Windows: recover any hidden GPUs and temporary sandbox
    /// firewall filters left behind by a killed session.
    pub(crate) async fn recover_windows_startup(&self) {
        self.recover_hidden_gpus().await;
        self.recover_sandbox_firewall_rules().await;
    }

    /// At startup: remove any orphaned temporary sandbox firewall filters or
    /// legacy `netsh` rules left by a crash.
    pub(crate) async fn recover_sandbox_firewall_rules(&self) {
        let Some(sys) = system() else {
            return;
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return;
        }
        if let Ok(Err(e)) = self
            .spawn_blocking(move || recover_firewall_rules(&*sys, &journal))
            .await
        {
            tracing::warn!("recovering Windows sandbox firewall state: {e:#}");
        }
    }
}

/// Format a failed `CreateProcessWithLogonW` error for `irori-sandbox`.
/// Explains the incompatibility clearly when the game requires elevation
/// (`ERROR_ELEVATION_REQUIRED = 740`), which a restricted sandbox account
/// cannot grant.
#[cfg(any(windows, test))]
pub(super) fn format_sandbox_spawn_error(err: std::io::Error) -> anyhow::Error {
    if err.raw_os_error() == Some(740) {
        return anyhow::Error::new(err).context(
            "This game requires administrator privileges and cannot run inside the Windows sandbox (irori-sandbox). Turn off the sandbox for this game to launch it with Windows' permission prompt.",
        );
    }
    anyhow::Error::new(err)
        .context("Could not launch game under Windows sandbox account (irori-sandbox)")
}
