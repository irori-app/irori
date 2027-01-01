//! Off-UI-thread operations for installing, enabling, toggling, revoking,
//! upgrading, and uninstalling declarative Packs and Functional Extensions.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use irori_core::{Paths, Runner};
use irori_extensions::{
    ConsentStore, DevSessionConsent, ExtensionConsentReport, ExtensionGrant,
    ExtensionStorageLayout, HostCapabilities, PermissionDiff, StagedExtensionCandidate,
    inspect_local_extension, list_installed_extensions, load_extension_dir, sha256_hex,
};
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
    let service = backend.packs.clone();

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
            let packs = service.inventory().entries().to_vec();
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

/// Uninstall an installed declarative pack and scrub orphaned `pack_slots`.
pub async fn uninstall_pack(pack_id: String, backend: Backend) -> Result<()> {
    let id = pack_id.clone();
    let service = backend.packs.clone();
    backend
        .spawn_blocking(move || service.uninstall(&id))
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
    if manifest.entry != expected.entry
        || manifest.events != expected.events
        || manifest.version != expected.version
        || manifest.name != expected.name
    {
        bail!("extension manifest changed on disk after consent review");
    }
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
    install_candidate(candidate, backend, port, None).await
}

/// Local imports cannot inherit the provenance of a previously signed archive.
pub(crate) async fn install_candidate(
    candidate: StagedExtensionCandidate,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
    catalog_sha: Option<String>,
) -> Result<ExtensionGrant> {
    let is_store = candidate.report.permissions.store_adapter;
    let consent = consent_store(&backend);
    let is_upgrade = candidate.report.previous.is_some();
    if is_upgrade && let Err(error) = check_idle(&backend, &candidate.report.ext_id) {
        candidate.cleanup();
        return Err(error);
    }
    let grant = backend
        .spawn_blocking(move || {
            let result = match catalog_sha {
                Some(hash) => consent.install_reviewed_from_catalog(
                    &candidate.staging_dir,
                    &candidate.report,
                    &hash,
                ),
                None => consent.install_reviewed(&candidate.staging_dir, &candidate.report),
            };
            candidate.cleanup();
            result
        })
        .await
        .context("install extension task failed")??;

    backend
        .stores_registry()
        .set_pending_consent(&grant.ext_id, false);
    if !is_upgrade {
        enable_in_settings(&backend, &grant.ext_id, true);
        backend.ext_host.reset_kill_switch(&grant.ext_id);
    }

    refresh_installed(&backend, &grant.ext_id, is_store, is_upgrade, port).await?;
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
    let _edit = backend.ext_host.dev_edit().await;
    if enable {
        let manifest = verified_manifest(&ext_id, &backend).await?;
        backend.ext_host.reset_kill_switch(&ext_id);
        if is_store_adapter && !backend.ext_host.is_suppressed() {
            register_installed_store(&ext_id, &backend, port).await?;
        }
        enable_in_settings(&backend, &ext_id, true);
        backend.ext_host.index_installed_subscriptions(manifest);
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
    let _edit = backend.ext_host.dev_edit().await;
    let grant = if let Some(mut dev_grant) = backend.ext_host.dev_session_grant(&ext_id) {
        if revoke {
            if !dev_grant.revoked_hosts.contains(&host) {
                dev_grant.revoked_hosts.push(host);
            }
        } else {
            dev_grant.revoked_hosts.retain(|h| h != &host);
        }
        if let Some(project) = backend.ext_host.dev_project(&ext_id) {
            crate::dev_extension::change_access(project, &dev_grant, &backend, port).await?;
            return Ok(dev_grant);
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
    if is_enabled && backend.ext_host.dev_session_grant(&ext_id).is_none() {
        let manifest = verified_manifest(&ext_id, &backend).await?;
        backend.ext_host.index_installed_subscriptions(manifest);
    }
    Ok(grant)
}

async fn refresh_installed(
    backend: &Backend,
    id: &str,
    store: bool,
    replacing: bool,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    if replacing {
        if let Some(runner) = Runner::extension(id)
            && matches!(
                backend.stores_registry().unregister_store(&runner).await?,
                UnregisterStoreResult::DeferredRunningGames(_)
            )
        {
            bail!(
                "a game started during the update; restart after closing it to load the new version"
            );
        }
        backend.ext_host.unload_extension(id).await?;
    }
    if !backend.ext_host.is_auto_disabled(id)
        && backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|v| v == id)
    {
        if store && !backend.ext_host.is_suppressed() {
            register_installed_store(id, backend, port).await?;
        }
        let manifest = verified_manifest(id, backend).await?;
        backend.ext_host.index_installed_subscriptions(manifest);
    }
    Ok(())
}

fn check_idle(backend: &Backend, id: &str) -> Result<()> {
    if let Some(runner) = Runner::extension(id)
        && backend
            .running_games()
            .iter()
            .any(|game| game.runner == runner)
    {
        bail!("close games using this extension before updating it");
    }
    Ok(())
}

/// Apply only the pending version shown by this dialog. Another review or
/// a change of the active version makes old actions stale.
pub async fn resolve_pending_upgrade(
    report: ExtensionConsentReport,
    approve: bool,
    backend: Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let id = report.ext_id.clone();
    let store = report.permissions.store_adapter;
    if approve {
        check_idle(&backend, &id)?;
    }
    let consent = consent_store(&backend);
    backend
        .spawn_blocking(move || consent.resolve_reviewed_pending(&report, approve))
        .await
        .context("resolve pending upgrade task failed")??;
    backend.stores_registry().set_pending_consent(&id, false);
    if approve {
        refresh_installed(&backend, &id, store, true, port).await?;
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
    let manifest = verified_manifest(&ext_id, &backend).await?;
    backend.ext_host.reset_kill_switch(&ext_id);
    if is_store_adapter && !backend.ext_host.is_suppressed() {
        register_installed_store(&ext_id, &backend, port).await?;
    }
    enable_in_settings(&backend, &ext_id, true);
    backend.ext_host.index_installed_subscriptions(manifest);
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
    let _edit = backend.ext_host.dev_edit().await;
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
        .spawn_blocking(move || DevSessionConsent::initial_report(&dir))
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
    let _edit = backend.ext_host.dev_edit().await;
    crate::dev_extension::ensure_active(&backend, &expected.ext_id)?;
    let consent = consent_store(&backend);
    let (project, report) = backend
        .spawn_blocking(move || -> Result<_> {
            let (manifest, source) = verify_dir_matches_reviewed_report(&dir, &expected)?;
            if ExtensionConsentReport::build(&manifest, expected.bundle_sha256.clone(), None)
                != expected
            {
                bail!("extension manifest changed on disk after consent review");
            }
            if consent.layout().bundle_dir(&manifest.id).try_exists()?
                || consent.read_grant(&manifest.id)?.is_some()
            {
                bail!("use a distinct development ID for an installed extension");
            }
            Ok((
                irori_extensions::ext_host::development::DevProject {
                    dir,
                    manifest,
                    source,
                },
                expected,
            ))
        })
        .await
        .context("approve dev extension task failed")??;
    if backend
        .ext_host
        .dev_session_grant(&project.manifest.id)
        .is_some()
    {
        bail!("development session is already running");
    }
    crate::dev_extension::publish(Arc::new(project), &report, None, &backend, port).await?;
    Ok(report)
}

async fn verified_manifest(
    id: &str,
    backend: &Backend,
) -> Result<irori_extensions::ExtensionManifest> {
    let consent = consent_store(backend);
    let id = id.to_string();
    backend
        .spawn_blocking(move || {
            consent
                .verify_installed_before_spawn(&id)
                .map(|(manifest, _, _)| manifest)
        })
        .await
        .context("verify extension grant task failed")?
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

/// Record critical decisions before unloading live workers. The receipt stays
/// beside the grant even when the next start is offline. Never delete data.
pub(crate) async fn enforce_revocations(
    backend: &Backend,
    installed: &[irori_packs::InstalledAddonRef],
    revoked: &[irori_packs::RevocationEntry],
) -> Result<bool> {
    if revoked.is_empty() {
        return Ok(false);
    }
    let mut changed = false;
    let _edit = backend.ext_host.dev_edit().await;
    for ext in installed.iter().filter(|ext| {
        ext.kind == irori_packs::AddonKind::Extension
            && irori_packs::find_critical_revocation(&ext.id, &ext.version, revoked).is_some()
    }) {
        let store = consent_store(backend);
        let (id, version) = (ext.id.clone(), ext.version.clone());
        let block = backend
            .spawn_blocking(move || store.block_catalog_version(&id, &version))
            .await?;
        let enabled = backend
            .settings
            .app()
            .enabled_extensions
            .iter()
            .any(|id| id == &ext.id);
        if enabled {
            enable_in_settings(backend, &ext.id, false);
        }
        backend.ext_host.clear_dev_session_grant(&ext.id);
        backend.ext_host.unload_extension(&ext.id).await?;
        if let Some(runner) = Runner::extension(&ext.id)
            && let Err(e) = backend.stores_registry().unregister_store(&runner).await
        {
            tracing::warn!("revocation: could not detach adapter: {e:#}");
        }
        changed |= block? || enabled;
    }
    Ok(changed)
}
