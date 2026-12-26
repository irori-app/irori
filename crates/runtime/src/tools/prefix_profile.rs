//! Unified `winetricks.log` parsing, `.irori-prefix-profile.json` marker
//! persistence, and per-verb prefix profile application.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use irori_core::prefix_profiles::{
    PrefixProfileMarker, marker_path, missing_verbs, resolve_profile, sanitize_verbs,
    utc_timestamp_now,
};
use irori_core::{
    AppSettings, GameSettings, OpContext, PrepareStep, PrepareStepOutcome, WineKind, json_store,
};

use crate::prefix::WineContext;

/// Outcome of installing a single Winetricks verb as part of a prefix profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerbOutcome {
    pub verb: String,
    pub installed: bool,
    pub skipped: bool,
    pub error: Option<String>,
}

/// Summary returned after applying a Winetricks prefix profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrefixProfileReport {
    pub profile_id: String,
    pub profile_name: String,
    pub outcomes: Vec<VerbOutcome>,
}

impl PrefixProfileReport {
    pub fn installed_count(&self) -> usize {
        self.outcomes.iter().filter(|o| o.installed).count()
    }

    pub fn skipped_count(&self) -> usize {
        self.outcomes.iter().filter(|o| o.skipped).count()
    }

    pub fn failed_count(&self) -> usize {
        self.outcomes.iter().filter(|o| o.error.is_some()).count()
    }

    pub fn has_failures(&self) -> bool {
        self.failed_count() > 0
    }

    pub fn failed_verbs(&self) -> Vec<&str> {
        self.outcomes
            .iter()
            .filter(|o| o.error.is_some())
            .map(|o| o.verb.as_str())
            .collect()
    }

    /// Convert per-verb results into [`PrepareStep`] entries for launch/prepare reporting.
    pub fn to_prepare_steps(&self) -> Vec<PrepareStep> {
        self.outcomes
            .iter()
            .map(|o| {
                let outcome = if o.installed {
                    PrepareStepOutcome::Installed
                } else if o.skipped {
                    PrepareStepOutcome::AlreadyDone
                } else {
                    PrepareStepOutcome::Failed {
                        reason: o
                            .error
                            .clone()
                            .unwrap_or_else(|| "Winetricks failed".to_string()),
                    }
                };
                PrepareStep {
                    label: format!("Winetricks: {}", o.verb),
                    outcome,
                    interactive: false,
                }
            })
            .collect()
    }
}

/// Parse the text of one or more `winetricks.log` files into deduplicated verb
/// names in first-seen order, skipping blank lines, CLI flags (`-q`), and
/// comments (`#`).
pub fn parse_winetricks_log(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut verbs = Vec::new();
    for line in text.lines() {
        let verb = line.trim();
        if verb.is_empty() || verb.starts_with('-') || verb.starts_with('#') {
            continue;
        }
        if seen.insert(verb.to_ascii_lowercase()) {
            verbs.push(verb.to_string());
        }
    }
    verbs
}

fn winetricks_log_paths(prefix: &Path) -> [PathBuf; 2] {
    [
        prefix.join("pfx").join("winetricks.log"),
        prefix.join("winetricks.log"),
    ]
}

/// Read installed verbs from a prefix's `winetricks.log` (checking both
/// `<prefix>/pfx/winetricks.log` and `<prefix>/winetricks.log`), deduplicated.
pub fn read_winetricks_log_sync(prefix: &Path) -> Vec<String> {
    let mut combined = String::new();
    for path in winetricks_log_paths(prefix) {
        if let Ok(text) = std::fs::read_to_string(&path) {
            combined.push_str(&text);
            combined.push('\n');
        }
    }
    parse_winetricks_log(&combined)
}

/// Async version of [`read_winetricks_log_sync`].
pub async fn read_winetricks_log(prefix: &Path) -> Vec<String> {
    let mut combined = String::new();
    for path in winetricks_log_paths(prefix) {
        if let Ok(text) = tokio::fs::read_to_string(&path).await {
            combined.push_str(&text);
            combined.push('\n');
        }
    }
    parse_winetricks_log(&combined)
}

/// Whether `<prefix>/.irori-prefix-profile.json` already exists.
pub fn has_prefix_profile_marker(prefix: &Path) -> bool {
    marker_path(prefix).is_file()
}

