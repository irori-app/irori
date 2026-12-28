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
//!   and isolated `sandbox_home` (guarded by `irori_core_io::fs_guard`). When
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
pub mod ext_worker;
#[cfg(test)]
mod no_home_override_tests;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;
mod windows_acl;
#[cfg(windows)]
mod windows_ext_worker;
pub mod windows_firewall;
#[cfg(windows)]
mod windows_spawn;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{GameId, Paths, SandboxProblem, SandboxUnavailable};
use irori_core_io::json_store;
use irori_settings_schema::{FirewallMode, SandboxSettings};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

pub use config::{
    FIREWALL_RULE_PREFIX, HELPER_FLAG, HelperAction, PIPE_PREFIX, SANDBOX_USERNAME,
    SandboxCredentials, credentials_path, encode_environment_block, firewall_rule_name,
    generate_password, load_credentials_at, parse_helper_args, remove_credentials_at,
    resolve_app_firewall_exe, sandbox_env, sandbox_home_for_env, save_credentials_at,
    valid_firewall_rule, valid_pipe_name, validate_firewall_exe, validate_grant_path,
    windows_command_line,
};
pub use ext_worker::{
    DEFAULT_EXT_WORKER_ACTIVE_PROCESS_LIMIT, DEFAULT_EXT_WORKER_MEMORY_BYTES, ExtWorkerJobLimits,
    ExtWorkerSandboxConfig, JOB_LIMIT_ACTIVE_PROCESS, JOB_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_LIMIT_JOB_MEMORY, JOB_LIMIT_KILL_ON_JOB_CLOSE, JOB_LIMIT_PROCESS_MEMORY, JOB_UILIMIT_ALL,
    LOW_INTEGRITY_SID, MAX_EXT_WORKER_MEMORY_BYTES, MAX_INHERITABLE_STDIO_HANDLES,
    MIN_EXT_WORKER_MEMORY_BYTES, ext_worker_env, validate_inheritable_handle_list,
};
#[cfg(windows)]
pub use windows::helper_main;
#[cfg(windows)]
pub use windows_ext_worker::{SandboxedExtWorker, spawn_restricted_ext_worker};
#[cfg(windows)]
pub use windows_spawn::SandboxedChild;

/// How a [`SandboxSettings`] configuration executes on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowsSandboxMode {
    /// Neither `no_network` nor `no_home` is enabled.
    Disabled,
    /// `no_home == true`: run under `irori-sandbox` with isolated
    /// `sandbox_home` and optional SID-scoped WFP network blocking.
    RestrictedAccount { block_network: bool },
    /// `no_network == true && no_home == false`: run as the normal Windows
    /// user with real `%USERPROFILE%` / `%APPDATA%` and per-executable WFP
    /// network blocking (`FWPM_CONDITION_ALE_APP_ID`).
    NormalUserAppFirewall,
}

impl WindowsSandboxMode {
    /// Classify `settings` into the Windows execution mode.
    pub fn from_settings(settings: SandboxSettings) -> Self {
        if settings.no_home {
            Self::RestrictedAccount {
                block_network: settings.no_network,
            }
        } else if settings.no_network {
            Self::NormalUserAppFirewall
        } else {
            Self::Disabled
        }
    }

    /// Whether this mode launches under the restricted `irori-sandbox` account.
    pub fn uses_sandbox_account(self) -> bool {
        matches!(self, Self::RestrictedAccount { .. })
    }

    /// Whether launching in this mode allows network access and must clear any
    /// lingering persistent per-executable WFP rule for the game first.
    pub fn clears_app_firewall_on_launch(self) -> bool {
        matches!(
            self,
            Self::Disabled
                | Self::RestrictedAccount {
                    block_network: false
                }
        )
    }
}

/// Persisted per-executable WFP rule metadata tracked inside [`FirewallJournal`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppFirewallRecord {
    pub exe: String,
    #[serde(default)]
    pub persistent: bool,
}

/// Persisted Windows sandbox firewall state in `<data>/state/sandbox-firewall.json`.
///
/// Allows `Persistent` mode to skip UAC prompts on repeat `noNetwork = true`
/// launches and exits, tracks which games requested SID-scoped or per-app
/// blocking, and keeps any legacy `IroriSandbox-*` `netsh` rule names until
/// cleaned up.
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
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub app_blocks: BTreeMap<String, AppFirewallRecord>,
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

pub(crate) fn read_firewall_journal(path: &Path) -> FirewallJournal {
    let _lock = JOURNAL.lock();
    json_store::read_or_default(path)
}

pub(crate) fn update_firewall_journal(
    path: &Path,
    f: impl FnOnce(&mut FirewallJournal),
) -> Result<()> {
    let _lock = JOURNAL.lock();
    let mut journal: FirewallJournal = json_store::read_or_default(path);
    f(&mut journal);
    json_store::write(path, &journal).context("Could not save sandbox firewall journal")
}

