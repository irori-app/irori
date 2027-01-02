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
            system_hardware,
            contributes_uri,
        ];
        for (name, old_val, new_val) in flag_pairs {
            match (old_val, new_val) {
                (false, true) => added_flags.push(name.to_string()),
                (true, false) => removed_flags.push(name.to_string()),
                _ => {}
            }
        }

        // Granular scope and nested permission diffs (preserve exact v1 behavior when empty).
        let prev_gran = granular_tokens(previous);
        let next_gran = granular_tokens(next);
        let (add_g, rem_g) = diff_string_sets(&prev_gran, &next_gran);
        added_flags.extend(add_g);
        removed_flags.extend(rem_g);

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

fn granular_tokens(p: &ExtensionPermissions) -> Vec<String> {
    let mut out = Vec::new();
    for s in &p.library_read_scopes {
        out.push(format!("library.read.{}", s.as_str()));
    }
    for s in &p.library_write_scopes {
        out.push(format!("library.write.{}", s.as_str()));
    }
    if p.launch.observe {
        out.push("launch.observe".into());
    }
    if p.launch.hook {
        out.push("launch.hook".into());
    }
    if p.launch.veto {
        out.push("launch.veto".into());
    }
    if p.launch.control {
        out.push("launch.control".into());
    }
    if let Some(secs) = p.background.every_secs {
        out.push(format!("background.every:{secs}"));
    }
    if p.background.while_playing {
        out.push("background.while_playing".into());
    }
    if let Some(secs) = p.background.playing_secs {
        out.push(format!("background.playing:{secs}"));
    }
    for r in &p.extensions.read {
        out.push(format!("extensions.read:{r}"));
    }
    for r in &p.extensions.run {
        out.push(format!("extensions.run:{r}"));
    }
    for t in &p.extensions.topics {
        out.push(format!("extensions.topics:{t}"));
    }
    if p.ui.desktop {
        out.push("ui.desktop".into());
    }
    if p.ui.layout {
        out.push("ui.layout".into());
    }
    if p.ui.notifications {
        out.push("ui.notifications".into());
    }
    if p.network.cookies {
        out.push("network.cookies".into());
    }
    if let Some(rate) = p.network.rate_per_sec {
        out.push(format!("network.rate:{rate}"));
    }
    for origin in &p.network.local_origins_from {
        out.push(format!(
            "network.local:{origin}:{}",
            p.network.tls_policy.as_str()
        ));
    }
    for pick in &p.files.picks {
        out.push(pick.diff_key());
    }
    if p.files.export {
        out.push("files.export".into());
    }
    if p.auth.web_login {
        out.push("auth.web_login".into());
    }
    if p.auth.oauth {
        out.push("auth.oauth".into());
    }
    if p.images.palette {
        out.push("images.palette".into());
    }
    if p.images.render {
        out.push("images.render".into());
    }
    for cmd in &p.exposed_commands {
        out.push(format!("exposed.command:{cmd}"));
    }
    for spec in &p.data {
        if spec.expose {
            out.push(format!("data.expose:{}", spec.key));
        }
        if spec.sync {
            out.push(format!("data.sync:{}", spec.key));
        }
    }
    for opt in &p.optional_permissions {
        out.push(format!("optional:{opt}"));
    }
    out
}