/// Read `<prefix>/.irori-prefix-profile.json` when present and valid.
pub fn read_prefix_profile_marker(prefix: &Path) -> Option<PrefixProfileMarker> {
    let path = marker_path(prefix);
    match json_store::read::<PrefixProfileMarker>(&path) {
        Ok(marker) => marker,
        Err(e) => {
            tracing::warn!(
                "could not read prefix profile marker {}: {e:#}",
                path.display()
            );
            None
        }
    }
}

/// Atomically persist `<prefix>/.irori-prefix-profile.json`.
pub fn write_prefix_profile_marker(prefix: &Path, marker: &PrefixProfileMarker) -> Result<()> {
    let path = marker_path(prefix);
    json_store::write(&path, marker)
        .with_context(|| format!("writing prefix profile marker {}", path.display()))
}

/// Async helper to persist `<prefix>/.irori-prefix-profile.json` off the Tokio worker.
pub async fn write_prefix_profile_marker_async(
    prefix: &Path,
    marker: PrefixProfileMarker,
) -> Result<()> {
    let prefix = prefix.to_path_buf();
    irori_core::task::spawn_blocking(move || write_prefix_profile_marker(&prefix, &marker))
        .await
        .context("writing prefix profile marker")?
}

/// Build a [`PrefixProfileMarker`] with deduplicated verbs and the current UTC timestamp.
pub fn build_marker(profile_id: &str, installed_verbs: Vec<String>) -> PrefixProfileMarker {
    let mut seen = HashSet::new();
    let mut deduped = Vec::new();
    for verb in installed_verbs {
        let trimmed = verb.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
            deduped.push(trimmed.to_string());
        }
    }
    PrefixProfileMarker {
        profile_id: profile_id.to_string(),
        applied_at: utc_timestamp_now(),
        installed_verbs: deduped,
    }
}

/// Defense-in-depth validation for verbs passed to `winetricks` or `umu-run`.
///
/// Allows `key=value` Winetricks settings verbs for manual UI installs while
/// rejecting flags (`-`), paths (`/`, `\`, `..`), `.verb` files, whitespace,
/// and shell metacharacters.
pub(super) fn validate_winetricks_arg(verb: &str) -> Result<()> {
    anyhow::ensure!(!verb.is_empty(), "Winetricks verb cannot be empty");
    anyhow::ensure!(
        !verb.starts_with('-'),
        "Winetricks verb \"{verb}\" cannot start with '-'"
    );
    anyhow::ensure!(
        !verb.to_ascii_lowercase().ends_with(".verb"),
        "Custom .verb script files are not allowed ({verb})"
    );
    anyhow::ensure!(
        !verb.contains(".."),
        "Winetricks verb \"{verb}\" cannot contain '..'"
    );
    anyhow::ensure!(
        verb.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'=' | b'.')),
        "Winetricks verb \"{verb}\" contains unsupported characters"
    );
    Ok(())
}

/// Apply the named `profile_id` to an existing prefix, installing ONLY verbs
/// missing from `winetricks.log`, reporting per-verb progress and outcomes, and
/// updating `<prefix>/.irori-prefix-profile.json`.
pub async fn apply_prefix_profile_to_prefix(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    game_id: &str,
    profile_id: &str,
    ctx: &OpContext,
) -> Result<PrefixProfileReport> {
    anyhow::ensure!(
        !cfg!(windows),
        "Winetricks profiles are not used for native Windows games"
    );
    if wc.wine.kind == WineKind::Crossover {
        bail!("Winetricks profiles are not supported for CrossOver bottles");
    }

    let profile = resolve_profile(profile_id, &app.prefix_profiles);
    let wanted = sanitize_verbs(&profile.verbs);
    let installed_before = read_winetricks_log(&wc.prefix).await;
    let missing = missing_verbs(&wanted, &installed_before);
    let missing_set: HashSet<String> = missing.iter().map(|v| v.to_ascii_lowercase()).collect();

    let mut outcomes = Vec::with_capacity(wanted.len());
    for verb in &wanted {
        if !missing_set.contains(&verb.to_ascii_lowercase()) {
            outcomes.push(VerbOutcome {
                verb: verb.clone(),
                installed: false,
                skipped: true,
                error: None,
            });
        }
    }

    let total = missing.len();
    let mut newly_installed = Vec::new();
    for (idx, verb) in missing.iter().enumerate() {
        if ctx.cancel.is_cancelled() {
            return Err(crate::download::Cancelled.into());
        }
        (ctx.step)(&format!("Installing {} ({}/{})...", verb, idx + 1, total));
        match super::run_winetricks(app, settings, wc, game_id, std::slice::from_ref(verb), ctx)
            .await
        {
            Ok(res) if res.aborted => return Err(crate::download::Cancelled.into()),
            Ok(res) if res.success() => {
                newly_installed.push(verb.clone());
                outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: true,
                    skipped: false,
                    error: None,
                });
            }
            Ok(res) => {
                let reason = res.error_summary();
                tracing::warn!("prefix profile verb {verb} failed: {reason}");
                outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: false,
                    error: Some(reason),
                });
            }
            Err(e) if crate::is_cancelled(&e) => return Err(e),
            Err(e) => {
                let reason = format!("{e:#}");
                tracing::warn!("prefix profile verb {verb} failed: {reason}");
                outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: false,
                    error: Some(reason),
                });
            }
        }
    }

    // Re-read winetricks.log after running and merge any succeeded verbs so the
    // marker always reflects the prefix accurately.
    let mut installed_after = read_winetricks_log(&wc.prefix).await;
    installed_after.extend(newly_installed);
    let marker = build_marker(&profile.id, installed_after);
    if let Err(e) = write_prefix_profile_marker_async(&wc.prefix, marker).await {
        tracing::warn!("could not save prefix profile marker: {e:#}");
    }

    Ok(PrefixProfileReport {
        profile_id: profile.id,
        profile_name: profile.name,
        outcomes,
    })
}

