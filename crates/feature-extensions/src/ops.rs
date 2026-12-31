//! Off-UI-thread operations for installing, enabling, toggling, revoking,
//! upgrading, and uninstalling declarative Packs and Functional Extensions.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, Runner};
use irori_extensions::{
    ConsentStore, DevSessionConsent, ExtensionConsentReport, ExtensionGrant,
    ExtensionStorageLayout, HostCapabilities, PermissionDiff, StagedExtensionCandidate,
    UpgradeOutcome, inspect_local_extension, list_installed_extensions, load_extension_dir,
    sha256_hex,
};
use irori_packs::{InstalledPack, PacksService};
use irori_services::{Backend, UnregisterStoreResult};
use irori_ui::store_ports::{ExtStoreSource, ExtensionStoreBuilder};

use crate::model::AddonsSnapshot;

/// Resolve the shared [`ConsentStore`] attached to `backend.ext_host`, falling
/// back to a layout rooted at `Paths::get()`.
pub fn consent_store(backend: &Backend) -> Arc<ConsentStore> {
    backend.ext_host.consent_store().unwrap_or_else(|| {
        let store = Arc::new(ConsentStore::new(ExtensionStorageLayout::from_paths(
            Paths::get(),
        )));
        backend.ext_host.set_consent_store(Arc::clone(&store));
        store
    })
}

/// Resolve the shared [`HostCapabilities`] attached to `backend.ext_host`.
pub fn host_capabilities(backend: &Backend) -> Arc<HostCapabilities> {
    backend.ext_host.host_capabilities().unwrap_or_else(|| {
        let caps = Arc::new(HostCapabilities::from_paths(Paths::get()));
        backend.ext_host.set_host_capabilities(Arc::clone(&caps));
        caps
    })
}

/// Construct a [`PacksService`] rooted at `<data>/packs` and `<cache>/pack-trials`.
pub fn packs_service() -> PacksService {
    let paths = Paths::get();
    PacksService::with_cache_root(paths.data.join("packs"), paths.cache.clone())
}

/// Load installed extensions, installed declarative packs, active pack slots,
/// safe-mode suppression, and kill-switch state strictly off the UI thread.
pub async fn load_snapshot(backend: Backend) -> AddonsSnapshot {
    let app = backend.settings.app();
    let enabled = app.enabled_extensions.clone();
    let active_desktop = app
        .ui
        .pack_slots
        .effective_desktop_pack()
        .map(str::to_string);
    let active_bp = app
        .ui
        .pack_slots
        .effective_bigpicture_pack()
        .map(str::to_string);
    let suppressed = backend.boot_guard.is_suppressed() || backend.ext_host.is_suppressed();
    let auto_disabled_ids = backend.ext_host.auto_disabled_extensions();
    let dev_extensions = backend.ext_host.dev_session_extensions();
    let consent = consent_store(&backend);
    let auto_for_scan = auto_disabled_ids.clone();

    backend
        .spawn_blocking(move || {
            let mut extensions =
                list_installed_extensions(&consent, &enabled, &auto_for_scan, suppressed);
            for (manifest, grant) in dev_extensions {
                if extensions.iter().any(|e| e.manifest.id == manifest.id) {
                    continue;
                }
                let auto_disabled = auto_for_scan.iter().any(|id| id == &manifest.id);
                let status = if suppressed {
                    irori_extensions::ExtensionStatus::Suppressed
                } else if auto_disabled {
                    irori_extensions::ExtensionStatus::AutoDisabled
                } else {
                    irori_extensions::ExtensionStatus::Active
                };
                extensions.push(irori_extensions::InstalledExtensionInfo {
                    bundle_sha256: grant.bundle_sha256.clone(),
                    manifest,
                    bundle_dir: PathBuf::new(),
                    grant: Some(grant),
                    pending_upgrade: None,
                    enabled: true,
                    auto_disabled,
                    suppressed,
                    status,
                });
            }
            extensions.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
            let packs = packs_service().list_installed();
            AddonsSnapshot {
                extensions,
                packs,
                active_desktop_pack: active_desktop,
                active_bp_pack: active_bp,
                suppressed,
                auto_disabled_ids,
            }
        })
        .await
        .unwrap_or_default()
}

/// Inspect a local `.irori-ext.zip` archive or unpacked folder off the UI thread.
pub async fn inspect_extension_source(
    path: PathBuf,
    backend: Backend,
) -> Result<StagedExtensionCandidate> {
    let consent = consent_store(&backend);
    backend
        .spawn_blocking(move || inspect_local_extension(&path, &consent))
        .await
        .context("inspect extension task failed")?
}

