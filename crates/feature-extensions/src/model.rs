//! Headless state, filtering, permission formatting, and deep-link helpers for
//! the unified Addons screen. Kept GPUI-free so unit tests run directly without
//! opening a window.

use irori_extensions::{
    ExtensionPermissions, ExtensionStatus, InstalledExtensionInfo, PermissionDiff,
};
use irori_packs::{InstalledPack, PackTarget};

/// Active filter tab inside the unified Addons screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AddonsTab {
    #[default]
    All,
    Extensions,
    Packs,
}

irori_ui::theme_destinations! {
    AddonsTab {
        Self::All => "addons.all": Protected(Permission);
        Self::Extensions => "addons.extensions": Protected(Permission);
        Self::Packs => "addons.packs": Protected(Recovery);
    }
}

impl AddonsTab {
    pub const ALL: [AddonsTab; 3] = [AddonsTab::All, AddonsTab::Extensions, AddonsTab::Packs];

    pub fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Extensions => 1,
            Self::Packs => 2,
        }
    }

    pub fn from_index(ix: usize) -> Self {
        Self::ALL.get(ix).copied().unwrap_or(Self::All)
    }
}

/// Complete disk + runtime snapshot loaded off the UI thread.
#[derive(Debug, Clone, Default)]
pub struct AddonsSnapshot {
    pub extensions: Vec<InstalledExtensionInfo>,
    pub packs: Vec<InstalledPack>,
    pub active_desktop_pack: Option<String>,
    pub active_bp_pack: Option<String>,
    pub suppressed: bool,
    pub auto_disabled_ids: Vec<String>,
}

impl AddonsSnapshot {
    /// Total installed addons across both extensions and declarative packs.
    pub fn total_count(&self) -> usize {
        self.extensions.len() + self.packs.len()
    }

    /// Number of extensions currently tripped by the 3-in-60s kill-switch.
    pub fn kill_switch_count(&self) -> usize {
        self.auto_disabled_ids.len()
    }

    /// Extensions matching `tab` and case-insensitive `query`.
    pub fn filtered_extensions(&self, tab: AddonsTab, query: &str) -> Vec<&InstalledExtensionInfo> {
        if tab == AddonsTab::Packs {
            return Vec::new();
        }
        let q = query.trim().to_lowercase();
        self.extensions
            .iter()
            .filter(|ext| {
                q.is_empty()
                    || ext.manifest.name.to_lowercase().contains(&q)
                    || ext.manifest.id.to_lowercase().contains(&q)
                    || ext.manifest.commands.iter().any(|cmd| {
                        cmd.label.to_lowercase().contains(&q)
                            || cmd.labels.values().any(|v| v.to_lowercase().contains(&q))
                    })
                    || crate::view::runtime::destinations(&ext.manifest)
                        .to_lowercase()
                        .contains(&q)
            })
            .collect()
    }

    /// Theme & Layout Packs matching `tab` and case-insensitive `query`.
    pub fn filtered_packs(&self, tab: AddonsTab, query: &str) -> Vec<&InstalledPack> {
        if tab == AddonsTab::Extensions {
            return Vec::new();
        }
        let q = query.trim().to_lowercase();
        self.packs
            .iter()
            .filter(|pack| {
                q.is_empty()
                    || pack.manifest.name.to_lowercase().contains(&q)
                    || pack.manifest.id.to_lowercase().contains(&q)
                    || pack.manifest.author.to_lowercase().contains(&q)
            })
            .collect()
    }

    /// True if `pack_id` is currently active on Desktop or Big Picture.
    pub fn is_pack_active(&self, pack_id: &str) -> bool {
        self.active_desktop_pack.as_deref() == Some(pack_id)
            || self.active_bp_pack.as_deref() == Some(pack_id)
    }

    /// Find an installed extension by ID.
    pub fn find_extension(&self, id: &str) -> Option<&InstalledExtensionInfo> {
        self.extensions.iter().find(|e| e.manifest.id == id)
    }

    /// Find an installed declarative pack by ID.
    pub fn find_pack(&self, id: &str) -> Option<&InstalledPack> {
        self.packs.iter().find(|p| p.manifest.id == id)
    }
}

/// Maximum allowed length for a deep-link addon ID.
pub const MAX_ADDON_ID_LEN: usize = 128;

