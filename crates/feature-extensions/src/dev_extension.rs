//! Live edits are candidates until consent, helper validation and any store
//! checks have succeeded. The old session stays callable during validation.
use anyhow::{Context as _, Result, bail, ensure};
use irori_core::Runner;
use irori_extensions::{
    ExtensionConsentReport, ExtensionGrant, ext_host::development::DevProject, load_extension_dir,
    sha256_hex,
};
use irori_services::{Backend, UnregisterStoreResult};
use irori_ui::store_ports::{ExtStoreSource, ExtensionStoreBuilder};
use std::sync::Arc;

pub(super) fn ensure_active(b: &Backend, id: &str) -> Result<()> {
    ensure!(
        !b.boot_guard.is_suppressed()
            && !b.ext_host.is_suppressed()
            && !b.ext_host.is_auto_disabled(id),
        "extension development is suspended"
    );
    Ok(())
}

pub(super) struct Edit {
    previous: Arc<DevProject>,
    grant: ExtensionGrant,
    candidate: Arc<DevProject>,
    pub report: ExtensionConsentReport,
}

impl Edit {
    fn from_disk(previous: Arc<DevProject>, grant: ExtensionGrant) -> Result<Option<Self>> {
        let (manifest, raw_source) = load_extension_dir(&previous.dir)?;
        let source = irori_extensions::dx::compile_extension_source(&manifest.entry, &raw_source)?;
        ensure!(
            manifest.id == previous.manifest.id && manifest.id == grant.ext_id,
            "extension.json id: restart --ext-dev to change IDs"
        );
        if manifest == previous.manifest && source == previous.source {
            return Ok(None);
        }
        let report =
            ExtensionConsentReport::build(&manifest, sha256_hex(source.as_bytes()), Some(&grant));
        let candidate = Arc::new(DevProject {
            dir: previous.dir.clone(),
            manifest,
            source,
        });
        Ok(Some(Self {
            previous,
            grant,
            candidate,
            report,
        }))
    }

    pub async fn review_update(id: String, b: Backend) -> Result<Option<Self>> {
        ensure_active(&b, &id)?;
        let Some(previous) = b.ext_host.dev_project(&id) else {
            return Ok(None);
        };
        let Some(grant) = b.ext_host.dev_session_grant(&id) else {
            return Ok(None);
        };
        b.spawn_blocking(move || Self::from_disk(previous, grant))
            .await
            .context("read --ext-dev")?
    }

    fn check_session(&self, b: &Backend, approved: bool) -> Result<()> {
        let id = &self.report.ext_id;
        ensure_active(b, id)?;
        ensure!(
            !self.report.requires_consent || approved,
            "review new access before reloading"
        );
        ensure!(
            b.ext_host
                .dev_project(id)
                .is_some_and(|p| Arc::ptr_eq(&p, &self.previous))
                && b.ext_host.dev_session_grant(id).as_ref() == Some(&self.grant),
            "development session or access changed during review"
        );
        Ok(())
    }

    pub async fn apply_update(
        self,
        approved: bool,
        b: Backend,
        port: Option<ExtensionStoreBuilder>,
    ) -> Result<()> {
        self.check_session(&b, approved)?;
        if self.report.requires_consent {
            let checked = self.candidate.clone();
            b.spawn_blocking(move || -> Result<()> {
                let (manifest, raw_source) = load_extension_dir(&checked.dir)?;
                let source =
                    irori_extensions::dx::compile_extension_source(&manifest.entry, &raw_source)?;
                ensure!(
                    manifest == checked.manifest && source == checked.source,
                    "extension changed on disk after consent review. Save again to review the new version"
                );
                Ok(())
            })
            .await
            .context("recheck --ext-dev")??;
        }
        b.ext_host
            .probe_dev_edit(&self.candidate.manifest, &self.candidate.source)
            .await
            .with_context(|| {
                format!(
                    "{}: check the bundle and save again",
                    self.candidate.manifest.entry
                )
            })?;
        let _lock = b.ext_host.dev_edit().await;
        self.check_session(&b, approved)?;
        publish(self.candidate, &self.report, Some(&self.grant), &b, port).await
    }
}

pub(super) async fn publish(
    project: Arc<DevProject>,
    report: &ExtensionConsentReport,
    prior: Option<&ExtensionGrant>,
    b: &Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let grant = ExtensionGrant {
        ext_id: report.ext_id.clone(),
        version: report.version.clone(),
        bundle_sha256: report.bundle_sha256.clone(),
        catalog_zip_sha256: None,
        catalog_manifest_sha256: None,
        granted_permissions: report.permissions.clone(),
        revoked_hosts: prior.map(|g| g.revoked_hosts.clone()).unwrap_or_default(),
        granted_at_unix: 0,
    };
    change_access(project, &grant, b, port).await
}

/// Build the adapter from immutable bytes before changing the live session.
/// Never remove a store while it is in use by a running game.
pub(super) async fn change_access(
    project: Arc<DevProject>,
    grant: &ExtensionGrant,
    b: &Backend,
    port: Option<ExtensionStoreBuilder>,
) -> Result<()> {
    let id = &grant.ext_id;
    ensure_active(b, id)?;
    let next = if project.manifest.permissions.store_adapter {
        let builder = port.context("extension store builder is not wired in this build")?;
        let copy = project.clone();
        let backend = b.clone();
        let store = b
            .spawn_blocking(move || builder(ExtStoreSource::DevSession(copy), &backend))
            .await
            .context("prepare dev store")??;
        ensure!(
            store.runner().extension_id() == Some(id.as_str()),
            "development store ID mismatch"
        );
        Some(store)
    } else {
        None
    };
    let previous = b.ext_host.dev_project(id);
    let registry = b.stores_registry();
    let mut removed = None;
    if previous
        .as_ref()
        .is_some_and(|p| p.manifest.permissions.store_adapter)
    {
        let runner = Runner::extension(id).context("invalid store ID")?;
        removed = b.store(&runner);
        if matches!(
            registry.unregister_store(&runner).await?,
            UnregisterStoreResult::DeferredRunningGames(_)
        ) {
            bail!("close the running game before reloading this store");
        }
    }
    if previous.is_some() {
        b.ext_host.unload_extension(id).await?;
    }
    if let Some(store) = next
        && let Err(err) = registry.register_store(store).await
    {
        if let Some(old) = removed {
            registry
                .register_store(old)
                .await
                .context("restore previous dev store")?;
        }
        if let Some(old) = previous {
            b.ext_host.register_extension(
                irori_extensions::DEFAULT_SLOT_ID,
                old.manifest.clone(),
                old.source.clone(),
            );
        }
        return Err(err);
    }
    b.ext_host.set_dev_session_grant(grant.clone());
    b.ext_host.register_extension(
        irori_extensions::DEFAULT_SLOT_ID,
        project.manifest.clone(),
        project.source.clone(),
    );
    b.ext_host.set_dev_project(project);
    Ok(())
}