/// Install a local `.irori-pack.zip` archive off the UI thread.
pub async fn install_pack_archive(path: PathBuf, backend: Backend) -> Result<InstalledPack> {
    backend
        .spawn_blocking(move || packs_service().install_zip(&path))
        .await
        .context("install pack task failed")?
}

/// Uninstall an installed declarative pack and scrub orphaned `pack_slots`.
pub async fn uninstall_pack(pack_id: String, backend: Backend) -> Result<()> {
    let id = pack_id.clone();
    backend
        .spawn_blocking(move || packs_service().uninstall(&id))
        .await
        .context("uninstall pack task failed")??;
    backend.settings.update_app(|s| {
        irori_packs::clear_orphaned_pack_refs(&mut s.ui.pack_slots, &pack_id);
    });
    Ok(())
}

/// Outcome of enabling or disabling an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToggleOutcome {
    Enabled,
    Disabled,
    DeferredRunningGames(Vec<String>),
}

fn verify_dir_matches_reviewed_report(
    dir: &std::path::Path,
    expected: &ExtensionConsentReport,
) -> Result<(irori_extensions::ExtensionManifest, String)> {
    let (manifest, bundle) = load_extension_dir(dir)?;
    if manifest.id != expected.ext_id {
        bail!(
            "extension ID changed on disk after consent review (expected `{}`, got `{}`)",
            expected.ext_id,
            manifest.id
        );
    }
    let actual_sha = sha256_hex(bundle.as_bytes());
    if actual_sha != expected.bundle_sha256 {
        bail!(
            "extension `{}` changed on disk after consent review (SHA-256 mismatch); re-inspect before approving",
            expected.ext_id
        );
    }
    let diff = PermissionDiff::compute(&expected.permissions, &manifest.permissions);
    if !diff.is_empty() {
        bail!(
            "extension `{}` permissions changed on disk after consent review; re-inspect before approving",
            expected.ext_id
        );
    }
    Ok((manifest, bundle))
}

