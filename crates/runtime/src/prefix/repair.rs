//! Post-restore repair for unpacked Wine and Proton prefixes.
//!
//! Archive extraction strictly enforces [`irori_core_io::archive_guard`] so no
//! untrusted archive can write or link outside the destination folder. After
//! extraction succeeds, this module explicitly restores the safe host-specific
//! links Wine expects (`dosdevices/c:`, `dosdevices/z:`, umu's `pfx -> .`,
//! classic Wine `drive_c/users/<user>` profile renaming, and XDG user-folder
//! links pointing at this computer's home directory).

use std::path::{Path, PathBuf};

/// Host user directories that Wine user-profile symlinks point to.
#[derive(Debug, Clone)]
pub struct HostUserDirs {
    pub username: Option<String>,
    pub home: PathBuf,
    pub desktop: PathBuf,
    pub documents: PathBuf,
    pub downloads: PathBuf,
    pub music: PathBuf,
    pub pictures: PathBuf,
    pub videos: PathBuf,
}

impl HostUserDirs {
    /// Resolve this host's current user and XDG folders.
    pub fn current() -> Option<Self> {
        let home = dirs::home_dir()?;
        let username = std::env::var("USER")
            .ok()
            .or_else(|| std::env::var("LOGNAME").ok())
            .filter(|s| !s.trim().is_empty());
        Some(Self {
            username,
            desktop: dirs::desktop_dir().unwrap_or_else(|| home.join("Desktop")),
            documents: dirs::document_dir().unwrap_or_else(|| home.join("Documents")),
            downloads: dirs::download_dir().unwrap_or_else(|| home.join("Downloads")),
            music: dirs::audio_dir().unwrap_or_else(|| home.join("Music")),
            pictures: dirs::picture_dir().unwrap_or_else(|| home.join("Pictures")),
            videos: dirs::video_dir().unwrap_or_else(|| home.join("Videos")),
            home,
        })
    }

    /// Construct synthetic host directories under `home` for offline tests.
    #[cfg(test)]
    pub(crate) fn under(home: PathBuf, username: &str) -> Self {
        Self {
            username: Some(username.to_string()),
            desktop: home.join("Desktop"),
            documents: home.join("Documents"),
            downloads: home.join("Downloads"),
            music: home.join("Music"),
            pictures: home.join("Pictures"),
            videos: home.join("Videos"),
            home,
        }
    }
}

/// Repair a freshly restored prefix at `prefix` for `host`.
#[cfg(unix)]
pub fn repair_restored_prefix(
    prefix: &Path,
    layout: &str,
    origin_user: Option<&str>,
    host: &HostUserDirs,
) {
    if !prefix.is_dir() {
        return;
    }

    // 1. Restore umu's `pfx -> .` symlink when the backup came from a flat-umu prefix.
    if layout == "flat-umu" && super::holds_windows(prefix) {
        let pfx = prefix.join("pfx");
        if std::fs::symlink_metadata(&pfx).is_err() {
            create_symlink(&pfx, Path::new("."));
        }
    }

    // 2. Determine the real Wine directory (`prefix/pfx` for direct Proton, else `prefix`).
    let wine_dir = if layout == "proton" && prefix.join("pfx").is_dir() {
        prefix.join("pfx")
    } else {
        prefix.to_path_buf()
    };

    if !wine_dir.join("drive_c").is_dir() {
        return;
    }

    // 3. Recreate standard `dosdevices/c:` and `dosdevices/z:` symlinks.
    let dosdevices = wine_dir.join("dosdevices");
    if let Err(e) = std::fs::create_dir_all(&dosdevices) {
        tracing::warn!("creating {}: {e}", dosdevices.display());
    } else {
        ensure_symlink(&dosdevices.join("c:"), Path::new("../drive_c"));
        ensure_symlink(&dosdevices.join("z:"), Path::new("/"));
    }

    // 4. Rename classic Wine `drive_c/users/<origin_user>` to current `$USER`
    //    (keeping a compatibility symlink `<origin_user> -> <current_user>`).
    let users_dir = wine_dir.join("drive_c/users");
    if users_dir.is_dir() {
        if let (Some(old_user), Some(new_user)) = (origin_user, host.username.as_deref())
            && is_migratable_wine_user(old_user)
            && is_migratable_wine_user(new_user)
            && old_user != new_user
        {
            let old_path = users_dir.join(old_user);
            let new_path = users_dir.join(new_user);
            let new_slot_free = match std::fs::symlink_metadata(&new_path) {
                Err(_) => true,
                Ok(meta) if meta.file_type().is_symlink() && !new_path.exists() => {
                    // Remove a dangling symlink so rename can succeed cleanly.
                    std::fs::remove_file(&new_path).is_ok()
                }
                Ok(_) => false,
            };
            if old_path.is_dir()
                && !std::fs::symlink_metadata(&old_path).is_ok_and(|m| m.file_type().is_symlink())
                && new_slot_free
            {
                match std::fs::rename(&old_path, &new_path) {
                    Ok(()) => {
                        create_symlink(&old_path, Path::new(new_user));
                    }
                    Err(e) => {
                        tracing::warn!(
                            "renaming restored Wine user folder {} -> {}: {e}",
                            old_path.display(),
                            new_path.display()
                        );
                    }
                }
            }
        }

        // 5. Repoint standard XDG user folders inside each classic Wine profile.
        //    Proton's `steamuser` profile intentionally stays isolated from `$HOME`.
        let recreate_missing_xdg = layout != "proton";
        if let Ok(entries) = std::fs::read_dir(&users_dir) {
            for entry in entries.flatten() {
                if !entry
                    .file_type()
                    .is_ok_and(|ft| ft.is_dir() && !ft.is_symlink())
                {
                    continue;
                }
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.eq_ignore_ascii_case("Public")
                    || name_str.eq_ignore_ascii_case("steamuser")
                {
                    continue;
                }
                repair_profile_xdg_links(&entry.path(), host, recreate_missing_xdg);
            }
        }
    }
}

