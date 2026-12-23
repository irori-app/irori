//! Obtainium-style JSON catalog synchronization, subscriptions, import/export,
//! forge repo probing, per-engine channel/track-only controls, external
//! portable folder adoption & in-place updates, rollback, and game-pin
//! discovery for safe version pruning.

use std::collections::BTreeSet;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use irori_core::{Event, OpContext, Paths, json_store};
use irori_engines::catalog_sources::{
    self, CatalogSubscription, CatalogSyncSummary, ConflictPolicy, ImportReport,
};
use irori_engines::discovery::Installation;
use irori_engines::forges::probe::{self, ProbeResult};
use irori_engines::portable::detect::{self, DetectedPortable};
use irori_engines::portable::inplace::InPlaceUpdateReport;
use irori_engines::releases::{self, Release};
use irori_engines::retroarch;
use irori_engines::state::{CoreInstall, ExternalPortableInstall};
use irori_engines::{Host, ReleaseChannel, install};
use serde_json::Value;

use crate::Backend;

/// Irori's cores plus the ones in the default RetroArch's own cores folder
/// (see [`retroarch::own_cores`]), which win when both have a core.
pub(super) fn with_own_cores(
    irori_cores: &[(String, CoreInstall)],
    installations: &[Installation],
    default: Option<&str>,
) -> Vec<(String, CoreInstall)> {
    let in_use = default
        .and_then(|d| installations.iter().find(|i| i.id() == d))
        .or_else(|| installations.first());
    let own = in_use.map(retroarch::own_cores).unwrap_or_default();
    let mut cores: Vec<(String, CoreInstall)> = irori_cores
        .iter()
        .filter(|(id, _)| !own.iter().any(|(own_id, _)| own_id == id))
        .cloned()
        .collect();
    cores.extend(own.into_iter().map(|(id, path)| {
        (
            id,
            CoreInstall {
                path,
                date: String::new(),
                size: 0,
            },
        )
    }));
    cores
}

impl Backend {
    /// Sync official and subscribed JSON catalogs during update checks,
    /// logging any failures at debug level without aborting the check.
    pub(crate) async fn sync_catalogs_for_check(
        &self,
        check: irori_core::github_releases::CheckKind,
    ) {
        let report = self
            .sync_engine_catalogs(check == irori_core::github_releases::CheckKind::Manual)
            .await;
        if let Some(err) = report.official_error {
            tracing::debug!("official catalog sync failed: {err}");
        }
        for (name, err) in report.failed_subscriptions {
            tracing::debug!("catalog sync {name}: {err}");
        }
    }

    /// Sync the official remote catalog (`engines-catalog.v2.json`), all
    /// enabled user-subscribed JSON catalogs, and reload the engine registry.
    pub async fn sync_engine_catalogs(&self, force: bool) -> CatalogSyncSummary {
        if self.isolated || !self.is_online() {
            return CatalogSyncSummary::default();
        }
        let summary = catalog_sources::sync_all(force).await;
        self.bus.emit(Event::EnginesChanged);
        summary
    }

    /// List all saved remote JSON catalog subscriptions.
    pub async fn engine_catalog_subscriptions(&self) -> Vec<CatalogSubscription> {
        self.spawn_blocking(catalog_sources::load_subscriptions)
            .await
            .unwrap_or_default()
    }

    /// Subscribe to a remote HTTPS JSON emulator catalog and sync it once.
    pub async fn add_engine_catalog_subscription(
        &self,
        name: String,
        url: String,
    ) -> Result<CatalogSubscription> {
        let sub = self
            .spawn_blocking(move || catalog_sources::add_subscription(&name, &url))
            .await
            .context("saving catalog subscription stopped")??;
        if !self.isolated && self.is_online() {
            let report = catalog_sources::sync_all(true).await;
            if let Some(err) = report.official_error {
                tracing::debug!("official catalog sync failed: {err}");
            }
            for (name, err) in report.failed_subscriptions {
                tracing::debug!("catalog sync {name}: {err}");
            }
        }
        self.bus.emit(Event::EnginesChanged);
        Ok(sub)
    }