/// Install (or approve-upgrade) a reviewed extension candidate, enable it in
/// `AppSettings::enabled_extensions`, and hot-register its `DynStore` if it
/// declares `store_adapter`.
pub async fn approve_and_install_extension(
    candidate: StagedExtensionCandidate,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<ExtensionGrant> {
    let ext_id = candidate.report.ext_id.clone();
    let is_store = candidate.report.permissions.store_adapter;
    let consent = consent_store(&backend);
    let staging = candidate.staging_dir.clone();
    let is_upgrade = candidate.is_upgrade;
    let expected = candidate.report.clone();

    let grant = backend
        .spawn_blocking(move || {
            let res = verify_dir_matches_reviewed_report(&staging, &expected).and_then(|_| {
                if is_upgrade {
                    match consent.stage_upgrade(&staging)? {
                        UpgradeOutcome::Applied { grant, .. } => Ok(grant),
                        UpgradeOutcome::PendingConsent { .. } => {
                            consent.approve_pending_upgrade(&ext_id)
                        }
                    }
                } else {
                    consent.install_with_consent(&staging).map(|(_, g)| g)
                }
            });
            candidate.cleanup();
            res
        })
        .await
        .context("install extension task failed")??;

    backend
        .stores_registry()
        .set_pending_consent(&grant.ext_id, false);
    enable_in_settings(&backend, &grant.ext_id, true);
    backend.ext_host.reset_kill_switch(&grant.ext_id);

    if is_upgrade {
        backend.ext_host.unload_extension(&grant.ext_id).await?;
        if let Some(runner) = Runner::extension(&grant.ext_id)
            && let Err(e) = backend.stores_registry().unregister_store(&runner).await
        {
            tracing::warn!(
                ext_id = %grant.ext_id,
                "unregister previous extension store during upgrade: {e:#}"
            );
        }
    }

    if is_store && !backend.ext_host.is_suppressed() {
        register_installed_store(&grant.ext_id, &backend, port).await?;
    }
    Ok(grant)
}

/// Enable or disable an installed extension live.
pub async fn toggle_extension(
    ext_id: String,
    enable: bool,
    is_store_adapter: bool,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<ToggleOutcome> {
    if enable {
        let consent = consent_store(&backend);
        let check_id = ext_id.clone();
        let (manifest, bundle, _grant) = backend
            .spawn_blocking(move || consent.verify_installed_before_spawn(&check_id))
            .await
            .context("verify extension grant task failed")??;
        backend.ext_host.reset_kill_switch(&ext_id);
        if is_store_adapter && !backend.ext_host.is_suppressed() {
            register_installed_store(&ext_id, &backend, port).await?;
        } else if !backend.ext_host.is_suppressed() {
            backend.ext_host.register_extension(
                irori_extensions::DEFAULT_SLOT_ID,
                manifest,
                bundle,
            );
        }
        enable_in_settings(&backend, &ext_id, true);
        Ok(ToggleOutcome::Enabled)
    } else {
        if is_store_adapter
            && let Some(runner) = Runner::extension(&ext_id)
            && let UnregisterStoreResult::DeferredRunningGames(running) =
                backend.stores_registry().unregister_store(&runner).await?
        {
            let names = running
                .into_iter()
                .map(|g| g.app_name.to_string())
                .collect();
            return Ok(ToggleOutcome::DeferredRunningGames(names));
        }
        enable_in_settings(&backend, &ext_id, false);
        backend.ext_host.clear_dev_session_grant(&ext_id);
        backend.ext_host.unload_extension(&ext_id).await?;
        Ok(ToggleOutcome::Disabled)
    }
}

/// Revoke or restore a single `https://` host on an installed extension and
/// recycle its worker/store immediately so the change takes effect right away.
pub async fn set_host_revoked(
    ext_id: String,
    host: String,
    revoke: bool,
    is_store_adapter: bool,
    is_enabled: bool,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<ExtensionGrant> {
    let grant = if let Some(mut dev_grant) = backend.ext_host.dev_session_grant(&ext_id) {
        if revoke {
            if !dev_grant.revoked_hosts.contains(&host) {
                dev_grant.revoked_hosts.push(host);
            }
        } else {
            dev_grant.revoked_hosts.retain(|h| h != &host);
        }
        backend.ext_host.set_dev_session_grant(dev_grant.clone());
        dev_grant
    } else {
        let consent = consent_store(&backend);
        let id = ext_id.clone();
        backend
            .spawn_blocking(move || {
                if revoke {
                    consent.revoke_host(&id, &host)
                } else {
                    consent.restore_host(&id, &host)
                }
            })
            .await
            .context("update host grant task failed")??
    };

    backend.ext_host.unload_extension(&ext_id).await?;
    if is_store_adapter && is_enabled && !backend.ext_host.is_suppressed() {
        if let Some(runner) = Runner::extension(&ext_id)
            && let Err(e) = backend.stores_registry().unregister_store(&runner).await
        {
            tracing::warn!(
                ext_id,
                "unregister extension store during host change: {e:#}"
            );
        }
        register_installed_store(&ext_id, &backend, port).await?;
    }
    Ok(grant)
}

/// Approve or discard a staged `.pending/<ext_id>` permission-escalating upgrade.
pub async fn resolve_pending_upgrade(
    ext_id: String,
    approve: bool,
    is_store_adapter: bool,
    is_enabled: bool,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let consent = consent_store(&backend);
    let id = ext_id.clone();
    backend
        .spawn_blocking(move || -> Result<()> {
            if approve {
                consent.approve_pending_upgrade(&id)?;
            } else {
                consent.discard_pending_upgrade(&id)?;
            }
            Ok(())
        })
        .await
        .context("resolve pending upgrade task failed")??;
    backend
        .stores_registry()
        .set_pending_consent(&ext_id, false);
    if approve && is_enabled {
        backend.ext_host.unload_extension(&ext_id).await?;
        if is_store_adapter && !backend.ext_host.is_suppressed() {
            if let Some(runner) = Runner::extension(&ext_id)
                && let Err(e) = backend.stores_registry().unregister_store(&runner).await
            {
                tracing::warn!(ext_id, "unregister extension store during upgrade: {e:#}");
            }
            register_installed_store(&ext_id, &backend, port).await?;
        }
    }
    Ok(())
}

/// Reset the 3-in-60s crash kill-switch for `ext_id` and re-register its store
/// if it is enabled.
pub async fn reset_kill_switch(
    ext_id: String,
    is_store_adapter: bool,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let consent = consent_store(&backend);
    let check_id = ext_id.clone();
    backend
        .spawn_blocking(move || consent.verify_installed_before_spawn(&check_id).map(|_| ()))
        .await
        .context("verify extension grant task failed")??;
    backend.ext_host.reset_kill_switch(&ext_id);
    if is_store_adapter && !backend.ext_host.is_suppressed() {
        register_installed_store(&ext_id, &backend, port).await?;
    }
    enable_in_settings(&backend, &ext_id, true);
    Ok(())
}

/// Uninstall an extension cleanly via [`HostCapabilities::uninstall_extension`],
/// unregistering any store adapter first (refusing while games are running)
/// while preserving installed games, playtime, and user settings.
pub async fn uninstall_extension(
    ext_id: String,
    is_store_adapter: bool,
    backend: Backend,
) -> Result<ToggleOutcome> {
    if is_store_adapter
        && let Some(runner) = Runner::extension(&ext_id)
        && let UnregisterStoreResult::DeferredRunningGames(running) =
            backend.stores_registry().unregister_store(&runner).await?
    {
        let names = running
            .into_iter()
            .map(|g| g.app_name.to_string())
            .collect();
        return Ok(ToggleOutcome::DeferredRunningGames(names));
    }
    let was_dev_session = backend.ext_host.dev_session_grant(&ext_id).is_some();
    enable_in_settings(&backend, &ext_id, false);
    backend.ext_host.clear_dev_session_grant(&ext_id);
    backend.ext_host.reset_kill_switch(&ext_id);
    backend.ext_host.unload_extension(&ext_id).await?;
    if !was_dev_session {
        let caps = host_capabilities(&backend);
        let id = ext_id.clone();
        backend
            .spawn_blocking(move || caps.uninstall_extension(&id))
            .await
            .context("uninstall extension task failed")??;
    }
    backend
        .stores_registry()
        .set_pending_consent(&ext_id, false);
    Ok(ToggleOutcome::Disabled)
}

/// Inspect a `--ext-dev <dir>` directory off the UI thread and return its
/// ephemeral consent report without touching `grants.json`.
pub async fn inspect_dev_extension(
    dir: PathBuf,
    backend: Backend,
) -> Result<ExtensionConsentReport> {
    backend
        .spawn_blocking(move || {
            let (manifest, bundle) = load_extension_dir(&dir)?;
            let sha = sha256_hex(bundle.as_bytes());
            Ok(ExtensionConsentReport::build(&manifest, sha, None))
        })
        .await
        .context("inspect dev extension task failed")?
}

/// Approve a `--ext-dev <dir>` extension in memory (never writes `grants.json`)
/// after confirming its bundle SHA-256 and permissions still match the reviewed
/// `expected` consent report, and register its `DynStore` if it declares
/// `store_adapter`.
pub async fn approve_dev_extension(
    dir: PathBuf,
    expected: ExtensionConsentReport,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<ExtensionConsentReport> {
    let dir_clone = dir.clone();
    let (report, manifest, bundle) = backend
        .spawn_blocking(move || -> Result<_> {
            let (manifest, bundle) = verify_dir_matches_reviewed_report(&dir_clone, &expected)?;
            let mut session = DevSessionConsent::new();
            let report = session.approve(&dir_clone)?;
            if report.bundle_sha256 != expected.bundle_sha256
                || !PermissionDiff::compute(&expected.permissions, &report.permissions).is_empty()
            {
                bail!(
                    "dev extension `{}` changed on disk after consent review",
                    expected.ext_id
                );
            }
            Ok((report, manifest, bundle))
        })
        .await
        .context("approve dev extension task failed")??;

    let grant = ExtensionGrant {
        ext_id: manifest.id.clone(),
        version: manifest.version.clone(),
        bundle_sha256: report.bundle_sha256.clone(),
        granted_permissions: manifest.permissions.clone(),
        revoked_hosts: Vec::new(),
        granted_at_unix: 0,
    };
    backend.ext_host.set_dev_session_grant(grant);
    backend.ext_host.register_extension(
        irori_extensions::DEFAULT_SLOT_ID,
        manifest.clone(),
        bundle,
    );

    if manifest.permissions.store_adapter && !backend.ext_host.is_suppressed() {
        let Some(builder) = port else {
            bail!("extension store builder is not wired in this build");
        };
        let b = backend.clone();
        let store = backend
            .spawn_blocking(move || builder(ExtStoreSource::DevDir(dir), &b))
            .await
            .context("build dev extension store task failed")??;
        backend.stores_registry().register_store(store).await?;
    }
    Ok(report)
}

async fn register_installed_store(
    ext_id: &str,
    backend: &Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let Some(builder) = port else {
        return Ok(());
    };
    let id = ext_id.to_string();
    let b = backend.clone();
    let store = backend
        .spawn_blocking(move || builder(ExtStoreSource::Installed(id), &b))
        .await
        .context("build extension store task failed")?
        .with_context(|| format!("build store adapter for extension `{ext_id}`"))?;
    backend.stores_registry().register_store(store).await
}

fn enable_in_settings(backend: &Backend, ext_id: &str, enable: bool) {
    backend.settings.update_app(|s| {
        if enable {
            if !s.enabled_extensions.iter().any(|id| id == ext_id) {
                s.enabled_extensions.push(ext_id.to_string());
            }
        } else {
            s.enabled_extensions.retain(|id| id != ext_id);
        }
    });
}
