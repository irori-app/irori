//! Crash-resilient boot sentinel and `--safe-mode` recovery (`docs/EXTENSIONS.md` Section 2.3).
//!
//! When Irori starts with a non-builtin declarative pack or enabled functional
//! extension, it writes a tiny JSON sentinel before creating the main window and
//! clears it once the first frame renders. If the process crashes before the
//! first frame clears the sentinel, the next launch automatically enters safe
//! recovery without deleting user data.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

const SENTINEL_FILENAME: &str = "boot_sentinel.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentinelRecord {
    pub active_pack: Option<String>,
    pub enabled_extensions: Vec<String>,
    /// Active pack trial ID stored directly inside `boot_sentinel.json`
    /// (never a separate `active_trial.json` file) so a crash during a trial
    /// discards only the trial while preserving installed packs and extensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_trial: Option<String>,
    pub armed_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootDecision {
    /// User passed `--safe-mode`: suppress user packs and `irori-ext-host` for this session.
    SafeModeFlag,
    /// Previous startup never reached its first frame: suppress user packs and
    /// `irori-ext-host` for this session and notify the user.
    RecoveredFromCrash {
        previous_pack: Option<String>,
        previous_extensions: Vec<String>,
    },
    /// Previous session crashed while previewing `discarded_trial`: discard
    /// ONLY the trial pack while leaving installed packs and extensions enabled.
    RecoveredFromTrialCrash {
        discarded_trial: String,
        preserved_pack: Option<String>,
        preserved_extensions: Vec<String>,
    },
    /// Non-builtin pack or extension is active; sentinel written until first frame.
    NormalArmed,
    /// Only builtin theme and zero extensions are active; zero disk I/O needed.
    NormalUnarmed,
}

impl BootDecision {
    /// Whether user packs and functional extensions must stay suppressed this session.
    pub fn suppress_addons(&self) -> bool {
        matches!(self, Self::SafeModeFlag | Self::RecoveredFromCrash { .. })
    }

    /// Trial pack ID to discard when recovering from an active-trial crash.
    pub fn discarded_trial(&self) -> Option<&str> {
        match self {
            Self::RecoveredFromTrialCrash {
                discarded_trial, ..
            } => Some(discarded_trial.as_str()),
            _ => None,
        }
    }
}

/// Manages the lifecycle of `<state_dir>/boot_sentinel.json`.
pub struct BootSentinel;

impl BootSentinel {
    pub fn sentinel_path(state_dir: &Path) -> PathBuf {
        state_dir.join(SENTINEL_FILENAME)
    }

