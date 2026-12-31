//! Local desktop bindings. Never restore one against changed code or consent.
use crate::consent::{ConsentStore, ExtensionGrant, sha256_hex};
use anyhow::Result;
use irori_core_io::json_store;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub extension: String,
    pub action: String,
    pub label: String,
    grant: String,
}
pub type Slots = [Option<Binding>; 3];
impl Binding {
    pub fn for_grant(g: &ExtensionGrant, action: String, label: String) -> Result<Self> {
        Ok(Self {
            extension: g.ext_id.clone(),
            action,
            label,
            grant: sha256_hex(&serde_json::to_vec(g)?),
        })
    }
    fn accepts(&self, g: &ExtensionGrant) -> bool {
        self.extension == g.ext_id
            && serde_json::to_vec(g).is_ok_and(|v| self.grant == sha256_hex(&v))
    }
}
impl ConsentStore {
    fn keys_path(&self) -> PathBuf {
        self.layout()
            .config_dir
            .join("state/extension-shortcuts.json")
    }
    pub fn desktop_shortcuts(&self) -> Result<Slots> {
        let path = self.keys_path();
        if !path.try_exists()? {
            return Ok(Slots::default());
        }
        let meta = std::fs::symlink_metadata(&path)?;
        anyhow::ensure!(
            meta.is_file() && meta.len() <= 16384,
            "invalid shortcut file"
        );
        let mut keys: Slots = json_store::read(&path)?.unwrap_or_default();
        for slot in &mut keys {
            if let Some(binding) = &slot
                && !self.read_grant(&binding.extension)?.is_some_and(|g| {
                    binding.accepts(&g) && self.ensure_allowed(&g.ext_id, &g.version).is_ok()
                })
            {
                *slot = None;
            }
        }
        Ok(keys)
    }
    pub fn save_desktop_shortcuts(&self, keys: &Slots) -> Result<()> {
        json_store::write(&self.keys_path(), keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExtensionKind, ExtensionStorageLayout};
    #[test]
    fn persistent_binding_follows_the_reviewed_grant_only() {
        let root = tempfile::tempdir().unwrap();
        let store = ConsentStore::new(ExtensionStorageLayout::under(root.path()));
        let dir = root.path().join("community.keys");
        crate::handle_ext_new(&dir, ExtensionKind::UiSlot).unwrap();
        let (_, grant) = store.install_with_consent(&dir).unwrap();
        let binding = Binding::for_grant(&grant, "show".into(), "Show".into()).unwrap();
        let mut modified = grant.clone();
        modified.revoked_hosts.push("https://example.org".into());
        assert!(!binding.accepts(&modified));
        modified = grant.clone();
        modified.bundle_sha256.clear();
        assert!(!binding.accepts(&modified));
        let keys = [Some(binding), None, None];
        store.save_desktop_shortcuts(&keys).unwrap();
        assert_eq!(store.desktop_shortcuts().unwrap(), keys);
    }
}
