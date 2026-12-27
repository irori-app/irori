// SPDX-License-Identifier: GPL-3.0-or-later
//! Disk verification, `.build.info` / `.product.db` commit, and executable permissions.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use irori_tact::Key;
use irori_tact::store::{BuildInfo, BuildInfoRow, Store};

use crate::detect::LOCAL_PRODUCT_DB_FILE;
use crate::error::{Error, Result, TargetPlatform};
use crate::installer::cdn::{check_cancel, write_atomic};
use crate::installer::{InstallOptions, PlannedFile, PlannedObject, ResolvedBuild};
use crate::product_config::find_case_insensitive;
use crate::product_db::{self, LocalProductRecord};

/// Open a local CASC store, recovering from any damaged `.idx` files by
/// removing the corrupt index so repair can rebuild it cleanly.
pub(crate) fn open_store_recovering(dir: &Path) -> Result<Store> {
    // At most 16 buckets can exist; bound recovery iterations defensively.
    for _ in 0..=16 {
        match Store::open(dir) {
            Ok(store) => return Ok(store),
            Err(irori_tact::Error::DamagedIndex { path, detail, .. }) => {
                tracing::warn!(
                    "removing damaged CASC index {} ({detail}) so repair can rebuild it",
                    path.display()
                );
                std::fs::remove_file(&path).map_err(|e| Error::io(&path, e))?;
            }
            Err(err) => return Err(Error::Tact(err)),
        }
    }
    Ok(Store::open(dir)?)
}

pub(crate) fn find_missing_files(
    root: &Path,
    files: &[PlannedFile],
    cancel: &AtomicBool,
) -> Result<Vec<PlannedFile>> {
    let mut missing = Vec::new();
    for file in files {
        check_cancel(Some(cancel))?;
        let path = find_case_insensitive(root, &file.relative_path);
        if !is_file_intact(&path, file) {
            missing.push(file.clone());
        }
    }
    Ok(missing)
}

pub(crate) fn find_missing_objects(
    objects: &[PlannedObject],
    store: Option<&Store>,
) -> Vec<PlannedObject> {
    let Some(store) = store else {
        return Vec::new();
    };
    objects
        .iter()
        .copied()
        .filter(|obj| !store.contains(&obj.encoding_key))
        .collect()
}

pub(crate) fn is_file_intact(path: &Path, expected: &PlannedFile) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != expected.size {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    Key::md5_of(&mut file).is_ok_and(|actual| actual == expected.content_key)
}

pub(crate) fn finalize_install(
    opts: &InstallOptions,
    plan: &ResolvedBuild,
    has_casc: bool,
) -> Result<()> {
    std::fs::create_dir_all(&opts.install_dir).map_err(|e| Error::io(&opts.install_dir, e))?;

    if has_casc {
        let cfg_root = opts
            .install_dir
            .join(&plan.product_config.data_dir)
            .join("config");
        for (key, bytes) in [
            (&plan.build_key, &plan.build_bytes),
            (&plan.cdn_key, &plan.cdn_bytes),
        ] {
            let dest = cfg_root.join(key.cdn_subpath());
            write_atomic(&dest, bytes)?;
        }
    }

    if let Some(subfolder) = &plan.product_config.shared_subfolder {
        let flavor_path = opts.install_dir.join(subfolder).join(".flavor.info");
        let flavor_text = format!("Product Flavor!STRING:0\n{}\n", opts.product);
        write_atomic(&flavor_path, flavor_text.as_bytes())?;
    }

    let mut build_info = match BuildInfo::read(&opts.install_dir) {
        Ok(existing) => existing.unwrap_or_default(),
        Err(irori_tact::Error::Format { detail, .. }) => {
            tracing::warn!(
                "ignoring malformed .build.info in {} ({detail}); rebuilding cleanly",
                opts.install_dir.display()
            );
            BuildInfo::default()
        }
        Err(err) => return Err(Error::Tact(err)),
    };
    build_info.upsert(BuildInfoRow {
        branch: plan.version.region.clone(),
        active: true,
        build_key: plan.version.build_config.clone(),
        cdn_key: plan.version.cdn_config.clone(),
        cdn_path: plan.cdn_record.path.clone(),
        cdn_hosts: plan.cdn_record.hosts.join(" "),
        cdn_servers: plan.cdn_record.servers.join(" "),
        tags: plan.tags.clone(),
        version: plan.version.versions_name.clone(),
        key_ring: plan.version.key_ring.clone().unwrap_or_default(),
        product: opts.product.clone(),
        ..BuildInfoRow::default()
    });
    build_info.write(&opts.install_dir)?;

    let local_db_path = opts.install_dir.join(LOCAL_PRODUCT_DB_FILE);
    let should_write_db = match std::fs::read(&local_db_path) {
        Ok(existing) => product_db::is_minimal_record(&existing),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => true,
        Err(err) => {
            tracing::warn!(
                "could not inspect existing {}: {err}; preserving file",
                local_db_path.display()
            );
            false
        }
    };
    if should_write_db {
        let subfolder_str = plan
            .product_config
            .shared_subfolder
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let install_path_str = format_product_db_path(&opts.install_dir, opts.platform);
        let record_bytes = product_db::encode_local_record(&LocalProductRecord {
            product_code: &opts.product,
            install_path: &install_path_str,
            region: &plan.version.region,
            locale: &plan.locale,
            version: &plan.version.versions_name,
            build_key: &plan.version.build_config,
            tags: &plan.tags,
            subfolder: &subfolder_str,
        });
        write_atomic(&local_db_path, &record_bytes)?;
    }
    Ok(())
}

pub(crate) fn format_product_db_path(install_dir: &Path, platform: TargetPlatform) -> String {
    let raw = install_dir.to_string_lossy();
    if cfg!(target_os = "linux") && platform == TargetPlatform::Windows && raw.starts_with('/') {
        format!("Z:{raw}")
    } else {
        raw.into_owned()
    }
}

#[cfg(unix)]
pub(crate) fn mark_executable_if_needed(dest: &Path, relative: &Path, platform: TargetPlatform) {
    use std::os::unix::fs::PermissionsExt as _;

    let is_mac_binary = platform == TargetPlatform::MacOs
        && relative.to_string_lossy().contains(".app/Contents/MacOS/");
    let is_script_or_exe = relative
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sh") || ext.eq_ignore_ascii_case("command"));
    if is_mac_binary || is_script_or_exe {
        match std::fs::metadata(dest) {
            Ok(meta) => {
                let mut perms = meta.permissions();
                perms.set_mode(perms.mode() | 0o755);
                if let Err(err) = std::fs::set_permissions(dest, perms) {
                    tracing::warn!("could not set executable bit on {}: {err}", dest.display());
                }
            }
            Err(err) => {
                tracing::warn!("could not inspect permissions of {}: {err}", dest.display());
            }
        }
    }
}

#[cfg(not(unix))]
pub(crate) fn mark_executable_if_needed(_dest: &Path, _relative: &Path, _platform: TargetPlatform) {
}