    /// Evaluate startup recovery policy (`--safe-mode` or stale crash sentinel)
    /// without arming a new GPU paint sentinel yet.
    ///
    /// Used at startup so `--minimized` / `start_in_tray` launches do not arm
    /// the GPU paint sentinel until the first window actually opens.
    pub fn check_recovery(state_dir: &Path, safe_mode_flag: bool) -> BootDecision {
        if safe_mode_flag {
            return BootDecision::SafeModeFlag;
        }
        let path = Self::sentinel_path(state_dir);
        if path.is_file() {
            let previous = std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<SentinelRecord>(&bytes).ok());
            if let Err(e) = std::fs::remove_file(&path)
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!(
                    "could not clear stale boot sentinel {}: {e}",
                    path.display()
                );
            }
            if let Some(trial_id) = previous
                .as_ref()
                .and_then(|r| r.active_trial.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
            {
                return BootDecision::RecoveredFromTrialCrash {
                    discarded_trial: trial_id,
                    preserved_pack: previous.as_ref().and_then(|r| r.active_pack.clone()),
                    preserved_extensions: previous
                        .map(|r| r.enabled_extensions)
                        .unwrap_or_default(),
                };
            }
            return BootDecision::RecoveredFromCrash {
                previous_pack: previous.as_ref().and_then(|r| r.active_pack.clone()),
                previous_extensions: previous.map(|r| r.enabled_extensions).unwrap_or_default(),
            };
        }
        BootDecision::NormalUnarmed
    }

    /// Evaluate startup policy and arm the sentinel when needed.
    pub fn check_and_arm(
        state_dir: &Path,
        safe_mode_flag: bool,
        active_pack: Option<&str>,
        enabled_extensions: &[String],
    ) -> Result<BootDecision> {
        let recovery = Self::check_recovery(state_dir, safe_mode_flag);
        if recovery.suppress_addons() || recovery.discarded_trial().is_some() {
            return Ok(recovery);
        }
        let has_pack = active_pack.is_some_and(|p| !p.trim().is_empty());
        if !has_pack && enabled_extensions.is_empty() {
            return Ok(BootDecision::NormalUnarmed);
        }
        let record = SentinelRecord {
            active_pack: active_pack.map(str::to_string),
            enabled_extensions: enabled_extensions.to_vec(),
            active_trial: None,
            armed_at_unix: now_unix(),
        };
        write_sentinel(state_dir, &record)?;
        Ok(BootDecision::NormalArmed)
    }

    /// Record an active pack trial directly inside `boot_sentinel.json`
    /// (preserving any currently armed startup pack/extension metadata).
    pub fn arm_trial(state_dir: &Path, trial_id: &str) -> Result<()> {
        let trial_id = trial_id.trim();
        if trial_id.is_empty() {
            anyhow::bail!("active_trial id must not be empty");
        }
        let existing = read_sentinel(state_dir);
        let record = SentinelRecord {
            active_pack: existing.as_ref().and_then(|r| r.active_pack.clone()),
            enabled_extensions: existing.map(|r| r.enabled_extensions).unwrap_or_default(),
            active_trial: Some(trial_id.to_string()),
            armed_at_unix: now_unix(),
        };
        write_sentinel(state_dir, &record)
    }

    /// Clear `active_trial` from `boot_sentinel.json`, removing the file when
    /// no pre-paint startup sentinel fields remain armed.
    pub fn clear_trial(state_dir: &Path) {
        let Some(mut record) = read_sentinel(state_dir) else {
            return;
        };
        if record.active_trial.take().is_none() {
            return;
        }
        let has_startup = record
            .active_pack
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
            || !record.enabled_extensions.is_empty();
        if has_startup {
            if let Err(e) = write_sentinel(state_dir, &record) {
                tracing::warn!(
                    "could not rewrite boot sentinel after clearing active_trial: {e:#}"
                );
            }
        } else {
            remove_sentinel(state_dir);
        }
    }

    /// Strip custom user theme packs when `--safe-mode` or crash auto-recovery is
    /// active so subsequent settings or OS appearance refreshes do not re-apply them.
    pub fn effective_ui_prefs(
        suppressed: bool,
        mut prefs: irori_settings_schema::settings::UiPrefs,
    ) -> irori_settings_schema::settings::UiPrefs {
        if suppressed {
            prefs.theme_name.clear();
            prefs.theme = irori_settings_schema::ThemePreference::System;
            prefs.pack_slots.clear();
        }
        prefs
    }

    /// Remove the boot sentinel once the first frame finishes rendering,
    /// preserving `active_trial` if a trial session is currently armed.
    pub fn clear_after_first_frame(state_dir: &Path) {
        if let Some(record) = read_sentinel(state_dir)
            && let Some(trial) = record
                .active_trial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let kept = SentinelRecord {
                active_pack: None,
                enabled_extensions: Vec::new(),
                active_trial: Some(trial.to_string()),
                armed_at_unix: record.armed_at_unix,
            };
            if let Err(e) = write_sentinel(state_dir, &kept) {
                tracing::warn!("could not preserve active_trial in boot sentinel: {e:#}");
            }
            return;
        }
        remove_sentinel(state_dir);
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_sentinel(state_dir: &Path) -> Option<SentinelRecord> {
    let bytes = std::fs::read(BootSentinel::sentinel_path(state_dir)).ok()?;
    serde_json::from_slice::<SentinelRecord>(&bytes).ok()
}

fn write_sentinel(state_dir: &Path, record: &SentinelRecord) -> Result<()> {
    std::fs::create_dir_all(state_dir)
        .with_context(|| format!("create state dir {}", state_dir.display()))?;
    let bytes = serde_json::to_vec(record)?;
    let tmp = state_dir.join(".boot_sentinel.json.tmp");
    std::fs::write(&tmp, &bytes)
        .with_context(|| format!("write temp boot sentinel {}", tmp.display()))?;
    let path = BootSentinel::sentinel_path(state_dir);
    std::fs::rename(&tmp, &path).with_context(|| format!("commit boot sentinel {}", path.display()))
}

