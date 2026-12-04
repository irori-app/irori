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
//! * Before each sandboxed launch, Irori grants scoped Modify ACLs to
//!   `irori-sandbox` only on the validated game folder and isolated
//!   `sandbox_home` (guarded by `irori_core::fs_guard`), and when
//!   `noNetwork = true` adds an outbound Windows Firewall block rule scoped to
//!   the game executable that is removed on exit or `Drop`.
//! * Games spawn via `CreateProcessWithLogonW` (`LOGON_WITH_PROFILE`) inside a
//!   Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) with sensitive
//!   environment variables stripped, so child processes terminate cleanly on
//!   exit or Stop.

mod config;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_acl;
#[cfg(windows)]
mod windows_spawn;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context as _, Result};
use irori_core::{
    Event, GameId, Paths, SandboxProblem, SandboxSettings, SandboxUnavailable, json_store, util,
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

/// Active firewall rules persisted in `state/sandbox-firewall.json` so a crash
/// never leaves an orphaned outbound block behind.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FirewallJournal {
    pub rules: Vec<FirewallEntry>,
}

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

fn firewall_journal_path() -> PathBuf {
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
    /// Add an outbound Windows Firewall block rule for `program`.
    fn firewall_block(&self, rule: &str, program: &Path) -> Result<()>;
    /// Remove a Windows Firewall rule created by Irori.
    fn firewall_clear(&self, rule: &str) -> Result<()>;
    /// Remove `irori-sandbox`, sign-in hiding registry value, and any `rules`.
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
    pub(super) inner: Option<Arc<windows::OwnedHandle>>,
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

fn update_firewall_journal(path: &Path, f: impl FnOnce(&mut FirewallJournal)) -> Result<()> {
    let _lock = JOURNAL.lock();
    let mut journal: FirewallJournal = json_store::read_or_default(path);
    f(&mut journal);
    json_store::write(path, &journal).context("Could not save sandbox firewall journal")
}

fn forget_firewall_rule(path: &Path, rule: &str) -> Result<()> {
    update_firewall_journal(path, |j| {
        j.rules.retain(|entry| entry.rule != rule);
    })
}

/// Active outbound Windows Firewall rule guard. Removes the rule in
/// [`SandboxFirewallGuard::end`] and automatically on [`Drop`].
pub struct SandboxFirewallGuard {
    system: Option<Arc<dyn SandboxSystem>>,
    rule: String,
    journal: PathBuf,
}

impl SandboxFirewallGuard {
    /// Remove the outbound Windows Firewall rule now.
    pub fn end(mut self) -> Result<()> {
        self.release()
    }

    fn release(&mut self) -> Result<()> {
        let Some(sys) = self.system.take() else {
            return Ok(());
        };
        sys.firewall_clear(&self.rule)
            .with_context(|| format!("Could not remove sandbox firewall rule {}", self.rule))?;
        forget_firewall_rule(&self.journal, &self.rule)
    }
}

impl Drop for SandboxFirewallGuard {
    fn drop(&mut self) {
        if self.system.is_none() {
            return;
        }
        let mut this = SandboxFirewallGuard {
            system: self.system.take(),
            rule: std::mem::take(&mut self.rule),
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

/// Remove `irori-sandbox`, sign-in hiding registry value, firewall rules, and
/// stored credentials.
pub fn teardown_account(
    sys: &dyn SandboxSystem,
    creds_path: &Path,
    journal_path: &Path,
) -> Result<()> {
    let rules: Vec<String> = {
        let _lock = JOURNAL.lock();
        json_store::read_or_default::<FirewallJournal>(journal_path)
            .rules
            .into_iter()
            .map(|e| e.rule)
            .filter(|r| valid_firewall_rule(r))
            .collect()
    };
    sys.teardown(&rules)?;
    remove_credentials_at(creds_path)?;
    if journal_path.exists() {
        update_firewall_journal(journal_path, |j| j.rules.clear())?;
    }
    Ok(())
}

/// Clean up any leftover firewall rules recorded in `journal_path`.
pub fn recover_firewall_rules(sys: &dyn SandboxSystem, journal_path: &Path) -> Vec<String> {
    let pending = {
        let _lock = JOURNAL.lock();
        json_store::read_or_default::<FirewallJournal>(journal_path).rules
    };
    let mut remaining = Vec::new();
    for entry in pending {
        if !valid_firewall_rule(&entry.rule) {
            let _ = forget_firewall_rule(journal_path, &entry.rule);
            continue;
        }
        match sys.firewall_clear(&entry.rule) {
            Ok(()) => {
                if let Err(e) = forget_firewall_rule(journal_path, &entry.rule) {
                    tracing::warn!("sandbox firewall journal: {e:#}");
                }
            }
            Err(e) => {
                tracing::warn!("clearing orphaned sandbox rule {}: {e:#}", entry.rule);
                remaining.push(entry.rule);
            }
        }
    }
    remaining
}

/// Validate status, create isolated sandbox home folders, grant scoped ACLs,
/// and optionally add a scoped outbound Windows Firewall rule for a launch.
#[allow(clippy::too_many_arguments)]
pub fn prepare_launch(
    sys: &Arc<dyn SandboxSystem>,
    creds_path: &Path,
    journal_path: &Path,
    id: &GameId,
    install_dir: Option<&Path>,
    sandbox_home: PathBuf,
    settings: SandboxSettings,
    program: &Path,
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

    let firewall = if settings.no_network {
        let exe = validate_firewall_exe(program)?;
        let rule = firewall_rule_name(id);
        update_firewall_journal(journal_path, |j| {
            j.rules.retain(|r| r.rule != rule);
            j.rules.push(FirewallEntry {
                rule: rule.clone(),
                game: id.key(),
                since: util::unix_now(),
            });
        })?;
        if let Err(e) = sys.firewall_block(&rule, &exe) {
            let _ = forget_firewall_rule(journal_path, &rule);
            return Err(unavailable(SandboxProblem::ProvisionFailed {
                detail: format!("{e:#}"),
            }));
        }
        Some(SandboxFirewallGuard {
            system: Some(Arc::clone(sys)),
            rule,
            journal: journal_path.to_path_buf(),
        })
    } else {
        None
    };

    let note = format!(
        "Windows sandbox prepared for {SANDBOX_USERNAME} (scoped ACLs on {} folder(s){}).\n",
        grant_targets.len(),
        if settings.no_network {
            ", outbound firewall blocked"
        } else {
            ""
        }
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
    /// firewall rules, and stored secret (1x UAC).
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

    /// Prepare Windows sandbox ACLs and optional firewall block for a launch.
    #[cfg(windows)]
    pub(crate) async fn prepare_windows_sandbox_for_launch(
        &self,
        id: &GameId,
        game: &irori_core::GameInfo,
        sandbox: SandboxSettings,
        command: &irori_core::process::CommandSpec,
    ) -> Result<PreparedWindowsSandbox> {
        let Some(sys) = system() else {
            return Err(SandboxUnavailable {
                problem: SandboxProblem::Unsupported,
            }
            .into());
        };
        let creds = credentials_path();
        let journal = firewall_journal_path();
        let id = id.clone();
        let install_dir = game.install_path();
        let sandbox_home = irori_runtime::sandbox::sandbox_home(&id);
        let program = command.program.clone();
        let app = self.settings.app();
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
                &program,
                home.as_deref(),
                &protected,
            )
        })
        .await?
    }

    /// At startup on Windows: recover any hidden GPUs and orphaned sandbox
    /// firewall rules left behind by a killed session.
    pub(crate) async fn recover_windows_startup(&self) {
        self.recover_hidden_gpus().await;
        self.recover_sandbox_firewall_rules().await;
    }

    /// At startup: remove any orphaned sandbox firewall rules left by a crash.
    pub(crate) async fn recover_sandbox_firewall_rules(&self) {
        let Some(sys) = system() else {
            return;
        };
        let journal = firewall_journal_path();
        if !journal.exists() {
            return;
        }
        let left = self
            .spawn_blocking(move || recover_firewall_rules(&*sys, &journal))
            .await
            .unwrap_or_default();
        if !left.is_empty() {
            tracing::warn!(
                "leftover Windows sandbox firewall rules could not be cleared: {}",
                left.join(", ")
            );
        }
    }
}
