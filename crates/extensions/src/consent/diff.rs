//! Permission escalation detection for first install and upgrades.
use super::{ExtensionPermissions, PermissionDiff, diff_string_sets};

impl PermissionDiff {
    /// Compute the canonical diff moving from `previous` to `next`.
    pub fn compute(previous: &ExtensionPermissions, next: &ExtensionPermissions) -> Self {
        let (added_hosts, removed_hosts) = diff_string_sets(&previous.hosts, &next.hosts);
        let (added_fs_read_roots, removed_fs_read_roots) =
            diff_string_sets(&previous.fs_read_roots, &next.fs_read_roots);
        let (added_ui_slots, removed_ui_slots) =
            diff_string_sets(&previous.ui_slots, &next.ui_slots);
        let (added_launch_uri_schemes, removed_launch_uri_schemes) =
            diff_string_sets(&previous.launch_uri_schemes, &next.launch_uri_schemes);

        let (mut added_flags, mut removed_flags) = diff_string_sets(&previous.peers, &next.peers);
        macro_rules! flags {
            ($($field:ident),* $(,)?) => {
                [$( (stringify!($field), previous.$field, next.$field) ),*]
            };
        }
        let flag_pairs = flags![
            library_read,
            metadata_write,
            library_write,
            collections_read,
            collections_write,
            achievements_read,
            achievements_write,
            sessions_read,
            sessions_write,
            downloads_read,
            downloads_control,
            game_events,
            pre_launch_hook,
            store_adapter,
            kv,
            secrets,
            multi_account,
        ];
        for (name, old_val, new_val) in flag_pairs {
            match (old_val, new_val) {
                (false, true) => added_flags.push(name.to_string()),
                (true, false) => removed_flags.push(name.to_string()),
                _ => {}
            }
        }

        Self {
            added_hosts,
            removed_hosts,
            added_fs_read_roots,
            removed_fs_read_roots,
            added_ui_slots,
            removed_ui_slots,
            added_launch_uri_schemes,
            removed_launch_uri_schemes,
            added_flags,
            removed_flags,
        }
    }

    /// True whenever the candidate manifest requests any capability not already
    /// granted.
    pub fn is_escalation(&self) -> bool {
        !self.added_hosts.is_empty()
            || !self.added_fs_read_roots.is_empty()
            || !self.added_ui_slots.is_empty()
            || !self.added_launch_uri_schemes.is_empty()
            || !self.added_flags.is_empty()
    }

    /// True when permissions are identical.
    pub fn is_empty(&self) -> bool {
        !self.is_escalation()
            && self.removed_hosts.is_empty()
            && self.removed_fs_read_roots.is_empty()
            && self.removed_ui_slots.is_empty()
            && self.removed_launch_uri_schemes.is_empty()
            && self.removed_flags.is_empty()
    }
}