fn remove_sentinel(state_dir: &Path) {
    let path = BootSentinel::sentinel_path(state_dir);
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("could not clear boot sentinel {}: {e}", path.display());
    }
}

/// Session-scoped coordinator for startup safe-mode recovery and first-window
/// GPU paint sentinel arming/clearing (including `--minimized` / `start_in_tray`).
#[derive(Debug)]
pub struct BootGuard {
    state_dir: PathBuf,
    suppressed: AtomicBool,
    first_window_armed: AtomicBool,
    discarded_trial: Mutex<Option<String>>,
}

impl BootGuard {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            suppressed: AtomicBool::new(false),
            first_window_armed: AtomicBool::new(false),
            discarded_trial: Mutex::new(None),
        }
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    pub fn is_suppressed(&self) -> bool {
        self.suppressed.load(Ordering::Acquire)
    }

    /// Trial pack ID recovered and marked for discard on this boot, if any.
    pub fn discarded_trial(&self) -> Option<String> {
        self.discarded_trial.lock().ok().and_then(|g| g.clone())
    }

    /// Consume the discarded trial pack ID once startup cleanup handles it.
    pub fn take_discarded_trial(&self) -> Option<String> {
        self.discarded_trial.lock().ok().and_then(|mut g| g.take())
    }

    /// Record an active pack trial inside `boot_sentinel.json`.
    pub fn arm_trial(&self, trial_id: &str) -> Result<()> {
        BootSentinel::arm_trial(&self.state_dir, trial_id)
    }

    /// Clear `active_trial` from `boot_sentinel.json` on clean discard/promote.
    pub fn clear_trial(&self) {
        BootSentinel::clear_trial(&self.state_dir);
    }

    /// Check `--safe-mode` and any stale crash sentinel without arming yet.
    pub fn begin_startup(&self, safe_mode_flag: bool) -> BootDecision {
        let decision = BootSentinel::check_recovery(&self.state_dir, safe_mode_flag);
        if decision.suppress_addons() {
            self.suppressed.store(true, Ordering::Release);
        }
        if let Some(trial) = decision.discarded_trial()
            && let Ok(mut guard) = self.discarded_trial.lock()
        {
            *guard = Some(trial.to_string());
        }
        decision
    }

    /// Run startup recovery policy, suppress `ext_host` when safe mode or crash
    /// recovery activates, and return the effective `UiPrefs` to apply.
    pub fn begin_startup_prefs(
        &self,
        safe_mode_flag: bool,
        ext_host: &crate::ExtHostManager,
        prefs: irori_settings_schema::settings::UiPrefs,
    ) -> irori_settings_schema::settings::UiPrefs {
        let decision = self.begin_startup(safe_mode_flag);
        let suppressed = decision.suppress_addons();
        if suppressed {
            ext_host.set_suppressed(true);
            tracing::warn!(
                ?decision,
                "safe recovery mode: packs and extensions suppressed"
            );
        }
        BootSentinel::effective_ui_prefs(suppressed, prefs)
    }

    /// Arm the GPU paint sentinel once when opening the first window of the
    /// session. Subsequent window opens (e.g. restoring from tray) are no-ops.
    pub fn arm_first_window(
        &self,
        active_pack: Option<&str>,
        enabled_extensions: &[String],
    ) -> Result<BootDecision> {
        if self.first_window_armed.swap(true, Ordering::AcqRel) {
            return Ok(BootDecision::NormalUnarmed);
        }
        BootSentinel::check_and_arm(
            &self.state_dir,
            self.is_suppressed(),
            active_pack,
            enabled_extensions,
        )
    }

    /// Arm the GPU paint sentinel once for the first window using current
    /// application settings and enabled extensions, returning the state dir to
    /// clear after the first GPU paint when armed.
    pub fn arm_first_window_for(
        &self,
        app: &irori_settings_schema::AppSettings,
        ext_host: &crate::ExtHostManager,
    ) -> Option<PathBuf> {
        let pack =
            app.ui.pack_slots.effective_desktop_pack().or_else(|| {
                (!app.ui.theme_name.trim().is_empty()).then_some(app.ui.theme_name.trim())
            });
        let enabled = ext_host.enabled_extensions_with(&app.enabled_extensions);
        match self.arm_first_window(pack, &enabled) {
            Ok(BootDecision::NormalArmed) => Some(self.state_dir.clone()),
            Ok(_) => None,
            Err(e) => {
                tracing::warn!("boot sentinel arm failed: {e:#}");
                None
            }
        }
    }

    /// Clear the armed sentinel once the first GPU frame finishes or during a
    /// clean shutdown (preserving any untouched stale sentinel under `--safe-mode`).
    pub fn clear_after_first_frame(&self) {
        if !self.is_suppressed() {
            BootSentinel::clear_after_first_frame(&self.state_dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unarmed_when_no_user_pack_or_extension() {
        let dir = tempfile::tempdir().unwrap();
        let d = BootSentinel::check_and_arm(dir.path(), false, None, &[]).unwrap();
        assert_eq!(d, BootDecision::NormalUnarmed);
        assert!(!d.suppress_addons());
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());
    }

    #[test]
    fn safe_mode_flag_suppresses_without_touching_sentinel() {
        let dir = tempfile::tempdir().unwrap();
        let exts = vec!["community.demo".to_string()];
        let d = BootSentinel::check_and_arm(dir.path(), true, Some("midnight"), &exts).unwrap();
        assert_eq!(d, BootDecision::SafeModeFlag);
        assert!(d.suppress_addons());
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());
    }

    #[test]
    fn crash_before_first_frame_triggers_auto_recovery_on_next_boot() {
        let dir = tempfile::tempdir().unwrap();
        let exts = vec!["community.hltb".to_string()];
        let first =
            BootSentinel::check_and_arm(dir.path(), false, Some("community.midnight"), &exts)
                .unwrap();
        assert_eq!(first, BootDecision::NormalArmed);
        assert!(BootSentinel::sentinel_path(dir.path()).is_file());

        // Simulated crash: first frame never ran, so sentinel stays on disk.
        let second =
            BootSentinel::check_and_arm(dir.path(), false, Some("community.midnight"), &exts)
                .unwrap();
        assert_eq!(
            second,
            BootDecision::RecoveredFromCrash {
                previous_pack: Some("community.midnight".to_string()),
                previous_extensions: vec!["community.hltb".to_string()],
            }
        );
        assert!(second.suppress_addons());
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());

        // Subsequent normal boot after clearing succeeds cleanly.
        let third = BootSentinel::check_and_arm(dir.path(), false, Some("community.midnight"), &[])
            .unwrap();
        assert_eq!(third, BootDecision::NormalArmed);
        BootSentinel::clear_after_first_frame(dir.path());
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());
    }

    #[test]
    fn effective_ui_prefs_strips_custom_theme_only_when_suppressed() {
        let prefs = irori_settings_schema::settings::UiPrefs {
            theme_name: "Tokyo Storm".into(),
            theme: irori_settings_schema::ThemePreference::Dark,
            pack_slots: irori_settings_schema::settings::PackSlotsPrefs {
                primary_pack: Some("community.ember-dusk".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let normal = BootSentinel::effective_ui_prefs(false, prefs.clone());
        assert_eq!(normal.theme_name, "Tokyo Storm");
        assert_eq!(normal.theme, irori_settings_schema::ThemePreference::Dark);
        assert_eq!(
            normal.pack_slots.effective_desktop_pack(),
            Some("community.ember-dusk")
        );

        let safe = BootSentinel::effective_ui_prefs(true, prefs);
        assert!(safe.theme_name.is_empty());
        assert_eq!(safe.theme, irori_settings_schema::ThemePreference::System);
        assert!(safe.pack_slots.is_empty());
    }

    #[test]
    fn start_hidden_arms_only_on_first_window_and_recovers_after_pre_paint_crash() {
        let dir = tempfile::tempdir().unwrap();
        let ext_host = crate::ExtHostManager::new();
        ext_host.set_enabled_extensions(["community.hltb".to_string()]);

        let mut app = irori_settings_schema::AppSettings::default();
        app.ui.theme = irori_settings_schema::ThemePreference::Dark;
        app.ui.theme_name = "community.midnight".into();
        app.enabled_extensions = vec!["community.deals".into(), "community.hltb".into()];

        // 1. Hidden startup (`--minimized` / `start_in_tray`): must NOT arm sentinel yet.
        let guard = BootGuard::new(dir.path().to_path_buf());
        let effective = guard.begin_startup_prefs(false, &ext_host, app.ui.clone());
        assert!(!guard.is_suppressed());
        assert!(!ext_host.is_suppressed());
        assert_eq!(effective.theme_name, "community.midnight");
        assert!(
            !BootSentinel::sentinel_path(dir.path()).exists(),
            "start_hidden must not write boot_sentinel.json before any window opens"
        );

        // 2. First window opens: arms sentinel with active pack and actual enabled extensions.
        let armed_dir = guard.arm_first_window_for(&app, &ext_host);
        assert_eq!(armed_dir.as_deref(), Some(dir.path()));
        let sentinel_path = BootSentinel::sentinel_path(dir.path());
        assert!(sentinel_path.is_file());
        let record: SentinelRecord =
            serde_json::from_slice(&std::fs::read(&sentinel_path).unwrap()).unwrap();
        assert_eq!(record.active_pack.as_deref(), Some("community.midnight"));
        assert_eq!(
            record.enabled_extensions,
            vec!["community.deals".to_string(), "community.hltb".to_string()]
        );

        // Second window open in the same session does not re-arm.
        assert!(guard.arm_first_window_for(&app, &ext_host).is_none());

        // 3. Simulated crash before first GPU paint leaves sentinel on disk.
        //    Next launch recovers automatically and strips custom theme + suppresses ext_host.
        let next_ext_host = crate::ExtHostManager::new();
        let next_guard = BootGuard::new(dir.path().to_path_buf());
        let recovered = next_guard.begin_startup_prefs(false, &next_ext_host, app.ui.clone());
        assert!(next_guard.is_suppressed());
        assert!(next_ext_host.is_suppressed());
        assert!(recovered.theme_name.is_empty());
        assert_eq!(
            recovered.theme,
            irori_settings_schema::ThemePreference::System
        );
        assert!(!sentinel_path.exists());
        // Suppressed session does not arm when opening its first window.
        assert!(
            next_guard
                .arm_first_window_for(&app, &next_ext_host)
                .is_none()
        );
        assert!(!sentinel_path.exists());
    }

    #[test]
    fn clean_shutdown_clears_armed_sentinel_while_safe_mode_preserves_stale_sentinel() {
        let dir = tempfile::tempdir().unwrap();
        let ext_host = crate::ExtHostManager::new();
        let app = irori_settings_schema::AppSettings {
            enabled_extensions: vec!["community.store".into()],
            ..Default::default()
        };

        let guard = BootGuard::new(dir.path().to_path_buf());
        guard.begin_startup_prefs(false, &ext_host, app.ui.clone());
        assert!(guard.arm_first_window_for(&app, &ext_host).is_some());
        assert!(BootSentinel::sentinel_path(dir.path()).is_file());

        // Clean shutdown clears the pre-paint sentinel so next boot stays normal.
        guard.clear_after_first_frame();
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());

        // Safe-mode startup suppresses addons without removing an existing crash sentinel.
        let sentinel = BootSentinel::sentinel_path(dir.path());
        std::fs::write(&sentinel, b"{}").unwrap();
        let safe_host = crate::ExtHostManager::new();
        let safe_guard = BootGuard::new(dir.path().to_path_buf());
        let safe_prefs = safe_guard.begin_startup_prefs(true, &safe_host, app.ui.clone());
        assert!(safe_guard.is_suppressed());
        assert!(safe_host.is_suppressed());
        assert!(safe_prefs.theme_name.is_empty());
        safe_guard.clear_after_first_frame();
        assert!(sentinel.is_file());
    }

    #[test]
    fn crash_during_active_trial_discards_only_trial_and_preserves_installed_addons() {
        let dir = tempfile::tempdir().unwrap();
        let sentinel_path = BootSentinel::sentinel_path(dir.path());

        let mut app = irori_settings_schema::AppSettings::default();
        app.ui.theme = irori_settings_schema::ThemePreference::Dark;
        app.ui.theme_name = "Catppuccin Mocha".into();
        app.ui.pack_slots.primary_pack = Some("community.installed-pack".into());
        app.enabled_extensions = vec!["community.hltb".into(), "community.store".into()];

        // Normal startup renders first frame and clears startup sentinel.
        let ext_host = crate::ExtHostManager::new();
        let guard = BootGuard::new(dir.path().to_path_buf());
        guard.begin_startup_prefs(false, &ext_host, app.ui.clone());
        assert!(guard.arm_first_window_for(&app, &ext_host).is_some());
        guard.clear_after_first_frame();
        assert!(!sentinel_path.exists());

        // User starts a pack trial -> stored directly in boot_sentinel.json (no active_trial.json).
        guard.arm_trial("community.risky-trial").unwrap();
        assert!(sentinel_path.is_file());
        assert!(
            !dir.path().join("active_trial.json").exists(),
            "must NOT create a separate active_trial.json file"
        );
        let written: SentinelRecord =
            serde_json::from_slice(&std::fs::read(&sentinel_path).unwrap()).unwrap();
        assert_eq!(
            written.active_trial.as_deref(),
            Some("community.risky-trial")
        );

        // App crashes during active trial -> next boot recovers by discarding ONLY the trial,
        // keeping already-installed packs and extensions untouched and enabled.
        let next_ext_host = crate::ExtHostManager::new();
        let next_guard = BootGuard::new(dir.path().to_path_buf());
        let effective = next_guard.begin_startup_prefs(false, &next_ext_host, app.ui.clone());
        assert!(!next_guard.is_suppressed());
        assert!(!next_ext_host.is_suppressed());
        assert_eq!(
            next_guard.discarded_trial().as_deref(),
            Some("community.risky-trial")
        );
        assert_eq!(effective.theme_name, "Catppuccin Mocha");
        assert_eq!(
            effective.pack_slots.effective_desktop_pack(),
            Some("community.installed-pack")
        );
        assert!(!sentinel_path.exists());

        // First window on the recovered boot arms normally for the preserved pack & extensions.
        assert!(
            next_guard
                .arm_first_window_for(&app, &next_ext_host)
                .is_some()
        );
        assert!(sentinel_path.is_file());
        next_guard.clear_after_first_frame();
        assert!(!sentinel_path.exists());
    }

    #[test]
    fn trial_crash_while_startup_sentinel_still_armed_still_preserves_installed_addons() {
        let dir = tempfile::tempdir().unwrap();
        let exts = vec!["community.hltb".to_string()];
        BootSentinel::check_and_arm(dir.path(), false, Some("community.installed"), &exts).unwrap();
        BootSentinel::arm_trial(dir.path(), "community.trial-x").unwrap();

        // First frame completing preserves `active_trial` while clearing startup fields.
        BootSentinel::clear_after_first_frame(dir.path());
        let after_paint: SentinelRecord = serde_json::from_slice(
            &std::fs::read(BootSentinel::sentinel_path(dir.path())).unwrap(),
        )
        .unwrap();
        assert_eq!(after_paint.active_pack, None);
        assert!(after_paint.enabled_extensions.is_empty());
        assert_eq!(
            after_paint.active_trial.as_deref(),
            Some("community.trial-x")
        );

        // Direct check_recovery reports RecoveredFromTrialCrash without suppressing addons.
        let decision = BootSentinel::check_recovery(dir.path(), false);
        assert_eq!(
            decision,
            BootDecision::RecoveredFromTrialCrash {
                discarded_trial: "community.trial-x".into(),
                preserved_pack: None,
                preserved_extensions: Vec::new(),
            }
        );
        assert!(!decision.suppress_addons());
        assert_eq!(decision.discarded_trial(), Some("community.trial-x"));

        // Clean clear_trial removes boot_sentinel.json completely.
        BootSentinel::arm_trial(dir.path(), "community.trial-y").unwrap();
        assert!(BootSentinel::sentinel_path(dir.path()).is_file());
        BootSentinel::clear_trial(dir.path());
        assert!(!BootSentinel::sentinel_path(dir.path()).exists());
    }
}
