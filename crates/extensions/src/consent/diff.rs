//! Permission escalation detection for first install and upgrades.
use super::{ExtensionPermissions, PermissionDiff, diff_string_sets};

impl PermissionDiff {
    pub fn compute(previous: &ExtensionPermissions, next: &ExtensionPermissions) -> Self {
        let (added_hosts, removed_hosts) = diff_string_sets(&previous.hosts, &next.hosts);
        let (added_fs_read_roots, removed_fs_read_roots) =
            diff_string_sets(&previous.fs_read_roots, &next.fs_read_roots);
        let (added_ui_slots, removed_ui_slots) =
            diff_string_sets(&previous.ui_slots, &next.ui_slots);
        let (added_launch_uri_schemes, removed_launch_uri_schemes) =
            diff_string_sets(&previous.launch_uri_schemes, &next.launch_uri_schemes);

        let (mut added_flags, mut removed_flags) = diff_string_sets(&previous.peers, &next.peers);
        macro_rules! flags { ($($f:ident),* $(,)?) => { [$((stringify!($f), previous.$f, next.$f)),*] }; }
        for (name, old, new) in flags![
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
        ] {
            match (old, new) {
                (false, true) => added_flags.push(name.to_owned()),
                (true, false) => removed_flags.push(name.to_owned()),
                _ => {}
            }
        }
        let (add_g, rem_g) = diff_string_sets(&granular_tokens(previous), &granular_tokens(next));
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

    pub fn is_escalation(&self) -> bool {
        !(self.added_hosts.is_empty()
            && self.added_fs_read_roots.is_empty()
            && self.added_ui_slots.is_empty()
            && self.added_launch_uri_schemes.is_empty()
            && self.added_flags.is_empty())
    }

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
    for (on, name) in [
        (p.launch.observe, "launch.observe"),
        (p.launch.hook, "launch.hook"),
        (p.launch.veto, "launch.veto"),
        (p.launch.control, "launch.control"),
        (p.background.while_playing, "background.while_playing"),
        (p.ui.desktop, "ui.desktop"),
        (p.ui.layout, "ui.layout"),
        (p.ui.notifications, "ui.notifications"),
        (p.network.cookies, "network.cookies"),
        (p.files.export, "files.export"),
        (p.auth.web_login, "auth.web_login"),
        (p.auth.oauth, "auth.oauth"),
        (p.images.palette, "images.palette"),
        (p.images.render, "images.render"),
    ] {
        if on {
            out.push(name.to_owned());
        }
    }
    for s in &p.library_read_scopes {
        out.push(format!("library.read.{}", s.as_str()));
    }
    for s in &p.library_write_scopes {
        out.push(format!("library.write.{}", s.as_str()));
    }
    if let Some(s) = p.background.every_secs {
        out.push(format!("background.every:{s}"));
    }
    if let Some(s) = p.background.playing_secs {
        out.push(format!("background.playing:{s}"));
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
    if let Some(r) = p.network.rate_per_sec {
        out.push(format!("network.rate:{r}"));
    }
    for o in &p.network.local_origins_from {
        out.push(format!(
            "network.local:{o}:{}",
            p.network.tls_policy.as_str()
        ));
    }
    for pick in &p.files.picks {
        out.push(pick.diff_key());
    }
    for c in &p.exposed_commands {
        out.push(format!("exposed.command:{c}"));
    }
    for d in &p.data {
        if d.expose {
            out.push(format!("data.expose:{}", d.key));
        }
        if d.sync {
            out.push(format!("data.sync:{}", d.key));
        }
    }
    for o in &p.optional_permissions {
        out.push(format!("optional:{o}"));
    }
    out
}
