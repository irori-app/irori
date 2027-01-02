//! Crash-resilient boot sentinel and `--safe-mode` recovery.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};

const SENTINEL_FILENAME: &str = "boot_sentinel.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentinelRecord {
    pub active_pack: Option<String>,
    pub enabled_extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_trial: Option<String>,
    pub armed_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BootDecision {
    SafeModeFlag,
    RecoveredFromCrash {
        previous_pack: Option<String>,
        previous_extensions: Vec<String>,
    },
    RecoveredFromTrialCrash {
        discarded_trial: String,
        preserved_pack: Option<String>,
        preserved_extensions: Vec<String>,
    },
    NormalArmed,
    NormalUnarmed,
}

impl BootDecision {
    pub fn suppress_addons(&self) -> bool {
        matches!(self, Self::SafeModeFlag | Self::RecoveredFromCrash { .. })
    }
    pub fn discarded_trial(&self) -> Option<&str> {
        match self {
            Self::RecoveredFromTrialCrash {
                discarded_trial, ..
            } => Some(discarded_trial),
            _ => None,
        }
    }
}

pub struct BootSentinel;

impl BootSentinel {
    pub fn sentinel_path(state_dir: &Path) -> PathBuf {
        state_dir.join(SENTINEL_FILENAME)
    }

    pub fn check_recovery(state_dir: &Path, safe_mode_flag: bool) -> BootDecision {
        if safe_mode_flag {
            return BootDecision::SafeModeFlag;
        }
        let path = Self::sentinel_path(state_dir);
        if !path.is_file() {
            return BootDecision::NormalUnarmed;
        }
        let prev = read_sentinel(state_dir);
        remove_sentinel(state_dir);
        let (pack, exts) = (
            prev.as_ref().and_then(|r| r.active_pack.clone()),
            prev.as_ref()
                .map(|r| r.enabled_extensions.clone())
                .unwrap_or_default(),
        );
        if let Some(trial) = prev
            .as_ref()
            .and_then(|r| r.active_trial.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return BootDecision::RecoveredFromTrialCrash {
                discarded_trial: trial.to_owned(),
                preserved_pack: pack,
                preserved_extensions: exts,
            };
        }
        BootDecision::RecoveredFromCrash {
            previous_pack: pack,
            previous_extensions: exts,
        }
    }

    pub fn check_and_arm(
        state_dir: &Path,
        safe_mode_flag: bool,
        active_pack: Option<&str>,
        enabled_extensions: &[String],
    ) -> Result<BootDecision> {
        let rec = Self::check_recovery(state_dir, safe_mode_flag);
        if rec.suppress_addons() || rec.discarded_trial().is_some() {
            return Ok(rec);
        }
        if active_pack.is_none_or(|p| p.trim().is_empty()) && enabled_extensions.is_empty() {
            return Ok(BootDecision::NormalUnarmed);
        }
        write_sentinel(
            state_dir,
            &SentinelRecord {
                active_pack: active_pack.map(str::to_owned),
                enabled_extensions: enabled_extensions.to_vec(),
                active_trial: None,
                armed_at_unix: now_unix(),
            },
        )?;
        Ok(BootDecision::NormalArmed)
    }

    pub fn arm_trial(state_dir: &Path, trial_id: &str) -> Result<()> {
        let trial = trial_id.trim();
        ensure!(!trial.is_empty(), "active_trial id must not be empty");
        let ex = read_sentinel(state_dir);
        write_sentinel(
            state_dir,
            &SentinelRecord {
                active_pack: ex.as_ref().and_then(|r| r.active_pack.clone()),
                enabled_extensions: ex.map(|r| r.enabled_extensions).unwrap_or_default(),
                active_trial: Some(trial.to_owned()),
                armed_at_unix: now_unix(),
            },
        )
    }

    pub fn clear_trial(state_dir: &Path) {
        let Some(mut rec) = read_sentinel(state_dir) else {
            return;
        };
        if rec.active_trial.take().is_none() {
            return;
        }
        if rec
            .active_pack
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
            || !rec.enabled_extensions.is_empty()
        {
            if let Err(e) = write_sentinel(state_dir, &rec) {
                tracing::warn!("rewrite boot sentinel failed: {e:#}");
            }
        } else {
            remove_sentinel(state_dir);
        }
    }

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

    pub fn clear_after_first_frame(state_dir: &Path) {
        if let Some(r) = read_sentinel(state_dir)
            && let Some(trial) = r
                .active_trial
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        {
            let kept = SentinelRecord {
                active_pack: None,
                enabled_extensions: Vec::new(),
                active_trial: Some(trial.to_owned()),
                armed_at_unix: r.armed_at_unix,
            };
            if let Err(e) = write_sentinel(state_dir, &kept) {
                tracing::warn!("preserve active_trial failed: {e:#}");
            }
            return;
        }
        remove_sentinel(state_dir);
    }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
fn read_sentinel(state_dir: &Path) -> Option<SentinelRecord> {
    serde_json::from_slice(&std::fs::read(BootSentinel::sentinel_path(state_dir)).ok()?).ok()
}
fn write_sentinel(state_dir: &Path, record: &SentinelRecord) -> Result<()> {
    std::fs::create_dir_all(state_dir)?;
    let tmp = state_dir.join(".boot_sentinel.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(record)?)?;
    std::fs::rename(&tmp, BootSentinel::sentinel_path(state_dir)).context("commit boot sentinel")
}
fn remove_sentinel(state_dir: &Path) {
    let p = BootSentinel::sentinel_path(state_dir);
    if let Err(e) = std::fs::remove_file(&p)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("clear boot sentinel {} failed: {e}", p.display());
    }
}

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
    pub fn discarded_trial(&self) -> Option<String> {
        self.discarded_trial.lock().ok().and_then(|g| g.clone())
    }
    pub fn take_discarded_trial(&self) -> Option<String> {
        self.discarded_trial.lock().ok().and_then(|mut g| g.take())
    }
    pub fn arm_trial(&self, trial_id: &str) -> Result<()> {
        BootSentinel::arm_trial(&self.state_dir, trial_id)
    }
    pub fn clear_trial(&self) {
        BootSentinel::clear_trial(&self.state_dir);
    }

    pub fn begin_startup(&self, safe_mode_flag: bool) -> BootDecision {
        let d = BootSentinel::check_recovery(&self.state_dir, safe_mode_flag);
        if d.suppress_addons() {
            self.suppressed.store(true, Ordering::Release);
        }
        if let Some(t) = d.discarded_trial()
            && let Ok(mut g) = self.discarded_trial.lock()
        {
            *g = Some(t.to_owned());
        }
        d
    }

    pub fn begin_startup_prefs(
        &self,
        safe_mode_flag: bool,
        ext_host: &crate::ExtHostManager,
        prefs: irori_settings_schema::settings::UiPrefs,
    ) -> irori_settings_schema::settings::UiPrefs {
        let d = self.begin_startup(safe_mode_flag);
        let sup = d.suppress_addons();
        if sup {
            ext_host.set_suppressed(true);
            tracing::warn!(?d, "safe recovery mode: packs and extensions suppressed");
        }
        BootSentinel::effective_ui_prefs(sup, prefs)
    }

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