    /// Enable or disable a subscribed JSON catalog.
    pub async fn toggle_engine_catalog_subscription(&self, id: &str, enabled: bool) -> Result<()> {
        let id = id.to_string();
        self.spawn_blocking(move || catalog_sources::toggle_subscription(&id, enabled))
            .await
            .context("updating catalog subscription stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Remove a subscribed JSON catalog and its cache.
    pub async fn remove_engine_catalog_subscription(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.spawn_blocking(move || catalog_sources::remove_subscription(&id))
            .await
            .context("removing catalog subscription stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Parse and import an Obtainium/Irori JSON catalog (full catalog v2,
    /// manifest array, or single manifest), never overwriting official IDs.
    async fn import_engine_catalog_json(
        &self,
        raw: String,
        on_conflict: ConflictPolicy,
    ) -> Result<ImportReport> {
        let report = self
            .spawn_blocking(move || {
                let manifests = catalog_sources::parse_import_json(&raw)?;
                catalog_sources::import_manifests(manifests, on_conflict)
            })
            .await
            .context("importing catalog JSON stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(report)
    }

    /// Export user-added emulators (and optionally installed emulators) as a
    /// shareable schema-v2 JSON catalog string.
    async fn export_engine_catalog_json(&self, include_all_installed: bool) -> Result<String> {
        self.spawn_blocking(move || {
            let catalog = catalog_sources::export_user_catalog(include_all_installed);
            serde_json::to_string_pretty(&catalog).context("serializing catalog JSON")
        })
        .await
        .context("exporting catalog JSON stopped")?
    }

    /// Read a local JSON catalog file and import its manifests without
    /// overwriting official IDs.
    pub async fn import_engine_catalog_file(
        &self,
        path: PathBuf,
        on_conflict: ConflictPolicy,
    ) -> Result<ImportReport> {
        let raw = self
            .spawn_blocking(move || {
                std::fs::read_to_string(&path)
                    .with_context(|| format!("reading {}", path.display()))
            })
            .await
            .context("reading catalog file stopped")??;
        self.import_engine_catalog_json(raw, on_conflict).await
    }

    /// Export user-added emulators directly to a local JSON file.
    pub async fn export_engine_catalog_file(
        &self,
        dest: PathBuf,
        include_all_installed: bool,
    ) -> Result<()> {
        let json = self
            .export_engine_catalog_json(include_all_installed)
            .await?;
        self.spawn_blocking(move || {
            std::fs::write(&dest, json).with_context(|| format!("writing {}", dest.display()))
        })
        .await
        .context("writing catalog file stopped")??;
        Ok(())
    }

    /// Inspect a GitHub, GitLab, or Forgejo repository URL and suggest the
    /// best release asset regex and checksum matcher for this host.
    pub async fn probe_emulator_repo(
        &self,
        url: &str,
        channel: ReleaseChannel,
    ) -> Result<ProbeResult> {
        let parsed = probe::parse_repo_url(url)?;
        probe::inspect_repo(&parsed, channel, Host::current()).await
    }

    /// Override (or clear with `None`) the release channel tracked for `engine`.
    pub async fn set_engine_channel(
        &self,
        engine: &str,
        channel: Option<ReleaseChannel>,
    ) -> Result<()> {
        let id = engine.to_string();
        self.spawn_blocking(move || install::set_channel_override(&id, channel))
            .await
            .context("saving channel override stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Override (or clear with `None`) track-only mode for `engine`.
    pub async fn set_engine_track_only(
        &self,
        engine: &str,
        track_only: Option<bool>,
    ) -> Result<()> {
        let id = engine.to_string();
        self.spawn_blocking(move || install::set_track_only_override(&id, track_only))
            .await
            .context("saving track-only override stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Adopt an existing external portable emulator folder for 1-click
    /// in-place updates while preserving BIOS, saves, and user folders.
    pub async fn adopt_external_portable(
        &self,
        engine: &str,
        dir: PathBuf,
        program: PathBuf,
        version: Option<String>,
        extra_preserve: Vec<String>,
    ) -> Result<ExternalPortableInstall> {
        let id = engine.to_string();
        let app = self.settings.app();
        let adopted = self
            .spawn_blocking(move || {
                install::adopt_external_portable(&id, dir, program, version, extra_preserve, &app)
            })
            .await
            .context("adopting portable folder stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(adopted)
    }

    /// Stop tracking an adopted external portable folder (files remain intact).
    pub async fn detach_external_portable(&self, engine: &str) -> Result<()> {
        let id = engine.to_string();
        self.spawn_blocking(move || install::detach_external_portable(&id))
            .await
            .context("detaching portable folder stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Update an adopted external portable folder in-place while preserving
    /// BIOS, saves, configs, and portable folders.
    pub async fn update_external_portable(
        &self,
        engine: &str,
        release: Option<Release>,
        ctx: &OpContext,
    ) -> Result<Option<(ExternalPortableInstall, InPlaceUpdateReport)>> {
        let manifest = irori_engines::engine(engine).context("unknown emulator")?;
        let state = self
            .spawn_blocking(irori_engines::state::load)
            .await
            .unwrap_or_default();
        let external = state
            .external_portables
            .get(engine)
            .cloned()
            .context("no adopted portable folder for this emulator")?;
        let channel_override = state.channel_overrides.get(engine).copied();
        let release = match release {
            Some(r) => r,
            None => releases::list_for_channel(
                &manifest,
                channel_override,
                false,
                irori_core::github_releases::CheckKind::Manual,
            )
            .await?
            .into_iter()
            .next()
            .with_context(|| format!("{} has no download for this computer", manifest.name))?,
        };
        let app = self.settings.app();
        let result =
            install::install_external_portable(&manifest, &release, &external, &app, ctx).await;
        self.bus.emit(Event::EnginesChanged);
        result
    }

    /// Switch `engine` back to its previous managed version still on disk
    /// (preserving all saves, BIOS, and settings in `<data>/engines/home/<id>/`).
    pub async fn rollback_engine(&self, engine: &str) -> Result<Option<String>> {
        let id = engine.to_string();
        let rolled = self
            .spawn_blocking(move || install::rollback(&id))
            .await
            .context("rolling back emulator stopped")??;
        if rolled.is_some() {
            self.bus.emit(Event::EnginesChanged);
        }
        Ok(rolled)
    }

    /// Inspect a user-picked folder (either a single portable emulator folder
    /// or a multi-emulator root such as `D:\Emulators`, Issue #708) and return
    /// all recognized portable emulators on demand.
    pub async fn inspect_portable_path(&self, dir: PathBuf) -> Vec<DetectedPortable> {
        let app = self.settings.app();
        self.spawn_blocking(move || detect::scan_emulators_root(&dir, &app))
            .await
            .unwrap_or_default()
    }

    /// Adopt every recognized portable emulator inside `folder` (and optionally
    /// save `folder` as `iroriEmulatorsFolder` for future on-demand rescans,
    /// zero background polling).
    pub async fn adopt_emulators_folder(
        &self,
        folder: PathBuf,
        save_root: bool,
    ) -> Result<Vec<DetectedPortable>> {
        if save_root {
            let saved = folder.display().to_string();
            let s = self.settings.clone();
            self.spawn_blocking(move || s.update_app(|a| a.emulators_folder = saved))
                .await
                .context("saving emulators folder stopped")?;
        }
        let app = self.settings.app();
        let adopted = self
            .spawn_blocking(move || -> Result<Vec<DetectedPortable>> {
                let detected = detect::scan_emulators_root(&folder, &app);
                let mut done = Vec::new();
                for det in detected {
                    if det.safe_for_inplace {
                        install::adopt_external_portable(
                            &det.engine_id,
                            det.dir.clone(),
                            det.program.clone(),
                            None,
                            Vec::new(),
                            &app,
                        )?;
                    } else {
                        install::set_custom(&det.engine_id, Some(&det.program))?;
                        install::set_preferred(&det.engine_id, "custom")?;
                    }
                    done.push(det);
                }
                Ok(done)
            })
            .await
            .context("adopting emulators folder stopped")??;
        if !adopted.is_empty() {
            self.bus.emit(Event::EnginesChanged);
        }
        Ok(adopted)
    }

    /// Clear the saved portable emulators root folder (`iroriEmulatorsFolder`).
    #[cfg(test)]
    async fn clear_emulators_folder(&self) -> Result<()> {
        let s = self.settings.clone();
        self.spawn_blocking(move || s.update_app(|a| a.emulators_folder.clear()))
            .await
            .context("clearing emulators folder stopped")?;
        self.bus.emit(Event::EnginesChanged);
        Ok(())
    }

    /// Scan the saved `iroriEmulatorsFolder` once on demand, adopting any newly
    /// found portable emulators whose engine is not already installed.
    pub async fn scan_emulators_folder(&self) -> Result<Vec<DetectedPortable>> {
        let app = self.settings.app();
        let raw = app.emulators_folder.trim().to_string();
        if raw.is_empty() {
            return Ok(Vec::new());
        }
        let root = irori_core::paths::expand_home(&raw);
        let newly_adopted = self
            .spawn_blocking(move || -> Result<Vec<DetectedPortable>> {
                let state = irori_engines::state::load();
                let detected = detect::scan_emulators_root(&root, &app);
                let mut added = Vec::new();
                for det in detected {
                    let already_tracked = state.external_portables.contains_key(&det.engine_id)
                        || state.custom.contains_key(&det.engine_id)
                        || state
                            .managed
                            .get(&det.engine_id)
                            .is_some_and(|v| !v.is_empty());
                    if already_tracked {
                        continue;
                    }
                    if det.safe_for_inplace {
                        install::adopt_external_portable(
                            &det.engine_id,
                            det.dir.clone(),
                            det.program.clone(),
                            None,
                            Vec::new(),
                            &app,
                        )?;
                    } else {
                        install::set_custom(&det.engine_id, Some(&det.program))?;
                        install::set_preferred(&det.engine_id, "custom")?;
                    }
                    added.push(det);
                }
                Ok(added)
            })
            .await
            .context("scanning emulators folder stopped")??;
        if !newly_adopted.is_empty() {
            self.bus.emit(Event::EnginesChanged);
        }
        Ok(newly_adopted)
    }

    /// Register a user-chosen executable (`Choose program…`): when its folder
    /// is a safe portable copy (has portable markers/saves/BIOS and passes
    /// `fs_guard`), promote it to `ExternalPortable` for safe 1-click updates
    /// and return `Ok(true)`; otherwise record it as `Origin::Custom` and
    /// return `Ok(false)`.
    pub async fn register_program_or_adopt_portable(
        &self,
        engine: &str,
        program: PathBuf,
    ) -> Result<bool> {
        let id = engine.to_string();
        let app = self.settings.app();
        let adopted_portable = self
            .spawn_blocking(move || -> Result<bool> {
                if let Some(manifest) = irori_engines::engine(&id)
                    && let Some(dir) =
                        detect::detect_portable_for_program(&manifest, &program, &app)
                {
                    install::adopt_external_portable(&id, dir, program, None, Vec::new(), &app)?;
                    return Ok(true);
                }
                install::set_custom(&id, Some(&program))?;
                install::set_preferred(&id, "custom")?;
                Ok(false)
            })
            .await
            .context("registering emulator program stopped")??;
        self.bus.emit(Event::EnginesChanged);
        Ok(adopted_portable)
    }

    /// Collect every managed version of `engine` currently pinned by any
    /// per-game override (`iroriEngineVersion = "managed:<ver>"`) so automatic
    /// pruning never deletes a game-pinned build.
    pub(crate) async fn pinned_engine_versions(&self, engine: &str) -> BTreeSet<String> {
        let target = engine.to_string();
        self.spawn_blocking(move || scan_pinned_versions(&target))
            .await
            .unwrap_or_default()
    }
}

fn scan_pinned_versions(engine: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let dir = Paths::get().config.join("games");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let Ok(Some(val)) = json_store::read::<Value>(&path) else {
            continue;
        };
        let Some(pin) = val
            .get("iroriEngineVersion")
            .or_else(|| val.get("emberEngineVersion"))
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("managed:"))
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let pinned_engine = val
            .get("iroriEngine")
            .or_else(|| val.get("emberEngine"))
            .and_then(Value::as_str)
            .unwrap_or("");
        // When `iroriEngine` is explicitly set to another emulator, skip;
        // when omitted (inherits system default), protect the version conservatively.
        let base_engine = pinned_engine.split(':').next().unwrap_or("");
        if base_engine.is_empty() || base_engine == engine {
            out.insert(pin.to_string());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn service_catalog_import_export_channel_and_pin_scan() {
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        let json = serde_json::json!({
            "schemaVersion": 2,
            "engines": [{
                "id": "custom-svc-emu",
                "name": "SvcEmu",
                "license": "MIT",
                "systems": ["nes"],
                "sources": [{
                    "type": "github",
                    "repo": "example/svc-emu",
                    "assets": { "linux-x86_64": "^svc\\.AppImage$", "windows-x86_64": "^svc\\.zip$" }
                }],
                "portableLayout": {
                    "kind": "inPlaceData",
                    "linkDirs": ["saves"],
                    "preserveFiles": ["svc.ini"]
                }
            }]
        })
        .to_string();

        let report = backend
            .import_engine_catalog_json(json, ConflictPolicy::Skip)
            .await
            .unwrap();
        assert_eq!(report.imported, ["custom-svc-emu"]);

        backend
            .set_engine_channel("custom-svc-emu", Some(ReleaseChannel::Prerelease))
            .await
            .unwrap();
        backend
            .set_engine_track_only("custom-svc-emu", Some(true))
            .await
            .unwrap();

        let statuses = backend.engine_statuses().await;
        let st = statuses
            .iter()
            .find(|s| s.manifest.id == "custom-svc-emu")
            .unwrap();
        assert_eq!(st.effective_channel, ReleaseChannel::Prerelease);
        assert!(st.channel_overridden);
        assert!(st.effective_track_only);

        let exported = backend.export_engine_catalog_json(false).await.unwrap();
        assert!(exported.contains("custom-svc-emu"));

        // Verify game pin scanning protects managed versions pinned by a game.
        let game_cfg = Paths::get().config.join("games/test-pin.json");
        json_store::write(
            &game_cfg,
            &serde_json::json!({
                "iroriEngine": "pcsx2",
                "iroriEngineVersion": "managed:2.0.0"
            }),
        )
        .unwrap();
        let pinned = backend.pinned_engine_versions("pcsx2").await;
        assert!(pinned.contains("2.0.0"));
        assert!(
            !backend
                .pinned_engine_versions("dolphin")
                .await
                .contains("2.0.0")
        );
        let _ = std::fs::remove_file(&game_cfg);

        backend
            .remove_custom_engine("custom-svc-emu")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn register_program_promotes_portable_and_root_scan_adopts_all() {
        crate::tests::isolate_paths();
        let backend = Backend::start_for_tests(|_, _| Vec::new()).unwrap();
        let tmp = tempfile::tempdir().unwrap();

        let pcsx2_dir = tmp.path().join("Emulators").join("PCSX2");
        std::fs::create_dir_all(pcsx2_dir.join("bios")).unwrap();
        let pcsx2_exe = pcsx2_dir.join(if cfg!(windows) {
            "pcsx2-qt.exe"
        } else if cfg!(target_os = "macos") {
            "PCSX2.app"
        } else {
            "pcsx2-v2.0.0-linux-appimage-x64-Qt.AppImage"
        });
        if cfg!(target_os = "macos") {
            std::fs::create_dir_all(&pcsx2_exe).unwrap();
        } else {
            std::fs::write(&pcsx2_exe, b"bin").unwrap();
        }

        let promoted = backend
            .register_program_or_adopt_portable("pcsx2", pcsx2_exe.clone())
            .await
            .unwrap();
        assert!(
            promoted,
            "portable folder with bios/ promotes to ExternalPortable"
        );

        let bare_dir = tmp.path().join("BareDolphin");
        std::fs::create_dir_all(&bare_dir).unwrap();
        let bare_exe = bare_dir.join("Dolphin.exe");
        std::fs::write(&bare_exe, b"bin").unwrap();
        let promoted_bare = backend
            .register_program_or_adopt_portable("dolphin", bare_exe)
            .await
            .unwrap();
        assert!(
            !promoted_bare,
            "bare folder without portable data stays Origin::Custom"
        );

        backend.detach_external_portable("pcsx2").await.unwrap();
        let adopted = backend
            .adopt_emulators_folder(tmp.path().join("Emulators"), true)
            .await
            .unwrap();
        assert!(adopted.iter().any(|d| d.engine_id == "pcsx2"));
        assert!(!backend.settings.app().emulators_folder.is_empty());

        backend.clear_emulators_folder().await.unwrap();
        assert!(backend.settings.app().emulators_folder.is_empty());
        backend.detach_external_portable("pcsx2").await.unwrap();
        let _ = backend.set_engine_program("dolphin", None).await;
    }
}