pub(crate) fn valid_legacy_rules(journal: &FirewallJournal) -> Vec<String> {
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
pub enum FirewallCleanupAction {
    GameDisabled { game_key: String },
    ModeOrGlobalChanged { new_mode: FirewallMode },
}

pub fn firewall_journal_path() -> PathBuf {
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
    /// Install per-executable WFP block filters (`FWPM_CONDITION_ALE_APP_ID`)
    /// across all 4 ALE layers for a game running as the normal Windows user.
    fn firewall_app_block(&self, exe: &Path, persistent: bool) -> Result<()>;
    /// Remove per-executable WFP block filters for `exes` (or all app-scoped
    /// filters when `exes` is empty).
    fn firewall_app_clear(&self, exes: &[PathBuf]) -> Result<()>;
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
    pub(crate) inner: Option<Arc<windows::OwnedHandle>>,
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

#[derive(Debug, Clone)]
enum FirewallGuardKind {
    Sid,
    App { exe: PathBuf },
}

/// Active Windows sandbox firewall guard. In `Temporary` mode, removes the
/// SID-scoped or per-executable WFP filters in [`SandboxFirewallGuard::end`]
/// and automatically on [`Drop`] when no other matching game remains. In
/// `Persistent` mode, leaves the filters intact with zero UAC on exit.
pub struct SandboxFirewallGuard {
    system: Option<Arc<dyn SandboxSystem>>,
    game_key: String,
    journal: PathBuf,
    kind: FirewallGuardKind,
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
        match &self.kind {
            FirewallGuardKind::Sid => {
                windows_firewall::release_firewall_on_exit(&*sys, &self.journal, &self.game_key)
            }
            FirewallGuardKind::App { exe } => windows_firewall::release_app_firewall_on_exit(
                &*sys,
                &self.journal,
                &self.game_key,
                exe,
            ),
        }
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
            kind: self.kind.clone(),
        };
        std::thread::spawn(move || {
            if let Err(e) = this.release() {
                tracing::warn!("sandbox firewall cleanup: {e:#}");
            }
        });
    }
}

/// Prepared state ready to spawn a game inside the Windows sandbox (`noHome = true`).
pub struct PreparedWindowsSandbox {
    pub firewall: Option<SandboxFirewallGuard>,
    pub sandbox_home: PathBuf,
    pub settings: SandboxSettings,
    pub credentials: SandboxCredentials,
    pub note: String,
}

/// Prepared per-executable WFP state for a game running as the normal Windows
/// user (`noNetwork = true`, `noHome = false`).
pub struct PreparedAppFirewall {
    pub firewall: SandboxFirewallGuard,
    pub exe: PathBuf,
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
            j.app_blocks.clear();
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
    if !settings.no_home {
        bail!(
            "Refusing to prepare {SANDBOX_USERNAME} account isolation when home isolation (noHome) is disabled"
        );
    }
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
        kind: FirewallGuardKind::Sid,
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

/// Prepare per-executable WFP network blocking (`FWPM_CONDITION_ALE_APP_ID`)
/// for a game launching as the normal Windows user (`noNetwork = true`,
/// `noHome = false`). Does not require `irori-sandbox`, creates no
/// `sandbox_home`, and never alters user profile environment variables.
pub fn prepare_app_firewall_launch(
    sys: &Arc<dyn SandboxSystem>,
    journal_path: &Path,
    id: &GameId,
    exe: &Path,
    firewall_mode: FirewallMode,
) -> Result<PreparedAppFirewall> {
    let exe = validate_firewall_exe(exe)?;
    windows_firewall::prepare_app_firewall_for_launch(
        &**sys,
        journal_path,
        id,
        &exe,
        firewall_mode,
    )?;
    let mode_label = match firewall_mode {
        FirewallMode::Persistent => "persistent",
        FirewallMode::Temporary => "temporary",
    };
    let note = format!(
        "Windows per-app WFP network block active ({mode_label}) for {} (running as normal user).\n",
        exe.display(),
    );
    Ok(PreparedAppFirewall {
        firewall: SandboxFirewallGuard {
            system: Some(Arc::clone(sys)),
            game_key: id.key(),
            journal: journal_path.to_path_buf(),
            kind: FirewallGuardKind::App { exe: exe.clone() },
        },
        exe,
        note,
    })
}

/// Clear any lingering persistent per-executable WFP rule for `id`/`exe` when
/// launching with network access allowed.
pub fn clear_app_firewall_if_needed(
    sys: &dyn SandboxSystem,
    journal_path: &Path,
    id: &GameId,
    exe: &Path,
    active_app_game: Option<&str>,
) -> Result<()> {
    windows_firewall::clear_app_firewall_for_unblocked_launch(
        sys,
        journal_path,
        id,
        exe,
        active_app_game,
    )
}

#[cfg(windows)]
pub fn spawn_sandboxed(
    spec: &irori_core::cmd_spec::CommandSpec,
    prepared: &PreparedWindowsSandbox,
    log_file: Option<&Path>,
) -> Result<(u32, SandboxedChild, SandboxJob)> {
    windows_spawn::spawn_sandboxed(spec, prepared, log_file)
}

/// Format a failed `CreateProcessWithLogonW` error for `irori-sandbox`.
/// Explains the incompatibility clearly when the game requires elevation
/// (`ERROR_ELEVATION_REQUIRED = 740`), which a restricted sandbox account
/// cannot grant.
#[cfg(any(windows, test))]
pub(crate) fn format_sandbox_spawn_error(err: std::io::Error) -> anyhow::Error {
    if err.raw_os_error() == Some(740) {
        return anyhow::Error::new(err).context(
            "This game requires administrator privileges and cannot run inside the Windows sandbox (irori-sandbox). Turn off the sandbox for this game to launch it with Windows' permission prompt.",
        );
    }
    anyhow::Error::new(err)
        .context("Could not launch game under Windows sandbox account (irori-sandbox)")
}