pub use self::protontricks_profile::apply_protontricks_profile;

mod protontricks_profile {
    use std::collections::HashSet;
    use std::path::Path;

    use anyhow::Result;
    use irori_core::OpContext;
    use irori_core::prefix_profiles::{missing_verbs, resolve_profile, sanitize_verbs};

    use super::{
        PrefixProfileReport, VerbOutcome, build_marker, read_winetricks_log,
        write_prefix_profile_marker_async,
    };

    /// Apply a Winetricks prefix profile to a Steam Proton prefix via
    /// `protontricks`, skipping verbs already recorded in `winetricks.log`.
    pub async fn apply_protontricks_profile(
        steam_dir: &Path,
        app_name: &str,
        prefix: &Path,
        profile_id: &str,
        custom_profiles: &[irori_core::prefix_profiles::CustomPrefixProfile],
        ctx: &OpContext,
    ) -> Result<PrefixProfileReport> {
        let profile = resolve_profile(profile_id, custom_profiles);
        let wanted = sanitize_verbs(&profile.verbs);
        let installed_before = read_winetricks_log(prefix).await;
        let missing = missing_verbs(&wanted, &installed_before);
        let missing_set: HashSet<String> = missing.iter().map(|v| v.to_ascii_lowercase()).collect();
        let mut outcomes = Vec::with_capacity(wanted.len());
        for verb in &wanted {
            if !missing_set.contains(&verb.to_ascii_lowercase()) {
                outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: true,
                    error: None,
                });
            }
        }
        let total = missing.len();
        let mut newly_installed = Vec::new();
        for (idx, verb) in missing.iter().enumerate() {
            if ctx.cancel.is_cancelled() {
                return Err(crate::download::Cancelled.into());
            }
            (ctx.step)(&format!("Installing {} ({}/{})...", verb, idx + 1, total));
            match crate::protontricks::run(steam_dir, app_name, std::slice::from_ref(verb), ctx)
                .await
            {
                Ok(res) if res.aborted => return Err(crate::download::Cancelled.into()),
                Ok(res) if res.success() => {
                    newly_installed.push(verb.clone());
                    outcomes.push(VerbOutcome {
                        verb: verb.clone(),
                        installed: true,
                        skipped: false,
                        error: None,
                    });
                }
                Ok(res) => outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: false,
                    error: Some(res.error_summary()),
                }),
                Err(e) if crate::is_cancelled(&e) => return Err(e),
                Err(e) => outcomes.push(VerbOutcome {
                    verb: verb.clone(),
                    installed: false,
                    skipped: false,
                    error: Some(format!("{e:#}")),
                }),
            }
        }
        let mut installed_after = read_winetricks_log(prefix).await;
        installed_after.extend(newly_installed);
        let marker = build_marker(&profile.id, installed_after);
        if let Err(e) = write_prefix_profile_marker_async(prefix, marker).await {
            tracing::warn!("could not save prefix profile marker: {e:#}");
        }
        Ok(PrefixProfileReport {
            profile_id: profile.id,
            profile_name: profile.name,
            outcomes,
        })
    }
}

