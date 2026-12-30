//! Keep is a new install. A pending receipt binds the directory rename to
//! the settings commit. Recovery never grants permission or selects a pack.
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use irori_settings_schema::settings::{PackSlotsPrefs, UiPrefs};
use serde::{Deserialize, Serialize};

use crate::{InstalledPack, PacksService, TrialSession, is_valid_pack_id};

const PENDING: &str = ".irori-keep.json";

/// Serialize with all writers of the same settings file. The change must
/// operate on the latest preferences, including edits from another window.
pub trait PackPreferences {
    fn save_slots(&self, change: impl FnOnce(&mut PackSlotsPrefs)) -> Result<()>;
}

/// The profile editor needs the same durability guarantee as Keep, including
/// appearance settings outside the six pack slots.
pub trait AppearancePreferences: PackPreferences {
    /// Commit the selected look and the profile list together. A conflict
    /// returned by the caller must abort before writing or publishing.
    fn save_appearance(&self, change: impl FnOnce(&mut UiPrefs) -> Result<()>) -> Result<()>;
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: String,
    nonce: String,
}

impl Receipt {
    fn tag(&self) -> String {
        format!(".irori-keep-{}", self.nonce)
    }

    fn start(root: &Path, session: &TrialSession) -> Result<Self> {
        fs::create_dir_all(root)?;
        ensure!(fs::symlink_metadata(root)?.is_dir(), "invalid packs root");
        ensure!(is_valid_pack_id(&session.pack_id), "invalid trial id");
        crate::local::check_available(&root.join(&session.pack_id))?;
        let pending = root.join(PENDING);
        crate::local::check_available(&pending).context("another Keep needs recovery")?;
        let receipt = Self {
            id: session.pack_id.clone(),
            nonce: uuid::Uuid::new_v4().to_string(),
        };
        irori_core_io::json_store::write_compact(&pending, &receipt)?;
        Ok(receipt)
    }

    // The tag is created *before* the directory rename, on the destination
    // filesystem. A crash or conflict must never roll back a different install.
    fn finish(&self, root: &Path, committed: bool) -> Result<bool> {
        let mut kept = false;
        let dest = root.join(&self.id);
        if is_directory(&dest)? {
            let tag = dest.join(self.tag());
            match fs::symlink_metadata(&tag) {
                Ok(m) if m.is_file() && m.len() == 0 => {
                    if committed {
                        fs::remove_file(tag)?;
                        kept = true;
                    } else {
                        // Keep any local edits, including ones made after the crash.
                        // Dot directories are outside the installed inventory.
                        let hidden = root.join(format!(".interrupted-{}", self.nonce));
                        crate::local::check_available(&hidden)?;
                        fs::rename(&dest, hidden)?;
                    }
                }
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        fs::remove_file(root.join(PENDING))?;
        Ok(kept)
    }
}

fn is_directory(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) => Ok(m.is_dir()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

impl PacksService {
    /// Before composing the first frame, reconcile only the pending directory.
    /// A committed preference is authoritative. No scan or download on boot.
    pub fn recover_keep(&self, slots: &PackSlotsPrefs) -> Result<Option<String>> {
        let root = self.packs_root();
        let path = root.join(PENDING);
        if !is_directory(root)? || !path.try_exists()? {
            return Ok(None);
        }
        let bytes = crate::validate::read_bounded_no_symlink(&path, 512)?;
        let receipt: Receipt = serde_json::from_slice(&bytes)?;
        ensure!(is_valid_pack_id(&receipt.id), "invalid pending pack id");
        ensure!(
            uuid::Uuid::parse_str(&receipt.nonce)?.to_string() == receipt.nonce,
            "invalid pending nonce"
        );
        let committed = slots.primary_pack.as_ref() == Some(&receipt.id);
        let kept = self.update_inventory(|| receipt.finish(root, committed))?;
        Ok(kept.then_some(receipt.id))
    }

    /// Install from the verified preview, then persist just the requested slots.
    /// The inventory revision is published once, after both operations succeed.
    pub fn keep_trial(
        &self,
        approved: &crate::CatalogPackEntry,
        preferences: &impl PackPreferences,
        customize: impl FnOnce(&mut PackSlotsPrefs),
    ) -> Result<InstalledPack> {
        self.commit_trial(
            |s| {
                ensure!(
                    s.pack_id == approved.id
                        && s.version == approved.version
                        && s.sha256.eq_ignore_ascii_case(&approved.sha256),
                    "trial changed before Keep"
                );
                self.check_pack_requirements(approved)
            },
            |pack| {
                preferences.save_slots(|slots| {
                    customize(slots);
                    crate::composition::PrimarySelection::new(&pack.manifest).apply(slots);
                })
            },
        )
    }

    pub(crate) fn commit_trial(
        &self,
        check: impl FnOnce(&TrialSession) -> Result<()>,
        persist: impl FnOnce(&InstalledPack) -> Result<()>,
    ) -> Result<InstalledPack> {
        let _writer = self.preview_writer()?;
        let session = self
            .active_trial()
            .context("no active trial session to promote")?;
        check(&session)?;
        self.current_teardown_hooks()
            .execute(&crate::TeardownTarget::Trial {
                pack_id: session.pack_id.clone(),
                dir: session.trial_dir.clone(),
            });
        let root = self.packs_root();
        self.update_inventory(|| {
            let receipt = Receipt::start(root, &session)?;
            let result = crate::trial::promote_trial_dir_atomic(
                self.trials_root(),
                root,
                &session,
                &receipt.tag(),
            )
            .and_then(|pack| {
                persist(&pack)?;
                Ok(pack)
            });
            if let Err(e) = receipt.finish(root, result.is_ok()) {
                // Do not report a persisted selection as failed or lose its receipt.
                tracing::warn!("pack Keep cleanup pending for startup: {e:#}");
            }
            if result.is_ok() || !session.trial_dir.try_exists().unwrap_or(true) {
                self.replace_preview(crate::PreviewMode::None);
            }
            result
        })
    }
}