/// Validate a deep-link addon ID from `irori://addon/<id>`.
pub fn is_safe_addon_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ADDON_ID_LEN
        && !id.starts_with('.')
        && !id.contains("..")
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Short readable prefix of a hex SHA-256 digest (UTF-8 safe, never slices raw bytes).
pub fn short_sha256(digest: &str) -> String {
    let prefix: String = digest.chars().take(12).collect();
    if digest.chars().count() > 12 {
        format!("{prefix}...")
    } else {
        prefix
    }
}

/// Structured boolean capability flags for plain-language consent display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityItem {
    pub key: &'static str,
    pub is_new: bool,
    pub elevated: bool,
}

/// Collect granted/requested boolean capabilities, marking newly escalated ones
/// when `diff` is present.
pub fn capability_items(
    perms: &ExtensionPermissions,
    diff: Option<&PermissionDiff>,
) -> Vec<CapabilityItem> {
    let is_added = |flag: &str| diff.is_some_and(|d| d.added_flags.iter().any(|f| f == flag));
    let mut items = Vec::new();
    let specs = [
        (
            "store_adapter",
            "settings.addons.perm.store_adapter",
            perms.store_adapter,
            true,
        ),
        (
            "multi_account",
            "settings.addons.perm.multi_account",
            perms.multi_account,
            false,
        ),
        ("kv", "settings.addons.perm.kv", perms.kv, false),
        (
            "secrets",
            "settings.addons.perm.secrets",
            perms.secrets,
            true,
        ),
        (
            "library_read",
            "settings.addons.perm.library_read",
            perms.library_read,
            false,
        ),
        (
            "metadata_write",
            "settings.addons.perm.metadata_write",
            perms.metadata_write,
            true,
        ),
        (
            "library_write",
            "settings.addons.perm.library_write",
            perms.library_write,
            true,
        ),
        (
            "collections_read",
            "settings.addons.perm.collections_read",
            perms.collections_read,
            true,
        ),
        (
            "collections_write",
            "settings.addons.perm.collections_write",
            perms.collections_write,
            true,
        ),
        (
            "achievements_read",
            "settings.addons.perm.achievements_read",
            perms.achievements_read,
            true,
        ),
        (
            "achievements_write",
            "settings.addons.perm.achievements_write",
            perms.achievements_write,
            true,
        ),
        (
            "sessions_read",
            "settings.addons.perm.sessions_read",
            perms.sessions_read,
            true,
        ),
        (
            "sessions_write",
            "settings.addons.perm.sessions_write",
            perms.sessions_write,
            true,
        ),
        (
            "downloads_read",
            "settings.addons.perm.downloads_read",
            perms.downloads_read,
            true,
        ),
        (
            "downloads_control",
            "settings.addons.perm.downloads_control",
            perms.downloads_control,
            true,
        ),
        (
            "game_events",
            "settings.addons.perm.game_events",
            perms.game_events,
            true,
        ),
        (
            "pre_launch_hook",
            "settings.addons.perm.pre_launch_hook",
            perms.pre_launch_hook,
            true,
        ),
    ];
    for (flag, key, enabled, elevated) in specs {
        if enabled {
            items.push(CapabilityItem {
                key,
                is_new: is_added(flag),
                elevated,
            });
        }
    }
    items
}

/// True when a pack targets Desktop.
pub fn pack_targets_desktop(pack: &InstalledPack) -> bool {
    pack.manifest.targets.is_empty() || pack.manifest.targets.contains(&PackTarget::Desktop)
}

/// True when a pack targets Big Picture.
pub fn pack_targets_bigpicture(pack: &InstalledPack) -> bool {
    pack.manifest.targets.contains(&PackTarget::Bigpicture)
}

/// Short human-facing status tag key for an extension lifecycle status.
pub fn status_label_key(status: &ExtensionStatus) -> &'static str {
    match status {
        ExtensionStatus::Active => "settings.addons.status.active",
        ExtensionStatus::Disabled => "settings.addons.status.disabled",
        ExtensionStatus::PendingUpgrade => "settings.addons.status.pending_upgrade",
        ExtensionStatus::AutoDisabled => "settings.addons.status.auto_disabled",
        ExtensionStatus::Suppressed => "settings.addons.status.suppressed",
        ExtensionStatus::GrantError(_) => "settings.addons.status.grant_error",
    }
}

/// Compare release precedence, ignoring build labels.
pub(crate) fn is_update(installed: &str, offered: &str) -> bool {
    match (
        semver::Version::parse(installed),
        semver::Version::parse(offered),
    ) {
        (Ok(old), Ok(new)) => new.pre.is_empty() && new.cmp_precedence(&old).is_gt(),
        _ => false,
    }
}