/// Apply the configured [`GameSettings::prefix_profile`] automatically ONCE
/// right after a new prefix is created.
///
/// Returns `Ok(None)` when running on Windows, using CrossOver, when the
/// configured profile has no verbs (`none`), or when
/// `<prefix>/.irori-prefix-profile.json` is already present.
pub async fn apply_configured_prefix_profile(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    game_id: &str,
    ctx: &OpContext,
) -> Result<Option<PrefixProfileReport>> {
    if cfg!(windows) || wc.wine.kind == WineKind::Crossover {
        return Ok(None);
    }
    if has_prefix_profile_marker(&wc.prefix) {
        return Ok(None);
    }
    let profile = resolve_profile(&settings.prefix_profile, &app.prefix_profiles);
    if profile.verbs.is_empty() {
        return Ok(None);
    }
    let report =
        apply_prefix_profile_to_prefix(app, settings, wc, game_id, &profile.id, ctx).await?;
    Ok(Some(report))
}

/// Apply the configured prefix profile during prefix setup and record prepare
/// steps, propagating cancellation errors while turning other failures into a
/// failed prepare step.
pub(crate) async fn apply_configured_prefix_profile_steps(
    app: &AppSettings,
    settings: &GameSettings,
    wc: &WineContext,
    game_id: &str,
    ctx: &OpContext,
    steps: &mut Vec<PrepareStep>,
) -> Result<()> {
    match Box::pin(apply_configured_prefix_profile(
        app, settings, wc, game_id, ctx,
    ))
    .await
    {
        Ok(Some(report)) => {
            if report.has_failures() {
                let msg = format!(
                    "Some {} profile components failed: {}",
                    report.profile_name,
                    report.failed_verbs().join(", ")
                );
                tracing::info!("{msg}");
                (ctx.step)(&msg);
            }
            steps.extend(report.to_prepare_steps());
        }
        Ok(None) => {}
        Err(e) if crate::download::is_cancelled(&e) => return Err(e),
        Err(e) => {
            let reason = format!("{e:#}");
            let msg = format!("Could not apply prefix profile: {reason}");
            tracing::info!("{msg}");
            (ctx.step)(&msg);
            steps.push(PrepareStep {
                label: "Prefix profile".into(),
                outcome: PrepareStepOutcome::Failed { reason },
                interactive: false,
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use irori_core::{PROFILE_GAMING_ID, WineInstallation};

    #[test]
    fn winetricks_log_parsing_merges_proton_and_flat_and_deduplicates() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path();
        std::fs::create_dir_all(prefix.join("pfx")).unwrap();
        std::fs::write(
            prefix.join("pfx/winetricks.log"),
            "# comment\n-q\nvcrun2022\n\nd3dcompiler_47\nVCRUN2022\n",
        )
        .unwrap();
        std::fs::write(
            prefix.join("winetricks.log"),
            "d3dcompiler_47\ncorefonts\n--force\n",
        )
        .unwrap();

        let verbs = read_winetricks_log_sync(prefix);
        assert_eq!(verbs, vec!["vcrun2022", "d3dcompiler_47", "corefonts"]);

        let missing = missing_verbs(&["d3dx9", "vcrun2022", "corefonts", "xact"], &verbs);
        assert_eq!(missing, vec!["d3dx9", "xact"]);
    }

    #[test]
    fn marker_roundtrip_and_existence_guard() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path();
        assert!(!has_prefix_profile_marker(prefix));
        assert!(read_prefix_profile_marker(prefix).is_none());

        let marker = build_marker(
            PROFILE_GAMING_ID,
            vec!["vcrun2022".into(), "corefonts".into(), "VCRUN2022".into()],
        );
        write_prefix_profile_marker(prefix, &marker).unwrap();

        assert!(has_prefix_profile_marker(prefix));
        let loaded = read_prefix_profile_marker(prefix).unwrap();
        assert_eq!(loaded.profile_id, PROFILE_GAMING_ID);
        assert_eq!(loaded.installed_verbs, vec!["vcrun2022", "corefonts"]);
        assert!(!loaded.applied_at.is_empty());
    }

    #[tokio::test]
    async fn configured_profile_skips_when_marker_already_present() {
        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("pfx-existing");
        std::fs::create_dir_all(&prefix).unwrap();
        let marker = build_marker(PROFILE_GAMING_ID, vec!["corefonts".into()]);
        write_prefix_profile_marker(&prefix, &marker).unwrap();

        let app = AppSettings::default();
        let settings = GameSettings {
            prefix_profile: PROFILE_GAMING_ID.into(),
            ..GameSettings::default()
        };
        let wc = WineContext::new(
            WineInstallation {
                bin: "/nonexistent/wine".into(),
                name: "Wine".into(),
                kind: WineKind::Wine,
                ..Default::default()
            },
            prefix,
            false,
            PathBuf::new(),
        );
        let ctx = OpContext::detached();
        let result = apply_configured_prefix_profile(&app, &settings, &wc, "game", &ctx)
            .await
            .unwrap();
        assert!(
            result.is_none(),
            "marker must prevent duplicate profile runs"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn apply_profile_installs_only_missing_verbs_and_writes_marker() {
        use std::os::unix::fs::PermissionsExt as _;

        use irori_core::CustomPrefixProfile;

        let dir = tempfile::tempdir().unwrap();
        let prefix = dir.path().join("prefix");
        std::fs::create_dir_all(&prefix).unwrap();
        // Pre-populate winetricks.log with vcrun2022 already installed.
        std::fs::write(prefix.join("winetricks.log"), "vcrun2022\n").unwrap();

        let recorded_log = dir.path().join("umu-invocations.txt");
        let fake_umu = dir.path().join("fake-umu");
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> \"{}\"\necho \"$2\" >> \"{}/winetricks.log\"\n",
            recorded_log.display(),
            prefix.display()
        );
        std::fs::write(&fake_umu, script).unwrap();
        std::fs::set_permissions(&fake_umu, std::fs::Permissions::from_mode(0o755)).unwrap();

        let mut app = AppSettings::default();
        app.prefix_profiles.push(CustomPrefixProfile {
            id: "custom-test".into(),
            name: "Test Pack".into(),
            verbs: vec!["vcrun2022".into(), "d3dx9".into(), "corefonts".into()],
        });
        let settings = GameSettings {
            prefix_profile: "custom-test".into(),
            ..GameSettings::default()
        };
        let wc = WineContext::new(
            WineInstallation {
                bin: fake_umu.to_string_lossy().into_owned(),
                name: "Proton".into(),
                kind: WineKind::Proton,
                ..Default::default()
            },
            prefix.clone(),
            true,
            fake_umu,
        );
        let steps = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<String>::new()));
        let steps_cb = steps.clone();
        let mut ctx = OpContext::detached();
        ctx.step = std::sync::Arc::new(move |s| steps_cb.lock().push(s.to_string()));

        let report = apply_configured_prefix_profile(&app, &settings, &wc, "app1", &ctx)
            .await
            .unwrap()
            .expect("profile should run on unmarked prefix");

        assert_eq!(report.profile_id, "custom-test");
        assert_eq!(report.skipped_count(), 1);
        assert_eq!(report.installed_count(), 2);
        assert_eq!(report.failed_count(), 0);

        // Verify umu-run winetricks was invoked only for the two missing verbs.
        let invocations = std::fs::read_to_string(&recorded_log).unwrap();
        let lines: Vec<&str> = invocations.lines().collect();
        assert_eq!(lines, vec!["winetricks d3dx9", "winetricks corefonts"]);

        // Verify marker was persisted with all three verbs.
        let marker = read_prefix_profile_marker(&prefix).expect("marker written");
        assert_eq!(marker.profile_id, "custom-test");
        assert_eq!(
            marker.installed_verbs,
            vec!["vcrun2022", "d3dx9", "corefonts"]
        );

        // Second call must skip completely because marker exists.
        let second = apply_configured_prefix_profile(&app, &settings, &wc, "app1", &ctx)
            .await
            .unwrap();
        assert!(second.is_none());
    }

    #[test]
    fn validate_winetricks_arg_rejects_flags_and_paths() {
        assert!(validate_winetricks_arg("vcrun2022").is_ok());
        assert!(validate_winetricks_arg("autostart_winedbg=disabled").is_ok());
        assert!(validate_winetricks_arg("").is_err());
        assert!(validate_winetricks_arg("-q").is_err());
        assert!(validate_winetricks_arg("/tmp/evil.verb").is_err());
        assert!(validate_winetricks_arg("evil.verb").is_err());
        assert!(validate_winetricks_arg("../bad").is_err());
        assert!(validate_winetricks_arg("foo;bar").is_err());
    }
}