#[cfg(not(unix))]
pub fn repair_restored_prefix(
    _prefix: &Path,
    _layout: &str,
    _origin_user: Option<&str>,
    _host: &HostUserDirs,
) {
}

#[cfg(unix)]
fn is_migratable_wine_user(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && !trimmed.contains(['/', '\\', '\0'])
        && trimmed != "."
        && trimmed != ".."
        && !trimmed.eq_ignore_ascii_case("Public")
        && !trimmed.eq_ignore_ascii_case("steamuser")
}

#[cfg(unix)]
fn repair_profile_xdg_links(profile_dir: &Path, host: &HostUserDirs, recreate_missing: bool) {
    let folders: [(&str, &Path); 6] = [
        ("Desktop", &host.desktop),
        ("Documents", &host.documents),
        ("Downloads", &host.downloads),
        ("Music", &host.music),
        ("Pictures", &host.pictures),
        ("Videos", &host.videos),
    ];
    for (folder_name, target) in folders {
        let link = profile_dir.join(folder_name);
        match std::fs::symlink_metadata(&link) {
            Ok(meta) if meta.file_type().is_symlink() => {
                ensure_symlink(&link, target);
            }
            Ok(_) => {
                // Real directory with files inside the prefix (e.g., saves copied
                // into `Documents` directly) must not be overwritten.
            }
            Err(_) => {
                // Standard Wine link omitted during safe packing: recreate when
                // the host target directory exists and this is a classic Wine profile.
                if recreate_missing && target.is_dir() {
                    create_symlink(&link, target);
                }
            }
        }
    }
}

#[cfg(unix)]
fn ensure_symlink(link: &Path, target: &Path) {
    if let Ok(meta) = std::fs::symlink_metadata(link) {
        if meta.file_type().is_symlink() {
            if std::fs::read_link(link).is_ok_and(|cur| cur == target) {
                return;
            }
            if let Err(e) = std::fs::remove_file(link) {
                tracing::warn!("removing stale symlink {}: {e}", link.display());
                return;
            }
        } else {
            return;
        }
    }
    create_symlink(link, target);
}

#[cfg(unix)]
fn create_symlink(link: &Path, target: &Path) {
    if let Err(e) = std::os::unix::fs::symlink(target, link) {
        tracing::warn!(
            "creating prefix symlink {} -> {}: {e}",
            link.display(),
            target.display()
        );
    }
}
