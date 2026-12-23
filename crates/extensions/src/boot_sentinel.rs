//! Crash-resilient boot sentinel and `--safe-mode` recovery (`docs/EXTENSIONS.md` Section 2.3).
//!
//! When Irori starts with a non-builtin declarative pack or enabled functional
//! extension, it writes a tiny JSON sentinel before creating the main window and
//! clears it once the first frame renders. If the process crashes before the
//! first frame clears the sentinel, the next launch automatically enters safe
//! recovery without deleting user data.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

const SENTINEL_FILENAME: &str = "boot_sentinel.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentinelRecord {
    pub active_pack: Option<String>,
    pub enabled_extensions: Vec<String>,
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
}

/// Manages the lifecycle of `<state_dir>/boot_sentinel.json`.
pub struct BootSentinel;

impl BootSentinel {
    pub fn sentinel_path(state_dir: &Path) -> PathBuf {
        state_dir.join(SENTINEL_FILENAME)
    }

    /// Evaluate startup policy and arm the sentinel when needed.
    pub fn check_and_arm(
        state_dir: &Path,
        safe_mode_flag: bool,
        active_pack: Option<&str>,
        enabled_extensions: &[String],
    ) -> Result<BootDecision> {
        if safe_mode_flag {
            return Ok(BootDecision::SafeModeFlag);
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
            return Ok(BootDecision::RecoveredFromCrash {
                previous_pack: previous.as_ref().and_then(|r| r.active_pack.clone()),
                previous_extensions: previous.map(|r| r.enabled_extensions).unwrap_or_default(),
            });
        }
        let has_pack = active_pack.is_some_and(|p| !p.trim().is_empty());
        if !has_pack && enabled_extensions.is_empty() {
            return Ok(BootDecision::NormalUnarmed);
        }
        std::fs::create_dir_all(state_dir)
            .with_context(|| format!("create state dir {}", state_dir.display()))?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let record = SentinelRecord {
            active_pack: active_pack.map(str::to_string),
            enabled_extensions: enabled_extensions.to_vec(),
            armed_at_unix: now,
        };
        let bytes = serde_json::to_vec(&record)?;
        let tmp = state_dir.join(".boot_sentinel.json.tmp");
        std::fs::write(&tmp, &bytes)
            .with_context(|| format!("write temp boot sentinel {}", tmp.display()))?;
        std::fs::rename(&tmp, &path)
            .with_context(|| format!("commit boot sentinel {}", path.display()))?;
        Ok(BootDecision::NormalArmed)
    }

    /// Strip custom user theme packs when `--safe-mode` or crash auto-recovery is
    /// active so subsequent settings or OS appearance refreshes do not re-apply them.
    pub fn effective_ui_prefs(
        suppressed: bool,
        mut prefs: irori_core::settings::UiPrefs,
    ) -> irori_core::settings::UiPrefs {
        if suppressed {
            prefs.theme_name.clear();
            prefs.theme = irori_core::ThemePreference::System;
        }
        prefs
    }

    /// Remove the boot sentinel once the first frame finishes rendering.
    pub fn clear_after_first_frame(state_dir: &Path) {
        let path = Self::sentinel_path(state_dir);
        if let Err(e) = std::fs::remove_file(&path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("could not clear boot sentinel {}: {e}", path.display());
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
        let prefs = irori_core::settings::UiPrefs {
            theme_name: "Tokyo Storm".into(),
            theme: irori_core::ThemePreference::Dark,
            ..Default::default()
        };
        let normal = BootSentinel::effective_ui_prefs(false, prefs.clone());
        assert_eq!(normal.theme_name, "Tokyo Storm");
        assert_eq!(normal.theme, irori_core::ThemePreference::Dark);

        let safe = BootSentinel::effective_ui_prefs(true, prefs);
        assert!(safe.theme_name.is_empty());
        assert_eq!(safe.theme, irori_core::ThemePreference::System);
    }
}
