//! Check live host grants independently of signed catalog declarations.
pub use irori_addon_options::ExtensionPermissions;

impl super::ExtHostManager {
    /// Recheck the current registration before serving a data request. Mutating
    /// calls also require durable approval of the current version, so a Studio
    /// preview or a development session cannot modify the user's collection.
    /// Call off the foreground thread.
    pub fn accepts_data_call(&self, ctx: &super::ReverseRpcContext, method: &str) -> bool {
        let id = &ctx.key.ext_id;
        if self.is_suppressed() || self.is_auto_disabled(id) || !self.enabled.lock().contains(id) {
            return false;
        }
        let Some(manifest) = self.registered_manifest(&ctx.key) else {
            return false;
        };
        let eff = |base: &ExtensionPermissions| {
            self.host_capabilities()
                .map_or_else(|| base.clone(), |c| c.effective_permissions(id, base))
        };
        let eff_manifest = eff(&manifest.permissions);
        if manifest.version != ctx.manifest.version
            || manifest.id != *id
            || !crate::host_api::library::authorized(&eff_manifest, method)
        {
            return false;
        }
        if crate::host_api::library::is_read_only_library_method(method) {
            return true;
        }
        if self.pool.dev_session_grant(id).is_some() {
            return false;
        }
        self.consent_store().is_some_and(|store| {
            store.ensure_allowed(id, &manifest.version).is_ok()
                && store.read_grant(id).ok().flatten().is_some_and(|g| {
                    g.check_manifest(&manifest).is_ok()
                        && crate::host_api::library::authorized(
                            &eff(&g.granted_permissions),
                            method,
                        )
                })
        })
    }
}
